use super::*;
use c6_sim::state::{Phase, VictoryOptions};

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
        .world_mut(&mut c6_sim::SimRuntime::setup())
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
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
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
                let faith = w.insert_religion(c6_sim::state::Religion {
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
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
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
            .world_mut(&mut context)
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
    s.world_mut(&mut c6_sim::SimRuntime::setup())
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

fn hand_visitors(w: &mut WorldMut<'_>, host: PlayerId, source: PlayerId, visitors: i32) {
    w.set_met(host, source);
    let n = w.state().players().slot_count();
    let mut player = w.player_mut(host).unwrap();
    player.tourism_mut().from.resize(n, Default::default());
    player.tourism_mut().from[source.index()].visitors = visitors;
}

#[test]
fn turn_start_follows_team_then_row_order_even_when_a_team_returns() {
    for (revive, teammate, host, expected) in [
        (false, false, B, (A, VictoryKind::Diplomacy)),
        (true, false, B, (B, VictoryKind::Culture)),
        (true, true, B, (A, VictoryKind::Diplomacy)),
        (false, false, A, (A, VictoryKind::Culture)),
    ] {
        let (sim, ()) = scenario(&[MAJOR; 3], |w| {
            if teammate {
                w.initialize_teams(&TEAMS).unwrap();
            }
            let a = found(w, A, 2);
            found(w, B, 10);
            spawn(w, C, stock_rules().1.settler, 18);
            w.set_active_player(C);
            if revive {
                w.transfer_city(a, B);
                assert_eq!(lifecycle::reconcile_defeats(stock_rules().0, w), [A]);
                w.transfer_city(a, A);
            }
            w.player_mut(A).unwrap().set_diplomatic_victory_points(20);
            hand_visitors(w, host, if host == A { B } else { A }, 1);
        });
        for mut live in [restore(&sim), sim] {
            let report = live.execute(C, Command::EndTurn).unwrap();
            let result = live.state().victory().unwrap();
            assert_eq!(
                (result.winner, result.kind),
                expected,
                "revived {revive}, teammate {teammate}"
            );
            assert_eq!(
                report
                    .events
                    .iter()
                    .filter(|e| matches!(e, GameEvent::VictoryAchieved { .. }))
                    .count(),
                1
            );
        }
    }
}

#[test]
fn removing_the_last_blocker_can_win_before_the_next_activation() {
    let (mut sim, ()) = scenario(&[MAJOR; 3], |w| {
        for id in [A, B] {
            spawn(w, id, stock_rules().1.settler, 2 + id.raw() * 8);
        }
        let unit = spawn(w, C, stock_rules().1.settler, 18);
        w.player_mut(C).unwrap().set_lifetime_culture(30_000);
        hand_visitors(w, A, B, 1);
        w.remove_unit(unit);
    });
    let events = sim.execute(A, Command::EndTurn).unwrap().events;
    assert!(events.contains(&GameEvent::PlayerEliminated { player: C }));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, GameEvent::TurnStarted { .. }))
    );
    assert_eq!(sim.state().victory().unwrap().kind, VictoryKind::Culture);
}

fn faith(w: &mut WorldMut<'_>, founder: PlayerId, holy_city: CityId) -> ReligionId {
    let ids = stock_rules().1;
    w.insert_religion(c6_sim::state::Religion {
        id: ReligionId::NONE,
        founder,
        holy_city,
        founder_belief: ids.belief_tithe,
        follower_belief: ids.belief_work_ethic,
        worship: None,
        enhancer: None,
    })
}

#[test]
fn a_passive_conversion_precedes_expedition_arrival_in_the_same_activation() {
    for religion in [true, false] {
        let (mut sim, ()) = scenario(&[PlayerKind::CityState, MAJOR, MAJOR], |w| {
            w.set_victory_options(VictoryOptions {
                religion,
                ..Default::default()
            });
            found(w, A, 20);
            let holy = found(w, B, 3);
            let target = found(w, C, 9);
            let f = faith(w, B, holy);
            w.edit_city(target, |c| c.add_religion_pressure(f, 46));
            w.edit_city(holy, |c| c.orbital_speed = 1);
            let mut actor = w.player_mut(B).unwrap();
            actor.space_mut().space_stage = 4;
            actor.space_mut().expedition_distance = 49;
        });
        let events = sim.execute(A, Command::EndTurn).unwrap().events;
        let victory = sim.state().victory().unwrap();
        assert_eq!(
            victory.kind,
            if religion {
                VictoryKind::Religion
            } else {
                VictoryKind::Science
            }
        );
        let won = events
            .iter()
            .position(|e| matches!(e, GameEvent::VictoryAchieved { .. }))
            .unwrap();
        let advanced = events
            .iter()
            .position(|e| matches!(e, GameEvent::ExpeditionAdvanced { .. }))
            .unwrap();
        assert_eq!(won < advanced, religion);
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, GameEvent::VictoryAchieved { .. }))
                .count(),
            1
        );
    }
}

#[test]
fn pending_capture_preserves_earlier_religious_claim_through_save_and_competing_capital_win() {
    let (mut sim, (a, b, unit, f)) = scenario(&[MAJOR; 2], |w| {
        let a = found(w, A, 2);
        let b = found(w, B, 8);
        found(w, B, 16);
        let f = faith(w, B, b);
        w.edit_city(a, |c| c.add_religion_pressure(f, 46));
        w.edit_city(b, |c| c.hp = 1);
        w.set_war(A, B, true);
        (a, b, spawn(w, A, stock_rules().1.warrior, 7), f)
    });
    // Deliver the conversion before OnCityBuilt claims the last capital.
    let mut s = sim.snapshot();
    progression::religion::settle_passive_pressure(
        &mut s.world_mut(&mut c6_sim::SimRuntime::setup()),
        B,
    );
    sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    attack(&mut sim, unit, 8);
    let s = sim.snapshot();
    assert_eq!(s.pending_capture().unwrap().city, b);
    assert_eq!(s.cities().get(a).unwrap().majority_religion(), Some(f));
    let claim = s.pending_victory().unwrap();
    assert_eq!((claim.winner, claim.kind), (B, VictoryKind::Religion));
    assert!(s.victory().is_none() && lifecycle::evaluate_victory(&s).is_none());
    let sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    for mut live in [restore(&sim), sim] {
        live.execute(
            A,
            Command::City(CityOrder::ResolveCapture {
                city: b,
                disposition: Choice::Keep,
            }),
        )
        .unwrap();
        assert_eq!(live.state().victory(), Some(claim));
        assert_eq!(live.state().pending_victory(), None);
    }
}
