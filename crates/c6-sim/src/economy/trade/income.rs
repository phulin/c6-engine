//! Origin and destination yields share the same route and modifier inputs
//! across previews, settlement and plunder.
use super::{active_post, path::Search};
use crate::modifiers::{EvalContext, TradeDestination, YieldBatch};
use crate::movement::infrastructure::{bridge, canal};
use crate::state::{City, GameState};
use c6_core::Q8;
use c6_core::{CityId, PlayerId, PlotId, RouteTier, Yields};
use c6_rules::{Channel, CompiledRules};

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
    let terms = potential(rules, state, orig, dest, false);
    terms.origin(rules, state, orig, dest.owner, path).1
}

/// Non-path parts of the public potential-route quote. Destination
/// districts' gold alone is multiplied by the transport percentage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Potential {
    fixed: Yields,
    district_gold: i32,
    minor_offer: Option<(c6_rules::CityStateCategory, Yields)>,
}

impl Potential {
    // Sovereignty belongs to the sending major. Reapply its public term
    // to the last surveyed city bonus even when the partner is out of sight.
    fn base(self, state: &GameState) -> Yields {
        if let Some((category, offer)) = self.minor_offer
            && state
                .congress()
                .outcome(crate::state::congress::Target::CityStates(category))
                == Some(true)
        {
            self.fixed + offer + offer
        } else {
            self.fixed
        }
    }

    pub(super) fn origin(
        self,
        rules: &CompiledRules,
        state: &GameState,
        orig: &City,
        partner: PlayerId,
        path: &[PlotId],
    ) -> (RouteYieldsQ8, RouteYieldsQ8, Yields) {
        let (bonus, q8) = transport(rules, state, orig, path, self.district_gold);
        let rates = Rates::new(rules, state, orig, orig.owner != partner, false);
        let route = route_bonus(rules, state, orig, partner);
        let mut base = self.base(state);
        if orig.owner != partner {
            base += international_origin(rules, state, orig);
        }
        (
            rates.apply(base, 0),
            rates.apply(base + route + bonus, q8),
            route,
        )
    }
}

pub(super) fn potential(
    rules: &CompiledRules,
    state: &GameState,
    orig: &City,
    dest: &City,
    survey: bool,
) -> Potential {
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
    // Partner progress and improvements require live data. Freeze just
    // these contributions in fog. Resources and districts are in the survey.
    let mut ctx = EvalContext::for_city(orig.owner, orig.id);
    ctx.plot.id = Some(dest.plot);
    let sent = crate::modifiers::matching_modifiers(
        rules,
        state,
        c6_rules::TargetKind::City,
        Channel::TradeSent,
        &ctx,
    );
    total += YieldBatch::new(rules, state).sum_entries(
        sent.filter(|m| {
            !survey
                || matches!(
                    m.def.op,
                    c6_rules::ModifierOp::TradeProgressDifference(_)
                        | c6_rules::ModifierOp::PerDestinationImprovement(..)
                )
        }),
        Channel::TradeSent,
        &ctx,
        None,
    );
    Potential {
        fixed: total,
        minor_offer,
        district_gold,
    }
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
    let ctx = EvalContext::for_trade(orig, partner);
    crate::modifiers::sum_yields(rules, state, c6_rules::TargetKind::City, channel, &ctx)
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

fn sent_to_partner(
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

impl Potential {
    pub(super) fn reprice(
        mut self,
        rules: &CompiledRules,
        state: &GameState,
        orig: &City,
        partner: PlayerId,
        survey: TradeDestination,
    ) -> Self {
        let ctx = EvalContext::for_trade(orig, partner);
        let sent = crate::modifiers::matching_modifiers(
            rules,
            state,
            c6_rules::TargetKind::City,
            Channel::TradeSent,
            &ctx,
        );
        self.fixed +=
            YieldBatch::new(rules, state).sum_entries(sent, Channel::TradeSent, &ctx, Some(survey));
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Receipt {
    pub(super) owner: PlayerId,
    fixed: Yields,
    rates: Rates,
}
impl Receipt {
    pub(super) fn observe(
        rules: &CompiledRules,
        state: &GameState,
        orig: &City,
        dest: &City,
        settlement: bool,
    ) -> Self {
        // The scalar destination expression compares cities. Vector
        // previews compare owners, including for domestic routes.
        let international = if settlement {
            orig.id != dest.id
        } else {
            orig.owner != dest.owner
        };
        Self {
            owner: dest.owner,
            fixed: route_modifiers(rules, state, dest, orig, Channel::TradeReceived),
            rates: Rates::new(rules, state, dest, international, settlement),
        }
    }
    pub(super) fn price(
        self,
        rules: &CompiledRules,
        state: &GameState,
        orig: &City,
        bonus: Yields,
    ) -> RouteYieldsQ8 {
        self.rates.apply(
            self.fixed + sent_to_partner(rules, state, orig, self.owner) + bonus,
            0,
        )
    }
}

pub(super) fn destination_yields(
    rules: &CompiledRules,
    state: &GameState,
    orig: &City,
    dest: &City,
    settlement: bool,
) -> RouteYieldsQ8 {
    Receipt::observe(rules, state, orig, dest, settlement).price(
        rules,
        state,
        orig,
        route_bonus(rules, state, orig, dest.owner),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Rates(i32, i32);
impl Rates {
    fn new(
        rules: &CompiledRules,
        state: &GameState,
        city: &City,
        international: bool,
        destination_scalar: bool,
    ) -> Self {
        let pct = crate::modifiers::sum_i32(
            rules,
            state,
            c6_rules::TargetKind::Player,
            Channel::TradeYieldPercent,
            &crate::modifiers::EvalContext::for_player(city.owner),
        );
        let foreign_pct = if international {
            crate::modifiers::sum_i32(
                rules,
                state,
                c6_rules::TargetKind::Player,
                Channel::InternationalTradeYieldPercent,
                &crate::modifiers::EvalContext::for_player(city.owner),
            )
        } else {
            0
        };
        // Rules::Economic scales the scalar destination in reverse order.
        // Factor conversion and both fixed-point products each truncate.
        let factor = |pct: i32| 256 + Q8::from_hundredths(i64::from(pct)).0;
        let (first, second) = if destination_scalar {
            (factor(foreign_pct), factor(pct))
        } else {
            (factor(pct), factor(foreign_pct))
        };
        Self(first as i32, second as i32)
    }
    fn apply(self, sum: Yields, transport_gold_q8: i32) -> RouteYieldsQ8 {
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

fn route_modifiers(
    rules: &CompiledRules,
    state: &GameState,
    city: &crate::state::City,
    partner: &crate::state::City,
    channel: c6_rules::Channel,
) -> Yields {
    let mut ctx = crate::modifiers::EvalContext::for_city(city.owner, city.id);
    ctx.plot.id = Some(partner.plot);
    crate::modifiers::sum_yields(rules, state, c6_rules::TargetKind::City, channel, &ctx)
}

/// Settle both endpoints. A domestic route may pay distinct yields at both cities.
pub fn city_trade_route_yields(
    rules: &CompiledRules,
    state: &GameState,
    city_id: CityId,
) -> Yields {
    city_income(rules, state, city_id).hundredths()
}

/// Keep the full endpoint values until after the city modifiers.
pub(crate) fn city_income(
    rules: &CompiledRules,
    state: &GameState,
    city_id: CityId,
) -> RouteYieldsQ8 {
    let mut total = RouteYieldsQ8::default();
    for (_, r) in state.trade_routes().iter() {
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
            destination_yields(rules, state, orig, dest, true)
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
