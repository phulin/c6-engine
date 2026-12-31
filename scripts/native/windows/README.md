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
digest. The importer checks the seed and count in each decoded save.

For a short run that stops after turn 55, keep the binary saves. The audit
requires the last record to be a complete save. No win is inferred.

```sh
run=artifacts/windows-xp2/standard-43
python3 -B scripts/native/windows/capture.py standard --seed 43 --routes-through 55 --output "$run"
python3 -B scripts/native/windows/audit.py --prefix "$run"
python3 -B scripts/native/windows/game.py "$run"
```

Omit `--routes-through` to record a complete game and run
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

## Import saves

The Rust example compares consecutive saves and their intervening requests.
The [replay design](replay.md) defines the checks and their limitations.

Use the recorded opening for map geometry, seats and rules. Each subsequent
snapshot is decoded from its own GameCore bytes. Save file and event index
identify a boundary. Standard 46 has a second save at turn 425. Keep the
generated JSONL private alongside the recording.

```sh
run=artifacts/windows-xp2/full-standard/seed-42
python3 -B scripts/native/windows/game.py "$run"
python3 -B scripts/native/windows/boundaries.py "$run" > "$run/boundaries.jsonl"
cargo run --release --locked -p c6-sim --example native_replay -- \
  "$run" "$run/boundaries.jsonl" > "$run/differences.jsonl"
```

To compare planned routes, collect a second game with the same seed. Use
a new output directory. The reader checks the ordered unit requests, the
draw history and every decoded boundary before associating the new paths
with the original recording. Inspect the output for error rows.

```sh
detail=target/native/new-detail-42
python3 -B scripts/native/windows/capture.py standard --seed 42 --routes-through 500 --output "$detail"
python3 -B scripts/native/windows/boundaries.py "$run" --detail "$detail" "$detail/aligned.jsonl" > "$detail/boundaries.jsonl"
target/release/examples/native_replay "$run" "$detail/boundaries.jsonl" "$detail/aligned.jsonl" > "$detail/differences.jsonl"
```

Differences and incomplete inputs produce a nonzero exit. A finished
comparison writes a final JSON object containing `summary` even if there
are differences. Run the private resynchronization test after building.

```sh
C6_STANDARD_42="$run" C6_NATIVE_REPLAY="$PWD/target/release/examples/native_replay" \
  python3 -B -m unittest discover -s scripts/native/windows -p 'test_*.py'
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
| Map | Terrain, features, resources, improvements, camps, villages, ownership, city assignment, roads, pillage, discovery and sight masks, named rivers and regions | Historical fog memory, climate, site history and sustained hazards |
| Cities | Position, population, district identity, type and completion, wonder sites | Wonder completion, buildings, citizens, queues, yields, culture, damage and occupation |
| Research | Technology and civic ownership, boosts, Q8 progress, queues and overflow | Grants, historical choices, era and policy effects |
| Units | Identity, type, location, HP, remaining moves and attacks, fortification, embarkation, military formation rank and build charges | Activity alone cannot recover an order. Promotions, escorts, other charges and movement modifiers are incomplete |
| Other systems | Contacts and wars, plus suzerain IDs in the decoded stream | Treaties, open borders, intelligence, religion, economy, trade, governors, great people, congress, barbarians and victory |

Unresolved state occupies storage in the partial GameState. The importer
reports these groups on every run. A field outside the recovered set cannot
certify a dependent order or count as a successful comparison.
