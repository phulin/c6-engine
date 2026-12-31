//! Simulator-owned indexes and reusable search storage.
use crate::movement::{
    Arrival,
    navigation::{LiveMap, Navigation},
    search::PathScratch,
};
use crate::state::GameState;
use c6_core::{BitMask64, BitSet, PlayerId, PlotId, UnitId};
use c6_rules::CompiledRules;
use std::sync::{Arc, OnceLock};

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

/// Non-serializable derived indexes owned by `Simulator`.
#[derive(Clone, Debug, Default)]
pub struct SimRuntime {
    mode: RuntimeMode,
    #[cfg(test)]
    pub(crate) traced_steps: Option<Vec<PlotId>>,
    pub(crate) changes: crate::state::world_mut::Changes,
    pub(crate) camp_map: Option<crate::world::barbarians::CampMap>,
    /// Shared by every player and by forks until one of them changes it.
    /// Built by the first movement query, then updated on each plot edit.
    pub(crate) map: OnceLock<Arc<LiveMap>>,
    pub(crate) nav: crate::movement::navigation::Navigation,
    plot_count: usize,
    /// Ordered contributions installed at each unit’s last placement.
    pub(crate) unit_sight: Vec<Option<crate::visibility::units::Footprint>>,
    /// A hand-edited scenario may carry fog from an earlier position.
    /// Its first sight change rebuilds that observer from the new state.
    pub(crate) cold: BitMask64,
    /// Multiplicity of unobstructed sight paths by player and plot.
    pub(crate) sight_paths: Vec<Vec<crate::visibility::SightCount>>,
    /// Reusable scratch buffers for pathfinding and visibility.
    pub scratch: SearchScratch,
}

impl SimRuntime {
    /// Lend the runtime's own search buffers to a query that also reads its
    /// spatial index.
    pub(crate) fn search(
        &mut self,
        search: impl FnOnce(&SimRuntime, &mut Navigation, &mut PathScratch) -> bool,
    ) -> Option<&[Arrival]> {
        let mut nav = std::mem::take(&mut self.nav);
        let mut paths = std::mem::take(&mut self.scratch.paths);
        let found = search(self, &mut nav, &mut paths);
        self.nav = nav;
        self.scratch.paths = paths;
        found.then_some(&self.scratch.paths.results)
    }

    /// Build a scenario without running gameplay effects. Spatial indexes belong to the state.
    pub fn setup() -> Self {
        Self {
            mode: RuntimeMode::Setup,
            ..Self::default()
        }
    }
    /// Reconstruct sight without running gameplay callbacks.
    pub fn live(state: &GameState, rules: &CompiledRules) -> Self {
        let mut rt = Self::rebuild(state);
        rt.mode = RuntimeMode::Live;
        crate::visibility::hydrate(rules, state, &mut rt);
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

    /// Terrain, sites and portals as they stand, for every player.
    pub(crate) fn live_map(&self, rules: &CompiledRules, state: &GameState) -> &LiveMap {
        self.map
            .get_or_init(|| Arc::new(LiveMap::build(rules, state)))
    }
}
/// Immutable simulation state, catalog and spatial indexes for the same snapshot.
#[derive(Clone, Copy)]
pub struct World<'a> {
    pub(crate) rules: &'a CompiledRules,
    pub(crate) state: &'a GameState,
    pub(crate) runtime: &'a SimRuntime,
}
impl<'a> World<'a> {
    /// For detached queries, supply indexes built from this snapshot.
    /// Prefer Simulator::world or WorldMut::as_world during play.
    pub fn from_parts(
        rules: &'a CompiledRules,
        state: &'a GameState,
        runtime: &'a SimRuntime,
    ) -> Self {
        Self {
            rules,
            state,
            runtime,
        }
    }

    pub fn rules(self) -> &'a CompiledRules {
        self.rules
    }
    pub fn state(self) -> &'a GameState {
        self.state
    }
    pub fn runtime(self) -> &'a SimRuntime {
        self.runtime
    }
    pub fn units_at(self, plot: PlotId) -> impl Iterator<Item = UnitId> + 'a {
        self.state.units_at(plot)
    }
}
impl std::ops::Deref for World<'_> {
    type Target = GameState;
    fn deref(&self) -> &GameState {
        self.state
    }
}

impl SimRuntime {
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
