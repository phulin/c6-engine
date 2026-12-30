//! Snapshot-local indexes. Clones share computed entries until the first edit.
//! An unobserved map needs no maintenance during generation.
use super::GameState;
use c6_core::{BitSet, CityId, EntityId, PlayerId, PlotId, UnitId};
use std::sync::{Arc, OnceLock};

#[derive(Default, Clone)]
pub(super) struct Cache {
    values: OnceLock<Arc<Derived>>,
    pending: Vec<Change>,
}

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
    economy: u64,
    blocks: Vec<u64>,
    pub(crate) tile_tick: Vec<u64>,
    pub(crate) player_tick: Vec<u64>,
    pub(crate) city_tick: Vec<u64>,
    units: Arc<UnitIndex>,
    pub(crate) floods: crate::economy::trade::Floods,
    pub(crate) neighbors: Vec<Vec<(CityId, u32)>>,
    pub(crate) supply: Arc<Vec<[[crate::economy::luxuries::Supply; 64]; 2]>>,
    tiles: Arc<Vec<crate::economy::TileDerived>>,

    pub(crate) sites: Vec<Option<Arc<crate::economy::sites::Sites>>>,
    pub(crate) parts: Vec<Option<Arc<crate::economy::CityParts>>>,
    pub(crate) effects: crate::modifiers::Effects,
}
#[derive(Clone, Copy)]
pub(super) enum Change {
    Kind(UnitId),
    Account(PlayerId),
    Chart(PlotId),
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
        self.derived.values.get_or_init(|| {
            // During bootstrap the later phases read earlier ones through
            // ordinary GameState accessors. Publish the completed store once.
            let mut work = self.clone();
            work.derived = Cache::default();
            work.derived
                .values
                .set(Arc::new(Derived {
                    branch: Branch::new(),
                    tick: 0,
                    diplomacy: 0,
                    economy: 0,
                    blocks: vec![0; self.board().plot_count().div_ceil(64)],
                    sites: Vec::new(),
                    parts: Vec::new(),
                    tiles: Arc::new(vec![Default::default(); self.board().plot_count()]),
                    effects: Default::default(),
                    tile_tick: vec![0; self.board().plot_count()],
                    player_tick: vec![0; self.players().slot_count()],
                    city_tick: vec![0; self.cities().slot_count()],
                    units: Arc::new(UnitIndex::new(self)),
                    floods: Default::default(),
                    neighbors: Vec::new(),
                    supply: Default::default(),
                }))
                .ok();
            work.rebuild(true, &[]);
            work.derived.values.take().unwrap()
        })
    }
    fn derived_mut(&mut self) -> &mut Derived {
        Arc::make_mut(self.derived.values.get_mut().unwrap())
    }

    pub(super) fn settle(&mut self) {
        if self.derived.pending.is_empty() {
            return;
        }
        let mut changes = std::mem::take(&mut self.derived.pending);
        if self.derived.warm() {
            self.rebuild(false, &changes);
        }
        changes.clear();
        self.derived.pending = changes;
    }

    fn rebuild(&mut self, initial: bool, changes: &[Change]) {
        use Change::*;
        let mut all = initial;
        let mut players = Vec::new();
        let mut cities = Vec::new();
        let mut kinds = Vec::new();
        for &change in changes {
            match change {
                Relations(..) | Congress | Cities => all = true,
                Player(p) => players.push(p),
                City(c) => cities.push(c),
                Kind(u) => kinds.push(u),
                _ => {}
            }
        }
        if all || !players.is_empty() || !cities.is_empty() || !kinds.is_empty() {
            let effects = self.derived().effects.updated(
                self,
                |p| all || players.contains(&p),
                |c| all || cities.contains(&c),
                &kinds,
            );
            self.derived_mut().effects = effects;
        }

        if !initial && changes.iter().all(|c| matches!(c, Kind(_))) {
            return;
        }
        let r = self.content.compiled();
        let topology = initial || changes.iter().any(|c| matches!(c, Cities));
        let climate = changes.iter().any(|c| matches!(c, Climate));
        let trade = changes.iter().any(|c| matches!(c, Trade(_) | Posts));
        let global = all || climate;
        let changed: Vec<_> = changes
            .iter()
            .filter_map(|c| if let Tile(p) = c { Some(*p) } else { None })
            .collect();
        let geom = self.board().geometry();
        let mut plots = BitSet::new(self.board().plot_count());
        let mut mark = |p: PlotId| {
            if self.board().owner(p).is_some() {
                plots.insert(p.index());
            }
        };
        if global {
            for i in 0..self.board().plot_count() {
                mark(PlotId::from_index(i));
            }
        } else {
            for &p in &changed {
                for n in geom.neighborhood(p, r.modifiers.plot_radius) {
                    mark(n);
                }
            }
            for (id, c) in self.cities().iter() {
                if !players.contains(&c.owner) && !cities.contains(&id) {
                    continue;
                }
                for &p in &c.territory {
                    mark(p);
                    for n in geom
                        .neighbors_raw(p)
                        .into_iter()
                        .filter_map(PlotId::into_option)
                    {
                        if self.board().city_owner(n) != Some(id) {
                            mark(n);
                        }
                    }
                }
            }
        }
        // Appeal is an input to yields and district adjacency.
        for i in plots.iter_ones() {
            let appeal =
                crate::progression::parks::calculate_appeal(r, self, PlotId::from_index(i));
            Arc::make_mut(&mut self.derived_mut().tiles)[i].appeal = appeal;
        }
        for i in plots.iter_ones() {
            let tile = crate::economy::TileDerived::build(r, self, PlotId::from_index(i));
            Arc::make_mut(&mut self.derived_mut().tiles)[i] = tile;
        }

        let slots = self.cities().slot_count();
        let d = self.derived_mut();
        d.parts.resize(slots, None);
        d.sites.resize(slots, None);
        d.neighbors.resize_with(slots, Vec::new);
        for i in 0..slots {
            let id = CityId::from_index(i);
            let Some(c) = self.cities().get(id) else {
                let d = self.derived_mut();
                d.parts[i] = None;
                d.sites[i] = None;
                d.neighbors[i].clear();
                continue;
            };
            // Routes can depend on either endpoint. Regional buildings
            // and power can change production beyond the host city.
            if global
                || trade
                || !cities.is_empty()
                || !players.is_empty()
                || c.territory.iter().any(|p| plots.contains(p.index()))
                || changes
                    .iter()
                    .any(|ch| matches!(ch,Workers(city) if *city==id))
            {
                let part = crate::economy::build_parts(r, self, c);
                self.derived_mut().parts[i] = Some(Arc::new(part));
            }
        }

        for i in 0..slots {
            let id = CityId::from_index(i);
            let Some(c) = self.cities().get(id) else {
                continue;
            };
            let full = global || cities.contains(&id) || players.contains(&c.owner);
            if !full
                && !changed.iter().any(|&p| {
                    self.board().geometry().distance(c.plot, p) <= 5
                        || self.board().city_owner(p) == Some(id)
                })
            {
                continue;
            }
            let mut sites = self.derived_mut().sites[i].take();
            let c = self.cities().get(id).unwrap();
            let sites = sites
                .get_or_insert_with(|| Arc::new(crate::economy::sites::Sites::new(r, self, c)));
            Arc::make_mut(sites).update(self, c, full, &changed);
            self.derived_mut().sites[i] = Some(Arc::clone(sites));
        }
        if topology {
            for i in 0..slots {
                if let Some(c) = self.cities().get(CityId::from_index(i)) {
                    let neighbors = crate::diplomacy::loyalty::nearby(self, c);
                    self.derived_mut().neighbors[i] = neighbors;
                }
            }
        }
        if global || trade || !players.is_empty() || !cities.is_empty() || !changed.is_empty() {
            let mut supply = vec![
                [[crate::economy::luxuries::Supply::default(); 64]; 2];
                self.players().slot_count()
            ];
            for (id, p) in self.players().iter() {
                supply[id.index()] =
                    [false, true].map(|bonus| crate::economy::luxuries::count(r, self, p, bonus));
            }
            self.derived_mut().supply = Arc::new(supply);
        }
    }

    pub(crate) fn tile(&self, p: PlotId) -> &crate::economy::TileDerived {
        &self.derived().tiles[p.index()]
    }

    pub(super) fn changed(&mut self, change: Change) {
        if let Change::Tile(p) | Change::Chart(p) = change
            && let Some(d) = self.derived.values.get_mut()
        {
            Arc::make_mut(d).floods.tile(self.board.geometry(), p);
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
        self.values.get().is_some()
    }
    pub(super) fn changed(&mut self, change: Change) {
        if !matches!(
            change,
            Change::Unit { .. }
                | Change::UnitStats(_)
                | Change::CityStatus(_)
                | Change::Account(_)
                | Change::Chart(_)
        ) {
            self.pending.push(change);
        }
        if matches!(change, Change::Kind(_)) {
            return;
        }
        let Some(d) = self.values.get_mut() else {
            return;
        };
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
        // Trade, regional buildings, opponents and tile values may affect
        // scoring outside the owning city. Local balances use city_tick.
        if !matches!(change, Workers(_) | CityStatus(_)) {
            d.economy = tick;
        }

        if matches!(change, Relations(..) | Posts | Cities | Climate) {
            d.floods = Default::default();
        }

        match change {
            Tile(p) => {
                mark(p);
            }
            UnitStats(p) => mark(p),
            Player(id) | Trade(id) | Account(id) => touch(&mut d.player_tick, id.index()),
            Workers(id) | CityStatus(id) | City(id) => touch(&mut d.city_tick, id.index()),
            Chart(p) => mark(p),
            Kind(_) | Posts | Climate | Congress | Cities => {}
            Relations(a, b) => {
                d.diplomacy = tick;
                for id in [a, b] {
                    if id.is_some() {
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

/// Opaque validation keys. Revisions are local to a fork and never serialized.
#[derive(Default)]
pub struct SightRevision {
    branch: u64,
    tick: u64,
    actor: Option<PlayerId>,
    visible: BitSet,
}

#[derive(PartialEq, Eq)]
pub struct EconomyRevision {
    branch: u64,
    turn: u32,
    player: u64,
    cities: Vec<(CityId, u64)>,
    surroundings: u64,
}

impl GameState {
    pub fn economy_revision(&self, player: &super::Player) -> EconomyRevision {
        let d = self.derived();
        EconomyRevision {
            branch: d.branch(),
            turn: self.turn(),
            player: d.player_tick[player.id.index()],
            cities: player
                .cities
                .iter()
                .map(|&id| (id, d.city_tick[id.index()]))
                .collect(),
            surroundings: d.economy,
        }
    }
    /// Return only current sightings and tiles on which sight was lost.
    /// A new observer or relationship requires a full replacement.
    pub fn sight_changes(
        &self,
        actor: PlayerId,
        last: &mut SightRevision,
        changes: &mut BitSet,
    ) -> bool {
        let d = self.derived();
        let visible = &self.players().get(actor).unwrap().visible;
        let reset = last.branch != d.branch()
            || last.actor != Some(actor)
            || last.tick < d.diplomacy
            || changes.len() != visible.len();
        if reset {
            changes.clone_from(visible);
            last.visible.clone_from(visible);
        } else {
            changes.clear();
            for p in d.changed_plots(last.tick) {
                if visible.contains(p.index()) {
                    changes.insert(p.index());
                }
            }
            last.visible.replace_diff(visible, |i| {
                changes.insert(i);
            });
        }
        last.tick = d.tick;
        last.branch = d.branch();
        last.actor = Some(actor);
        reset
    }
}
impl std::fmt::Debug for SightRevision {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("SightRevision")
    }
}
