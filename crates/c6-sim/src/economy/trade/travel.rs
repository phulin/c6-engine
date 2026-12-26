//! A Trader advances once when dispatched and once per later activation.
//! The era minimum is checked on returning home, even if the era changed en route.
use super::path::Search;
use c6_core::{EntityId, MovementPoints, PlayerId, RouteTier, TradeRouteId};
use c6_rules::{CompiledRules, Era, Terrain};
use c6_state::{StandingOrder, TradeRoute, WorldMut};

fn minimum(era: Era) -> u32 {
    match era {
        Era::Ancient | Era::Classical => 20,
        Era::Medieval | Era::Renaissance => 30,
        Era::Industrial | Era::Modern | Era::Atomic => 40,
        Era::Information | Era::Future => 50,
    }
}

fn road(era: Era) -> RouteTier {
    match era {
        Era::Ancient => RouteTier::Ancient,
        Era::Classical | Era::Medieval | Era::Renaissance => RouteTier::Classical,
        Era::Industrial => RouteTier::Industrial,
        _ => RouteTier::Modern,
    }
}

pub(crate) fn apply_establish_route(world: &mut WorldMut<'_>, route: TradeRoute) {
    let id = world.add_trade_route(route);
    advance(world, id);
}

// Earlier snapshots only recorded a stationary Trader and a countdown.
// Begin the itinerary at that Trader's origin on its first activation.
fn resume(world: &mut WorldMut<'_>, rules: &CompiledRules, id: TradeRouteId) -> Option<()> {
    let s = world.state();
    let r = s.trade_routes().get(id)?;
    let start = s.cities().get(r.origin)?.plot;
    let end = s.cities().get(r.destination)?.plot;
    s.players().get(r.owner)?;
    let mut search = Search::new(rules, s, r.owner, r.trader_unit, r.origin);
    search.trace(r.destination, start, end).ok()?;
    let path = search.path();
    let turn = s.turn();
    world.edit_trade_route(id, |r| {
        r.path = path;
        r.started_turn = turn;
    });
    Some(())
}

pub fn settle_routes(rules: &CompiledRules, world: &mut WorldMut<'_>, actor: PlayerId) {
    for i in 0..world.state().trade_routes().slot_count() {
        let id = TradeRouteId::from_index(i);
        let Some(r) = world.state().trade_routes().get(id) else {
            continue;
        };
        if r.owner != actor {
            continue;
        }
        if r.path.is_empty() && resume(world, rules, id).is_none() {
            world.cancel_trade_route(id);
            continue;
        }
        advance(world, id);
    }
}

fn advance(world: &mut WorldMut<'_>, id: TradeRouteId) {
    let state = world.state();
    let Some(r) = state.trade_routes().get(id) else {
        return;
    };
    if r.path.len() < 2 || state.units().get(r.trader_unit).is_none() {
        world.cancel_trade_route(id);
        return;
    }
    let leg = r.path.len() as u32 - 1;
    let cycle = 2 * leg;
    let step = state.turn().saturating_sub(r.started_turn) + 1;
    let index = leg - leg.abs_diff(step % cycle);
    let to = r.path[index as usize];
    if to.index() >= state.board().plot_count() {
        world.cancel_trade_route(id);
        return;
    }
    let trader = r.trader_unit;
    let terrain = state.board().terrain(to);
    let tier = state
        .players()
        .get(r.owner)
        .map_or(RouteTier::None, |p| road(p.era));
    let build =
        !terrain.is_water() && terrain != Terrain::Mountain && state.board().route(to) < tier;
    let earliest = minimum(state.world_era()) + 1;
    let remaining = step.max(earliest).div_ceil(cycle) * cycle - step;
    world.move_unit(trader, to);
    world.edit_unit(trader, |u| {
        u.movement = MovementPoints::ZERO;
        u.exit_cost = MovementPoints::ZERO;
        u.has_moved = true;
        u.acted_this_turn = true;
        u.embarked = terrain.is_water();
        u.standing_order = StandingOrder::None;
    });
    if build {
        world.set_route(to, tier);
    }
    if remaining == 0 {
        if let Some(route) = world.remove_trade_route(id) {
            for city in [route.origin, route.destination] {
                world.edit_city(city, |c| {
                    c.trading_posts.insert(route.owner.index());
                });
            }
        }
    } else {
        world.edit_trade_route(id, |r| r.turns_remaining = remaining as u16);
    }
}
