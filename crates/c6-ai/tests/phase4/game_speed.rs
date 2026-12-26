use super::*;
use c6_rules::{Era, GameSpeed};
use c6_sim::MatchConfig;

#[test]
fn speed_scaling_overrides_calendar_and_fixed_point_boundaries() {
    for (speed, cost, limit, half, slight, durations, first, last) in [
        (
            GameSpeed::Online,
            50,
            250,
            66,
            80,
            [5, 8, 10, 19, 20, 40],
            960,
            12,
        ),
        (
            GameSpeed::Quick,
            67,
            330,
            87,
            90,
            [5, 9, 12, 24, 25, 50],
            720,
            12,
        ),
        (
            GameSpeed::Standard,
            100,
            500,
            100,
            100,
            [5, 10, 15, 29, 30, 60],
            480,
            6,
        ),
        (
            GameSpeed::Epic,
            150,
            750,
            125,
            110,
            [10, 15, 20, 39, 40, 80],
            300,
            6,
        ),
        (
            GameSpeed::Marathon,
            300,
            1500,
            200,
            120,
            [15, 25, 30, 59, 60, 120],
            180,
            1,
        ),
    ] {
        assert_eq!(speed.cost_multiplier(), cost);
        assert_eq!(speed.turn_limit(), limit);
        assert_eq!(speed.elapsed_months(1), first);
        assert_eq!(
            speed.elapsed_months(limit + 1) - speed.elapsed_months(limit),
            last
        );
        assert_eq!(speed.half(100), half);
        assert_eq!(speed.slight(100), slight);
        assert_eq!([5, 10, 15, 29, 30, 60].map(|n| speed.half(n)), durations);
        assert_eq!(speed.adjust(37), 37 * cost / 100);
        assert_eq!(speed.adjust_q8(37 * 256 + 3), (37 * 256 + 3) * cost / 100);
        assert_eq!(speed.inverse(37), 3700 / cost);
        assert_eq!(speed.inverse_q8(37 * 256 + 3), (37 * 256 + 3) * 100 / cost);
    }
    assert_eq!(GameSpeed::Quick.adjust(-1), -1);
    assert_eq!(GameSpeed::Online.adjust_q8(-3), -1);
    assert_eq!(GameSpeed::Marathon.adjust_q8(i32::MAX), i32::MAX);
}

#[test]
fn setup_preserves_explicit_turn_limit_and_stock_is_opt_in() {
    let cfg = MatchConfig {
        turn_limit: 97,
        ..Default::default()
    };
    assert_eq!(
        Simulator::new_stock(cfg).state().game_speed(),
        GameSpeed::Standard
    );
    let quick = Simulator::new_stock_at_speed(cfg, GameSpeed::Quick);
    assert_eq!(quick.state().turn_limit(), 97);
    let speed = GameSpeed::Online;
    let sim = Simulator::new_stock_at_speed(cfg.with_stock_turn_limit(speed), speed);
    assert_eq!(sim.state().turn_limit(), 250);
    let restored = Simulator::from_snapshot(
        bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap(),
    );
    assert_eq!(
        PlayerView::from_simulator(&restored, A)
            .unwrap()
            .game_speed(),
        speed
    );
    assert_eq!(restored.state(), sim.state());
}

#[test]
fn durations_scale_fully_scores_scale_slightly_and_countdown_always_lasts_ten_turns() {
    for (speed, earliest, latest, thresholds) in [
        (GameSpeed::Online, 20, 30, (8, 19)),
        (GameSpeed::Quick, 26, 40, (9, 22)),
        (GameSpeed::Standard, 40, 60, (11, 25)),
        (GameSpeed::Epic, 60, 90, (12, 27)),
        (GameSpeed::Marathon, 120, 180, (13, 30)),
    ] {
        for (duration, advanced) in [(earliest, true), (latest, false)] {
            let (mut sim, ()) = scenario_at_speed(&[PlayerKind::Major; 2], speed, |w| {
                spawn(w, A, stock_rules().1.settler, 2);
                spawn(w, B, stock_rules().1.settler, 19);
                if advanced {
                    w.player_mut(A).unwrap().set_era(Era::Classical);
                }
                w.set_turn(duration - 11);
            });
            assert_eq!(
                PlayerView::from_simulator(&sim, A)
                    .unwrap()
                    .era_thresholds(),
                thresholds
            );
            for expected in [None, Some(duration + 1)] {
                for actor in [A, B] {
                    sim.execute(actor, Command::EndTurn).unwrap();
                }
                assert_eq!(sim.state().era_transition_turn(), expected);
            }
        }
    }
}

#[test]
fn policy_unlock_uses_separate_speed_rows_and_charges_only_a_valid_change() {
    let i = stock_rules().1;
    for (speed, expected) in GameSpeed::ALL.into_iter().zip([40, 60, 85, 130, 260]) {
        let (mut sim, ()) = scenario_at_speed(&[PlayerKind::Major; 2], speed, |w| {
            found(w, A, 3);
            found(w, B, 19);
            w.set_turn(4);
            let mut p = w.player_mut(A).unwrap();
            p.insert_civic(i.c_code_of_laws);
            p.set_last_policy_change(Some(1));
            *p.active_policies_mut() = vec![i.discipline, i.urban_planning];
            p.set_gold(expected * 100 - 1);
        });
        let cost = |sim: &Simulator| {
            PlayerView::from_simulator(sim, A)
                .unwrap()
                .policy_unlock_cost()
        };
        assert_eq!(cost(&sim), expected * 100);
        let change = Command::Progression(ProgressionOrder::SetPolicies {
            policies: vec![i.discipline],
        });
        let mut state = sim.snapshot();
        assert!(sim.execute(A, change.clone()).is_err());
        assert_eq!(sim.state(), &state);
        state
            .world_mut(&mut DeltaLog::new())
            .player_mut(A)
            .unwrap()
            .set_gold(expected * 100);
        let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
        sim.execute(A, change).unwrap();
        let p = sim.state().players().get(A).unwrap();
        assert_eq!(p.gold, 0);
        assert_eq!(p.last_policy_change, Some(4));
        assert_eq!(cost(&sim), 0);
        sim.execute(
            A,
            Command::Progression(ProgressionOrder::SetPolicies {
                policies: vec![i.discipline, i.urban_planning],
            }),
        )
        .unwrap();
        assert_eq!(cost(&sim), 0);
    }
}
