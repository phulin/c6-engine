//! Execution bookkeeping and reusable search storage.
use crate::movement::{Arrival, navigation::Navigation, search::PathScratch};
use crate::state::GameState;
use c6_core::{BitMask64, BitSet, PlayerId, PlotId, UnitId};

/// Search storage is grown lazily, outside snapshots and the single-step hot path.
#[derive(Clone, Debug, Default)]
pub struct SearchScratch {
    pub(crate) paths: crate::movement::search::PathScratch,
    pub(crate) opening: Vec<(c6_core::CityId, crate::economy::OpeningYields)>,
    pub(crate) introductions: crate::visibility::contacts::Batch,
    pub(crate) spotted: Vec<UnitId>,
    pub(crate) sight_plots: Vec<(PlotId, bool)>,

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

/// Synchronous computer-player decisions that occur inside a game action.
/// A controller can decline to act. Human players choose during their turn.
pub trait Controller: std::fmt::Debug + Send + Sync {
    /// A discovery also lets the controller queue the next civic. Other
    /// reviews follow changes to available slots, such as building a wonder.
    fn review_policies(
        &self,
        state: &GameState,
        actor: PlayerId,
        civic: Option<c6_core::CivicKind>,
    ) -> PolicyChoice;
}

#[derive(Debug, Default)]
pub struct PolicyChoice {
    pub government: Option<c6_core::GovernmentKind>,
    /// Physical slot numbers in the resulting government, in enactment order.
    pub policies: Vec<(usize, c6_core::PolicyKind)>,
    pub next: Option<c6_core::CivicKind>,
}

/// Execution bookkeeping and scratch storage owned by `Simulator`.
#[derive(Clone, Debug, Default)]
pub struct SimRuntime {
    pub(crate) applying_goody: BitMask64,
    pub(crate) patron_transitions: Vec<(PlayerId, Option<PlayerId>)>,
    mode: RuntimeMode,
    pub controller: Option<std::sync::Arc<dyn Controller>>,
    #[cfg(test)]
    pub(crate) traced_steps: Option<Vec<PlotId>>,
    pub(crate) changes: crate::state::world_mut::Changes,
    pub(crate) camp_map: Option<crate::world::barbarians::CampMap>,
    pub(crate) nav: crate::movement::navigation::Navigation,
    plot_count: usize,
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
        search(&mut self.nav, &mut self.scratch.paths).then_some(&self.scratch.paths.results)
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
