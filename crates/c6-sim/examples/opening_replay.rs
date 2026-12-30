//! Check a private launch_duel.py --all-dlc --trace-opening runtime.json.
//! Bounds are observations from the seed-one Linux XP2 Duel. The simulator
//! exposes stream checkpoints, not individual calls (see scripts/native).
use c6_core::{PlayerId, StockRng};
use c6_rules::{Leader, stock_rules};
use c6_sim::{MatchConfig, Simulator, world};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Runtime {
    configuration: Value,
    fixture_success: bool,
    stderr: String,
}

#[derive(Deserialize)]
struct Draw {
    sequence: usize,
    stream: usize,
    bound: u32,
    result: u32,
    before: [u32; 5],
    after: [u32; 5],
}

fn check_scenario(runtime: &Runtime) {
    assert!(runtime.fixture_success, "native fixture failed");
    let setup = &runtime.configuration["new_game_fixture"]["scenario"];
    let expected = json!({
        "ruleset":"RULESET_EXPANSION_2", "mode":"HOTSEAT", "map_script":"Pangaea.lua",
        "map_size":"MAPSIZE_DUEL", "era":"ERA_ANCIENT", "speed":"GAMESPEED_STANDARD",
        "handicap":"DIFFICULTY_PRINCE", "start_turn":0, "sync_seed":1, "map_seed":1,
        "city_states":2
    });
    for (key, value) in expected.as_object().unwrap() {
        assert_eq!(&setup[key], value, "unsupported {key}");
    }
    for key in [
        "world_age",
        "temperature",
        "rainfall",
        "sea_level",
        "resources",
        "start",
    ] {
        assert_eq!(setup["map_parameters"][key], 2, "unsupported {key}");
    }
    let seats = setup["slots"].as_array().expect("major slots");
    assert_eq!(seats.len(), 2);
    for (index, leader) in ["LEADER_TRAJAN", "LEADER_QIN"].into_iter().enumerate() {
        assert_eq!(seats[index]["owner"], index);
        assert_eq!(seats[index]["team"], index);
        assert_eq!(seats[index]["leader"], leader);
    }
}

fn trace(stderr: &str) -> Vec<Draw> {
    let mut draws = Vec::new();
    let mut complete = false;
    for row in stderr
        .lines()
        .filter_map(|line| line.strip_prefix("C6_RNG_TRACE "))
    {
        assert!(!complete, "multiple traces");
        if row.starts_with("complete ") {
            assert_eq!(row, format!("complete calls {} streams 1", draws.len()));
            complete = true;
            continue;
        }
        let draw: Draw = serde_json::from_str(row).expect("invalid RNG trace");
        assert_eq!(draw.sequence, draws.len(), "missing or duplicated draw");
        assert_eq!(draw.stream, 0, "expected one synchronous stream");
        draws.push(draw);
    }
    assert!(complete, "missing complete --trace-opening capture");
    draws
}

fn replay(draws: &[Draw], rng: &mut StockRng, bounds: impl IntoIterator<Item = u32>) {
    let state = |r: StockRng| [r.seed(), r.call_count(), 0, 0, 1];
    for bound in bounds {
        let i = rng.call_count() as usize;
        let draw = draws
            .get(i)
            .unwrap_or_else(|| panic!("missing sequence {i}"));
        assert_eq!(draw.before, state(*rng), "before sequence {i}");
        assert_eq!(draw.bound, bound, "bound at sequence {i}");
        assert_eq!(draw.result, rng.below(bound), "result at sequence {i}");
        assert_eq!(draw.after, state(*rng), "after sequence {i}");
    }
}

fn checkpoint(label: &str, native: StockRng, sim: StockRng) {
    assert_eq!(sim, native, "{label}");
    println!(
        "{label} matches after {} draws (seed {})",
        sim.call_count(),
        sim.seed()
    );
}

fn main() {
    let path = std::env::args_os()
        .nth(1)
        .expect("expected path to runtime.json");
    let runtime: Runtime = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    check_scenario(&runtime);
    let draws = trace(&runtime.stderr);
    let cfg = MatchConfig::default();
    let leaders = [Leader::Trajan, Leader::QinShiHuang];
    let mut rng = StockRng::from_seed(cfg.seed);
    for _ in 0..2 {
        replay(&draws, &mut rng, (1..=48).rev());
    }
    // Future civics and technologies.
    replay(
        &draws,
        &mut rng,
        [
            2, 2, 2, 2, 2, 1, 100, 1, 1, 1, 200, 1, 101, 1, 2, 3, 300, 201, 102,
        ],
    );
    replay(
        &draws,
        &mut rng,
        [
            2, 2, 2, 2, 2, 2, 1, 300, 1, 201, 1, 102, 1, 300, 1, 201, 1, 102, 3, 300, 1, 100,
        ],
    );
    let impressions = rng.call_count() as usize;
    replay(&draws, &mut rng, [100; 768]);
    let neutral = world::generate(cfg, Default::default()).unwrap();
    checkpoint("neutral world", rng, neutral.rng().gameplay);
    // Each native participant initializes then resets 64 slots. Compare the
    // retained reset results for the two major and two minor player slots.
    for i in 0..4 {
        for j in 0..4 {
            let seq = impressions + (2 * i + 1) * 64 + j;
            assert_eq!(
                neutral.first_impression(PlayerId::new(i as u32), PlayerId::new(j as u32)),
                Some(draws[seq].result as u8),
                "first impression at sequence {seq}"
            );
        }
    }
    replay(&draws, &mut rng, [20, 20, 9, 9, 1]);
    let world = world::generate(
        cfg,
        c6_sim::StockSetup {
            leaders: &leaders,
            ..Default::default()
        },
    )
    .unwrap();
    checkpoint("world with leaders", rng, world.rng().gameplay);
    replay(&draws, &mut rng, [4, 4, 4, 3, 6, 4, 5, 5, 6]);
    let sim = Simulator::new_stock_with_setup(
        cfg,
        c6_sim::StockSetup {
            leaders: &leaders,
            ..Default::default()
        },
    )
    .unwrap();
    checkpoint("simulator", rng, sim.state().rng().gameplay);
    println!(
        "{} subsequent draws outside comparison",
        draws.len() - rng.call_count() as usize
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROW: &str = r#"C6_RNG_TRACE {"sequence":0,"stream":0,"bound":4,"result":1,"before":[1,0,0,0,1],"after":[1103527590,1,0,0,1]}"#;
    const END: &str = "C6_RNG_TRACE complete calls 1 streams 1";

    #[test]
    fn reads_embedded_trace() {
        let draws = trace(&format!("other line\n{ROW}\n{END}\nother line"));
        replay(&draws, &mut StockRng::from_seed(1), [4]);
    }

    #[test]
    #[should_panic(expected = "missing complete")]
    fn rejects_unfinished_capture() {
        trace(ROW);
    }

    #[test]
    #[should_panic(expected = "bound at sequence 0")]
    fn rejects_different_bound_even_when_result_matches() {
        let draws = trace(&format!("{ROW}\n{END}"));
        replay(&draws, &mut StockRng::from_seed(1), [5]);
    }

    #[test]
    #[should_panic(expected = "result at sequence 0")]
    fn rejects_wrong_result() {
        let draws = trace(&format!("{ROW}\n{END}").replace("\"result\":1", "\"result\":0"));
        replay(&draws, &mut StockRng::from_seed(1), [4]);
    }
}
