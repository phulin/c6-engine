use super::*;
use c6_core::ImprovementKind;

fn range(w: &mut WorldMut<'_>, land: impl IntoIterator<Item = u32>, sources: &[u32]) {
    for i in 0..192 {
        w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
    }
    for x in land {
        w.set_terrain(plot(x), Terrain::Grassland, false);
    }
    for &x in sources {
        w.set_improvement(plot(x), ImprovementKind::MountainTunnel);
    }
}

fn itinerary(s: &Simulator) -> &[PlotId] {
    &s.state().trade_routes().iter().next().unwrap().1.path
}

#[test]
fn one_link_charges_one_leg_and_the_trader_reverses_after_reload() {
    for (end, ok) in [(8, false), (9, true)] {
        let (mut sim, (_, dest, t)) = scenario(&[PlayerKind::Major; 2], |w| {
            range(w, (2..5).chain(end + 1..=22), &[5, end]);
            setup(w, 22)
        });
        assert_eq!(allowed(&sim, t, dest), ok);
        if !ok {
            continue;
        }
        send(&mut sim, t, dest);
        let path: Vec<_> = (2..=4).chain(10..=22).map(plot).collect();
        assert_eq!(itinerary(&sim), path);
        for step in 1..=30usize {
            if step == 3 {
                let v = PlayerView::from_simulator(&sim, A).unwrap();
                assert!(
                    !v.spatial_queries(Default::default())
                        .can_cross_tunnel(t, plot(10))
                );
                assert!(
                    sim.execute(
                        A,
                        Command::Movement(MovementOrder::CrossTunnel {
                            unit: t,
                            to: plot(10)
                        })
                    )
                    .is_err()
                );
                let data = serde_json::to_vec(&sim.snapshot()).unwrap();
                sim = Simulator::from_snapshot(serde_json::from_slice(&data).unwrap());
            }
            sim.execute(A, Command::EndTurn).unwrap();
            assert_eq!(
                sim.state().units().get(t).unwrap().plot,
                path[15 - step.abs_diff(15)]
            );
            for x in 5..=9 {
                assert_eq!(sim.state().board().route(plot(x)), RouteTier::None);
            }
            if step != 30 {
                sim.execute(B, Command::EndTurn).unwrap();
            }
        }
        assert!(sim.state().trade_routes().is_empty());
    }
}

#[test]
fn cheapest_trade_path_can_start_away_from_the_target() {
    let (mut sim, (_, dest, t)) = scenario(&[PlayerKind::Major; 2], |w| {
        range(w, 1..=12, &[0, 13]);
        let trip = setup(w, 10);
        for x in 3..10 {
            w.set_route(plot(x), RouteTier::Railroad);
        }
        trip
    });
    send(&mut sim, t, dest);
    // Cost 700 via the western portal, versus 870 by direct rail.
    assert_eq!(itinerary(&sim), [2, 1, 12, 11, 10].map(plot));
}

#[test]
fn equal_trade_exits_follow_registration_order_and_repair() {
    for (sources, reopen, found_after, exit) in [
        ([3, 8, 58], false, false, 34),
        ([3, 58, 8], false, false, 9),
        ([3, 8, 58], true, false, 9),
        // Founding on 2 annexes and re-registers the unowned entrance on 3.
        ([3, 8, 58], false, true, 9),
    ] {
        let (mut sim, (_, dest, t)) = scenario(&[PlayerKind::Major; 2], |w| {
            if found_after {
                range(w, [2, 9, 10, 34], &sources);
                return setup(w, 10);
            }
            range(w, [2, 9, 10, 34], &[]);
            let trip = setup(w, 10);
            for x in sources {
                w.set_improvement(plot(x), ImprovementKind::MountainTunnel);
            }
            if reopen {
                w.set_improvement_pillaged(plot(8), true);
                w.set_improvement_pillaged(plot(8), false);
            }
            trip
        });
        send(&mut sim, t, dest);
        assert_eq!(
            itinerary(&sim),
            [2, exit, 10].map(plot),
            "{sources:?} {reopen} {found_after}"
        );
    }
}

#[test]
fn destination_order_follows_players_then_their_city_rosters() {
    let (sim, (t, domestic, international)) = scenario(&[PlayerKind::Major; 2], |w| {
        let (_, foreign, t) = setup(w, 8);
        (t, found(w, A, 14), foreign)
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(v.legal_trade_destinations(t), [domestic, international]);
}
