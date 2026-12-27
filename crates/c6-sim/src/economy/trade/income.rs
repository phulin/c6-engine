//! Origin and destination yields share the same route and modifier inputs
//! across previews, settlement and plunder.
use super::{active_post, path::Search};
use crate::movement::infrastructure::{bridge, canal};
use c6_core::{CityId, PlotId, RouteTier, Yields};
use c6_rules::{Channel, CompiledRules};
use c6_state::{City, GameState};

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
        let mut search = Search::new(rules, state, orig.owner, origin);
        if origin != destination && search.trace(destination, orig.plot, dest.plot).is_ok() {
            return origin_yields(rules, state, orig, dest, &search.path()).units;
        }
        &[]
    };
    origin_yields(rules, state, orig, dest, path).units
}

/// Transport efficiency can change gold by a single Q8 unit. Keep that
/// value for settlement, plunder and bid comparisons across endpoints.
#[derive(Clone, Copy)]
pub(super) struct Amount {
    pub units: Yields,
    pub gold_q8: i32,
}

pub(super) fn origin_yields(
    rules: &CompiledRules,
    state: &GameState,
    orig: &City,
    dest: &City,
    path: &[PlotId],
) -> Amount {
    let terms = potential(rules, state, orig, dest);
    terms.origin(rules, state, orig, orig.owner != dest.owner, path, None)
}

/// Non-path parts of the public potential-route quote. Destination
/// districts' gold alone is multiplied by the transport percentage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Potential {
    fixed: Yields,
    route_bonus: Yields,
    district_gold: i32,
}

impl Potential {
    pub(super) fn forecast(
        self,
        rules: &CompiledRules,
        state: &GameState,
        orig: &City,
        international: bool,
    ) -> Yields {
        scale(rules, state, orig, international, self.fixed, 0).units
    }

    pub(super) fn origin(
        self,
        rules: &CompiledRules,
        state: &GameState,
        orig: &City,
        international: bool,
        path: &[PlotId],
        posts: Option<&[PlotId]>,
    ) -> Amount {
        let (bonus, q8) = transport(rules, state, orig, path, self.district_gold, posts);
        scale(
            rules,
            state,
            orig,
            international,
            self.fixed + self.route_bonus + bonus,
            q8,
        )
    }
}

pub(super) fn potential(
    rules: &CompiledRules,
    state: &GameState,
    orig: &City,
    dest: &City,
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
    // The origin city modifier is paid once, after path efficiency.
    if !domestic {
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
                .filter(|&k| {
                    rules.improvement(k).city_state == Some(c6_rules::CityState::Samarkand)
                })
                .count();
            total.gold += 100 * domes as i32;
        }
    }
    // XP2 applies Sovereignty to the minor's flat category yields,
    // independently of district and transport yields.
    let mut offer = route_modifiers(rules, state, dest, orig, Channel::TradeToOrigin);
    if !domestic && let Some(kind) = state.players().get(dest.owner).and_then(|p| p.city_state) {
        use c6_rules::CityStateCategory::*;
        let category = kind.category();
        if state
            .congress()
            .outcome(c6_state::congress::Target::CityStates(category))
            == Some(true)
        {
            match category {
                Cultural => offer.culture += 100,
                Scientific => offer.science += 100,
                Religious => offer.faith += 100,
                Militaristic | Industrial => offer.production += 100,
                Trade => offer.gold += 200,
            }
            offer += offer;
        } else {
            offer = Yields::ZERO;
        }
    }
    Potential {
        fixed: total + route_modifiers(rules, state, orig, dest, Channel::TradeSent) + offer,
        route_bonus: route_bonus(rules, state, orig, dest),
        district_gold,
    }
}

// Manager::CalculateDestinationYieldsFromModifiers reads the origin
// bonus vector too. A potential route with ignorePath=true has no such
// vector, even when both partners are known to be allies.
fn route_bonus(rules: &CompiledRules, state: &GameState, orig: &City, dest: &City) -> Yields {
    let mut total = route_modifiers(rules, state, orig, dest, Channel::TradeRouteBonus);
    total.production += 100 * state.congress().member_trade(orig.owner, dest.owner);
    if state
        .players()
        .get(dest.owner)
        .is_some_and(|p| p.kind == c6_state::PlayerKind::CityState)
    {
        total.gold += 100 * state.congress().minor_trade(orig.owner);
    }
    total
}

pub(super) fn destination_yields(
    rules: &CompiledRules,
    state: &GameState,
    orig: &City,
    dest: &City,
    settlement: bool,
) -> Amount {
    let mut sum = route_modifiers(rules, state, dest, orig, Channel::TradeReceived)
        + route_modifiers(rules, state, orig, dest, Channel::TradeToDestination);
    if orig.owner != dest.owner
        && state
            .congress()
            .outcome(c6_state::congress::Target::Trade(dest.owner))
            == Some(true)
    {
        sum.gold += 400;
    }
    sum += route_bonus(rules, state, orig, dest);
    // The scalar GetDestinationYieldAmount compares city IDs. The vector
    // preview compares owners instead (Rules::Economic::Instance).
    let international = if settlement {
        orig.id != dest.id
    } else {
        orig.owner != dest.owner
    };
    scale(rules, state, dest, international, sum, 0)
}

fn scale(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    international: bool,
    sum: Yields,
    transport_gold_q8: i32,
) -> Amount {
    let pct = crate::modifiers::sum_i32(
        rules,
        state,
        c6_rules::TargetKind::Player,
        Channel::TradeYieldPercent,
        &crate::modifiers::EvalContext::for_player(city.owner),
    );
    let mut result = if pct == 0 {
        sum
    } else {
        sum.scale_percent(pct)
    };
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
    if foreign_pct != 0 {
        result = result.scale_percent(foreign_pct);
    }
    let raw = i64::from(sum.gold) * 256 / 100 + i64::from(transport_gold_q8);
    let factor = i64::from(100 + pct) * 256 / 100;
    let foreign_factor = i64::from(100 + foreign_pct) * 256 / 100;
    let gold_q8 = ((((raw * factor) >> 8) * foreign_factor) >> 8) as i32;
    result.gold = gold_q8 * 100 / 256;
    Amount {
        units: result,
        gold_q8,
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
    posts: Option<&[PlotId]>,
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
    let view = posts.and_then(|_| state.players().get(origin.owner));
    for pair in path.windows(2) {
        let p = pair[1];
        let memory = view
            .filter(|pl| !pl.visible.contains(p.index()))
            .map(|pl| pl.remembered[p.index()]);
        if let Some(m) = memory {
            if posts.is_some_and(|list| list.contains(&p))
                && view.is_some_and(|pl| super::remembered_post(rules, state, pl, p).is_some())
                && m.owner() != Some(origin.owner)
            {
                bonus.gold += 100;
            }
            if super::crossing(rules, m) {
                score += 15;
            }
        } else if let Some((_, city)) = state.city_at_plot(p) {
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
        if memory.map_or_else(|| b.route(p), |m| m.route) == RouteTier::Railroad {
            score += 2;
        }
        if memory
            .map_or_else(|| b.terrain(p), |m| m.terrain)
            .is_water()
        {
            score += 2;
        }
    }
    let ratio = (score * 256 / path.len() as i32).min(256);
    (bonus, base_gold * ratio / 100)
}

fn route_modifiers(
    rules: &CompiledRules,
    state: &GameState,
    city: &c6_state::City,
    partner: &c6_state::City,
    channel: c6_rules::Channel,
) -> Yields {
    let mut ctx = crate::modifiers::EvalContext::for_city(city.owner, city.id);
    ctx.plot = Some(partner.plot);
    crate::modifiers::sum_yields(rules, state, c6_rules::TargetKind::City, channel, &ctx)
}

/// Settle both endpoints. A domestic route may pay distinct yields at both cities.
pub fn city_trade_route_yields(
    rules: &CompiledRules,
    state: &GameState,
    city_id: CityId,
) -> Yields {
    let (mut y, gold) = city_income(rules, state, city_id);
    y.gold = (gold * 100 / 256) as i32;
    y
}

/// Gold retains transport ticks until after the city modifier.
pub(crate) fn city_income(
    rules: &CompiledRules,
    state: &GameState,
    city_id: CityId,
) -> (Yields, i64) {
    let mut total = Yields::ZERO;
    let mut gold_q8 = 0_i64;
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
        total += income.units;
        gold_q8 += i64::from(income.gold_q8);
    }
    total.gold = 0;
    (total, gold_q8)
}
