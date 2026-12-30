//! The README duel must reach a real result, including after a save and reload.
use c6_ai::{HeuristicPolicy, MatchRunner, stock_heuristic_runner};
use c6_rules::{CityState, Leader, SpaceProject};
use c6_sim::state::{Phase, PlayerKind, VictoryKind};
use c6_sim::{MatchConfig, Simulator, lifecycle, progression};
use std::cmp::Reverse;

const LEADERS: [Leader; 2] = [Leader::Trajan, Leader::QinShiHuang];

fn start() -> MatchRunner {
    stock_heuristic_runner(
        Simulator::new_stock_with_setup(
            MatchConfig::default(),
            c6_sim::StockSetup {
                leaders: &LEADERS,
                ..Default::default()
            },
        )
        .unwrap(),
    )
}

fn check_result(sim: &Simulator) {
    let state = sim.state();
    assert_eq!(state.phase(), Phase::Finished);
    assert!(state.pending_capture().is_none());
    let result = state.victory().expect("stock scoring guarantees a winner");
    let winner = state.players().get(result.winner).unwrap();
    assert!(winner.alive && LEADERS.contains(&winner.leader.unwrap()));
    assert_eq!(result.turn, state.turn());
    assert!(result.turn <= state.turn_limit() + 1);

    // evaluate_victory returns the cached result on a finished game.
    // Check the underlying condition for whichever track won this duel.
    let majors = state
        .players()
        .iter()
        .filter(|(_, p)| p.kind == PlayerKind::Major);
    match result.kind {
        VictoryKind::Diplomacy => assert!(winner.diplomatic_victory_points >= 20),
        VictoryKind::Score => {
            assert_eq!(result.turn, state.turn_limit() + 1);
            let (best, _) = majors
                .filter(|(_, p)| p.alive)
                .max_by_key(|(id, p)| {
                    (
                        lifecycle::victory_score(sim.rules(), state, *id),
                        Reverse(p.team),
                    )
                })
                .unwrap();
            assert_eq!(result.winner, best);
        }
        VictoryKind::Science => {
            assert!(winner.space.space_stage >= 4);
            assert!(winner.space.expedition_distance >= SpaceProject::distance(state.game_speed()));
        }
        VictoryKind::Religion => assert_eq!(
            progression::religion::evaluate_religious_victory(state),
            Some(result)
        ),
        VictoryKind::Culture => assert_eq!(
            progression::culture::evaluate_culture_victory(state),
            Some(result)
        ),
        VictoryKind::Domination => {
            for (_, p) in majors {
                if let Some(city) = state.cities().get(p.original_capital) {
                    assert_eq!(city.owner, result.winner);
                }
            }
        }
        VictoryKind::LastStanding => panic!("stock domination is enabled"),
    }
}

#[test]
fn default_duel_replays_through_victory_across_a_binary_checkpoint() {
    let mut direct = start();
    let state = direct.sim.state();
    assert_eq!(state.turn(), 1);
    let players = state.players();
    assert!(players.iter().filter_map(|(_, p)| p.leader).eq(LEADERS));
    assert!(
        players
            .iter()
            .filter_map(|(_, p)| p.city_state)
            .eq([CityState::Ayutthaya, CityState::Zanzibar])
    );
    let limit = state.turn_limit();
    let mut expected = Vec::new();
    let full = direct
        .run_until_observed(limit, |actor, _, command, forced| {
            expected.push((actor, command.clone()));
            assert!(
                !forced,
                "{actor:?} hit the activation limit at order {}",
                expected.len()
            );
        })
        .unwrap_or_else(|err| {
            panic!(
                "Turn {}, {:?}: {err:?}",
                direct.sim.state().turn(),
                expected.last()
            )
        });
    assert_eq!(full.commands_executed, expected.len() as u64);
    check_result(&direct.sim);

    // Replay one round at a time for precise diagnostics. Between rounds,
    // fresh major policies have no unfinished moves.
    let mut replay = start();
    let mut orders = expected.iter();
    for turn in 1..=limit {
        assert_eq!(replay.sim.state().turn(), turn);
        let stats = replay
            .run_until_observed(turn, |actor, _, command, forced| {
                assert!(!forced, "Turn {turn}, {actor:?} hit the activation limit");
                assert_eq!(
                    orders.next(),
                    Some(&(actor, command.clone())),
                    "Turn {turn}, {actor:?}"
                );
            })
            .unwrap_or_else(|err| {
                panic!(
                    "Turn {turn}, {:?}: {err:?}",
                    replay.sim.state().active_player()
                )
            });
        if turn == full.turns_completed / 2 {
            assert!(stats.victory.is_none());
            let snapshot = replay.snapshot();
            let bytes = bincode::serialize(&snapshot).unwrap();
            replay = MatchRunner::from_snapshot(
                bincode::deserialize(&bytes).unwrap(),
                vec![
                    Box::new(HeuristicPolicy::new()),
                    Box::new(HeuristicPolicy::new()),
                ],
                false,
            );
            assert!(
                replay.snapshot() == snapshot,
                "checkpoint changed after round {turn}"
            );
        }
        if stats.victory.is_some() {
            break;
        }
    }
    let state = replay.sim.state();
    assert_eq!(
        orders.next(),
        None,
        "Turn {}, {:?}",
        state.turn(),
        state.active_player()
    );
    assert_eq!(full.victory, state.victory());
    assert!(
        direct.snapshot() == replay.snapshot(),
        "Turn {}, {:?} final snapshots differ",
        state.turn(),
        state.active_player()
    );
}
