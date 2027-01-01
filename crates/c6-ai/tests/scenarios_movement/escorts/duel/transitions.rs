//! Formation operations in the README match and controlled placements.
use super::*;
use c6_core::{ImprovementKind, UnitKind};
use c6_sim::movement::search::MovementPolicy as MovePolicy;

fn replay(sim: &mut Simulator, cmd: Command) {
    let bytes = bincode::serialize(sim.state()).unwrap();
    let mut copy = Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap());
    sim.validate(A, &cmd).unwrap();
    sim.execute(A, cmd.clone()).unwrap();
    copy.execute(A, cmd).unwrap();
    assert_eq!(sim.state(), copy.state());
}

#[test]
fn swap_moves_support_first_on_both_sides_and_preserves_the_attackers_own_budget() {
    let (mut sim, p, (left, right)) = duel(|w, p| {
        let mut group = |plot| {
            let pair =
                [UnitKind::BatteringRam, UnitKind::Warrior].map(|kind| spawn_at(w, A, kind, plot));
            w.link_escort(pair[0], pair[1]);
            for id in pair {
                w.set_unit_orders(id, UnitOrders::SLEEP);
            }
            pair
        };
        (group(p.beach), group(p.inland))
    });
    let [first, second] = [left[1], right[1]];
    assert!(view(&sim).can_swap_units(first, second));
    let costs = [(first, p.beach, p.inland), (second, p.inland, p.beach)].map(|(id, from, to)| {
        c6_sim::movement::evaluate_step(sim.state(), id, from, to, false, true)
            .unwrap()
            .cost
    });
    replay(
        &mut sim,
        Command::Movement(MovementOrder::SwapUnits {
            avoid_danger: false,
            unit: first,
            to: p.inland,
        }),
    );
    for (members, to, cost) in [(left, p.inland, costs[0]), (right, p.beach, costs[1])] {
        assert_group(&sim, &members);
        assert_eq!(sim.state().units_at(to).collect::<Vec<_>>(), members);
        for id in members {
            let u = view(&sim).own_unit(id).unwrap();
            assert_eq!(u.orders, UnitOrders::IDLE);
            assert_eq!(u.movement, u.movement_start.spend(cost));
        }
    }
}

#[test]
fn surviving_unit_retains_last_formation_location_through_death_or_exit() {
    for death in [true, false] {
        let (mut sim, (guard, civilian)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 18);
            spawn(w, A, UnitKind::Warrior, 9); // Keep the destination observed after the death.
            let guard = spawn(w, A, UnitKind::Warrior, 5);
            let civilian = spawn(w, A, UnitKind::Builder, 5);
            w.link_escort(guard, civilian);
            w.move_one(civilian, plot(7));
            if death {
                w.delay_unit_death(civilian);
            }
            (guard, civilian)
        });
        if !death {
            replay(
                &mut sim,
                Command::Movement(MovementOrder::BreakEscort { unit: civilian }),
            );
        }
        assert_group(&sim, &[guard]);
        let u = view(&sim).own_unit(guard).unwrap();
        assert_eq!((u.plot, sim.state().formation_plot(u)), (plot(5), plot(7)));
        assert!(!view(&sim).can_step(guard, plot(4)));
        assert!(view(&sim).can_step(guard, plot(8)));
        assert_eq!(
            view(&sim)
                .spatial_queries(Default::default())
                .route(guard, plot(8))
                .unwrap()
                .len(),
            1
        );
        replay(
            &mut sim,
            Command::Movement(MovementOrder::MoveTo {
                unit: guard,
                destination: plot(8),
            }),
        );
        let u = view(&sim).own_unit(guard).unwrap();
        assert_eq!((u.plot, sim.state().formation_plot(u)), (plot(8), plot(8)));
        assert_eq!(u.movement, Mp::ONE);
        assert!(sim.state().units_at(plot(5)).next().is_none());
    }
}

#[test]
fn split_target_uses_first_members_placement_and_keeps_its_lock_and_location() {
    let (mut sim, (guard, civilian, ram, other)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        let guard = spawn(w, A, UnitKind::Warrior, 5);
        let civilian = spawn(w, A, UnitKind::Builder, 5);
        w.set_unit_moved_into_zoc(guard, true);
        w.link_escort(guard, civilian);
        w.move_one(civilian, plot(7));
        let ram = spawn(w, A, UnitKind::BatteringRam, 5);
        let other = spawn(w, A, UnitKind::BatteringRam, 7);
        (guard, civilian, ram, other)
    });
    assert!(!view(&sim).can_escort(other, civilian));
    link(&mut sim, ram, civilian);
    assert_group(&sim, &[guard, civilian, ram]);
    let u = view(&sim).own_unit(ram).unwrap();
    assert_eq!(sim.state().formation_plot(u), plot(7));
    assert!(u.moved_into_zoc);
    replay(
        &mut sim,
        Command::Movement(MovementOrder::BreakEscort { unit: ram }),
    );
    assert!(!view(&sim).own_unit(ram).unwrap().moved_into_zoc);
    assert!(view(&sim).can_step(ram, plot(4)));
    assert!(!view(&sim).can_step(guard, plot(8)));
}

#[test]
fn outward_swap_allows_a_stacked_escort_and_support_is_not_the_attack_issuer() {
    let (mut sim, (first, second, ram, block)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        w.set_war(A, B, true);
        let first = spawn(w, A, UnitKind::Warrior, 5);
        let second = spawn(w, A, UnitKind::Warrior, 6);
        let ram = spawn(w, A, UnitKind::BatteringRam, 5);
        w.link_escort(ram, first);
        let block = spawn(w, A, UnitKind::BatteringRam, 6);
        spawn(w, B, UnitKind::Warrior, 7);
        (first, second, ram, block)
    });
    let swap = Command::Movement(MovementOrder::SwapUnits {
        avoid_danger: false,
        unit: first,
        to: plot(6),
    });
    // The first MoveTo ignores stacking even for the escort (Windows 56, 1480825).
    let mut unlinked = Simulator::from_snapshot(sim.snapshot());
    assert!(view(&sim).can_swap_units(first, second));
    assert!(unlinked.submit_operation(A, swap.clone()).unwrap());
    for (id, at) in [(first, 6), (ram, 6), (block, 6), (second, 5)] {
        assert_eq!(unlinked.state().units().get(id).unwrap().plot, plot(at));
    }
    link(&mut sim, block, second);
    let mut query = view(&sim).spatial_queries(Default::default());
    assert!(
        query
            .attack_positions(first, AttackMode::Melee, plot(7))
            .iter()
            .any(|a| a.plot == plot(6) && a.occupant == Some(second))
    );
    replay(&mut sim, swap);
    let v = view(&sim);
    assert!(!v.can_attack(ram, AttackMode::Melee, plot(7)));
    assert!(v.can_attack(first, AttackMode::Melee, plot(7)));
    assert!(
        v.projected_attack(first, AttackMode::Melee, plot(7))
            .is_some()
    );
    replay(
        &mut sim,
        Command::Combat(CombatOrder::Attack {
            attacker: first,
            mode: AttackMode::Melee,
            plot: plot(7),
        }),
    );
    assert_group(&sim, &[ram, first]);
}

#[test]
fn retained_fog_boundary_replans_after_reveal_on_both_sides_of_resume() {
    let (mut sim, (guard, ram)) = scenario(&[PlayerKind::Major; 2], |w| {
        spawn(w, A, UnitKind::Settler, 1);
        spawn(w, B, UnitKind::Settler, 20);
        let guard = spawn(w, A, UnitKind::Warrior, 4);
        let ram = spawn(w, A, UnitKind::BatteringRam, 4);
        w.link_escort(ram, guard);
        (guard, ram)
    });
    assert!(!view(&sim).is_visible(plot(7)));
    replay(
        &mut sim,
        Command::Movement(MovementOrder::MoveTo {
            unit: guard,
            destination: plot(10),
        }),
    );
    let mut saved = sim.snapshot();
    let path = saved
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .take_waypoints(guard);
    assert_eq!(
        path.iter()
            .filter(|a| a.unseen)
            .map(|a| a.plot)
            .collect::<Vec<_>>(),
        [plot(10), plot(7)]
    );
    assert!(view(&sim).is_visible(plot(7)));
    let mut restored = Simulator::from_snapshot(
        bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap(),
    );
    for x in [8, 10] {
        for game in [&mut sim, &mut restored] {
            game.execute(A, Command::EndTurn).unwrap();
            game.execute(B, Command::EndTurn).unwrap();
            assert_group(game, &[ram, guard]);
            assert_eq!(view(game).own_unit(ram).unwrap().plot, plot(x));
        }
        assert_eq!(sim.state(), restored.state());
    }
}

#[test]
fn linked_support_and_garrison_keep_their_own_combat_roles() {
    let (mut sim, p, (guard, ram, defender, city)) = duel(|w, p| {
        let settler = spawn_at(w, B, UnitKind::Settler, p.inland);
        let city = lifecycle::apply_found_city(w, B, settler, p.inland, "Chang'an".into());
        w.set_city_outer_hp(city, 100);
        w.set_city_outer_max_hp(city, 100);
        let defender = spawn_at(w, B, UnitKind::Swordsman, p.inland);
        let worker = spawn_at(w, B, UnitKind::Builder, p.inland);
        w.link_escort(worker, defender);
        let guard = spawn_at(w, A, UnitKind::Warrior, p.beach);
        let ram = spawn_at(w, A, UnitKind::BatteringRam, p.beach);
        w.link_escort(ram, guard);
        (guard, ram, defender, city)
    });
    let v = view(&sim);
    let mode = AttackMode::Melee;
    assert!(!v.can_attack(ram, mode, p.inland));
    assert!(v.can_attack(guard, mode, p.inland));
    let forecast = v.projected_attack(guard, mode, p.inland).unwrap().forecast;
    assert!(forecast.wall_damage > 0);
    assert!(
        v.spatial_queries(Default::default())
            .ordered(ram, p.inland, MovePolicy::PREVIEW)
            .is_none()
    );
    replay(
        &mut sim,
        Command::Movement(MovementOrder::AttackMove {
            unit: guard,
            destination: p.inland,
        }),
    );
    assert_group(&sim, &[ram, guard]);
    assert!(sim.state().cities().get(city).unwrap().outer_hp < 100);
    assert_eq!(sim.state().units().get(defender).unwrap().hp, 100);
    assert_eq!(view(&sim).own_unit(ram).unwrap().xp, 0);
}

#[test]
fn shared_path_reassignment_only_invalidates_when_a_participant_clears_an_order() {
    for pending in [false, true] {
        let (mut sim, (guard, ram, builder)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 18);
            let guard = spawn(w, A, UnitKind::Warrior, 5);
            let ram = spawn(w, A, UnitKind::BatteringRam, 5);
            let builder = spawn(w, A, UnitKind::Builder, 5);
            w.link_escort(guard, ram);
            for id in [guard, builder] {
                if id == guard || pending {
                    w.set_unit_orders(
                        id,
                        UnitOrders::active(c6_sim::state::UnitOperation::MoveTo {
                            destination: plot(6),
                            mode: c6_sim::state::MoveMode::Ordinary,
                        }),
                    );
                }
            }
            w.set_waypoints(
                guard,
                vec![c6_sim::state::game::Waypoint {
                    plot: plot(6),
                    turn: 1,
                    tunnel: false,
                    unseen: false,
                }],
            );
            (guard, ram, builder)
        });
        link(&mut sim, builder, ram);
        assert_group(&sim, &[guard, ram, builder]);
        assert!(view(&sim).can_cancel(guard));
        assert_eq!(
            sim.snapshot()
                .world_mut(&mut c6_sim::SimRuntime::setup())
                .take_waypoints(guard)
                .is_empty(),
            pending
        );
    }
}

#[test]
fn worker_finishing_moves_spends_the_old_formations_first_step_only() {
    for (charges, split_worker, free_step) in [(1, true, true), (2, true, false), (2, false, true)]
    {
        let (mut sim, (guard, builder)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 18);
            w.set_terrain(plot(4), Terrain::Grassland, true);
            w.set_feature(plot(4), Feature::Woods);
            let guard = spawn(w, A, UnitKind::Warrior, 3);
            let builder = spawn(w, A, UnitKind::Builder, 3);
            w.set_unit_charges(builder, charges);
            (guard, builder)
        });
        link(&mut sim, guard, builder);
        assert!(view(&sim).can_step(guard, plot(4)));
        replay(
            &mut sim,
            Command::Unit(UnitOrder::ImproveTile {
                builder,
                improvement: ImprovementKind::Farm,
            }),
        );
        let soldier = view(&sim).own_unit(guard).unwrap();
        assert_eq!(soldier.movement, Mp::from_whole(2));
        assert!(!soldier.acted_this_turn);
        assert_eq!(soldier.has_moved, charges > 1);
        if charges > 1 {
            assert!(!view(&sim).can_step(guard, plot(4)));
            let unit = if split_worker { builder } else { guard };
            replay(
                &mut sim,
                Command::Movement(MovementOrder::BreakEscort { unit }),
            );
        } else {
            assert!(sim.state().units().get(builder).is_none());
        }
        assert_group(&sim, &[guard]);
        assert!(view(&sim).can_step(guard, plot(2)));
        assert_eq!(view(&sim).can_step(guard, plot(4)), free_step);
        let cmd = Command::Movement(MovementOrder::MoveUnit {
            unit: guard,
            to: plot(4),
        });
        assert_eq!(sim.validate(A, &cmd).is_ok(), free_step);
    }
}

#[test]
fn final_charge_refreshes_survivors_against_their_live_allowance() {
    use c6_sim::state::{PolicyPlacement, PolicyPosition};
    let r = stock_rules();
    let (mut sim, (guard, builder)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        let guard = spawn(w, A, UnitKind::Warrior, 3);
        let builder = spawn(w, A, UnitKind::Builder, 3);
        w.set_unit_charges(builder, 1);
        w.link_escort(guard, builder);
        w.set_policy_slots(
            A,
            &[PolicyPlacement {
                policy: r
                    .policies
                    .iter()
                    .find(|p| p.key == "logistics")
                    .unwrap()
                    .kind,
                position: PolicyPosition {
                    slot: c6_rules::PolicySlotKind::Military,
                    index: 0,
                },
            }],
        );
        (guard, builder)
    });
    assert!(!view(&sim).own_unit(guard).unwrap().has_moved);
    replay(
        &mut sim,
        Command::Unit(UnitOrder::ImproveTile {
            builder,
            improvement: ImprovementKind::Farm,
        }),
    );
    let soldier = view(&sim).own_unit(guard).unwrap();
    assert!(soldier.has_moved);
    assert_eq!(soldier.movement, Mp::from_whole(2));
    assert_eq!(
        c6_sim::movement::max_movement(sim.state(), guard),
        Mp::from_whole(3)
    );
}

#[test]
fn founding_rechecks_the_surviving_escort_inside_the_new_border() {
    let r = stock_rules();
    for logistics in [false, true] {
        let (mut sim, (guard, settler)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 18);
            if logistics {
                let policy = r
                    .policies
                    .iter()
                    .find(|k| k.key == "logistics")
                    .unwrap()
                    .kind;
                w.add_active_policy(A, policy);
            }
            let guard = spawn(w, A, UnitKind::Warrior, 9);
            let settler = spawn(w, A, UnitKind::Settler, 9);
            w.link_escort(guard, settler);
            (guard, settler)
        });
        assert_eq!(
            c6_sim::movement::max_movement(sim.state(), guard),
            Mp::from_whole(2)
        );
        assert!(!view(&sim).own_unit(guard).unwrap().has_moved);
        replay(
            &mut sim,
            Command::Unit(UnitOrder::FoundCity {
                settler,
                name: "Outpost".into(),
            }),
        );
        let soldier = view(&sim).own_unit(guard).unwrap();
        assert_eq!(soldier.has_moved, logistics);
        assert_eq!(soldier.movement, Mp::from_whole(2));
        assert_eq!(
            c6_sim::movement::max_movement(sim.state(), guard),
            Mp::from_whole(if logistics { 3 } else { 2 })
        );
        assert!(sim.state().units().get(guard).unwrap().escort.is_none());
    }
}
