use super::*;
use c6_core::{ImprovementKind, UnitKind};
use c6_sim::movement::search::MovementPolicy as MovePolicy;

fn passage(w: &mut WorldMut<'_>, end: u32) {
    corridor(w);
    for x in 3..end {
        w.set_terrain(plot(x), Terrain::Mountain, false);
    }
    for x in [3, end - 1] {
        w.set_improvement(plot(x), ImprovementKind::MountainTunnel);
    }
}
fn reveal(w: &mut WorldMut<'_>, end: u32) {
    for x in 2..=end {
        let p = plot(x);
        let m = c6_sim::visibility::snapshot_plot_for_player(stock_rules(), w.state(), A, p);
        w.remember_plot(A, p, m);
    }
}
fn cross(unit: UnitId, to: u32) -> Command {
    Command::Movement(MovementOrder::CrossTunnel { unit, to: plot(to) })
}

#[test]
fn portal_adds_to_the_regular_cost_then_city_and_route_limits_apply() {
    for (rough, city, route, cost) in [
        (false, false, RouteTier::None, Mp::from_whole(3)),
        (true, false, RouteTier::None, Mp::from_whole(5)),
        (false, true, RouteTier::None, Mp::ONE),
        (true, false, RouteTier::Modern, Mp::HALF),
        (false, false, RouteTier::Railroad, Mp::QUARTER),
    ] {
        let (mut sim, u) = scenario(&[PlayerKind::Major; 2], |w| {
            passage(w, 10);
            found(w, A, 0);
            found(w, B, 21);
            if rough {
                w.set_terrain(plot(10), Terrain::Grassland, true);
                w.set_feature(plot(10), Feature::Woods);
            }
            if city {
                found(w, A, 10);
            }
            if route != RouteTier::None {
                for x in [2, 10] {
                    w.set_route(plot(x), route);
                }
            }
            reveal(w, 10);
            spawn(w, A, UnitKind::Warrior, 2)
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(
            v.spatial_queries(Default::default())
                .can_cross_tunnel(u, plot(10))
        );
        let mut q = v.spatial_queries(Default::default());
        let path = q.route(u, plot(10)).unwrap();
        assert_eq!(path.len(), 1);
        assert!(path[0].tunnel);
        assert_eq!(path[0].turn, 0);
        assert_eq!(path[0].remaining, Mp::from_whole(2) - cost);
        let plan = movement::infrastructure::crossing(sim.world(), A, u, plot(10)).unwrap();
        assert_eq!(plan.cost, cost);
        bounds::compare(&sim, u);
        sim.execute(A, cross(u, 10)).unwrap();
        assert_eq!(
            sim.state().units().get(u).unwrap().movement,
            Mp::from_whole(2) - cost
        );
    }
}

#[test]
fn fresh_minimum_does_not_apply_to_partial_movement_and_rail_allows_long_jumps() {
    for rail in [false, true] {
        let (mut sim, u) = scenario(&[PlayerKind::Major; 2], |w| {
            passage(w, 16);
            if rail {
                for x in [2, 16] {
                    w.set_route(plot(x), RouteTier::Railroad);
                }
            }
            let u = spawn(w, A, UnitKind::Scout, 2);
            {
                w.set_unit_has_moved(u, true);
                w.set_unit_movement(u, Mp::QUARTER);
            };
            reveal(w, 16);
            u
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let mut q = v.spatial_queries(Default::default());
        assert_eq!(q.can_cross_tunnel(u, plot(16)), rail);
        assert_eq!(q.route(u, plot(16)).unwrap()[0].turn, u32::from(!rail));
        assert_eq!(q.reach(u, 1).iter().any(|a| a.plot == plot(16)), rail);
        if rail {
            assert!(q.step_bound(u, 1) >= 14);
        }
        bounds::compare(&sim, u);
        assert_eq!(sim.execute(A, cross(u, 16)).is_ok(), rail);
    }
}
#[test]
fn a_shared_tunnel_cannot_bypass_adjacent_terrain() {
    let (mut sim, u) = scenario(&[PlayerKind::Major; 2], |w| {
        let mountain = plot(27);
        found(w, A, 0);
        found(w, B, 21);
        w.set_terrain(mountain, Terrain::Mountain, false);
        w.set_improvement(mountain, ImprovementKind::MountainTunnel);
        w.set_terrain(plot(3), Terrain::Grassland, true);
        w.set_feature(plot(3), Feature::Woods);
        spawn(w, A, UnitKind::Scout, 2)
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(v.distance(plot(2), plot(27)), 1);
    assert_eq!(v.distance(plot(3), plot(27)), 1);
    assert!(
        !v.spatial_queries(Default::default())
            .can_cross_tunnel(u, plot(3))
    );
    assert!(
        !v.spatial_queries(Default::default())
            .route(u, plot(3))
            .unwrap()
            .last()
            .unwrap()
            .tunnel
    );
    assert!(sim.execute(A, cross(u, 3)).is_err());
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: u,
            to: plot(3),
        }),
    )
    .unwrap();
    assert!(sim.state().units().get(u).unwrap().movement.is_zero());
}

#[test]
fn pillage_closes_a_tunnel_exit_in_fog() {
    let (mut sim, u) = scenario(&[PlayerKind::Major; 2], |w| {
        passage(w, 12);
        reveal(w, 12);
        w.set_improvement_pillaged(plot(11), true);
        spawn(w, A, UnitKind::Warrior, 2)
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(!v.is_visible(plot(11)));
    assert!(
        !v.spatial_queries(Default::default())
            .can_cross_tunnel(u, plot(12))
    );
    assert!(
        v.spatial_queries(Default::default())
            .ordered(u, plot(12), MovePolicy::KNOWN)
            .is_none_or(|path| !path[0].tunnel)
    );
    assert!(sim.execute(A, cross(u, 12)).is_err());
    assert_eq!(sim.state().units().get(u).unwrap().plot, plot(2));
}

#[test]
fn a_friendly_rail_exit_can_be_crossed_in_transit_but_cannot_be_a_stop() {
    let (mut sim, u) = scenario(&[PlayerKind::Major; 2], |w| {
        passage(w, 10);
        found(w, A, 0);
        found(w, B, 21);
        for x in [2, 10, 11] {
            w.set_route(plot(x), RouteTier::Railroad);
        }
        reveal(w, 11);
        spawn(w, A, UnitKind::Warrior, 10);
        spawn(w, A, UnitKind::Warrior, 2)
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(
        !v.spatial_queries(Default::default())
            .can_cross_tunnel(u, plot(10))
    );
    let mut q = v.spatial_queries(Default::default());
    let path = q.ordered(u, plot(11), MovePolicy::KNOWN).unwrap();
    assert!(path[0].tunnel && !path[0].can_stop);
    assert_eq!(path.last().unwrap().remaining, Mp::from_whole(2) - Mp::HALF);
    assert!(sim.execute(A, cross(u, 10)).is_err());
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveVia {
            unit: u,
            destination: plot(11),
            via: vec![plot(10)],
        }),
    )
    .unwrap();
    assert_eq!(sim.state().units().get(u).unwrap().plot, plot(11));
}

#[test]
fn tunnel_built_after_exploration_opens_a_fogged_exit_without_reporting_the_rail() {
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        corridor(w);
        found(w, A, 0);
        found(w, B, 21);
        for x in 3..12 {
            w.set_terrain(plot(x), Terrain::Mountain, false);
        }
        w.set_improvement(plot(3), ImprovementKind::MountainTunnel);
        reveal(w, 12);
        w.set_route(plot(11), RouteTier::Railroad);
        w.set_improvement(plot(11), ImprovementKind::MountainTunnel);
        spawn(w, A, UnitKind::Warrior, 2)
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(!v.is_visible(plot(11)));
    let exit = v.remembered_plot(plot(11)).unwrap();
    assert_eq!(exit.improvement, ImprovementKind::MountainTunnel);
    assert_eq!(exit.route, RouteTier::None);
    assert!(
        v.spatial_queries(Default::default())
            .can_cross_tunnel(unit, plot(12))
    );
    assert!(
        v.spatial_queries(Default::default())
            .route(unit, plot(12))
            .unwrap()[0]
            .tunnel
    );
    sim.execute(A, cross(unit, 12)).unwrap();
    assert_eq!(sim.state().units().get(unit).unwrap().plot, plot(12));
}
