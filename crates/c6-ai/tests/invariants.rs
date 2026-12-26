//! Workspace-wide determinism, snapshot-resume, runtime-oracle, atomic-rejection,
//! and fog-of-war contract tests.

use c6_ai::{HeuristicPolicy, MatchRunner, MatchSnapshot, Policy};
use c6_core::PlayerId;
use c6_sim::{Command, MapProfile, MatchConfig, Simulator};
use c6_view::PlayerView;

fn make_runner(seed: u64, verify_runtime: bool) -> MatchRunner {
    let cfg = MatchConfig {
        seed,
        map_seed: seed,
        profile: MapProfile::DuelPangaea,
        major_players: 2,
        city_states: 2,
        barbarians: true,
        tribal_villages: true,
        turn_limit: 100,
    };
    let sim = Simulator::new_stock(cfg).with_runtime_verification(verify_runtime);
    let policies: Vec<Box<dyn Policy>> = vec![
        Box::new(HeuristicPolicy::new()),
        Box::new(HeuristicPolicy::new()),
    ];
    MatchRunner::new(sim, policies)
}

#[test]
fn self_play_is_bit_deterministic_and_runtime_oracle_holds() {
    let mut a = make_runner(77, true);
    let mut b = make_runner(77, false);

    let sa = a.run_until(35).unwrap();
    let sb = b.run_until(35).unwrap();

    assert!(sa.turns_completed >= 30);
    assert_eq!(sa.commands_executed, sb.commands_executed);
    assert_eq!(a.sim.state(), b.sim.state());
    assert_eq!(a.npc_driver.state(), b.npc_driver.state());
}

#[test]
fn mid_match_json_snapshot_resume_matches_uninterrupted_run() {
    let mut continuous = make_runner(123, false);
    continuous.run_until(30).unwrap();

    // Run first half, serialize snapshot to JSON, reconstruct from scratch, run second half.
    let mut split = make_runner(123, false);
    split.run_until(15).unwrap();
    let json = serde_json::to_string(&split.snapshot()).unwrap();
    let restored: MatchSnapshot = serde_json::from_str(&json).unwrap();

    let mut resumed = MatchRunner::from_snapshot(
        restored,
        vec![
            Box::new(HeuristicPolicy::new()),
            Box::new(HeuristicPolicy::new()),
        ],
        true,
    );
    resumed.run_until(30).unwrap();

    assert_eq!(resumed.sim.state(), continuous.sim.state());
    assert_eq!(resumed.npc_driver.state(), continuous.npc_driver.state());
}

#[test]
fn rejected_command_mutates_zero_state_and_fog_redacts_unseen_enemies() {
    let mut sim = Simulator::new_stock(MatchConfig {
        seed: 5,
        map_seed: 5,
        profile: MapProfile::DuelPangaea,
        major_players: 2,
        city_states: 1,
        barbarians: true,
        tribal_villages: true,
        turn_limit: 50,
    });

    let p0 = PlayerId::new(0);
    let p1 = PlayerId::new(1);
    let before = sim.snapshot();

    // Wrong actor command must be rejected with zero mutation.
    assert!(sim.execute(p1, Command::EndTurn).is_err());
    assert_eq!(sim.state(), &before);

    // Invalid declare war before meeting must be rejected with zero mutation.
    assert!(sim.execute(p0, Command::DeclareWar { target: p1 }).is_err());
    assert_eq!(sim.state(), &before);

    // Fog of war: Player 0 must not see foreign units on non-visible plots.
    let view = PlayerView::from_simulator(&sim, p0).unwrap();
    for u in view.visible_foreign_units() {
        assert!(view.is_visible(u.plot));
    }
}
