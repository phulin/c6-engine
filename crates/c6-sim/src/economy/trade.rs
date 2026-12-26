//! Domestic and international Trade Routes: capacity, yields, road building,
//! per-turn progression, and automatic war cancellation.

use crate::movement;
use crate::runtime::SimRuntime;
use c6_core::{CityId, MovementPoints, PlayerId, RouteTier, TradeRouteId, UnitId, Yields};
use c6_rules::CompiledRules;
use c6_state::{GameState, TradeRoute, WorldMut};

pub const LAND_TRADE_RANGE: u32 = 15;
pub const ROUTE_DURATION_TURNS: u16 = 21;

/// Count of active trade routes currently operated by `actor`.
pub fn active_route_count(state: &GameState, actor: PlayerId) -> usize {
    state
        .trade_routes()
        .iter()
        .filter(|(_, r)| r.owner == actor)
        .count()
}

/// Effective trade route capacity: player base (`Foreign Trade` grants +1) + Markets + Lighthouses.
pub fn trade_capacity(rules: &CompiledRules, state: &GameState, actor: PlayerId) -> usize {
    let Some(p) = state.players().get(actor) else {
        return 0;
    };
    let mut cap = p.trade_capacity as usize
        + crate::modifiers::sum_i32(
            rules,
            state,
            c6_rules::TargetKind::Player,
            c6_rules::Channel::TradeCapacity,
            &crate::modifiers::EvalContext::for_player(actor),
        )
        .max(0) as usize;
    for &cid in &p.cities {
        let Some(c) = state.cities().get(cid) else {
            continue;
        };
        // Verified GS rule: max +1 capacity per city from Market OR Lighthouse (not both).
        let has_trade_bldg = c
            .buildings
            .iter_ones()
            .any(|bi| !c.pillaged_buildings.contains(bi) && rules.buildings[bi].grants_trade_route);
        if has_trade_bldg {
            cap += 1;
        }
    }
    cap
}

/// Recurring yields granted to `origin` by a trade route to `destination` (data-driven from `DistrictDef`).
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
    let domestic = orig.owner == dest.owner;
    let mut total = Yields::ZERO;
    for &did in &dest.districts {
        if let Some(d) = state.districts().get(did)
            && d.completed
            && !d.pillaged
        {
            let def = rules.district(d.kind);
            total += if domestic {
                def.trade_domestic_yields
            } else {
                def.trade_intl_yields
            };
        }
    }
    total + route_modifiers(rules, state, orig, dest, c6_rules::Channel::TradeSent)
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

/// Sum all active trade route yields arriving at `city_id` (as origin).
pub fn city_trade_route_yields(
    rules: &CompiledRules,
    state: &GameState,
    city_id: CityId,
) -> Yields {
    let mut total = Yields::ZERO;
    for (_, r) in state.trade_routes().iter() {
        if r.origin == city_id {
            total += route_yields(rules, state, r.origin, r.destination);
        } else if r.destination == city_id
            && let (Some(dest), Some(orig)) =
                (state.cities().get(city_id), state.cities().get(r.origin))
        {
            total += route_modifiers(rules, state, dest, orig, c6_rules::Channel::TradeReceived);
        }
    }
    total
}

pub fn is_active_trader(state: &GameState, unit: UnitId) -> bool {
    state
        .trade_routes()
        .iter()
        .any(|(_, r)| r.trader_unit == unit)
}

pub fn can_establish_route(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    trader: UnitId,
    destination: CityId,
) -> Result<CityId, &'static str> {
    let unit = state.units().get(trader).ok_or("unknown unit")?;
    if unit.owner != actor || !rules.unit(unit.kind).flags.is_trader {
        return Err("unit is not an owned trader");
    }
    if unit.movement.is_zero() || is_active_trader(state, trader) {
        return Err("trader unavailable");
    }
    if active_route_count(state, actor) >= trade_capacity(rules, state, actor) {
        return Err("at trade route capacity");
    }
    let (origin, orig_city) = state
        .city_at_plot(unit.plot)
        .ok_or("trader must start in an owned city")?;
    if orig_city.owner != actor {
        return Err("trader must start in an owned city");
    }
    if origin == destination {
        return Err("cannot trade with the same city");
    }
    let dest = state
        .cities()
        .get(destination)
        .ok_or("unknown destination city")?;
    if state.is_at_war(actor, dest.owner) {
        return Err("cannot trade with war enemy");
    }
    let dist = state.board().geometry().distance(orig_city.plot, dest.plot);
    if dist == 0 || dist > LAND_TRADE_RANGE {
        return Err("destination city out of trade range");
    }
    Ok(origin)
}

pub fn apply_establish_route(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &mut SimRuntime,
    actor: PlayerId,
    trader: UnitId,
    origin: CityId,
    destination: CityId,
) -> TradeRouteId {
    let dest_plot = world.state().cities().get(destination).unwrap().plot;
    // Build Ancient/era roads along the route path!
    if let Some(path) = movement::route(
        rules,
        world.state(),
        runtime,
        trader,
        dest_plot,
        movement::NavView::Actual,
        usize::MAX,
    ) {
        let road = match world.state().players().get(actor).map(|p| p.era) {
            Some(c6_rules::Era::Ancient) | None => RouteTier::Ancient,
            Some(
                c6_rules::Era::Classical | c6_rules::Era::Medieval | c6_rules::Era::Renaissance,
            ) => RouteTier::Classical,
            Some(c6_rules::Era::Industrial) => RouteTier::Industrial,
            _ => RouteTier::Modern,
        };
        for plot in path.iter().map(|a| a.plot) {
            if !world.state().board().terrain(plot).is_water()
                && world.state().board().route(plot) < road
            {
                world.set_route(plot, road);
            }
        }
    }

    world.edit_unit(trader, |u| {
        u.movement = MovementPoints::ZERO;
        u.acted_this_turn = true;
    });

    world.add_trade_route(TradeRoute {
        owner: actor,
        origin,
        destination,
        turns_remaining: ROUTE_DURATION_TURNS,
        trader_unit: trader,
    })
}

/// Advance all trade routes belonging to `actor` by 1 turn; complete expired routes.
pub fn settle_routes(world: &mut WorldMut<'_>, actor: PlayerId) {
    let mut expired = Vec::new();
    for (id, r) in world.trade_routes_mut().iter_mut() {
        if r.owner != actor {
            continue;
        }
        r.turns_remaining = r.turns_remaining.saturating_sub(1);
        if r.turns_remaining == 0 {
            expired.push(id);
        }
    }
    for id in expired {
        world.remove_trade_route(id);
    }
}

/// Cancel any active trade routes between two players who just entered war.
pub fn cancel_routes_between(world: &mut WorldMut<'_>, a: PlayerId, b: PlayerId) {
    let to_remove: Vec<TradeRouteId> = world
        .state()
        .trade_routes()
        .iter()
        .filter(|(_, r)| {
            let dest_owner = world.state().cities().get(r.destination).map(|c| c.owner);
            (r.owner == a && dest_owner == Some(b)) || (r.owner == b && dest_owner == Some(a))
        })
        .map(|(id, _)| id)
        .collect();
    for id in to_remove {
        world.remove_trade_route(id);
    }
}

/// The AOE_TRADER_REQUIREMENTS aura covers four hexes, with immunity
/// determined by the Trader's plot domain, not its embarkation flag.
pub(crate) fn protected(
    rules: &CompiledRules,
    state: &GameState,
    trader: &c6_state::Unit,
    known: impl Fn(&c6_state::Unit) -> bool,
) -> bool {
    let sea = state.board().terrain(trader.plot).is_water();
    state.players().get(trader.owner).is_some_and(|owner| {
        owner
            .units
            .iter()
            .filter_map(|&id| state.units().get(id))
            .any(|guard| {
                let d = rules.unit(guard.kind);
                d.flags.protects_traders
                    && (d.domain == c6_rules::Domain::Sea) == sea
                    && state.board().geometry().distance(guard.plot, trader.plot) <= 4
                    && known(guard)
            })
    })
}

/// PlunderTrader values both ends of the route. Truncate to whole gold
/// before applying plunder modifiers and again when crediting the treasury.
pub(crate) fn plunder_gold(
    rules: &CompiledRules,
    state: &GameState,
    unit: &c6_state::Unit,
    trader: UnitId,
) -> i32 {
    let mut gold = 50;
    if let Some((_, route)) = state
        .trade_routes()
        .iter()
        .find(|(_, r)| r.trader_unit == trader)
        && let (Some(origin), Some(destination)) = (
            state.cities().get(route.origin),
            state.cities().get(route.destination),
        )
    {
        let yields = route_yields(rules, state, route.origin, route.destination)
            + route_modifiers(
                rules,
                state,
                destination,
                origin,
                c6_rules::Channel::TradeReceived,
            );
        let other =
            yields.food + yields.production + yields.science + yields.culture + yields.faith;
        let value = yields.gold + 2 * other;
        // Standard speed TRADE_ROUTE_TURN_DURATION_BASE = 20.
        gold = gold.max(value * 10 / 100);
    }
    let bonus =
        crate::modifiers::unit_bonus(rules, state, unit, c6_rules::Channel::PlunderYieldPercent);
    gold * (100 + bonus.max(0)) / 100
}
