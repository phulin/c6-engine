use super::*;
use c6_core::{Direction, MovementPoints as Mp, RouteTier};
use c6_rules::Feature;

fn replay(sim: &mut Simulator, order: MovementOrder) {
    let mut copy = restore(sim);
    let cmd = Command::Movement(order);
    sim.validate(A, &cmd).unwrap();
    assert_eq!(
        sim.execute(A, cmd.clone()).unwrap(),
        copy.execute(A, cmd).unwrap()
    );
    assert_eq!(sim.state(), copy.state());
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
}

#[test]
fn swapping_linked_stacks_wakes_both_queues_and_pays_each_city_route_cap() {
    let i = stock_rules().1;
    let (mut sim, [first, worker, second, charge]) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 4);
        found(w, B, 18);
        w.set_river(plot(4), Direction::East);
        for x in [4, 5] {
            w.set_route(plot(x), RouteTier::Railroad);
        }
        let first = spawn(w, A, i.warrior, 4);
        let second = spawn(w, A, i.warrior, 5);
        let worker = spawn(w, A, i.builder, 4);
        let charge = spawn(w, A, i.builder, 5);
        for (unit, partner) in [(first, worker), (second, charge)] {
            w.link_escort(unit, partner);
            w.edit_unit(partner, |u| {
                u.standing_order = StandingOrder::MoveTo {
                    destination: plot(9),
                    allow_attack: false,
                }
            });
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
    replay(&mut sim, SwapUnits { first, second });
    for (member, x) in [(first, 5), (worker, 5), (second, 4), (charge, 4)] {
        let unit = sim.state().units().get(member).unwrap();
        assert_eq!(
            (unit.plot, unit.standing_order, unit.movement),
            (
                plot(x),
                StandingOrder::None,
                Mp::from_whole(2) - Mp::QUARTER
            )
        );
        assert!(
            sim.snapshot()
                .world_mut(&mut DeltaLog::new())
                .take_waypoints(member)
                .is_empty()
        );
    }
}

#[test]
fn rail_tunnel_transit_wakes_the_stack_and_clears_the_escort_order() {
    let i = stock_rules().1;
    let (mut sim, (guard, charge)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 1);
        found(w, B, 18);
        for x in 5..=7 {
            w.set_terrain(plot(x), Terrain::Mountain, false);
            w.set_improvement(plot(x), i.mountain_tunnel);
        }
        for x in [4, 8, 9] {
            w.set_route(plot(x), RouteTier::Railroad);
        }
        let guard = spawn(w, A, i.warrior, 4);
        let charge = spawn(w, A, i.builder, 4);
        w.link_escort(guard, charge);
        spawn(w, A, i.builder, 8);
        for x in 4..=9 {
            let p = plot(x);
            w.remember_plot(
                A,
                p,
                c6_sim::visibility::snapshot_plot_for_player(stock_rules().0, w.state(), A, p),
            );
        }
        (guard, charge)
    });
    replay(&mut sim, Sleep { unit: charge });
    let mut q = view(&sim).spatial_queries();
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
            (u.plot, u.movement, u.standing_order),
            (plot(9), Mp::ONE + Mp::HALF, StandingOrder::None)
        );
    }
}

#[test]
fn a_rough_unbridged_river_keeps_both_terrain_costs_but_a_city_edge_is_exempt() {
    let i = stock_rules().1;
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
            spawn(w, A, i.horseman, 4)
        });
        let plan = c6_sim::movement::prepare_step(
            stock_rules().0,
            sim.state(),
            sim.runtime(),
            A,
            unit,
            plot(5),
        )
        .unwrap();
        assert_eq!(plan.cost, Mp::from_whole(cost));
        let left = Mp::from_whole(4) - plan.cost;
        assert_eq!(
            view(&sim)
                .spatial_queries()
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
fn harbor_discount_depends_on_the_last_completed_district_in_travel_order() {
    let (r, i) = stock_rules();
    for landing in [true, false] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 3);
            found(w, B, 18);
            w.player_mut(A).unwrap().insert_tech(i.shipbuilding);
            w.set_terrain(plot(5), Terrain::Coast, false);
            for (x, kind) in [(4, i.campus), (5, i.harbor)] {
                w.claim_plot_for_city(city, plot(x));
                let rt = SimRuntime::rebuild(w.state());
                economy::complete_item(
                    r,
                    w,
                    &rt,
                    city,
                    c6_state::ProductionItem::District {
                        kind,
                        plot: plot(x),
                    },
                );
            }
            let unit = spawn(w, A, i.warrior, if landing { 5 } else { 4 });
            w.edit_unit(unit, |u| u.embarked = landing);
            unit
        });
        let to = plot(if landing { 4 } else { 5 });
        let remaining = if landing { Mp::ZERO } else { Mp::ONE };
        assert_eq!(
            view(&sim)
                .spatial_queries()
                .ordered_route(unit, to)
                .unwrap()[0]
                .remaining,
            remaining
        );
        replay(&mut sim, MoveUnit { unit, to });
        assert_eq!(sim.state().units().get(unit).unwrap().movement, remaining);
    }
}

#[test]
fn fresh_route_after_a_landing_can_continue_beyond_the_cached_turn_boundary() {
    let i = stock_rules().1;
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 5);
        found(w, B, 18);
        w.player_mut(A).unwrap().insert_tech(i.shipbuilding);
        w.set_terrain(plot(4), Terrain::Coast, false);
        let unit = spawn(w, A, i.warrior, 4);
        w.edit_unit(unit, |u| {
            u.embarked = true;
            u.movement = Mp::from_whole(4);
            u.movement_start = u.movement;
        });
        unit
    });
    let mut q = view(&sim).spatial_queries();
    let route = q.route(unit, plot(6)).unwrap();
    assert_eq!(route[0].exit_cost, Mp::from_whole(2));
    assert_eq!(route[1].remaining, Mp::ZERO);
    assert_eq!(route[1].unit_remaining, Some(Mp::from_whole(2)));
    replay(
        &mut sim,
        MoveTo {
            unit,
            destination: plot(6),
        },
    );
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!((u.plot, u.movement), (plot(6), Mp::from_whole(2)));
    let mut q = view(&sim).spatial_queries();
    let fresh = q.ordered_route(unit, plot(8)).unwrap();
    assert_eq!(fresh[1].turn, 0);
    replay(
        &mut sim,
        MoveTo {
            unit,
            destination: plot(8),
        },
    );
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!((u.plot, u.movement), (plot(8), Mp::ZERO));
}
