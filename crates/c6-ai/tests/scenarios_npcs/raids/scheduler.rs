use super::*;
use c6_ai::{
    HeuristicPolicy, MatchRunner, MatchSnapshot, Policy,
    npc::{NpcOperation, TacticalOrder},
};
use c6_core::UnitKind;
use c6_rules::Leader;
use c6_sim::state::ExpeditionProgress;

fn target(city: CityId) -> ScoutReport {
    ScoutReport {
        city,
        owner: A,
        plot: plot(3),
        difficulty: Difficulty::Prince,
    }
}

fn restore(driver: &NpcDriver) -> NpcDriver {
    NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(driver.state()).unwrap()).unwrap(),
    )
}

#[test]
fn report_slots_are_reused_in_reverse_release_order_after_reload() {
    let (mut sim, (city, camps)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        let camps = [7, 11, 15, 19].map(|x| camp(w, x, x + 1));
        for &(id, _) in &camps[..2] {
            w.set_tribe_report(id, Some(target(city)));
        }
        (city, camps)
    });
    let mut driver = NpcDriver::new();
    let deliver = |scout| Command::Raid(RaidOrder::DeliverScoutReport { scout });
    for &(_, uid) in &camps[..2] {
        let cmd = choose(&sim, &mut driver);
        assert_eq!(cmd, deliver(uid));
        sim.execute(C, cmd).unwrap();
    }
    // Dispatch the cleanup at the end of this priority before starting
    // another activation. Checkpoint the vacancies as well as live trees.
    let _ = choose(&sim, &mut driver);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_turn(2);
    for &(id, _) in &camps[2..] {
        w.set_tribe_report(id, Some(target(city)));
    }
    let mut sim = resume(state);
    let mut copy = restore(&driver);
    for &(_, uid) in camps[2..].iter().rev() {
        let cmd = choose(&sim, &mut driver);
        assert_eq!(cmd, deliver(uid));
        assert_eq!(choose(&sim, &mut copy), cmd);
        assert_eq!(copy.state(), driver.state());
        sim.execute(C, cmd).unwrap();
    }
}

#[test]
fn an_older_raid_keeps_its_slot_from_muster_through_pillage_before_a_new_muster() {
    let (mut sim, (early, late, unit)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        let (early, _) = camp(w, 10, 11);
        let (late, _) = camp(w, 17, 18);
        let unit = spawn(w, C, UnitKind::Warrior, 4);
        w.set_unit_tribe(unit, Some(late));
        w.set_improvement(plot(4), c6_core::ImprovementKind::Farm);
        w.set_tribe_boldness(late, 24);
        w.add_tribe_delivered_report(late, target(city));
        (early, late, unit)
    });
    let mut driver = NpcDriver::new();
    let cmd = choose(&sim, &mut driver);
    assert!(matches!(&cmd,Command::Raid(RaidOrder::MusterRaid{tribe,..}) if *tribe==late));
    sim.execute(C, cmd).unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_turn(2);
    let target = w.state().tribes()[late.index()].muster.unwrap().target;
    w.set_tribe_boldness(early, 24);
    w.add_tribe_delivered_report(early, target);
    for (x, kind) in [(7, UnitKind::Warrior), (8, UnitKind::Archer)] {
        let id = spawn(&mut w, C, kind, x);
        w.set_unit_tribe(id, Some(late));
    }
    let mut sim = resume(state);
    for i in 0..4 {
        let mut cold = restore(&driver);
        let next = choose(&sim, &mut driver);
        assert_eq!(choose(&sim, &mut cold), next);
        match i {
            0 => assert!(
                matches!(&next,Command::Raid(RaidOrder::MusterRaid{tribe,recruits}) if *tribe==late && recruits.len()==3)
            ),
            1 => assert_eq!(
                next,
                Command::Raid(RaidOrder::AdvanceExpedition { tribe: late })
            ),
            2 => assert_eq!(next, Command::Combat(CombatOrder::Pillage { unit })),
            _ => assert!(
                matches!(&next,Command::Raid(RaidOrder::MusterRaid{tribe,..}) if *tribe==early),
                "{next:?}"
            ),
        }
        sim.execute(C, next).unwrap();
    }
}

#[test]
fn assault_volley_continues_after_transfer_before_the_waiting_report() {
    let (mut sim, (scout, city, archers)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        let b = found(w, B, 22);
        let (report, scout) = camp(w, 6, 7);
        w.set_tribe_report(
            report,
            Some(ScoutReport {
                city: b,
                owner: B,
                plot: plot(22),
                difficulty: Difficulty::Prince,
            }),
        );
        let (attack, _) = camp(w, 17, 18);
        let archers = [10, 14].map(|x| {
            let id = spawn(w, C, UnitKind::Archer, x);
            w.set_unit_tribe(id, Some(attack));
            id
        });
        for x in [8, 16] {
            spawn(w, A, UnitKind::Warrior, x);
        }
        w.launch_tribe_expedition(
            attack,
            target(city),
            true,
            archers.to_vec(),
            ExpeditionProgress::Assembled,
        );
        (scout, city, archers)
    });
    let mut driver = NpcDriver::new();
    let next = choose(&sim, &mut driver);
    assert!(
        matches!(next,Command::Combat(CombatOrder::Attack{attacker,..}) if attacker==archers[0]),
        "{next:?}"
    );
    sim.execute(C, next).unwrap();
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .transfer_city(city, B);
    let sim = resume(state);
    let mut cold = restore(&driver);
    let next = choose(&sim, &mut driver);
    assert_eq!(
        next,
        Command::Combat(CombatOrder::Attack {
            attacker: archers[1],
            mode: AttackMode::Ranged,
            plot: plot(16)
        })
    );
    assert_eq!(choose(&sim, &mut cold), next);
    assert!(
        sim.state()
            .tribes()
            .iter()
            .any(|t| t.scout == scout && t.report.is_some())
    );
}

#[test]
fn duel_replays_from_the_middle_of_a_multi_unit_operation_through_both_minor_seats() {
    let mut runner = c6_ai::stock_heuristic_runner(
        Simulator::new_stock(c6_sim::MatchConfig {
            roster: c6_sim::Roster {
                leaders: &[Leader::Trajan, Leader::QinShiHuang],
                ..Default::default()
            },
            ..Default::default()
        })
        .unwrap(),
    );
    runner.run_until(15).unwrap();
    let mut rng = runner.snapshot().policy_rng;
    let mut policies = [HeuristicPolicy::new(), HeuristicPolicy::new()];
    let mut checkpoint = None;
    let mut expected = Vec::new();
    let mut guards = Vec::new();
    let mut raids = 0;
    for _ in 0..15000 {
        let s = runner.sim.state();
        if s.turn() > 72 {
            break;
        }
        let actor = s.active_player();
        let v = PlayerView::from_simulator(&runner.sim, actor).unwrap();
        let kind = v.player().kind;
        let decision = if kind == PlayerKind::Major {
            runner.npc_driver.observe_major(&v);
            let command = policies[actor.index()].choose_command(&v, &mut rng);
            if command == Command::EndTurn {
                runner.npc_driver.finish_major(&v);
            }
            command.into()
        } else {
            runner.npc_driver.decide(&runner.sim)
        };
        let cmd = decision.command().clone();
        let mut save = false;
        if kind == PlayerKind::CityState {
            let seat = &runner.npc_driver.state().seats[actor.index()];
            if seat.operations.iter().any(|op| {
                matches!(
                    op,
                    NpcOperation::DefendHome { units, .. } | NpcOperation::Relief { units, .. }
                        if !units.is_empty()
                )
            }) && !guards.contains(&actor)
            {
                guards.push(actor);
            }
        } else if kind == PlayerKind::Barbarian
            && let Command::Movement(
                MovementOrder::MoveUnit { unit, .. } | MovementOrder::MoveVia { unit, .. },
            ) = cmd
            && let Some(TacticalOrder::RaidCity { units, .. }) =
                TacticalOrder::for_unit(&v, &[], unit)
            && units.len() > 1
        {
            raids += 1;
            save = checkpoint.is_none();
        }
        if checkpoint.is_some() {
            expected.push((actor, decision.clone()));
        }
        runner.sim.execute_decision(actor, decision).unwrap();
        if save {
            let snap = MatchSnapshot {
                state: runner.sim.snapshot(),
                npc_ai: runner.npc_driver.state().clone(),
                policy_rng: rng,
            };
            checkpoint = Some(bincode::serialize(&snap).unwrap());
        }
    }
    assert_eq!(runner.sim.state().turn(), 73);
    assert_eq!(guards.len(), 2);
    assert!(raids > 1);
    let mut replay = MatchRunner::from_snapshot(
        bincode::deserialize(&checkpoint.unwrap()).unwrap(),
        vec![
            Box::new(HeuristicPolicy::new()),
            Box::new(HeuristicPolicy::new()),
        ],
    );
    let mut orders = expected.into_iter();
    crate::offline::drive(&mut replay, 72, |actor, _, cmd, forced| {
        assert!(!forced);
        assert_eq!(orders.next(), Some((actor, cmd.clone())));
    })
    .unwrap();
    assert!(orders.next().is_none());
    assert_eq!(runner.sim.state(), replay.sim.state());
    assert_eq!(runner.npc_driver.state(), replay.npc_driver.state());
    assert_eq!(rng, replay.snapshot().policy_rng);
}

#[test]
fn a_scout_joining_after_homeland_recruitment_waits_for_the_next_activation() {
    let (mut sim, scout) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            w.set_active_player(C);
            found(w, A, 2);
            found(w, B, 22);
            found(w, C, 10);
            spawn(w, C, UnitKind::Scout, 15)
        },
    );
    let mut ai = NpcDriver::new();
    for _ in 0..15 {
        let cmd = choose(&sim, &mut ai);
        assert_ne!(cmd, Command::EndTurn);
        let hold = cmd == Command::Movement(MovementOrder::SkipUnit { unit: scout });
        sim.execute(C, cmd).unwrap();
        if hold {
            break;
        }
    }
    assert_eq!(
        sim.state().units().get(scout).unwrap().orders,
        UnitOrders::SKIP
    );
    let mut state = sim.snapshot();
    let late = spawn(
        &mut state.world_mut(&mut c6_sim::SimRuntime::setup()),
        C,
        UnitKind::Scout,
        16,
    );
    let sim = resume(state);
    assert_eq!(choose(&sim, &mut restore(&ai)), Command::EndTurn);
    assert_eq!(choose(&sim, &mut ai), Command::EndTurn);
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_turn(2);
    let mut sim = resume(state);
    let expected = Command::Movement(MovementOrder::SkipUnit { unit: late });
    for _ in 0..15 {
        let cmd = choose(&sim, &mut ai);
        if cmd == expected {
            sim.execute(C, cmd).unwrap();
            return;
        }
        assert_ne!(cmd, Command::EndTurn);
        sim.execute(C, cmd).unwrap();
    }
    panic!("late scout was not recruited");
}

#[test]
fn an_active_city_defense_owns_both_guard_and_reinforcements_before_support_seeks_partners() {
    let (mut sim, (ram, guard, other)) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            w.set_active_player(C);
            found(w, A, 2);
            found(w, B, 22);
            found(w, C, 10);
            w.set_war(A, C, true);
            let guard = spawn(w, C, UnitKind::Warrior, 10);
            let other = spawn(w, C, UnitKind::Warrior, 12);
            spawn(w, A, UnitKind::Catapult, 8);
            (spawn(w, C, UnitKind::BatteringRam, 10), guard, other)
        },
    );
    let mut ai = NpcDriver::new();
    for _ in 0..30 {
        let cmd = choose(&sim, &mut ai);
        let seat = &ai.state().seats[C.index()];
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert!(matches!(
            TacticalOrder::for_unit(&v, &seat.operations, guard),
            Some(TacticalOrder::Garrison { .. })
        ));
        assert!(matches!(
            TacticalOrder::for_unit(&v, &seat.operations, other),
            Some(TacticalOrder::Relief { .. })
        ));
        assert!(!matches!(cmd,Command::Movement(MovementOrder::Escort{charge,..}) if charge==ram));
        if cmd == Command::EndTurn {
            return;
        }
        sim.execute(C, cmd).unwrap();
    }
    panic!("city defense did not finish");
}
