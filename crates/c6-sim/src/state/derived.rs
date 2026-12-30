//! Snapshot-local indexes. Clones share computed entries until the first edit.
//! An unobserved map needs no maintenance during generation.
use super::GameState;
use c6_core::{BitSet, CityId, EntityId, PlayerId, PlotId, UnitId};
use std::sync::{Arc, OnceLock};

#[derive(Default, Clone)]
pub(super) struct Cache(OnceLock<Arc<Derived>>, Vec<Change>);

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
    pub(crate) neighbors: Vec<OnceLock<Vec<(CityId, u32)>>>,
    pub(crate) supply: Vec<[OnceLock<Arc<[crate::economy::luxuries::Supply; 64]>>; 2]>,
    tiles: OnceLock<Arc<Vec<crate::economy::TileDerived>>>,

    pub(crate) sites: Vec<OnceLock<Arc<crate::economy::sites::Sites>>>,
    pub(crate) parts: Vec<OnceLock<Arc<crate::economy::CityParts>>>,
    pub(crate) effects: crate::modifiers::Effects,
}
#[derive(Clone, Copy)]
pub(super) enum Change {
    Kind(UnitId),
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
            // During bootstrap the later phases read earlier ones through
            // ordinary GameState accessors. Publish the completed store once.
            let mut work = self.clone();
            work.derived = Cache::default();
            work.derived
                .0
                .set(Arc::new(Derived {
                    branch: Branch::new(),
                    tick: 0,
                    diplomacy: 0,
                    economy: 0,
                    blocks: vec![0; self.board().plot_count().div_ceil(64)],
                    sites: vec![OnceLock::new(); self.cities().slot_count()],
                    parts: vec![OnceLock::new(); self.cities().slot_count()],
                    tiles: OnceLock::new(),
                    effects: Default::default(),
                    tile_tick: vec![0; self.board().plot_count()],
                    player_tick: vec![0; self.players().slot_count()],
                    city_tick: vec![0; self.cities().slot_count()],
                    units: Arc::new(UnitIndex::new(self)),
                    floods: Default::default(),
                    neighbors: vec![OnceLock::new(); self.cities().slot_count()],
                    supply: vec![Default::default(); self.players().slot_count()],
                }))
                .ok();
            work.rebuild(true, &[]);
            work.derived.0.take().unwrap()
        })
    }
    fn derived_mut(&mut self) -> &mut Derived {
        Arc::make_mut(self.derived.0.get_mut().unwrap())
    }

    pub(super) fn settle(&mut self) {
        if self.derived.1.is_empty() {
            return;
        }
        let mut changes = std::mem::take(&mut self.derived.1);
        if self.derived.warm() {
            self.rebuild(false, &changes);
        }
        changes.clear();
        self.derived.1 = changes;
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
                        if let Some(sites) = cell.get_mut()
                            && self.board.geometry().distance(sites.center, p) <= 5
                        {
                            Arc::make_mut(sites).tile_changed(self.board.geometry(), p);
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
        if !matches!(
            change,
            Change::Unit { .. } | Change::UnitStats(_) | Change::CityStatus(_)
        ) {
            self.1.push(change);
        }
        if matches!(change, Change::Kind(_)) {
            return;
        }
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
        // Trade, regional buildings, opponents and tile values may affect
        // scoring outside the owning city. Local balances use city_tick.
        if !matches!(change, Workers(_) | CityStatus(_)) {
            d.economy = tick;
        }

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
            }
            UnitStats(p) => mark(p),
            Player(id) => {
                touch(&mut d.player_tick, id.index());
                d.supply.resize_with(d.player_tick.len(), Default::default);
            }
            Workers(id) | CityStatus(id) => touch(&mut d.city_tick, id.index()),
            Kind(_) | Posts => {}
            Cities => {
                d.neighbors.resize_with(d.city_tick.len(), OnceLock::new);
                for cell in &mut d.neighbors {
                    cell.take();
                }
            }
            Trade(id) => touch(&mut d.player_tick, id.index()),
            City(id) => {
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
