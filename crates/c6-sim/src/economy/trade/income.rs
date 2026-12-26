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
    if let Some((_, r)) = state
        .trade_routes()
        .iter()
        .find(|(_, r)| r.origin == origin && r.destination == destination)
    {
        return origin_yields(rules, state, orig, dest, &r.path);
    }
    let mut search = Search::new(rules, state, orig.owner, origin);
    let path = if search.find(destination).is_ok() {
        search.path()
    } else {
        Vec::new()
    };
    origin_yields(rules, state, orig, dest, &path)
}

pub(super) fn origin_yields(
    rules: &CompiledRules,
    state: &GameState,
    orig: &City,
    dest: &City,
    path: &[PlotId],
) -> Yields {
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
    let path_income = transport(rules, state, orig, path, total.gold);
    total + path_income + route_modifiers(rules, state, orig, dest, Channel::TradeSent)
}

/// XP2 counts features strictly after the origin, but includes both endpoints
/// in the denominator. The capped Q8 ratio multiplies district gold alone.
fn transport(
    rules: &CompiledRules,
    state: &GameState,
    origin: &City,
    path: &[PlotId],
    base_gold: i32,
) -> Yields {
    if path.len() < 2 {
        return Yields::ZERO;
    }
    let b = state.board();
    let mut bonus = Yields::ZERO;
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
    bonus.gold += base_gold * ratio / 256;
    bonus
}

pub(super) fn route_modifiers(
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
    let mut total = Yields::ZERO;
    for (_, r) in state.trade_routes().iter() {
        if r.origin == city_id
            && let (Some(orig), Some(dest)) = (
                state.cities().get(city_id),
                state.cities().get(r.destination),
            )
        {
            total += origin_yields(rules, state, orig, dest, &r.path);
        } else if r.destination == city_id
            && let (Some(dest), Some(orig)) =
                (state.cities().get(city_id), state.cities().get(r.origin))
        {
            total += route_modifiers(rules, state, dest, orig, c6_rules::Channel::TradeReceived);
        }
    }
    total
}
