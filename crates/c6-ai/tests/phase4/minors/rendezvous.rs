use super::*;
use c6_ai::{NpcDriver, npc::NpcOperation};
use c6_core::UnitKind;

fn restore(npc: &NpcDriver) -> NpcDriver {
    NpcDriver::from_state(bincode::deserialize(&bincode::serialize(npc.state()).unwrap()).unwrap())
}

#[test]
fn occupied_ram_meeting_swaps_the_blocker_then_rechecks_both_orders() {
    let (mut sim, (city, ram, guard, blocker)) = scenario(BARBS, |w| {
        let city = found(w, A, 2);
        found(w, B, 22);
        w.set_active_player(C);
        let ram = spawn(w, C, UnitKind::BatteringRam, 12);
        let guard = spawn(w, C, UnitKind::Warrior, 13);
        let blocker = spawn(w, C, UnitKind::Archer, 12);
        (city, ram, guard, blocker)
    });
    attach_expedition(&mut sim, city, plot(2), vec![ram, guard, blocker], true);
    let mut ai = NpcDriver::new();
    let swap = npc_order(&sim, &mut ai);
    assert_eq!(
        swap,
        Command::Movement(MovementOrder::SwapUnits {
            first: guard,
            second: blocker
        })
    );
    sim.execute(C, swap).unwrap();
    assert_eq!(sim.state().units().get(blocker).unwrap().plot, plot(13));
    let mut replay = restore(&ai);
    let mut lost = restore(&ai);
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .remove_unit(ram);
    let interrupted = Simulator::from_snapshot(state);
    let next = npc_order(&interrupted, &mut lost);
    assert!(!matches!(next,Command::Movement(MovementOrder::Escort{charge,..}) if charge==ram));
    interrupted.validate(C, &next).unwrap();
    let link = npc_order(&sim, &mut ai);
    assert_eq!(link, npc_order(&sim, &mut replay));
    assert_eq!(
        link,
        Command::Movement(MovementOrder::Escort { guard, charge: ram })
    );
    sim.execute(C, link).unwrap();
    assert_eq!(ai.state(), replay.state());
}

#[test]
fn independent_advance_uses_the_furthest_member_and_abandons_a_transferred_target() {
    let (mut sim, (home, target)) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::FreeCities],
        |w| {
            let target = found(w, A, 2);
            found(w, B, 22);
            let home = found(w, C, 14);
            w.set_active_player(C);
            let mut free = c6_sim::state::entities::FreeCity::default();
            for x in [12, 8] {
                free.roster.push(spawn(w, C, UnitKind::Warrior, x));
            }
            w.set_city_identity_independent(home, Some(Box::new(free)));
            w.record_aggressor(plot(14), A);
            (home, target)
        },
    );
    let mut ai = NpcDriver::new();
    for _ in 0..3 {
        let cmd = npc_order(&sim, &mut ai);
        let launched =
            matches!(cmd,Command::Raid(RaidOrder::MobilizeFreeCity{city,..}) if city==home);
        sim.execute(C, cmd).unwrap();
        if launched {
            break;
        }
    }
    let rally = |npc: &NpcDriver| {
        npc.state().seats[C.index()]
            .operations
            .iter()
            .find_map(|op| match op {
                NpcOperation::FreeCityAssault { rally, .. } => Some(*rally),
                _ => None,
            })
    };
    assert_eq!(rally(&ai), Some(plot(8)));
    let mut replay = restore(&ai);
    let mut interrupted = restore(&ai);
    let next = ai.decide(&sim);
    assert_eq!(next, replay.decide(&sim));
    sim.validate_decision(C, &next).unwrap();
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .transfer_city(target, B);
    let sim = Simulator::from_snapshot(state);
    let next = interrupted.decide(&sim);
    sim.validate_decision(C, &next).unwrap();
    assert_eq!(rally(&interrupted), None);
}

fn checkpoint_order(sim: &Simulator, ai: &mut NpcDriver) -> Command {
    let mut resumed = restore(ai);
    let copy = Simulator::from_snapshot(sim.snapshot());
    let decision = ai.decide(sim);
    assert_eq!(decision, resumed.decide(&copy));
    assert_eq!(ai.state(), resumed.state());
    sim.validate_decision(C, &decision).unwrap();
    decision.command().clone()
}

#[test]
fn failed_meetings_visit_both_members_then_clear_orders_and_retry_next_turn() {
    for ram_first in [false, true] {
        let (mut sim, (city, guard, ram, blocks)) = scenario(BARBS, |w| {
            let city = found(w, A, 2);
            found(w, B, 22);
            w.set_active_player(C);
            let (guard, ram) = if ram_first {
                let ram = spawn(w, C, UnitKind::BatteringRam, 12);
                (spawn(w, C, UnitKind::Warrior, 13), ram)
            } else {
                (
                    spawn(w, C, UnitKind::Warrior, 13),
                    spawn(w, C, UnitKind::BatteringRam, 12),
                )
            };
            let blocks = [
                spawn(w, C, UnitKind::Archer, 12),
                spawn(w, C, UnitKind::BatteringRam, 13),
            ];
            for id in blocks {
                w.set_unit_movement(id, MovementPoints::ZERO);
            }
            (city, guard, ram, blocks)
        });
        attach_expedition(&mut sim, city, plot(2), vec![guard, ram], true);
        let mut ai = NpcDriver::new();
        let walk = |unit| {
            Command::Movement(MovementOrder::MoveTo {
                unit,
                destination: plot(if unit == guard { 12 } else { 13 }),
            })
        };
        let expected = if ram_first {
            [guard, guard, ram]
        } else {
            [guard, ram, guard]
        };
        for unit in expected {
            let cmd = checkpoint_order(&sim, &mut ai);
            assert_eq!(cmd, walk(unit));
            sim.execute(C, cmd).unwrap();
            assert_eq!(sim.state().units().get(guard).unwrap().plot, plot(13));
            assert_eq!(sim.state().units().get(ram).unwrap().plot, plot(12));
        }
        for _ in 0..15 {
            let cmd = checkpoint_order(&sim, &mut ai);
            if cmd == Command::EndTurn {
                break;
            }
            assert!(!matches!(
                cmd,
                Command::Movement(MovementOrder::Escort { .. })
            ));
            sim.execute(C, cmd).unwrap();
        }
        assert_eq!(checkpoint_order(&sim, &mut ai), Command::EndTurn);
        let mut s = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_turn(sim.state().turn() + 1);
        for id in blocks {
            w.remove_unit(id);
        }
        for (id, x) in [(guard, 13), (ram, 12)] {
            w.move_unit(id, plot(x));
            {
                w.set_unit_movement(id, w.unit(id).movement_start);
                w.set_unit_has_moved(id, false);
                w.set_unit_acted(id, false);
            };
        }
        let mut sim = Simulator::from_snapshot(s);
        let first = checkpoint_order(&sim, &mut ai);
        sim.execute(C, first).unwrap();
        assert_eq!(
            checkpoint_order(&sim, &mut ai),
            Command::Movement(MovementOrder::Escort { guard, charge: ram })
        );
    }
}

#[test]
fn a_new_expedition_to_the_same_city_cannot_complete_the_old_pair() {
    let (mut sim, (city, ram, guard, other)) = scenario(BARBS, |w| {
        let city = found(w, A, 2);
        found(w, B, 22);
        w.set_active_player(C);
        let ram = spawn(w, C, UnitKind::BatteringRam, 12);
        let guard = spawn(w, C, UnitKind::Warrior, 13);
        let other = spawn(w, C, UnitKind::Warrior, 14);
        (city, ram, guard, other)
    });
    attach_expedition(&mut sim, city, plot(2), vec![ram, guard], true);
    let mut ai = NpcDriver::new();
    let first = checkpoint_order(&sim, &mut ai);
    assert_eq!(
        first,
        Command::Movement(MovementOrder::MoveTo {
            unit: guard,
            destination: plot(12)
        })
    );
    sim.execute(C, first).unwrap();
    let mut s = sim.snapshot();
    let tribe = s.units().get(ram).unwrap().tribe.unwrap();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let mut expedition = sim.state().tribes()[tribe.index()]
        .expedition
        .clone()
        .unwrap();
    // Both are still owned by a new operation in the same phase. The
    // reserve reaches the ram with fewer moves left on its planner.
    w.cancel_tribe_expedition(tribe);
    expedition.members.push(other);
    w.set_unit_tribe(other, Some(tribe));
    w.launch_tribe_expedition(
        tribe,
        expedition.target,
        expedition.assault,
        expedition.members,
        expedition.progress,
    );
    let replay = Simulator::from_snapshot(s);
    let next = checkpoint_order(&replay, &mut ai);
    assert_eq!(
        next,
        Command::Movement(MovementOrder::MoveTo {
            unit: other,
            destination: plot(12)
        })
    );
    assert!(replay.state().units().get(ram).unwrap().escort.is_none());
}

#[test]
fn a_failed_muster_keeps_its_links_until_recruitment_succeeds() {
    let (mut sim, (tribe, guard, ram)) = scenario(BARBS, |w| {
        let city = found(w, A, 2);
        found(w, B, 22);
        w.set_active_player(C);
        {
            w.grant_tech(C, c6_core::TechKind::Masonry)
        };
        w.place_camp(plot(15), 1);
        let tribe = w
            .start_tribe(
                plot(15),
                c6_rules::barbarians::TribeName {
                    kind: c6_rules::barbarians::TribeKind::Melee,
                    number: 1,
                },
            )
            .unwrap();
        w.set_tribe_boldness(tribe, 25);
        w.add_tribe_raid_report(
            tribe,
            c6_sim::state::ScoutReport {
                city,
                plot: plot(2),
                owner: A,
                difficulty: c6_rules::Difficulty::Prince,
            },
        );
        let guard = spawn(w, C, UnitKind::Warrior, 14);
        let ram = spawn(w, C, UnitKind::BatteringRam, 14);
        w.link_escort(guard, ram);
        for id in [guard, ram] {
            w.set_unit_tribe(id, Some(tribe));
        }
        (tribe, guard, ram)
    });
    let mut ai = NpcDriver::new();
    let first = checkpoint_order(&sim, &mut ai);
    assert!(matches!(first, Command::Raid(RaidOrder::MusterRaid { .. })));
    sim.execute(C, first).unwrap();
    assert!(sim.state().tribes()[tribe.index()].muster.is_some());
    assert!(!matches!(
        checkpoint_order(&sim, &mut ai),
        Command::Movement(MovementOrder::BreakEscort { .. })
    ));
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(sim.state().turn() + 1);
    for (kind, x) in [
        (UnitKind::Warrior, 13),
        (UnitKind::Warrior, 12),
        (UnitKind::Archer, 16),
        (UnitKind::Archer, 17),
        (UnitKind::Catapult, 18),
    ] {
        let id = spawn(&mut w, C, kind, x);
        w.set_unit_tribe(id, Some(tribe));
    }
    let mut sim = Simulator::from_snapshot(s);
    let bid = checkpoint_order(&sim, &mut ai);
    assert!(
        matches!(&bid,Command::Raid(RaidOrder::MusterRaid{recruits,..}) if recruits.contains(&guard)&&recruits.contains(&ram)),
        "{bid:?}"
    );
    sim.execute(C, bid).unwrap();
    assert!(sim.state().tribes()[tribe.index()].expedition.is_some());
    let detach = checkpoint_order(&sim, &mut ai);
    assert_eq!(
        detach,
        Command::Movement(MovementOrder::BreakEscort { unit: ram })
    );
    sim.execute(C, detach).unwrap();
    assert!(sim.state().units().get(guard).unwrap().escort.is_none());
    assert!(!matches!(
        checkpoint_order(&sim, &mut ai),
        Command::Movement(MovementOrder::BreakEscort { .. })
    ));
}

#[test]
fn raid_move_clears_only_live_members_before_the_approach_and_after_restore() {
    let (mut sim, (city, guard, scout)) = scenario(BARBS, |w| {
        let city = found(w, A, 2);
        found(w, B, 22);
        w.set_active_player(C);
        let guard = spawn(w, C, UnitKind::Warrior, 10);
        let scout = spawn(w, C, UnitKind::Scout, 16);
        for id in [guard, scout] {
            {
                w.set_unit_standing_order(
                    id,
                    StandingOrder::HeldMoveTo {
                        destination: plot(6),
                        allow_attack: false,
                    },
                )
            };
        }
        (city, guard, scout)
    });
    attach_expedition(&mut sim, city, plot(2), vec![scout, guard], false);
    let mut state = sim.snapshot();
    let tribe = state.units().get(guard).unwrap().tribe.unwrap();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_tribe_scout(tribe, scout);
    let target = w.state().tribes()[tribe.index()]
        .expedition
        .as_ref()
        .unwrap()
        .target;
    w.set_tribe_expedition_progress(tribe, c6_sim::state::ExpeditionProgress::Recruited);
    w.set_tribe_report(tribe, Some(target));
    let mut sim = Simulator::from_snapshot(state);
    let mut ai = NpcDriver::new();
    let next = checkpoint_order(&sim, &mut ai);
    assert_eq!(
        next,
        Command::Movement(MovementOrder::Cancel { unit: guard })
    );
    sim.execute(C, next).unwrap();
    let next = checkpoint_order(&sim, &mut ai);
    assert!(!matches!(
        next,
        Command::Movement(MovementOrder::Cancel { .. })
    ));
    assert!(
        sim.state()
            .units()
            .get(scout)
            .unwrap()
            .has_pending_operation()
    );
    assert!(
        !sim.state()
            .units()
            .get(guard)
            .unwrap()
            .has_pending_operation()
    );
}
