//! Reciprocal traffic in the seed-one Duel. The ballot must distinguish
//! the routes it recalls from the fresh orders it prohibits.
use super::*;
use crate::combat::occupation::Action as Occupation;
use crate::state::congress::{Issue, Resolution, Target, Vote};
use c6_core::{BuildingKind, UnitKind};

fn dispatch(w: &mut WorldMut<'_>, from: CityId, to: CityId) -> UnitId {
    let c = w.state().cities().get(from).unwrap();
    let (actor, plot) = (c.owner, c.plot);
    let trader = spawn_unit(w, actor, UnitKind::Trader, plot, None);
    let route = trade::prepare_route(w.state(), actor, trader, to).unwrap();
    trade::apply_establish_route(w, route);
    trader
}

#[test]
fn treaty_recalls_both_major_directions_but_blocks_only_fresh_minor_orders() {
    let r = stock_rules();
    let (mut s, home, port, _, spare) = crossing();
    let minor = PlayerId::new(2);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let market = capital(w.state(), minor);
    let domestic = found(&mut w, ROME, 32);
    w.set_met(ROME, minor);
    for actor in [ROME, CHINA, minor] {
        w.set_trade_capacity(actor, 4);
        w.grant_tech(actor, r.trader_embark_tech.unwrap());
        visibility::survey_world(&mut w, actor);
    }
    let incoming = dispatch(&mut w, port, home);
    let outgoing = dispatch(&mut w, home, port);
    let from_minor = dispatch(&mut w, market, home);
    let to_minor = dispatch(&mut w, home, market);
    let local = dispatch(&mut w, home, domestic);
    let paths = [(home, port), (port, home)]
        .map(|(a, b)| w.state().trade_itinerary(a, b).unwrap().to_vec());
    let visibility = |s: &GameState| {
        [
            diplomacy::intelligence::visibility(s, ROME, CHINA),
            diplomacy::intelligence::visibility(s, CHINA, ROME),
        ]
    };
    let old = visibility(w.state());
    let minor_income = trade::city_trade_route_yields(w.state(), market);
    {
        {
            w.set_congress_agenda(vec![Issue::TradeTreaty]);
            for actor in [ROME, CHINA] {
                w.set_congress_ballot(
                    actor,
                    Vote {
                        choice: Resolution {
                            target: Target::Trade(ROME),
                            support: false,
                        },
                        votes: 1,
                    },
                );
            }
        }
    };
    let mut s = checkpoint(w.state()).snapshot();
    let mut w = s.world_mut(&mut context);
    diplomacy::congress::resolve(&mut w);
    let s = w.state();
    assert_eq!(s.congress().outcome(Target::Trade(ROME)), Some(false));
    assert_eq!(s.trade_routes().len(), 3);
    for trader in [local, to_minor, from_minor] {
        assert!(trade::is_active_trader(s, trader));
    }
    assert_eq!(trade::city_trade_route_yields(s, market), minor_income);
    assert_eq!(trade::city_trade_route_yields(s, port), Yields::ZERO);
    assert_eq!(
        s.cities().get(port).unwrap().foreign_routes_passing_through,
        0
    );
    assert_eq!(
        s.cities().get(home).unwrap().foreign_routes_passing_through,
        1
    );
    assert_eq!(visibility(s).map(|v| v + 1), old);
    assert!(s.arrival_order(outgoing) < s.arrival_order(incoming));
    for ((a, b), (trader, path)) in [(home, port), (port, home)]
        .into_iter()
        .zip([outgoing, incoming].into_iter().zip(paths))
    {
        assert_eq!(s.trade_itinerary(a, b), Some(path.as_slice()));
        let u = s.units().get(trader).unwrap();
        assert_eq!(u.plot, path[0]);
        assert!(u.movement.is_zero() && !u.embarked);
    }
    w.remove_unit(from_minor);
    w.remove_unit(to_minor);
    let center = w.state().cities().get(market).unwrap().plot;
    let new_minor = spawn_unit(&mut w, minor, UnitKind::Trader, center, None);
    for (actor, trader, to) in [
        (minor, new_minor, home),
        (ROME, spare, market),
        (ROME, spare, port),
    ] {
        assert_eq!(
            trade::prepare_route(w.state(), actor, trader, to).unwrap_err(),
            "international trade prohibited by Congress"
        );
    }
    w.remove_unit(local);
    assert!(trade::prepare_route(w.state(), ROME, spare, domestic).is_ok());
    w.clear_congress_resolutions();
    let mut sim = checkpoint(w.state());
    send(&mut sim, spare, port);
    assert_eq!(sim.state().units().get(spare).unwrap().plot, row(38));
}

#[test]
fn capture_and_raze_recall_roman_roads_in_edge_order_before_idle_traders() {
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let home = capital(w.state(), ROME);
    survey(&mut w, (32..=37).map(row));
    let colony = found(&mut w, ROME, 32);
    w.set_trade_capacity(ROME, 2);
    visibility::survey_world(&mut w, ROME);
    let inbound = dispatch(&mut w, home, colony);
    let outbound = dispatch(&mut w, colony, home);
    let idle = spawn_unit(&mut w, ROME, UnitKind::Trader, row(32), None);
    w.set_war(ROME, CHINA, true);
    let saved = checkpoint(w.state()).snapshot();
    for raze in [false, true] {
        let mut s = saved.clone();
        let mut w = s.world_mut(&mut context);
        if raze {
            lifecycle::ownership::remove(&mut w, colony);
        } else {
            capture(&mut w, colony, CHINA);
        }
        let sim = checkpoint(w.state());
        let s = sim.state();
        assert_eq!(
            s.cities().get(colony).map(|c| c.owner),
            (!raze).then_some(CHINA)
        );
        assert!(s.trade_routes().is_empty());
        for (a, b) in [(home, colony), (colony, home)] {
            assert!(s.trade_itinerary(a, b).is_none());
        }
        for trader in [outbound, inbound] {
            let u = s.units().get(trader).unwrap();
            assert_eq!(u.plot, row(37));
            assert!(u.movement.is_zero());
        }
        // Rome's road reserved the outbound edge before either dispatch.
        assert!(s.arrival_order(outbound) < s.arrival_order(inbound));
        // Combat clears the district's trade layer before transfer. Direct
        // destruction instead displaces its idle Traders after the recalls.
        if raze {
            let u = s.units().get(idle).unwrap();
            assert!(u.movement.is_zero());
            assert_eq!(u.plot, row(37));
            assert!(s.arrival_order(inbound) < s.arrival_order(idle));
        } else {
            assert!(s.units().get(idle).is_none());
        }
    }
}

#[test]
fn damaged_capacity_keeps_the_food_supply_until_plunder_reopens_starvation() {
    use c6_rules::{GovernorKind::Magnus, GovernorPromotion::SurplusLogistics};
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    survey(&mut w, (32..=37).map(row));
    let origin = found(&mut w, ROME, 32);
    let capital = capital(w.state(), ROME);
    w.set_governor_assignment(ROME, Magnus, capital);
    w.set_governor_earned(ROME, Magnus, 1 | SurplusLogistics.bit());
    w.add_governor_site(ROME, Magnus, capital, 5);
    w.set_city_population(origin, 2);
    w.clear_city_workers(origin);
    w.add_city_building(origin, BuildingKind::Market);
    w.set_war(ROME, CHINA, true);
    let trader = dispatch(&mut w, origin, capital);
    let raid = w.state().units().get(trader).unwrap().plot;
    let unit = spawn_unit(&mut w, CHINA, UnitKind::Warrior, raid, None);
    w.set_active_player(CHINA);
    assert_eq!(trade::trade_capacity(w.state(), ROME), 1);
    w.pillage_building(origin, BuildingKind::Market);
    assert_eq!(trade::trade_capacity(w.state(), ROME), 0);
    let loyalty = |s: &GameState| diplomacy::loyalty::loyalty_per_turn_q8(s, origin);
    let supplied = loyalty(w.state());
    assert!(trade::city_trade_route_yields(w.state(), origin).food >= 200);
    let mut sim = checkpoint(w.state());
    sim.execute(
        CHINA,
        Command::Combat(CombatOrder::Occupy(unit, Occupation::Plunder)),
    )
    .unwrap();
    let s = sim.state();
    assert!(s.units().get(trader).is_none());
    assert!(s.trade_routes().is_empty());
    assert_eq!(trade::city_trade_route_yields(s, origin), Yields::ZERO);
    assert_eq!(loyalty(s), supplied - 4 * 256);
    assert!(s.trade_itinerary(origin, capital).is_some());
}

#[test]
fn submerging_a_shared_tile_recalls_active_traders_to_their_own_homes_before_redispatch() {
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    survey(&mut w, (32..=37).map(row));
    let home = capital(w.state(), ROME);
    let colony = found(&mut w, ROME, 32);
    w.set_trade_capacity(ROME, 2);
    let out = dispatch(&mut w, home, colony);
    let back = dispatch(&mut w, colony, home);
    let path = w.state().trade_itinerary(home, colony).unwrap().to_vec();
    let crossing = row(36);
    w.move_unit(back, crossing);
    let idle = spawn_unit(&mut w, ROME, UnitKind::Trader, crossing, None);
    w.set_route(crossing, RouteTier::None);
    crate::movement::borders::submerging(&mut w, crossing);
    w.set_terrain(crossing, c6_rules::Terrain::Coast, false);
    assert!(w.state().trade_routes().is_empty());
    for (id, x) in [(out, 37), (back, 32), (idle, 37)] {
        let trader = w.state().units().get(id).unwrap();
        assert_eq!(trader.plot, row(x));
        assert!(trader.movement.is_zero());
        assert!(trade::legal_destinations(w.state(), ROME, id).is_empty());
    }
    // The stored edge remains valid even when an idle search would now
    // have to detour. MoveTo places the unit directly on the old path.
    let mut restored = checkpoint(w.state()).snapshot();
    let mut w = restored.world_mut(&mut context);
    w.set_unit_movement(out, w.unit(out).movement_start);
    let mut sim = checkpoint(w.state());
    send(&mut sim, out, colony);
    let s = sim.state();
    assert_eq!(s.trade_itinerary(home, colony), Some(path.as_slice()));
    let u = s.units().get(out).unwrap();
    assert_eq!(u.plot, crossing);
    assert!(!u.embarked && u.movement.is_zero());
    assert_eq!(s.board().route(crossing), RouteTier::None);
}

#[test]
fn spent_trader_checks_actual_home_and_retains_cursor_after_path_refresh() {
    let (mut state, home, port, _, trader) = crossing();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    unlock(&mut w);
    let route = trade::prepare_route(w.state(), ROME, trader, port).unwrap();
    let path = route.path.clone();
    let start = route.started_turn;
    trade::apply_establish_route(&mut w, route);
    let id = w.state().trade_routes().iter().next().unwrap().0;
    for step in 1..=3 {
        w.set_turn(start + step);
        trade::settle_routes(&mut w, ROME);
    }
    w.set_turn(start + 40);
    // Supply an independent placement without another movement update.
    w.move_unit(trader, path[0]);
    trade::settle_route(&mut w, id, false);
    assert!(w.state().trade_routes().is_empty());
    assert!(
        w.state()
            .cities()
            .get(port)
            .unwrap()
            .trading_posts
            .contains(ROME.index())
    );
    let short = vec![path[0], *path.last().unwrap()];
    w.refresh_trade_edges(home, vec![(port, Some(short.clone()))]);
    let sim = checkpoint(w.state());
    let (h, current) = sim.state().trade_history().next().unwrap();
    assert_eq!(current, short);
    assert_eq!((h.index, h.outward, h.removals), (4, true, 1));
    // Reusing the same edge starts at zero and replaces the last Trader.
    let next = dispatch(&mut w, home, port);
    let (h, _) = w.state().trade_history().next().unwrap();
    assert_eq!((h.starts, h.removals, h.trader), (2, 1, next));
    assert_eq!((h.index, h.outward), (1, true));
    for step in 1..=21 {
        w.set_turn(start + 40 + step);
        trade::settle_routes(&mut w, ROME);
    }
    let (h, _) = w.state().trade_history().next().unwrap();
    assert_eq!((h.index, h.outward, h.removals), (0, false, 2));
}

// Windows 55, 498810 and 500178. Losing the destination while the trader
// is home leaves MakeTradeRoute in place until the replacement deactivates it.
#[test]
fn replacing_a_cancelled_route_at_home_still_spends_the_traders_moves() {
    let (mut state, home, port, _, trader) = crossing();
    unlock(&mut state.world_mut(&mut crate::SimRuntime::setup()));
    let mut sim = checkpoint(&state);
    send(&mut sim, trader, port);
    let id = sim.state().trade_routes().iter().next().unwrap().0;
    let origin = sim.state().cities().get(home).unwrap().plot;
    let mut w = sim.world_mut();
    w.move_unit(trader, origin);
    w.set_unit_embarked(trader, false);
    w.cancel_trade_route(id);
    assert!(w.unit(trader).has_pending_operation());
    w.begin_unit_turn(trader, c6_core::MovementPoints::from_whole(2), 1, true);
    assert!(trade::prepare_route(w.state(), ROME, trader, port).is_ok());
    let request = Command::Unit(UnitOrder::EstablishTradeRoute {
        trader,
        destination: port,
    });
    assert!(!sim.submit_operation(ROME, request).unwrap());
    let u = sim.state().units().get(trader).unwrap();
    assert!(u.movement.is_zero());
    assert!(u.has_pending_operation());
    assert!(sim.state().trade_routes().is_empty());

    // Windows 56, 859710. The route is no longer possible next turn.
    let mut w = sim.world_mut();
    w.set_war(ROME, CHINA, true);
    w.begin_unit_turn(trader, c6_core::MovementPoints::from_whole(2), 1, true);
    sim.finish_unit_orders(ROME);
    let u = sim.state().units().get(trader).unwrap();
    assert!(u.movement.is_zero());
    assert!(!u.has_pending_operation());
}
