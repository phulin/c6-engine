# Six native AIs on Windows XP2

The private recordings under `artifacts/windows-xp2/` use the July 2024
Windows x64 GameCore XP2 FinalRelease DLL through Wine. Both use seed 42,
Small Pangaea (74 × 46), Prince, hotseat, six AI majors on separate teams,
nine city-states, free cities and barbarians. The majors in slot order are
America, Japan, Rome, China, Brazil and Scythia.

| Directory | Winning team | Victory | Turn | Saves | Major requests |
| --- | --- | --- | ---: | ---: | ---: |
| online-42 | 4 Brazil | Culture | 238 | 239 | 35,650 |
| standard-42 | 0 America | Diplomatic | 420 | 420 | 45,108 |

The map and starting units come from existing turn-one streams produced
by the Linux harness in `../c6-six-ai/artifacts/{native-detail,reference}/seed-42/`.
Only `state-000000.bin.gz` is used from each. The Windows DLL loads that
opening before the first AI decision, plays every seat through victory and
writes every recorded save. No Linux engine is launched or later state or
order imported. The two speeds share an opening scenario.

## Reproduce

Run from the repository root. Use Python 3.11+, Make, x86_64-w64-mingw32-gcc with zlib1.dll,
Wine64, the Windows installation under `../c6-assets`, and the sibling
`../c6-re` bootstrap (tested at `cd6565e7e76cabbff0ec59181887d14b00794e95`).
The launcher shares its existing `target/linux/mod-activation/probe.lock`
with other native runners. Windows readers can run together. To collect
several games concurrently in one worktree, use a distinct `--worker`
from 1 through 5 and a distinct output directory for each game. Each
worker has its own executable, Wine prefix and lock. The offline audit reads the pinned Windows DLL
and `../c6-re/artifacts/rules/run-1/gameplay.sqlite` to resolve names.
The SHA-256 pins are in `capture.py` and `audit.py`. Use fresh output paths
and allow several GB per game. Keep game data, logs and saves private.

```sh
python3 -B scripts/native/windows/capture.py online --output artifacts/windows-xp2/new-online
python3 -B scripts/native/windows/capture.py standard --output artifacts/windows-xp2/new-standard
```

The launcher builds a small host against the original bootstrap services.
It restores the seat configuration, loads the stream, reattaches scripts,
runs native jobs synchronously and pumps updates and loopback messages.
There is no app mod manager, UI, achievements or Hall of Fame. The host
checks AI status and team IDs and never submits an order or ends a turn.
The probes observe native method entry and unit returns on the host thread.
Addresses and layouts are specific to this build. Source lives here and
in the simulator test module. Build products and the Wine prefix live in
`target/win-xp2`.

### Vary the gameplay seed

Use `--seed` on Standard to change the random choices during play. All
runs start on the same map with the same six leaders. The host starts from
the pinned opening and advances the new seed by the 2,303 draws already
made at that point. The audit reconstructs the input and verifies its
digest. The simulator independently checks the seed and count in every save.

For a short run that stops after turn 55, keep the binary saves. The audit
requires the last record to be a complete save. No win is inferred.

```sh
run=artifacts/windows-xp2/standard-43
python3 -B scripts/native/windows/capture.py standard --seed 43 --routes-through 55 --output "$run"
python3 -B scripts/native/windows/audit.py --prefix "$run"
python3 -B scripts/native/windows/game.py "$run"
cargo run -p c6-sim --features native-replay --example windows_game -- "$run/game.jsonl"
```

A run that reaches the last of these saves stops with an error about the
missing victory. Omit `--routes-through` to record a complete game and run
the full audit automatically.

## Save compression

The Windows host writes each save directly to gzip. Sizes and SHA-256 hashes
refer to the original bytes. The Python tools accept raw saves, gzip saves,
and old indexes that still name a `.bin` after conversion. Use
`saves.read_save(path)` when inspecting a save from Python.

To convert completed recordings, run the following from the repository root.
Each original is deleted only after its gzip copy decompresses to exactly the
same bytes. The command skips previously converted saves and leaves indexes
unchanged. Keep active recordings outside the selected directories.

```sh
python3 -B scripts/native/windows/saves.py artifacts/windows-xp2/standard-42
python3 -B scripts/native/windows/test_saves.py
```

## Inspect a recording

```sh
run=artifacts/windows-xp2/standard-42
python3 -B scripts/native/windows/audit.py "$run"
python3 -B scripts/native/windows/reload.py "$run" -1
python3 -B scripts/native/windows/formations.py "$run"
grep -F '"event_index":580213,' "$run/units.jsonl"
C6_WINDOWS_UNITS="$PWD/$run/units.jsonl" cargo test -p c6-sim --lib windows_replay -- --include-ignored --nocapture
python3 -B scripts/native/windows/windows_test.py
```

Capture runs the audit automatically. Repeating it rebuilds the indexes.
Reload accepts a zero-based frame number, with -1 for the terminal frame.
It checks the digest, asks the Windows DLL to load that frame in isolation,
then compares the turn, winner, victory and shared unit fields.

* `summary.json` lists file hashes, seat and call counts, winner and the
  ordered frame index. `six.bin.gz` holds the opening. In these initial runs
  `inputs.json` also inventories a benchmark stream from bootstrap setup.
  The host reads only `six.bin.gz`.
* `state-NNNNNN.bin.gz` holds the full native GameCore stream at each turn
  boundary and at victory. Online reached victory during turn 238, so two
  frames share that turn. Use frame indices to step through a game.
* `trace.jsonl` is chronological. The zero-based `event_index` is the line
  number minus one. A `step` is a host update or message pump. Rows include
  frames, action entries, nested results, notifications, raw events and
  the victory footer. Frame rosters are reconstructed from every player's
  serialized Unit v28 table and checked against counts and live samples.
  The first host build sampled only part of each live roster in the raw
  `native.jsonl`. Use the audited trace for complete rosters.
* `actions.jsonl` indexes observed decisions including player, city and
  unit requests, production, policy slots, governors, diplomacy, religion,
  recruitment and research/civic events. The major request count covers
  operations and commands from owners 0–5. Other players are retained.
  Requests can nest, fail, be previews or leave the unit unchanged.
  Coverage follows the sites in `observe.h` and events in `audit.py`.
  All 80,758 major requests have a resolved type. The 11 requests with
  handler -1 and no type were from city-state slot 8.
  Inlined decisions can lack a distinct call. Preserve raw payloads and
  parameter wire bytes when using the decoded names, flags and targets.
* `units.jsonl` joins unit calls to their returns in return order.
  `event_index` identifies the call and `result_index` its return.
  A null `after` means the same owner and unit ID could no longer be found.
  An operation return can precede completion of queued work.
  `parent_action` links nested calls to their enclosing unit order.
  `tile` includes city centers and sites for wonders. The audit updates
  ownership between saves when a city appears or claims a plot.
  `bonuses` lists movement sources inferred independently of the observed
  maximum movement and the order's outcome.
* `turns.jsonl` joins adjacent save rosters by owner and full unit ID.
  The two frame indices and intervening unit call IDs link back to the trace.
  For idle upkeep, `parent_actions` identifies orders involving other units
  that may have moved this one.
  Missing endpoints represent births or removals. Use the original saves
  for city, economic and other state outside this projection.

## Replay from the opening

For Standard seed 42, use the latest complete Windows recording in
`artifacts/windows-xp2/full-standard/seed-42`. It includes trade terms, orders,
random draws and saves from one game. The Online recording is in
`artifacts/windows-xp2/draws-online`. The Rust simulator still stops before
victory in both games.

Run from the repository root. The first command after choosing the recording
prepares `game.jsonl` and checks the hash of every Windows save. You only need
to repeat it after changing how the recording is read.

```sh
run=artifacts/windows-xp2/full-standard/seed-42
python3 -B scripts/native/windows/game.py "$run"
cargo run -q -p c6-sim --features native-replay --example windows_game -- "$run/game.jsonl"
```

New captures also write `deals.jsonl`. The probe records working deals
after validation and before settlement, in the order the AI specified the
items. Python matches each proposal to the Windows confirmation event
(`01c9372d`). The confirmation identifies the enacting player. The working
deal can list the participants in either order, and each item specifies
its own payer and recipient. The recorder includes the item and parent IDs,
the serialized item parameters and the amount of gold, Diplomatic Favor or
resources. Item parameters preserve the traded object or target and any
agreement options before settlement. Settlement calls such as declaring war or
moving units when peace takes effect stay attached to the deal. Indexing
preserves these records and replay stops at unsupported effects.
Rust issues a proposal and a reply through the simulator.
A duration of zero denotes a single payment of gold, Diplomatic Favor
or strategic resources.
A 30-turn term covers luxury copies and recurring gold. A single offer can
include both forms of gold. Open borders uses the treaty duration. Missing
terms or other item types stop the replay when reached. For example,
on Standard turn 44 Scythia offered America open borders and five gold
per turn in exchange for salt. The simulator assigns the luxury, recalculates
amenities and completes Horseback Riding in time for the turn 49 order.

Windows reports a separate declaration of war for each city-state joining
its suzerain. For example, at Standard 195350 Brazil declared a surprise war
on Preslav. At 195360 the replay checks that Nazca already joined Brazil’s
war through the simulator’s diplomacy rules. At 359978 Brazil makes peace
with Preslav. The replay checks Nazca's response at 360001 against the
simulator's peace event. It issues only Brazil's command.

First contact can trigger repeated declarations in both directions.
At 377990 city-state 14 declared war on 7. At 378007 city-state 7
declared war on 14. Only the last initiator remains in the diplomatic
relationship. The replay checks each declaration against a separate
simulator event, allowing for nested calls to finish before the caller.

The older recordings lack `draws.txt`. Each line of that file records the
event number, previous seed, number of previous draws, upper bound, address
of the caller relative to the DLL, and its description. Python checks the
sequence against every save. Rust consumes the draws for AI choices at seven
identified locations. For example, at Standard event 327802 the AI selected
a religion at random (DLL offset `4eead9`). The replay consumes that draw
on the founding decision inside the Prophet's operation. The simulator
must generate the remaining draws itself.
The first save precedes the initial selection of Great People. The first
activation checks that the simulator made those nine draws.

[windows_game](../../../crates/c6-sim/examples/windows_game.rs) creates one
simulator from the opening. It reconstructs the map, players and starting
units for this particular scenario. It never reloads the simulator or resets
the random generator to a later save. Some parts of the starting position,
such as the leaders’ private agendas, have yet to be verified.
When an AI replaces a queued order, the simulator waits for that decision
before continuing the unit's route. It also lets a player choose policies
before cities count production.

The Windows AI sometimes chooses a civic without calling the method being
recorded. For seats 0 through 14 and the Free Cities (seat 62), Python
reads the pending choice at the next save, before that player's next
activation. If the simulator has no active choice, the replay issues
the order before ending the player's turn.
For example, a city-state chose Foreign Trade on Online turn 14 and
completed it on turn 15 without reporting any intermediate progress.
On Standard seed 44, seat 0 chose Military Tradition on turn 61 and
finished it on turn 62 without a progress report. The next choice,
Military Training, requires Military Tradition. On Standard seed 42 the
Free Cities chose four successive civics on turns 61 through 64 without
reporting progress, then chose Games and Recreation. Run `game.py` on the
current recording to include these choices in `game.jsonl`. The simulator
computes all progress, costs and completion itself.

The Windows AI orders troops privately. To recover the turn of the first
request, Python reads the outstanding requests for each camp from the next
save (Barbarian Instance v15). The replay buffers the barbarian activation
so a new request can trigger recruitment before the troops move.
On Standard turn 40, two warriors were available when the scout reported.
Both had moved by deactivation.
The simulator uses only the camp location of a changed request to decide
when to begin recruitment. It chooses the units and computes
when and where they appear. The check on those units uses the recorded
results. This is one place where the replay depends on information recorded
after an action. For example, the scout at (22, 27) reported to camp on
Standard turn 14, but its camp first ordered troops on turn 15.

The program checks the acting unit before and after an order. At each save
it checks the turn, the random generator, who owns each tile, the units
and each city's owner, location and population. The unit checks cover identity, type, position,
damage, moves, attacks, turns fortified, embarkation and activity. Where
available they also cover the next order and limits on moves and attacks.
A successful complete run requires the final save, winner, turn and kind of
victory. A mismatch, an unsupported order or a missing ending returns an error.
Use `C6_VERBOSE=1` to print commands, `C6_EVENTS=1` to print their effects
and `C6_ROUTES=1` to inspect candidate routes. Use `C6_CULTURE=1` for
progress on civics and `C6_SEARCH=1892,1146` for the tiles considered
while searching from plot 1892 to plot 1146.

These checks do not compare every internal value. They omit, for example,
treasury balances, every tile worked by a city and private AI plans. The
recording also includes notifications and calls made inside other orders.
The program treats those as effects. Some choices must be inferred from
events, such as canceling an unfinished move. Several orders can therefore
correspond to one command, or a rejected order can leave a unit unchanged.

For move, fortify and swap cancellations, `game.py` pairs
`UnitOperationDeactivated` with the next `UnitOperationsCleared` for the
same unit outside a request. Rebuild an older index with `game.py` if it
omits swap cancellations. Standard seed 46 event 235681 clears the horse
archer's swap before its next move.

A city bombardment names a city and a target plot. The replay checks
whether the city center can fire, then tries the city's districts in
order. At Standard event 346396 Pokrovka's center was four tiles from
the target, but its Encampment was two tiles away. The shot spent the
Encampment's attack and left the center's attack available.

The Standard opening test reads `full-standard/seed-42/game.jsonl` under
`artifacts/windows-xp2`. If absent, it looks in `trades/standard-42` and
then `draws-standard`. Older recordings may lack the Diplomatic Favor
amount needed on turn 86. To check Standard through the start of
turn 106, run

```sh
cargo test -p c6-sim --features native-replay --example windows_game -- --ignored windows_opening_standard
```

The normal command above always attempts the entire game.

### First differences in the two recordings

| Speed | Last save checked | Unit results checked before the difference | First order that differs |
| --- | ---: | ---: | --- |
| Online | Turn 22, event 57798 | 2,748 | At 61988 the older of two scouts in a city stayed in place in the simulator. Windows moved it one tile west. |
| Standard | Turn 106, event 378453 | 17,656 | At 383045 Windows reported a Warrior on a mission at (59, 32). The simulator left it awake. |

The counts include only orders with a recorded result for a unit. They
exclude checks on cities, ownership and random numbers. Each replay stops
at the first difference, so these counts say nothing about subsequent turns.

Examples from these games show why a difference can appear late.

* Online 48363. A warrior received an order to move to a tile occupied
  by an enemy. The order did not allow an attack. Windows kept the
  warrior in place even though it could have moved closer.
* Standard 55583. A scout could plan a route through a city it could
  no longer see. It still had to check whether it could enter each tile
  as the route unfolded.
* Standard 71555 and 74817. A settler with a tired guard could still ask
  for a route. It kept the order when a safe route existed for tomorrow,
  and dropped it when every exit was dangerous.
* Standard 78116. A builder cleared land and finished training a warrior.
  The warrior had to wait until the next turn to move.
* Standard 80811. Japan attacked inland from the coast. The bonus depends
  on the tile under attack. Windows and the simulator both deal 57 damage
  to the scout and 13 to the warrior.

* Online 36622. Choosing research finishes activating the barbarians.
  Counting available troops before then made units that moved on the
  previous turn appear busy. Two turns later an extra warrior appeared.
* Standard 51953. A horseman had one move left. Another unit left its
  path at 52419. Windows continued the order at 52873 without a new
  command from the player. The simulator now checks again at the end
  of the turn, using terrain the player knows.
* Online 46485. The first pair of coordinates in a trade request is
  the destination. In all 1,089 requests from the two games, the trader
  was at the second pair when the order began. Run `game.py` to read
  the correct coordinates from older traces.

### Investigate a route

The Windows saves can have an empty list of planned steps even when a
unit has a destination. This shorter run records the search while it
happens. Use a fresh directory. It stops after the requested turn with
no victory record. Its output is for diagnosis only.

```sh
C6_INSPECT_ACTION=25059 python3 -B scripts/native/windows/capture.py online --routes-through 13 --output artifacts/windows-xp2/check-rome
```

Set `C6_ROUTES_ONLY=1` for a shorter diagnostic that omits the duplicate
binary saves. Use `C6_INSPECT_ACTION` with the Rust example to print the
tiles around the moving unit at the same event.

In `routes.jsonl`, each `path` lists the destination first and the origin
last. The columns are x, y, turn starting at 1, remaining moves in 256ths
and cost so far. An `add` row for the chosen action also includes total
cost and the preceding tile in `from`. A `border` row lists the tied tiles before the DLL chooses one.
None of these diagnostics supply the route or the tile to the simulator.

* Online 25059. Windows charged 514304 for entering tile 1743. The
  simulator charged 513536 because it thought Rome owned that hill.
  On turn 11, a flood had made a different tile more productive.
  The opening lists floodplains separately from riverbanks. Using the
  floodplain order put tile 1816 back among the candidates for expansion.
  With the same random draw, Rome then claimed 1519 in both games.
* Standard seed 44, event 163153. The opening Feature component stores
  ordinary volcanoes in registration order. Sorting them by tile changed
  which volcano activated on turn 55. On turn 56, the eruption then hit
  six land tiles instead of five and consumed three extra fertility draws.
  Regenerate older `game.jsonl` files with `game.py` to include this registry.
* Standard 34896. A warrior with two moves tried to go from (67, 33)
  to (66, 29). Windows considered occupied tiles on the first turn
  but could not take another step from them. The simulator discarded
  them early and found a detour that incorrectly let it use the same
  tiles later. The search now remembers those blocked arrivals.

## Checks on individual steps

[The Rust replay](../../../crates/c6-sim/src/engine/turn/units/windows_replay.rs)
uses the stock simulator and maps XP2 unit types by key. It checks movement
and attack refresh, finish moves, skip, fortify and leaving formations
for on-map, unembarked major units with empty queues. A separate case
executes the public tactical FinishMoves command for city-states. Each
native refresh touches a single counter. The test projects that counter
from the simulator's combined refresh. A difference in the number of moves
or attacks now fails the test, even if every other field agrees.
The report counts rejected requests separately when the native state
stayed unchanged.

The audit reads terrain, city centers, alliances, suzerains, policy slots
and dedications from each save. During the turn it tracks changes in
ownership, unit positions, recruitment, promotions, upgrades, completed
wonders, Mathematics and Cybernetics. Policy events help distinguish
active cards from retracted cards still present in the slots. The simulator
calculates movement from these facts. It never uses the observed maximum
to supply a missing bonus.

The replay puts nearby generals, admirals, gurus and supply convoys
within range on a small board. For policies that depend on who owns
the plot, it recreates the relevant relationship using an alliance or
three envoys. The replay uses the diplomatic ties at the last save and
does not follow every diplomatic or terrain change during a turn.
The exit test gives the departing unit a passive escort. Only the issuer's
projected state is compared. These checks do not predict pathfinding,
combat or AI choices. See each run's `replay.log` for examples.

### Simulator fixes

* Online turn 57, event 227602. Rome's Legion leaves its formation on
  (39, 28). Its fortification falls from two to zero with sentry and all
  three moves intact. The simulator used to keep two. Windows
  `ExitFormation::Start` (RVA 0x65a3b0) places the new solo formation
  again. The simulator now reinserts just the departing unit and reapplies
  plot defense, including on forts. Online 296192 and 1194305 and Standard
  1332882 exercise the same rule.
* Online turn 16, event 35208. Kabul's fortified warrior spends both moves
  without changing activity. Its next save has the formation's moved flag
  set. The tactical command used to clear only the movement counter,
  leaving the unit eligible for first-step movement. Windows FinishMoves
  (RVA 0x3a3120) refreshes formation attributes. The simulator now shares
  that update with other movement-ending orders and leaves turn processing
  to the controller.
* `formations.py` checks the flag directly in Formation v1 for city-state
  finishes starting at full movement. It matches the next save by owner,
  location and full unit ID. All 145 Online and 185 Standard stable cases
  had the flag set. Each was a single-member formation. Another 19 cases
  changed again or disappeared before the save and were skipped.

### Replay inputs that affected the comparison

* Online turn 53, event 205243 needs Hannibal Barca recruited earlier
  in the same update. Japan's catapult gets three moves.
* Online turn 61, event 249800 follows Mathematics completion on turn 60.
  China's galley gets four moves.
* Standard turn 150, event 580213 involves a Heavy Chariot on wooded
  plains at (48, 13). Its two moves are full, so it gains fortification.
* Standard turn 161, event 628181 involves a Scythian horseman with
  four moves. Hannibal Barca, purchased at event 318530, moves into range
  at event 628154. The new maximum of five prevents an immediate fortify
  bonus.
* Online frame 524650 needs Monumentality for Scythia's builder. Standard
  frame 869598 needs the Commando promotion for China's Man-at-Arms.
* Online frame 1121975 puts Rome's spy on Brazilian land at (51, 20)
  with `POLICY_FUTURE_VICTORY_DOMINATION` active.

### Results from the two recordings

| Speed | Exact matches | Rejected with no native change | Moves or attacks differ | Other differences |
| --- | ---: | ---: | ---: | ---: |
| Online | 27,605 | 121 | 0 | 0 |
| Standard | 38,188 | 356 | 0 | 0 |

### What explained the 422 differences

These were 422 calls involving 70 units across the two games. All involved
moves. None involved attacks. Replaying the original 231 Online and 191
Standard calls with the missing facts restored gave 422 exact matches,
with zero exclusions. The existing simulator rules accounted for all of
them. The table counts each call once.

| Fact missing or wrong in the replay | Calls |
| --- | ---: |
| The unit stood in a city center | 122 |
| A policy depended on who owned the tile and their relationship to the player | 96 |
| A general was already nearby | 75 |
| Brazil had finished the Great Lighthouse | 71 |
| A supply convoy was nearby | 30 |
| A guru was nearby and the player had built Meenakshi Temple | 18 |
| The unit had Commando or Roadies | 6 |
| Two facts applied together | 4 |

* Standard event 190869. A Heavy Chariot on a hill gets three moves because
  the city center costs one move to enter. The plot's district ID and
  location match a District v15 record for a city center.
* Standard event 244182 places Sun Tzu at (40, 22) before the catapult
  at (39, 20) refreshes at 244228.
* Online event 620841 upgrades a Warrior with Commando. The replacement
  keeps Commando, spends its remaining movement and gets three moves at
  625907. A separate test exercises the actual upgrade command.
* Online event 874816 claims (52, 28) before the ship refreshes at
  874984. Logistics applies. At 1181030 Rome captures (30, 33) before
  the robot finishes moving. The tile no longer counts as foreign.
* Online event 1208793 reports the Great Lighthouse at 74 percent.
  The site is already on the map. Only event 1215523 reports completion,
  before Brazil's ships refresh on turn 225.

The private `artifacts/windows-xp2/422.csv` records both predictions
and the change from each corrected fact. Removing each new fact in
isolation reproduced the original gap, adding the effects together for
the four cases with two causes. To rerun these calls on their own,
use the saved subset from the same directory.

```sh
C6_WINDOWS_UNITS="$PWD/artifacts/windows-xp2/422.jsonl" cargo test -p c6-sim --lib replay_windows_units -- --ignored --nocapture
```

### Other observations

The 477 rejections were fortify requests for 406 Gurus, 70 Great Generals
and one Great Admiral, counted by attempt. The native snapshots show no
change. Keep the simulator's eligibility checks in place.

Of 2,752 adjacent-save idle upkeep cases, 2,717 matched. All 51 previous
in-place differences now match. The remaining 35 comprise 16 movements
during other orders (seven moves and nine swaps), 15 other displacements
(including 13 Great People) and four removals. The last 19 still need
attribution. These counts concern selected local transitions across
both games. They do not measure whole-state parity.

The save readers use field layouts from the sibling
`../c6/crates/c6-core/src/{map/plot.rs,player_culture.rs,game_eras.rs,unit.rs}`,
plus `player_districts.rs`, `player_influence.rs` and
`game_diplomatic_relations{,_wire}.rs` from the same directory. The
Windows streams use Eras v30 and DiplomaticRelations v16.

Adapted from `../c6-six-ai/native/arena.c` and its
`tools/native_trace/six_decisions.py`. Windows method names and locations
were adapted from [cru121's Civ6 GameCore reference](https://github.com/cru121/civ6-gamecore-reference/tree/5af389445118bed2bdebf7a8a42b219c8fba5175)
([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)) via the local
mirror and checked against the pinned build.

## Independent offline boundaries

Use the recorded opening for map geometry, seats and rules. Each subsequent
snapshot is decoded from its own GameCore bytes. Save file and event index
identify a boundary. Standard 46 has a second save at turn 425. Keep the
generated JSONL private alongside the recording.

```sh
run=artifacts/windows-xp2/full-standard/seed-42
python3 -B scripts/native/windows/boundaries.py "$run" > "$run/boundaries.jsonl"
cargo run -p c6-sim --features native-replay --example native_replay -- "$run" "$run/boundaries.jsonl"
```

The Python reader checks size and digest, unit table counts and handles,
district links, research vector ordering and the synchronized RNG cursor.
It reports an invalid file as an error row so the next save stays usable.
Use `--turn 200` for a single-turn import. The Rust loader rebuilds the
mapping from native owner and local ID to engine handles for every save.
It checks that placement preserves each city's location and population,
every tile's owner and city, and each live unit's position, damage, movement,
attacks, fortification and embarkation. These checks measure import fidelity.

| Component | Recovered | Unresolved or partial |
| --- | --- | --- |
| Scenario | Standard XP2 map, player slots, teams, leaders, difficulty, computer controllers, turn and gameplay RNG | Active controller, pending decisions, elimination and turn phase |
| Map | Terrain, features, resources, improvements, camps, villages, ownership and city assignment | Roads, map memory, visibility, climate, site history and sustained hazards |
| Cities | Position, population, district identity, type and completion, wonder sites | Wonder completion, buildings, citizens, queues, yields, culture, damage and occupation |
| Research | Technology and civic ownership, boosts, Q8 progress, queues and overflow | Grants, historical choices, era and policy effects |
| Units | Identity, type, location, HP, remaining moves and attacks, fortification, embarkation | Activity alone cannot recover an order. Promotions, formations, charges and movement modifiers are incomplete |
| Other systems | Suzerain IDs in the decoded stream | Diplomacy, intelligence, religion, economy, trade, governors, great people, congress, barbarians and victory |

Unresolved state occupies storage in the partial GameState. The importer
reports these groups on every run. A field outside the recovered set cannot
certify a dependent order or count as a successful comparison.

The replay needs at least two frames. It merges requests with unit calls in
return order. At each boundary it discards the previous simulation, including
all identity bindings. Damage, movement and attack setters use their recorded
inputs, including the observed allowance. These checks cannot certify the
allowance calculation. Skip, fortify and research use normal commands.
Deactivation completes pending unit orders. The next save checks the final
research selection and damage, movement, attacks and fortification still
attributable to checked calls. Gaps invalidate the corresponding comparisons.
Civic progress messages can also report inspirations or village rewards.

Counts are separate for requests, unit records and boundary fields.
Unknown means a missing dependency, unsupported means no translation,
and skipped includes records outside an intact interval. Divergences,
failed imports and empty comparisons fail the run after all intervals.
To test resynchronization with a corrupted result and save, run the Python
tests in this directory with C6_STANDARD_42 pointing at the recording and
C6_REPLAY at the built native_replay executable.
