//! A Trader advances once when dispatched and at each later deactivation.
//! The era minimum is checked on returning home, even if the era changed en route.
use super::path::Search;
use crate::WorldMut;
use crate::state::{StandingOrder, TradeRoute};
use c6_core::{CityId, MovementPoints, PlayerId, PlotId, TradeRouteId};
use c6_rules::{CompiledRules, Era};

fn minimum(speed: c6_rules::GameSpeed, era: Era) -> u32 {
    // XP2 adjusts the base and the era extension separately. On Quick,
    // combining before rounding would add a turn in Medieval.
    let extension = match era {
        Era::Ancient | Era::Classical => 0,
        Era::Medieval | Era::Renaissance => 10,
        Era::Industrial | Era::Modern | Era::Atomic => 20,
        Era::Information | Era::Future => 30,
    };
    (speed.adjust(20) + speed.adjust(extension)).max(1) as u32
}

// Dispatch moves once on the start turn. CheckComplete requires a
// return home on or after start + minimum, so even an exact multiple
// of the circuit length needs one further circuit.
pub(super) fn duration(speed: c6_rules::GameSpeed, era: Era, leg: u32) -> u32 {
    let cycle = 2 * leg;
    (minimum(speed, era) + 1).next_multiple_of(cycle)
}

// XP2 advances the graph cursor once per MakeTradeRoute update. The
// countdown ends at home, so its residue also identifies the direction
// of travel, even when a turn elapsed without an operation update.
fn through_return(cycle: u32, to_home: u32, earliest: u32) -> u32 {
    to_home + earliest.saturating_sub(to_home).next_multiple_of(cycle)
}

/// The minimum follows the world era, not the era at dispatch. Refresh
/// before the next activation, without advancing or re-registering paths.
pub(crate) fn extend_routes(world: &mut WorldMut<'_>, era: Era) {
    let s = world.state();
    let speed = s.game_speed();
    let previous = s.world_era();
    if minimum(speed, previous) == minimum(speed, era) {
        return;
    }
    let changes: Vec<_> = s
        .trade_routes()
        .iter()
        .filter_map(|(id, route)| {
            let leg = route.path.len().saturating_sub(1) as u32;
            if leg == 0 {
                return None;
            }
            let cycle = 2 * leg;
            let left = u32::from(route.turns_remaining);
            // The boundary precedes today's move. A route dispatched in
            // this turn has already spent its first step.
            let elapsed = s.turn().saturating_sub(route.started_turn).max(1);
            let earliest = (minimum(speed, era) + 1).saturating_sub(elapsed);
            let next = through_return(cycle, left % cycle, earliest.max(1));
            (next != left).then_some((id, next as u16))
        })
        .collect();
    for (id, remaining) in changes {
        world.set_trade_route_remaining(id, remaining);
    }
}

pub(crate) fn connect_capital(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    city: CityId,
) {
    let state = world.state();
    let Some(p) = state.players().get(actor) else {
        return;
    };
    if p.capital == city {
        return;
    }
    let (Some(origin), Some(capital)) = (state.cities().get(city), state.cities().get(p.capital))
    else {
        return;
    };
    let mut search = Search::new(rules, state, actor, city);
    if search.trace(p.capital, origin.plot, capital.plot).is_ok() {
        // PlaceRouteForPlayer registers the directed connection even if
        // every road along it is already at the best available tier.
        let path = search.path();
        let capital = p.capital;
        for &plot in &path {
            crate::economy::routes::automatic(rules, world, actor, plot);
        }
        world.remember_itinerary(city, capital, path);
    }
}

pub(crate) fn annex(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    plot: PlotId,
    radius: u8,
) {
    let state = world.state();
    if state.board().owner(plot).is_some() {
        return;
    }
    let Some(owner) = state.players().get(actor) else {
        return;
    };
    let g = state.board().geometry();
    let closest = owner
        .cities_in_slot_order()
        .filter_map(|id| {
            let city = state.cities().get(id)?;
            let distance = g.distance(city.plot, plot);
            (distance <= u32::from(radius)).then_some((id, distance))
        })
        .min_by_key(|&(_, distance)| distance);
    if let Some((id, _)) = closest {
        crate::economy::borders::annex(rules, world, id, plot);
    }
}

pub(crate) fn apply_establish_route(
    rules: &CompiledRules,
    ids: c6_rules::StockIds,
    world: &mut WorldMut<'_>,
    route: TradeRoute,
) {
    let (origin, destination) = (route.origin, route.destination);
    let actor = route.owner;
    let recipient = world
        .state()
        .cities()
        .get(route.destination)
        .map(|c| c.owner);
    // StartRoute registers both endpoints before immediate trading posts
    // and the quest/boost signal. MakeTradeRoute advances only afterwards.
    let id = world.add_trade_route(route);
    crate::traits::route_started(rules, world, actor, origin, destination);
    if let Some(minor) = recipient {
        crate::diplomacy::quests::for_minor(
            rules,
            world,
            actor,
            minor,
            crate::state::quests::Quest::SendTradeRoute,
        );
    }
    crate::progression::boosts::on_route_started(rules, ids, world, actor);
    settle_route(rules, world, id, true);
}

// Earlier snapshots only recorded a stationary Trader and a countdown.
// Begin the itinerary at that Trader's origin on its first automation pass.
fn resume(world: &mut WorldMut<'_>, rules: &CompiledRules, id: TradeRouteId) -> Option<()> {
    let s = world.state();
    let r = s.trade_routes().get(id)?;
    let start = s.cities().get(r.origin)?.plot;
    let end = s.cities().get(r.destination)?.plot;
    s.players().get(r.owner)?;
    let mut search = Search::new(rules, s, r.owner, r.origin);
    search.trace(r.destination, start, end).ok()?;
    let path = search.path();
    let turn = s.turn();
    world.edit_trade_route(id, |r| {
        r.turns_remaining = 0;
        r.path = path;
        r.started_turn = turn;
    });
    Some(())
}

/// Player::Trade::DoTurnActivate refreshes directed paths only from
/// home cities with an idle Trader. This is independent of current
/// capacity, contact and peace. Only success replaces the old path.
pub(crate) fn refresh_itineraries(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
) {
    let s = world.state();
    let Some(player) = s.players().get(actor) else {
        return;
    };
    let mut origins = Vec::new();
    for id in player.units_in_slot_order() {
        if let Some(u) = s.units().get(id)
            && rules.unit(u.kind).flags.is_trader
            && !super::is_active_trader(s, id)
            && let Some((city, c)) = s.city_at_plot(u.plot)
            && c.owner == actor
            && !origins.contains(&(city, u.plot))
        {
            origins.push((city, u.plot));
        }
    }
    for (origin, start) in origins {
        let s = world.state();
        let mut search = Search::new(rules, s, actor, origin);
        let mut replacements = Vec::new();
        for (_, p) in s.players().iter().filter(|(_, p)| p.alive) {
            for dest in p.cities_in_slot_order() {
                if origin == dest
                    || s.trade_routes()
                        .iter()
                        .any(|(_, r)| r.origin == origin && r.destination == dest)
                {
                    continue;
                }
                if let Some(c) = s.cities().get(dest) {
                    let path = search
                        .fresh(dest, start, c.plot)
                        .ok()
                        .map(|_| search.take_path());
                    replacements.push((dest, path));
                }
            }
        }
        for (destination, path) in replacements {
            world.refresh_trade_edge(origin, destination, path);
        }
    }
}

/// Run one movement update for each ongoing route. Callers settling
/// trade in isolation supply a full turn of movement. Engine automation
/// checks the individual unit's remaining movement instead.
pub fn settle_routes(rules: &CompiledRules, world: &mut WorldMut<'_>, actor: PlayerId) {
    // Queued operations run by unit, independently of the graph's edge
    // order and the order in which routes were dispatched.
    let state = world.state();
    let Some(owner) = state.players().get(actor) else {
        return;
    };
    let mut routes: Vec<_> = state
        .trade_routes()
        .iter()
        // Dispatch consumed the first step immediately. Its owner may
        // end the turn without issuing any intervening commands.
        .filter_map(|(id, route)| {
            (route.owner == actor && route.started_turn < state.turn()).then_some(id)
        })
        .collect();
    routes.sort_by_cached_key(|&id| {
        let trader = state.trade_routes().get(id).unwrap().trader_unit;
        owner.units_in_slot_order().position(|unit| unit == trader)
    });
    for id in routes {
        settle_route(rules, world, id, true);
    }
}

pub(crate) fn settle_route(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    id: TradeRouteId,
    can_move: bool,
) {
    if advance_route(rules, world, id, can_move) {
        complete_route(rules, world, id);
    }
}

/// Move the trader and report whether CheckComplete should expire its route.
/// FinishMoves still sees the route on the final step home.
pub(crate) fn advance_route(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    id: TradeRouteId,
    can_move: bool,
) -> bool {
    let Some(r) = world.state().trade_routes().get(id) else {
        return false;
    };
    if r.path.is_empty() && resume(world, rules, id).is_none() {
        world.cancel_trade_route(id);
        return false;
    }
    let state = world.state();
    let r = state.trade_routes().get(id).unwrap();
    if r.path.len() < 2 || state.units().get(r.trader_unit).is_none() {
        world.cancel_trade_route(id);
        return false;
    }
    let leg = r.path.len() as u32 - 1;
    let cycle = 2 * leg;
    let elapsed = state.turn().saturating_sub(r.started_turn);
    let earliest = minimum(state.game_speed(), state.world_era()).saturating_sub(elapsed);
    let left = u32::from(r.turns_remaining);
    let to_home = (left % cycle + cycle - u32::from(can_move)) % cycle;
    let remaining = through_return(cycle, to_home, earliest);
    // CheckComplete tests the unit location, even on an activation
    // without Update. Placement can diverge from the graph cursor.
    if !can_move {
        let at_home = state
            .units()
            .get(r.trader_unit)
            .is_some_and(|u| u.plot == r.path[0]);
        if earliest == 0 && at_home {
            return true;
        }
        let next = if remaining == 0 { cycle } else { remaining };
        if next != left {
            world.set_trade_route_remaining(id, next as u16);
        }
        return false;
    }
    let index = leg - leg.abs_diff(to_home);
    let to = r.path[index as usize];
    if to.index() >= state.board().plot_count() {
        world.cancel_trade_route(id);
        return false;
    }
    let trader = r.trader_unit;
    let actor = r.owner;
    // Placement checks the domain on arrival. A stored itinerary may now
    // cross a bridge, or a water tile that used to be dry land.
    let embarked = state.board().terrain(to).is_water()
        && !crate::movement::infrastructure::dual_domain(rules, state, to)
        && (state.units().get(trader).is_some_and(|u| u.embarked)
            || state
                .players()
                .get(actor)
                .is_some_and(|p| super::path::water_allowed(rules, state, p)));
    let fortification = crate::movement::placement::fortification(rules, state, to);
    world.move_unit(trader, to);
    world.edit_unit(trader, |u| {
        u.movement = MovementPoints::ZERO;
        u.has_moved = true;
        u.fortified_turns = fortification;
        u.acted_this_turn = true;
        u.embarked = embarked;
        u.standing_order = StandingOrder::None;
    });
    crate::economy::routes::automatic(rules, world, actor, to);
    if world.state().board().owner(to).is_none() {
        crate::traits::trader_moved(rules, world, actor, trader, to);
    }
    // Commit the final step before removal freezes the return cursor.
    world.set_trade_route_remaining(id, remaining as u16);
    remaining == 0
}

pub(crate) fn complete_route(rules: &CompiledRules, world: &mut WorldMut<'_>, id: TradeRouteId) {
    if let Some(route) = world.remove_trade_route(id) {
        // ExpireRoute creates both posts before cleanup signals
        // successful completion to the era manager.
        for city in [route.origin, route.destination] {
            super::route_post(rules, world, route.owner, city, false);
        }
        crate::progression::ages::quests::award(
            rules,
            world,
            route.owner,
            crate::state::EraQuest::TradeRoute,
        );
    }
}
