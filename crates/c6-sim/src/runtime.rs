//! Simulator-owned indexes and reusable search storage.
use crate::movement::{
    Arrival,
    navigation::{LiveMap, Navigation},
    search::PathScratch,
};
use crate::state::GameState;
use c6_core::{BitMask64, BitSet, EntityId, PlayerId, PlotId, UnitId};
use c6_rules::CompiledRules;
use std::sync::{Arc, OnceLock};

/// Search storage is grown lazily, outside snapshots and the single-step hot path.
#[derive(Clone, Debug, Default)]
pub struct SearchScratch {
    pub(crate) paths: crate::movement::search::PathScratch,
    #[cfg(feature = "native-replay")]
    pub(crate) opening_policies:
        std::collections::VecDeque<(PlayerId, crate::engine::OpeningPolicy)>,
    pub(crate) opening: Vec<(c6_core::CityId, crate::economy::OpeningYields)>,
    pub(crate) introductions: crate::visibility::contacts::Batch,
    /// Gameplay draws after each ordered spawn's sight and first contacts.
    #[cfg(feature = "native-replay")]
    pub spawn_draws: Vec<(UnitId, u32)>,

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
    /// Occupancy for one snapshot or forecast.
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
    pub(crate) recipient: Option<PlayerId>,
    notices: Vec<crate::Notice>,
    pub(crate) trace: Option<Vec<crate::Observation>>,
    #[cfg(feature = "native-replay")]
    pub(crate) tech_choices: c6_core::BitMask64,
    #[cfg(feature = "native-replay")]
    pub(crate) civic_choices: Vec<(PlayerId, c6_core::CivicKind)>,
    #[cfg(feature = "native-replay")]
    pub(crate) policy_choices: c6_core::BitMask64,
    pub(crate) camp_map: Option<crate::world::barbarians::CampMap>,
    /// Shared by every player and by forks until one of them changes it.
    /// Built by the first movement query, then updated on each plot edit.
    pub(crate) map: OnceLock<Arc<LiveMap>>,
    pub(crate) nav: crate::movement::navigation::Navigation,
    plot_count: usize,
    /// Last sight source for each unit, used to remove its old contribution.
    pub(crate) unit_sight: Vec<Option<crate::visibility::units::Source>>,
    /// A hand-edited scenario may carry fog from an earlier position.
    /// Its first sight change rebuilds that observer from the new state.
    pub(crate) cold: BitMask64,
    /// Multiplicity of unobstructed sight paths by player and plot.
    pub(crate) sight_paths: Vec<Vec<crate::visibility::SightCount>>,
    /// Doubly-linked intrusive list per plot for O(1) allocation-free unit spatial lookups.
    plot_unit_head: Vec<UnitId>,
    plot_unit_tail: Vec<UnitId>,
    occupied: BitSet,
    unit_prev: Vec<UnitId>,
    unit_next: Vec<UnitId>,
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

    pub(crate) fn notify(&mut self, player: PlayerId, notice: crate::Notice) {
        if self.recipient == Some(player) {
            self.notices.push(notice);
        }
    }

    pub(crate) fn observe(&mut self, outcome: crate::Observation) {
        if let Some(trace) = &mut self.trace {
            trace.push(outcome);
        }
    }

    #[cfg(test)]
    pub(crate) fn trace(&self) -> &[crate::Observation] {
        self.trace
            .as_deref()
            .expect("start trace before inspecting a simulation step")
    }
    #[cfg(test)]
    pub(crate) fn take_trace(&mut self) -> Vec<crate::Observation> {
        std::mem::take(
            self.trace
                .as_mut()
                .expect("start trace before inspecting a simulation step"),
        )
    }
    #[cfg(test)]
    pub(crate) fn notices(&self) -> &[crate::Notice] {
        &self.notices
    }

    /// Start a command or a direct simulation step with one notice recipient.
    pub fn collect_notices_for(&mut self, player: PlayerId) {
        self.notices.clear();
        self.recipient = Some(player);
    }

    pub fn take_notices(&mut self) -> Vec<crate::Notice> {
        std::mem::take(&mut self.notices)
    }

    /// Copy only occupancy for a hypothetical turn. Forecasts have their
    /// own scratch and reports and never run discovery or contact effects.
    pub(crate) fn projection(&self) -> Self {
        Self {
            plot_count: self.plot_count,
            plot_unit_head: self.plot_unit_head.clone(),
            plot_unit_tail: self.plot_unit_tail.clone(),
            occupied: self.occupied.clone(),
            unit_prev: self.unit_prev.clone(),
            unit_next: self.unit_next.clone(),
            scratch: SearchScratch::new(self.plot_count),
            ..Self::default()
        }
    }
    /// Build a scenario without running gameplay effects. The first world
    /// borrow initializes the position index from the supplied state.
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
    /// Build occupancy for queries on a single snapshot.
    pub fn rebuild(state: &GameState) -> Self {
        let plot_count = state.board().plot_count();
        let unit_slots = state.units().slot_count();
        let mut rt = Self {
            plot_count,
            sight_paths: vec![Vec::new(); state.players().slot_count()],
            plot_unit_head: vec![UnitId::NONE; plot_count],
            plot_unit_tail: vec![UnitId::NONE; plot_count],
            occupied: BitSet::new(plot_count),
            unit_prev: vec![UnitId::NONE; unit_slots],
            unit_next: vec![UnitId::NONE; unit_slots],
            scratch: SearchScratch::new(plot_count),
            ..Self::default()
        };
        for (id, unit) in state.units().iter() {
            if !unit.plot.is_some() {
                continue;
            }
            // Only the cold rebuild can encounter a stack out of order.
            // Search this plot alone, keeping incremental appends O(1).
            let mut prev = rt.plot_unit_tail[unit.plot.index()];
            while prev.is_some() && state.arrival_order(prev) > state.arrival_order(id) {
                prev = rt.unit_prev[prev.index()];
            }
            rt.insert_after(id, unit.plot, prev);
        }
        rt
    }

    #[inline]
    fn ensure_unit_slot(&mut self, id: UnitId) {
        let idx = id.index();
        if idx >= self.unit_prev.len() {
            let new_len = (idx + 1).max(self.unit_prev.len() * 2).max(16);
            self.unit_prev.resize(new_len, UnitId::NONE);
            self.unit_next.resize(new_len, UnitId::NONE);
        }
    }

    #[inline]
    pub(crate) fn link_unit(&mut self, id: UnitId, plot: PlotId) {
        self.ensure_unit_slot(id);
        self.insert_after(id, plot, self.plot_unit_tail[plot.index()]);
    }

    #[inline]
    fn insert_after(&mut self, id: UnitId, plot: PlotId, prev: UnitId) {
        debug_assert_ne!(prev, id, "double-linking unit {id:?} onto {plot:?}");
        let next = if prev.is_some() {
            std::mem::replace(&mut self.unit_next[prev.index()], id)
        } else {
            std::mem::replace(&mut self.plot_unit_head[plot.index()], id)
        };
        self.unit_prev[id.index()] = prev;
        self.unit_next[id.index()] = next;
        if next.is_some() {
            self.unit_prev[next.index()] = id;
        } else {
            self.plot_unit_tail[plot.index()] = id;
        }
        self.occupied.insert(plot.index());
    }

    #[inline]
    pub(crate) fn unlink_unit(&mut self, id: UnitId, plot: PlotId) {
        let prev = self.unit_prev[id.index()];
        let next = self.unit_next[id.index()];
        if prev.is_some() {
            self.unit_next[prev.index()] = next;
        } else if self.plot_unit_head[plot.index()] == id {
            self.plot_unit_head[plot.index()] = next;
            if next.is_none() {
                self.occupied.remove(plot.index());
            }
        }
        if next.is_some() {
            self.unit_prev[next.index()] = prev;
        } else {
            self.plot_unit_tail[plot.index()] = prev;
        }
        self.unit_prev[id.index()] = UnitId::NONE;
        self.unit_next[id.index()] = UnitId::NONE;
    }

    /// Terrain, sites and portals as they stand, for every player.
    pub(crate) fn live_map(&self, rules: &CompiledRules, state: &GameState) -> &LiveMap {
        self.map
            .get_or_init(|| Arc::new(LiveMap::build(rules, state)))
    }

    /// Iterate units in order of arrival in O(k) time with zero allocations.
    #[inline]
    pub fn units_at(&self, plot: PlotId) -> impl Iterator<Item = UnitId> + '_ {
        let mut cur = self.plot_unit_head[plot.index()];
        std::iter::from_fn(move || {
            let id = cur.into_option()?;
            cur = self.unit_next[id.index()];
            Some(id)
        })
    }

    #[inline]
    pub fn has_any_unit(&self, plot: PlotId) -> bool {
        self.plot_unit_head[plot.index()].is_some()
    }

    #[inline]
    pub fn visible_units<'a>(&'a self, visible: &'a BitSet) -> impl Iterator<Item = UnitId> + 'a {
        self.occupied
            .intersection(visible)
            .flat_map(|i| self.units_at(PlotId::from_index(i)))
    }

    /// Also check the populated, rules-dependent navigation layers.
    pub fn verify_navigation(
        &self,
        rules: &CompiledRules,
        state: &GameState,
    ) -> Result<(), String> {
        if let Some(map) = self.map.get() {
            map.verify(rules, state)?;
        }
        self.nav.verify(rules, state, self)
    }

    /// Fast oracle check: verifies that incremental spatial tracking matches a fresh rebuild.
    pub fn verify_matches_rebuild(&self, state: &GameState) -> Result<(), String> {
        let fresh = Self::rebuild(state);
        if self.occupied != fresh.occupied {
            return Err("occupied plots drifted from live units".into());
        }
        for i in 0..self.plot_count {
            let p = PlotId::from_index(i);
            if !self.has_any_unit(p) && !fresh.has_any_unit(p) {
                continue;
            }
            if !self.units_at(p).eq(fresh.units_at(p))
                || self.plot_unit_tail[i] != fresh.plot_unit_tail[i]
            {
                let a: Vec<_> = self.units_at(p).collect();
                let b: Vec<_> = fresh.units_at(p).collect();
                return Err(format!(
                    "spatial index drift at {p:?}: live={a:?}, rebuilt={b:?}"
                ));
            }
        }
        Ok(())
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
        self.runtime.units_at(plot)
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
                recipient: self.recipient,
                notices: std::mem::take(&mut self.notices),
                trace: self.trace.take(),
                ..Self::rebuild(state)
            };
            self.mode = RuntimeMode::Setup;
        }
    }
}
