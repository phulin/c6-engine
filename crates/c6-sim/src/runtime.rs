//! Derived runtime caches and reusable search buffers (`SimRuntime`).
//!
//! Completely external to `GameState` (never serialized), kept synchronized
//! strictly via `WorldMut`'s `DeltaLog`. Cloning `GameState` never leaks
//! runtime tracking state, and `verify_matches_rebuild` checks equivalence in O(N).

use crate::movement::navigation::LiveMap;
use c6_core::{BitMask64, BitSet, EntityId, PlayerId, PlotId, UnitId};
use c6_rules::CompiledRules;
use c6_state::{Delta, DeltaLog, DirtyMask, GameState};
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
    pub(crate) sight_changes: Vec<crate::visibility::units::Change>,
    pub(crate) spotted: Vec<UnitId>,
    pub(crate) seen_changes: Vec<PlotId>,
    map_changes: Vec<PlotId>,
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
            sight_changes: Vec::new(),
            spotted: Vec::new(),
            seen_changes: Vec::new(),
            map_changes: Vec::new(),
            segment: Vec::new(),
            sight_buf: BitSet::new(plot_count),
            detection_buf: BitSet::new(plot_count),
            contacts: Vec::with_capacity(8),
        }
    }
}

/// Non-serializable derived indexes owned by `Simulator`.
#[derive(Clone, Debug)]
pub struct SimRuntime {
    pub(crate) camp_map: Option<crate::world::barbarians::CampMap>,
    /// Shared by every player and by forks until one of them changes it.
    /// Built by the first movement query, then updated with every sync.
    map: OnceLock<Arc<LiveMap>>,
    pub(crate) nav: crate::movement::navigation::Navigation,
    plot_count: usize,
    /// Multiplicity of unobstructed sight paths by player and plot. Empty rows
    /// are rebuilt lazily after snapshot loading or a structural change.
    pub(crate) unit_sight: Vec<Option<crate::visibility::units::Source>>,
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
    pub fn rebuild(state: &GameState) -> Self {
        let plot_count = state.board().plot_count();
        let unit_slots = state.units().slot_count();
        let mut rt = Self {
            camp_map: None,
            map: OnceLock::new(),
            nav: Default::default(),
            plot_count,
            unit_sight: Vec::new(),
            sight_paths: vec![Vec::new(); state.players().slot_count()],
            plot_unit_head: vec![UnitId::NONE; plot_count],
            plot_unit_tail: vec![UnitId::NONE; plot_count],
            occupied: BitSet::new(plot_count),
            unit_prev: vec![UnitId::NONE; unit_slots],
            unit_next: vec![UnitId::NONE; unit_slots],
            scratch: SearchScratch::new(plot_count),
        };
        for (id, unit) in state.units().iter() {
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

    /// Incrementally synchronize derived spatial indexes from `WorldMut`'s `DeltaLog`.
    /// Idempotent: advances `deltas`'s spatial cursor so each delta is applied exactly once.
    pub fn sync_spatial(
        &mut self,
        rules: &CompiledRules,
        state: &GameState,
        deltas: &mut DeltaLog,
    ) {
        let mut changed = std::mem::take(&mut self.scratch.map_changes);
        changed.clear();
        for &delta in deltas.take_unsynced_spatial() {
            self.nav.invalidate(&delta);
            changed.extend(LiveMap::affected(&delta));
            match delta {
                Delta::FullRebuild => {
                    *self = Self::rebuild(state);
                    return;
                }
                Delta::UnitSpawned { id, plot, .. } => {
                    self.link_unit(id, plot);
                }
                Delta::UnitMoved { id, from, to, .. } => {
                    self.unlink_unit(id, from);
                    self.link_unit(id, to);
                }
                Delta::UnitRemoved { id, plot, .. } => {
                    self.unlink_unit(id, plot);
                }
                _ => {}
            }
        }
        // The state already holds the outcome of the entire batch.
        if let Some(map) = self.map.get_mut() {
            changed.sort_unstable();
            changed.dedup();
            changed.retain(|&p| map.stale(rules, state, p));
            if !changed.is_empty() {
                Arc::make_mut(map).refresh(rules, state, &changed);
            }
        }
        self.scratch.map_changes = changed;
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

    /// Collect a 64-bit mask of players whose visibility needs refresh from a batch of deltas.
    /// Zero heap allocations.
    pub fn dirty_visibility_mask(
        &self,
        state: &GameState,
        deltas: &DeltaLog,
    ) -> c6_core::BitMask64 {
        let (paths, memory) = self.sight_updates(state, deltas);
        BitMask64(paths.0 | memory.0)
    }

    /// Only changes to sight sources and obstructions need path updates.
    /// A change to ownership or infrastructure also updates the memory of
    /// stationary observers who can see the affected tile.
    pub(crate) fn sight_updates(
        &self,
        state: &GameState,
        deltas: &DeltaLog,
    ) -> (BitMask64, BitMask64) {
        self.sight_updates_with_rules(c6_rules::stock_rules().0, state, deltas)
    }

    pub(crate) fn sight_updates_with_rules(
        &self,
        rules: &CompiledRules,
        state: &GameState,
        deltas: &DeltaLog,
    ) -> (BitMask64, BitMask64) {
        if !deltas.dirty().has(DirtyMask::VISIBILITY) {
            return (BitMask64::EMPTY, BitMask64::EMPTY);
        }
        let mut memory = BitMask64::EMPTY;
        let mut all = false;
        let mut mask = c6_core::BitMask64::EMPTY;
        for &d in deltas.pending_sight() {
            match d {
                Delta::PlotChanged { plot } | Delta::DistrictChanged { plot, .. } => {
                    for (id, player) in state.players().iter() {
                        if player.alive && player.visible.contains(plot.index()) {
                            if self
                                .sight_paths
                                .get(id.index())
                                .is_none_or(|paths| paths.len() != self.plot_count)
                            {
                                mask.insert(id.index());
                            } else {
                                memory.insert(id.index());
                            }
                        }
                    }
                }
                Delta::SightOriginChanged { plot, .. } => {
                    // District height can change the eye of a unit, patrol or
                    // spy, but never an intervening blocker. Every existing
                    // source sees its origin. New sources carry their own delta.
                    for (id, p) in state.players().iter() {
                        if p.alive
                            && (p.visible.contains(plot.index())
                                || self
                                    .sight_paths
                                    .get(id.index())
                                    .is_none_or(|row| row.len() != self.plot_count))
                        {
                            mask.insert(id.index());
                        }
                    }
                }
                Delta::FullRebuild | Delta::SightGeometryChanged { .. } => {
                    all = true;
                    break;
                }
                Delta::SharedSightChanged { viewer, .. } => {
                    mask.insert(viewer.index());
                }
                Delta::UnitSpawned { owner, .. }
                | Delta::UnitMoved { owner, .. }
                | Delta::UnitRemoved { owner, .. }
                | Delta::CityFounded { owner, .. }
                | Delta::CityRemoved { owner, .. }
                | Delta::CityTerritoryChanged { owner, .. }
                | Delta::CityBuildingsChanged { owner, .. }
                | Delta::PlotSightChanged { owner, .. }
                | Delta::SpyPlaced { owner, .. }
                | Delta::SightChanged { owner }
                | Delta::EspionageChanged { player: owner } => {
                    if owner.is_some() {
                        mask.insert(owner.index());
                    }
                }
                Delta::PlayerResearchChanged { player } => {
                    mask.insert(player.index());
                    for (id, p) in state.players().iter() {
                        if p.alive
                            && p.kind == c6_state::PlayerKind::CityState
                            && state.suzerain(id) == Some(player)
                        {
                            mask.insert(id.index());
                        }
                    }
                }
                Delta::CityOwnerChanged {
                    old_owner,
                    new_owner,
                    ..
                } => {
                    mask.insert(old_owner.index());
                    mask.insert(new_owner.index());
                }
                Delta::DiplomacyChanged { a, b } => {
                    // An envoy tie can revoke vision from a third player.
                    if [a, b].iter().any(|&id| {
                        state
                            .players()
                            .get(id)
                            .is_some_and(|p| p.kind == c6_state::PlayerKind::CityState)
                    }) {
                        all = true;
                        break;
                    }
                    mask.insert(a.index());
                    mask.insert(b.index());
                }
                _ => {}
            }
        }
        if all {
            mask = c6_core::BitMask64::EMPTY;
            for (id, p) in state.players().iter() {
                if p.alive {
                    mask.insert(id.index());
                }
            }
        }
        let paths = crate::visibility::recipients(rules, state, mask);
        // Incremental sight changes only snapshot newly visible plots.
        // The same observer can also need a still-visible road or district.
        (paths, memory)
    }
}
