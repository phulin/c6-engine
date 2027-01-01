use super::*;
use c6_core::UnitKind;

fn resume(ai: &NpcDriver) -> NpcDriver {
    NpcDriver::from_state(bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap())
}

fn volley() -> (Simulator, (UnitId, UnitId, UnitId)) {
    scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        w.place_camp(plot(10), 1);
        spawn(w, C, UnitKind::Builder, 10);
        let target = spawn(w, A, UnitKind::Warrior, 8);
        w.set_unit_hp(target, 1);
        w.set_active_player(C);
        (
            spawn(w, C, UnitKind::Archer, 5),
            spawn(w, C, UnitKind::Archer, 11),
            target,
        )
    })
}

#[test]
fn both_archers_move_before_firing_and_the_kill_invalidates_the_second_shot() {
    let (mut sim, (first, second, target)) = volley();
    let mut ai = NpcDriver::new();
    for expected in [
        Command::Movement(MovementOrder::MoveUnit {
            unit: first,
            to: plot(6),
        }),
        Command::Movement(MovementOrder::MoveUnit {
            unit: second,
            to: plot(10),
        }),
        Command::Combat(CombatOrder::Attack {
            attacker: first,
            mode: AttackMode::Ranged,
            plot: plot(8),
        }),
    ] {
        let mut restored = resume(&ai);
        let cmd = npc_order(&sim, &mut ai);
        assert_eq!(cmd, expected);
        assert_eq!(cmd, npc_order(&sim, &mut restored));
        sim.execute(C, cmd).unwrap();
    }
    assert!(sim.state().units().get(target).is_none());
    let mut restored = resume(&ai);
    let cmd = npc_order(&sim, &mut ai);
    assert_eq!(cmd, npc_order(&sim, &mut restored));
    assert!(!matches!(cmd, Command::Combat(CombatOrder::Attack { .. })));
}

#[test]
fn blocked_destination_is_not_a_firing_origin_even_if_friendly_transit_is_legal() {
    let (mut sim, (first, second, _)) = volley();
    let mut ai = NpcDriver::new();
    let cmd = npc_order(&sim, &mut ai);
    sim.execute(C, cmd).unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let block = spawn(&mut w, C, UnitKind::Warrior, 10);
    w.set_unit_movement(block, MovementPoints::ZERO);
    let sim = Simulator::from_snapshot(state);
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(
        !v.spatial_queries(Default::default())
            .attack_origins(second, AttackMode::Ranged, plot(8), 1)
            .contains(&plot(10))
    );
    let cmd = npc_order(&sim, &mut resume(&ai));
    assert!(
        matches!(cmd,Command::Combat(CombatOrder::Attack{attacker,..}) if attacker==first),
        "{cmd:?}"
    );
}

#[test]
fn unseen_target_is_not_a_projection_and_a_lost_spotter_cancels_queued_approach() {
    let (mut sim, (_, second, _)) = volley();
    let mut ai = NpcDriver::new();
    let cmd = npc_order(&sim, &mut ai);
    sim.execute(C, cmd).unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    state.world_mut(&mut context).clear_visible(C);
    let sim = Simulator::from_snapshot(state);
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(
        v.projected_attack(second, AttackMode::Ranged, plot(8))
            .is_none()
    );
    assert!(
        v.spatial_queries(Default::default())
            .attack_origins(second, AttackMode::Ranged, plot(8), 1)
            .is_empty()
    );
    let cmd = npc_order(&sim, &mut resume(&ai));
    assert!(!matches!(cmd, Command::Combat(CombatOrder::Attack { .. })));
}

#[test]
fn contested_firing_position_goes_to_the_greater_expected_damage() {
    let (mut sim, (weak, strong)) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        w.place_camp(plot(10), 1);
        spawn(w, C, UnitKind::Builder, 10);
        spawn(w, A, UnitKind::Warrior, 8);
        w.set_active_player(C);
        let weak = spawn(w, C, UnitKind::Archer, 11);
        w.set_unit_hp(weak, 50);
        let strong = spawn(w, C, UnitKind::Archer, 14);
        let north = w
            .state()
            .board()
            .geometry()
            .neighbor(plot(10), c6_core::Direction::NorthEast)
            .unwrap();
        w.move_unit(strong, north);
        let blocked = w
            .state()
            .board()
            .geometry()
            .neighbor(plot(10), c6_core::Direction::NorthWest)
            .unwrap();
        w.set_terrain(blocked, Terrain::Mountain, false);
        (weak, strong)
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let mut q = v.spatial_queries(Default::default());
    for id in [weak, strong] {
        assert_eq!(
            q.attack_origins(id, AttackMode::Ranged, plot(8), 1),
            [plot(10)]
        );
    }
    let mut ai = NpcDriver::new();
    let cmd = npc_order(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveUnit {
            unit: strong,
            to: plot(10)
        })
    );
    sim.execute(C, cmd).unwrap();
    // The losing archer can approach a different position for next turn.
    // Its move precedes this activation's shots and survives a checkpoint.
    let mut resumed = resume(&ai);
    let cmd = npc_order(&sim, &mut ai);
    assert_eq!(cmd, npc_order(&sim, &mut resumed));
    assert!(
        matches!(&cmd,Command::Movement(MovementOrder::MoveUnit{unit,..}|MovementOrder::MoveVia{unit,..}) if *unit==weak),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
    let cmd = npc_order(&sim, &mut ai);
    assert!(
        matches!(cmd,Command::Combat(CombatOrder::Attack{attacker,..}) if attacker==strong),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
}

#[test]
fn queued_melee_does_not_rebid_after_a_change_to_the_attackers_health() {
    let (mut sim, unit) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        spawn(w, A, UnitKind::Warrior, 9);
        w.set_active_player(C);
        // A horseman retains its attack when it enters the warrior’s zone of control.
        spawn(w, C, UnitKind::Horseman, 11)
    });
    let mut ai = NpcDriver::new();
    let cmd = npc_order(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(10) })
    );
    sim.execute(C, cmd).unwrap();
    assert!(
        matches!(npc_order(&sim,&mut resume(&ai)),Command::Movement(MovementOrder::AttackMove{unit:attacker,destination}) if attacker==unit && destination==plot(9))
    );
    let mut s = sim.snapshot();
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .set_unit_hp(unit, 1);
    let sim = Simulator::from_snapshot(s);
    // Survival is tested by PlanCombatMoves, before either command.
    // ExecuteAttack still attempts the assigned attack if it is legal.
    let mut copy = resume(&ai);
    let cmd = npc_order(&sim, &mut ai);
    assert_eq!(cmd, npc_order(&sim, &mut copy));
    assert!(
        matches!(cmd,Command::Movement(MovementOrder::AttackMove{unit:attacker,destination}) if attacker==unit && destination==plot(9))
    );
    sim.validate(C, &cmd).unwrap();
}

#[test]
fn next_turn_bombardment_repositions_without_firing_or_reassigning_on_resume() {
    let (mut sim, unit) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        spawn(w, A, UnitKind::Warrior, 8);
        w.place_camp(plot(10), 1);
        spawn(w, C, UnitKind::Builder, 10);
        w.set_active_player(C);
        spawn(w, C, UnitKind::Catapult, 11)
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let mut q = v.spatial_queries(Default::default());
    assert!(
        q.attack_positions(unit, AttackMode::Bombard, plot(8))
            .iter()
            .any(|p| p.plot == plot(10) && p.next_turn)
    );
    assert!(
        q.attack_origins(unit, AttackMode::Bombard, plot(8), 1)
            .is_empty()
    );
    let mut ai = NpcDriver::new();
    let cmd = npc_order(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(10) })
    );
    sim.execute(C, cmd).unwrap();
    let mut resumed = resume(&ai);
    let cmd = npc_order(&sim, &mut ai);
    assert_eq!(cmd, npc_order(&sim, &mut resumed));
    assert!(
        !matches!(cmd,Command::Combat(CombatOrder::Attack{attacker,..})|Command::Movement(MovementOrder::MoveUnit{unit:attacker,..}|MovementOrder::MoveVia{unit:attacker,..}) if attacker==unit)
    );
}

#[test]
fn swap_into_occupied_firing_position_then_recheck_after_resume() {
    let (mut sim, (unit, friend)) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        w.place_camp(plot(7), 1);
        spawn(w, A, UnitKind::Warrior, 8);
        w.set_active_player(C);
        let friend = spawn(w, C, UnitKind::Warrior, 10);
        w.set_unit_attacks_remaining(friend, 0);
        (spawn(w, C, UnitKind::Archer, 11), friend)
    });
    // A warrior that has attacked cannot vacate the firing position just
    // because it still has movement. Elite Guard permits post-attack moves.
    assert!(
        !PlayerView::from_simulator(&sim, C)
            .unwrap()
            .can_swap_units(unit, friend)
    );
    let elite = stock_rules()
        .promotions
        .iter()
        .find(|p| p.key == "elite_guard")
        .unwrap()
        .kind;
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .grant_unit_promotion(friend, elite.index());
    sim = Simulator::from_snapshot(state);
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(v.can_swap_units(unit, friend));
    let mut q = v.spatial_queries(Default::default());
    assert!(
        q.attack_positions(unit, AttackMode::Ranged, plot(8))
            .iter()
            .any(|p| p.plot == plot(10) && p.occupant == Some(friend) && !p.next_turn)
    );
    assert!(
        q.attack_origins(unit, AttackMode::Ranged, plot(8), 1)
            .is_empty()
    );
    let mut ai = NpcDriver::new();
    let cmd = npc_order(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::SwapUnits {
            avoid_danger: false,
            unit: unit,
            to: sim.state().units().get(friend).unwrap().plot
        })
    );
    sim.execute(C, cmd).unwrap();
    let cmd = npc_order(&sim, &mut resume(&ai));
    assert_eq!(
        cmd,
        Command::Combat(CombatOrder::Attack {
            attacker: unit,
            mode: AttackMode::Ranged,
            plot: plot(8)
        })
    );
    sim.execute(C, cmd).unwrap();
}

#[test]
fn field_volley_can_risk_a_lethal_exchange_and_solo_guard_fires_in_defend_camps() {
    use c6_rules::barbarians::{TribeKind, TribeName};
    for partner in [false, true] {
        let (mut sim, (guard, field)) = scenario(BARBS, |w| {
            found(w, A, 2);
            found(w, B, 21);
            w.place_camp(plot(10), 1);
            let tribe = w
                .start_tribe(
                    plot(10),
                    TribeName {
                        kind: TribeKind::Melee,
                        number: 1,
                    },
                )
                .unwrap();
            let guard = spawn(w, C, UnitKind::Archer, 10);
            w.set_tribe_defender(tribe, guard);
            w.set_unit_tribe(guard, Some(tribe));
            spawn(w, A, UnitKind::Swordsman, 8);
            w.set_active_player(C);
            let field = partner.then(|| {
                let unit = spawn(w, C, UnitKind::Warrior, 9);
                w.set_unit_hp(unit, 5);
                unit
            });
            (guard, field)
        });
        let mut ai = NpcDriver::new();
        let cmd = npc_order(&sim, &mut ai);
        if let Some(field) = field {
            assert_eq!(
                cmd,
                Command::Combat(CombatOrder::Attack {
                    attacker: guard,
                    mode: AttackMode::Ranged,
                    plot: plot(8)
                })
            );
            sim.execute(C, cmd).unwrap();
            let mut resumed = resume(&ai);
            let advance = npc_order(&sim, &mut resumed);
            assert_eq!(
                advance,
                Command::Movement(MovementOrder::AttackMove {
                    unit: guard,
                    destination: plot(8)
                })
            );
            sim.execute(C, advance).unwrap();
            let cmd = npc_order(&sim, &mut resumed);
            assert_eq!(
                cmd,
                Command::Movement(MovementOrder::AttackMove {
                    unit: field,
                    destination: plot(8)
                })
            );
            sim.execute(C, cmd).unwrap();
        } else {
            assert_eq!(
                cmd,
                Command::Combat(CombatOrder::Attack {
                    attacker: guard,
                    mode: AttackMode::Ranged,
                    plot: plot(8)
                })
            );
            sim.execute(C, cmd).unwrap();
        }
    }
}

#[test]
fn field_recruitment_requires_the_exact_weapon_ring_even_for_a_legal_adjacent_shot() {
    for (kind, mode) in [
        (UnitKind::Archer, AttackMode::Ranged),
        (UnitKind::Catapult, AttackMode::Bombard),
    ] {
        for approach in [None, Some(false), Some(true)] {
            let (mut sim, unit) = scenario(BARBS, |w| {
                found(w, A, 2);
                found(w, B, 21);
                w.place_camp(plot(8), 1);
                spawn(w, A, UnitKind::Warrior, 9);
                for p in w.state().board().geometry().neighbors_raw(plot(10)) {
                    if p != plot(9) {
                        w.set_terrain(p, Terrain::Mountain, false);
                    }
                }
                if let Some(hill) = approach {
                    w.set_terrain(plot(11), Terrain::Grassland, hill);
                }
                w.set_active_player(C);
                spawn(w, C, kind, 10)
            });
            let v = PlayerView::from_simulator(&sim, C).unwrap();
            assert!(v.can_attack(unit, mode, plot(9)));
            let mut q = v.spatial_queries(Default::default());
            q.reach(unit, 2);
            assert_eq!(q.arrival(plot(11)).map(|a| a.remaining.is_zero()), approach);
            let expected = approach.is_some_and(|spent| !spent || mode == AttackMode::Bombard);
            let cmd = npc_order(&sim, &mut NpcDriver::new());
            assert_eq!(
                cmd == Command::Combat(CombatOrder::Attack {
                    attacker: unit,
                    mode,
                    plot: plot(9)
                }),
                expected,
                "{mode:?} {approach:?} {cmd:?}"
            );
            sim.execute(C, cmd).unwrap();
        }
    }
}

#[test]
fn admission_against_a_second_unit_preserves_a_closer_group_target() {
    let (mut sim, unit) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        w.place_camp(plot(8), 1);
        let weak = spawn(w, A, UnitKind::Warrior, 9);
        w.set_unit_hp(weak, 1);
        spawn(w, A, UnitKind::Warrior, 12);
        let idle = spawn(w, C, UnitKind::Warrior, 11);
        w.set_unit_movement(idle, MovementPoints::ZERO);
        for p in w.state().board().geometry().neighbors_raw(plot(10)) {
            if p != plot(9) && p != plot(11) {
                w.set_terrain(p, Terrain::Mountain, false);
            }
        }
        w.set_active_player(C);
        spawn(w, C, UnitKind::Archer, 10)
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    for target in [plot(9), plot(12)] {
        assert!(v.can_attack(unit, AttackMode::Ranged, target));
    }
    let cmd = npc_order(&sim, &mut NpcDriver::new());
    assert_eq!(
        cmd,
        Command::Combat(CombatOrder::Attack {
            attacker: unit,
            mode: AttackMode::Ranged,
            plot: plot(9)
        })
    );
    sim.execute(C, cmd).unwrap();
}
