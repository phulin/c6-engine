//! Trade routes use district refueling and tile costs independent of ordinary
//! movement points, military occupation, and open borders.
use super::{LAND_TRADE_RANGE, SEA_TRADE_RANGE};
use crate::movement::infrastructure::dual_domain;
use crate::movement::{
    portal_area::{Links, Terrain as Part},
    queue,
};
use crate::state::{GameState, Player, PlayerKind};
use c6_core::{BitSet, CityId, EntityId, PlayerId, PlotId, RouteTier};
use c6_rules::Terrain;
use std::cell::OnceCell;
use std::sync::{Arc, Mutex};

// IsRouteAllowed checks these before consulting either directed edge.
// Even domestic routes require a revealed origin.
pub(super) fn endpoints_revealed(player: &Player, start: PlotId, goal: PlotId) -> bool {
    player.discovered.contains(start.index())
        && (player.kind != PlayerKind::Major || player.discovered.contains(goal.index()))
}

pub(super) fn water_allowed(state: &GameState, player: &Player) -> bool {
    let rules = state.rules();
    rules.embark_tech.is_some_and(|t| player.has_tech(t))
        || rules.trader_embark_tech.is_some_and(|t| player.has_tech(t))
        || crate::modifiers::Evaluation::for_player(state, player.id)
            .has_flag(c6_rules::RuleFlag::TraderEmbark)
}

#[derive(Clone, Copy, PartialEq)]
enum Domain {
    Land,
    Water,
    Both,
}

#[derive(Clone, Copy)]
struct Tile {
    domain: Domain,
    station: Option<CityId>,
    hazardous: bool,
    cost: u32,
}

#[derive(Clone, Copy)]
struct Label {
    cost: u32,
    remaining: u32,
    parent: PlotId,
}
const UNSEEN: Label = Label {
    cost: u32::MAX,
    remaining: 0,
    parent: PlotId::NONE,
};

/// Live terrain as one player's traders cross it. PathValid treats every
/// plot as visible, and only asks whether a major has revealed it.
pub(super) struct Map<'a> {
    pub(super) state: &'a GameState,
    pub(super) player: &'a Player,
    water: bool,
    sea_range: u32,
    /// Each tile is resolved on first use. None within is impassable.
    tiles: Vec<OnceCell<Option<Tile>>>,
    portals: OnceCell<Links>,
}

impl Map<'_> {
    // PathValid reads combined revelation on every step into a tile.
    // Territory ownership cannot replace a survey for a major.
    fn revealed(&self, p: PlotId) -> bool {
        self.player.kind != PlayerKind::Major || self.player.discovered.contains(p.index())
    }

    fn tile(&self, p: PlotId) -> Option<Tile> {
        *self.tiles[p.index()].get_or_init(|| {
            if self.revealed(p) {
                self.resolve(p)
            } else {
                None
            }
        })
    }

    fn resolve(&self, p: PlotId) -> Option<Tile> {
        let b = self.state.board();
        let t = b.terrain(p);
        if t == Terrain::Mountain || b.blocked_feature(p) {
            return None;
        }
        let center = self.state.city_at_plot(p);
        if center.is_some_and(|(_, c)| self.state.is_at_war(self.player.id, c.owner)) {
            return None;
        }
        let station = center.map(|(id, _)| id).or_else(|| {
            let district = self.state.districts().get(b.district(p)?)?;
            self.state
                .rules()
                .district(district.kind)
                .free_embark
                .then_some(district.city)
        });
        let domain = if dual_domain(self.state, p) {
            Domain::Both
        // Trade::Movement checks the city's valid domains for crossings
        // and refueling. PathCost still prices the physical coast below.
        } else if t.is_water() && !b.submerged_land_domain.contains(p.index()) {
            if !self.water {
                return None;
            }
            Domain::Water
        } else {
            Domain::Land
        };
        // Trade::Movement checks the stored route even when pillaged.
        // Transportation efficiency separately excludes disabled tracks.
        let route = b.route_tier(p);
        let feature = b.feature(p);
        let surcharge = if center.is_some() || domain == Domain::Both {
            0
        } else if route == RouteTier::Railroad {
            10
        } else if route != RouteTier::None || t.is_water() {
            50
        } else {
            100 * (1
                + u32::from(b.is_hills(p))
                + b.landmark(p)
                    .map_or_else(|| feature.movement_surcharge(), |s| u32::from(s.surcharge)))
        };
        Some(Tile {
            domain,
            station,
            hazardous: b.feature_danger(p, feature) > 0,
            cost: 100 + surcharge,
        })
    }

    fn refuels(&self, origin: CityId, id: CityId) -> bool {
        id == origin
            || self
                .state
                .cities()
                .get(id)
                .is_some_and(|c| super::active_post(self.state, c, self.player.id))
    }

    fn entrance(&self, p: PlotId) -> bool {
        let b = self.state.board();
        b.improvement(p)
            .is_some_and(|k| self.state.rules().improvement(k).tunnel)
            && !b.is_improvement_pillaged(p)
    }

    // A route may bridge an undiscovered range to a known exit.
    fn portal_links(&self) -> Links {
        let b = self.state.board();
        let mut links = Links::default();
        let terrain = |p: PlotId| {
            let t = b.terrain(p);
            if t.is_water() {
                Part::Other
            } else if b.is_impassable(p) {
                Part::Barrier {
                    tunnel: self.entrance(p),
                }
            } else {
                Part::Entrance
            }
        };
        let sources = b.mountain_changes().filter_map(|(p, kind, active)| {
            (active && self.state.rules().improvement(kind).tunnel && self.entrance(p)).then_some(p)
        });
        links.build(self.state.rules(), b, sources, terrain, |p| {
            self.revealed(p)
        });
        links
    }
}

/// Trade::Movement installs a null heuristic, so searches from one city
/// expand the same plots in the same order whatever their destination.
/// Later destinations resume where the previous one stopped. Two rules do
/// name the destination, and any plot where they could apply is noted.
/// Immutable snapshots can share a partially expanded flood. Forking copies
/// the frontier only when one sibling needs to expand it further.
#[derive(Default)]
pub(crate) struct Floods(Mutex<Vec<Arc<Flood>>>);
impl Clone for Floods {
    fn clone(&self) -> Self {
        Self(Mutex::new(self.0.lock().unwrap().clone()))
    }
}
impl Floods {
    pub(crate) fn invalidate(&mut self, actor: PlayerId) {
        self.0.get_mut().unwrap().retain(|f| f.actor != actor);
    }

    // Roads change only the cost of entering a tile. If no search even
    // enqueued it, changing that cost cannot affect the frontier. A rejected
    // hazard is already recorded independently of its entry cost.
    pub(crate) fn price_changed(&mut self, p: PlotId) {
        self.0.get_mut().unwrap().retain_mut(|f| {
            if f.detours
                .as_ref()
                .is_some_and(|d| d.visited.contains(p.index()))
            {
                Arc::make_mut(f).detours = None;
            }
            f.labels[p.index()].cost == u32::MAX || Arc::make_mut(f).rewind(p)
        });
    }

    pub(crate) fn tile(&mut self, g: &c6_core::HexGeometry, p: PlotId, viewer: Option<PlayerId>) {
        self.0.get_mut().unwrap().retain(|f| {
            let visited = |p: PlotId| {
                f.closed.contains(p.index())
                    || f.detours
                        .as_ref()
                        .is_some_and(|d| d.visited.contains(p.index()))
            };
            // Only the discovering player's routes gain access to a plot.
            viewer.is_some_and(|id| id != f.actor)
                || !visited(p)
                    && !g
                        .neighbors_raw(p)
                        .into_iter()
                        .any(|n| n.is_some() && visited(n))
        });
    }
}
#[derive(Default, Clone)]
pub(super) struct Flood {
    actor: PlayerId,
    water: bool,
    sea_range: u32,
    key: Option<(CityId, bool)>,
    start: PlotId,
    land: u32,
    labels: Vec<Label>,
    open: Vec<(u32, PlotId)>,
    closed: BitSet,
    // First enqueue order, including labels subsequently decreased.
    entered: Vec<PlotId>,
    frontiers: Vec<Frontier>,
    /// Rejected plots that a destination on either axis would allow.
    hazards: Vec<(PlotId, u32)>,
    /// Districts left without refueling, except on the way to their city.
    stations: Vec<(CityId, u32)>,
    detours: Option<Box<Detours>>,
}

// Only open labels can still change. Closed labels are immutable, and
// the order of equal scores in the open list is part of XP2's answer.
#[derive(Clone)]
struct Frontier {
    entered: usize,
    hazards: usize,
    stations: usize,
    open: Vec<(PlotId, Label)>,
}

// A destination-specific search can visit plots outside the shared flood.
// Keep only its answer (including failures) and the union of those visits.
#[derive(Clone)]
struct Detours {
    visited: BitSet,
    paths: Vec<(CityId, PlotId, Option<Arc<[PlotId]>>)>,
}

impl Flood {
    fn begin(&mut self, map: &Map<'_>, origin: CityId, start: PlotId, restricted: bool) {
        let count = map.state.board().plot_count();
        self.key = Some((origin, restricted));
        self.actor = map.player.id;
        self.water = map.water;
        self.sea_range = map.sea_range;
        self.start = start;
        self.land = if restricted { 3 } else { LAND_TRADE_RANGE };
        self.labels.clear();
        self.labels.resize(count, UNSEEN);
        self.labels[start.index()] = Label {
            cost: 0,
            remaining: self.land,
            parent: PlotId::NONE,
        };
        self.open.clear();
        self.open.push((0, start));
        if self.closed.len() == count {
            self.closed.clear();
        } else {
            self.closed = BitSet::new(count);
        }
        self.entered.clear();
        self.frontiers.clear();
        self.hazards.clear();
        self.stations.clear();
        self.detours = None;
    }

    // Resume before the first insertion whose price changed. An earlier
    // queue may already contain plots closed later, so restore those labels
    // (including pre-decrease costs) as well as removing newer discoveries.
    fn rewind(&mut self, plot: PlotId) -> bool {
        let Some(index) = self.entered.iter().position(|&p| p == plot) else {
            return false;
        };
        let keep = self.frontiers.partition_point(|f| f.entered <= index);
        self.frontiers.truncate(keep);
        let Some(frontier) = self.frontiers.last() else {
            return false;
        };
        for p in self.entered.drain(frontier.entered..) {
            self.labels[p.index()] = UNSEEN;
            self.closed.remove(p.index());
        }
        self.open.clear();
        for &(p, label) in &frontier.open {
            self.labels[p.index()] = label;
            self.closed.remove(p.index());
            self.open.push((label.cost, p));
        }
        self.hazards.truncate(frontier.hazards);
        self.stations.truncate(frontier.stations);
        true
    }

    /// Whether the plots expanded so far differ from a search for this city.
    fn depends_on(&self, map: &Map<'_>, destination: CityId, goal: PlotId) -> bool {
        let g = map.state.board().geometry();
        let to = g.coord(goal);
        // Only expansions cheaper than the goal could change its path.
        // In particular, leaving the destination center never matters.
        // An unreachable goal retains MAX and checks the entire flood.
        let limit = self.labels[goal.index()].cost;
        self.stations
            .iter()
            .any(|&(id, cost)| id == destination && cost < limit)
            || self
                .hazards
                .iter()
                .take_while(|&&(_, cost)| cost < limit)
                .any(|&(p, _)| {
                    let at = g.coord(p);
                    at.x == to.x || at.y == to.y
                })
    }

    // Leaving a destination's own harbor can grant three steps. Until
    // this point the queues are identical, unless a hazard on the city's
    // row or column already changed entry. Keep XP2's exact tie order.
    fn reach_shared(&mut self, map: &mut Map<'_>, goal: PlotId, single: &mut Self) -> bool {
        while !self.closed.contains(goal.index()) {
            let Some(&(cost, p)) = self.open.last() else {
                return false;
            };
            if p != self.start
                && let Some(id) = map.tile(p).and_then(|tile| tile.station)
                && let Some(city) = map.state.cities().get(id)
                && cost < self.labels[city.plot.index()].cost
                && !map.refuels(self.key.unwrap().0, id)
                && !self.depends_on(map, id, city.plot)
                && map.tile(city.plot).is_some()
            {
                single.key = self.key;
                single.start = self.start;
                single.land = self.land;
                single.labels.clone_from(&self.labels);
                single.closed.clone_from(&self.closed);
                single.open.clone_from(&self.open);
                self.detour(map, id, city.plot, single);
            }
            self.open.pop();
            self.closed.insert(p.index());
            self.expand(map, p, goal, None);
            // Space snapshots by discoveries so short searches pay no copy cost.
            if self.entered.len() >= (self.frontiers.len() + 1) * 128 && !self.open.is_empty() {
                self.frontiers.push(Frontier {
                    entered: self.entered.len(),
                    hazards: self.hazards.len(),
                    stations: self.stations.len(),
                    open: self
                        .open
                        .iter()
                        .map(|&(_, q)| (q, self.labels[q.index()]))
                        .collect(),
                });
            }
        }
        true
    }

    fn detour(
        &mut self,
        map: &mut Map<'_>,
        destination: CityId,
        goal: PlotId,
        single: &mut Self,
    ) -> Option<Arc<[PlotId]>> {
        let path = single
            .reach(map, goal, destination)
            .then(|| Arc::from(single.path(goal)));
        let detours = self.detours.get_or_insert_with(|| {
            Box::new(Detours {
                visited: BitSet::new(single.closed.len()),
                paths: Vec::new(),
            })
        });
        detours.visited.union_with(&single.closed);
        // Unexpanded labels also participate in the queue's tie order.
        for &(_, p) in &single.open {
            detours.visited.insert(p.index());
        }
        detours.paths.push((destination, goal, path.clone()));
        path
    }

    fn reach(&mut self, map: &mut Map<'_>, goal: PlotId, destination: CityId) -> bool {
        while let Some((_, p)) = self.open.pop() {
            self.closed.insert(p.index());
            if p == goal {
                return true;
            }
            self.expand(map, p, goal, Some(destination));
        }
        false
    }

    fn expand(&mut self, map: &mut Map<'_>, p: PlotId, goal: PlotId, destination: Option<CityId>) {
        let (origin, restricted) = self.key.unwrap();
        // A trader can leave a city its owner has never revealed.
        let src = if p == self.start {
            map.resolve(p)
        } else {
            map.tile(p)
        };
        let Some(src) = src else { return };
        let state = map.state;
        let g = state.board().geometry();
        let prev = self.labels[p.index()];
        let refill = src.station.is_some_and(|id| map.refuels(origin, id));
        let station = src.station.filter(|_| !refill);
        if destination.is_none()
            && let Some(id) = station
            && !self.stations.iter().any(|&(city, _)| city == id)
        {
            self.stations.push((id, prev.cost));
        }
        // An exhausted station still matters to depends_on above. Only
        // a refill or destination-specific departure can extend its range.
        if prev.remaining == 0 && !refill && (station.is_none() || station != destination) {
            return;
        }
        let portals = map.portals.get_or_init(|| map.portal_links());
        for n in g
            .neighbors_raw(p)
            .into_iter()
            .filter_map(PlotId::into_option)
            .chain(portals.exits(p).iter().copied())
        {
            let old = self.labels[n.index()].cost;
            if prev.cost + 100 >= old {
                continue;
            }
            let Some(dst) = map.tile(n) else { continue };
            let hard = matches!(
                (src.domain, dst.domain),
                (Domain::Land, Domain::Water) | (Domain::Water, Domain::Land)
            );
            if hard && src.station.is_none() && dst.station.is_none() {
                continue;
            }
            // XP2 keeps a short land refuel at embark districts, then caps
            // remaining range on entry to each strictly land tile.
            let amount = if refill {
                match dst.domain {
                    Domain::Land => self.land,
                    Domain::Water => map.sea_range,
                    Domain::Both => self.land.max(map.sea_range),
                }
            } else if station.is_some() && station == destination {
                3
            } else {
                0
            };
            let range = if amount > 0 {
                amount
            } else if hard || (restricted && dst.domain == Domain::Land) {
                prev.remaining.min(1)
            } else {
                prev.remaining
            };
            let Some(remaining) = range.checked_sub(1) else {
                continue;
            };
            let cost = prev.cost + dst.cost + if hard && amount == 0 { 10000 } else { 0 };
            if cost >= old {
                continue;
            }
            // XP2 Trade::Movement checks danger on entry, and only when
            // neither axis coincides with the target city.
            if dst.hazardous {
                if destination.is_none() {
                    self.hazards.push((n, prev.cost));
                    continue;
                }
                let (to, target) = (g.coord(n), g.coord(goal));
                if to.x != target.x && to.y != target.y {
                    continue;
                }
            }
            if destination.is_none() && old == u32::MAX {
                self.entered.push(n);
            }
            self.labels[n.index()] = Label {
                cost,
                remaining,
                parent: p,
            };
            enqueue(&mut self.open, n, cost, old);
        }
    }

    fn path(&self, goal: PlotId) -> Vec<PlotId> {
        let mut path = Vec::new();
        let mut cursor = goal;
        while cursor != PlotId::NONE {
            path.push(cursor);
            cursor = self.labels[cursor.index()].parent;
        }
        path.reverse();
        path
    }
}

fn enqueue(open: &mut Vec<(u32, PlotId)>, plot: PlotId, cost: u32, old: u32) {
    if old != u32::MAX {
        // Non-negative edge costs and a null heuristic guarantee the
        // cheaper predecessor was visited before this node closed.
        let index = open
            .iter()
            .position(|&(_, p)| p == plot)
            .expect("improved open plot");
        open[index].0 = cost;
        queue::decrease(open, index, cost, |e| e.0);
    } else {
        let index = queue::insertion(open, (cost, cost), |entry| entry.0);
        open.insert(index, (cost, plot));
    }
}

/// Eligibility only needs existence. Defer walking the flood or copying an
/// itinerary until someone needs the actual plots.
pub(super) enum Itinerary<'a> {
    Forward(&'a [PlotId]),
    Reverse(&'a [PlotId]),
    Shared(Arc<Flood>, PlotId),
    Detour(Arc<[PlotId]>),
}

impl Itinerary<'_> {
    pub(super) fn plots(self) -> Vec<PlotId> {
        match self {
            Self::Forward(path) => path.to_vec(),
            Self::Reverse(path) => path.iter().rev().copied().collect(),
            Self::Shared(flood, goal) => flood.path(goal),
            Self::Detour(path) => path.to_vec(),
        }
    }
}

/// All trade paths of one player in one state. Reuse it across cities:
/// the terrain is shared, and so are searches from the same origin.
pub struct Search<'a> {
    pub(super) map: Map<'a>,
    restrict_land: bool,
    single: Flood,
}

impl<'a> Search<'a> {
    pub fn new(state: &'a GameState, actor: PlayerId) -> Self {
        let player = state
            .players()
            .get(actor)
            .expect("owner of validated trader");
        let ctx = crate::modifiers::Evaluation::for_player(state, actor);
        let restrict_land = ctx.has_flag(c6_rules::RuleFlag::NoForeignLandTrade);
        let sea_range = SEA_TRADE_RANGE.saturating_add_signed(ctx.sum_i32(
            c6_rules::TargetKind::Player,
            c6_rules::Channel::TradeWaterRange,
        ));
        Self {
            map: Map {
                state,
                player,
                water: water_allowed(state, player),
                sea_range,
                tiles: vec![OnceCell::new(); state.board().plot_count()],
                portals: OnceCell::new(),
            },
            restrict_land,
            single: Flood::default(),
        }
    }

    /// Fresh movement test, independent of active itineraries, capacity,
    /// contact and Congress. Enemy centers still block physical movement.
    pub fn connected(&mut self, origin: CityId, destination: CityId) -> bool {
        origin != destination
            && self.map.player.cities.contains(&origin)
            && self
                .map
                .state
                .cities()
                .get(destination)
                .is_some_and(|c| self.fresh(origin, destination, c.plot).is_ok())
    }

    pub fn can_establish(&mut self, trader: c6_core::UnitId, destination: CityId) -> bool {
        super::origin(self.map.state, self.map.player.id, trader)
            .is_ok_and(|origin| self.find(origin, destination).is_ok())
    }

    /// CanStartRoute, apart from the trader and capacity.
    pub(super) fn find(
        &mut self,
        origin: CityId,
        destination: CityId,
    ) -> Result<Itinerary<'_>, &'static str> {
        if origin == destination {
            return Err("cannot trade with the same city");
        }
        let state = self.map.state;
        let actor = self.map.player.id;
        let start = state.cities().get(origin).ok_or("unknown origin")?.plot;
        let dest = state
            .cities()
            .get(destination)
            .ok_or("unknown destination city")?;
        if actor != dest.owner
            && (self.map.player.kind == PlayerKind::Major
                || state
                    .players()
                    .get(dest.owner)
                    .is_some_and(|p| p.kind == PlayerKind::Major))
            && [actor, dest.owner].into_iter().any(|id| {
                state
                    .congress()
                    .outcome(crate::state::congress::Target::Trade(id))
                    == Some(false)
            })
        {
            return Err("international trade prohibited by Congress");
        }
        if actor != dest.owner
            && (!state.diplomacy().has_met(actor, dest.owner) || state.is_at_war(actor, dest.owner))
        {
            return Err("trade requires contact and peace");
        }
        if !endpoints_revealed(self.map.player, start, dest.plot) {
            return Err("city is undiscovered");
        }
        if state
            .trade_routes()
            .iter()
            .any(|(_, r)| r.origin == origin && r.destination == destination)
        {
            return Err("trade route already active");
        }
        self.route(origin, destination, dest.plot)
    }

    /// IsRouteAllowed is followed by HasAnyPath, which checks a *forward*
    /// edge or a new TestPath. Only after that succeeds can StartRoute
    /// reverse the opposite edge instead of the fresh path. Returns
    /// whether the graph already held the forward edge.
    pub(super) fn route(
        &mut self,
        origin: CityId,
        destination: CityId,
        goal: PlotId,
    ) -> Result<Itinerary<'_>, &'static str> {
        let state = self.map.state;
        if let Some(path) = state.trade_itinerary(origin, destination) {
            return Ok(Itinerary::Forward(path));
        }
        let fresh = self.fresh(origin, destination, goal)?;
        Ok(state
            .trade_itinerary(destination, origin)
            .map_or(fresh, Itinerary::Reverse))
    }

    /// Refresh and settlement accept either stored direction without retesting.
    pub(super) fn trace(
        &mut self,
        origin: CityId,
        destination: CityId,
        goal: PlotId,
    ) -> Result<Vec<PlotId>, &'static str> {
        let state = self.map.state;
        if let Some(path) = state.trade_itinerary(origin, destination) {
            return Ok(path.to_vec());
        }
        if let Some(path) = state.trade_itinerary(destination, origin) {
            return Ok(Itinerary::Reverse(path).plots());
        }
        self.fresh(origin, destination, goal).map(Itinerary::plots)
    }

    pub(super) fn fresh(
        &mut self,
        origin: CityId,
        destination: CityId,
        goal: PlotId,
    ) -> Result<Itinerary<'_>, &'static str> {
        if !self.map.revealed(goal) {
            return Err("city is undiscovered");
        }
        let start = self
            .map
            .state
            .cities()
            .get(origin)
            .ok_or("unknown origin")?
            .plot;
        let restricted = self.restrict_land && !self.map.player.cities.contains(&destination);
        let mut floods = self.map.state.derived().floods.0.lock().unwrap();
        let index = floods
            .iter()
            .position(|f| f.key == Some((origin, restricted)) && f.actor == self.map.player.id)
            .unwrap_or_else(|| {
                floods.push(Arc::default());
                floods.len() - 1
            });
        let flood = &mut floods[index];
        if flood.key.is_none()
            || flood.start != start
            || flood.water != self.map.water
            || flood.sea_range != self.map.sea_range
        {
            Arc::make_mut(flood).begin(&self.map, origin, start, restricted);
        }
        let found = flood.closed.contains(goal.index())
            || Arc::make_mut(flood).reach_shared(&mut self.map, goal, &mut self.single);
        if !flood.depends_on(&self.map, destination, goal) {
            return found
                .then(|| Itinerary::Shared(flood.clone(), goal))
                .ok_or("no trade path within range");
        }
        if let Some((_, _, path)) = flood.detours.as_ref().and_then(|d| {
            d.paths
                .iter()
                .find(|(id, p, _)| *id == destination && *p == goal)
        }) {
            return path
                .clone()
                .map(Itinerary::Detour)
                .ok_or("no trade path within range");
        }
        // A hostile city center is impassable even with destination refueling.
        if self.map.tile(goal).is_none() {
            return Err("no trade path within range");
        }
        self.single.begin(&self.map, origin, start, restricted);
        Arc::make_mut(flood)
            .detour(&mut self.map, destination, goal, &mut self.single)
            .map(Itinerary::Detour)
            .ok_or("no trade path within range")
    }
}

#[cfg(test)]
#[path = "path_tests.rs"]
mod tests;
