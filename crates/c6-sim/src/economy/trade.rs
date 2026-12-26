//! Domestic and international Trade Routes: capacity, yields, road building,
//! per-turn progression, and automatic war cancellation.

mod path;
mod travel;
use c6_core::{CityId, PlayerId, TradeRouteId, UnitId, Yields};
use c6_rules::CompiledRules;
use c6_state::{GameState, TradeRoute, WorldMut};
pub(crate) use travel::apply_establish_route;
pub use travel::settle_routes;

pub const LAND_TRADE_RANGE: u32 = 15;
pub const SEA_TRADE_RANGE: u32 = 30;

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

fn origin(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    trader: UnitId,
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
    state
        .city_at_plot(unit.plot)
        .filter(|(_, c)| c.owner == actor)
        .map(|(id, _)| id)
        .ok_or("trader must start in an owned city")
}

pub fn legal_destinations(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    trader: UnitId,
) -> Vec<CityId> {
    let Ok(origin) = origin(rules, state, actor, trader) else {
        return Vec::new();
    };
    let mut search = path::Search::new(rules, state, actor, trader, origin);
    state
        .cities()
        .ids()
        .filter(|&dest| search.find(dest).is_ok())
        .collect()
}

pub fn can_establish_route(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    trader: UnitId,
    destination: CityId,
) -> Result<CityId, &'static str> {
    prepare_route(rules, state, actor, trader, destination).map(|r| r.origin)
}

pub fn prepare_route(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    trader: UnitId,
    destination: CityId,
) -> Result<TradeRoute, &'static str> {
    let origin = origin(rules, state, actor, trader)?;
    let mut search = path::Search::new(rules, state, actor, trader, origin);
    search.find(destination)?;
    Ok(TradeRoute {
        owner: actor,
        origin,
        destination,
        trader_unit: trader,
        path: search.path(),
        started_turn: state.turn(),
        turns_remaining: 0,
    })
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
        world.cancel_trade_route(id);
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
