# c6-engine

A deterministic Rust simulation for turn-based strategy experiments, self-play and search. The stock rules model Gathering Storm mechanics. The engine runs headlessly.

## Run

Use a stable Rust toolchain with edition 2024 support. The workspace test command uses cargo-nextest.

```sh
cargo nextest run --workspace
cargo run --release -p c6-ai --example self_play
python3 scripts/check_self_play.py
```

The last command runs seven sequential release measurements. The pull request workflow checks that fast and verified Duel games agree on turn count, command count and outcome. It requires a median above 5,000 Duel turns/s and below 15 µs per state clone. Map generation and checkpoint serialization are outside the timed game loop.

Compare commands/s as well as turns/s. Changes to map generation, AI or the rules can change the number of orders per turn and when a victory ends a game. For a like-for-like performance comparison, keep the seeds, map, stopping turn and command workload fixed.

## Start a match

```rust
use c6_ai::stock_heuristic_runner;
use c6_rules::Leader;
use c6_sim::{MatchConfig, Simulator};

let sim = Simulator::new_stock_with_leaders(
    MatchConfig::default(),
    &[Leader::Trajan, Leader::QinShiHuang],
).with_runtime_verification(true);
let mut runner = stock_heuristic_runner(sim);
let stats = runner.run_until(60).unwrap();
let checkpoint = runner.snapshot();
```

Leader assignments follow major-player order. Unspecified slots and `Simulator::new_stock` use neutral rules. Runtime verification compares derived indexes with a rebuild and checks visibility against full recomputation. Enable it for debugging and regression tests.

- Use `PlayerView::from_simulator` to read the acting player's information. The `iter_*` methods stream obligations, available research, known players, visible foreign units and cities, production options, steps, attacks and strikes. Collecting wrappers remain available.
- Use `Simulator::validate` to check an order and `Simulator::execute` to apply it. Resolve pending captures before issuing another order. Check obligations before ending an activation.
- Branch with `Simulator::snapshot` and `Simulator::from_snapshot` for stock rules. `MatchRunner::snapshot` also includes NPC operations and the policy RNG. Resume with `MatchRunner::from_snapshot` and supply major policies. Save any additional private policy state separately.
- The in-memory board and remembered plots stay dense. JSON streams nonempty entries for sparse columns, stores terrain as numeric codes and rebuilds hex neighbors on load. The reader accepts the earlier dense arrays and named terrain.

## Architecture

```text
c6-core → c6-rules → c6-state → c6-sim → c6-view → c6-ai
```

| Crate | Responsibility |
| --- | --- |
| `c6-core` | Typed IDs, Q8 movement, hundredth-unit yields, bitsets, entity stores, hex geometry and random streams |
| `c6-rules` | Immutable definitions, capabilities, typed unlocks and compiled modifier tables |
| `c6-state` | Serializable authoritative state, board columns, diplomacy matrix and the `WorldMut` write barrier |
| `c6-sim` | Command validation, dispatch, turn settlement, numerical combat evaluation and external `SimRuntime` |
| `c6-view` | Read-only fog-of-war projection and action enumeration |
| `c6-ai` | Major policies, NPC operations and match orchestration using standard commands |

Keep AI decisions in `c6-ai`. Use `WorldMut` and typed deltas for state changes. `SimRuntime::sync_spatial` consumes only the unprocessed suffix of each log. Use the shared combat evaluator for forecasts and execution. Put recurring effects in the modifier system and use event hooks for one-time grants.

## Stock coverage

| Area | Implemented behavior |
| --- | --- |
| Cities | Capture decisions, rebellions, loyalty penalties, governors, ages, production queues, reserved districts, pillage and repair |
| Economy | Strategic upkeep, fuel and regional power, shortages, bankruptcy, chopping, harvesting, trade and purchases |
| Movement | Swaps, escorts, directed costs, embarkation carry, canals, bridges, forts and explicit tunnel crossings |
| Combat | Corps and armies, fleets, siege support, embarked defense, city and district strikes, theological and air combat, interception, carriers, nuclear projects and fallout |
| Progression | Research, boosts, governments, policies, faith, beliefs, Great People, Great Works, relics, parks, tourism and six victory checks |
| Diplomacy | War, peace, envoys, levies, timed deals, five alliance types, espionage, favor and Congress votes |
| World and AI | Duel Pangaea and Standard Continents, lakes, floodplains, volcanoes, natural wonders, weighted starts, scout reports, raids and minor homeland defense |

The catalog has 77 technologies, 61 civics, 124 units, 30 district entries, 72 buildings, 44 world wonders, 13 governments, 145 policies, 140 promotions and 63 beliefs. The leader roster has 38 choices across 34 civilizations. Counts include special and internal records.

### Fidelity limits

- Catalog coverage exceeds effect coverage. Some policies, promotions, unique abilities, buildings and wonders have only their data, prerequisites or a subset of effects. The leader roster covers the core and two expansions represented in this catalog. Additional leader packs are outside this roster.
- Future research uses fixed prerequisites. The leading major era drives transitions. Historic moments, boosts, the four available dedications and Great Person rewards are selective. Religious followers use proportional pressure estimates. Art theming uses creator identity.
- Congress has a fixed agenda of Military Advisory, Patronage and later Diplomatic Victory. Alliances use initial bonuses. Deals cover gold, recurring gold, favor, strategic resources, borders, friendship and alliances. Counterspying is city-wide.
- The map generator models five single-tile natural wonders. Volcanoes and floodplains are terrain features. Dynamic disasters, climate progression and detailed start balancing remain incomplete.
- Air interception, nuclear delivery and resource allocation use simplified rules. Tunnel crossing is an explicit command. Heuristic self-play exercises only part of the command surface. See [scenario tests](crates/c6-ai/tests/phase4) and [invariant tests](crates/c6-ai/tests/invariants.rs) for the tested behavior.
