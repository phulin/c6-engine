use super::*;

fn reload(s: &GameState) -> Simulator {
    Simulator::from_snapshot(bincode::deserialize(&bincode::serialize(s).unwrap()).unwrap())
        .with_runtime_verification(true)
}

#[test]
fn lost_home_fallback_uses_the_recycled_slot_and_leaves_an_unrelated_route_in_transit() {
    let ids = stock_rules().1;
    let (sim, (lost, early, late, active, passing)) = scenario(&[PlayerKind::Major; 2], |w| {
        let vacant = found(w, A, 2);
        let early = found(w, A, 14);
        let lost = found(w, A, 10);
        found(w, B, 21);
        w.remove_city(vacant);
        let late = found(w, A, 6);
        let active = spawn(w, A, ids.trader, 10);
        let passing = spawn(w, A, ids.trader, 10);
        for (origin, trader, start) in [(lost, active, 10), (late, passing, 6)] {
            w.add_trade_route(c6_sim::state::TradeRoute {
                owner: A,
                origin,
                destination: early,
                trader_unit: trader,
                path: (start..=14).map(plot).collect(),
                started_turn: 1,
                turns_remaining: 20,
            });
        }
        (lost, early, late, active, passing)
    });
    let mut s = reload(sim.state()).snapshot();
    let p = s.players().get(A).unwrap();
    assert_eq!(p.cities, [early, lost, late]);
    assert_eq!(p.cities_in_slot_order().next(), Some(late));
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .transfer_city(lost, B);
    let sim = reload(&s);
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(v.idle_trader_origin(active).is_none());
    assert!(v.legal_trade_destinations(active).is_empty());
    assert_eq!(s.units().get(active).unwrap().plot, plot(6));
    assert_eq!(s.units().get(passing).unwrap().plot, plot(10));
    assert_eq!(economy::trade::active_route_count(&s, A), 1);
    assert!(s.trade_itinerary(lost, early).is_none());
    assert!(s.trade_itinerary(late, early).is_some());
}

#[test]
fn failed_idle_search_reserves_order_across_reload_and_reciprocal_war() {
    let ids = stock_rules().1;
    let (mut sim, (home, near, far, first, second, reverse)) =
        scenario(&[PlayerKind::Major; 2], |w| {
            let (home, near, first) = setup(w, 8);
            let far = found(w, B, 14);
            let queue = w.state().cities().get(near).unwrap().queue.clone();
            w.edit_city(far, |c| c.queue = queue);
            let second = spawn(w, A, ids.trader, 2);
            let reverse = spawn(w, B, ids.trader, 8);
            for y in 0..8 {
                w.set_terrain(PlotId::new(24 * y + 5), Terrain::Mountain, false);
            }
            (home, near, far, first, second, reverse)
        });
    sim.execute(A, Command::EndTurn).unwrap();
    sim.execute(B, Command::EndTurn).unwrap();
    let mut s = sim.snapshot();
    assert!(s.trade_itinerary(home, near).is_none());
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_terrain(plot(5), Terrain::Grassland, false);
    w.set_active_player(B);
    let mut sim = reload(w.state());
    sim.execute(
        B,
        Command::Unit(UnitOrder::EstablishTradeRoute {
            trader: reverse,
            destination: home,
        }),
    )
    .unwrap();
    let mut s = sim.snapshot();
    s.world_mut(&mut context).set_active_player(A);
    let mut sim = reload(&s);
    let before = sim.snapshot();
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(v.legal_trade_destinations(first), [near, far]);
    assert_eq!(&before, sim.state());
    send(&mut sim, first, far);
    send(&mut sim, second, near);
    let mut replay = reload(sim.state());
    let cmd = Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B });
    assert_eq!(
        sim.execute(A, cmd.clone()).unwrap(),
        replay.execute(A, cmd).unwrap()
    );
    assert_eq!(sim.state(), replay.state());
    let s = sim.state();
    assert!(s.arrival_order(second) < s.arrival_order(first));
    assert!(s.arrival_order(first) < s.arrival_order(reverse));
    assert_eq!(
        sim.runtime().units_at(plot(2)).collect::<Vec<_>>(),
        [second, first]
    );
    assert_eq!(
        reload(s).runtime().units_at(plot(2)).collect::<Vec<_>>(),
        [second, first]
    );
    assert!(s.trade_routes().is_empty());
    for (a, b) in [(home, near), (home, far), (near, home)] {
        assert!(s.trade_itinerary(a, b).is_some());
        assert_eq!(s.cities().get(b).unwrap().foreign_routes_passing_through, 0);
    }
}

#[test]
fn expiry_does_not_refresh_a_returning_traders_path_until_next_opening() {
    let (mut sim, (home, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| setup(w, 8));
    send(&mut sim, trader, dest);
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let direct = w.state().trade_itinerary(home, dest).unwrap().to_vec();
    for x in 3..=8 {
        w.set_route(PlotId::new(4 * 24 + x), RouteTier::Railroad);
    }
    // Plot 3 is shared by the outbound and inbound legs. Play through
    // step 23 to reach it inbound, then supply the final activation.
    let start = w.state().turn();
    for day in 1..23 {
        w.set_turn(start + day);
        economy::trade::settle_routes(stock_rules().0, &mut w, A);
    }
    w.set_turn(start + 23);
    assert_eq!(w.state().units().get(trader).unwrap().plot, plot(3));
    assert_eq!(
        w.state()
            .trade_routes()
            .iter()
            .next()
            .unwrap()
            .1
            .turns_remaining,
        1
    );
    w.edit_unit(trader, |u| u.movement = u.movement_start);
    let mut sim = reload(w.state());
    sim.execute(A, Command::EndTurn).unwrap();
    assert!(sim.state().trade_routes().is_empty());
    assert_eq!(sim.state().trade_itinerary(home, dest).unwrap(), direct);
    sim.execute(B, Command::EndTurn).unwrap();
    let s = sim.state();
    assert!(s.trade_routes().is_empty());
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(v.idle_trader_origin(trader), Some(home));
    assert_ne!(s.trade_itinerary(home, dest).unwrap(), direct);
    assert!(v.legal_trade_destinations(trader).contains(&dest));
}
