//! Snapshot-local indexes. Clones share computed entries until the first edit.
//! An unobserved map needs no maintenance during generation.
use super::GameState;
use c6_core::{BitSet, CityId, EntityId, PlayerId, PlotId, UnitId};
use std::sync::{Arc, OnceLock};

#[derive(Default, Clone)]
pub(super) struct Cache(OnceLock<Arc<Derived>>);

// Storage and initialization history are never part of simulation identity.
impl PartialEq for Cache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for Cache {}
impl std::fmt::Debug for Cache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Derived")
    }
}
// A copy-on-write fork can advance through the same local tick values.
struct Branch(u64);
impl Branch {
    fn new() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}
impl Clone for Branch {
    fn clone(&self) -> Self {
        Self::new()
    }
}

#[derive(Clone)]
pub(crate) struct Derived {
    branch: Branch,
    pub(crate) tick: u64,
    pub(crate) diplomacy: u64,
    pub(crate) terrain: u64,
    blocks: Vec<u64>,
    pub(crate) tile_tick: Vec<u64>,
    pub(crate) player_tick: Vec<u64>,
    pub(crate) city_tick: Vec<u64>,
    units: Arc<UnitIndex>,
    pub(crate) floods: crate::economy::trade::Floods,
    pub(crate) neighbors: Vec<OnceLock<Vec<(CityId, u32)>>>,
    pub(crate) supply: Vec<[OnceLock<Arc<[crate::economy::luxuries::Supply; 64]>>; 2]>,
    tiles: OnceLock<Arc<Vec<crate::economy::TileDerived>>>,

    pub(crate) sites: Vec<OnceLock<Arc<crate::economy::sites::Sites>>>,
    pub(crate) parts: Vec<OnceLock<Arc<crate::economy::CityParts>>>,
    pub(crate) effects: crate::modifiers::Effects,
}
pub(super) enum Change {
    Tile(PlotId),
    UnitStats(PlotId),
    Climate,
    Congress,
    Player(PlayerId),
    City(CityId),
    Workers(CityId),
    CityStatus(CityId),
    Unit {
        id: UnitId,
        from: Option<PlotId>,
        to: Option<PlotId>,
    },
    Relations(PlayerId, PlayerId),
    Trade(PlayerId),
    Posts,
    Cities,
}

impl Derived {
    pub(crate) fn branch(&self) -> u64 {
        self.branch.0
    }
    pub(crate) fn changed_plots(&self, since: u64) -> impl Iterator<Item = PlotId> + '_ {
        self.blocks
            .iter()
            .enumerate()
            .filter(move |(_, t)| **t > since)
            .flat_map(move |(block, _)| {
                let first = block * 64;
                self.tile_tick[first..(first + 64).min(self.tile_tick.len())]
                    .iter()
                    .enumerate()
                    .filter(move |(_, t)| **t > since)
                    .map(move |(i, _)| PlotId::from_index(first + i))
            })
    }
}
impl GameState {
    pub(crate) fn derived(&self) -> &Derived {
        self.derived.0.get_or_init(|| {
            Arc::new(Derived {
                branch: Branch::new(),
                tick: 0,
                diplomacy: 0,
                terrain: 0,
                blocks: vec![0; self.board().plot_count().div_ceil(64)],
                sites: vec![OnceLock::new(); self.cities().slot_count()],
                parts: vec![OnceLock::new(); self.cities().slot_count()],
                tiles: OnceLock::new(),
                effects: crate::modifiers::Effects::new(
                    self.players().slot_count(),
                    self.cities().slot_count(),
                ),
                tile_tick: vec![0; self.board().plot_count()],
                player_tick: vec![0; self.players().slot_count()],
                city_tick: vec![0; self.cities().slot_count()],
                units: Arc::new(UnitIndex::new(self)),
                floods: Default::default(),
                neighbors: vec![OnceLock::new(); self.cities().slot_count()],
                supply: vec![Default::default(); self.players().slot_count()],
            })
        })
    }

    pub(crate) fn tile(&self, p: PlotId) -> &crate::economy::TileDerived {
        &self
            .derived()
            .tiles
            .get_or_init(|| Arc::new(vec![Default::default(); self.board.plot_count()]))[p.index()]
    }

    pub(super) fn changed(&mut self, change: Change) {
        if let Some(d) = self.derived.0.get_mut()
            && matches!(
                change,
                Change::Player(_) | Change::City(_) | Change::Tile(_)
            )
        {
            let d = Arc::make_mut(d);
            match change {
                Change::Tile(p) => {
                    d.floods.tile(self.board.geometry(), p);
                    for cell in &mut d.sites {
                        if cell.get().is_some_and(|sites| {
                            self.board.geometry().distance(sites.center, p) <= 5
                        }) {
                            cell.take();
                        }
                    }
                }
                Change::Player(id) => {
                    for cell in &mut d.sites {
                        if cell.get().is_some_and(|sites| sites.owner == id) {
                            cell.take();
                        }
                    }
                }
                Change::City(id) if id.is_some() => {
                    if d.sites.len() <= id.index() {
                        d.sites.resize_with(id.index() + 1, OnceLock::new);
                    }
                    d.sites[id.index()].take();
                }
                _ => {}
            }
            if let Some(tiles) = d.tiles.get_mut() {
                let tiles = Arc::make_mut(tiles);
                let geom = self.board.geometry();
                let mut clear = |p: PlotId| tiles[p.index()] = Default::default();
                match change {
                    Change::Tile(p) => {
                        let radius = self.content.compiled().modifiers.plot_radius;
                        for n in geom.neighborhood(p, radius) {
                            clear(n);
                        }
                    }
                    Change::City(id) => {
                        if let Some(c) = self.cities.get(id) {
                            for &p in &c.territory {
                                clear(p);
                            }
                        }
                    }
                    Change::Player(id) => {
                        if let Some(player) = self.players.get(id) {
                            for &city in &player.cities {
                                if let Some(c) = self.cities.get(city) {
                                    for &p in &c.territory {
                                        clear(p);
                                        // Adjacent foreign tiles can receive forestry and appeal.
                                        for n in geom
                                            .neighbors_raw(p)
                                            .into_iter()
                                            .filter_map(PlotId::into_option)
                                        {
                                            if self.board.owner(n) != Some(id) {
                                                clear(n);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        self.derived.changed(change);
    }
    /// Iterate units in order of arrival in O(k) time with zero allocations.
    #[inline]
    pub fn units_at(&self, plot: PlotId) -> impl Iterator<Item = UnitId> + '_ {
        let units = &self.derived().units;
        let mut cur = units.plot_unit_head[plot.index()];
        std::iter::from_fn(move || {
            let id = cur.into_option()?;
            cur = units.unit_next[id.index()];
            Some(id)
        })
    }

    #[inline]
    pub fn has_any_unit(&self, plot: PlotId) -> bool {
        self.derived().units.plot_unit_head[plot.index()].is_some()
    }

    #[inline]
    pub fn visible_units<'a>(&'a self, visible: &'a BitSet) -> impl Iterator<Item = UnitId> + 'a {
        self.derived()
            .units
            .occupied
            .intersection(visible)
            .flat_map(|i| self.units_at(PlotId::from_index(i)))
    }
}
#[derive(Clone)]
struct UnitIndex {
    /// Doubly-linked intrusive list per plot for O(1) allocation-free unit spatial lookups.
    plot_unit_head: Vec<UnitId>,
    plot_unit_tail: Vec<UnitId>,
    occupied: BitSet,
    unit_prev: Vec<UnitId>,
    unit_next: Vec<UnitId>,
}
impl UnitIndex {
    fn new(state: &GameState) -> Self {
        let plot_count = state.board().plot_count();
        let unit_slots = state.units().slot_count();
        let mut rt = Self {
            plot_unit_head: vec![UnitId::NONE; plot_count],
            plot_unit_tail: vec![UnitId::NONE; plot_count],
            occupied: BitSet::new(plot_count),
            unit_prev: vec![UnitId::NONE; unit_slots],
            unit_next: vec![UnitId::NONE; unit_slots],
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
}

impl Cache {
    pub(super) fn warm(&self) -> bool {
        self.0.get().is_some()
    }
    pub(super) fn changed(&mut self, change: Change) {
        let Some(d) = self.0.get_mut() else { return };
        let d = Arc::make_mut(d);
        d.tick += 1;
        let tick = d.tick;
        let mut mark = |p: PlotId| {
            d.tile_tick[p.index()] = tick;
            d.blocks[p.index() / 64] = tick;
        };
        let touch = |v: &mut Vec<u64>, i: usize| {
            if i == PlayerId::NONE.index() {
                return;
            }
            if i >= v.len() {
                v.resize(i + 1, 0);
            }
            v[i] = tick;
        };
        use Change::*;
        if !matches!(
            change,
            Unit { .. } | UnitStats(_) | Workers(_) | CityStatus(_)
        ) {
            for pair in &mut d.supply {
                for cell in pair {
                    cell.take();
                }
            }
        }
        if matches!(change, Relations(..) | Posts | Cities | Climate) {
            d.floods = Default::default();
        }

        match change {
            Unit { .. } | UnitStats(_) | CityStatus(_) => {}
            Workers(id) => {
                d.parts[id.index()].take();
            }
            Player(id) => {
                for cell in &mut d.parts {
                    if cell.get().is_some_and(|p| p.owner == id) {
                        cell.take();
                    }
                }
            }
            _ => {
                if let City(id) = change
                    && id.is_some()
                    && id.index() >= d.parts.len()
                {
                    d.parts.resize_with(id.index() + 1, OnceLock::new);
                }
                for cell in &mut d.parts {
                    cell.take();
                }
            }
        }
        match change {
            Tile(p) => {
                mark(p);
                d.terrain = tick;
            }
            UnitStats(p) => mark(p),
            Player(id) => {
                d.effects.player_changed(id);
                touch(&mut d.player_tick, id.index());
            }
            Workers(id) | CityStatus(id) => touch(&mut d.city_tick, id.index()),
            Posts => {}
            Cities => {
                d.neighbors.resize_with(d.city_tick.len(), OnceLock::new);
                for cell in &mut d.neighbors {
                    cell.take();
                }
            }
            Trade(id) => touch(&mut d.player_tick, id.index()),
            City(id) => {
                d.effects.city_changed(id);
                touch(&mut d.city_tick, id.index());
            }
            Climate | Congress => {
                for site in &mut d.sites {
                    site.take();
                }
                d.tiles.take();
            }
            Relations(a, b) => {
                d.diplomacy = tick;
                for site in &mut d.sites {
                    site.take();
                }
                d.tiles.take();
                for id in [a, b] {
                    if id.is_some() {
                        d.effects.player_changed(id);
                        touch(&mut d.player_tick, id.index());
                    }
                }
            }
            Unit { id, from, to } => {
                let units = Arc::make_mut(&mut d.units);
                if let Some(p) = from.filter(|p| p.is_some()) {
                    units.unlink_unit(id, p);
                    mark(p);
                }
                if let Some(p) = to.filter(|p| p.is_some()) {
                    units.link_unit(id, p);
                    mark(p);
                }
            }
        }
    }
}
