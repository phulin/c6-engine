# Six native AIs on Windows XP2

The private recordings under `artifacts/windows-xp2/` use the July 2024
Windows x64 GameCore XP2 FinalRelease DLL through Wine. Standard games use
Small Pangaea (74 × 46), Prince, hotseat, six AI majors on separate teams,
nine city-states, free cities and barbarians. Each game starts with its
own map, gameplay stream and native player configuration.

For seeds 52–76, Windows GameCore generates the map, chooses city-states,
initializes the game and plays it through victory. Each game includes the
24 gameplay packs in `content.py`, including both expansions, the personas,
Julius Caesar and all six Leader Pass packs. Optional modes stay off.
The host supplies the major seats, seeds and settings. It stages the retail
Pangaea script with the Gathering Storm overrides and WorldCongress.lua.
GameCore registers its Lua libraries on the Windows Havok runtime.

| Seed | Major civilizations in seat order | Winner | Victory | Turn | Saves |
| --- | --- | --- | --- | ---: | ---: |
| 52 | America (Bull Moose), Korea, Australia, Macedon, Poland, Gran Colombia | Korea | Science | 480 | 481 |
| 53 | Egypt, Maya, Ethiopia, Mongolia, Gaul, Netherlands | Netherlands | Science | 436 | 437 |
| 54 | Norway, Vietnam, Zulu, Khmer, Portugal, Cree | Khmer | Culture | 401 | 402 |
| 55 | France, Babylon, Indonesia, Aztec, Byzantium, Georgia | Babylon | Science | 455 | 456 |
| 56 | America (Rough Rider), China, Nubia, Persia, Mapuche, Scotland | China | Diplomatic | 473 | 474 |
| 57 | Rome, India, Sweden, Egypt, Sumeria, Japan | Rome | Science | 430 | 430 |
| 58 | Russia, Greece (Gorgo), Brazil, Hungary, Canada, Spain | Canada | Diplomatic | 452 | 453 |
| 59 | Arabia, Germany, England, Māori, Scythia, Kongo | Arabia | Diplomatic | 443 | 443 |
| 60 | Ottomans, Mali, Phoenicia, China, France (Eleanor), Greece (Pericles) | Greece | Diplomatic | 430 | 431 |
| 61 | England (Eleanor), France, Norway, Inca, Korea, Gran Colombia | Korea | Diplomatic | 430 | 431 |
| 62 | India (Chandragupta), Canada, Macedon, Sweden, Phoenicia, Vietnam | Macedon | Science | 446 | 447 |
| 63 | Korea, Ethiopia, Portugal, Rome, Spain, Aztec | Korea | Science | 463 | 463 |
| 64 | Mongolia (Kublai Khan), Brazil, Greece (Gorgo), Scotland, Australia, Kongo | Brazil | Diplomatic | 477 | 478 |
| 65 | Hungary, Arabia, Zulu, Netherlands, Japan, France (Magnificence) | Netherlands | Science | 455 | 456 |
| 66 | Georgia, Gran Colombia, Māori, Poland, Egypt (Ramses), Babylon | Gran Colombia | Science | 452 | 453 |
| 67 | Persia, Canada, Japan, Vietnam, Scythia, Brazil | Canada | Diplomatic | 361 | 362 |
| 68 | Khmer, Egypt, Hungary, Russia, England, Maya | Maya | Science | 458 | 459 |
| 69 | Indonesia, Rome, Gaul, America (Rough Rider), Spain, China (Kublai Khan) | Gaul | Science | 479 | 480 |
| 70 | Germany, Ethiopia, Korea (Sejong), Greece (Pericles), Mali, Māori | Germany | Score | 501 | 501 |
| 71 | Inca, Sweden, Zulu, France (Eleanor), Norway (Varangian), Georgia | Norway | Culture | 341 | 342 |
| 72 | Aztec, Netherlands, Portugal, Poland, Macedon, Cree | Cree | Culture | 383 | 383 |
| 73 | India (Chandragupta), Sumeria, Kongo, Australia, Scotland, Mongolia | Mongolia | Diplomatic | 422 | 423 |
| 74 | Arabia, Nubia, Byzantium, Ottomans, Phoenicia, Mapuche | Nubia | Diplomatic | 482 | 483 |
| 75 | Gran Colombia, Babylon, France, England (Eleanor), Korea, Greece (Gorgo) | Babylon | Diplomatic | 452 | 453 |
| 76 | Egypt (Ramses), America (Bull Moose), China, Norway, Spain, Russia | China | Diplomatic | 423 | 423 |

The host pins the standard database actions and file ordering. It supplies
full content allowances. It does not run the front-end mod manager. See
`inputs.json` for ordered files and hashes and `opening.json` for script
hashes. Each recording includes its Windows configuration and gameplay
databases for decoding save arrays and numerical IDs. The older seeds 47–51
used only Base and Expansion2 and used a different opening procedure.

## Reproduce

Run from the repository root. Use Python 3.11+, Make, x86_64-w64-mingw32-gcc with zlib1.dll,
Wine64, the Windows installation under `../c6-assets`, and the sibling
`../c6-re` bootstrap (tested at `cd6565e7e76cabbff0ec59181887d14b00794e95`).
The launcher shares its existing `target/linux/mod-activation/probe.lock`
with other native runners. Windows readers can run together. To collect
several games concurrently in one worktree, use a distinct `--worker`
from 1 through 5 and a distinct output directory for each game. Each
worker has its own executable, Wine prefix and lock. The offline audit reads the pinned Windows DLL
and the captured `gameplay.sqlite` to resolve names.
The SHA-256 pins are in `capture.py` and `audit.py`. Use fresh output paths
and allow several GB per game. Keep game data, logs and saves private.

Launch one batch of five games concurrently. Set `first=52` for the original batch.

```bash
tools=scripts/native/windows
first=72
for ((seed=first; seed<first+5; ++seed)); do
  python3 -B "$tools/capture.py" standard --worker "$((seed-first+1))" \
    --seed "$seed" --routes-through 500 \
    --output "artifacts/windows-xp2/installed/seed-$seed" &
done
wait
```

The launcher builds a small host against the original bootstrap services.
It runs native jobs synchronously and pumps updates and loopback messages.
There is no app mod manager, UI, achievements or Hall of Fame. The host
checks AI status and team IDs and never submits an order or ends a turn.
The probes observe native method entry and unit returns on the host thread.
Addresses and layouts are specific to this build. Build products and
the Wine prefixes live in `target/win-xp2`.

Use `--routes-through 500` for a complete Standard game with path copies.
A shorter diagnostic capture stops at the first save past the requested
turn. Use `audit.py --prefix` on that directory before extracting the
game stream. A diagnostic prefix cannot establish victory.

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
python3 -B scripts/native/windows/saves.py artifacts/windows-xp2/installed/seed-52
python3 -B scripts/native/windows/test_saves.py
```

## Inspect a recording

```sh
run=artifacts/windows-xp2/installed/seed-52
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
  ordered frame index. `state-000000.bin.gz` holds the opening. `seats.tsv` records
  the resolved player configuration. `opening.json` records both seeds and the
  digest of the uncompressed opening.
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
* `origins.jsonl` records calls in execution order. Its `event_index` is the
  next raw event number. Several decisions or draws can precede the same
  event. Draws also carry the pre-draw count. `callers` lists up to 16
  GameCore-relative return addresses, innermost first, for the pinned DLL.
  `parent_action` identifies an enclosing unit call. `controller` marks
  entry to AI activation. `policy_review` records the triggering civic
  (−1 for a review without a civic). `next_civic` records CultureAi's
  selection immediately before the queue write, including random fallback.
  [observe.h](observe.h) opens a numbered `scope` for each policy review,
  technology addition, religion creation and belief choice. `parent` gives
  the enclosing scope, with zero at the top level. `reaction_end` closes
  each call, including calls that issued no orders.
  `offer_delegation` and `offer_embassy` precede the host AI's decision.
  `mission_reply` gives the host, sender and response (1 accepts, 2 declines).
  This file leaves the original event numbering and save stream intact.
* `actions.jsonl` indexes observed decisions including player, city and
  unit requests, production, policy slots, governors, diplomacy, religion,
  recruitment and research/civic events. The major request count covers
  operations and commands from owners 0–5. Other players are retained.
  Requests can nest, fail, be previews or leave the unit unchanged.
  Coverage follows the sites in `observe.h` and events in `audit.py`.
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

Version 2 needs `origins.jsonl` with explicit reaction boundaries. Older
captures without those probes need a new native recording pass. Running
`game.py` alone cannot recover the call boundaries. The converter reads the
local XP2 sources under `../c6-decomp/src/GameCore` to classify draw descriptions.
The compiled simulation and replay reader have no source-tree dependency.

For continuous comparison, load turn one and replay in order. The first
difference ends the run. A save is a checkpoint and never resets the
simulator. See the [comparison design](replay.md) for limitations.

```sh
run=artifacts/windows-xp2/installed/seed-52
python3 -B scripts/native/windows/game.py "$run"
python3 -B scripts/native/windows/boundaries.py "$run" > "$run/boundaries.jsonl"
cargo build --release --locked -p c6-ai --example native_replay
target/release/examples/native_replay --compile "$run"
target/release/examples/native_replay --from-start "$run"
```

For isolated diagnostics, compare consecutive saves separately. Use
the route copies from the same run so the action indices match. The
last line of a finished interval comparison contains the summary.
Differences and incomplete inputs produce a nonzero exit.

```sh
target/release/examples/native_replay "$run" "$run/boundaries.jsonl" "$run/routes.jsonl" > "$run/differences.jsonl"
C6_STANDARD_52=artifacts/windows-xp2/installed/seed-52 C6_NATIVE_REPLAY="$PWD/target/release/examples/native_replay" \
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
