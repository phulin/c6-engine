//! Trade routes use district refueling and tile costs independent of ordinary
//! movement points, military occupation, and open borders.
use super::{LAND_TRADE_RANGE, SEA_TRADE_RANGE};
use crate::movement::infrastructure::dual_domain;
use c6_core::{BitSet, CityId, EntityId, PlayerId, PlotId, RouteTier};
use c6_rules::{CompiledRules, Terrain};
use c6_state::{GameState, Player, PlayerKind};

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
    cost: u32,
    tunnel: bool,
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
    labels: Vec<Label>,
    open: Vec<((u32, u32), PlotId)>,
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
        let early = rules.trader_embark_tech;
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
        let water =
            crate::modifiers::has_flag(rules, state, c6_rules::RuleFlag::TraderEmbark, &ctx)
                || rules.embark_tech.is_some_and(|t| player.has_tech(t))
                || early.is_some_and(|t| player.has_tech(t));
        Self {
            state,
            rules,
            player,
            origin,
            water,
            sea_range,
            restrict_land,
            labels: Vec::new(),
            open: Vec::new(),
            result: Vec::new(),
        }
    }
    pub fn path(self) -> Vec<PlotId> {
        self.result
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
            && self.player.kind == c6_state::PlayerKind::Major
            && self
                .state
                .players()
                .get(dest.owner)
                .is_some_and(|p| p.kind == c6_state::PlayerKind::Major)
            && [actor, dest.owner].into_iter().any(|id| {
                self.state
                    .congress()
                    .outcome(c6_state::congress::Target::Trade(id))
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
        if !self.player.discovered.contains(start.index()) || !self.revealed(dest.plot) {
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
        self.trace(destination, start, dest.plot)
    }

    fn revealed(&self, p: PlotId) -> bool {
        self.player.kind != PlayerKind::Major
            || self.player.discovered.contains(p.index())
            || self.state.board().owner(p) == Some(self.player.id)
    }

    fn tile(&self, p: PlotId) -> Option<Tile> {
        if !self.revealed(p) {
            return None;
        }
        let b = self.state.board();
        let t = b.terrain(p);
        let tunnel = t == Terrain::Mountain;
        if b.blocked_feature(p) || (tunnel && !self.entrance(p)) {
            return None;
        }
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
        let domain = if dual_domain(self.rules, self.state, p) {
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
        let route = b.route_tier(p);
        let surcharge = if center.is_some() || tunnel || domain == Domain::Both {
            0
        } else if route == RouteTier::Railroad {
            10
        } else if route != RouteTier::None || t.is_water() {
            50
        } else {
            100 * (1
                + u32::from(b.is_hills(p))
                + b.landmark(p).map_or_else(
                    || b.feature(p).movement_surcharge(),
                    |s| u32::from(s.surcharge),
                ))
        };
        Some(Tile {
            domain,
            station,
            cost: 100 + surcharge,
            tunnel,
        })
    }

    fn entrance(&self, p: PlotId) -> bool {
        let b = self.state.board();
        b.improvement(p)
            .is_some_and(|k| self.rules.improvement(k).tunnel)
            && !b.is_improvement_pillaged(p)
    }

    fn exits(&self, start: PlotId) -> Vec<PlotId> {
        let b = self.state.board();
        let mut seen = BitSet::new(b.plot_count());
        let mut stack = vec![start];
        let mut exits = Vec::new();
        while let Some(p) = stack.pop() {
            if !seen.insert(p.index()) {
                continue;
            }
            if p != start && self.entrance(p) {
                exits.push(p);
            }
            stack.extend(
                b.geometry()
                    .neighbors_raw(p)
                    .into_iter()
                    .filter_map(PlotId::into_option)
                    .filter(|n| b.terrain(*n) == Terrain::Mountain && !seen.contains(n.index())),
            );
        }
        exits
    }

    pub(super) fn trace(
        &mut self,
        destination: CityId,
        start: PlotId,
        goal: PlotId,
    ) -> Result<(), &'static str> {
        self.result.clear();
        if let Some((_, r)) = self.state.trade_routes().iter().find(|(_, r)| {
            r.origin == destination && r.destination == self.origin && r.path.len() > 1
        }) {
            self.result.extend(r.path.iter().rev().copied());
            return Ok(());
        }
        let g = self.state.board().geometry();
        // XP2 keeps a short land refuel at embark districts, then caps
        // remaining range on entry to each strictly land tile.
        let restricted = self.restrict_land
            && self
                .state
                .cities()
                .get(destination)
                .is_some_and(|d| d.owner != self.player.id);
        let land = if restricted { 3 } else { LAND_TRADE_RANGE };
        self.labels.clear();
        self.labels.resize(g.plot_count(), UNSEEN);
        self.open.clear();
        self.labels[start.index()] = Label {
            cost: 0,
            remaining: land,
            parent: PlotId::NONE,
        };
        self.open.push(((100 * g.distance(start, goal), 0), start));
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
            let refill = src.station.is_some_and(|id| {
                id == self.origin
                    || self
                        .state
                        .cities()
                        .get(id)
                        .is_some_and(|c| super::active_post(self.state, c, self.player.id))
            });
            let exits = if src.tunnel {
                self.exits(p)
            } else {
                Vec::new()
            };
            for n in g
                .neighbors_raw(p)
                .into_iter()
                .filter_map(PlotId::into_option)
                .chain(exits)
            {
                let old = self.labels[n.index()].cost;
                if prev.cost + 100 >= old {
                    continue;
                }
                // XP2 Trade::Movement checks danger on entry, and only when
                // neither axis coincides with the target city.
                if self.state.board().landmark(n).is_some_and(|s| s.danger > 0) {
                    let to = g.coord(n);
                    let target = g.coord(goal);
                    if to.x != target.x && to.y != target.y {
                        continue;
                    }
                }
                let Some(dst) = self.tile(n) else { continue };
                let hard = matches!(
                    (src.domain, dst.domain),
                    (Domain::Land, Domain::Water) | (Domain::Water, Domain::Land)
                );
                if hard && src.station.is_none() && dst.station.is_none() {
                    continue;
                }
                let amount = if refill {
                    if dst.domain == Domain::Land {
                        land
                    } else {
                        self.sea_range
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
                let total = cost + 100 * g.distance(n, goal);
                self.enqueue(n, total, cost, old);
            }
        }
        Err("no trade path within range")
    }

    // Keep the cheapest entry at the back. XP2 inserts a new equal key
    // from the end nearest its total score (Pathfinder::Instance::AddToOpen).
    fn enqueue(&mut self, n: PlotId, total: u32, cost: u32, old: u32) {
        if old != u32::MAX
            && let Some(i) = self.open.iter().position(|&(_, p)| n == p)
        {
            self.open.remove(i);
        }
        let key = (total, cost);
        let from_high = match (self.open.first(), self.open.last()) {
            (Some(&((high, _), _)), Some(&((low, _), _))) => {
                total.abs_diff(high) < total.abs_diff(low)
            }
            _ => false,
        };
        let index = self
            .open
            .partition_point(|&(k, _)| k > key || (!from_high && k == key));
        self.open.insert(index, (key, n));
    }
}
