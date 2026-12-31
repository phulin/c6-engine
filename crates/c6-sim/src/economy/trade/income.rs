//! Origin and destination yields share the same route and modifier inputs
//! across previews, settlement and plunder.
use super::{active_post, path::Search};
use crate::modifiers::Evaluation;
use crate::movement::infrastructure::{bridge, canal};
use crate::state::{City, GameState};
use c6_core::{CityId, PlayerId, PlotId, RouteTier, Yields};
use c6_core::{Q8, TradeRouteId};
use c6_rules::{Channel, CompiledRules};
use std::collections::BTreeMap;

/// Prefer the actual itinerary, including when later infrastructure changes
/// make another path cheaper. For a preview, use the same search as dispatch.
pub fn route_yields(
    rules: &CompiledRules,
    state: &GameState,
    origin: CityId,
    destination: CityId,
) -> Yields {
    let (Some(orig), Some(dest)) = (state.cities().get(origin), state.cities().get(destination))
    else {
        return Yields::ZERO;
    };
    let path = if let Some(path) = state.trade_itinerary(origin, destination) {
        path
    } else {
        let mut search = Search::new(rules, state, orig.owner);
        if origin != destination
            && let Ok(path) = search.trace(origin, destination, dest.plot)
        {
            return origin_yields(rules, state, orig, dest, &path).hundredths();
        }
        &[]
    };
    origin_yields(rules, state, orig, dest, path).hundredths()
}

/// One route endpoint or the total for a city. Convert to hundredths
/// only at display boundaries, after accumulating all routes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RouteYieldsQ8 {
    pub food: i32,
    pub production: i32,
    pub gold: i32,
    pub science: i32,
    pub culture: i32,
    pub faith: i32,
}

impl RouteYieldsQ8 {
    pub fn hundredths(self) -> Yields {
        let display = |x: i32| (Q8(i64::from(x)).trunc_hundredths()) as i32;
        Yields {
            food: display(self.food),
            production: display(self.production),
            gold: display(self.gold),
            science: display(self.science),
            culture: display(self.culture),
            faith: display(self.faith),
        }
    }

    pub(super) fn plunder_value(self) -> i32 {
        self.gold + 2 * (self.food + self.production + self.science + self.culture + self.faith)
    }
}

pub(super) fn origin_yields(
    rules: &CompiledRules,
    state: &GameState,
    orig: &City,
    dest: &City,
    path: &[PlotId],
) -> RouteYieldsQ8 {
    price(rules, state, orig, Destination::Live(dest), path).1
}

#[derive(Clone, Copy)]
pub(super) enum Destination<'a> {
    Live(&'a City),
    Remembered(&'a super::ForeignMarket),
}

// Evaluate only the rows that belong to this pass. In particular, do not
// test a hidden city's predicates when its contribution is already frozen.
pub(super) fn sent(
    eval: Evaluation,
    market: Option<&super::ForeignMarket>,
    include: impl Fn(bool) -> bool,
) -> Yields {
    use c6_rules::ModifierOp::*;
    let rows = eval
        .catalog(c6_rules::TargetKind::City, Channel::TradeSent)
        .filter(|m| {
            let private = matches!(
                m.def.op,
                TradeProgressDifference(_) | PerDestinationImprovement(..)
            );
            include(private) && eval.active(m)
        });
    eval.sum_entries(
        rows,
        Channel::TradeSent,
        market.map(|m| (m.resources, m.specialties)),
    )
}

pub(super) fn price(
    rules: &CompiledRules,
    state: &GameState,
    orig: &City,
    dest: Destination,
    path: &[PlotId],
) -> (RouteYieldsQ8, RouteYieldsQ8, Yields) {
    let (mut base, district_gold, minor_offer, partner) = match dest {
        Destination::Live(city) => {
            let (base, gold, minor) = destination_terms(rules, state, orig, city);
            let mut eval = Evaluation::for_city(rules, state, orig.owner, orig.id);
            eval.plot = Some(city.plot);
            (base + sent(eval, None, |_| true), gold, minor, city.owner)
        }
        Destination::Remembered(m) => {
            let eval = Evaluation::for_trade(rules, state, orig, m.owner);
            (
                m.fixed + sent(eval, Some(m), |private| !private),
                m.district_gold,
                m.minor_offer,
                m.owner,
            )
        }
    };
    if let Some((category, offer)) = minor_offer
        && state
            .congress()
            .outcome(crate::state::congress::Target::CityStates(category))
            == Some(true)
    {
        base += offer + offer;
    }
    let (bonus, q8) = transport(rules, state, orig, path, district_gold);
    let rates = Rates::new(rules, state, orig, orig.owner != partner);
    let route = route_bonus(rules, state, orig, partner);
    if orig.owner != partner {
        base += international_origin(rules, state, orig);
    }
    (
        rates.apply(base, 0),
        rates.apply(base + route + bonus, q8),
        route,
    )
}

// Only the districts' gold receives the transport multiplier.
pub(super) fn destination_terms(
    rules: &CompiledRules,
    state: &GameState,
    orig: &City,
    dest: &City,
) -> (Yields, i32, Option<(c6_rules::CityStateCategory, Yields)>) {
    // GetNumDistrictsOfType requires completion, independent of pillage state.
    let domestic = orig.owner == dest.owner;
    let mut total = Yields::ZERO;
    for &did in &dest.districts {
        if let Some(d) = state.districts().get(did)
            && d.completed
        {
            let def = rules.district(d.kind);
            total += if domestic {
                def.trade_domestic_yields
            } else {
                def.trade_intl_yields
            };
        }
    }
    let district_gold = total.gold;
    if state
        .players()
        .get(orig.owner)
        .is_some_and(|p| p.leader == Some(c6_rules::Leader::Philip))
        && state.board().continent(orig.plot) != state.board().continent(dest.plot)
    {
        total += Yields::whole(0, 2, 6, 0, 0, 4);
    }
    let offer = route_modifiers(rules, state, dest, orig, Channel::TradeToOrigin);
    let mut minor_offer = None;
    if !domestic && let Some(kind) = state.players().get(dest.owner).and_then(|p| p.city_state) {
        use c6_rules::CityStateCategory::*;
        if state
            .players()
            .get(orig.owner)
            .is_some_and(|p| p.kind == crate::state::PlayerKind::Major)
        {
            let category = kind.category();
            let mut flat = offer;
            match category {
                Cultural => flat.culture += 100,
                Scientific => flat.science += 100,
                Religious => flat.faith += 100,
                Militaristic | Industrial => flat.production += 100,
                Trade => flat.gold += 200,
            }
            minor_offer = Some((category, flat));
        }
    } else {
        total += offer;
    }
    (total, district_gold, minor_offer)
}

// Manager::CalculateDestinationYieldsFromModifiers reads the origin
// bonus vector too. A potential route with ignorePath=true has no such
// vector, even when both partners are known to be allies.
// No foreign plot is needed for relations or policies. This also lets
// us re-evaluate those rows for the last observed owner in fog.
fn by_partner(
    rules: &CompiledRules,
    state: &GameState,
    orig: &City,
    partner: PlayerId,
    channel: Channel,
) -> Yields {
    let ctx = Evaluation::for_trade(rules, state, orig, partner);
    ctx.sum_yields(c6_rules::TargetKind::City, channel)
}

fn route_bonus(rules: &CompiledRules, state: &GameState, orig: &City, partner: PlayerId) -> Yields {
    let mut total = by_partner(rules, state, orig, partner, Channel::TradeRouteBonus);
    total.production += 100 * state.congress().member_trade(orig.owner, partner);
    if state
        .players()
        .get(partner)
        .is_some_and(|p| p.kind == crate::state::PlayerKind::CityState)
    {
        total.gold += 100 * state.congress().minor_trade(orig.owner);
    }
    total
}

pub(super) fn sent_to_partner(
    rules: &CompiledRules,
    state: &GameState,
    orig: &City,
    partner: PlayerId,
) -> Yields {
    let mut sum = by_partner(rules, state, orig, partner, Channel::TradeToDestination);
    if orig.owner != partner
        && state
            .congress()
            .outcome(crate::state::congress::Target::Trade(partner))
            == Some(true)
    {
        sum.gold += 400;
    }
    sum
}

fn international_origin(rules: &CompiledRules, state: &GameState, orig: &City) -> Yields {
    let mut total = Yields::ZERO;
    // The origin city modifier is paid once, after path efficiency.
    let gold = orig
        .territory
        .iter()
        .filter_map(|&p| state.board().landmark(p))
        .map(|s| s.international_gold)
        .max()
        .unwrap_or_default();
    total.gold += i32::from(gold) * 100;
    // XP2 counts every installed dome within three tiles of the origin,
    // including foreign and pillaged sites. This is a player modifier.
    if state.has_city_state_bonus(orig.owner, c6_rules::CityState::Samarkand) {
        let b = state.board();
        let domes = b
            .geometry()
            .city_plots(orig.plot)
            .filter_map(|p| b.improvement(p))
            .filter(|&k| rules.improvement(k).city_state == Some(c6_rules::CityState::Samarkand))
            .count();
        total.gold += 100 * domes as i32;
    }
    total
}

pub(super) fn destination_yields(
    rules: &CompiledRules,
    state: &GameState,
    orig: &City,
    dest: &City,
) -> RouteYieldsQ8 {
    // XP2's settled scalar compares cities and applies the two multipliers
    // in reverse order. The vector preview compares owners instead.
    let Rates(general, foreign) = Rates::new(rules, state, dest, orig.id != dest.id);
    let base = route_modifiers(rules, state, dest, orig, Channel::TradeReceived);
    Rates(foreign, general).apply(
        base + sent_to_partner(rules, state, orig, dest.owner)
            + route_bonus(rules, state, orig, dest.owner),
        0,
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Rates(i32, i32);
impl Rates {
    pub(super) fn new(
        rules: &CompiledRules,
        state: &GameState,
        city: &City,
        international: bool,
    ) -> Self {
        let eval = Evaluation::for_player(rules, state, city.owner);
        let pct = eval.sum_i32(c6_rules::TargetKind::Player, Channel::TradeYieldPercent);
        let foreign_pct = if international {
            eval.sum_i32(
                c6_rules::TargetKind::Player,
                Channel::InternationalTradeYieldPercent,
            )
        } else {
            0
        };
        let factor = |pct: i32| 256 + Q8::from_hundredths(i64::from(pct)).0;
        Self(factor(pct) as i32, factor(foreign_pct) as i32)
    }
    pub(super) fn apply(self, sum: Yields, transport_gold_q8: i32) -> RouteYieldsQ8 {
        let (first, second) = (i64::from(self.0), i64::from(self.1));
        let scaled = |n: i32, extra: i32| {
            let raw = Q8::from_hundredths(i64::from(n)).0 + i64::from(extra);
            ((((raw * first) >> 8) * second) >> 8) as i32
        };
        RouteYieldsQ8 {
            food: scaled(sum.food, 0),
            production: scaled(sum.production, 0),
            gold: scaled(sum.gold, transport_gold_q8),
            science: scaled(sum.science, 0),
            culture: scaled(sum.culture, 0),
            faith: scaled(sum.faith, 0),
        }
    }
}

/// XP2 counts features strictly after the origin, but includes both endpoints
/// in the denominator. The capped Q8 ratio multiplies district gold alone.
fn transport(
    rules: &CompiledRules,
    state: &GameState,
    origin: &City,
    path: &[PlotId],
    base_gold: i32,
) -> (Yields, i32) {
    if path.len() < 2 {
        return (Yields::ZERO, 0);
    }
    let b = state.board();
    let mut bonus = Yields::ZERO;
    if state.has_city_state_bonus(origin.owner, c6_rules::CityState::Hunza) {
        // XP2 uses both endpoints and adds half the per-tile value before flooring.
        // The 0.2 rate is 51/256 in the gameplay fixed-point representation.
        bonus.gold += ((path.len() as i32 * 51 + 51 / 2) / 256) * 100;
    }
    let mut score = 0;
    for pair in path.windows(2) {
        let p = pair[1];
        if let Some((_, city)) = state.city_at_plot(p) {
            if active_post(state, city, origin.owner) {
                if city.owner != origin.owner {
                    bonus.gold += 100;
                }
                bonus += route_modifiers(rules, state, origin, city, Channel::TradePost);
            }
        } else if canal(rules, state, p) || bridge(rules, state, p) {
            score += 15;
        }
        if b.geometry().distance(pair[0], p) >= 2 {
            score += 15;
        }
        if b.route(p) == RouteTier::Railroad {
            score += 2;
        }
        if b.terrain(p).is_water() {
            score += 2;
        }
    }
    let ratio = (score * 256 / path.len() as i32).min(256);
    (bonus, base_gold * ratio / 100)
}

pub(super) fn route_modifiers(
    rules: &CompiledRules,
    state: &GameState,
    city: &crate::state::City,
    partner: &crate::state::City,
    channel: c6_rules::Channel,
) -> Yields {
    let mut ctx = crate::modifiers::Evaluation::for_city(rules, state, city.owner, city.id);
    ctx.plot = Some(partner.plot);
    ctx.sum_yields(c6_rules::TargetKind::City, channel)
}

/// Settle both endpoints. A domestic route may pay distinct yields at both cities.
pub fn city_trade_route_yields(
    rules: &CompiledRules,
    state: &GameState,
    city_id: CityId,
) -> Yields {
    if std::ptr::eq(rules, state.content.compiled()) {
        state.derived().trade.total(city_id).hundredths()
    } else {
        city_income(
            rules,
            state,
            city_id,
            state.trade_routes().iter().map(|(_, r)| r),
        )
        .hundredths()
    }
}

/// Active itineraries can cross other cities. A railroad, canal or trading
/// post there affects the origin even when neither endpoint owns the tile.
#[derive(Default, Clone)]
pub(crate) struct TradeIncome {
    crossings: BTreeMap<PlotId, Vec<TradeRouteId>>,
    endpoints: BTreeMap<CityId, Vec<TradeRouteId>>,
    totals: BTreeMap<CityId, RouteYieldsQ8>,
}

impl TradeIncome {
    pub(crate) fn total(&self, city: CityId) -> RouteYieldsQ8 {
        self.totals.get(&city).copied().unwrap_or_default()
    }

    pub(crate) fn register(&mut self, id: TradeRouteId, route: &crate::state::TradeRoute) {
        for &p in &route.path {
            self.crossings.entry(p).or_default().push(id);
        }
        for city in [route.origin, route.destination] {
            let ids = self.endpoints.entry(city).or_default();
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }

    pub(crate) fn remove(&mut self, id: TradeRouteId, route: &crate::state::TradeRoute) {
        for &p in &route.path {
            if let Some(ids) = self.crossings.get_mut(&p) {
                ids.retain(|&i| i != id);
                if ids.is_empty() {
                    self.crossings.remove(&p);
                }
            }
        }
        for city in [route.origin, route.destination] {
            if let Some(ids) = self.endpoints.get_mut(&city) {
                ids.retain(|&i| i != id);
                if ids.is_empty() {
                    self.endpoints.remove(&city);
                    self.totals.remove(&city);
                }
            }
        }
    }

    pub(crate) fn crossing(&self, plot: PlotId) -> &[TradeRouteId] {
        self.crossings.get(&plot).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn at(&self, city: CityId) -> &[TradeRouteId] {
        self.endpoints.get(&city).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn calculate(&self, state: &GameState, city: CityId) -> RouteYieldsQ8 {
        city_income(
            state.content.compiled(),
            state,
            city,
            self.at(city)
                .iter()
                .filter_map(|&id| state.trade_routes().get(id)),
        )
    }
    pub(crate) fn record(&mut self, city: CityId, value: RouteYieldsQ8) {
        self.totals.insert(city, value);
    }
}

/// Keep the full endpoint values until after the city modifiers.
fn city_income<'a>(
    rules: &CompiledRules,
    state: &GameState,
    city_id: CityId,
    routes: impl Iterator<Item = &'a crate::state::TradeRoute>,
) -> RouteYieldsQ8 {
    let mut total = RouteYieldsQ8::default();
    for r in routes {
        if r.origin != city_id && r.destination != city_id {
            continue;
        }
        let (Some(orig), Some(dest)) = (
            state.cities().get(r.origin),
            state.cities().get(r.destination),
        ) else {
            continue;
        };
        let income = if r.origin == city_id {
            origin_yields(rules, state, orig, dest, &r.path)
        } else {
            destination_yields(rules, state, orig, dest)
        };
        total.food += income.food;
        total.production += income.production;
        total.gold += income.gold;
        total.science += income.science;
        total.culture += income.culture;
        total.faith += income.faith;
    }
    total
}
