use super::*;
use c6_core::UnitKind;
use c6_sim::combat::strikes::Site as StrikeSite;
use c6_sim::state::ExpeditionProgress;

fn report(owner: PlayerId, city: CityId, x: u32) -> ScoutReport {
    ScoutReport {
        owner,
        city,
        plot: plot(x),
        difficulty: Difficulty::Prince,
    }
}

fn replay(sim: &Simulator, driver: &mut NpcDriver) -> Command {
    let decision = replay_decision(sim, driver);
    assert!(!decision.has_draws(), "{decision:?}");
    decision.command().clone()
}

fn replay_decision(sim: &Simulator, driver: &mut NpcDriver) -> c6_sim::Decision {
    let mut restored = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(driver.state()).unwrap()).unwrap(),
    );
    let decision = driver.decide_from_view(&PlayerView::from_simulator(sim, C).unwrap());
    let cold = resume(sim.snapshot());
    assert_eq!(decision, restored.decide(&cold));
    assert_eq!(driver.state(), restored.state());
    sim.validate_decision(C, &decision).unwrap();
    decision
}

#[test]
fn an_earlier_courier_slot_cannot_replace_the_city_already_selected_at_activation() {
    let (mut sim, (tribe, scout, first, second)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let first = found(w, A, 2);
        let second = found(w, B, 22);
        let (tribe, scout) = camp(w, 12, 13);
        w.set_tribe_boldness(tribe, 20);
        w.add_tribe_delivered_report(tribe, report(A, first, 2));
        w.set_tribe_report(tribe, Some(report(B, second, 22)));
        (tribe, scout, first, second)
    });
    let mut driver = NpcDriver::new();
    let cmd = replay(&sim, &mut driver);
    assert_eq!(cmd, Command::Raid(RaidOrder::DeliverScoutReport { scout }));
    sim.execute(C, cmd).unwrap();
    let cmd = replay(&sim, &mut driver);
    assert_eq!(
        cmd,
        Command::Raid(RaidOrder::MusterRaid {
            tribe,
            recruits: vec![]
        })
    );
    sim.execute(C, cmd).unwrap();
    let t = &sim.state().tribes()[tribe.index()];
    assert_eq!(t.muster.unwrap().target.city, first);
    assert_eq!(t.delivered, [report(B, second, 22)]);
}

#[test]
fn committed_raid_rejects_a_replacement_or_transferred_archer_after_an_earlier_notice() {
    let (mut sim, (scout, unit, enemy)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 2);
        found(w, B, 22);
        let (first, scout) = camp(w, 16, 17);
        w.set_tribe_report(first, Some(report(A, city, 2)));
        let (id, _) = camp(w, 13, 14);
        let unit = spawn(w, C, UnitKind::Archer, 10);
        w.set_unit_tribe(unit, Some(id));
        w.launch_tribe_expedition(
            id,
            report(A, city, 2),
            false,
            vec![unit],
            ExpeditionProgress::Recruited,
        );
        (scout, unit, spawn(w, A, UnitKind::Archer, 8))
    });
    let mut driver = NpcDriver::new();
    let cmd = replay(&sim, &mut driver);
    assert_eq!(cmd, Command::Raid(RaidOrder::DeliverScoutReport { scout }));
    sim.execute(C, cmd).unwrap();
    for variant in 0..4 {
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        match variant {
            0 => (),
            1 => w.transfer_unit(enemy, B),
            _ => {
                w.remove_unit(enemy);
                spawn(&mut w, A, UnitKind::Archer, 8);
                if variant == 3 {
                    w.set_war(A, B, true);
                }
            }
        }
        let sim = resume(state);
        let attack = Command::Combat(CombatOrder::Attack {
            attacker: unit,
            plot: plot(8),
            mode: AttackMode::Ranged,
        });
        sim.validate(C, &attack).unwrap();
        let next = replay(&sim, &mut driver.clone());
        assert_eq!(next == attack, variant == 0, "{variant}: {next:?}");
    }
}

#[test]
fn only_a_declaration_involving_the_minor_recollects_targets_before_its_city_tree() {
    for variant in 0..5 {
        let (mut sim, city) = scenario(
            &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
            |w| {
                found(w, A, 2);
                found(w, B, 22);
                let city = found(w, C, 10);
                w.set_active_player(C);
                w.set_city_outer_max_hp(city, 100);
                w.set_city_outer_hp(city, 100);
                w.set_city_strikes(city, 1);
                if variant != 0 {
                    w.set_war(C, A, true);
                }
                city
            },
        );
        let mut driver = NpcDriver::new();

        let decision = driver.decide(&sim);
        let first = decision.command().clone();
        assert!(
            matches!(first, Command::Progression(_) | Command::City(_)),
            "{first:?}"
        );
        sim.execute_decision(C, decision).unwrap();
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let target = spawn(&mut w, A, UnitKind::Warrior, 11);
        match variant {
            0 => w.set_war(A, C, true),
            1 => w.set_war(A, B, true),
            2 => w.set_war(A, C, false),
            3 => {
                w.set_war(B, C, true);
                w.set_war(B, C, false);
            }
            _ => w.set_met(C, B),
        }
        let mut sim = resume(state);
        let mut copy = NpcDriver::from_state(
            bincode::deserialize(&bincode::serialize(driver.state()).unwrap()).unwrap(),
        );

        let mut strikes = 0;
        for _ in 0..36 {
            let decision = driver.decide(&sim);
            let cmd = decision.command().clone();
            let v = PlayerView::from_simulator(&sim, C).unwrap();
            assert_eq!(decision, copy.decide_from_view(&v));
            assert_eq!(driver.state(), copy.state());
            if cmd == Command::EndTurn {
                break;
            }
            strikes += usize::from(
                cmd == Command::Combat(CombatOrder::Strike(StrikeSite::City(city), target)),
            );
            sim.execute_decision(C, decision).unwrap();
        }
        assert_eq!(
            strikes,
            usize::from(matches!(variant, 0 | 3)),
            "variant {variant}"
        );
    }
}

#[test]
fn transfer_preserves_a_started_muster_but_invalidates_queued_reports() {
    for assault in [false, true] {
        let (mut sim, (tribe, old, later, scout)) = scenario(PLAYERS, |w| {
            w.set_active_player(C);
            let old = found(w, A, 2);
            let later = found(w, B, 22);
            let (tribe, scout) = camp(w, 12, 13);
            w.set_tribe_boldness(tribe, 35);
            w.add_tribe_delivered_report(tribe, report(B, later, 22));
            if assault {
                w.add_tribe_raid_report(tribe, report(A, old, 2));
            } else {
                w.add_tribe_delivered_report(tribe, report(A, old, 2));
                w.set_tribe_report(tribe, Some(report(B, later, 22)));
            }
            (tribe, old, later, scout)
        });
        let mut driver = NpcDriver::new();
        if !assault {
            let cmd = replay(&sim, &mut driver);
            assert_eq!(cmd, Command::Raid(RaidOrder::DeliverScoutReport { scout }));
            sim.execute(C, cmd).unwrap();
        }
        let mut s = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.transfer_city(old, B);
        let t = &w.state().tribes()[tribe.index()];
        if assault {
            assert!(t.raid_target(1).is_none());
            // The invalid top slot is only popped when the queue is checked.
            assert!(w.take_queued_tribe_assault(tribe, 1).is_none());
        } else {
            // Launching the operation has not spent its first recruitment tick.
            assert_eq!(t.raid_target(1).unwrap().city, old);
        }
        let target = if assault { later } else { old };
        assert_eq!(
            w.state().tribes()[tribe.index()]
                .raid_target(2)
                .unwrap()
                .city,
            target
        );
        w.set_turn(2);
        let mut sim = resume(s);
        let cmd = replay(&sim, &mut driver);
        assert_eq!(
            cmd,
            Command::Raid(RaidOrder::MusterRaid {
                tribe,
                recruits: vec![]
            })
        );
        sim.execute(C, cmd).unwrap();
        assert_eq!(
            sim.state().tribes()[tribe.index()]
                .muster
                .unwrap()
                .target
                .city,
            target
        );
    }
}

#[test]
fn notice_commits_the_raid_before_a_boldness_change_and_keeps_the_invasion_queued() {
    let (mut sim, (tribe, scout, old, new)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let old = found(w, A, 2);
        let new = found(w, B, 22);
        let (tribe, scout) = camp(w, 12, 13);
        w.set_tribe_boldness(tribe, 20);
        w.set_tribe_raid_score(tribe, 10);
        w.add_tribe_raid_report(tribe, report(A, old, 2));
        w.set_tribe_report(tribe, Some(report(B, new, 22)));
        (tribe, scout, old, new)
    });
    let mut driver = NpcDriver::new();
    let delivery = Command::Raid(RaidOrder::DeliverScoutReport { scout });
    assert_eq!(replay(&sim, &mut driver), delivery);
    sim.execute(C, delivery.clone()).unwrap();
    assert!(sim.validate(C, &delivery).is_err());
    let t = &sim.state().tribes()[0];
    assert_eq!(t.muster.unwrap().target.city, new);
    assert_eq!(t.raid_score, 0);
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .change_tribe_boldness(tribe, 15);
    let mut sim = resume(state);
    let muster = Command::Raid(RaidOrder::MusterRaid {
        tribe,
        recruits: vec![],
    });
    assert_eq!(replay(&sim, &mut driver), muster);
    sim.execute(C, muster.clone()).unwrap();
    assert!(sim.validate(C, &muster).is_err());
    let t = &sim.state().tribes()[0];
    assert_eq!(t.raided[0].city, old);
    assert_eq!(t.muster.unwrap().target.city, new);
    assert!(!t.muster.unwrap().assault);
}

#[test]
fn dispersed_force_keeps_its_controller_and_rally_but_cannot_start_the_queued_assault() {
    use c6_ai::npc::{RaidPhase, TacticalOrder};
    let (mut sim, (tribe, unit)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 2);
        found(w, B, 22);
        let (tribe, _) = camp(w, 12, 13);
        let unit = spawn(w, C, UnitKind::Warrior, 4);
        w.set_unit_tribe(unit, Some(tribe));
        w.set_tribe_boldness(tribe, 35);
        w.launch_tribe_expedition(
            tribe,
            report(A, city, 2),
            false,
            vec![unit],
            ExpeditionProgress::Recruited,
        );
        assert!(w.remove_camp(plot(12)));
        camp(w, 12, 11);
        (tribe, unit)
    });
    let mut driver = NpcDriver::new();
    let advance = Command::Raid(RaidOrder::AdvanceExpedition { tribe });
    assert_eq!(replay(&sim, &mut driver), advance);
    sim.execute(C, advance.clone()).unwrap();
    assert!(sim.validate(C, &advance).is_err());
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_tribe_raid_score(tribe, 10);
    w.move_unit(unit, plot(12));
    let mut sim = resume(state);
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(matches!(TacticalOrder::for_unit(&v,&[],unit),
        Some(TacticalOrder::RaidCity {tribe:id,phase:RaidPhase::Return,..}) if id==tribe));
    let back = Command::Raid(RaidOrder::ReturnRaid { tribe });
    assert_eq!(replay(&sim, &mut driver), back);
    sim.execute(C, back.clone()).unwrap();
    assert!(sim.validate(C, &back).is_err());
    let t = &sim.state().tribes()[0];
    assert_eq!(t.raided.len(), 1);
    assert!(t.raid_target(sim.state().turn() + 1).is_none());
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert_eq!(TacticalOrder::for_unit(&v, &[], unit), None);
}

#[test]
fn declaration_refreshes_existing_minor_planners_without_adding_a_new_source() {
    for (refresh, replace) in [(false, false), (true, false), (true, true)] {
        let (mut sim, archer) = scenario(
            &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
            |w| {
                found(w, A, 2);
                found(w, B, 22);
                found(w, C, 15);
                w.set_active_player(C);
                w.set_war(A, C, true);
                spawn(w, C, UnitKind::Warrior, 15);
                spawn(w, C, UnitKind::Archer, 9)
            },
        );
        let mut ai = NpcDriver::new();
        let decision = ai.decide(&sim);
        let cmd = decision.command().clone();
        assert_ne!(cmd, Command::EndTurn);
        sim.execute_decision(C, decision).unwrap();
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let target = spawn(&mut w, A, UnitKind::Warrior, 7);
        w.set_unit_hp(target, 1);
        let unit = if replace {
            w.remove_unit(archer);
            spawn(&mut w, C, UnitKind::Archer, 9)
        } else {
            archer
        };
        if refresh {
            w.set_war(B, C, true);
        }
        let mut sim = resume(state);
        let shot = Command::Combat(CombatOrder::Attack {
            attacker: unit,
            mode: AttackMode::Ranged,
            plot: plot(7),
        });
        sim.validate(C, &shot).unwrap();
        let mut fired = false;
        for _ in 0..36 {
            let decision = replay_decision(&sim, &mut ai);
            let cmd = decision.command().clone();
            if cmd == Command::EndTurn {
                break;
            }
            fired |= cmd == shot;
            sim.execute_decision(C, decision).unwrap();
        }
        assert_eq!(
            fired,
            refresh && !replace,
            "refresh {refresh}, replace {replace}"
        );
    }
}
