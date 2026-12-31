//! Throughput benchmark for c6-engine:
//! measures self-play turns/sec, commands/sec, GameState::clone latency,
//! across Duel Pangaea and Standard Continents.
//! Add `--features command-census` to print per-player diagnostics after each game.

use c6_ai::stock_heuristic_runner;
use c6_sim::{MapProfile, MatchConfig, Simulator};
use std::time::Instant;

#[cfg(feature = "command-census")]
#[derive(Clone, Default)]
struct Census {
    kind: Option<c6_sim::state::PlayerKind>,
    commands: u64,
    assignments: u64,
    cap_hits: u64,
}

fn bench_profile(name: &str, cfg: MatchConfig, turns: u32) {
    let t0 = Instant::now();
    let sim = Simulator::new_stock(cfg).unwrap();
    let gen_ms = t0.elapsed().as_secs_f64() * 1000.0;

    let mut runner = stock_heuristic_runner(sim);
    #[cfg(feature = "command-census")]
    let mut counts = Vec::<Census>::new();
    let t_run = Instant::now();
    #[cfg(feature = "command-census")]
    let stats = offline::drive(&mut runner, turns, |actor, kind, decision, forced| {
        let cmd = decision.command();
        use c6_sim::{Command, ProgressionOrder};
        // Record the seat while active. Free Cities can appear mid-game.
        if actor.index() >= counts.len() {
            counts.resize(actor.index() + 1, Census::default());
        }
        let seat = &mut counts[actor.index()];
        seat.kind = Some(kind);
        seat.commands += 1;
        seat.assignments += u64::from(matches!(
            cmd,
            Command::Progression(ProgressionOrder::AssignGovernor { .. })
        ));
        seat.cap_hits += u64::from(forced);
    })
    .expect("match ran cleanly");
    #[cfg(not(feature = "command-census"))]
    let stats = runner.run_until(turns).expect("match ran cleanly");
    let run_s = t_run.elapsed().as_secs_f64();

    // Benchmark 1,000 pure GameState clones (MCTS / rollout branching throughput).
    let snap = runner.sim.snapshot();
    let t_clone = Instant::now();
    let mut acc = 0usize;
    for _ in 0..1_000 {
        let c = snap.clone();
        acc ^= c.units().len();
    }
    let clone_us = (t_clone.elapsed().as_secs_f64() * 1_000_000.0) / 1_000.0;
    std::hint::black_box(acc);

    let json_bytes = serde_json::to_vec(&snap).unwrap().len();

    println!(
        "[{name}] mapgen={gen_ms:.2}ms | turns={} cmds={} in {:.3}s ({:.0} turns/s, {:.0} cmds/s) | clone={clone_us:.1}µs | snap={}KB | victory={:?}",
        stats.turns_completed,
        stats.commands_executed,
        run_s,
        stats.turns_completed as f64 / run_s.max(1e-9),
        stats.commands_executed as f64 / run_s.max(1e-9),
        json_bytes / 1024,
        stats.victory
    );
    #[cfg(feature = "command-census")]
    {
        assert_eq!(
            counts.iter().map(|c| c.commands).sum::<u64>(),
            stats.commands_executed
        );
        for (id, seat) in counts.iter().enumerate() {
            let Some(kind) = seat.kind else { continue };
            println!(
                "  player={} kind={:?} cmds={} governor_assignments={} cap_hits={}",
                id, kind, seat.commands, seat.assignments, seat.cap_hits
            );
        }
    }
}

fn main() {
    bench_profile(
        "Duel Pangaea (2M+2CS+Barbs, fast)",
        MatchConfig {
            profile: MapProfile::DuelPangaea,
            tribal_villages: true,
            game: c6_sim::GameSettings {
                turn_limit: 200,
                ..Default::default()
            },
            roster: Default::default(),
            ..Default::default()
        },
        200,
    );
    bench_profile(
        "Standard Continents (6M+6CS+Barbs, fast)",
        MatchConfig {
            profile: MapProfile::StandardContinents,
            tribal_villages: true,
            game: c6_sim::GameSettings {
                seed: 7,
                map_seed: 7,
                turn_limit: 150,
                ..Default::default()
            },
            roster: c6_sim::Roster {
                major_players: 6,
                city_states: 6,
                ..Default::default()
            },
            ..Default::default()
        },
        150,
    );
}

#[cfg(feature = "command-census")]
#[path = "../tests/support/drive.rs"]
mod offline;
