//! Domestic and international Trade Routes: capacity, yields, road building,
//! per-turn progression, and automatic war cancellation.

mod income;
mod path;
pub(crate) use path::{Floods, Tile};
mod travel;
use crate::WorldMut;
use crate::state::{GameState, TradeRoute};
use c6_core::{CityId, PlayerId, PlotId, UnitId};

pub use travel::settle_routes;
pub(crate) use travel::{
    annex, apply_establish_route, connect_capital, extend_routes, refresh_itineraries, settle_route,
};

pub const LAND_TRADE_RANGE: u32 = 15;
pub const SEA_TRADE_RANGE: u32 = 30;

pub(crate) fn establish_post(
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
    if actor != owner
        && owner.index() < 64
        && matches!(
            w.state().players().get(actor)?.leader,
            Some(c6_rules::Leader::KublaiChina | c6_rules::Leader::KublaiMongolia)
        )
        && w.state().players().get(owner)?.kind != crate::state::PlayerKind::CityState
        && w.first_post_boost(actor, owner)
    {
        crate::movement::villages::eurekas(w, actor, 1);
        crate::movement::villages::inspirations(w, actor, 1);
    }
    w.record_trading_post_report(actor, city, plot);
    w.set_city_trading_post(city, actor, true);
    crate::progression::ages::exploration::post(w, actor, city, owner);
    Some(plot)
}

/// Card valuation uses the same working-city and technology rules as settlement.
pub fn route_resources(
    state: &GameState,
    actor: PlayerId,
    origin: CityId,
    class: c6_rules::ResourceClass,
) -> impl Iterator<Item = i32> + '_ {
    state.routes_at(origin).filter_map(move |route| {
        if route.owner != actor || route.origin != origin {
            return None;
        }
        let dest = state.cities().get(route.destination)?;
        Some(i32::from(
            crate::modifiers::LocalResources::count(state, dest).get(class),
        ))
    })
}

/// Targets are encountered at the first visible district or wonder. A
/// foreign center must already have been revealed to identify a route.
pub fn observed_site(s: &GameState, actor: PlayerId, city: &crate::state::City) -> Option<PlotId> {
    let player = s.players().get(actor)?;
    let b = s.board();
    if city.owner != actor && !player.discovered.contains(city.plot.index()) {
        return None;
    }
    let center =
        (city.owner == actor || player.visible.contains(city.plot.index())).then_some(city.plot);
    city.territory
        .iter()
        .copied()
        .filter(|&p| {
            player.visible.contains(p.index())
                && (b.district(p).is_some() || b.wonder(p).is_some())
                && b.city_owner(p) == Some(city.id)
        })
        .chain(center)
        .min()
}

impl GameState {
    pub(crate) fn routes_at(&self, city: CityId) -> impl Iterator<Item = &TradeRoute> {
        self.derived()
            .trade
            .at(city)
            .iter()
            .filter_map(|&id| self.trade_routes().get(id))
    }

    pub(crate) fn outgoing_routes(&self, actor: PlayerId) -> impl Iterator<Item = &TradeRoute> {
        self.derived()
            .trade
            .sent(actor)
            .iter()
            .filter_map(|&id| self.trade_routes().get(id))
    }

    pub(crate) fn city_sends_trade_to(&self, city: CityId, partner: PlayerId) -> bool {
        self.routes_at(city).any(|r| {
            r.origin == city
                && self
                    .cities()
                    .get(r.destination)
                    .is_some_and(|c| c.owner == partner)
        })
    }

    pub(crate) fn sends_trade_to(&self, actor: PlayerId, other: PlayerId) -> bool {
        self.outgoing_routes(actor).any(|r| {
            self.cities()
                .get(r.destination)
                .is_some_and(|c| c.owner == other)
        })
    }
}

pub fn active_route_count(state: &GameState, actor: PlayerId) -> usize {
    state.derived().trade.sent(actor).len()
}

/// Effective trade route capacity: player base (`Foreign Trade` grants +1) + Markets + Lighthouses.
pub fn trade_capacity(state: &GameState, actor: PlayerId) -> usize {
    let rules = state.rules();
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
        + crate::modifiers::Evaluation::for_player(state, actor)
            .sum_i32(
                c6_rules::TargetKind::Player,
                c6_rules::Channel::TradeCapacity,
            )
            .max(0) as usize;
    for &cid in &p.cities {
        let Some(c) = state.cities().get(cid) else {
            continue;
        };
        cap += crate::modifiers::Evaluation::for_city(state, cid)
            .sum_i32(c6_rules::TargetKind::City, c6_rules::Channel::TradeCapacity)
            .max(0) as usize;
        // XP2 CityHasBuilding only reads BuildingType. Its test requires
        // an operating Market despite the Lighthouse row's MustBeFunctioning=0.
        let has_trade_bldg = c.buildings.iter_ones().any(|bi| {
            let def = &rules.buildings[bi];
            (!c.pillaged_buildings.contains(bi) || c.regranted_trade_slots.contains(bi))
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

pub use income::{RouteYieldsQ8, city_trade_route_yields, route_yields};
pub(crate) use income::{TradeIncome, city_income};

fn active_post(state: &GameState, city: &crate::state::City, actor: PlayerId) -> bool {
    city.trading_posts.contains(actor.index()) && !state.is_at_war(actor, city.owner)
}

/// Tourism uses the existence of a connection in either direction.
pub(crate) fn connected(state: &GameState, a: PlayerId, b: PlayerId) -> bool {
    state.sends_trade_to(a, b) || state.sends_trade_to(b, a)
}

pub fn is_active_trader(state: &GameState, unit: UnitId) -> bool {
    state
        .trade_routes()
        .iter()
        .any(|(_, r)| r.trader_unit == unit)
}

fn origin(state: &GameState, actor: PlayerId, trader: UnitId) -> Result<CityId, &'static str> {
    let rules = state.rules();
    let unit = state.units().get(trader).ok_or("unknown unit")?;
    if unit.owner != actor || !rules.unit(unit.kind).flags.is_trader {
        return Err("unit is not an owned trader");
    }
    if unit.movement.is_zero() || is_active_trader(state, trader) {
        return Err("trader unavailable");
    }
    if active_route_count(state, actor) >= trade_capacity(state, actor) {
        return Err("at trade route capacity");
    }
    state
        .city_at_plot(unit.plot)
        .filter(|(_, c)| c.owner == actor)
        .map(|(id, _)| id)
        .ok_or("trader must start in an owned city")
}

pub fn legal_destinations(state: &GameState, actor: PlayerId, trader: UnitId) -> Vec<CityId> {
    let Ok(origin) = origin(state, actor, trader) else {
        return Vec::new();
    };
    let mut search = Search::new(state, actor);
    // FindPotentialRouteDestinations walks the alive player list, then
    // each player's own city roster. Global city creation order differs.
    state
        .players()
        .iter()
        .filter(|(_, p)| p.alive && p.kind != crate::state::PlayerKind::Barbarian)
        .flat_map(|(_, p)| p.cities_in_slot_order())
        .filter(|&dest| search.find(origin, dest).is_ok())
        .collect()
}

pub fn prepare_route(
    state: &GameState,
    actor: PlayerId,
    trader: UnitId,
    destination: CityId,
) -> Result<TradeRoute, &'static str> {
    let origin = origin(state, actor, trader)?;
    let mut search = Search::new(state, actor);
    let path = search.find(origin, destination)?.plots();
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
    state: &GameState,
    trader: &crate::state::Unit,
    known: impl Fn(&crate::state::Unit) -> bool,
) -> bool {
    let rules = state.rules();
    if crate::modifiers::has_ability(state, trader, c6_rules::RuleFlag::TradePlunderImmunity) {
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
pub(crate) fn plunder(world: &mut WorldMut<'_>, unit: &crate::state::Unit, trader: UnitId) -> i32 {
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
        let sent = income::origin_yields(state, origin, destination, &route.path);
        let received = income::destination_yields(state, origin, destination);
        let value_q8 = sent.plunder_value() + received.plunder_value();
        // Halve the adjusted base duration with integer division.
        let turns = state.game_speed().adjust(20) / 2;
        gold = gold.max(value_q8 * turns / 256);
    }
    let bonus = crate::modifiers::unit_bonus(state, unit, c6_rules::Channel::PlunderYieldPercent);
    gold * (100 + bonus.max(0)) / 100
}

/// CanTrain counts other cities' current orders only. The querying city
/// may resume its own order, and a suspended or future order holds no slot.
pub(super) fn can_train(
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
    existing + training < trade_capacity(state, p.id)
}

mod planning;
pub use path::Search;
pub use planning::{ForeignMarket, Offer};
