# c6-engine

A deterministic Rust simulation for turn-based strategy experiments, self-play and search. The stock rules model Gathering Storm mechanics. The engine runs headlessly.

## Run

Use a stable Rust toolchain with edition 2024 support. The workspace test command uses cargo-nextest.

```sh
cargo nextest run --workspace
cargo run --release -p c6-ai --example self_play
cargo run --release -p c6-ai --example navigation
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

- Use `MatchConfig::stock(MapSize::Standard, MapScript::Continents)` for the stock 8 major civilizations and 12 city-states. All six sizes support both Pangaea and Continents. Override seat counts directly or call `profile.with_dimensions(width, height, wrap_x)` to retain the stock rules on a different grid. `MatchConfig::default()` keeps the existing 2-major, 2-city-state Duel preset.
- Use `Simulator::new_stock_with_roster` and `CityStateSelection` to fix minor seats, exclude random candidates or select content packs. The default pool includes 48 identities. `CityStatePool::EXPANSIONS` includes 30, and disabling only Vikings leaves 42. Setup shuffles the remaining pool on the gameplay stream even when all seats are fixed. `PlayerView::city_state` reveals each identity after contact.
- Use `Simulator::new_stock_with_teams(cfg, leaders, minors, options, teams)` to assign one `c6_core::TeamId` per major in seat order. Equal IDs establish permanent friendship, open borders and shared sight. Teammates exert no loyalty pressure on each other. War and peace between majors cover every living member of both teams. A friendship or alliance across those teams blocks normal declarations. City-states follow their own suzerain. Other constructors keep each major on its own team. `GameState::winning_team()` and `PlayerView::winning_team()` identify the winning team. `Victory.winner` names its first surviving member in seat order.
- Use `PlayerView::from_simulator` to read the acting player's information. The `iter_*` methods stream obligations, available research, known players, visible foreign units and cities, production options, steps, attacks and strikes. Collecting wrappers remain available.
- Use `Simulator::validate` to check an order and `Simulator::execute` to apply it. Resolve pending captures before issuing another order. Check obligations before ending an activation.
- Branch with `Simulator::snapshot` and `Simulator::from_snapshot` for stock rules. `MatchRunner::snapshot` also includes NPC operations, multi-turn route hints and the policy RNG. Older JSON matches default to empty hints. Binary match snapshots require the same planner layout. Resume with `MatchRunner::from_snapshot` and supply major policies. Save any additional private policy state separately.
- [Gameplay and map draws](crates/c6-core/src/stock_rng.rs) use separate 32-bit seeds and XP2 16-bit bounds. Each roll advances once, including zero and singleton bounds. Saves retain each stream’s current seed and draw count. Native shuffles swap within the remaining suffix. Lua table shuffles remove each selection while preserving the remaining order. Policy choices use a separate stream.
- The in-memory board and remembered plots stay dense. JSON streams nonempty entries for sparse columns, stores terrain as numeric codes and rebuilds hex neighbors on load. The reader accepts the earlier dense arrays and named terrain.

## Command API

The command API and standalone JSON and bincode formats have changed. Wrap each former struct variant in its domain order. For example, a caller that used `Command::MoveUnit { unit, to }` now writes

```rust
use c6_sim::{Command, MovementOrder};

let command = Command::Movement(MovementOrder::MoveUnit { unit, to });
sim.validate(actor, &command)?;
let report = sim.execute(actor, command)?;
```

The [order modules](crates/c6-sim/src/engine/domains) pair each domain’s variants with validation and execution. Existing tuple variants and `Command::EndTurn` retain their Rust constructors. Regenerate old command logs before replay, including binary logs that use enum indices. Game and match snapshots keep their existing serialization.

## Navigation

The `navigation` example times single-threaded queries after warming the runtime on a fixed 84×54 board. It reports nanoseconds per query and sums the sizes of the returned paths or reachable sets. It includes the cost of collecting the compatibility APIs into vectors. First-query preparation and map construction are outside the measurements.

Use `PlayerView::spatial_queries()` to batch queries on a read-only observation. The batch borrows the snapshot and owns its scratch buffers. Reuse it across units and targets.

| Query | Result |
| --- | --- |
| `reach(unit, turns)` | Earliest legal stops over one or two activations, excluding the starting plot |
| `route(unit, goal)` | Planned steps through discovered territory, including friendly transit, turn boundaries and tunnel crossings |
| `route_with_hint(unit, goal, hint)` | Recheck a route from the next step onward. Use `None` for the nearest frontier. Search again unless the route attains the current lower bound. |
| `frontier(unit)` | Route to the first legal stop adjacent to undiscovered territory, empty if already there |
| `attack_origins(unit, mode, target, turns)` | Reachable firing or melee positions against a visible target, including the current plot when legal |
| `danger()` | Distinct visible hostile units, cities and defensible districts covering each discovered plot with their remaining attacks and movement |
| `next_turn_danger()` | Coverage after refilling movement and attacks. Use `take_next_turn_danger()` to keep the map while continuing route queries |

Simulation callers can use `movement::route` and `movement::tactical_reach` with a synchronized `SimRuntime`. The returned slices borrow reusable storage. Turn zero is the current activation. Movement is stored in Q8 with 256 units per point. A step with `can_stop == false` must be traversed before the turn ends. `exit_cost` is charged on the next step and cleared on refill.

`NavView::Actual` reads live terrain and occupants. `Observed` uses current visibility and remembered plots. Queued `MoveTo` uses `Explore`, which assumes flat land for land units and coast for ships beyond the frontier. It validates the next legal stop against live state and refreshes the player's observation before replanning a blocked leg. Callers with a planned leg can issue `MoveVia` to reuse its intermediate plots. It applies the same live checks and falls back to replanning if the route is blocked. The chosen waypoints survive a checkpoint. Changes to plots, districts, cities or diplomacy invalidate the route while preserving the destination.

The planner assumes static occupants and borders when estimating future turns. Equal-cost paths have a deterministic tie order. Sight tests compare rings 3–5 with a coordinate-based oracle across mixed terrain and wrapped edges. Exact stock path selection and sight parity remain unverified. Snapshot schema 73 supports JSON and bincode 1.3. National parks retain their founder for tourism after a transfer. Cities retain the era each building was built or repaired for yields that rise with age. It tracks permanent Government Plaza title grants, the most recent city capture and each city’s Royal Society contribution for the current turn. It records which plots have ever had woods planted, even after clearing. This keeps second-growth woods from granting old-growth Appeal or chop rewards. It stores unused promotion grants and Pilgrim charges awaiting a move beside a natural wonder. It preserves diplomatic visibility at deactivation, queued incidents, private reports, spy identities and citizen name usage. It retains ownership of all 53 stock wonders, permanent wonder amenities, citizen locks and yield preferences, team assignments, permanent alliances and unit counts for all 133 stock units. Player stockpile vectors include the expanded resource catalog with all 46 naturally distributed resources. City-state quests retain active objectives, pending completions and the previous completed quest for each pair. It records when each player last received a major war declaration or liberated a city. Regular World Congress sessions retain the agenda, active voter, private ballots and ongoing resolutions. Competition records preserve discussion votes, entrants, scores, rewards and favor history. Special sessions retain pending proposals, eligible voters, aid scores, hostile objectives, progress, rewards, shared borders and sight, participation and the last session turn. Snapshots also preserve prior holy-city majorities, historical envoy counts and the turn each major last calculated its score. It preserves the map random seed and draw count, city-state identities, ordered escort groups of up to four members with individual movement balances, unique unit eligibility across 192 unit IDs, unit arrival order, capture provenance, improvement ownership, construction order on neutral land, aircraft base assignments, city occupation grievances by observer, negotiated cession and return terms, and one-time revival rewards. Deal records identify captive spies, Great Works and cities in open offers. Proposed and active joint and third-party war agreements retain the target and casus belli. Each gifted city retains any pending decision to keep or liberate it. The snapshot also stores each player’s tribal village reward counts, relic identities, the global record of created relics, bilateral alliance progress, proposed and accepted delegations and embassies, proposed and active luxury shipments, war initiators and causes, denouncements, primary settlement regions, requests and promises about settlement, excavation, espionage and religious conversion, retribution eligibility, surprise, territorial and liberation war bonuses, the climate map size, fuel and carbon accounts including route emissions, deforestation history, climate phase and forecasts. Coastal data includes lowland elevations and designation order, flooded and submerged plots, damaged routes and scheduled ice loss. Disaster data preserves intensity, river discovery, volcano activity, event history, storm positions, direction and affected plots, drought areas and expiration turns, and plot fertility. It also includes the world era start turn, locked transition turn, era score threshold shifts, government tier and governor milestones, separate wonder reservations, nested player subsystems, power plant consumption, reactor age and accident history, unit fuel penalties, governor recovery timers, military observations, spy assignments, pending escape loot, outstanding city gold losses, district project yields, district damage turns, inherited Free City defenses, permanent holy-city locations, wartime conversion records and Q8 religious pressure with per-city initiation records. Research records preserve the generated Future Era nodes and each player’s repeat counts. Great Person records preserve the offers, claims, passes, previous recipients and spawned unit IDs, along with each player’s starting plot and recent point earnings. Scientist effects preserve retirement bonuses, early resource visibility and the Holy Site that generates Science from Faith adjacency. Merchant records preserve free luxury copies, incoming trade bonuses and the Bank with extra Great Work slots. Engineer records include city bonuses, district range and regional effects, and territory acquired through culture bombs. Military retirements preserve city loyalty, aerodrome capacity and unit experience bonuses. Archaeology records preserve historical locations, excavator assignments, pending choices, artifact provenance and foreign excavations. Great Work records preserve the building or wonder slot, creator, work identity, civilization of origin, creation turn and the history of works already created. Earlier schemas are rejected on load.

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
| Cities | Capture decisions, fractional loyalty, Free City rebellions and accessions, Bread and Circuses, governors, ages, production queues, reserved districts, pillage and repair |
| Economy | Strategic upkeep, fuel and regional power, shortages, bankruptcy, planting woods with Conservation, chopping, harvesting, trade and purchases |
| Movement | Swaps, four-class formations, directed costs, embarkation carry, canals, bridges, forts and tunnel routing |
| Combat | Corps and armies, fleets, siege support and Akkad wall damage, [land promotion effects, indirect fire and Amphibious](crates/c6-ai/tests/phase4/combat/land_promotions.rs), [naval, aircraft and Warrior Monk promotions](crates/c6-ai/tests/phase4/combat/naval_promotions.rs), [combat experience, Kabul, Wolin and shared Gilgamesh awards](crates/c6-ai/tests/phase4/combat/experience.rs), [Giant Death Robot upgrades and Jump](crates/c6-ai/tests/phase4/combat/robot.rs), embarked defense, city and district strikes, theological and air combat, fighter patrols, anti-air support, carriers, airstrips and forced rebasing, nuclear projects, delivery and fallout |
| Progression | Research, boosts, governments, policies, faith, beliefs, Great People, Great Work authorship and theming, relics, antiquity sites, shipwrecks, museum collections, parks, tourism and six victory checks |
| Diplomacy | War, peace, automatic alliance defense, city-state participation in suzerain wars, [Anshan, Ayutthaya, Kandy, Fez, Vatican City and Jerusalem](crates/c6-ai/tests/phase4/city_bonuses/religion.rs), [Kumasi, Singapore, Chinguetti, Hunza, Bandar Brunei, Venice and Mogadishu](crates/c6-ai/tests/phase4/city_bonuses/trade.rs), [Cardiff, Mexico City, Mohenjo-Daro, Nan Madol, Auckland, Muscat, Mitla and Antananarivo](crates/c6-ai/tests/phase4/city_bonuses/local.rs), [Geneva, Taruga, Johannesburg, Vilnius, Bologna, Brussels and Hong Kong](crates/c6-ai/tests/phase4/city_bonuses.rs), [Ngazargamu, Preslav and Valletta](crates/c6-ai/tests/phase4/combat/suzerains.rs), [first contact and eight city-state quests](crates/c6-sim/src/diplomacy/quests/tests.rs), [envoy tiers, Tamar, the Diplomatic Quarter and Kilwa](crates/c6-ai/tests/phase4/envoys.rs), levies, [delegations and embassies](crates/c6-ai/tests/phase4/missions.rs), timed deals, five alliance types, espionage, favor and Congress votes |
| World and AI | Duel Pangaea and Standard Continents, lakes, floodplains, volcanoes, natural wonders, weighted starts and minor homeland defense |
| Barbarians | Regional camp placement, land and naval tribe recruitment, scout reports, pillage scores, regrouping and city assault recruitment |

The catalog has 77 technologies, 61 civics, 133 units, 31 district entries, 80 buildings, 53 world wonders, 13 governments, 140 policies (plus five reserved IDs for cards removed in Gathering Storm), 145 promotions and 63 beliefs. [Lahore’s Nihang](crates/c6-ai/tests/phase4/combat/nihang.rs) has its own promotion tree, Faith cost that scales with research and empire-wide strength bonuses from military buildings. The leader roster has 45 choices across 41 civilizations. Counts include special and internal records.

### Checking Gathering Storm rules

For a rule change, check the Linux XP2 gameplay routine and the effective stock data after expansion updates and deletions. Add a focused scenario for the trigger and its boundary cases. The runtime rebuild checks detect cache drift. They cannot establish agreement with the original game.

| Rule | Reference to check | Regression tests |
| --- | --- | --- |
| Religion | City follower apportionment, majority ties, pressure changes and prophet placement | [Growth, removal, equal pressures and founding sites](crates/c6-ai/tests/phase4/faith/pressure.rs), [trade and relay order](crates/c6-ai/tests/phase4/faith/spread.rs), [belief choices](crates/c6-ai/tests/phase4/faith/beliefs.rs) and [Apostle promotions, Mont St Michel, Yerevan and Moksha](crates/c6-ai/tests/phase4/apostles.rs), [worship buildings and district purchases](crates/c6-ai/tests/phase4/worship.rs) |
| District projects | XP2 project overrides, production conversions, power dispatch and Great Person point escalation | [Project income, pressure, power, amenities and rewards](crates/c6-ai/tests/phase4/production/projects.rs) |
| Aztec | XP2 district production charges, base combat capture chance and owned luxury counts | [Montezuma, Eagle Warriors, Tlachtli and Military Engineers](crates/c6-ai/tests/phase4/aztec.rs) |
| Poland | XP2 military slot exchange, religious pressure on tile capture and forced retreat | [Jadwiga, Sukiennice, Fort and Winged Hussar](crates/c6-ai/tests/phase4/poland.rs) |
| Macedon | Captured district boosts, army healing, war weariness and military training | [Alexander, Hypaspist, Hetairoi and Basilikoi Paides](crates/c6-ai/tests/phase4/macedon.rs) |
| Mausoleum at Halicarnassus | Harbor placement, local Coast yields and Great Engineer charges | [Construction, recruitment and changing ownership](crates/c6-ai/tests/phase4/great_people/mausoleum.rs) |
| Jebel Barkal | Desert hill placement, regional Faith and six Iron per turn | [Regional range and stockpile](crates/c6-ai/tests/phase4/wonders.rs) |
| New Frontier wonders | Etemenanki wetlands, Statue of Zeus military grants, Torre de Belém overseas buildings and trade, Biosphère power and tourism | [Placement, effects and transfer](crates/c6-ai/tests/phase4/wonder_sites/frontier.rs) |
| Huey Teocalli | Lake shore placement, permanent host amenities and empire lake yields | [Lake counting and ownership](crates/c6-ai/tests/phase4/wonders.rs) |
| Persia | XP2 surprise war, occupied city loyalty, internal trade and road tiers | [Cyrus, Immortal and Pairidaeza](crates/c6-ai/tests/phase4/persia.rs) |
| Production | Build queue progress by type, Q8 multipliers, overflow and current unit prices | [Switches, repeat orders, bonus production and fractional progress](crates/c6-ai/tests/phase4/production.rs) |
| Corps, armies, fleets and armadas | Production, purchases, strategic reservations, Academy, Seaport and Ikanda discounts, formation unlocks and military deployment | [Formation orders](crates/c6-ai/tests/phase4/buildings/formations.rs) |
| Strategic resources | Build queue reservations, unit and project start costs, extraction, stockpile limits and [Black Marketeer, Raven King and healing access](crates/c6-ai/tests/phase4/production/strategic.rs) | [Purchases, upgrades, competing orders, fuel and storage](crates/c6-ai/tests/phase4/production/stockpile.rs) |
| Regional power | XP2 fuel priority, stock reservations, host and nearby city order, and Industrialist at the receiving city | [Dispatch, surplus, emissions and save recovery](crates/c6-ai/tests/phase4/production/dispatch.rs) |
| Building effects | River access, operating prerequisites, replacement exclusions, local and regional yields, training, amenities and tourism | [Construction, repair and local bonuses](crates/c6-ai/tests/phase4/buildings.rs) |
| Tourism | Work and park ownership, signed Appeal, improvement yields, technology and civic bonuses, and destination-era multipliers | [City and destination calculations, Ski Resort construction](crates/c6-ai/tests/phase4/culture/venues.rs) |
| World wonder construction | Clockwise legal plots via `PlayerView::iter_wonder_plots`, district condition and occupation, site clearing, water crossings and production salvage | [Reservation, rival construction and Panama connections](crates/c6-ai/tests/phase4/wonder_sites.rs) |
| Preserve | Culture bombs on vacant land, appeal-based housing, and Grove and Sanctuary yields for unimproved neighboring plots | [Placement, worker assignment, Forestry Management and park tourism](crates/c6-ai/tests/phase4/preserve.rs) |
| District placement | City build queue, terrain and improvement builders, canal connections and river floodplains | [Clearing, water access, dams and repairs](crates/c6-ai/tests/phase4/placement.rs) |
| District costs | Player district pricing, specialty counts, cost escalation and build queue repair progress | [Discount refresh, cost locks and repair rounding](crates/c6-ai/tests/phase4/district_cost.rs) |
| Citizens | District specialists use building slots. Workers can be locked to a plot, and automation considers food needs and favored or disfavored yields. | [Worker assignments and yields](crates/c6-ai/tests/phase4/citizens.rs) |
| City capture | City transfers, population after conquest and capital relocation | [Districts, buildings, Palace works and population](crates/c6-ai/tests/phase4/city_transfer.rs) |
| Loyalty and cultural transfers | `City::CulturalIdentity`, `Player::TurnManager`, `City::BuildQueue` and the expansion project tables | [Pressure, rejection, garrisons and Bread and Circuses](crates/c6-ai/tests/phase4/loyalty.rs) |
| Espionage | XP2 mission rolls, city sources, counterspies, heists, listening posts, breaches, sabotage, partisan recruitment and escape routes | [Assignments and promotions](crates/c6-ai/tests/phase4/espionage.rs), [partisans](crates/c6-ai/tests/phase4/espionage/partisans.rs) and [district missions, loot and police coverage](crates/c6-ai/tests/phase4/espionage/districts.rs) |
| Governors | XP2 governor assignments, establishment, influence and regional loyalty | [City effects and City-State postings](crates/c6-ai/tests/phase4/governors.rs), [Garrison Commander and Emissary](crates/c6-ai/tests/phase4/loyalty.rs) |
| Government Plaza | Permanent title grants, tier exclusions, empire bonuses and Royal Society project contributions | [Placement, combat, production and activation checks](crates/c6-ai/tests/phase4/buildings/plaza.rs) |
| Policy effects | XP2 policy and building effects, plot pricing, combat rewards and grievance decay | [Purchase, Great Person, combat and upgrade scenarios](crates/c6-ai/tests/phase4/policies.rs) |
| Policy availability | `Player::Culture` and the expansion policy and removal tables. Deleting a type also deletes the corresponding policy. | [Card removals, obsolescence and slots](crates/c6-ai/tests/phase4/policies.rs) |
| Concealed units | `Unit::Sight::Manager`, player visibility and the `CLASS_REVEAL_STEALTH` tags | [Observer domain and adjacency](crates/c6-ai/tests/phase4/sight.rs) |
| Pillaging | Unit pillage operations, combat and economic rules, and the district building selection routine | [Movement, target priority and reward rounding](crates/c6-ai/tests/phase4/pillage.rs) |
| Coastal raids | XP2 naval movement costs, civilian captures, pillage rewards and plot activation | [Raids, annexation and camp dispersal](crates/c6-ai/tests/phase4/coastal_raids.rs) |
| Camp dispersal | `UnitActivateImprovement`, `BARBARIAN_CAMP_GOLD_SCALING` and `LinearScaleFromDefaultHandicap` | [Unit entry, annexation and difficulty](crates/c6-ai/tests/phase4/camps.rs) |
| Climate | XP2 climate and Congress rules, resource consumption, Advanced Power Cells, Carbon Recapture and sea-level event thresholds | [Fuel use and mitigation](crates/c6-ai/tests/phase4/production/climate.rs) and [deforestation, warming and phase progression](crates/c6-sim/src/climate/tests.rs) |
| River floods and eruptions | XP2 event frequencies, first-occurrence and warming adjustments, volcano activation, Kilimanjaro, Vesuvius and the sea-level override | [Selection, damage, mitigation, fertility and save recovery](crates/c6-ai/tests/phase4/production/disasters.rs) |
| Storms and droughts | XP2 weather frequencies, origin selection, latitude winds, movement, damage, drought protection and fertility loss | [Weather effects, expiration and save recovery](crates/c6-ai/tests/phase4/production/weather.rs) |
| Nuclear power | XP2 reactor registration, aging, accident risk, fallout, repair, recommissioning, plant conversion and Climate Accords decommissioning | [Weighted selection, damage, ownership and project completion](crates/c6-ai/tests/phase4/production/reactors.rs) |
| Natural wonders | XP2 selection, wrapped footprints, sight, movement, defense, tile yields and city bonuses | [Shape and placement tests](crates/c6-sim/src/world/natural/tests.rs) and [gameplay effects](crates/c6-ai/tests/phase4/production/natural.rs) |
| Sea level | XP2 ice and lowland generation, phased flooding and submergence, Flood Barrier pricing, protection and drainage | [Map generation](crates/c6-sim/src/world/coast.rs) and [ice loss, infrastructure damage, evacuation and route repair](crates/c6-ai/tests/phase4/production/coast.rs) |
| World eras | XP2 era rules and tables. After 30 turns at standard speed, at least half of living majors must be ahead to start the ten-turn countdown. It starts automatically after 50 turns. Future is the final era. | [Transition timing, age thresholds, policy expiry and Congress](crates/c6-ai/tests/phase4/world_eras.rs) |
| Great People | The base game and Gathering Storm pool has 179 individuals. Computer seats recruit immediately on a claim. Human seats may recruit or pass. Gold or Faith patronage buys an unclaimed offer. All 21 Great Scientists, 21 Great Merchants and [18 Great Engineers](crates/c6-ai/tests/phase4/great_people/engineers.rs) have individual [activation requirements and effects](crates/c6-ai/tests/phase4/great_people/actions.rs). The [22 Great Generals and 20 Great Admirals](crates/c6-ai/tests/phase4/great_people/military.rs) grant nearby units combat and movement bonuses by era and class. Sun Tzu creates a Great Work of Writing. The other 41 have retirement actions. | [Claims, successors, map caps, patronage and project points](crates/c6-ai/tests/phase4/great_people.rs) |
| Research boosts | Gathering Storm has 126 Eureka and Inspiration rows, including 11 technologies with no automatic trigger. Research and government changes, construction, discoveries, combat, recruitment and other events check live conditions. | [Trigger coverage](crates/c6-rules/src/boosts.rs) and [gameplay tests](crates/c6-ai/tests/phase4/boosts.rs) |
| Future Era research | Each match rolls a shared tree of costs and prerequisites. A boost or one completed prerequisite reveals a node. Research requires all prerequisites. Repeated completions count toward score and add project production for Future Tech or diplomatic favor and governor titles for Future Civic. | [Generation, visibility, eligibility and save tests](crates/c6-ai/tests/phase4/future.rs) |
| Research and government moments | Technology and civic firsts count separately in each era. Each government tier scores once per player. Appointing every governor and fully promoting the first governor each earn one point. | [Era score, recruitment and restored history](crates/c6-ai/tests/phase4/history.rs) |
| Dedications | All twelve XP2 choices use world-era ranges. Normal and Dark Ages earn quest points. Golden and Heroic Ages grant bonuses, and Georgia also keeps the quests. | [Offers, scoring and bonuses](crates/c6-ai/tests/phase4/dedications.rs), [trade](crates/c6-ai/tests/phase4/trade.rs) and [spy missions](crates/c6-ai/tests/phase4/espionage.rs) |
| District defense and siege | XP2 garrison strength, wall damage, attack order, capture, siege healing, Steel, [Free City defenses and wall repairs](crates/c6-ai/tests/phase4/combat/urban.rs) | [Melee, naval fire, occupation and siege](crates/c6-ai/tests/phase4/combat/ground.rs) |
| Air bases | Military Engineer construction, neutral ownership, evacuation and capture | [Deployment](crates/c6-ai/tests/phase4/air/deployment.rs) and [airstrip ownership](crates/c6-ai/tests/phase4/air/strips.rs) |
| Air defense and nuclear weapons | XP2 support selection, garrison defenses, air pillage, delivery health checks, blast effects and end-turn radiation | [Fighters and anti-air support](crates/c6-ai/tests/phase4/air/defense.rs), [district and improvement strikes](crates/c6-ai/tests/phase4/air/sites.rs), [bombers, submarines and silos](crates/c6-ai/tests/phase4/weapons/delivery.rs) and [blast damage and cleanup](crates/c6-ai/tests/phase4/weapons/blast.rs) |
| Engineer operations | Tunnels install a free road or railroad. Repairs and improvement removal use movement and preserve charges. Route pillage leaves other improvements intact. | [Construction, maintenance and pillage](crates/c6-ai/tests/phase4/engineering.rs) |
| Engineer routes | Era-based roads cost one build charge. Steam Power selects railroads instead. Each rail segment consumes one iron and one coal without a charge. The plot owner supplies road tier bonuses. | [Legality, emissions, upgrades and rail connections](crates/c6-ai/tests/phase4/history/routes.rs) |
| Historic moments | The XP2 history dispatchers distinguish personal firsts, world firsts and repeatable events. Awards include combat victories, city transfers, first suzerainty, fuel-powered cities, flood protection, concerts and positive Diplomatic Victory resolutions. | [History and score thresholds](crates/c6-ai/tests/phase4/history.rs), [military](crates/c6-ai/tests/phase4/history/military.rs), [city transfers and levies](crates/c6-ai/tests/phase4/history/ownership.rs), [Space projects](crates/c6-ai/tests/phase4/space.rs), [weapons programs](crates/c6-ai/tests/phase4/weapons.rs), [parks](crates/c6-ai/tests/phase4/culture.rs), [religion](crates/c6-ai/tests/phase4/faith.rs) and [camp distance and era](crates/c6-ai/tests/phase4/minors.rs) |

Default self-play uses computer-controlled seats. Call `PlayerEdit::set_human_difficulty` through `WorldMut::player_mut` during setup for human camp rewards and the 5 base XP granted to human recon units entering tribal villages. Standard-speed camp rewards range from 65 gold on Settler to 30 on Deity. Prince and computer-controlled players receive 50.

### Fidelity limits

- Catalog coverage exceeds effect coverage. All 140 available policies have compiled effects. Some promotions, unique abilities, buildings and wonders have only their data, prerequisites or a subset of effects. The roster includes the core game, both expansions, Jayavarman VII, Gitarja and [John Curtin](crates/c6-ai/tests/phase4/australia.rs). Other leader packs remain incomplete.
- Historic moment records track score and eligibility. They omit timeline illustrations and narrative text. Great People retain their identities and charges. Art theming checks artwork subtype and creator identity.
- The regular World Congress draws two eligible resolutions every 30 turns from the Medieval Era and adds Diplomatic Victory from the Modern Era. Living majors vote before the first activation. Prior resolutions remain in effect until voting ends. Regular sessions also consider seven scored competitions. Special sessions cover disaster and military aid, conquest, city-state occupation, holy-city conversion, nuclear strikes and betrayal. [Hostile emergencies](crates/c6-ai/tests/phase4/congress/hostile.rs) track invitation rights, objectives, contributions and rewards. Alliances earn points each round and unlock bonuses at levels two and three. Progress survives expiration and renewal, including when partners later choose a different alliance type. Deals cover gold, recurring gold, favor, strategic resources, luxuries, borders, friendship, alliances, cities, captives, Great Works, peace terms and coordinated declarations of war. [Diplomatic intelligence](crates/c6-ai/tests/phase4/intelligence.rs) uses live access for combat and each observer’s last recorded contacts for diplomacy and espionage reports. Counterspies guard the city center or a chosen district and its neighbors. Surveillance extends protection across the city.
- [Tribal village entry](crates/c6-sim/src/movement/villages/tests.rs) covers all 22 positive-weight rewards for standard-speed Ancient starts. The two weighted draws and any follow-up selections use the engine’s gameplay RNG.
- The map generator places 34 natural wonders from the base game, both expansions, Khmer & Indonesia, Vikings, Australia and Maya & Gran Colombia. Eligible units retain permanent wonder abilities through upgrades and formation merges. The Bermuda Triangle can teleport formations to open ocean. Eyjafjallajökull erupts as a single event affecting both tiles’ neighbors. Generated floodplains occupy runs of four to ten eligible riverbank plots. Eruptions add volcanic soil and roll permanent yields. Disaster intensity defaults to Moderate and can be set through `WorldMut::edit_climate` on `disasters.intensity`. Ice melts as the climate advances. Coastal lowlands flood in phases II, III and V and submerge in phases IV, VI and VII respectively. Storm names use citizen list indices. [Stock starts](crates/c6-sim/src/world/starts.rs) use fertility regions, tiered biases and the Māori ocean lottery. Explicit unlisted grids retain custom setup. All stock profiles supply their climate map sizes. Unprofiled custom maps track emissions but need a stock `c6_state::climate::MapSize` set through `WorldMut::edit_climate` for warming and phase progression.
- Map generation places [46 natural resources](crates/c6-sim/src/world/resources/tests.rs) using the XP2 continent, latitude and bonus placement passes. `Simulator::new_stock_with_options` accepts sparse, standard, abundant or random resources. The [Pangaea and Continents terrain passes](crates/c6-sim/src/world/terrain/mod.rs) use native fractal and tectonic draws with configurable temperature, world age and sea level. Stock scripts stamp named continents by area, reshape their boundaries and distribute volcanoes. Hydrology still differs from the stock scripts. Stock profiles support standard, balanced and legendary starts through `MapOptions::starts`. Select arid, standard, wet or random rainfall using `MapOptions::rainfall`. [Feature generation](crates/c6-sim/src/world/features.rs) places vegetation and reefs before wonders, then oases and geothermal fissures.
- Heuristic self-play exercises only part of the command surface. See [scenario tests](crates/c6-ai/tests/phase4) and [invariant tests](crates/c6-ai/tests/invariants.rs) for the tested behavior.
