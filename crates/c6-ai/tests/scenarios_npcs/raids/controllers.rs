use super::*;
use c6_ai::npc::TacticalOrder;
use c6_core::UnitKind;
use c6_sim::state::ExpeditionProgress;

fn target(city: CityId) -> ScoutReport {
    ScoutReport {
        city,
        plot: plot(3),
        owner: A,
        difficulty: Difficulty::Prince,
    }
}

#[test]
fn capture_transfers_guard_and_home_loss_ends_the_pair_without_recruiting_it_twice() {
    let (mut sim, (tribe, scout, guard, ally)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        let (tribe, scout) = camp(w, 12, 13);
        let guard = spawn(w, C, UnitKind::Warrior, 8);
        let ally = spawn(w, C, UnitKind::Archer, 7);
        for id in [guard, ally] {
            w.set_unit_tribe(id, Some(tribe));
        }
        spawn(w, A, UnitKind::Builder, 9);
        w.launch_tribe_expedition(
            tribe,
            target(city),
            true,
            vec![guard, ally],
            ExpeditionProgress::Assembled,
        );
        w.add_tribe_delivered_report(tribe, target(city));
        w.set_tribe_boldness(tribe, 40);
        for x in 8..=12 {
            let m = c6_sim::visibility::snapshot_plot_for_player(w.state(), C, plot(x));
            w.remember_plot(C, plot(x), m);
        }
        (tribe, scout, guard, ally)
    });
    sim.execute(
        C,
        Command::Movement(MovementOrder::MoveUnit {
            unit: guard,
            to: plot(9),
        }),
    )
    .unwrap();
    let civilian = sim.state().barbarian_captures()[0].civilian;
    // Windows runs Make Formation before checking for a backup camp.
    // On a same-pass capture the operation fails but the formation stays.
    let mut same_pass = resume(sim.snapshot());
    same_pass
        .execute(
            C,
            Command::Movement(MovementOrder::Escort {
                guard,
                charge: civilian,
            }),
        )
        .unwrap();
    same_pass
        .execute(
            C,
            Command::Raid(RaidOrder::EndEscort {
                captor: guard,
                civilian,
            }),
        )
        .unwrap();
    assert!(same_pass.state().barbarian_captures().is_empty());
    assert!(
        same_pass
            .state()
            .escort_group(guard)
            .members()
            .any(|id| id == civilian)
    );

    // An escort deferred until the next activation gets a backup target.
    sim.world_mut().choose_captive_camps();
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert_eq!(
        v.own_tribe(tribe)
            .unwrap()
            .expedition
            .as_ref()
            .unwrap()
            .members,
        [ally]
    );
    for id in [guard, civilian] {
        assert_eq!(
            TacticalOrder::for_unit(&v, &[], id),
            Some(TacticalOrder::EscortCaptive {
                captor: guard,
                civilian
            })
        );
    }
    let mut ai = NpcDriver::new();
    // The surviving archer still belongs to the priority-four assault.
    // The priority-three escort may act only after the march.
    let step = choose(&sim, &mut ai);
    assert_eq!(
        step,
        Command::Movement(MovementOrder::MoveUnit {
            unit: ally,
            to: plot(6)
        })
    );
    sim.execute(C, step).unwrap();
    let mut link = choose(&sim, &mut ai);
    for _ in 0..2 {
        if !matches!(link, Command::Movement(MovementOrder::MoveUnit {unit,..}) if unit==ally)
            && link != Command::Raid(RaidOrder::AdvanceExpedition { tribe })
        {
            break;
        }
        sim.execute(C, link).unwrap();
        link = choose(&sim, &mut ai);
    }
    assert_eq!(
        link,
        Command::Movement(MovementOrder::Escort {
            guard,
            charge: civilian
        })
    );
    sim.execute(C, link).unwrap();
    let close = Command::Raid(RaidOrder::EndEscort {
        captor: guard,
        civilian,
    });
    assert!(sim.validate(C, &close).is_err());
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.remove_unit(ally);
    // The empty army still owns its tree at the next camp activation.
    // Its failure releases the queued report for the following turn.
    w.set_turn(2);
    assert!(w.take_queued_tribe_assault(tribe, 2).is_none());
    assert!(w.state().tribes()[tribe.index()].raid_target(2).is_none());
    w.set_turn(3);
    w.set_unit_acted(guard, false);
    let mut sim = resume(state);
    assert!(
        sim.validate(
            C,
            &Command::Raid(RaidOrder::MusterRaid {
                tribe,
                recruits: vec![guard]
            })
        )
        .is_err()
    );
    let muster = choose(&sim, &mut ai);
    assert_eq!(
        muster,
        Command::Raid(RaidOrder::MusterRaid {
            tribe,
            recruits: vec![]
        })
    );
    sim.execute(C, muster).unwrap();
    let mut state = sim.snapshot();
    assert!(state.world_mut(&mut context).remove_camp(plot(12)));
    let mut sim = resume(state);
    assert_eq!(sim.state().tribes()[tribe.index()].needed, [0; 4]);
    // The escort already ran before the new muster in the priority-three
    // sweep. Losing the camp cannot run the same tree again in that sweep.
    loop {
        let cmd = choose(&sim, &mut ai);
        if cmd == Command::EndTurn {
            break;
        }
        assert!(
            matches!(cmd,Command::Movement(MovementOrder::MoveUnit{unit,..}) if unit==scout),
            "{cmd:?}"
        );
        sim.execute(C, cmd).unwrap();
    }
    assert!(sim.state().units().get(guard).unwrap().escort.is_some());
    let mut state = sim.snapshot();
    state.world_mut(&mut context).set_turn(4);
    let mut sim = resume(state);
    let detach = choose(&sim, &mut ai);
    assert_eq!(
        detach,
        Command::Movement(MovementOrder::BreakEscort { unit: civilian })
    );
    sim.execute(C, detach).unwrap();
    assert!(
        sim.validate(
            C,
            &Command::Raid(RaidOrder::EndEscort {
                captor: civilian,
                civilian: guard
            })
        )
        .is_err()
    );
    assert_eq!(choose(&sim, &mut ai), close);
    sim.execute(C, close.clone()).unwrap();
    assert!(sim.validate(C, &close).is_err());
    assert!(sim.state().barbarian_captures().is_empty());
    assert_eq!(sim.state().units().get(guard).unwrap().tribe, Some(tribe));
    assert_eq!(sim.state().captured_from(civilian), Some(A));
}

#[test]
fn assault_recruitment_precedes_a_report_and_the_messenger_exits_formation_first() {
    let (mut sim, (scout, assault)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        let (id, scout) = camp(w, 10, 11);
        w.set_tribe_report(id, Some(target(city)));
        let worker = spawn(w, C, UnitKind::Builder, 11);
        w.record_barbarian_capture(worker, scout);
        w.link_escort(scout, worker);
        let (assault, _) = camp(w, 16, 17);
        w.set_tribe_boldness(assault, 25);
        w.add_tribe_raid_report(assault, target(city));
        (scout, assault)
    });
    let mut ai = NpcDriver::new();
    for expected in [
        Command::Raid(RaidOrder::MusterRaid {
            tribe: assault,
            recruits: vec![],
        }),
        Command::Movement(MovementOrder::BreakEscort { unit: scout }),
        Command::Raid(RaidOrder::DeliverScoutReport { scout }),
    ] {
        assert_eq!(choose(&sim, &mut ai), expected);
        sim.execute(C, expected).unwrap();
    }
}

#[test]
fn a_reporting_member_cannot_verify_a_raid_arrival_or_return() {
    for returning in [false, true] {
        let (sim, tribe) = scenario(PLAYERS, |w| {
            w.set_active_player(C);
            let city = found(w, A, 3);
            found(w, B, 22);
            let (id, scout) = camp(w, 14, if returning { 13 } else { 5 });
            w.set_tribe_report(id, Some(target(city)));
            w.launch_tribe_expedition(
                id,
                target(city),
                false,
                vec![scout],
                if returning {
                    ExpeditionProgress::Returning
                } else {
                    ExpeditionProgress::Recruited
                },
            );
            id
        });
        let cmd = Command::Raid(if returning {
            RaidOrder::ReturnRaid { tribe }
        } else {
            RaidOrder::AdvanceExpedition { tribe }
        });
        assert!(sim.validate(C, &cmd).is_err());
    }
}

#[test]
fn marching_assault_fires_before_an_earlier_raid_when_both_outposts_are_threatened() {
    let (mut sim, [raider, attacker]) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        [false, true].map(|assault| {
            let x = if assault { 17 } else { 9 };
            let (id, scout) = camp(w, x + 2, x + 3);
            w.set_unit_movement(scout, MovementPoints::ZERO);
            let archer = spawn(w, C, UnitKind::Archer, x);
            w.set_unit_tribe(archer, Some(id));
            spawn(w, A, UnitKind::Warrior, x + 1);
            w.launch_tribe_expedition(
                id,
                target(city),
                assault,
                vec![archer],
                if assault {
                    ExpeditionProgress::Assembled
                } else {
                    ExpeditionProgress::Recruited
                },
            );
            archer
        })
    });
    let mut ai = NpcDriver::new();
    for (attacker, x) in [(attacker, 18), (raider, 10)] {
        let cmd = choose(&sim, &mut ai);
        assert_eq!(
            cmd,
            Command::Combat(CombatOrder::Attack {
                attacker,
                mode: AttackMode::Ranged,
                plot: plot(x)
            })
        );
        sim.execute(C, cmd).unwrap();
        let advance = choose(&sim, &mut ai);
        assert_eq!(
            advance,
            Command::Movement(MovementOrder::AttackMove {
                unit: attacker,
                destination: plot(x)
            })
        );
        sim.execute(C, advance).unwrap();
        if x == 18 {
            let cancel = choose(&sim, &mut ai);
            assert_eq!(
                cancel,
                Command::Movement(MovementOrder::Cancel { unit: attacker })
            );
            sim.execute(C, cancel).unwrap();
        }
    }
}

#[test]
fn arrival_releases_the_pair_even_if_the_camp_still_exists_after_a_cold_restart() {
    let (mut sim, (guard, charge)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        found(w, A, 3);
        found(w, B, 22);
        let (tribe, _) = camp(w, 12, 13);
        let guard = spawn(w, C, UnitKind::Warrior, 11);
        let charge = spawn(w, C, UnitKind::Builder, 12);
        for id in [guard, charge] {
            w.set_unit_tribe(id, Some(tribe));
        }
        w.record_barbarian_capture(charge, guard);
        (guard, charge)
    });
    let expected = Command::Raid(RaidOrder::EndEscort {
        captor: guard,
        civilian: charge,
    });
    assert_eq!(choose(&sim, &mut NpcDriver::new()), expected);
    sim.execute(C, expected.clone()).unwrap();
    let sim = resume(sim.snapshot());
    assert!(sim.state().barbarian_captures().is_empty());
    assert_ne!(NpcDriver::new().decide(&sim).command(), &expected);
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(matches!(
        TacticalOrder::for_unit(&v, &[], guard),
        Some(TacticalOrder::DefendHome { .. })
    ));
}

// BehaviorTree::ReleaseUnits only offers singles. A formed guard is
// excluded even at priority four and cannot fill a missing cavalry slot.
#[test]
fn assault_recruits_only_free_units_and_leaves_the_captive_escort_intact() {
    let r = stock_rules();
    let kind = |key: &str| r.units.iter().find(|u| u.key == key).unwrap().kind;
    let horse = kind("barbarian_horseman");
    let bow = kind("barbarian_horse_archer");
    for complete in [false, true] {
        let (mut sim, (tribe, guard, civilian, recruits)) = scenario(PLAYERS, |w| {
            w.set_active_player(C);
            let city = found(w, A, 3);
            found(w, B, 22);
            let (tribe, _) = camp(w, 12, 13);
            let guard = spawn(w, C, horse, 9);
            let civilian = spawn(w, C, UnitKind::Builder, 9);
            let mut recruits = vec![spawn(w, C, horse, 10)];
            if complete {
                recruits.push(spawn(w, C, horse, 11));
                recruits.push(spawn(w, C, horse, 8));
            }
            recruits.push(spawn(w, C, bow, 14));
            if complete {
                recruits.push(spawn(w, C, bow, 15));
            }
            w.set_unit_tribe(guard, Some(tribe));
            for &uid in &recruits {
                w.set_unit_tribe(uid, Some(tribe));
            }
            w.record_capture(civilian, A);
            w.record_barbarian_capture(civilian, guard);
            w.link_escort(guard, civilian);
            w.set_tribe_kind(tribe, TribeKind::Cavalry);
            w.add_tribe_raid_report(tribe, target(city));
            w.set_tribe_boldness(tribe, 40);
            (tribe, guard, civilian, recruits)
        });
        let muster = |recruits| Command::Raid(RaidOrder::MusterRaid { tribe, recruits });
        assert!(sim.validate(C, &muster(vec![guard, guard])).is_err());
        assert!(sim.validate(C, &muster(vec![civilian])).is_err());
        let order = choose(&sim, &mut NpcDriver::new());
        assert_eq!(order, muster(recruits.clone()));
        sim.execute(C, order.clone()).unwrap();
        assert!(sim.validate(C, &order).is_err());
        let s = sim.state();
        let t = &s.tribes()[tribe.index()];
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert_eq!(s.captured_from(civilian), Some(A));
        if complete {
            assert_eq!(t.expedition.as_ref().unwrap().members, recruits);
        } else {
            assert_eq!(t.needed, [2, 1, 0, 0]);
            assert!(t.expedition.is_none());
        }
        assert!(s.escort_group(guard).members().any(|id| id == civilian));
        assert_eq!(
            TacticalOrder::for_unit(&v, &[], guard),
            Some(TacticalOrder::EscortCaptive {
                captor: guard,
                civilian
            })
        );
    }
}

#[test]
fn a_captive_guard_cannot_complete_a_partial_idle_team() {
    let r = stock_rules();
    let kind = |key: &str| r.units.iter().find(|u| u.key == key).unwrap().kind;
    let horse = kind("barbarian_horseman");
    let bow = kind("barbarian_horse_archer");
    let (mut sim, (tribe, guard, civilian, horseman, archer)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        let (tribe, _) = camp(w, 12, 13);
        let guard = spawn(w, C, horse, 9);
        let civilian = spawn(w, C, UnitKind::Builder, 9);
        let horseman = spawn(w, C, horse, 10);
        let archer = spawn(w, C, bow, 14);
        for uid in [guard, horseman, archer] {
            w.set_unit_tribe(uid, Some(tribe));
        }
        w.set_unit_hp(guard, 22);
        w.record_capture(civilian, A);
        w.record_barbarian_capture(civilian, guard);
        w.link_escort(guard, civilian);
        w.set_tribe_kind(tribe, TribeKind::Cavalry);
        w.add_tribe_delivered_report(tribe, target(city));
        w.set_tribe_boldness(tribe, 40);
        (tribe, guard, civilian, horseman, archer)
    });
    let order = |recruits| Command::Raid(RaidOrder::MusterRaid { tribe, recruits });
    assert!(sim.validate(C, &order(vec![guard])).is_err());
    // Standard 46, events 93316 and 100225. An outstanding order on
    // either side of the pair keeps the escort committed to its march.
    for leader in [guard, civilian] {
        let mut state = sim.snapshot();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .set_unit_orders(
                leader,
                c6_sim::state::UnitOrders::active(c6_sim::state::UnitOperation::MoveTo {
                    destination: plot(12),
                    mode: c6_sim::state::MoveMode::Ordinary,
                }),
            );
        let mut marching = resume(state);
        marching.execute(C, order(vec![horseman, archer])).unwrap();
        let camp = &marching.state().tribes()[tribe.index()];
        assert_eq!(camp.needed, [1, 0, 0, 0]);
        assert!(camp.expedition.is_none());
        assert_eq!(marching.state().barbarian_captures()[0].captor, guard);
    }
    for (turn, recruits, needed) in [(2, vec![], [2, 1, 0, 0]), (3, vec![horseman], [1, 1, 0, 0])] {
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        for id in [horseman, archer] {
            w.set_unit_acted(id, !recruits.contains(&id));
        }
        sim = resume(state);
        sim.execute(C, order(recruits)).unwrap();
        let s = sim.state();
        let camp = &s.tribes()[tribe.index()];
        assert_eq!(camp.needed, needed);
        assert!(camp.expedition.is_none());
        assert_eq!(s.barbarian_captures()[0].captor, guard);
        let mut state = sim.snapshot();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .set_turn(turn);
        sim = resume(state);
    }
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_unit_acted(archer, false);
    sim = resume(state);
    sim.execute(C, order(vec![horseman, archer])).unwrap();
    let s = sim.state();
    let camp = &s.tribes()[tribe.index()];
    assert!(camp.expedition.is_none());
    assert_eq!(camp.needed, [1, 0, 0, 0]);
    assert_eq!(s.barbarian_captures()[0].captor, guard);
    assert!(s.escort_group(guard).members().any(|id| id == civilian));
}

// Standard 42, turns 75–80. An Archer captures a Builder while its
// outpost is assembling an assault. The camp orders a replacement.
#[test]
fn an_assault_cannot_recapture_a_newly_assigned_guard() {
    let (mut sim, (tribe, guard, available)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        let (tribe, _) = camp(w, 12, 13);
        let guard = spawn(w, C, UnitKind::Archer, 9);
        let civilian = spawn(w, C, UnitKind::Builder, 9);
        let available = vec![
            spawn(w, C, UnitKind::Warrior, 10),
            spawn(w, C, UnitKind::Warrior, 11),
            spawn(w, C, UnitKind::Warrior, 14),
            spawn(w, C, UnitKind::Archer, 15),
        ];
        for &uid in available.iter().chain([&guard]) {
            w.set_unit_tribe(uid, Some(tribe));
        }
        w.set_tribe_kind(tribe, TribeKind::Melee);
        w.begin_tribe_muster(tribe, target(city), 1, true);
        w.record_capture(civilian, A);
        w.record_barbarian_capture(civilian, guard);
        (tribe, guard, available)
    });
    let muster = |recruits| Command::Raid(RaidOrder::MusterRaid { tribe, recruits });
    assert!(sim.validate(C, &muster(vec![guard])).is_err());
    let order = choose(&sim, &mut NpcDriver::new());
    assert_eq!(order, muster(available));
    sim.execute(C, order).unwrap();
    let state = sim.state();
    assert_eq!(state.tribes()[tribe.index()].needed, [0, 1, 0, 0]);
    assert_eq!(state.barbarian_captures()[0].captor, guard);
}

#[test]
fn a_captor_escorting_a_ram_cannot_also_pair_with_its_captive() {
    let (mut sim, (guard, ram, civilian)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        found(w, A, 3);
        found(w, B, 22);
        let guard = spawn(w, C, UnitKind::Warrior, 9);
        let ram = spawn(w, C, UnitKind::BatteringRam, 9);
        let civilian = spawn(w, C, UnitKind::Builder, 9);
        w.link_escort(guard, ram);
        w.record_capture(civilian, A);
        w.record_barbarian_capture(civilian, guard);
        (guard, ram, civilian)
    });
    let end = choose(&sim, &mut NpcDriver::new());
    assert_eq!(
        end,
        Command::Raid(RaidOrder::EndEscort {
            captor: guard,
            civilian
        })
    );
    sim.execute(C, end).unwrap();
    assert!(
        sim.state()
            .escort_group(guard)
            .members()
            .any(|id| id == ram)
    );
    assert!(sim.state().units().get(civilian).unwrap().escort.is_none());
}

#[test]
fn captive_camps_use_live_land_connections_and_survey_order_across_fog() {
    let (sim, ()) = scenario(PLAYERS, |w| {
        for y in 0..8 {
            w.set_terrain(PlotId::new(y * 24 + 18), Terrain::Mountain, false);
        }
        for x in [21, 16, 12] {
            w.place_camp(plot(x), 1);
        }
        let guard = spawn(w, C, UnitKind::Warrior, 2);
        let civilian = spawn(w, C, UnitKind::Builder, 2);
        w.record_barbarian_capture(civilian, guard);
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(!v.is_discovered(plot(7)));
    let event = v.own_barbarian_captures().next().unwrap();
    assert_eq!(v.captive_camps(event), [plot(16), plot(12)]);
}
