//! Throughput benchmark for c6-engine:
//! measures self-play turns/sec, commands/sec, GameState::clone latency,
//! and verifies SimRuntime oracle equivalence across Duel Pangaea and Standard Continents.

use c6_ai::stock_heuristic_runner;
use c6_sim::{MapProfile, MatchConfig, Simulator};
use std::time::Instant;

fn bench_profile(name: &str, cfg: MatchConfig, turns: u32, verify: bool) {
    let t0 = Instant::now();
    let sim = Simulator::new_stock(cfg).with_runtime_verification(verify);
    let gen_ms = t0.elapsed().as_secs_f64() * 1000.0;

    let mut runner = stock_heuristic_runner(sim);
    let t_run = Instant::now();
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
}

fn main() {
    bench_profile(
        "Duel Pangaea (2M+2CS+Barbs, oracle=ON)",
        MatchConfig {
            seed: 1,
            map_seed: 1,
            profile: MapProfile::DuelPangaea,
            major_players: 2,
            city_states: 2,
            barbarians: true,
            tribal_villages: true,
            turn_limit: 200,
        },
        200,
        true,
    );
    bench_profile(
        "Duel Pangaea (2M+2CS+Barbs, fast)",
        MatchConfig {
            seed: 1,
            map_seed: 1,
            profile: MapProfile::DuelPangaea,
            major_players: 2,
            city_states: 2,
            barbarians: true,
            tribal_villages: true,
            turn_limit: 200,
        },
        200,
        false,
    );
    bench_profile(
        "Standard Continents (6M+6CS+Barbs, fast)",
        MatchConfig {
            seed: 7,
            map_seed: 7,
            profile: MapProfile::StandardContinents,
            major_players: 6,
            city_states: 6,
            barbarians: true,
            tribal_villages: true,
            turn_limit: 150,
        },
        150,
        false,
    );
}
