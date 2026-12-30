//! Simulator-owned indexes and reusable search storage.
use crate::movement::navigation::LiveMap;
use c6_core::{BitMask64, BitSet, EntityId, PlayerId, PlotId, UnitId};
use c6_rules::CompiledRules;
use c6_state::GameState;
use std::sync::{Arc, OnceLock};

/// Search storage is grown lazily, outside snapshots and the single-step hot path.
#[derive(Clone, Debug, Default)]
pub struct SearchScratch {
    pub(crate) paths: crate::movement::search::PathScratch,
    pub(crate) opening: Vec<(c6_core::CityId, crate::economy::OpeningYields)>,
    pub(crate) introductions: crate::visibility::contacts::Batch,
    /// Gameplay draws after each ordered spawn's sight and first contacts.
    #[cfg(feature = "native-replay")]
    pub spawn_draws: Vec<(UnitId, u32)>,

    pub(crate) spotted: Vec<UnitId>,

    pub(crate) segment: Vec<crate::movement::StepPlan>,
    pub sight_buf: BitSet,
    pub(crate) detection_buf: BitSet,
    pub contacts: Vec<(PlayerId, PlayerId)>,
}

impl SearchScratch {
    pub fn new(plot_count: usize) -> Self {
        Self {
            paths: Default::default(),
            opening: Vec::new(),
            introductions: Default::default(),
            #[cfg(feature = "native-replay")]
            spawn_draws: Vec::new(),

            spotted: Vec::new(),

            segment: Vec::new(),
            sight_buf: BitSet::new(plot_count),
            detection_buf: BitSet::new(plot_count),
            contacts: Vec::with_capacity(8),
        }
    }
}

/// Non-serializable derived indexes owned by `Simulator`.
#[derive(Clone, Debug, Default)]
pub struct SimRuntime {
    /// Reusable scenario contexts can be rebound to different snapshots.
    scenario: bool,
    pub(crate) output: c6_state::world_mut::Output,
    pub(crate) rules: Option<Arc<CompiledRules>>,
    pub(crate) camp_map: Option<crate::world::barbarians::CampMap>,
    /// Shared by every player and by forks until one of them changes it.
    /// Built by the first movement query, then updated on each plot edit.
    map: OnceLock<Arc<LiveMap>>,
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
    pub fn reports(&self) -> &c6_state::Reports {
        &self.output.reports
    }
    pub fn clear_reports(&mut self) {
        self.output.clear();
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
            scenario: true,
            ..Self::default()
        }
    }
    /// Attach the rules and reconstruct sight without running gameplay callbacks.
    pub fn live(state: &GameState, rules: Arc<CompiledRules>) -> Self {
        let mut rt = Self::rebuild(state);
        crate::visibility::hydrate(&rules, state, &mut rt);
        rt.rules = Some(rules);
        rt
    }
    /// Build occupancy for queries on a single snapshot.
    pub fn rebuild(state: &GameState) -> Self {
        let plot_count = state.board().plot_count();
        let unit_slots = state.units().slot_count();
        let mut rt = Self {
            scenario: false,
            output: Default::default(),
            rules: None,
            camp_map: None,
            map: OnceLock::new(),
            nav: Default::default(),
            plot_count,
            unit_sight: Vec::new(),
            cold: BitMask64::EMPTY,
            sight_paths: vec![Vec::new(); state.players().slot_count()],
            plot_unit_head: vec![UnitId::NONE; plot_count],
            plot_unit_tail: vec![UnitId::NONE; plot_count],
            occupied: BitSet::new(plot_count),
            unit_prev: vec![UnitId::NONE; unit_slots],
            unit_next: vec![UnitId::NONE; unit_slots],
            scratch: SearchScratch::new(plot_count),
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
    fn link_unit(&mut self, id: UnitId, plot: PlotId) {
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
    fn unlink_unit(&mut self, id: UnitId, plot: PlotId) {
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
/// Immutable paired view. Construction stays with the simulation so a query
/// cannot accidentally mix indexes from two different forks.
#[derive(Clone, Copy)]
pub struct World<'a> {
    pub(crate) rules: &'a CompiledRules,
    pub(crate) state: &'a GameState,
    pub(crate) runtime: &'a SimRuntime,
}
impl<'a> World<'a> {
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

use crate::{WorldMut, visibility};
use c6_state::reports::{AllianceSight, SightDistrict, SightTerrain};

impl c6_state::WorldSystems for SimRuntime {
    fn attach(&mut self, state: &GameState) {
        if self.scenario || self.plot_count == 0 {
            // Detached scenario builders can be reused between snapshots.
            let output = std::mem::take(&mut self.output);
            *self = Self::rebuild(state);
            self.output = output;
            self.scenario = true;
        }
    }
    fn invalidate_navigation(&mut self) {
        self.nav.reset();
    }
    fn output(&mut self) -> &mut c6_state::world_mut::Output {
        &mut self.output
    }
    fn placed(w: &mut WorldMut, id: UnitId, from: Option<PlotId>, to: PlotId, scout: bool) {
        let rt = w.systems_mut();
        rt.nav.reset();
        if let Some(old) = from.filter(|p| p.is_some()) {
            rt.unlink_unit(id, old);
        }
        rt.link_unit(id, to);
        let Some(r) = rt.rules.clone() else { return };
        let u = *w.unit(id);
        crate::engine::arrivals::arrive(&r, w, Some((id, u.owner)), from, to);
        visibility::units::unit(&r, w, u, from.is_some_and(|p| p.is_some()), true, scout);
    }
    fn removed(w: &mut WorldMut, u: c6_state::Unit) {
        let rt = w.systems_mut();
        rt.nav.reset();
        if u.plot.is_none() {
            return;
        }
        rt.unlink_unit(u.id, u.plot);
        let Some(r) = rt.rules.clone() else { return };
        crate::movement::zoc::release_after_removal(&r, w, u.kind, u.plot);
        visibility::units::unit(&r, w, u, true, false, false);
    }
    fn spy(
        w: &mut WorldMut,
        owner: PlayerId,
        index: u16,
        from: Option<PlotId>,
        to: Option<PlotId>,
    ) {
        let Some(r) = w.systems().rules.clone() else {
            return;
        };
        if let Some(plot) = to {
            crate::engine::arrivals::arrive(&r, w, None, from, plot);
        }
        visibility::units::spy(&r, w, owner, index, from, to);
    }
    fn terrain(w: &mut WorldMut, plot: PlotId, before: SightTerrain) {
        if let Some(r) = w.systems().rules.clone() {
            visibility::units::geometry::preserve(&r, w, plot, Some(before), None);
        }
    }
    fn district(w: &mut WorldMut, plot: PlotId, before: Option<SightDistrict>) {
        if let Some(r) = w.systems().rules.clone() {
            visibility::units::geometry::preserve(&r, w, plot, None, before);
        }
    }
    fn share(w: &mut WorldMut, donor: PlayerId, viewer: PlayerId, added: bool, blocker: bool) {
        if let Some(r) = w.systems().rules.clone() {
            visibility::units::share(&r, w, donor, viewer, added, blocker);
        }
    }
    fn alliance(
        w: &mut WorldMut,
        donor: PlayerId,
        viewer: PlayerId,
        before: AllianceSight,
        after: AllianceSight,
        blocker: bool,
    ) {
        let Some(r) = w.systems().rules.clone() else {
            return;
        };
        let enabled = || visibility::alliance_trait(&r, w.state(), donor, viewer);
        let added = after.resolve(enabled);
        if added != before.resolve(enabled) {
            Self::share(w, donor, viewer, added, blocker);
        }
    }
    fn ring(w: &mut WorldMut, plot: PlotId, owner: PlayerId, added: bool) {
        if let Some(r) = w.systems().rules.clone() {
            visibility::units::ring(&r, w, plot, owner, added);
        }
    }
    fn roster(w: &mut WorldMut) {
        if let Some(r) = w.systems().rules.clone() {
            visibility::refresh_all(&r, w);
        }
    }
    fn sight(w: &mut WorldMut, owner: PlayerId) {
        if let Some(r) = w.systems().rules.clone() {
            let mask = visibility::recipients(&r, w.state(), BitMask64::bit(owner.index()));
            visibility::refresh_changed(&r, w, mask, BitMask64::EMPTY);
        }
    }
    fn plot(w: &mut WorldMut, plot: PlotId) {
        let (s, rt) = w.split();
        rt.nav.reset();
        let Some(r) = rt.rules.clone() else { return };
        if let Some(map) = rt.map.get_mut()
            && map.stale(&r, s, plot)
        {
            Arc::make_mut(map).refresh(&r, s, &[plot]);
        }
        let mut viewers = BitMask64::EMPTY;
        for (pid, p) in s.players().iter() {
            if p.alive && p.visible.contains(plot.index()) {
                viewers.insert(pid.index());
            }
        }
        visibility::refresh_memory(&r, w, viewers, &[plot]);
    }
}
