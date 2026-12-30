use super::*;
use c6_core::UnitKind;
use c6_rules::{Channel, GovernorKind, TargetKind};
use c6_sim::combat::occupation::Action as Occupation;
use c6_sim::modifiers::Evaluation;

fn traffic(s: &GameState, city: CityId) -> u32 {
    s.cities().get(city).unwrap().foreign_routes_passing_through
}

fn reyna(w: &mut WorldMut<'_>, actor: PlayerId, city: CityId, turns: u8) {
    let g = GovernorKind::Reyna;
    w.edit_governors(actor, |gov, assignment| {
        assignment[g as usize] = city;
        gov.earned[g as usize] = 1;
        gov.sites.push((g, city, turns));
    });
}

fn credit(s: &GameState, city: CityId) -> i32 {
    let c = s.cities().get(city).unwrap();
    Evaluation::for_city(stock_rules(), s, c.owner, city)
        .sum_yields(TargetKind::City, Channel::YieldFlat)
        .gold
}

fn round_trip(s: &GameState) -> Simulator {
    Simulator::from_snapshot(serde_json::from_slice(&serde_json::to_vec(s).unwrap()).unwrap())
        .with_runtime_verification(true)
}

#[test]
fn foreign_traffic_includes_transit_and_destination_and_releases_on_war() {
    let (mut sim, (origin, transit, dest, trader)) = scenario(&[PlayerKind::Major; 3], |w| {
        let (a, b, t) = setup(w, 14);
        let c = found(w, C, 8);
        w.set_met(A, C);
        for (owner, city) in [(A, a), (B, b), (C, c)] {
            reyna(w, owner, city, 5)
        }
        (a, c, b, t)
    });
    let values = |s: &GameState| [origin, transit, dest].map(|city| credit(s, city));
    let before = values(sim.state());
    send(&mut sim, trader, dest);
    sim = round_trip(sim.state());
    assert_eq!(
        [origin, transit, dest].map(|city| traffic(sim.state(), city)),
        [0, 1, 1]
    );
    let after = values(sim.state());
    assert_eq!(after, [before[0], before[1] + 300, before[2] + 300]);
    let mut destroyed = sim.snapshot();
    destroyed
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .remove_unit(trader);
    assert_eq!(values(&destroyed), before);
    assert!(destroyed.trade_itinerary(origin, dest).is_some());
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B }),
    )
    .unwrap();
    assert_eq!(values(sim.state()), before);
    assert!(sim.state().trade_itinerary(origin, dest).is_some());
}

#[test]
fn founded_or_transferred_midroute_cities_get_no_retroactive_traffic() {
    let (mut sim, (origin, dest, trader)) = scenario(&[PlayerKind::Major; 3], |w| {
        found(w, C, 21);
        setup(w, 14)
    });
    send(&mut sim, trader, dest);
    let mut s = sim.snapshot();
    let mid = found(&mut s.world_mut(&mut c6_sim::SimRuntime::setup()), C, 8);
    assert!(s.trade_itinerary(origin, dest).unwrap().contains(&plot(8)));
    assert_eq!(traffic(&s, mid), 0);
    let mut s = round_trip(&s).snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.edit_city(mid, |c| {
        c.trading_posts.insert(A.index());
    });
    w.transfer_city(mid, B);
    assert_eq!(traffic(w.state(), mid), 0);
    assert!(
        !w.state()
            .cities()
            .get(mid)
            .unwrap()
            .trading_posts
            .contains(A.index())
    );
    assert_eq!(traffic(w.state(), dest), 1);
    w.remove_city(dest);
    assert_eq!(traffic(w.state(), mid), 0);
    assert!(w.state().trade_itinerary(origin, dest).is_none());
    assert!(w.state().trade_routes().is_empty());
    assert_eq!(w.state().units().get(trader).unwrap().plot, plot(2));
}

fn close_corridor(w: &mut WorldMut<'_>) {
    for row in 0..8 {
        w.set_terrain(PlotId::new(24 * row + 5), Terrain::Mountain, false);
    }
}

#[test]
fn forward_history_authorizes_dispatch_but_a_reverse_path_only_supplies_the_itinerary() {
    let detour: Vec<_> = std::iter::once(plot(2))
        .chain((3..=8).map(|x| PlotId::new(4 * 24 + x)))
        .chain([plot(8)])
        .collect();
    for blocked in [false, true] {
        let (mut sim, (origin, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
            let t = setup(w, 8);
            w.remember_itinerary(t.1, t.0, detour.iter().rev().copied().collect());
            if blocked {
                close_corridor(w);
            }
            t
        });
        assert_eq!(allowed(&sim, trader, dest), !blocked);
        if !blocked {
            send(&mut sim, trader, dest);
            assert_eq!(
                sim.state().trade_routes().iter().next().unwrap().1.path,
                detour
            );
        } else {
            let mut s = sim.snapshot();
            let forward: Vec<_> = (2..=8).map(plot).collect();
            s.world_mut(&mut c6_sim::SimRuntime::setup())
                .remember_itinerary(origin, dest, forward.clone());
            let mut loaded = round_trip(&s);
            assert!(allowed(&loaded, trader, dest));
            send(&mut loaded, trader, dest);
            assert_eq!(
                loaded.state().trade_routes().iter().next().unwrap().1.path,
                forward
            );
            let mut transferred = loaded.snapshot();
            transferred
                .world_mut(&mut c6_sim::SimRuntime::setup())
                .transfer_city(dest, A);
            assert!(transferred.trade_routes().is_empty());
            assert!(transferred.trade_itinerary(origin, dest).is_none());
            assert!(transferred.trade_itinerary(dest, origin).is_none());
        }
    }
}

#[test]
fn idle_activation_replaces_only_successful_paths_and_leaves_active_ones_intact() {
    let (mut sim, (origin, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
        let t = setup(w, 8);
        spawn(w, A, UnitKind::Trader, 2);
        t
    });
    let advance = |sim: &mut Simulator| {
        sim.execute(A, Command::EndTurn).unwrap();
        sim.execute(B, Command::EndTurn).unwrap();
    };
    assert!(sim.state().trade_itinerary(origin, dest).is_none());
    advance(&mut sim);
    let direct: Vec<_> = (2..=8).map(plot).collect();
    assert_eq!(
        sim.state().trade_itinerary(origin, dest),
        Some(direct.as_slice())
    );
    let mut blocked = sim.snapshot();
    close_corridor(&mut blocked.world_mut(&mut c6_sim::SimRuntime::setup()));
    let mut resumed = round_trip(&blocked);
    advance(&mut resumed);
    assert!(allowed(&resumed, trader, dest));
    assert_eq!(
        resumed.state().trade_itinerary(origin, dest),
        Some(direct.as_slice())
    );

    let mut s = sim.snapshot();
    for x in 3..=8 {
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .set_route(PlotId::new(4 * 24 + x), RouteTier::Railroad);
    }
    let mut active = round_trip(&s);
    send(&mut active, trader, dest);
    advance(&mut active);
    assert_eq!(
        active.state().trade_itinerary(origin, dest),
        Some(direct.as_slice())
    );
    let mut idle = round_trip(&s);
    advance(&mut idle);
    assert_ne!(
        idle.state().trade_itinerary(origin, dest).unwrap(),
        direct.as_slice()
    );
}

#[test]
fn fractional_route_income_combines_before_conversion_to_hundredths() {
    let (mut sim, (origin, b, c, t, u)) = scenario(&[PlayerKind::Major; 2], |w| {
        let (origin, b, t) = setup(w, 8);
        let c = found(w, B, 14);
        w.set_route(plot(3), RouteTier::Railroad);
        (origin, b, c, t, spawn(w, A, UnitKind::Trader, 2))
    });
    send(&mut sim, t, b);
    send(&mut sim, u, c);
    let s = sim.state();
    let raw = |dest| {
        let path = s.trade_itinerary(origin, dest).unwrap();
        let score = 2 * path[1..]
            .iter()
            .filter(|&&p| s.board().route(p) == RouteTier::Railroad)
            .count();
        3 * (256 + score * 256 / path.len())
    };
    let expected = (raw(b) + raw(c)) * 100 / 256;
    assert_eq!(income(&sim, origin).gold, expected as i32);
    assert!(expected > raw(b) * 100 / 256 + raw(c) * 100 / 256);
}

#[test]
fn plunder_uses_q8_until_final_gold_and_releases_the_city_without_a_post() {
    let (mut sim, (origin, destination, unit)) =
        scenario_at_speed(&[PlayerKind::Major; 3], c6_rules::GameSpeed::Epic, |w| {
            found(w, A, 2);
            let origin = found(w, B, 7);
            let destination = found(w, C, 17);
            w.set_war(A, B, true);
            w.set_route(plot(12), RouteTier::Railroad);
            let trader = spawn(w, B, UnitKind::Trader, 10);
            w.add_trade_route(c6_sim::state::TradeRoute {
                owner: B,
                origin,
                destination,
                trader_unit: trader,
                path: (7..=17).map(plot).collect(),
                started_turn: 1,
                turns_remaining: 20,
            });
            (origin, destination, spawn(w, A, UnitKind::Warrior, 10))
        });
    assert_eq!(traffic(sim.state(), destination), 1);
    sim.execute(
        A,
        Command::Combat(CombatOrder::Occupy(unit, Occupation::Plunder)),
    )
    .unwrap();
    // (3 + 3 * floor(2*256/11)/256) * 15 = 53.08. The rounded
    // hundredths display would incorrectly give only 52 gold.
    assert_eq!(sim.state().players().get(A).unwrap().gold, 5300);
    assert_eq!(traffic(sim.state(), destination), 0);
    assert!(sim.state().trade_itinerary(origin, destination).is_some());
    assert!(
        !sim.state()
            .cities()
            .get(destination)
            .unwrap()
            .trading_posts
            .contains(B.index())
    );
}

#[test]
fn transfer_scrubs_old_owner_traffic_and_does_not_reassign_the_edge() {
    let (mut sim, (origin, mid, dest, trader)) = scenario(&[PlayerKind::Major; 3], |w| {
        let (a, b, t) = setup(w, 14);
        let mid = found(w, C, 8);
        w.edit_city(mid, |c| {
            c.trading_posts.insert(A.index());
        });
        (a, mid, b, t)
    });
    send(&mut sim, trader, dest);
    assert_eq!(traffic(sim.state(), mid), 1);
    let mut s = sim.snapshot();
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .transfer_city(mid, B);
    let mut s = round_trip(&s).snapshot();
    assert_eq!(traffic(&s, mid), 0);
    assert_eq!(traffic(&s, dest), 1);
    assert!(s.trade_itinerary(origin, dest).is_some());
    assert!(
        !s.cities()
            .get(mid)
            .unwrap()
            .trading_posts
            .contains(A.index())
    );
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .remove_unit(trader);
    assert_eq!(traffic(&s, mid), 0);
    assert_eq!(traffic(&s, dest), 0);
}
