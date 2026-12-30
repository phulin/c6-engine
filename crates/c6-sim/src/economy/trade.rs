//! Domestic and international Trade Routes: capacity, yields, road building,
//! per-turn progression, and automatic war cancellation.

mod income;
mod path;
mod travel;
use crate::WorldMut;
use c6_core::{CityId, PlayerId, PlotId, UnitId};
use c6_rules::CompiledRules;
use crate::state::{GameState, TradeRoute};
#[cfg(test)]
pub(crate) use travel::settle_route;
pub use travel::settle_routes;
pub(crate) use travel::{
    advance_route, annex, apply_establish_route, complete_route, connect_capital, extend_routes,
    refresh_itineraries,
};

/// Fresh movement test, independent of active itineraries, capacity,
/// contact and Congress. Enemy centers still block physical movement.
pub fn movement_connected(
    rules: &CompiledRules,
    state: &GameState,
    origin: CityId,
    destination: CityId,
) -> bool {
    let (Some(from), Some(to)) = (state.cities().get(origin), state.cities().get(destination))
    else {
        return false;
    };
    origin != destination
        && path::Search::new(rules, state, from.owner, origin)
            .fresh(destination, from.plot, to.plot)
            .is_ok()
}

pub const LAND_TRADE_RANGE: u32 = 15;
pub const SEA_TRADE_RANGE: u32 = 30;

/// StartRoute and ExpireRoute notify the sender after the post's effects.
/// Automatic posts from acquiring a city have no route notification.
pub(crate) fn route_post(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    player: PlayerId,
    city: CityId,
    immediate: bool,
) {
    let Some(plot) = establish_post(r, w, player, city) else {
        return;
    };
    w.report_trading_post(crate::state::reports::TradingPostReport {
        player,
        city,
        plot,
        immediate,
    });
}

pub(crate) fn establish_post(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    city: CityId,
) -> Option<PlotId> {
    let c = w.state().cities().get(city)?;
    if c.trading_posts.contains(actor.index()) {
        return None;
    }
    let owner = c.owner;
    let plot = c.plot;
    if let Some(mut p) = w.player_mut(actor)
        && !p.trading_post_reports_mut().contains(&(city, plot))
    {
        p.trading_post_reports_mut().push((city, plot));
    }
    w.edit_city(city, |c| {
        c.trading_posts.insert(actor.index());
    });
    crate::progression::ages::exploration::post(r, w, actor, city, owner);
    Some(plot)
}

/// Count of active trade routes currently operated by `actor`.
pub fn active_route_count(state: &GameState, actor: PlayerId) -> usize {
    state
        .trade_routes()
        .iter()
        .filter(|(_, r)| r.owner == actor)
        .count()
}

/// XP2 checks after city transfers and resource maintenance. Even a
/// reduction or an increase entirely used by active routes is remembered.
/// Idle Traders and current training orders only reserve training slots.
pub(crate) fn check_capacity_notification(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    player: PlayerId,
    events: &mut Vec<crate::GameEvent>,
) {
    let state = world.state();
    let previous = state.players().get(player).unwrap().last_trade_capacity as usize;
    let current = trade_capacity(rules, state, player);
    if current == previous {
        return;
    }
    if current > previous && current > active_route_count(state, player) {
        events.push(crate::GameEvent::TradeRouteAvailable { player });
    }
    world
        .player_mut(player)
        .unwrap()
        .set_last_trade_capacity(current as u32);
}

/// Effective trade route capacity: player base (`Foreign Trade` grants +1) + Markets + Lighthouses.
pub fn trade_capacity(rules: &CompiledRules, state: &GameState, actor: PlayerId) -> usize {
    let Some(p) = state.players().get(actor) else {
        return 0;
    };
    let mut cap = p.trade_capacity as usize
        + usize::from(
            state
                .congress()
                .outcome(crate::state::congress::Target::Trade(actor))
                == Some(true),
        )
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
        cap += crate::modifiers::sum_i32(
            rules,
            state,
            c6_rules::TargetKind::City,
            c6_rules::Channel::TradeCapacity,
            &crate::modifiers::EvalContext::for_city(actor, cid),
        )
        .max(0) as usize;
        // XP2 CityHasBuilding only reads BuildingType. Its test requires
        // an operating Market despite the Lighthouse row's MustBeFunctioning=0.
        let has_trade_bldg = c.buildings.iter_ones().any(|bi| {
            let def = &rules.buildings[bi];
            !c.pillaged_buildings.contains(bi)
                && def.grants_trade_route
                && !def.trade_route_blocker.is_some_and(|market| {
                    c.has_operating_building(market)
                        || rules
                            .leader(p.leader)
                            .is_some_and(|l| c.has_operating_building(l.building(market)))
                })
        });
        if has_trade_bldg {
            cap += 1;
        }
    }
    cap
}

pub(crate) use income::city_income;
pub use income::{RouteYieldsQ8, city_trade_route_yields, route_yields};

fn active_post(state: &GameState, city: &crate::state::City, actor: PlayerId) -> bool {
    city.trading_posts.contains(actor.index()) && !state.is_at_war(actor, city.owner)
}

/// A remembered post belongs to its surveyed center. Hostilities suspend
/// its use even when the center has left sight since the last report.
fn remembered_post(
    rules: &CompiledRules,
    state: &GameState,
    player: &crate::state::Player,
    plot: PlotId,
) -> Option<CityId> {
    let m = *player.remembered.get(plot.index())?;
    (player.discovered.contains(plot.index())
        && !player.visible.contains(plot.index())
        && m.district_kind.is_some()
        && rules.district(m.district_kind).role == c6_rules::DistrictRole::Center
        && !state.is_at_war(player.id, m.owner()?))
    .then_some(m.district_city?)
}

/// Tourism uses the existence of a connection in either direction.
pub(crate) fn connected(state: &GameState, a: PlayerId, b: PlayerId) -> bool {
    state.trade_routes().iter().any(|(_, r)| {
        let other = if r.owner == a {
            b
        } else if r.owner == b {
            a
        } else {
            return false;
        };
        state
            .cities()
            .get(r.destination)
            .is_some_and(|city| city.owner == other)
    })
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
    let mut search = path::Search::new(rules, state, actor, origin);
    // FindPotentialRouteDestinations walks the alive player list, then
    // each player's own city roster. Global city creation order differs.
    state
        .players()
        .iter()
        .filter(|(_, p)| p.alive && p.kind != crate::state::PlayerKind::Barbarian)
        .flat_map(|(_, p)| p.cities_in_slot_order())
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
    let mut search = path::Search::new(rules, state, actor, origin);
    search.find(destination)?;
    let path = search.path();
    let turns = travel::duration(state.game_speed(), state.world_era(), path.len() as u32 - 1);
    Ok(TradeRoute {
        owner: actor,
        origin,
        destination,
        trader_unit: trader,
        path,
        started_turn: state.turn(),
        turns_remaining: turns as u16,
    })
}

/// Cancel any active trade routes between two players who just entered war.
pub fn cancel_routes_between(world: &mut WorldMut<'_>, a: PlayerId, b: PlayerId) {
    world.cancel_trade_pairs(a, &[b]);
}

/// The AOE_TRADER_REQUIREMENTS aura covers four hexes, with immunity
/// determined by the Trader's plot domain, not its embarkation flag.
pub(crate) fn protected(
    rules: &CompiledRules,
    state: &GameState,
    trader: &crate::state::Unit,
    known: impl Fn(&crate::state::Unit) -> bool,
) -> bool {
    if crate::modifiers::has_ability(
        rules,
        state,
        trader,
        c6_rules::RuleFlag::TradePlunderImmunity,
    ) {
        return true;
    }
    let sea = state.board().terrain(trader.plot).is_water();
    if sea && state.has_city_state_bonus(trader.owner, c6_rules::CityState::Mogadishu) {
        return true;
    }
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
pub(crate) fn plunder(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    unit: &crate::state::Unit,
    trader: UnitId,
) -> i32 {
    let mut gold = 50;
    // The route ends before the reward and delayed death. A plundered
    // trader is never recalled and its directed itinerary remains usable.
    let id = world
        .state()
        .trade_routes()
        .iter()
        .find_map(|(id, r)| (r.trader_unit == trader).then_some(id));
    let removed = id.and_then(|id| world.remove_trade_route(id));
    let state = world.state();
    if let Some(route) = removed
        && let (Some(origin), Some(destination)) = (
            state.cities().get(route.origin),
            state.cities().get(route.destination),
        )
    {
        let sent = income::origin_yields(rules, state, origin, destination, &route.path);
        let received = income::destination_yields(rules, state, origin, destination, true);
        let value_q8 = sent.plunder_value() + received.plunder_value();
        // Halve the adjusted base duration with integer division.
        let turns = state.game_speed().adjust(20) / 2;
        gold = gold.max(value_q8 * turns / 256);
    }
    let bonus =
        crate::modifiers::unit_bonus(rules, state, unit, c6_rules::Channel::PlunderYieldPercent);
    gold * (100 + bonus.max(0)) / 100
}

/// CanTrain counts other cities' current orders only. The querying city
/// may resume its own order, and a suspended or future order holds no slot.
pub(super) fn can_train(
    rules: &CompiledRules,
    state: &GameState,
    p: &crate::state::Player,
    city: CityId,
    kind: c6_core::UnitKind,
) -> bool {
    if p.kind == crate::state::PlayerKind::FreeCities {
        return false;
    }
    let existing = p
        .units
        .iter()
        .filter(|&&id| {
            !state.diplomacy().is_levied(id)
                && state.units().get(id).is_some_and(|u| {
                    u.kind == kind && u.formation == c6_rules::MilitaryFormation::Single
                })
        })
        .count();
    let training = p
        .cities
        .iter()
        .filter(|&&id| {
            id != city
                && state
                    .cities()
                    .get(id)
                    .and_then(|c| c.active_order())
                    .is_some_and(|o| o.item.unit() == Some(kind))
        })
        .count();
    existing + training < trade_capacity(rules, state, p.id)
}

mod planning;
pub use planning::{
    ForeignMarket, ObservedItinerary, Offer, observed_path, offer, offer_with_history,
};

/// Dual-domain improvements in the player's last survey of this tile.
fn crossing(rules: &CompiledRules, m: crate::state::RememberedPlot) -> bool {
    (m.district_kind.is_some()
        && (m.navigation & crate::state::RememberedPlot::DISTRICT_ACTIVE) != 0
        && rules.district(m.district_kind).role == c6_rules::DistrictRole::Canal)
        || (m.wonder.is_some() && {
            let w = rules.wonder(m.wonder);
            (w.bridge && !m.wonder_pillaged) || w.canal
        })
}
