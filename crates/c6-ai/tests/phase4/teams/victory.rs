use super::*;
use c6_state::{Phase, VictoryOptions};

fn restore(sim: &Simulator) -> Simulator {
    let bytes = bincode::serialize(sim.state()).unwrap();
    Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap()).with_runtime_verification(true)
}

#[test]
fn score_after_last_complete_round_and_time_defeat_without_score() {
    for score in [true, false] {
        let (mut sim, troops) = scenario(&[MAJOR; 2], |w| {
            w.set_victory_options(VictoryOptions {
                score,
                ..Default::default()
            });
            w.set_turn(200);
            w.set_active_player(B);
            let units = [
                spawn(w, A, stock_rules().1.settler, 3),
                spawn(w, B, stock_rules().1.settler, 15),
            ];
            w.player_mut(B)
                .unwrap()
                .insert_tech(stock_rules().1.archery);
            units
        });
        assert!(lifecycle::evaluate_victory(sim.state()).is_none());
        let events = sim.execute(B, Command::EndTurn).unwrap().events;
        let s = sim.state();
        assert_eq!(s.turn(), 201);
        assert_eq!(s.phase(), Phase::Finished);
        if score {
            let won = s.victory().unwrap();
            assert_eq!(
                (won.winner, won.turn, won.kind),
                (B, 201, VictoryKind::Score)
            );
            assert!(s.can_extend_game(A));
        } else {
            assert!(events.contains(&GameEvent::TimeDefeat { turn: 201 }));
            assert!(s.victory().is_none() && s.winning_team().is_none());
            for unit in troops {
                assert!(s.units().get(unit).is_none());
            }
            assert!(s.players().iter().all(|(_, p)| !p.alive));
            assert_eq!(
                sim.validate(A, &Command::OneMoreTurn),
                Err(CommandError::GameFinished)
            );
            let mut runner = c6_ai::stock_heuristic_runner(restore(&sim));
            let result = runner.run_until(250).unwrap();
            assert!(result.victory.is_none());
            assert_eq!(result.commands_executed, 0);
        }
    }
}

#[test]
fn disabled_conquest_uses_last_team_but_conquest_tracks_capitals_held_by_minors() {
    let (sim, ()) = scenario(&[MAJOR, MAJOR, PlayerKind::CityState], |w| {
        found(w, A, 3);
        let b = found(w, B, 14);
        found(w, C, 21);
        w.transfer_city(b, C);
        w.player_mut(B).unwrap().set_alive(false);
    });
    assert!(lifecycle::evaluate_victory(sim.state()).is_none());
    let mut state = sim.snapshot();
    state
        .world_mut(&mut DeltaLog::new())
        .set_victory_options(VictoryOptions {
            domination: false,
            ..Default::default()
        });
    let win = lifecycle::evaluate_victory(&state).unwrap();
    assert_eq!((win.kind, win.winner), (VictoryKind::LastStanding, A));
    assert!(
        team_result(|w, [_, b, _]| {
            w.set_victory_options(VictoryOptions {
                domination: false,
                ..Default::default()
            });
            found(w, B, 14);
            w.transfer_city(b, C);
        })
        .is_none()
    );
}

#[test]
fn first_settler_loss_and_last_city_loss_use_distinct_peak_conditions() {
    let (sim, (city, spare, first)) = scenario(&[MAJOR; 3], |w| {
        found(w, A, 3);
        let city = found(w, B, 10);
        let spare = spawn(w, B, stock_rules().1.settler, 11);
        let first = spawn(w, C, stock_rules().1.settler, 18);
        (city, spare, first)
    });
    let mut s = restore(&sim).snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.transfer_city(city, A);
    w.remove_unit(first);
    assert_eq!(
        lifecycle::reconcile_defeats(stock_rules().0, &mut w),
        vec![B, C]
    );
    assert!(s.units().get(spare).is_none());
}

#[test]
fn diplomatic_points_wait_for_team_start_then_extended_play_keeps_result() {
    for allow in [true, false] {
        let opts = VictoryOptions {
            allow_extended_play: allow,
            ..Default::default()
        };
        let (mut sim, ()) = scenario(&[MAJOR; 3], |w| {
            w.initialize_teams(&TEAMS).unwrap();
            w.set_victory_options(opts);
            for (p, x) in [(A, 3), (B, 11), (C, 20)] {
                spawn(w, p, stock_rules().1.settler, x);
            }
            w.player_mut(A).unwrap().set_diplomatic_victory_points(20);
        });
        sim.execute(A, Command::EndTurn).unwrap();
        assert!(sim.state().victory().is_none());
        let events = sim.execute(B, Command::EndTurn).unwrap().events;
        assert_eq!(sim.state().active_player(), C);
        let result = sim.state().victory().unwrap();
        assert_eq!((result.winner, result.kind), (A, VictoryKind::Diplomacy));
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, GameEvent::VictoryAchieved { .. }))
                .count(),
            1
        );
        let mut sim = restore(&sim);
        let view = PlayerView::from_simulator(&sim, B).unwrap();
        assert_eq!(view.victory_options(), opts);
        assert_eq!(view.can_extend_game(), allow);
        assert_eq!(view.victory(), Some(result));
        assert!(sim.execute(C, Command::EndTurn).is_err());
        if allow {
            sim.execute(B, Command::OneMoreTurn).unwrap();
            assert!(sim.execute(B, Command::OneMoreTurn).is_err());
            let mut sim = restore(&sim);
            let report = sim.execute(C, Command::EndTurn).unwrap();
            assert_eq!(sim.state().phase(), Phase::Decisions);
            assert_eq!(sim.state().victory(), Some(result));
            assert!(
                !report
                    .events
                    .iter()
                    .any(|e| matches!(e, GameEvent::VictoryAchieved { .. }))
            );
        } else {
            assert_eq!(
                sim.execute(C, Command::OneMoreTurn),
                Err(CommandError::GameFinished)
            );
        }
    }
}

#[test]
fn team_religions_can_split_opponents_without_disabling_faith_mechanics() {
    let d = PlayerId::new(3);
    let ids = stock_rules().1;
    for enabled in [true, false] {
        let (sim, ()) = scenario(&[MAJOR; 4], |w| {
            w.initialize_teams(&[RED, BLUE, RED, BLUE]).unwrap();
            w.set_victory_options(VictoryOptions {
                religion: enabled,
                ..Default::default()
            });
            for (founder, rival, x) in [(A, B, 2), (C, d, 14)] {
                let holy = found(w, founder, x);
                let other = found(w, rival, x + 5);
                let faith = w.insert_religion(c6_state::Religion {
                    id: ReligionId::NONE,
                    founder,
                    holy_city: holy,
                    founder_belief: ids.belief_tithe,
                    follower_belief: ids.belief_work_ethic,
                    worship: None,
                    enhancer: None,
                });
                w.edit_city(other, |c| c.add_religion_pressure(faith, 2000));
                assert_eq!(
                    w.state().cities().get(other).unwrap().majority_religion(),
                    Some(faith)
                );
            }
        });
        assert_eq!(
            lifecycle::evaluate_victory(sim.state()).map(|v| (v.winner, v.kind)),
            enabled.then_some((A, VictoryKind::Religion))
        );
    }
}

#[test]
fn disabled_culture_and_science_leave_progress_intact_and_unlimited_turns_never_score() {
    let opts = VictoryOptions {
        culture: false,
        science: false,
        ..Default::default()
    };
    let cfg = MatchConfig {
        turn_limit: 0,
        ..Default::default()
    };
    let sim = Simulator::new_stock_with_victories(cfg, opts);
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    w.set_turn(2000);
    w.set_met(A, B);
    let mut p = w.player_mut(A).unwrap();
    p.space_mut().space_stage = 4;
    p.space_mut().expedition_distance = c6_rules::SpaceProject::DISTANCE;
    p.tourism_mut().from.resize(2, Default::default());
    p.tourism_mut().from[B.index()].visitors = 2;
    assert!(!state.reached_turn_limit());
    assert!(lifecycle::evaluate_victory(&state).is_none());
    assert_eq!(progression::culture::visiting_tourists(&state, A), 2);
    for (science, culture, kind) in [
        (true, false, VictoryKind::Science),
        (false, true, VictoryKind::Culture),
    ] {
        state
            .world_mut(&mut log)
            .set_victory_options(VictoryOptions {
                science,
                culture,
                ..opts
            });
        assert_eq!(lifecycle::evaluate_victory(&state).unwrap().kind, kind);
    }
}

#[test]
fn culture_waits_for_a_major_activation_and_never_pools_teammates() {
    let d = PlayerId::new(3);
    let (sim, ()) = scenario(&[MAJOR, MAJOR, MAJOR, PlayerKind::CityState], |w| {
        w.initialize_teams(&TEAMS).unwrap();
        w.set_active_player(C);
        w.set_met(B, A);
        w.set_met(B, C);
        found(w, d, 12);
        for (id, x) in [(A, 2), (B, 7), (C, 20)] {
            spawn(w, id, stock_rules().1.settler, x);
        }
        w.player_mut(B).unwrap().set_lifetime_culture(20_000);
        for id in [A, C] {
            let mut player = w.player_mut(id).unwrap();
            player.tourism_mut().from.resize(4, Default::default());
            player.tourism_mut().from[B.index()].visitors = 2;
        }
    });
    assert!(lifecycle::evaluate_victory(sim.state()).is_none());
    let mut s = sim.snapshot();
    s.world_mut(&mut DeltaLog::new())
        .player_mut(C)
        .unwrap()
        .tourism_mut()
        .from[B.index()]
    .visitors = 3;
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    sim.execute(C, Command::EndTurn).unwrap();
    assert_eq!(sim.state().active_player(), d);
    assert!(sim.state().victory().is_none());
    sim.execute(d, Command::EndTurn).unwrap();
    let result = sim.state().victory().unwrap();
    assert_eq!(
        (result.turn, result.winner, result.kind),
        (2, A, VictoryKind::Culture)
    );
}
