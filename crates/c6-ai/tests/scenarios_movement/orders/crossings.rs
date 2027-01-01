use super::*;
use c6_core::{Direction, MovementPoints as Mp, RouteTier};
use c6_core::{DistrictKind, TechKind, UnitKind};
use c6_rules::Feature;
use c6_sim::movement::search::MovementPolicy as MovePolicy;

fn replay(sim: &mut Simulator, order: MovementOrder) {
    let mut copy = restore(sim);
    let cmd = Command::Movement(order);
    sim.validate(A, &cmd).unwrap();
    assert_eq!(
        sim.execute(A, cmd.clone()).unwrap(),
        copy.execute(A, cmd).unwrap()
    );
    assert_eq!(sim.state(), copy.state());
}

#[test]
fn swapping_linked_stacks_wakes_both_queues_and_pays_each_city_route_cap() {
    let (mut sim, [first, worker, second, charge]) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 4);
        found(w, B, 18);
        w.set_river(plot(4), Direction::East);
        for x in [4, 5] {
            w.set_route(plot(x), RouteTier::Railroad);
        }
        let first = spawn(w, A, UnitKind::Warrior, 4);
        let second = spawn(w, A, UnitKind::Warrior, 5);
        let worker = spawn(w, A, UnitKind::Builder, 4);
        let charge = spawn(w, A, UnitKind::Builder, 5);
        for (unit, partner) in [(first, worker), (second, charge)] {
            w.link_escort(unit, partner);
            w.set_unit_orders(
                partner,
                UnitOrders::active(c6_sim::state::UnitOperation::MoveTo {
                    destination: plot(9),
                    mode: c6_sim::state::MoveMode::Ordinary,
                }),
            );
            w.set_waypoints(
                partner,
                vec![Waypoint {
                    plot: plot(9),
                    tunnel: false,
                    turn: 2,
                    unseen: false,
                }],
            );
        }
        [first, worker, second, charge]
    });
    assert!(view(&sim).can_swap_units(first, second));
    replay(
        &mut sim,
        SwapUnits {
            avoid_danger: false,
            unit: first,
            to: plot(5),
        },
    );
    for (member, x) in [(first, 5), (worker, 5), (second, 4), (charge, 4)] {
        let unit = sim.state().units().get(member).unwrap();
        assert_eq!(
            (unit.plot, unit.orders, unit.movement),
            (plot(x), UnitOrders::IDLE, Mp::from_whole(2) - Mp::QUARTER)
        );
        assert!(
            sim.snapshot()
                .world_mut(&mut c6_sim::SimRuntime::setup())
                .take_waypoints(member)
                .is_empty()
        );
    }
}

#[test]
fn rail_tunnel_transit_wakes_the_stack_and_clears_the_escort_order() {
    let (mut sim, (guard, charge)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 1);
        found(w, B, 18);
        for x in 5..=7 {
            w.set_terrain(plot(x), Terrain::Mountain, false);
            w.set_improvement(plot(x), c6_core::ImprovementKind::MountainTunnel);
        }
        for x in [4, 8, 9] {
            w.set_route(plot(x), RouteTier::Railroad);
        }
        let guard = spawn(w, A, UnitKind::Warrior, 4);
        let charge = spawn(w, A, UnitKind::Builder, 4);
        w.link_escort(guard, charge);
        spawn(w, A, UnitKind::Builder, 8);
        for x in 4..=9 {
            let p = plot(x);
            w.remember_plot(
                A,
                p,
                c6_sim::visibility::snapshot_plot_for_player(w.state(), A, p),
            );
        }
        (guard, charge)
    });
    replay(&mut sim, Sleep { unit: charge });
    let mut q = view(&sim).spatial_queries(Default::default());
    let path = q.route(guard, plot(9)).unwrap();
    assert!(path[0].tunnel && !path[0].can_stop);
    assert_eq!(path[1].remaining, Mp::ONE + Mp::HALF);
    replay(
        &mut sim,
        MoveVia {
            unit: guard,
            via: vec![plot(8)],
            destination: plot(9),
        },
    );
    for id in [guard, charge] {
        let u = sim.state().units().get(id).unwrap();
        assert_eq!(
            (u.plot, u.movement, u.orders),
            (plot(9), Mp::ONE + Mp::HALF, UnitOrders::IDLE)
        );
    }
}

#[test]
fn a_rough_unbridged_river_keeps_both_terrain_costs_but_a_city_edge_is_exempt() {
    for (city, tier, cost) in [
        (false, RouteTier::Ancient, 5),
        (true, RouteTier::Ancient, 1),
        (false, RouteTier::Classical, 1),
    ] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, if city { 4 } else { 1 });
            found(w, B, 18);
            w.set_river(plot(4), Direction::East);
            w.set_terrain(plot(5), Terrain::Grassland, true);
            w.set_feature(plot(5), Feature::Woods);
            for x in [4, 5] {
                w.set_route(plot(x), tier);
            }
            spawn(w, A, UnitKind::Horseman, 4)
        });
        let plan = c6_sim::movement::prepare_step(sim.state(), A, unit, plot(5)).unwrap();
        assert_eq!(plan.cost, Mp::from_whole(cost));
        let left = Mp::from_whole(4) - plan.cost;
        assert_eq!(
            view(&sim)
                .spatial_queries(Default::default())
                .reach(unit, 1)
                .iter()
                .find(|a| a.plot == plot(5))
                .unwrap()
                .remaining,
            left
        );
        replay(&mut sim, MoveUnit { unit, to: plot(5) });
        assert_eq!(sim.state().units().get(unit).unwrap().movement, left);
    }
}

#[test]
fn embarking_into_a_harbor_and_leaving_it_in_sea_domain_both_cost_one() {
    for landing in [true, false] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 3);
            found(w, B, 18);
            w.grant_tech(A, TechKind::Shipbuilding);
            w.set_terrain(plot(5), Terrain::Coast, false);
            for (x, kind) in [(4, DistrictKind::Campus), (5, DistrictKind::Harbor)] {
                w.claim_plot_for_city(city, plot(x));
                economy::complete_item(
                    w,
                    city,
                    c6_sim::state::ProductionItem::District {
                        kind,
                        plot: plot(x),
                    },
                );
            }
            let unit = spawn(w, A, UnitKind::Warrior, if landing { 5 } else { 4 });
            w.set_unit_embarked(unit, landing);
            unit
        });
        let to = plot(if landing { 4 } else { 5 });
        // Embarking reads the destination's FreeEmbark flag. On the
        // return trip the Harbor already allows the starting sea domain,
        // so Disembarking skips the shore surcharge entirely.
        let remaining = Mp::ONE;
        assert_eq!(
            view(&sim)
                .spatial_queries(Default::default())
                .ordered(unit, to, MovePolicy::MOVE)
                .unwrap()[0]
                .remaining,
            remaining
        );
        replay(&mut sim, MoveUnit { unit, to });
        assert_eq!(sim.state().units().get(unit).unwrap().movement, remaining);
    }
}

#[test]
fn city_landing_caps_the_warrior_before_both_live_steps() {
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 5);
        found(w, B, 18);
        w.grant_tech(A, TechKind::Shipbuilding);
        w.set_terrain(plot(4), Terrain::Coast, false);
        let unit = spawn(w, A, UnitKind::Warrior, 4);
        w.set_unit_embarked(unit, true);
        w.set_unit_movement(unit, Mp::from_whole(4));
        w.set_unit_movement_start(unit, w.unit(unit).movement);
        unit
    });
    let mut q = view(&sim).spatial_queries(Default::default());
    let route = q.route(unit, plot(6)).unwrap();
    // The city accepts the starting sea domain, so no shore surcharge applies.
    assert_eq!(route[0].exit_cost, Mp::ZERO);
    assert_eq!(route[1].remaining, Mp::from_whole(2));
    assert_eq!(route[1].unit_remaining, Some(Mp::ZERO));
    replay(
        &mut sim,
        MoveTo {
            unit,
            destination: plot(6),
        },
    );
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!((u.plot, u.movement), (plot(6), Mp::ZERO));
    let mut q = view(&sim).spatial_queries(Default::default());
    let fresh = q.ordered(unit, plot(8), MovePolicy::MOVE).unwrap();
    assert_eq!(fresh[0].turn, 1);
}

#[test]
fn great_admirals_need_ocean_access_even_without_an_escort() {
    for unlocked in [false, true] {
        let (sim, admiral) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 3);
            found(w, B, 17);
            if unlocked {
                w.grant_tech(A, TechKind::Cartography);
            }
            w.set_terrain(plot(4), Terrain::Coast, false);
            w.set_terrain(plot(5), Terrain::Ocean, false);
            spawn(w, A, UnitKind::GreatAdmiral, 4)
        });
        assert_eq!(view(&sim).can_step(admiral, plot(5)), unlocked);
    }
}

#[test]
fn an_embarked_formation_cannot_route_through_a_peaceful_embarked_defender() {
    for (owner, kind) in [
        (A, UnitKind::Crossbowman),
        (B, UnitKind::Crossbowman),
        (B, UnitKind::Builder),
    ] {
        let (sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 3);
            found(w, B, 17);
            for x in 4..=6 {
                w.set_terrain(plot(x), Terrain::Coast, false);
            }
            for player in [A, B] {
                w.grant_tech(player, TechKind::Shipbuilding);
            }
            let unit = spawn(w, A, UnitKind::Warrior, 4);
            let other = spawn(w, owner, kind, 5);
            w.set_unit_embarked(unit, true);
            w.set_unit_embarked(other, true);
            unit
        });
        let mut q = view(&sim).spatial_queries(Default::default());
        let path = q.ordered(unit, plot(6), MovePolicy::KNOWN).unwrap();
        assert_eq!(path[0].plot == plot(5), owner == A);
    }
}
