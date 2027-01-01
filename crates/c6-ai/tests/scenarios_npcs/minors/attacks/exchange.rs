use super::*;
use c6_core::UnitKind;
use c6_sim::combat::occupation::Action as Occupation;

#[test]
fn wounded_support_is_a_strict_melee_kill_with_two_exchanges() {
    let (sim, (unit, target)) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        w.set_active_player(C);
        let target = spawn(w, A, UnitKind::BatteringRam, 9);
        w.set_unit_hp(target, 60);
        (spawn(w, C, UnitKind::Warrior, 10), target)
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let first = v
        .projected_attack(unit, AttackMode::Melee, plot(9))
        .unwrap();
    assert_eq!(first.forecast.defender_damage, 100);
    assert_eq!(first.forecast.attacker_damage, 1);
    let reply = v.forecast_return_at(unit, target, plot(10)).unwrap();
    assert_eq!(reply.defender_damage, 1);
    assert_eq!(reply.attacker_damage, 65);
}

fn resume(ai: &NpcDriver) -> NpcDriver {
    NpcDriver::from_state(bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap())
}

#[test]
fn ordinary_tactics_occupy_exposed_layers_and_resume_only_at_the_named_target() {
    for kind in [UnitKind::Trader, UnitKind::Missionary] {
        let (mut sim, (unit, target)) = scenario(BARBS, |w| {
            let home = found(w, A, 2);
            let away = found(w, B, 21);
            let target = spawn(w, A, kind, 9);
            if kind == UnitKind::Trader {
                w.add_trade_route(c6_sim::state::TradeRoute {
                    owner: A,
                    origin: home,
                    destination: away,
                    trader_unit: target,
                    path: Vec::new(),
                    started_turn: 1,
                    turns_remaining: 5,
                });
            } else {
                let faith = crate::religion(w, A, home);
                w.set_unit_religion(target, Some(faith));
            }
            w.set_active_player(C);
            (spawn(w, C, UnitKind::Warrior, 10), target)
        });
        let mut ai = NpcDriver::new();
        let cmd = npc_order(&sim, &mut ai);
        assert_eq!(
            cmd,
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(9) })
        );
        sim.execute(C, cmd).unwrap();
        let mut copy = sim.snapshot();
        copy.world_mut(&mut c6_sim::SimRuntime::setup())
            .move_unit(target, plot(6));
        let moved = Simulator::from_snapshot(copy);
        assert!(!matches!(
            npc_order(&moved, &mut resume(&ai)),
            Command::Combat(CombatOrder::Occupy(_, _))
        ));
        let cmd = npc_order(&sim, &mut resume(&ai));
        assert_eq!(cmd, npc_order(&sim, &mut ai));
        assert_eq!(
            cmd,
            Command::Combat(if kind == UnitKind::Trader {
                CombatOrder::Occupy(unit, Occupation::Plunder)
            } else {
                CombatOrder::Occupy(unit, Occupation::Condemn)
            })
        );
        sim.execute(C, cmd).unwrap();
        assert!(sim.state().units().get(target).is_none());
        assert!(sim.state().trade_routes().is_empty());
    }
}

#[test]
fn plunder_follows_civilian_capture_and_requires_an_active_route() {
    for active in [false, true] {
        let (mut sim, (unit, target)) = scenario(BARBS, |w| {
            let home = found(w, A, 2);
            let away = found(w, B, 21);
            let trader = spawn(w, A, UnitKind::Trader, 9);
            if active {
                w.add_trade_route(c6_sim::state::TradeRoute {
                    owner: A,
                    origin: home,
                    destination: away,
                    trader_unit: trader,
                    path: Vec::new(),
                    started_turn: 1,
                    turns_remaining: 5,
                });
            }
            w.set_active_player(C);
            let target = spawn(w, A, UnitKind::Builder, 11);
            (spawn(w, C, UnitKind::Warrior, 10), target)
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        let trader = v
            .iter_visible_foreign_units()
            .find(|u| u.kind == UnitKind::Trader)
            .unwrap();
        assert_eq!(v.visible_occupation_target(trader.id).is_some(), active);
        let cmd = npc_order(&sim, &mut NpcDriver::new());
        assert_eq!(
            cmd,
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(11) })
        );
        sim.execute(C, cmd).unwrap();
        assert!(sim.state().units().get(target).is_none());
    }
}

#[test]
fn stronger_melee_suppresses_range_when_the_planner_can_reach_the_target() {
    let r = stock_rules();
    let immortal = r
        .units
        .iter()
        .find(|u| u.key == "persian_immortal")
        .unwrap()
        .kind;
    for x in [9, 8] {
        let (mut sim, unit) = scenario(BARBS, |w| {
            found(w, A, 2);
            found(w, B, 21);
            w.place_camp(plot(10), 1);
            spawn(w, A, UnitKind::Warrior, x);
            w.set_active_player(C);
            spawn(w, C, immortal, 10)
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert!(v.can_attack(unit, AttackMode::Ranged, plot(x)));
        assert_eq!(v.can_attack(unit, AttackMode::Melee, plot(x)), x == 9);
        let cmd = npc_order(&sim, &mut NpcDriver::new());
        assert_eq!(
            cmd,
            Command::Movement(MovementOrder::AttackMove {
                unit,
                destination: plot(x)
            })
        );
        sim.execute(C, cmd).unwrap();
    }
}

#[test]
fn return_forecast_uses_proposed_hill_then_matches_live_move_and_preserves_fog() {
    let (mut sim, (unit, opponent)) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        let opponent = spawn(w, A, UnitKind::Warrior, 8);
        w.set_terrain(plot(9), Terrain::Grassland, true);
        // The hill blocks sight from the firing unit. Observe the opponent independently.
        spawn(w, C, UnitKind::Builder, 7);
        w.set_active_player(C);
        (spawn(w, C, UnitKind::Warrior, 10), opponent)
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let plain = v
        .own_unit(unit)
        .and_then(|u| v.forecast_return_at(unit, opponent, u.plot))
        .unwrap();
    let hill = v.forecast_return_at(unit, opponent, plot(9)).unwrap();
    assert_eq!(hill.defender_strength, plain.defender_strength + 3);
    assert!(hill.defender_damage < plain.defender_damage);
    assert!(v.forecast_return_at(unit, opponent, plot(18)).is_none());
    let mut unseen = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = unseen.world_mut(&mut context);
    w.set_plot_visible(C, plot(9), false);
    w.set_feature(plot(9), c6_rules::Feature::Woods);
    let fog = Simulator::from_snapshot(unseen);
    let vf = PlayerView::from_simulator(&fog, C).unwrap();
    assert!(!vf.is_visible(plot(9)));
    assert_eq!(vf.forecast_return_at(unit, opponent, plot(9)), Some(hill));
    sim.execute(
        C,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(9) }),
    )
    .unwrap();
    let after = PlayerView::from_simulator(&sim, C).unwrap();
    assert_eq!(
        after
            .own_unit(unit)
            .and_then(|u| after.forecast_return_at(unit, opponent, u.plot)),
        Some(hill)
    );
}

#[test]
fn district_reply_uses_the_projected_battery_position() {
    let (sim, unit) = scenario(BARBS, |w| {
        let city = found(w, A, 8);
        found(w, B, 21);
        w.set_city_outer_hp(city, 100);
        w.set_city_outer_max_hp(city, 100);
        w.set_highest_ranged_strength(A, 35);
        w.set_terrain(plot(9), Terrain::Grassland, true);
        // The hill blocks sight from the firing unit. Observe the opponent independently.
        spawn(w, C, UnitKind::Builder, 7);
        w.set_active_player(C);
        spawn(w, C, UnitKind::Catapult, 10)
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let plain = v
        .own_unit(unit)
        .and_then(|u| v.projected_site_return_at(unit, plot(8), u.plot))
        .unwrap();
    let hill = v.projected_site_return_at(unit, plot(8), plot(9)).unwrap();
    assert_eq!(hill.defender_strength, plain.defender_strength + 3);
    assert!(hill.defender_damage < plain.defender_damage);
    assert!(
        v.projected_site_return_at(unit, plot(8), plot(18))
            .is_none()
    );
}

#[test]
fn friendly_or_neutral_trader_suppresses_the_religious_target_on_its_tile() {
    for owner in [None, Some(B), Some(C)] {
        let (mut sim, unit) = scenario(MINOR, |w| {
            let home = found(w, A, 2);
            found(w, B, 21);
            found(w, C, 13);
            spawn(w, C, UnitKind::Archer, 13);
            w.set_war(C, A, true);
            let faith = crate::religion(w, A, home);
            let target = spawn(w, A, UnitKind::Missionary, 9);
            w.set_unit_religion(target, Some(faith));
            if let Some(player) = owner {
                spawn(w, player, UnitKind::Trader, 9);
            }
            w.set_active_player(C);
            spawn(w, C, UnitKind::Warrior, 9)
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert!(v.can_occupy(unit, Occupation::Condemn));
        let cmd = ready(&mut sim, &mut NpcDriver::new());
        assert_eq!(
            cmd == Command::Combat(CombatOrder::Occupy(unit, Occupation::Condemn)),
            owner.is_none(),
            "{cmd:?}"
        );
    }
}

#[test]
fn only_the_designated_guard_spends_moves_returning_to_an_occupied_camp() {
    use c6_rules::barbarians::{TribeKind, TribeName};
    for designated in [true, false] {
        let (mut sim, guard) = scenario(BARBS, |w| {
            let home = found(w, A, 2);
            found(w, B, 21);
            let faith = crate::religion(w, A, home);
            w.place_camp(plot(11), 1);
            let tribe = w
                .start_tribe(
                    plot(11),
                    TribeName {
                        kind: TribeKind::Melee,
                        number: 1,
                    },
                )
                .unwrap();
            // FindClosestUnit uses exact planner reach. The same-class
            // occupancy check only applies when searching a ring.
            let blocker = spawn(w, C, UnitKind::Warrior, 11);
            w.set_unit_movement(blocker, MovementPoints::ZERO);
            let guard = spawn(w, C, UnitKind::Warrior, 10);
            w.set_unit_tribe(guard, Some(tribe));
            if designated {
                w.set_tribe_defender(tribe, guard);
            }
            let missionary = spawn(w, A, UnitKind::Missionary, 9);
            w.set_unit_religion(missionary, Some(faith));
            w.set_active_player(C);
            guard
        });
        let expected = if designated {
            MovementOrder::FinishMoves { unit: guard }
        } else {
            MovementOrder::MoveUnit {
                unit: guard,
                to: plot(9),
            }
        };
        let mut ai = NpcDriver::new();
        let cmd = npc_order(&sim, &mut ai);
        assert_eq!(cmd, Command::Movement(expected));
        sim.execute(C, cmd).unwrap();
        if designated {
            assert!(sim.state().units().get(guard).unwrap().movement.is_zero());
        } else {
            assert_eq!(
                npc_order(&sim, &mut ai),
                Command::Combat(CombatOrder::Occupy(guard, Occupation::Condemn))
            );
        }
    }
}

#[test]
fn religious_parent_requires_a_live_swap_or_an_alternative_approach() {
    for movable in [true, false] {
        let (mut sim, (unit, friend, target)) = scenario(BARBS, |w| {
            let city = found(w, A, 2);
            found(w, B, 21);
            let faith = crate::religion(w, A, city);
            let target = spawn(w, A, UnitKind::Missionary, 8);
            w.set_unit_religion(target, Some(faith));
            w.set_active_player(C);
            let unit = spawn(w, C, UnitKind::Horseman, 10);
            let friend = spawn(w, C, UnitKind::Archer, 9);
            w.set_unit_has_moved(friend, true);
            if !movable {
                w.set_unit_movement(friend, c6_core::MovementPoints::ZERO);
            };
            (unit, friend, target)
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        let mut q = v.spatial_queries(Default::default());
        assert!(q.occupation_positions(target, plot(8)).is_empty());
        assert!(q.occupation_positions(unit, plot(18)).is_empty());
        let positions = q.occupation_positions(unit, plot(8));
        assert_eq!(
            positions
                .iter()
                .any(|p| p.plot == plot(9) && p.occupant == Some(friend)),
            movable
        );
        assert!(positions.iter().any(|p| !p.next_turn && p.plot != plot(9)));
        let mut ai = NpcDriver::new();
        let cmd = npc_order(&sim, &mut ai);
        if movable {
            assert_eq!(
                cmd,
                Command::Movement(MovementOrder::SwapUnits {
                    avoid_danger: false,
                    unit,
                    to: sim.state().units().get(friend).unwrap().plot
                })
            );
        } else {
            let Command::Movement(MovementOrder::MoveVia {
                destination,
                unit: id,
                ..
            }) = cmd
            else {
                panic!("{cmd:?}")
            };
            assert_eq!(id, unit);
            assert_ne!(destination, plot(9));
            assert_eq!(v.distance(destination, plot(8)), 1);
        }
        sim.execute(C, cmd).unwrap();
        let mut moved = sim.snapshot();
        moved
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .move_unit(target, plot(6));
        let advance = Command::Movement(MovementOrder::MoveUnit { unit, to: plot(8) });
        // ExecuteAttack still submits the selected movement. Only Condemn
        // depends on finding the target after that movement.
        assert_eq!(
            npc_order(&Simulator::from_snapshot(moved), &mut resume(&ai)),
            advance
        );
        for expected in [
            advance,
            Command::Combat(CombatOrder::Occupy(unit, Occupation::Condemn)),
        ] {
            let mut restored = resume(&ai);
            let copy = Simulator::from_snapshot(sim.snapshot());
            assert_eq!(npc_order(&copy, &mut restored), expected);
            let cmd = npc_order(&sim, &mut ai);
            assert_eq!(cmd, expected);
            assert_eq!(restored.state(), ai.state());
            sim.execute(C, cmd).unwrap();
        }
    }
}

#[test]
fn low_clusters_take_the_first_plot_but_never_mix_religion_and_support() {
    for religious_first in [true, false] {
        let (mut sim, (unit, ram, missionary)) = scenario(BARBS, |w| {
            let city = found(w, A, 2);
            found(w, B, 21);
            let faith = crate::religion(w, A, city);
            let missionary = spawn(
                w,
                A,
                UnitKind::Missionary,
                if religious_first { 9 } else { 11 },
            );
            w.set_unit_religion(missionary, Some(faith));
            let ram = spawn(
                w,
                A,
                UnitKind::BatteringRam,
                if religious_first { 11 } else { 9 },
            );
            w.set_active_player(C);
            (spawn(w, C, UnitKind::Warrior, 10), ram, missionary)
        });
        let mut ai = NpcDriver::new();
        let cmd = npc_order(&sim, &mut ai);
        assert_eq!(
            cmd,
            Command::Movement(if religious_first {
                MovementOrder::MoveUnit { unit, to: plot(9) }
            } else {
                MovementOrder::AttackMove {
                    unit,
                    destination: plot(9),
                }
            })
        );
        sim.execute(C, cmd).unwrap();
        assert_eq!(sim.state().units().get(ram).is_some(), religious_first);
        if religious_first {
            let cmd = npc_order(&sim, &mut resume(&ai));
            assert_eq!(
                cmd,
                Command::Combat(CombatOrder::Occupy(unit, Occupation::Condemn))
            );
            sim.execute(C, cmd).unwrap();
            assert!(sim.state().units().get(missionary).is_none());
        }
    }
}

#[test]
fn a_lone_support_unit_threatening_a_camp_preempts_civilian_entry() {
    let (mut sim, (unit, ram, worker)) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        w.place_camp(plot(12), 1);
        let ram = spawn(w, A, UnitKind::BatteringRam, 11);
        let worker = spawn(w, A, UnitKind::Builder, 9);
        w.set_active_player(C);
        (spawn(w, C, UnitKind::Warrior, 10), ram, worker)
    });
    let cmd = npc_order(&sim, &mut NpcDriver::new());
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::AttackMove {
            unit,
            destination: plot(11)
        })
    );
    sim.execute(C, cmd).unwrap();
    assert!(sim.state().units().get(ram).is_none());
    assert!(sim.state().units().get(worker).is_some());
}

#[test]
fn secondary_support_cannot_recruit_a_source_outside_the_first_enemys_reach() {
    let (mut sim, (unit, other, ram)) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        spawn(w, A, UnitKind::Warrior, 7);
        let ram = spawn(w, A, UnitKind::BatteringRam, 12);
        w.set_active_player(C);
        (
            spawn(w, C, UnitKind::Horseman, 6),
            spawn(w, C, UnitKind::Warrior, 14),
            ram,
        )
    });
    let mut ai = NpcDriver::new();
    let cmd = npc_order(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::AttackMove {
            unit,
            destination: plot(7)
        })
    );
    sim.execute(C, cmd).unwrap();
    let cmd = npc_order(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveUnit {
            unit: other,
            to: plot(13)
        })
    );
    sim.execute(C, cmd).unwrap();
    let mut gone = sim.snapshot();
    gone.world_mut(&mut c6_sim::SimRuntime::setup())
        .move_unit(ram, plot(19));
    let finish = Command::Movement(MovementOrder::AttackMove {
        unit: other,
        destination: plot(12),
    });
    // The second volley moves to its assigned plot even after the ram leaves.
    let mut gone = Simulator::from_snapshot(gone);
    let cmd = npc_order(&gone, &mut resume(&ai));
    assert_eq!(cmd, finish);
    gone.execute(C, cmd).unwrap();
    assert_eq!(gone.state().units().get(other).unwrap().plot, plot(12));
    assert_eq!(gone.state().units().get(ram).unwrap().plot, plot(19));
    assert_eq!(npc_order(&sim, &mut resume(&ai)), finish);
    sim.execute(C, finish).unwrap();
    assert!(sim.state().units().get(ram).is_none());
}

#[test]
fn support_uses_ordinary_assignment_and_rejects_stacked_primary_targets() {
    for second in [false, true] {
        let (mut sim, (unit, first)) = scenario(BARBS, |w| {
            found(w, A, 2);
            found(w, B, 21);
            // Spawn order opposes plot order. Equal one-turn profits use
            // the first plot unless more than one primary unit occupies it.
            spawn(w, A, UnitKind::BatteringRam, 11);
            let first = spawn(w, A, UnitKind::BatteringRam, 9);
            if second {
                spawn(w, A, UnitKind::Builder, 9);
            }
            w.set_active_player(C);
            (spawn(w, C, UnitKind::Warrior, 10), first)
        });
        let cmd = npc_order(&sim, &mut NpcDriver::new());
        assert_eq!(
            cmd,
            Command::Movement(MovementOrder::AttackMove {
                unit,
                destination: plot(if second { 11 } else { 9 })
            })
        );
        sim.execute(C, cmd).unwrap();
        assert_eq!(sim.state().units().get(first).is_some(), second);
    }
}

#[test]
fn neutral_primary_occupant_suppresses_religious_action_without_becoming_a_target() {
    for neutral in [false, true] {
        let (mut sim, unit) = scenario(MINOR, |w| {
            let home = found(w, A, 2);
            found(w, B, 21);
            found(w, C, 13);
            spawn(w, C, UnitKind::Archer, 13);
            w.set_war(C, A, true);
            let faith = crate::religion(w, A, home);
            let target = spawn(w, A, UnitKind::Missionary, 9);
            w.set_unit_religion(target, Some(faith));
            if neutral {
                spawn(w, B, UnitKind::Builder, 9);
            }
            w.set_active_player(C);
            spawn(w, C, UnitKind::Warrior, 9)
        });
        let view = PlayerView::from_simulator(&sim, C).unwrap();
        assert!(view.can_occupy(unit, Occupation::Condemn));
        let cmd = ready(&mut sim, &mut NpcDriver::new());
        assert_eq!(
            cmd == Command::Combat(CombatOrder::Occupy(unit, Occupation::Condemn)),
            !neutral,
            "{cmd:?}"
        );
    }
}

#[test]
fn flanking_responders_keep_roster_order_and_live_target_identity() {
    for kind in [UnitKind::Missionary, UnitKind::Trader] {
        let (mut sim, (first, second, target)) = scenario(BARBS, |w| {
            let home = found(w, A, 2);
            let away = found(w, B, 21);
            let target = spawn(w, A, kind, 10);
            if kind == UnitKind::Trader {
                w.add_trade_route(c6_sim::state::TradeRoute {
                    owner: A,
                    origin: home,
                    destination: away,
                    trader_unit: target,
                    path: Vec::new(),
                    started_turn: 1,
                    turns_remaining: 5,
                });
            } else {
                let faith = crate::religion(w, A, home);
                w.set_unit_religion(target, Some(faith));
            }
            // A melee pair can reserve distinct parents for condemnation.
            // Ranged responders contend for the target itself.
            let responder = if kind == UnitKind::Trader {
                UnitKind::Warrior
            } else {
                UnitKind::Archer
            };
            w.set_active_player(C);
            (
                spawn(w, C, responder, 11),
                spawn(w, C, responder, 9),
                target,
            )
        });
        let mut ai = NpcDriver::new();
        // Both units can stop on the same tile. Recruitment and planning
        // must agree even when roster and plot order run in reverse.
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        let mut q = v.spatial_queries(Default::default());
        for unit in [first, second] {
            q.reach(unit, if kind == UnitKind::Trader { 1 } else { 2 });
            assert!(q.arrival(plot(10)).is_some());
        }
        let cmd = npc_order(&sim, &mut ai);
        assert_eq!(
            cmd,
            Command::Movement(MovementOrder::MoveUnit {
                unit: first,
                to: plot(10)
            })
        );
        sim.execute(C, cmd).unwrap();
        let expected = Command::Combat(if kind == UnitKind::Trader {
            CombatOrder::Occupy(first, Occupation::Plunder)
        } else {
            CombatOrder::Occupy(first, Occupation::Condemn)
        });
        let mut stale = sim.snapshot();
        stale
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .move_unit(target, plot(5));
        assert_ne!(
            npc_order(&Simulator::from_snapshot(stale), &mut resume(&ai)),
            expected
        );
        assert_eq!(npc_order(&sim, &mut resume(&ai)), expected);
        sim.execute(C, expected).unwrap();
    }
}

#[test]
fn occupation_and_support_bids_belong_to_the_original_pair_across_capture_and_restore() {
    for kind in [UnitKind::Missionary, UnitKind::BatteringRam] {
        let (mut sim, (captor, unit, target)) = scenario(BARBS, |w| {
            let home = found(w, A, 2);
            found(w, B, 21);
            spawn(w, A, UnitKind::Builder, 6);
            let captor = spawn(w, C, UnitKind::Warrior, 7);
            let unit = spawn(w, C, UnitKind::Warrior, 14);
            let target = spawn(w, A, kind, 13);
            if kind == UnitKind::Missionary {
                let faith = crate::religion(w, A, home);
                w.set_unit_religion(target, Some(faith));
            }
            w.set_active_player(C);
            (captor, unit, target)
        });
        let mut ai = NpcDriver::new();
        let first = npc_order(&sim, &mut ai);
        assert_eq!(
            first,
            Command::Movement(MovementOrder::MoveUnit {
                unit: captor,
                to: plot(6)
            })
        );
        sim.execute(C, first).unwrap();
        let finish = npc_order(&sim, &mut ai);
        assert_eq!(
            finish,
            Command::Movement(MovementOrder::FinishMoves { unit: captor })
        );
        sim.execute(C, finish).unwrap();
        let escort = npc_order(&sim, &mut ai);
        assert_eq!(
            escort,
            Command::Movement(MovementOrder::Escort {
                guard: captor,
                charge: sim.state().barbarian_captures()[0].civilian
            })
        );
        sim.execute(C, escort).unwrap();
        let release = npc_order(&sim, &mut ai);
        assert!(matches!(
            release,
            Command::Raid(RaidOrder::EndEscort { .. })
        ));
        sim.execute(C, release).unwrap();
        for replace in [None, Some(unit), Some(target)] {
            let mut state = sim.snapshot();
            let mut context = c6_sim::SimRuntime::setup();
            let mut w = state.world_mut(&mut context);
            let mut actor = unit;
            if let Some(old) = replace {
                let u = w.remove_unit(old).unwrap();
                let new = spawn(&mut w, u.owner, u.kind, if old == unit { 14 } else { 13 });
                w.set_unit_religion(new, u.religion);
                if old == unit {
                    actor = new;
                }
            }
            let mut live = Simulator::from_snapshot(state);
            let entry = Command::Movement(if kind == UnitKind::BatteringRam {
                MovementOrder::AttackMove {
                    unit: actor,
                    destination: plot(13),
                }
            } else {
                MovementOrder::MoveUnit {
                    unit: actor,
                    to: plot(13),
                }
            });
            live.validate(C, &entry).unwrap();
            let mut cold = resume(&ai);
            let cmd = npc_order(&live, &mut cold);
            assert_eq!(
                cmd == entry,
                replace.is_none(),
                "{kind:?} {replace:?} {cmd:?}"
            );
            live.execute(C, cmd).unwrap();
        }
        assert_eq!(
            npc_order(&sim, &mut ai),
            Command::Movement(if kind == UnitKind::BatteringRam {
                MovementOrder::AttackMove {
                    unit,
                    destination: plot(13),
                }
            } else {
                MovementOrder::MoveUnit { unit, to: plot(13) }
            })
        );
    }
}
