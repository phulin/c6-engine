# c6-engine

A deterministic Rust simulation for turn-based strategy experiments, self-play and search. The stock rules model Gathering Storm mechanics. The engine runs headlessly.

## Run

Use a stable Rust toolchain with edition 2024 support. Install the test runner once with `cargo install cargo-nextest --locked`.

```sh
cargo nextest run --locked --workspace
cargo test --locked --workspace --doc
cargo run --release -p c6-ai --example self_play
cargo run --release -p c6-ai --example navigation
python3 scripts/check_self_play.py
```

The last command runs seven sequential release measurements. The pull request workflow requires a median above 5,000 Duel turns/s and below 15 µs per state clone. Map generation and checkpoint serialization are outside the timed game loop.

Compare commands/s as well as turns/s. Changes to map generation, AI or the rules can change the number of orders per turn and when a victory ends a game. For a like-for-like performance comparison, keep the seeds, map, stopping turn and command workload fixed.

## Gameplay scenarios

Each group in [the integration tests](crates/c6-ai/tests) is a separate Cargo test binary. Use `--test` to build and run one group. Append a module or test name to narrow the run further. The groups share [scenario fixtures](crates/c6-ai/tests/support/mod.rs).

```sh
cargo nextest run --locked -p c6-ai --test scenarios_movement
cargo nextest run --locked -p c6-ai --test scenarios_movement orders::crossings
cargo nextest run --locked -p c6-ai --test 'scenarios_*'
```

| Binary | Coverage |
| --- | --- |
| [scenarios_cities](crates/c6-ai/tests/scenarios_cities) | Construction, citizens, governors, loyalty and capture |
| [scenarios_combat](crates/c6-ai/tests/scenarios_combat) | Combat, air operations, pillage and weapons |
| [scenarios_culture](crates/c6-ai/tests/scenarios_culture) | Religion, tourism, archaeology, Great People and Great Works |
| [scenarios_diplomacy](crates/c6-ai/tests/scenarios_diplomacy) | Deals, war, espionage, Congress, teams and world eras |
| [scenarios_economy](crates/c6-ai/tests/scenarios_economy) | Production, power, trade, resources and treasury |
| [scenarios_movement](crates/c6-ai/tests/scenarios_movement) | Navigation, orders, visibility, map and replay |
| [scenarios_npcs](crates/c6-ai/tests/scenarios_npcs) | City-states, Free Cities and barbarians |
| [scenarios_progression](crates/c6-ai/tests/scenarios_progression) | Leaders, starting conditions, policies, boosts and space projects |

## Start a match

Run the [complete duel](crates/c6-ai/examples/duel.rs) with `cargo run -p c6-ai --example duel`. Trajan and Qin Shi Huang play on Duel Pangaea with gameplay and map seeds set to 1. The default draw gives Ayutthaya and Zanzibar in seat order. The [native XP2 opening checks](scripts/native/README.md) cover setup through the first 919 synchronized draws. The native replay uses external controllers for both majors, so later orders can differ from this example. The example prints both identities, the winning leader, victory type, turn and command count. It stops on any rejected order. If no one wins during the 500 playable turns, the game awards score victory at the next activation.

To pause after turn 60, take a checkpoint when `run_until` returns.

```rust
use c6_ai::stock_heuristic_runner;
use c6_rules::Leader;
use c6_sim::{MatchConfig, Roster, Simulator};

let sim = Simulator::new_stock(MatchConfig {
    roster: Roster {
        leaders: &[Leader::Trajan, Leader::QinShiHuang],
        ..Default::default()
    },
    ..Default::default()
}).unwrap();
let mut runner = stock_heuristic_runner(sim);
let stats = runner.run_until(60).unwrap();
let checkpoint = runner.snapshot();
```

Leader assignments follow major-player order. Unspecified slots and `Simulator::new_stock` use neutral rules.

- Use `MatchConfig::stock(MapSize::Standard, MapScript::Continents)` for the stock 8 major civilizations and 12 city-states. All six sizes support Pangaea, Continents, Fractal, Splintered Fractal, Small Continents and Island Plates. Override seat counts in `cfg.roster` or call `profile.with_dimensions(width, height, wrap_x)` to retain the stock rules on a different grid. `MatchConfig::default()` keeps the existing 2-major, 2-city-state Duel preset.
- Set `cfg.game.speed` to any of the five stock `GameSpeed` values. The default is Standard. Speed preserves the configured turn limit. Set `cfg.game.turn_limit = cfg.game.speed.turn_limit()` to use the stock calendar duration. [Speed checks](crates/c6-ai/tests/scenarios_progression/game_speed.rs) cover scaled costs, growth, research, Great People and the expedition target. Quick requires 34 whole light-years because the victory threshold is 33.5.
- Use `cfg.roster.difficulty` and `cfg.roster.seats` to configure stock starting handicaps. Supply `SeatDifficulty` entries in player order, majors followed by city-states. Missing seats are computer-controlled. Missing difficulty values inherit the game difficulty, which defaults to Prince. For a custom scenario, `w.add_player(name, kind, government)` allocates the seat and sizes its stores from the board and active catalog. Use `w.set_human_difficulty` or `w.set_computer_difficulty` to assign a handicap.
- Set `cfg.game.start_era` to any era from Ancient through Information. Later starts grant earlier research, era-specific boosts, units, buildings and city bonuses. The start era determines which wonders are obsolete throughout the match. Snapshots preserve this era, the opening turn, the turn-limit mode, founding grants and each city’s founding-time housing and amenity bonuses. Snapshot version 94 also preserves the next border plot and cumulative annexations.
- Ancient starts include speed-adjusted gold and Code of Laws in progress. Computer players can receive extra Warriors and grants on founding their first cities. Snapshots preserve each handicap and the remaining founding grants.
- Use `cfg.roster.minors` to fix minor seats or exclude random candidates. `cfg.game.content` determines which city-states are available. The default match includes 48 identities. Selecting `Content::NO_EXTRA_PACKS` leaves 30. Disabling just Vikings leaves 42. Setup shuffles the remaining pool on the gameplay stream even when all seats are fixed. With a positive count and no configured slots, the count resolver shuffles a fresh copy and selects from this second shuffle.
- Set `cfg.roster.teams` to `Some(&teams)` to assign one `c6_core::TeamId` per major in seat order. Equal IDs establish permanent friendship, open borders and shared sight. Teammates exert no loyalty pressure on each other. War and peace between majors cover every living member of both teams. A friendship or alliance across those teams blocks normal declarations. City-states follow their own suzerain. Omitting teams gives each major its own team. `GameState::winning_team()` identifies the winning team. `Victory.winner` names its first surviving member in seat order.
- Set `cfg.game.victories.domination` to `false` to enable the last-team-standing rule in place of conquest. The six victory options and extended play default to enabled. A turn limit of zero is unlimited. A positive limit sets the final playable turn. Set `cfg.game.custom_turn_limit` to count complete rounds from the opening instead. The next activation awards score victory or, with scoring disabled, ends the match in global defeat.
- The first qualifying event decides the winner. Ties on one event follow team registration order and then victory definition order. Saves preserve the claim during a pending capture decision and the new registration order when a defeated team returns. Snapshot version 104 preserves signed diplomatic victory points. A Congress penalty can leave a deficit. The threshold of 20 points is checked when the team begins its turn.
- After a victory, a surviving major can use `Command::OneMoreTurn` if `GameState::can_extend_game(actor)` allows it. The original result stays available throughout extended play. [Victory scenarios](crates/c6-ai/tests/scenarios_diplomacy/teams/victory.rs) cover activation timing, team conditions, elimination and restored games.
- `GameState` exposes `calendar_month()` and `calendar_year()` for the standard calendar at the saved speed. `c6_rules::Calendar` also supports other calendars and date-to-turn lookup. For standalone calculations, pass `GameSpeed` after the rules to `Climate::total_co2`, `temperature_change`, `level`, `CarbonAccount::co2` and `Fuel::co2`. The reactor helper `accident_weight` takes speed after age.
- Use `PlayerView::from_simulator` to read the acting player’s information. Stream available actions through the view’s iterators.
- Use `Simulator::validate` to check an order and `Simulator::execute` to apply it. Resolve pending captures before issuing another order. Check obligations before ending an activation.
- Branch with `Simulator::snapshot` and `Simulator::from_snapshot` for stock rules. `MatchRunner::snapshot` also includes per-seat tactical plans, army sightings through age 21 in observer activations (two for tactical decisions), multi-turn route hints and the policy RNG. Scout reports and raid assignments come directly from the live tribes in the game snapshot. JSON and binary match snapshots require the same NPC planner layout. Resume with `MatchRunner::from_snapshot` and supply major policies. Save any additional private policy state separately.
- [NPC state](crates/c6-ai/src/npc.rs) keeps one seat per player. Development contracts, savings and sightings persist across turns. Homeland operations are assigned once per activation. Each seat’s [activation](crates/c6-ai/src/npc/dispatch.rs) records the current phase and unfinished orders. Capture decisions take priority. Movement can trigger fresh combat without rerunning production or research. The driver rebuilds its target and pathfinding caches after restore.
- [Gameplay and map draws](crates/c6-core/src/stock_rng.rs) use separate 32-bit seeds and XP2 16-bit bounds. Each roll advances once, including zero and singleton bounds. Saves retain each stream’s current seed and draw count. Native shuffles swap within the remaining suffix. Lua table shuffles remove each selection while preserving the remaining order. Major policies use a separate runner stream. Synchronized NPC choices share the gameplay stream with simulation events.
- The in-memory board and remembered plots stay dense. JSON streams nonempty entries for sparse columns, stores terrain as numeric codes and rebuilds hex neighbors on load. The reader accepts the earlier dense arrays and named terrain.

## Compare Windows recordings

The [offline XP2 comparison](scripts/native/windows/README.md#import-saves) runs recorded orders against independent save intervals, checks unit calls and gameplay draw positions, and optionally compares native routes. The [replay design](scripts/native/windows/replay.md) explains how to distinguish a counter mismatch from a prediction that depends on missing state.

## Record and replay decisions

Use `MatchRunner::run_until` for ordinary matches. To record an [offline replay](crates/c6-ai/tests/decision_replay.rs), save the initial game state, step with `next_decision` and execute each decision. Each local decision carries the resulting RNG cursor when the controller draws.

```rust
use c6_ai::stock_heuristic_runner;
use c6_rules::Leader;
use c6_sim::{MatchConfig, Roster, Simulator};

let mut runner = stock_heuristic_runner(Simulator::new_stock(MatchConfig {
    roster: Roster {
        leaders: &[Leader::Trajan, Leader::QinShiHuang],
        ..Default::default()
    },
    ..Default::default()
}).unwrap());
let initial = runner.sim.snapshot();
let mut log = Vec::new();
while let Some((actor, _, decision, _)) = runner.next_decision(12).unwrap() {
    log.push((actor, decision.clone()));
    runner.sim.execute_decision(actor, decision).unwrap();
}

let mut replay = Simulator::from_snapshot(initial);
for (actor, decision) in log {
    replay.execute_decision(actor, decision).unwrap();
}
assert!(replay.state() == runner.sim.state());
```

A decision log reproduces the simulator state. To continue with the same controllers, restore a `MatchSnapshot` and the major policies. A replay through `Simulator` alone leaves NPC plans and the runner’s policy RNG untouched.

For a manual loop, keep one `NpcDriver` across activations. Before each major command call `npc.observe_major(&view)` and before issuing its `EndTurn` also call `npc.finish_major(&view)`. Apply a major order with `sim.execute(actor, command)` or record it as `Decision::from(command)`. For one active NPC order use

```rust
let actor = sim.state().active_player();
let decision = npc.decide(&sim);
sim.execute_decision(actor, decision).unwrap();
```

`decide` advances the driver’s plans and previews synchronized choices on a copy of the gameplay RNG.

The simulator checks that the decision’s starting RNG state is current and commits the new state with the accepted order. Rejection leaves the game and its random streams unchanged. Restore the controller checkpoint before retrying because the controller may already have changed its plans or consumed policy randomness.

## Command API

Use `Command::City(CityOrder::Purchase { city, item, currency })` to buy production items and `PlayerView::purchase_cost` to query the price. Plot purchases use `PurchasePlot`. For `CityOrder::Produce { city, item, append }`, set `append` to queue the item or clear it to replace production.

```rust
use c6_sim::{Command, MovementOrder};

let command = Command::Movement(MovementOrder::MoveUnit { unit, to });
sim.validate(actor, &command)?;
sim.execute(actor, command)?;
```

The [order modules](crates/c6-sim/src/engine/domains) pair each domain’s variants with validation and execution. Regenerate old command logs before replay, including binary logs that use enum indices. Use matching builds for game and match snapshots. The [snapshot schema](crates/c6-sim/src/state/game.rs) includes the diplomacy first impressions rolled during player initialization. Match checkpoints also depend on the serialized NPC planner layout.

Use the saved game speed for `Relation::alliance_level(speed)`, `DiplomaticMission::cost(speed)` and `Vote::cost(speed)`. Query `GameState::ally_at_level` for the active partner. [Diplomatic timing tests](crates/c6-ai/tests/scenarios_diplomacy/diplomatic_speed.rs) cover treaty duration, missions, Congress and espionage.

Use one `Payment::resources` entry per resource per side. [Payment limits](crates/c6-ai/tests/scenarios_diplomacy/deals/duel_consideration.rs) apply at proposal, counter and acceptance. Check a bundle or response with `Simulator::validate`. [Strategic shipments](crates/c6-ai/tests/scenarios_diplomacy/deals/duel_shipments.rs) require the full available stock and receiving room at proposal. Acceptance requires some receiving room and delivers the agreed amount even if stocks or room have since fallen. Luxury exports still require enough domestic copies at acceptance. Luxury copies and recurring gold expire after the first tax collection on the end date, 30 turns after acceptance at every speed. Each treasury independently credits incoming gold and charges outgoing maintenance at activation. [Activation tests](crates/c6-ai/tests/scenarios_diplomacy/deals/duel_payments.rs) cover insolvency, war and expiry across saves. Use `Command::Deal(Order::Demand { to, request })` for tribute. An ordinary one-sided offer carries no demand penalty. [Trade regressions](crates/c6-ai/tests/scenarios_diplomacy/deals/demands.rs) cover revalidation, income and the recipient’s opinion.

## Navigation

The `navigation` example times single-threaded queries after warming the runtime on a fixed 84×54 board. It reports nanoseconds per query and sums the sizes of the returned paths or reachable sets. It includes the cost of collecting the compatibility APIs into vectors. First-query preparation and map construction are outside the measurements.

Use `view.spatial_queries(Default::default())` to batch queries on a read-only observation. The batch borrows the snapshot and owns its scratch buffers. Reuse it across units and targets.

| Query | Result |
| --- | --- |
| `reach(unit, turns)` | Earliest legal stops over one or two activations, excluding the starting plot |
| `route(unit, goal)` | Planned steps through discovered territory, including friendly transit, turn boundaries and tunnel crossings |
| `route_with_hint(unit, goal, hint)` | Recheck a route from the next step onward. Use `None` for the nearest frontier. Search again unless the route attains the current lower bound. |
| `frontier(unit)` | Route to the first legal stop adjacent to undiscovered territory, empty if already there |
| `attack_origins(unit, mode, target, turns)` | Reachable firing or melee positions against a visible target, including the current plot when legal |
| `danger()` | Distinct visible hostile units, cities and defensible districts covering each discovered plot with their remaining attacks and movement |
| `next_turn_danger()` | Coverage after refilling movement and attacks. Use `take_next_turn_danger()` to keep the map while continuing route queries |

Simulation callers can use `movement::route` and `movement::tactical_reach` with `&GameState` and a mutable `SimRuntime` for scratch space. The returned slices borrow reusable storage. Turn zero is the current activation. Movement is stored in Q8 with 256 units per point. A step with `can_stop == false` must be traversed before the turn ends. Within a search, `exit_cost` prices the next edge after a domain change. Live steps spend only the entry cost, and each new search starts with zero exit cost.

All players share one live map of terrain, roads, borders and districts, as in Civ 6. Each plot edit updates the affected entries in the map immediately. `NavView::Actual` reads all of it. `Observed` reads any plot the player has explored, in fog or not, and only units in current sight. Queued `MoveTo` uses `Explore`, which also assumes flat land for land units and coast for ships beyond the frontier. A route query and the order it plans use the same search and prices, so a query can reflect changes in fog that `remembered` plots do not report. It validates the next legal stop against live state and refreshes the player's observation before replanning a blocked leg. Callers with a planned leg can issue `MoveVia` to reuse its intermediate plots. It applies the same live checks and falls back to replanning if the route is blocked. The chosen waypoints survive a checkpoint. Changes to plots, districts, cities or diplomacy invalidate the route while preserving the destination.

The planner assumes static occupants and borders when estimating future turns. Deployment and exploration weight movement and plot features. Snapshot version 98 records the activation order of mountain improvements to resolve equal-cost portal routes. Snapshot version 101 preserves last-seen pillaged roads for trade path costs. Version 103 preserves directed trade paths after route completion and records foreign traffic when trade begins. Cities founded or acquired later get no retroactive credit. Movement follows mountain links between explored entrances in registration order. Trade planning retains a deterministic geometry order for remembered links under fog. Sight tests compare rings 3–5 with a coordinate-based oracle across mixed terrain and wrapped edges. Exact stock path selection and sight parity remain unverified. Snapshots support JSON and bincode 1.3. A snapshot loads only when its schema version matches [`SNAPSHOT_VERSION`](crates/c6-sim/src/state/game.rs) exactly. The loader rejects both older and newer versions.

## Architecture

```text
c6-core → c6-rules → c6-sim → c6-view → c6-ai
```

| Crate | Responsibility |
| --- | --- |
| `c6-core` | Typed IDs, Q8 movement, hundredth-unit yields, bitsets, entity stores, hex geometry and random streams |
| `c6-rules` | Immutable definitions, capabilities, typed unlocks and compiled modifier tables |
| `c6-sim` | Serializable state in `c6_sim::state`, live mutations through `WorldMut`, snapshot-local indexes, commands, turn settlement and combat |
| `c6-view` | Read-only fog-of-war projection and action enumeration |
| `c6-ai` | Major policies, NPC operations and match orchestration using standard commands |

Keep AI decisions in `c6-ai`. Use the shared combat evaluator for forecasts and execution. Put recurring effects in the modifier system and apply one-time grants directly through `WorldMut`.

### Accessing the simulation

Use `sim.state()` for read-only queries. Pass `&mut c6_sim::WorldMut<'_>` to gameplay operations. Obtain it from `sim.world_mut()` and borrow stores through `w.units()`, `w.cities()`, `w.players()`, `w.board()` or `w.state()`. Use `w.rules()` to borrow the active catalog and `w.state().units_at(plot)` to read the units on a tile in arrival order. A move updates occupancy, arrival effects, sight and contacts before it returns. The next operation can query the result immediately.

Write through named [WorldMut operations](crates/c6-sim/src/state/world_mut.rs). For example, use `w.set_unit_hp(unit, hp)`, `w.move_unit(unit, to)`, `w.build_improvement(plot, kind, Some(builder))`, `w.damage_improvement(plot)` or `w.add_city_building(city, kind)`. The operation owns the affected indexes and updates them before returning. If two fields have to change together, give that transition its own operation.

`GameState` owns [derived data](crates/c6-sim/src/state/derived.rs), including occupancy, navigation terrain, resource inventories, modifier tables, tile yields and city income. Construction and deserialization build the indexes before returning the state. Forks share them until a write. Snapshots save the content selection and turn phase and omit the indexes. Each simulator owns a `SimRuntime` for sight, execution bookkeeping and reusable search buffers. Simulators borrow the immutable rules compiled once per content selection.

Use `sim.execute(...)` for a complete command. The simulator checks resource distribution, diplomacy and victory at the command boundary. Read the resulting state directly. Use `PlayerView::knowledge()` for facts learned through diplomatic access, wonder completion or discovery of a disaster site. Unknown identities and locations stay redacted when the player later gains sight or meets another leader.

A barbarian turn can pause at a research grant before unit refresh and camp recruitment. Resolve it with `ChooseTech` or `QueueTech` before issuing unit orders. An empty exclusive technology path skips selection. Ending the turn also completes the pending activation.

Create a setup context with `SimRuntime::setup()`. Edit a new board through `state.world_mut(&mut context)` and initialize it with `Simulator::from_scenario(state)`. Use `Simulator::from_snapshot(state)` for a saved game. The setup runtime updates occupancy and skips arrivals and sight changes. A live runtime always applies gameplay effects. Prefer `sim.world_mut()` during play.

### Rule identities and content packs

Use typed IDs such as `UnitKind::Settler` and `DistrictKind::Campus` directly. `Content::default()`, new matches and `stock_rules()` use `Content::INSTALLED`, which includes every supported expansion and content pack. Monopolies and Corporations is an optional game mode. Enable it with `cfg.game.content.monopolies = true`. Set `cfg.game.content` to choose packs and modes for a generated game. For a custom map, set `GameSettings.content` and call `GameState::new(board, settings)` before populating the board. The state keeps that catalog for the entire game, including when passed to `Simulator::from_map`. Read it through `state.rules()`. Clones share the immutable catalog. Snapshots store only its `Content` selection and resolve it once on load.

Definition tables include every pack. Iterate `available_districts()`, `available_buildings()`, `available_improvements()` and `available_projects()` for gameplay choices. Use the definition's kind to index stores, since filtered positions can differ from IDs. Append new kinds and definitions in the same order. Older saves from configurations with different numbering require regeneration.

## Stock coverage

| Area | Implemented behavior |
| --- | --- |
| Cities | Capture decisions, fractional loyalty, Free City rebellions and accessions, Bread and Circuses, governors, ages, production queues, reserved districts, pillage and repair |
| Economy | Strategic upkeep, fuel and regional power, shortages, bankruptcy, planting woods with Conservation, chopping, harvesting, trade and purchases |
| Movement | Swaps, four-class formations, directed costs, embarkation carry, canals, bridges, forts and tunnel routing |
| Combat | Corps and armies, fleets, siege support and Akkad wall damage, [land promotion effects, indirect fire and Amphibious](crates/c6-ai/tests/scenarios_combat/combat/land_promotions.rs), [naval, aircraft and Warrior Monk promotions](crates/c6-ai/tests/scenarios_combat/combat/naval_promotions.rs), [combat experience, Kabul, Wolin and shared Gilgamesh awards](crates/c6-ai/tests/scenarios_combat/combat/experience.rs), [Giant Death Robot upgrades and Jump](crates/c6-ai/tests/scenarios_combat/combat/robot.rs), embarked defense, city and district strikes, theological and air combat, fighter patrols, anti-air support, carriers, airstrips and forced rebasing, nuclear projects, delivery and fallout |
| Progression | Research, boosts, governments, policies, faith, beliefs, Great People, Great Work authorship and theming, relics, antiquity sites, shipwrecks, museum collections, parks, tourism and six victory checks |
| Diplomacy | War, peace, automatic alliance defense, city-state participation in suzerain wars, [nine city-state improvements](crates/c6-ai/tests/scenarios_cities/city_bonuses/sites.rs), [Hattusa, Zanzibar, Buenos Aires and Amani resource transfers](crates/c6-ai/tests/scenarios_cities/city_bonuses/resources.rs), [Anshan, Ayutthaya, Kandy, Fez, Vatican City and Jerusalem](crates/c6-ai/tests/scenarios_cities/city_bonuses/religion.rs), [Kumasi, Singapore, Chinguetti, Hunza, Bandar Brunei, Venice and Mogadishu](crates/c6-ai/tests/scenarios_cities/city_bonuses/routes.rs), [Cardiff, Mexico City, Mohenjo-Daro, Nan Madol, Auckland, Muscat, Mitla and Antananarivo](crates/c6-ai/tests/scenarios_cities/city_bonuses/local.rs), [Geneva, Taruga, Johannesburg, Vilnius, Bologna, Brussels and Hong Kong](crates/c6-ai/tests/scenarios_cities/city_bonuses.rs), [Ngazargamu, Preslav and Valletta](crates/c6-ai/tests/scenarios_combat/combat/suzerains.rs), [first contact and eight city-state quests](crates/c6-sim/src/diplomacy/quests/tests.rs), [envoy tiers, Tamar, the Diplomatic Quarter and Kilwa](crates/c6-ai/tests/scenarios_diplomacy/envoys.rs), levies, [delegations and embassies](crates/c6-ai/tests/scenarios_diplomacy/missions.rs), timed deals, five alliance types, espionage, favor and Congress votes |
| World and AI | [Six stock map scripts at all six sizes](crates/c6-ai/tests/scenarios_movement/map.rs), lakes, floodplains, volcanoes, natural wonders, weighted starts, [minor garrison swaps, relief assignments, research catch-up and Free City retaliation](crates/c6-ai/tests/scenarios_npcs/minors/homeland.rs) |
| Barbarians | Regional camp placement, land and naval tribe recruitment, scout reports and shelter, captive escorts across observed land, pillage scores, regrouping and city assault recruitment |

The catalog has 77 technologies, 61 civics, 139 units, 31 district entries, 82 buildings, 53 world wonders, 13 governments, 140 policies (plus five reserved IDs for cards removed in Gathering Storm), 145 promotions and 59 beliefs. [Lahore’s Nihang](crates/c6-ai/tests/scenarios_combat/combat/nihang.rs) has its own promotion tree, Faith cost that scales with research and empire-wide strength bonuses from military buildings. The leader roster has 62 choices across 50 civilizations. [Babylon and Portugal](crates/c6-ai/tests/scenarios_progression/portugal.rs) include their [unique buildings](crates/c6-ai/tests/scenarios_cities/buildings.rs), Sabum Kibittum, Nau and Feitoria. Babylon receives full Eurekas with reduced Science and first-district rewards. Portugal gains early water trade, longer sea routes, international yield bonuses, extra sight, city-state access and route capacity on major contact. Counts include special and internal records.

### Checking Gathering Storm rules

For a rule change, check the Linux XP2 gameplay routine and the effective stock data after expansion updates and deletions. Add a focused scenario for the trigger and its boundary cases. The runtime rebuild checks detect cache drift. They cannot establish agreement with the original game.

| Rule | Reference to check | Regression tests |
| --- | --- | --- |
| Religion | City follower apportionment, majority ties, pressure changes and prophet placement | [Seeded Duel from Prophet recruitment to Religious Victory, spread forecasts and theological combat](crates/c6-ai/tests/scenarios_culture/faith/pilgrimage.rs), [Growth, removal, equal pressures and founding sites](crates/c6-ai/tests/scenarios_culture/faith/pressure.rs), [trade and relay order](crates/c6-ai/tests/scenarios_culture/faith/spread.rs), [belief choices](crates/c6-ai/tests/scenarios_culture/faith/beliefs.rs) and [Apostle promotions, Mont St Michel, Yerevan and Moksha](crates/c6-ai/tests/scenarios_culture/faith/apostles.rs), [worship buildings and district purchases](crates/c6-ai/tests/scenarios_culture/faith/worship.rs) |
| Trade and settlement | Peter earns Science and Culture from more advanced major partners. Mansa Musa gains Gold from flat desert at international route origins and capacity on Golden and Heroic Age entry. Victoria’s foreign settlements and Dockyards grant units. | [Trade yields, settlement history and naval training](crates/c6-ai/tests/scenarios_economy/trade/leader_trade.rs) |
| Phoenicia | Dido can move the original capital, Palace and its Great Works to another founded city with an operating Cothon. Government Plaza trade capacity counts each building tier. | [Move Capital, naval healing, production and embarked Settlers](crates/c6-ai/tests/scenarios_economy/production/phoenicia.rs) |
| District projects | XP2 project overrides, production conversions, power dispatch and Great Person point escalation | [Project income, pressure, power, amenities and rewards](crates/c6-ai/tests/scenarios_economy/production/projects.rs) |
| China | Masonry unlocks Canals for Qin. A build charge adds 15% of an Ancient or Classical wonder’s cost on its active site. Completing a wonder gives China a Eureka and Inspiration from its era when available. Great Wall segments require a frontier and cannot branch or form triangles. | [Build charges, including Military Engineers on Flood Barriers, and Great Wall yields](crates/c6-ai/tests/scenarios_progression/china.rs) |
| Unit grants and captures | Training changes maximum movement after the initial refill. Captured and levied units can use either owner’s embark unlock. Ocean access still depends on the current owner. | [Embarkation before and after upgrades](crates/c6-ai/tests/scenarios_movement/movement.rs) and [Dockyard grants](crates/c6-ai/tests/scenarios_economy/trade/leader_trade.rs) |
| Build and park charges | Forming a corps or army preserves the higher remaining charge count. A Mountie survives its last park designation. An Eagle Warrior captures only positive build charges. | [Formation charges](crates/c6-ai/tests/scenarios_combat/combat.rs), [park actions](crates/c6-ai/tests/scenarios_culture/culture.rs) and [charged captives](crates/c6-ai/tests/scenarios_progression/aztec.rs) |
| Mongolia | Mongol Horde compares attacking cavalry and the Keshig against enemy cavalry, including ranged cavalry. A captured combat unit blocks melee advance. Örtöö keeps visibility from a destination post after war cancels its route. | [Captures and escorts](crates/c6-ai/tests/scenarios_combat/combat/mongolia.rs), [trade posts](crates/c6-ai/tests/scenarios_economy/trade/leader_trade.rs), [Horses](crates/c6-ai/tests/scenarios_economy/production/stockpile.rs) |
| England | Prize Ships compares the attacker’s strongest weapon with the defender’s melee strength. The preview shows the inclusive roll threshold before formation and placement checks. | [Sea Dogs and naval movement](crates/c6-ai/tests/scenarios_combat/combat/england.rs), [Workshop of the World](crates/c6-ai/tests/scenarios_economy/production/building_sites.rs) |
| Aztec | XP2 district production charges, base combat capture chance and owned luxury counts | [Montezuma, Eagle Warriors, Tlachtli and Military Engineers](crates/c6-ai/tests/scenarios_progression/aztec.rs) |
| Poland | XP2 military slot exchange, religious pressure on tile capture and forced retreat | [Jadwiga, Sukiennice, Fort and Winged Hussar](crates/c6-ai/tests/scenarios_progression/poland.rs) |
| Macedon | Captured district boosts, army healing, war weariness and military training | [Alexander, Hypaspist, Hetairoi and Basilikoi Paides](crates/c6-ai/tests/scenarios_progression/macedon.rs) |
| Mausoleum at Halicarnassus | Harbor placement, local Coast yields and Great Engineer charges | [Construction, recruitment and changing ownership](crates/c6-ai/tests/scenarios_culture/great_people/mausoleum.rs) |
| Jebel Barkal | Desert hill placement, regional Faith and six Iron per turn | [Regional range and stockpile](crates/c6-ai/tests/scenarios_cities/wonders.rs) |
| New Frontier wonders | Etemenanki wetlands, Statue of Zeus military grants, Torre de Belém overseas buildings and trade, Biosphère power and tourism | [Placement, effects and transfer](crates/c6-ai/tests/scenarios_cities/wonder_sites/frontier.rs) |
| Huey Teocalli | Lake shore placement, construction-only host amenities and empire lake yields | [Lake counting and ownership](crates/c6-ai/tests/scenarios_cities/wonders.rs) |
| Persia | XP2 surprise war, occupied city loyalty, internal trade and road tiers | [Cyrus, Immortal and Pairidaeza](crates/c6-ai/tests/scenarios_progression/persia.rs) |
| Production | Build queue progress by type, Q8 multipliers, overflow and current unit prices | [Switches, repeat orders, bonus production and fractional progress](crates/c6-ai/tests/scenarios_economy/production.rs) |
| Corps, armies, fleets and armadas | Production, purchases, strategic reservations, Academy, Seaport and Ikanda discounts, formation unlocks and military deployment | [Formation orders](crates/c6-ai/tests/scenarios_cities/buildings/formations.rs) |
| Strategic resources | Build queue reservations, unit and project start costs, extraction, stockpile limits and [Black Marketeer, Raven King and healing access](crates/c6-ai/tests/scenarios_economy/production/stockpile/strategic.rs) | [Purchases, upgrades, competing orders, fuel and storage](crates/c6-ai/tests/scenarios_economy/production/stockpile.rs) |
| Regional power | XP2 fuel priority, reservations, regional dispatch and Industrialist during live settlement | [Regional power](crates/c6-sim/src/engine/tests/duel_cities/regional_power.rs) and [dispatch](crates/c6-ai/tests/scenarios_economy/production/dispatch.rs) |
| Building effects | River access, operating prerequisites, replacement exclusions, local and regional yields, training, amenities and tourism | [Construction, repair and local bonuses](crates/c6-ai/tests/scenarios_cities/buildings.rs) |
| Tourism | Work and park ownership, signed Appeal, improvement yields, technology and civic bonuses, and destination-era multipliers | [City and destination calculations, Ski Resort construction](crates/c6-ai/tests/scenarios_culture/culture/venues.rs) |
| Game speed and religion | Pantheon cost in whole Faith, local pressure in Q8, separate trade pressure, and route duration by era | [Pressure and founding](crates/c6-ai/tests/scenarios_culture/faith/spread.rs), [route duration](crates/c6-ai/tests/scenarios_economy/trade.rs), [tourist thresholds](crates/c6-ai/tests/scenarios_culture/dominance.rs) |
| Unit ownership | XP2 conversion, levy eligibility, provider turns and retained experience | [Temporary control, carrier cargo and replacement IDs](crates/c6-ai/tests/scenarios_npcs/minors/levies.rs) |
| World wonder construction | Clockwise legal plots, district condition and occupation, site clearing, water crossings and production salvage | [Reservation, rival construction and Panama connections](crates/c6-ai/tests/scenarios_cities/wonder_sites.rs) |
| Preserve | Culture bombs on vacant land, appeal-based housing, and Grove and Sanctuary yields for unimproved neighboring plots | [Placement, worker assignment, Forestry Management and park tourism](crates/c6-ai/tests/scenarios_cities/preserve.rs) |
| District placement | City build queue, terrain and improvement builders, canal connections and river floodplains | [Clearing, water access, dams and repairs](crates/c6-ai/tests/scenarios_cities/placement.rs) |
| District costs | Player district pricing, specialty counts, cost escalation and build queue repair progress | [Discount refresh, cost locks and repair rounding](crates/c6-ai/tests/scenarios_cities/district_cost.rs) |
| Citizens | District specialists use building slots. Workers can be locked to a plot, and automation considers food needs and favored or disfavored yields. | [Worker assignments and yields](crates/c6-ai/tests/scenarios_cities/citizens.rs) |
| City capture | City transfers, population after conquest and capital relocation | [Districts, buildings, Palace works and population](crates/c6-ai/tests/scenarios_cities/city_transfer.rs) |
| Loyalty and cultural transfers | `City::CulturalIdentity`, `Player::TurnManager`, `City::BuildQueue` and the expansion project tables | [Pressure, rejection, garrisons and Bread and Circuses](crates/c6-ai/tests/scenarios_cities/loyalty.rs) |
| Espionage | XP2 mission rolls, city sources, counterspies, heists, listening posts, breaches, sabotage, partisan recruitment and escape routes | [Assignments and promotions](crates/c6-ai/tests/scenarios_diplomacy/espionage.rs), [partisans](crates/c6-ai/tests/scenarios_diplomacy/espionage/partisans.rs) and [district missions, loot and police coverage](crates/c6-ai/tests/scenarios_diplomacy/espionage/districts.rs) |
| Governors | XP2 governor assignments, establishment, influence and regional loyalty | [City effects and City-State postings](crates/c6-ai/tests/scenarios_cities/governors.rs), [Garrison Commander and Emissary](crates/c6-ai/tests/scenarios_cities/loyalty.rs) |
| Government Plaza | Permanent title grants, tier exclusions, empire bonuses and Royal Society project contributions | [Placement, combat, production and activation checks](crates/c6-ai/tests/scenarios_cities/buildings/plaza.rs) |
| Government changes | Returning to a previous government causes three turns of anarchy. Compatible cards return to their former slot classes during culture settlement. | [Unlock costs, required cards, restored yields and saved decisions](crates/c6-ai/tests/scenarios_progression/policies/government.rs) |
| Policy effects | XP2 policy and building effects, plot pricing, combat rewards and grievance decay | [Purchase, Great Person, combat and upgrade scenarios](crates/c6-ai/tests/scenarios_progression/policies.rs) |
| Policy placement | `SetPolicies` assigns cards automatically. `SetPolicySlots` takes a complete loadout with zero-based positions within each slot class. | [Atomic swaps, locks and government review](crates/c6-ai/tests/scenarios_progression/policies/government.rs) |
| Policy availability | `Player::Culture` and the expansion policy and removal tables. Deleting a type also deletes the corresponding policy. | [Card removals, obsolescence and slots](crates/c6-ai/tests/scenarios_progression/policies.rs) |
| Concealed units | `Unit::Sight::Manager`, player visibility and the `CLASS_REVEAL_STEALTH` tags | [Observer domain and adjacency](crates/c6-ai/tests/scenarios_movement/sight.rs) |
| Pillaging | Unit pillage operations, combat and economic rules, and the district building selection routine | [Movement, target priority and reward rounding](crates/c6-ai/tests/scenarios_combat/pillage.rs) |
| Coastal raids | XP2 naval movement costs, civilian captures, pillage rewards and plot activation | [Raids, annexation and camp dispersal](crates/c6-ai/tests/scenarios_combat/coastal_raids.rs) |
| Camp dispersal | `UnitActivateImprovement`, `BARBARIAN_CAMP_GOLD_SCALING` and `LinearScaleFromDefaultHandicap` | [Unit entry, annexation and difficulty](crates/c6-ai/tests/scenarios_npcs/camps.rs) |
| Climate | XP2 climate and Congress rules, resource consumption, Advanced Power Cells and Carbon Recapture | [Fuel use](crates/c6-ai/tests/scenarios_economy/production/climate.rs) and [deforestation and phase progression](crates/c6-sim/src/climate/tests.rs) |
| River floods and eruptions | XP2 event frequencies, first-occurrence and warming adjustments, volcano activation, Kilimanjaro, Vesuvius and the sea-level override | [Selection, damage, mitigation, fertility and save recovery](crates/c6-ai/tests/scenarios_economy/production/disasters.rs) |
| Storms and droughts | XP2 weather frequencies, origin selection, latitude winds, movement, damage, drought protection and fertility loss | [Weather effects, expiration and save recovery](crates/c6-ai/tests/scenarios_economy/production/disasters/weather.rs) |
| Fires and meteor showers | The Maya and Gran Colombia pack adds these events in ordinary games. Fire can spread to matching woods or rainforest. Burnt plots gain Food and regrow with extra Production six turns after ignition. Claiming a meteor site grants heavy cavalry without strategic resource upkeep. | [Event and sight tests](crates/c6-ai/tests/scenarios_economy/production/disasters.rs) and [fire progression](crates/c6-sim/src/disasters/one_off/tests.rs) |
| Nuclear power | XP2 reactor registration, aging, accident risk, fallout, repair, recommissioning, plant conversion and Climate Accords decommissioning | [Weighted selection, damage, ownership and project completion](crates/c6-ai/tests/scenarios_economy/production/disasters/reactors.rs) |
| Natural wonders | XP2 selection, wrapped footprints, sight, movement, defense, tile yields and city bonuses | [Shape and placement tests](crates/c6-sim/src/world/natural/tests.rs) and [gameplay effects](crates/c6-ai/tests/scenarios_economy/production/natural.rs) |
| Sea level | XP2 ice and lowland generation, phased flooding and submergence, Flood Barrier pricing, protection and drainage. Submerged wonders lose their effects and remain unavailable for reconstruction. | [Map generation](crates/c6-sim/src/world/coast.rs), [infrastructure damage, spy missions and aircraft](crates/c6-ai/tests/scenarios_economy/production/coast.rs) and [seed-one Duel branches](crates/c6-sim/src/engine/tests/duel_cities/climate_duel.rs) |
| World eras | XP2 era rules and tables. After 30 turns at standard speed, at least half of living majors must be ahead to start the ten-turn countdown. It starts automatically after 50 turns. Future is the final era. | [Transition timing, age thresholds, policy expiry and Congress](crates/c6-ai/tests/scenarios_diplomacy/world_eras.rs) |
| Great People | The Gathering Storm pool includes 202 individuals and [166 authored works](crates/c6-rules/src/works.rs). Computer seats recruit immediately on a claim. Human seats may recruit or pass. Gold or Faith patronage buys an unclaimed offer. All 24 Great Scientists, 24 Great Merchants and [21 Great Engineers](crates/c6-ai/tests/scenarios_culture/great_people/engineers.rs) have individual [activation requirements and effects](crates/c6-ai/tests/scenarios_culture/great_people/actions.rs). The [24 Great Generals and 23 Great Admirals](crates/c6-ai/tests/scenarios_culture/great_people/military.rs) grant nearby units combat and movement bonuses by era and class. Sun Tzu creates a Great Work of Writing. The other 46 have retirement actions. | [Claims, successors, map caps, patronage and project points](crates/c6-ai/tests/scenarios_culture/great_people.rs) |
| Research boosts | Gathering Storm has 126 Eureka and Inspiration rows, including 11 technologies with no automatic trigger. Research and government changes, construction, discoveries, combat, recruitment and other events check live conditions. | [Trigger coverage](crates/c6-rules/src/boosts.rs) and [gameplay tests](crates/c6-ai/tests/scenarios_progression/boosts.rs) |
| Future Era research | Each match rolls a shared tree of costs and prerequisites. A boost or one completed prerequisite reveals a node. Research requires all prerequisites. Repeated completions count toward score and add project production for Future Tech or diplomatic favor and governor titles for Future Civic. | [Generation, visibility, eligibility and save tests](crates/c6-ai/tests/scenarios_progression/future.rs) |
| Research and government moments | Technology and civic firsts count separately in each era. Each government tier scores once per player. Appointing every governor and fully promoting the first governor each earn one point. | [Era score, recruitment and restored history](crates/c6-ai/tests/scenarios_progression/history.rs) |
| Dedications | All twelve XP2 choices use world-era ranges. Normal and Dark Ages earn quest points. Golden and Heroic Ages grant bonuses, and Georgia also keeps the quests. | [Offers, scoring and bonuses](crates/c6-ai/tests/scenarios_progression/dedications.rs), [trade](crates/c6-ai/tests/scenarios_economy/trade.rs) and [spy missions](crates/c6-ai/tests/scenarios_diplomacy/espionage.rs) |
| District defense and siege | XP2 garrison strength, wall damage, attack order, capture, siege healing, Steel, [Free City defenses and wall repairs](crates/c6-ai/tests/scenarios_combat/combat/urban.rs) | [Melee, naval fire, occupation and siege](crates/c6-ai/tests/scenarios_combat/combat/ground.rs) |
| Air bases | Military Engineer construction, neutral ownership, evacuation and capture | [Deployment](crates/c6-ai/tests/scenarios_combat/air/deployment.rs) and [airstrip ownership](crates/c6-ai/tests/scenarios_combat/air/strips.rs) |
| Air defense and nuclear weapons | XP2 support selection, garrison defenses, air pillage, delivery health checks, blast effects and end-turn radiation | [Fighters and anti-air support](crates/c6-ai/tests/scenarios_combat/air/defense.rs), [district and improvement strikes](crates/c6-ai/tests/scenarios_combat/air/sites.rs), [bombers, submarines and silos](crates/c6-ai/tests/scenarios_combat/weapons/delivery.rs) and [blast damage and cleanup](crates/c6-ai/tests/scenarios_combat/weapons/blast.rs) |
| Improvements | Builder and Legion charges, resources and terrain, Liang’s Fishery and City Park, wind power, Seastead yields and tourism | [Site and improvement tests](crates/c6-ai/tests/scenarios_cities/engineering/improvements.rs) |
| Engineer operations | Tunnels install a free road or railroad. Repairs and improvement removal use movement and preserve charges. Route pillage leaves other improvements intact. | [Construction, maintenance and pillage](crates/c6-ai/tests/scenarios_cities/engineering.rs) |
| Engineer routes | Era-based roads cost one build charge. Steam Power selects railroads instead. Each rail segment consumes one iron and one coal without a charge. The plot owner supplies road tier bonuses. | [Legality, emissions, upgrades and rail connections](crates/c6-ai/tests/scenarios_progression/history/routes.rs) |
| Historic moments | The XP2 history dispatchers distinguish personal firsts, world firsts and repeatable events. Awards include combat victories, city transfers, first suzerainty, fuel-powered cities, flood protection, concerts and positive Diplomatic Victory resolutions. | [History and score thresholds](crates/c6-ai/tests/scenarios_progression/history.rs), [military](crates/c6-ai/tests/scenarios_progression/history/military.rs), [city transfers and levies](crates/c6-ai/tests/scenarios_progression/history/ownership.rs), [Space projects](crates/c6-ai/tests/scenarios_progression/space.rs), [weapons programs](crates/c6-ai/tests/scenarios_combat/weapons.rs), [parks](crates/c6-ai/tests/scenarios_culture/culture.rs), [religion](crates/c6-ai/tests/scenarios_culture/faith.rs) and [camp distance and era](crates/c6-ai/tests/scenarios_npcs/minors.rs) |

Default self-play uses computer-controlled seats. Call `w.set_human_difficulty(player, Some(difficulty))` during setup for human camp rewards and the 5 base XP granted to human recon units entering tribal villages. Standard-speed camp rewards range from 65 gold on Settler to 30 on Deity. Prince and computer-controlled players receive 50. Game speed scales gold and faith for camps cleared by units. Annexed camps pay the base amounts.

### Fidelity limits

- Catalog coverage exceeds effect coverage. All 140 available policies have compiled effects. Some promotions, unique abilities, buildings and wonders have only their data, prerequisites or a subset of effects. The roster includes the core game, both expansions, Jayavarman VII, Gitarja and [John Curtin](crates/c6-ai/tests/scenarios_progression/australia.rs). Other leader packs remain incomplete.
- Historic moment records track score and eligibility. They omit timeline illustrations and narrative text. Great People retain their identities and charges. Art theming checks artwork subtype and creator identity.
- The regular World Congress draws two eligible resolutions at speed-adjusted intervals (30 turns on Standard) from the Medieval Era and adds Diplomatic Victory from the Modern Era when enabled. Living majors vote before the first activation. Prior resolutions remain in effect until voting ends. Regular sessions also consider seven scored competitions. Special sessions cover disaster and military aid, conquest, city-state occupation, holy-city conversion, nuclear strikes and betrayal. [Hostile emergencies](crates/c6-ai/tests/scenarios_diplomacy/congress/hostile.rs) track invitation rights, objectives, contributions and rewards. Alliances earn points each round and unlock bonuses at levels two and three. Progress survives expiration and renewal, including when partners later choose a different alliance type. Deals cover gold, recurring gold, favor, strategic resources, luxuries, borders, friendship, alliances, cities, captives, Great Works, peace terms and coordinated declarations of war. [Diplomatic intelligence](crates/c6-ai/tests/scenarios_diplomacy/missions/intelligence.rs) uses live access for combat and each observer’s last recorded contacts for [private reports](crates/c6-ai/tests/scenarios_diplomacy/missions/intelligence/reports.rs) on diplomacy, espionage, military activity, cities, production, research, religion, culture and disasters. Filtered reports compete for one delivery per observer each round. Counterspies guard the city center or a chosen district and its neighbors. Surveillance extends protection across the city.
- [Tribal village entry](crates/c6-sim/src/movement/villages/tests.rs) covers all 22 positive-weight rewards for Ancient starts. Each speed adjusts the first eligible turn and the gold, faith and strategic resource rewards. The two weighted draws and any follow-up selections use the engine’s gameplay RNG.
- The map generator places 34 natural wonders from the base game, both expansions, Khmer & Indonesia, Vikings, Australia and Maya & Gran Colombia. Eligible units retain permanent wonder abilities through upgrades and formation merges. The Bermuda Triangle can teleport formations to open ocean. Eyjafjallajökull erupts as a single event affecting both tiles’ neighbors. Generated floodplains occupy runs of four to ten eligible riverbank plots. Eruptions add volcanic soil and roll permanent yields. Disaster intensity defaults to Moderate and can be set through `w.set_disaster_intensity(intensity)`. Random events begin in the second round of the chosen start era. Ice melts as the climate advances. Coastal lowlands flood in phases II, III and V and submerge in phases IV, VI and VII respectively. Submergence checks formations after removing infrastructure and before converting the terrain to coast. Valid occupants remain in place. Storm names use citizen list indices. [Stock starts](crates/c6-sim/src/world/starts.rs) use fertility regions, tiered biases and the Māori ocean lottery. Explicit unlisted grids retain custom setup. All stock profiles supply their climate map sizes. Unprofiled custom maps track emissions but need a stock `c6_sim::state::climate::MapSize` set through `w.set_climate_map_size(Some(size))` for warming and phase progression.
- Map generation places [46 natural resources](crates/c6-sim/src/world/resources/tests.rs) using the XP2 continent, latitude and bonus placement passes. `cfg.game.options.resources` accepts sparse, standard, abundant or random resources. The [stock terrain passes](crates/c6-sim/src/world/terrain/mod.rs) use native fractal and tectonic draws with configurable temperature, world age and sea level. Stock scripts stamp named continents by area, reshape their boundaries and distribute volcanoes. The [water passes](crates/c6-sim/src/world/hydrology.rs) trace rivers along hex edges, expand inland lakes and add coastal cliffs after vegetation. Full map parity with the game remains unverified. Stock profiles support standard, balanced and legendary starts through `MapOptions::starts`. Select arid, standard, wet or random rainfall using `MapOptions::rainfall`. [Feature generation](crates/c6-sim/src/world/features.rs) places vegetation and reefs before wonders, then oases and geothermal fissures.
- Heuristic self-play exercises only part of the command surface. See [scenario tests](crates/c6-ai/tests) and [invariant tests](crates/c6-ai/tests/invariants.rs) for the tested behavior.
