//! Verify the same orders from the live campaign and a binary checkpoint.
//! Read the expected turn from the triggering action or activation, never
//! from the published victory or a particular run's calendar date.
use c6_core::PlayerId;
use c6_sim::state::{Phase, Victory, VictoryKind};
use c6_sim::{CommandReport, Decision, GameEvent, Simulator};

pub fn replay(sim: &mut Simulator, decision: impl Into<Decision>) -> CommandReport {
    let actor = sim.state().active_player();
    let decision = decision.into();
    assert!(sim.state().victory().is_none());
    let bytes = bincode::serialize(sim.state()).unwrap();
    let mut resumed = Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap())
        .with_runtime_verification(true);
    let report = sim.execute_decision(actor, decision.clone()).unwrap();
    assert_eq!(resumed.execute_decision(actor, decision).unwrap(), report);
    assert_eq!(sim.state().rng(), resumed.state().rng());
    assert!(sim.state() == resumed.state());
    report
}

pub fn check(
    sim: &Simulator,
    events: &[GameEvent],
    winner: PlayerId,
    kind: VictoryKind,
    turn: u32,
    activation: Option<PlayerId>,
) {
    let state = sim.state();
    assert_eq!(state.phase(), Phase::Finished);
    assert_eq!(state.turn(), turn);
    assert_eq!(state.victory(), Some(Victory { winner, kind, turn }));
    assert!(state.pending_victory().is_none());
    assert_eq!(state.active_player(), activation.unwrap_or(winner));
    let boundary: Vec<_> = events
        .iter()
        .filter(|event| {
            matches!(
                event,
                GameEvent::TurnStarted { .. } | GameEvent::VictoryAchieved { .. }
            )
        })
        .cloned()
        .collect();
    let mut expected = vec![];
    if let Some(player) = activation {
        expected.push(GameEvent::TurnStarted { turn, player });
    }
    expected.push(GameEvent::VictoryAchieved { winner, kind, turn });
    assert_eq!(boundary, expected);
}
