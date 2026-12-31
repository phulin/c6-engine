use super::*;
use c6_core::MovementPoints;
use c6_core::UnitKind;
use c6_rules::GameSpeed;
use c6_sim::state::ExpeditionProgress;

#[test]
fn recruitment_deadline_scales_and_still_permits_a_final_success() {
    for (speed, assault, limit, complete) in [
        (GameSpeed::Online, false, 5, false),
        (GameSpeed::Epic, false, 15, true),
        (GameSpeed::Marathon, true, 45, false),
    ] {
        let (mut sim, (id, unit)) = scenario_at_speed(PLAYERS, speed, |w| {
            w.set_active_player(C);
            let city = found(w, A, 3);
            found(w, B, 22);
            let (id, _) = camp(w, 13, 14);
            let unit = spawn(w, C, UnitKind::Warrior, 11);
            w.set_unit_tribe(unit, Some(id));
            let target = ScoutReport {
                owner: A,
                city,
                plot: plot(3),
                difficulty: Difficulty::Settler,
            };
            w.set_tribe_boldness(id, 25);
            if assault {
                w.add_tribe_raid_report(id, target);
            } else {
                w.add_tribe_delivered_report(id, target);
            }
            (id, unit)
        });
        for turn in [1, limit, limit + 1] {
            let mut s = sim.snapshot();
            let mut context = c6_sim::SimRuntime::setup();
            let mut w = s.world_mut(&mut context);
            w.set_turn(turn);
            w.set_unit_acted(unit, !complete || turn <= limit);
            sim = resume(s);
            let command = Command::Raid(RaidOrder::MusterRaid {
                tribe: id,
                recruits: if complete && turn > limit {
                    vec![unit]
                } else {
                    vec![]
                },
            });
            sim.execute(C, command.clone()).unwrap();
            assert!(sim.validate(C, &command).is_err());
            let t = &sim.state().tribes()[id.index()];
            assert_eq!(t.muster.is_some(), turn <= limit);
            assert_eq!(
                t.expedition.is_some(),
                (complete || assault) && turn > limit
            );
            if assault && !complete && turn > limit {
                let fallback = t.expedition.as_ref().unwrap();
                assert!(fallback.members.is_empty());
                assert_eq!(fallback.progress, ExpeditionProgress::Recruited);
                assert!(!t.can_launch(turn + 1));
            }
        }
    }
}

#[test]
fn slow_raid_can_complete_move_child_after_minimum_except_during_city_attack() {
    for difficulty in [Difficulty::Prince, Difficulty::Immortal] {
        let (mut sim, (id, unit)) = scenario_at_speed(PLAYERS, GameSpeed::Epic, |w| {
            w.set_active_player(C);
            w.set_turn(11);
            let city = found(w, A, 3);
            found(w, B, 22);
            let (id, _) = camp(w, 13, 14);
            let unit = spawn(w, C, UnitKind::Warrior, 6);
            w.set_unit_tribe(unit, Some(id));
            w.set_tribe_boldness(id, 25);
            w.launch_tribe_expedition(
                id,
                ScoutReport {
                    owner: A,
                    city,
                    plot: plot(3),
                    difficulty,
                },
                false,
                vec![unit],
                ExpeditionProgress::AtTarget { since: 1 },
            );
            (id, unit)
        });
        let advance = Command::Raid(RaidOrder::AdvanceExpedition { tribe: id });
        assert!(sim.validate(C, &advance).is_err());
        let mut s = sim.snapshot();
        s.world_mut(&mut c6_sim::SimRuntime::setup()).set_turn(12);
        sim = resume(s);
        if difficulty == Difficulty::Prince {
            assert_eq!(choose(&sim, &mut NpcDriver::new()), advance);
            sim.execute(C, advance.clone()).unwrap();
            assert!(sim.validate(C, &advance).is_err());
            assert_eq!(
                sim.state().tribes()[id.index()]
                    .expedition
                    .as_ref()
                    .unwrap()
                    .progress,
                ExpeditionProgress::Returning
            );
        } else {
            assert!(sim.validate(C, &advance).is_err());
        }
        let mut s = sim.snapshot();
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .move_unit(unit, plot(12));
        sim = resume(s);
        let recall = Command::Raid(RaidOrder::ReturnRaid { tribe: id });
        if difficulty == Difficulty::Immortal {
            assert!(sim.validate(C, &recall).is_err());
            let mut s = sim.snapshot();
            s.world_mut(&mut c6_sim::SimRuntime::setup()).set_turn(16);
            sim = resume(s);
        }
        assert_eq!(choose(&sim, &mut NpcDriver::new()), recall);
        sim.execute(C, recall).unwrap();
        let t = &sim.state().tribes()[id.index()];
        assert!(t.raid_target(sim.state().turn()).is_none());
        assert!(t.raid_target(sim.state().turn() + 1).is_some());
    }
}

#[test]
fn delivery_locks_reporting_but_a_new_sighting_still_sets_the_shared_delay() {
    let (mut sim, (id, scout)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        found(w, A, 3);
        let city = found(w, B, 22);
        w.set_improvement(plot(4), c6_core::ImprovementKind::Farm);
        let (id, scout) = camp(w, 8, 7);
        w.set_tribe_report(
            id,
            Some(ScoutReport {
                owner: B,
                city,
                plot: plot(22),
                difficulty: Difficulty::Prince,
            }),
        );
        (id, scout)
    });
    sim.execute(C, Command::Raid(RaidOrder::DeliverScoutReport { scout }))
        .unwrap();
    sim = resume(sim.snapshot());
    sim.execute(
        C,
        Command::Movement(MovementOrder::MoveUnit {
            unit: scout,
            to: plot(6),
        }),
    )
    .unwrap();
    let t = &sim.state().tribes()[id.index()];
    assert!(t.report.is_none());
    assert_eq!(t.delivered.len(), 1);
    assert!(sim.state().raid_allowed_turn(A) > sim.state().turn());
}

#[test]
fn threatened_reporter_waits_at_damage_threshold_even_with_no_movement() {
    for hp in [75, 76] {
        let (sim, scout) = scenario(PLAYERS, |w| {
            w.set_active_player(C);
            let city = found(w, A, 3);
            found(w, B, 22);
            let (id, scout) = camp(w, 8, 7);
            w.set_tribe_report(
                id,
                Some(ScoutReport {
                    owner: A,
                    city,
                    plot: plot(3),
                    difficulty: Difficulty::Prince,
                }),
            );
            w.set_unit_hp(scout, hp);
            w.set_unit_movement(scout, MovementPoints::ZERO);
            spawn(w, A, UnitKind::Warrior, 6);
            scout
        });
        let report = Command::Raid(RaidOrder::DeliverScoutReport { scout });
        assert_eq!(sim.validate(C, &report).is_ok(), hp > 75);
        assert_eq!(choose(&sim, &mut NpcDriver::new()) == report, hp > 75);
    }
}

#[test]
fn designated_enemy_only_applies_to_assault_even_with_objective_in_fog() {
    for assault in [false, true] {
        let (sim, unit) = scenario(PLAYERS, |w| {
            w.set_active_player(C);
            let city = found(w, A, 3);
            found(w, B, 22);
            let (id, _) = camp(w, 15, 16);
            let unit = spawn(w, C, UnitKind::Archer, 9);
            spawn(w, B, UnitKind::Warrior, 11);
            w.set_unit_tribe(unit, Some(id));
            w.launch_tribe_expedition(
                id,
                ScoutReport {
                    owner: A,
                    city,
                    plot: plot(3),
                    difficulty: Difficulty::Prince,
                },
                assault,
                vec![unit],
                ExpeditionProgress::AtTarget { since: 1 },
            );
            unit
        });
        assert!(
            !PlayerView::from_simulator(&sim, C)
                .unwrap()
                .is_visible(plot(3))
        );
        let attack = Command::Combat(CombatOrder::Attack {
            attacker: unit,
            mode: AttackMode::Ranged,
            plot: plot(11),
        });
        assert!(sim.validate(C, &attack).is_ok());
        let chosen = choose(&sim, &mut NpcDriver::new());
        assert_eq!(chosen == attack, !assault, "{chosen:?}");
    }
}
