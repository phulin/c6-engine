//! Execution bookkeeping and reusable search storage.
use crate::movement::{Arrival, navigation::Navigation, search::PathScratch};
use crate::state::GameState;
use c6_core::{BitMask64, BitSet, PlayerId, UnitId};

/// Search storage is grown lazily, outside snapshots and the single-step hot path.
#[derive(Clone, Debug, Default)]
pub struct SearchScratch {
    pub(crate) opening: Vec<(c6_core::CityId, crate::economy::OpeningYields)>,
    pub(crate) introductions: crate::visibility::contacts::Batch,
    pub(crate) spotted: Vec<UnitId>,

    pub(crate) route: RouteBuffers,
    pub sight_buf: BitSet,
    pub(crate) detection_buf: BitSet,
    pub contacts: Vec<(PlayerId, PlayerId)>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct RouteBuffers {
    pub segment: Vec<crate::movement::StepPlan>,
    pub spotted: Vec<UnitId>,
}

impl SearchScratch {
    pub fn new(plot_count: usize) -> Self {
        Self {
            sight_buf: BitSet::new(plot_count),
            detection_buf: BitSet::new(plot_count),
            contacts: Vec::with_capacity(8),
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum RuntimeMode {
    /// Reusable builder, rebound to the supplied state on each borrow.
    Setup,
    /// Occupancy for one snapshot.
    #[default]
    Snapshot,
    /// Gameplay, including arrivals, visibility and contacts.
    Live,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    CivicCompleted(c6_core::CivicKind),
    GovernmentSlotsChanged,
    TechnologyAdded(c6_core::TechKind),
    ReligionCreated,
    BeliefEarned,
    ReviewPromises,
    PromiseRequested(PlayerId, crate::state::diplomacy::PromiseKind),
}

/// Synchronous computer-player choices. Human players decide during their turn.
pub trait Controller: std::fmt::Debug + Send + Sync {
    fn react(&self, _actor: PlayerId, _signal: Signal, _actions: &mut Actions<'_>) {}

    /// A major pursuing victory strategies may use its own weighted pool.
    fn favored_agenda(
        &self,
        _actor: PlayerId,
        _actions: &mut Actions<'_>,
    ) -> Option<c6_rules::RandomAgenda> {
        None
    }

    fn captured_city(
        &self,
        _state: &GameState,
        _actor: PlayerId,
        _city: c6_core::CityId,
    ) -> Option<crate::CaptureDisposition> {
        None
    }

    fn diplomatic_proposal(
        &self,
        _state: &GameState,
        _host: PlayerId,
        _sender: PlayerId,
        _mission: crate::state::diplomacy::DiplomaticMission,
    ) -> Option<bool> {
        None
    }
}

pub struct Actions<'a> {
    world: crate::WorldMut<'a>,
    actor: PlayerId,
}

impl Actions<'_> {
    pub fn state(&self) -> &GameState {
        self.world.state()
    }

    pub fn draw(&mut self, bound: u32) -> u32 {
        self.world.draw_gameplay(bound)
    }

    pub fn issue(&mut self, command: crate::Command) -> Result<(), crate::CommandError> {
        self.world.issue(self.actor, command)
    }
}

impl crate::WorldMut<'_> {
    pub(crate) fn favored_agenda(&mut self, actor: PlayerId) -> Option<c6_rules::RandomAgenda> {
        self.runtime().controller.clone()?.favored_agenda(
            actor,
            &mut Actions {
                world: self.reborrow(),
                actor,
            },
        )
    }

    pub(crate) fn react(&mut self, actor: PlayerId, signal: Signal) {
        if let Some(controller) = self.runtime().controller.clone()
            && self
                .players()
                .get(actor)
                .is_some_and(|p| p.human_difficulty.is_none())
        {
            controller.react(
                actor,
                signal,
                &mut Actions {
                    world: self.reborrow(),
                    actor,
                },
            );
        }
    }
}

/// Execution bookkeeping and scratch storage owned by `Simulator`.
#[derive(Clone, Debug, Default)]
pub struct SimRuntime {
    pub(crate) applying_goody: BitMask64,
    pub(crate) closing_orders: bool,
    pub(crate) patron_transitions: Vec<(PlayerId, Option<PlayerId>)>,
    mode: RuntimeMode,
    pub controller: Option<std::sync::Arc<dyn Controller>>,
    #[cfg(test)]
    pub(crate) traced_steps: Option<Vec<c6_core::PlotId>>,
    pub(crate) changes: crate::state::world_mut::Changes,
    pub(crate) camp_map: Option<crate::world::barbarians::CampMap>,
    pub(crate) spatial: crate::movement::SpatialScratch,
    plot_count: usize,
    /// Live plot facts shared by all observers before resource filtering.
    pub(crate) plot_reports: Vec<crate::state::RememberedPlot>,
    /// Observer masks and stationed agents for first contacts.
    pub(crate) contacts: crate::visibility::contacts::Index,
    /// Ordered contributions installed at each unit’s last placement.
    pub(crate) unit_sight: crate::visibility::units::geometry::Footprints,
    /// A hand-edited scenario may carry fog from an earlier position.
    /// Its first sight change rebuilds that observer from the new state.
    pub(crate) cold: BitMask64,
    /// Multiplicity of unobstructed sight paths by player and plot.
    pub(crate) sight_paths: Vec<Vec<crate::visibility::SightCount>>,
    /// Reusable scratch buffers for pathfinding and visibility.
    pub scratch: SearchScratch,
}

impl SimRuntime {
    pub(crate) fn search(
        &mut self,
        search: impl FnOnce(&mut Navigation, &mut PathScratch) -> bool,
    ) -> Option<&[Arrival]> {
        search(&mut self.spatial.nav, &mut self.spatial.paths)
            .then_some(&self.spatial.paths.results)
    }

    /// Build a scenario without running gameplay effects. Spatial indexes belong to the state.
    pub fn setup() -> Self {
        Self {
            mode: RuntimeMode::Setup,
            ..Self::default()
        }
    }
    /// Reconstruct sight without running gameplay callbacks.
    pub fn live(state: &GameState) -> Self {
        let mut rt = Self::rebuild(state);
        rt.mode = RuntimeMode::Live;
        crate::visibility::hydrate(state, &mut rt);
        rt
    }
    /// Prepare scratch space for queries on a single snapshot.
    pub fn rebuild(state: &GameState) -> Self {
        let plot_count = state.board().plot_count();

        Self {
            plot_count,
            sight_paths: vec![Vec::new(); state.players().slot_count()],
            scratch: SearchScratch::new(plot_count),
            ..Self::default()
        }
    }

    pub(crate) fn is_live(&self) -> bool {
        self.mode == RuntimeMode::Live
    }

    pub(crate) fn attach(&mut self, state: &GameState) {
        if self.mode == RuntimeMode::Setup || self.plot_count == 0 && !self.is_live() {
            // Detached scenario builders can be reused between snapshots.
            *self = Self {
                changes: std::mem::take(&mut self.changes),
                ..Self::rebuild(state)
            };
            self.mode = RuntimeMode::Setup;
        }
    }
}
