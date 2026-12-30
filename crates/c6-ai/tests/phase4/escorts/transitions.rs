//! Formation operations in the README match and controlled placements.
use super::*;
use c6_sim::movement::search::MovementPolicy as MovePolicy;

fn replay(sim: &mut Simulator, cmd: Command) {
    let bytes = bincode::serialize(sim.state()).unwrap();
    let mut copy = Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap())
        .with_runtime_verification(true);
    sim.validate(A, &cmd).unwrap();
    sim.execute(A, cmd.clone()).unwrap();
    copy.execute(A, cmd).unwrap();
    assert_eq!(sim.state(), copy.state());
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
}

#[test]
fn swap_moves_support_first_on_both_sides_and_preserves_the_attackers_own_budget() {
    let i = stock_rules().1;
    let (mut sim, p, (left, right)) = duel(|w, p| {
        let mut group = |plot| {
            let pair = [i.battering_ram, i.warrior].map(|kind| spawn_at(w, A, kind, plot));
            w.link_escort(pair[0], pair[1]);
            for id in pair {
                w.edit_unit(id, |u| u.standing_order = StandingOrder::Sleep);
            }
            pair
        };
        (group(p.beach), group(p.inland))
    });
    let [first, second] = [left[1], right[1]];
    assert!(view(&sim).can_swap_units(first, second));
    let costs = [(first, p.beach, p.inland), (second, p.inland, p.beach)].map(|(id, from, to)| {
        c6_sim::movement::evaluate_step(
            sim.rules(),
            sim.state(),
            sim.runtime(),
            id,
            from,
            to,
            false,
            true,
        )
        .unwrap()
        .cost
    });
    replay(
        &mut sim,
        Command::Movement(MovementOrder::SwapUnits { first, second }),
    );
    for (members, to, cost) in [(left, p.inland, costs[0]), (right, p.beach, costs[1])] {
        assert_group(&sim, &members);
        assert_eq!(sim.runtime().units_at(to).collect::<Vec<_>>(), members);
        for id in members {
            let u = view(&sim).own_unit(id).unwrap();
            assert_eq!(u.standing_order, StandingOrder::None);
            assert_eq!(u.movement, u.movement_start.spend(cost));
        }
    }
}

#[test]
fn surviving_unit_retains_last_formation_location_through_death_or_exit() {
    let i = stock_rules().1;
    for death in [true, false] {
        let (mut sim, (guard, civilian)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 18);
            spawn(w, A, i.warrior, 9); // Keep the destination observed after the death.
            let guard = spawn(w, A, i.warrior, 5);
            let civilian = spawn(w, A, i.builder, 5);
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
                .spatial_queries()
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
        assert!(sim.runtime().units_at(plot(5)).next().is_none());
    }
}

#[test]
fn split_target_uses_first_members_placement_and_keeps_its_lock_and_location() {
    let i = stock_rules().1;
    let (mut sim, (guard, civilian, ram, other)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        let guard = spawn(w, A, i.warrior, 5);
        let civilian = spawn(w, A, i.builder, 5);
        w.edit_unit(guard, |u| u.moved_into_zoc = true);
        w.link_escort(guard, civilian);
        w.move_one(civilian, plot(7));
        let ram = spawn(w, A, i.battering_ram, 5);
        let other = spawn(w, A, i.battering_ram, 7);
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
fn blocked_member_prevents_swap_and_support_first_is_not_the_attack_issuer() {
    let i = stock_rules().1;
    let (mut sim, (first, second, ram, block)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        w.set_war(A, B, true);
        let first = spawn(w, A, i.warrior, 5);
        let second = spawn(w, A, i.warrior, 6);
        let ram = spawn(w, A, i.battering_ram, 5);
        w.link_escort(ram, first);
        let block = spawn(w, A, i.battering_ram, 6);
        spawn(w, B, i.warrior, 7);
        (first, second, ram, block)
    });
    let swap = Command::Movement(MovementOrder::SwapUnits { first, second });
    let before = sim.snapshot();
    assert!(!view(&sim).can_swap_units(first, second));
    assert!(sim.execute(A, swap.clone()).is_err());
    assert_eq!(sim.state(), &before);
    link(&mut sim, block, second);
    let mut query = view(&sim).spatial_queries();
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
    let i = stock_rules().1;
    let (mut sim, (guard, ram)) = scenario(&[PlayerKind::Major; 2], |w| {
        spawn(w, A, i.settler, 1);
        spawn(w, B, i.settler, 20);
        let guard = spawn(w, A, i.warrior, 4);
        let ram = spawn(w, A, i.battering_ram, 4);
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
    )
    .with_runtime_verification(true);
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
    let (r, i) = stock_rules();
    let (mut sim, p, (guard, ram, defender, city)) = duel(|w, p| {
        let settler = spawn_at(w, B, i.settler, p.inland);
        let city = lifecycle::apply_found_city(r, i, w, B, settler, p.inland, "Chang'an".into());
        w.edit_city(city, |c| {
            c.outer_hp = 100;
            c.outer_max_hp = 100;
        });
        let defender = spawn_at(w, B, i.swordsman, p.inland);
        let worker = spawn_at(w, B, i.builder, p.inland);
        w.link_escort(worker, defender);
        let guard = spawn_at(w, A, i.warrior, p.beach);
        let ram = spawn_at(w, A, i.battering_ram, p.beach);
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
        v.spatial_queries()
            .ordered(ram, p.inland, MovePolicy::PREVIEW, None)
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
    let i = stock_rules().1;
    for pending in [false, true] {
        let (mut sim, (guard, ram, builder)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 18);
            let guard = spawn(w, A, i.warrior, 5);
            let ram = spawn(w, A, i.battering_ram, 5);
            let builder = spawn(w, A, i.builder, 5);
            w.link_escort(guard, ram);
            for id in [guard, builder] {
                if id == guard || pending {
                    w.edit_unit(id, |u| {
                        u.standing_order = StandingOrder::MoveTo {
                            destination: plot(6),
                            allow_attack: false,
                        }
                    });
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
    let i = stock_rules().1;
    for (charges, split_worker, free_step) in [(1, true, true), (2, true, false), (2, false, true)]
    {
        let (mut sim, (guard, builder)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 18);
            w.set_terrain(plot(4), Terrain::Grassland, true);
            w.set_feature(plot(4), Feature::Woods);
            let guard = spawn(w, A, i.warrior, 3);
            let builder = spawn(w, A, i.builder, 3);
            w.edit_unit(builder, |u| u.charges = charges);
            (guard, builder)
        });
        link(&mut sim, guard, builder);
        assert!(view(&sim).can_step(guard, plot(4)));
        replay(
            &mut sim,
            Command::Unit(UnitOrder::ImproveTile {
                builder,
                improvement: i.farm,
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
    let (r, i) = stock_rules();
    let (mut sim, (guard, builder)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        let guard = spawn(w, A, i.warrior, 3);
        let builder = spawn(w, A, i.builder, 3);
        w.edit_unit(builder, |u| u.charges = 1);
        w.link_escort(guard, builder);
        w.player_mut(A)
            .unwrap()
            .set_policy_slots(&[PolicyPlacement {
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
            }]);
        (guard, builder)
    });
    assert!(!view(&sim).own_unit(guard).unwrap().has_moved);
    replay(
        &mut sim,
        Command::Unit(UnitOrder::ImproveTile {
            builder,
            improvement: i.farm,
        }),
    );
    let soldier = view(&sim).own_unit(guard).unwrap();
    assert!(soldier.has_moved);
    assert_eq!(soldier.movement, Mp::from_whole(2));
    assert_eq!(
        c6_sim::movement::max_movement(r, sim.state(), guard),
        Mp::from_whole(3)
    );
}

#[test]
fn founding_rechecks_the_surviving_escort_inside_the_new_border() {
    let (r, i) = stock_rules();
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
                w.player_mut(A).unwrap().active_policies_mut().push(policy);
            }
            let guard = spawn(w, A, i.warrior, 9);
            let settler = spawn(w, A, i.settler, 9);
            w.link_escort(guard, settler);
            (guard, settler)
        });
        assert_eq!(
            c6_sim::movement::max_movement(r, sim.state(), guard),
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
            c6_sim::movement::max_movement(r, sim.state(), guard),
            Mp::from_whole(if logistics { 3 } else { 2 })
        );
        assert!(sim.state().units().get(guard).unwrap().escort.is_none());
    }
}
