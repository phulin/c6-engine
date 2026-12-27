//! Domestic and international Trade Routes: capacity, yields, road building,
//! per-turn progression, and automatic war cancellation.

mod income;
mod path;
mod travel;
use c6_core::{CityId, PlayerId, PlotId, TradeRouteId, UnitId};
use c6_rules::CompiledRules;
use c6_state::{GameState, TradeRoute, WorldMut};
pub use travel::settle_routes;
pub(crate) use travel::{annex, apply_establish_route, connect_capital};

pub const LAND_TRADE_RANGE: u32 = 15;
pub const SEA_TRADE_RANGE: u32 = 30;

pub(crate) fn establish_post(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    city: CityId,
) {
    let Some(c) = w.state().cities().get(city) else {
        return;
    };
    if c.trading_posts.contains(actor.index()) {
        return;
    }
    let owner = c.owner;
    w.edit_city(city, |c| {
        c.trading_posts.insert(actor.index());
    });
    crate::progression::ages::exploration::post(r, w, actor, city, owner);
}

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
        + usize::from(
            state
                .congress()
                .outcome(c6_state::congress::Target::Trade(actor))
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
        // Lighthouse checks market presence, even when the market is pillaged.
        let has_trade_bldg = c.buildings.iter_ones().any(|bi| {
            let def = &rules.buildings[bi];
            !c.pillaged_buildings.contains(bi)
                && def.grants_trade_route
                && !def.trade_route_blocker.is_some_and(|market| {
                    c.has_building(market)
                        || rules
                            .leader(p.leader)
                            .is_some_and(|l| c.has_building(l.building(market)))
                })
        });
        if has_trade_bldg {
            cap += 1;
        }
    }
    cap
}

pub use income::{city_trade_route_yields, route_yields};

fn active_post(state: &GameState, city: &c6_state::City, actor: PlayerId) -> bool {
    city.trading_posts.contains(actor.index()) && !state.is_at_war(actor, city.owner)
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
        .filter(|(_, p)| p.alive && p.kind != c6_state::PlayerKind::Barbarian)
        .flat_map(|(_, p)| p.cities.iter().copied())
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
        let yields = income::origin_yields(rules, state, origin, destination, &route.path)
            + income::destination_yields(rules, state, origin, destination);
        let other =
            yields.food + yields.production + yields.science + yields.culture + yields.faith;
        let value = yields.gold + 2 * other;
        // Halve the adjusted base duration with integer division.
        let turns = state.game_speed().adjust(20) / 2;
        gold = gold.max(value * turns / 100);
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
    p: &c6_state::Player,
    city: CityId,
    kind: c6_core::UnitKind,
) -> bool {
    if p.kind == c6_state::PlayerKind::FreeCities {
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

/// Validate a remembered connection through the same range and refueling
/// rules as actual dispatch, using only observed terrain and infrastructure.
pub fn observed_path(
    rules: &CompiledRules,
    state: &GameState,
    origin: CityId,
    destination: CityId,
    posts: &[PlotId],
) -> bool {
    let (Some(orig), Some(dest)) = (state.cities().get(origin), state.cities().get(destination))
    else {
        return false;
    };
    origin != destination
        && path::Search::new(rules, state, orig.owner, origin)
            .observed(posts)
            .trace(destination, orig.plot, dest.plot)
            .is_ok()
}

/// TradeKnowledge ignores path bonuses when valuing a future Trader.
/// Selecting a route for an existing Trader includes them.
pub struct Offer {
    pub forecast: c6_core::Yields,
    pub dispatched: c6_core::Yields,
    pub received: c6_core::Yields,
    pub connected_by_road: bool,
}

/// The parts of a foreign offer the origin can observe without a path.
/// Keep the observed location with the terms so pricing a later itinerary
/// never consults a city's live location, survival or ownership in fog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ForeignMarket {
    origin: CityId,
    destination: CityId,
    plot: PlotId,
    terms: income::Potential,
}

impl ForeignMarket {
    pub fn observe(
        rules: &CompiledRules,
        state: &GameState,
        origin: CityId,
        destination: CityId,
    ) -> Option<Self> {
        let orig = state.cities().get(origin)?;
        let dest = state.cities().get(destination)?;
        (orig.owner != dest.owner
            && state
                .players()
                .get(orig.owner)?
                .visible
                .contains(dest.plot.index()))
        .then(|| Self {
            origin,
            destination,
            plot: dest.plot,
            terms: income::potential(rules, state, orig, dest),
        })
    }

    pub fn offer(
        &self,
        rules: &CompiledRules,
        state: &GameState,
        actor: PlayerId,
        posts: &[PlotId],
    ) -> Option<Offer> {
        let orig = state.cities().get(self.origin)?;
        let player = state.players().get(actor)?;
        if orig.owner != actor
            || !player.discovered.contains(self.plot.index())
            || player.cities.contains(&self.destination)
        {
            return None;
        }
        let mut search = path::Search::new(rules, state, actor, self.origin).observed(posts);
        search.trace(self.destination, orig.plot, self.plot).ok()?;
        Some(Offer {
            forecast: self
                .terms
                .origin(rules, state, orig, true, &[], Some(posts)),
            dispatched: self
                .terms
                .origin(rules, state, orig, true, &search.path(), Some(posts)),
            // The recruiter only values yields received by its own cities.
            received: c6_core::Yields::ZERO,
            connected_by_road: false,
        })
    }
}

pub fn offer(
    rules: &CompiledRules,
    state: &GameState,
    origin: CityId,
    destination: CityId,
    posts: &[PlotId],
) -> Option<Offer> {
    if origin == destination {
        return None;
    }
    let orig = state.cities().get(origin)?;
    let dest = state.cities().get(destination)?;
    let mut search = path::Search::new(rules, state, orig.owner, origin).observed(posts);
    search.trace(destination, orig.plot, dest.plot).ok()?;
    let path = search.path();
    let connected_by_road = orig.owner == dest.owner
        && state.trade_routes().iter().any(|(_, r)| {
            ((r.origin == origin && r.destination == destination)
                || (r.destination == origin && r.origin == destination))
                && !r.path.is_empty()
                && r.path.iter().all(|&p| {
                    let player = state.players().get(orig.owner).unwrap();
                    if player.visible.contains(p.index()) {
                        state.board().route_tier(p) != c6_core::RouteTier::None
                    } else {
                        player.remembered[p.index()].route_tier() != c6_core::RouteTier::None
                    }
                })
        });
    Some(Offer {
        forecast: income::origin_yields(rules, state, orig, dest, &[]),
        dispatched: income::projected_origin(rules, state, orig, dest, &path, Some(posts)),
        received: income::destination_yields(rules, state, orig, dest),
        connected_by_road,
    })
}

/// Dual-domain improvements in the player's last survey of this tile.
fn crossing(rules: &CompiledRules, m: c6_state::RememberedPlot) -> bool {
    (m.district_kind.is_some()
        && (m.navigation & c6_state::RememberedPlot::DISTRICT_ACTIVE) != 0
        && rules.district(m.district_kind).role == c6_rules::DistrictRole::Canal)
        || (m.wonder.is_some() && {
            let w = rules.wonder(m.wonder);
            w.bridge || w.canal
        })
}
