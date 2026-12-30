//! Trade routes use district refueling and tile costs independent of ordinary
//! movement points, military occupation, and open borders.
use super::{LAND_TRADE_RANGE, SEA_TRADE_RANGE};
use crate::movement::infrastructure::dual_domain;
use crate::movement::{
    portal_area::{Links, Terrain as Part},
    queue,
};
use c6_core::{CityId, EntityId, PlayerId, PlotId, RouteTier};
use c6_rules::{CompiledRules, Terrain};
use crate::state::{GameState, Player, PlayerKind};

// IsRouteAllowed checks these before consulting either directed edge.
// Even domestic routes require a revealed origin.
pub(super) fn endpoints_revealed(player: &Player, start: PlotId, goal: PlotId) -> bool {
    player.discovered.contains(start.index())
        && (player.kind != PlayerKind::Major || player.discovered.contains(goal.index()))
}

pub(super) fn water_allowed(rules: &CompiledRules, state: &GameState, player: &Player) -> bool {
    rules.embark_tech.is_some_and(|t| player.has_tech(t))
        || rules.trader_embark_tech.is_some_and(|t| player.has_tech(t))
        || crate::modifiers::has_flag(
            rules,
            state,
            c6_rules::RuleFlag::TraderEmbark,
            &crate::modifiers::EvalContext::for_player(player.id),
        )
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

pub(super) struct Search<'a> {
    state: &'a GameState,
    rules: &'a CompiledRules,
    player: &'a Player,
    origin: CityId,
    water: bool,
    sea_range: u32,
    restrict_land: bool,
    posts: Option<&'a [PlotId]>,
    labels: Vec<Label>,
    open: Vec<(u32, PlotId)>,
    portals: Option<Links>,
    result: Vec<PlotId>,
}

impl<'a> Search<'a> {
    pub fn new(
        rules: &'a CompiledRules,
        state: &'a GameState,
        actor: PlayerId,
        origin: CityId,
    ) -> Self {
        let player = state
            .players()
            .get(actor)
            .expect("owner of validated trader");
        let ctx = crate::modifiers::EvalContext::for_player(actor);
        let restrict_land =
            crate::modifiers::has_flag(rules, state, c6_rules::RuleFlag::NoForeignLandTrade, &ctx);
        let sea_range = SEA_TRADE_RANGE.saturating_add_signed(crate::modifiers::sum_i32(
            rules,
            state,
            c6_rules::TargetKind::Player,
            c6_rules::Channel::TradeWaterRange,
            &ctx,
        ));
        let water = water_allowed(rules, state, player);
        Self {
            state,
            rules,
            player,
            origin,
            water,
            sea_range,
            restrict_land,
            posts: None,
            labels: Vec::new(),
            open: Vec::new(),
            portals: None,
            result: Vec::new(),
        }
    }
    /// The economic planner can only use explored corridors. Real movement
    /// follows the owner's native visibility rules instead.
    pub(super) fn observed(mut self, posts: &'a [PlotId]) -> Self {
        self.posts = Some(posts);
        self
    }
    fn memory(&self, p: PlotId) -> Option<crate::state::RememberedPlot> {
        (self.posts.is_some() && !self.player.visible.contains(p.index()))
            .then(|| self.player.remembered[p.index()])
    }
    pub fn path(self) -> Vec<PlotId> {
        self.result
    }

    pub(super) fn take_path(&mut self) -> Vec<PlotId> {
        std::mem::take(&mut self.result)
    }

    pub fn find(&mut self, destination: CityId) -> Result<(), &'static str> {
        if self.origin == destination {
            return Err("cannot trade with the same city");
        }
        let actor = self.player.id;
        let start = self
            .state
            .cities()
            .get(self.origin)
            .ok_or("unknown origin")?
            .plot;
        let dest = self
            .state
            .cities()
            .get(destination)
            .ok_or("unknown destination city")?;
        if actor != dest.owner
            && (self.player.kind == PlayerKind::Major
                || self
                    .state
                    .players()
                    .get(dest.owner)
                    .is_some_and(|p| p.kind == PlayerKind::Major))
            && [actor, dest.owner].into_iter().any(|id| {
                self.state
                    .congress()
                    .outcome(crate::state::congress::Target::Trade(id))
                    == Some(false)
            })
        {
            return Err("international trade prohibited by Congress");
        }
        if actor != dest.owner
            && (!self.state.diplomacy().has_met(actor, dest.owner)
                || self.state.is_at_war(actor, dest.owner))
        {
            return Err("trade requires contact and peace");
        }
        if !endpoints_revealed(self.player, start, dest.plot) {
            return Err("city is undiscovered");
        }
        if self
            .state
            .trade_routes()
            .iter()
            .any(|(_, r)| r.origin == self.origin && r.destination == destination)
        {
            return Err("trade route already active");
        }
        // IsRouteAllowed is followed by HasAnyPath, which checks a
        // *forward* edge or a new TestPath. Only after that succeeds can
        // StartRoute reverse the opposite edge instead of the fresh path.
        if let Some(path) = self.state.trade_itinerary(self.origin, destination) {
            self.result.clear();
            self.result.extend_from_slice(path);
        } else {
            self.new_route(destination, start, dest.plot)?;
        }
        Ok(())
    }

    // PathValid reads combined revelation on every step into a tile.
    // Territory ownership cannot replace a survey for a major.
    fn revealed(&self, p: PlotId) -> bool {
        (self.posts.is_none() && self.player.kind != PlayerKind::Major)
            || self.player.discovered.contains(p.index())
    }

    fn tile(&self, p: PlotId) -> Option<Tile> {
        if !self.revealed(p) && self.state.cities().get(self.origin)?.plot != p {
            return None;
        }
        let b = self.state.board();
        let memory = self.memory(p);
        let t = memory.map_or_else(|| b.terrain(p), |m| m.terrain);
        if t == Terrain::Mountain || self.impassable(p, memory) {
            return None;
        }
        let (station, center, dual) = if let Some(m) = memory {
            let d = m
                .district_kind
                .is_some()
                .then(|| self.rules.district(m.district_kind));
            let center = d.is_some_and(|d| d.role == c6_rules::DistrictRole::Center);
            if center
                && m.owner()
                    .is_some_and(|id| self.state.is_at_war(self.player.id, id))
            {
                return None;
            }
            let station = m.district_city.filter(|_| d.is_some_and(|d| d.free_embark));
            (
                station,
                center,
                m.navigation & crate::state::RememberedPlot::NAVIGABLE_CENTER != 0
                    || super::crossing(self.rules, m),
            )
        } else {
            let center = self.state.city_at_plot(p);
            if center.is_some_and(|(_, c)| self.state.is_at_war(self.player.id, c.owner)) {
                return None;
            }
            let station = center.map(|(id, _)| id).or_else(|| {
                let district = self.state.districts().get(b.district(p)?)?;
                self.rules
                    .district(district.kind)
                    .free_embark
                    .then_some(district.city)
            });
            (
                station,
                center.is_some(),
                dual_domain(self.rules, self.state, p),
            )
        };
        let domain = if dual {
            Domain::Both
        } else if t.is_water() {
            if !self.water {
                return None;
            }
            Domain::Water
        } else {
            Domain::Land
        };
        // Trade::Movement checks the stored route even when pillaged.
        // Transportation efficiency separately excludes disabled tracks.
        let route = memory.map_or_else(|| b.route_tier(p), |m| m.route_tier());
        let feature = memory.map_or_else(|| b.feature(p), |m| m.feature);
        let surcharge = if center || domain == Domain::Both {
            0
        } else if route == RouteTier::Railroad {
            10
        } else if route != RouteTier::None || t.is_water() {
            50
        } else {
            100 * (1
                + u32::from(memory.map_or_else(|| b.is_hills(p), |m| m.hills))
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

    // The district identifies its city, but sight of an outlying Harbor
    // does not reveal changes to a post at the center. Match old reports
    // even if the unseen city no longer exists on the physical board.
    fn refuels(&self, id: CityId) -> bool {
        if id == self.origin {
            return true;
        }
        let city = self.state.cities().get(id);
        if let Some(posts) = self.posts
            && !city.is_some_and(|c| self.player.visible.contains(c.plot.index()))
        {
            return self
                .player
                .trading_post_reports
                .iter()
                .any(|&(city, plot)| {
                    city == id
                        && super::remembered_post(self.rules, self.state, self.player, plot)
                            == Some(id)
                })
                || posts.iter().any(|&plot| {
                    super::remembered_post(self.rules, self.state, self.player, plot) == Some(id)
                });
        }
        city.is_some_and(|c| super::active_post(self.state, c, self.player.id))
    }

    fn impassable(&self, p: PlotId, memory: Option<crate::state::RememberedPlot>) -> bool {
        let b = self.state.board();
        memory.map_or_else(
            || b.blocked_feature(p),
            |m| m.feature == c6_rules::Feature::Ice || b.landmark(p).is_some_and(|s| s.impassable),
        )
    }

    fn entrance(&self, p: PlotId) -> bool {
        let b = self.state.board();
        if let Some(m) = self.memory(p) {
            return m.improvement.is_some()
                && self.rules.improvement(m.improvement).tunnel
                && !m.improvement_pillaged;
        }
        b.improvement(p)
            .is_some_and(|k| self.rules.improvement(k).tunnel)
            && !b.is_improvement_pillaged(p)
    }

    fn portal_links(&self) -> Links {
        let b = self.state.board();
        let visible = self.posts.map(|_| &self.player.visible);
        let mut links = Links::default();
        // A live route may bridge an undiscovered range to a known exit.
        // A forecast instead needs evidence for the whole connection.
        let terrain = |p: PlotId| {
            if visible.is_some() && !self.revealed(p) {
                return Part::Other;
            }
            let memory = self.memory(p);
            let t = memory.map_or_else(|| b.terrain(p), |m| m.terrain);
            if t.is_water() {
                Part::Other
            } else if t == Terrain::Mountain || self.impassable(p, memory) {
                Part::Barrier {
                    mountain: t == Terrain::Mountain,
                    tunnel: self.entrance(p),
                }
            } else {
                Part::Entrance
            }
        };
        if visible.is_some() {
            let sources = self
                .player
                .discovered
                .iter_ones()
                .map(PlotId::from_index)
                .filter(|&p| self.entrance(p));
            links.build(self.rules, b, sources, visible, terrain, |p| {
                self.revealed(p)
            });
        } else {
            let sources = b.mountain_changes().filter_map(|(p, kind, active)| {
                (active && self.rules.improvement(kind).tunnel && self.entrance(p)).then_some(p)
            });
            links.build(self.rules, b, sources, None, terrain, |p| self.revealed(p));
        }
        links
    }

    /// HasNewPath is a fresh movement test in the sender's direction.
    /// Only after passing that test does FindNewPath prefer the reverse
    /// edge. A planner may use that edge only when it can inspect it all.
    pub(super) fn new_route(
        &mut self,
        destination: CityId,
        start: PlotId,
        goal: PlotId,
    ) -> Result<(), &'static str> {
        self.fresh(destination, start, goal)?;
        if let Some(reverse) = self.state.trade_itinerary(destination, self.origin)
            && (self.posts.is_none()
                || reverse
                    .iter()
                    .all(|p| self.player.visible.contains(p.index())))
        {
            self.result.clear();
            self.result.extend(reverse.iter().rev().copied());
        }
        Ok(())
    }

    pub(super) fn trace(
        &mut self,
        destination: CityId,
        start: PlotId,
        goal: PlotId,
    ) -> Result<(), &'static str> {
        // A physical itinerary may span hidden terrain. Observed offers
        // and AI path checks always work from the player's own survey.
        if self.posts.is_none() {
            if let Some(path) = self.state.trade_itinerary(self.origin, destination) {
                self.result.clear();
                self.result.extend_from_slice(path);
                return Ok(());
            }
            if let Some(reverse) = self.state.trade_itinerary(destination, self.origin) {
                self.result.clear();
                self.result.extend(reverse.iter().rev().copied());
                return Ok(());
            }
        }
        self.fresh(destination, start, goal)
    }

    pub(super) fn fresh(
        &mut self,
        destination: CityId,
        start: PlotId,
        goal: PlotId,
    ) -> Result<(), &'static str> {
        self.result.clear();
        if !self.revealed(goal) {
            return Err("city is undiscovered");
        }
        let g = self.state.board().geometry();
        // XP2 keeps a short land refuel at embark districts, then caps
        // remaining range on entry to each strictly land tile.
        let restricted = self.restrict_land && !self.player.cities.contains(&destination);
        let land = if restricted { 3 } else { LAND_TRADE_RANGE };
        self.labels.clear();
        self.labels.resize(g.plot_count(), UNSEEN);
        self.open.clear();
        self.labels[start.index()] = Label {
            cost: 0,
            remaining: land,
            parent: PlotId::NONE,
        };
        if self.portals.is_none() {
            self.portals = Some(self.portal_links());
        }
        let portals = self.portals.as_ref().unwrap();
        // Trade::Movement installs a null heuristic. A portal can make a
        // geographically longer approach much cheaper than the direct path.
        self.open.push((0, start));
        while let Some((_, p)) = self.open.pop() {
            if p == goal {
                let mut cursor = goal;
                while cursor != PlotId::NONE {
                    self.result.push(cursor);
                    cursor = self.labels[cursor.index()].parent;
                }
                self.result.reverse();
                return Ok(());
            }
            let Some(src) = self.tile(p) else { continue };
            let prev = self.labels[p.index()];
            let refill = src.station.is_some_and(|id| self.refuels(id));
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
                // XP2 Trade::Movement checks danger on entry, and only when
                // neither axis coincides with the target city.
                let Some(dst) = self.tile(n) else { continue };
                if dst.hazardous {
                    let to = g.coord(n);
                    let target = g.coord(goal);
                    if to.x != target.x && to.y != target.y {
                        continue;
                    }
                }
                let hard = matches!(
                    (src.domain, dst.domain),
                    (Domain::Land, Domain::Water) | (Domain::Water, Domain::Land)
                );
                if hard && src.station.is_none() && dst.station.is_none() {
                    continue;
                }
                let amount = if refill {
                    match dst.domain {
                        Domain::Land => land,
                        Domain::Water => self.sea_range,
                        Domain::Both => land.max(self.sea_range),
                    }
                } else if src.station == Some(destination) {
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
                self.labels[n.index()] = Label {
                    cost,
                    remaining,
                    parent: p,
                };
                Self::enqueue(&mut self.open, n, cost, old);
            }
        }
        Err("no trade path within range")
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
            let index = queue::insertion(open, (cost, cost), |&(c, _)| (c, c));
            open.insert(index, (cost, plot));
        }
    }
}
