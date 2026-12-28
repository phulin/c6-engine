# Native XP2 replay checks

Run from the c6-engine root. Existing captures can be checked offline. Keep
private builds, game data, rules databases, traces and captures outside Git.

## Capture the README Duel

Only the designated Linux runner should start the original game. Use one
instance at a time. The launcher needs the local x86-64 host and dependencies,
Python 3, Git, Cargo, a C/C++ toolchain and sibling directories `c6-native-arena`,
`c6`, `c6-re` and `c6-assets-linux`. See the arena README for the pinned inputs.

```sh
python3 scripts/native/launch_duel.py --work ../c6-duel-private \
  --all-dlc --snapshot --trace-opening --tag first
```

Use a new sibling directory. The launcher clones the pinned arena there and
commits the fixture changes locally. Keep the clone intact, including the
`captures/` store behind artifact links. Reuse it with a new tag for a repeat.
Changing the fixture (including `--all-dlc` or `--trace-opening`) needs a fresh
clone. Add `--prepare-only` to check setup without playing.

The default horizon is one round. Both hotseat majors use external arena
controllers. Later choices can diverge from c6-engine's heuristic drivers.

## Compare the opening offline

```sh
run=../c6-duel-private/artifacts/first
python3 scripts/native/map_replay.py --installed "$run"
cargo run -p c6-sim --example opening_replay -- "$run/runtime.json"
```

The map check needs `--snapshot`. It compares starts and all 1,144 plots for
terrain, features, resources, river and cliff masks, and villages. It normalizes
mountain climate, lake features and floodplain variants. Omit `--installed`
to use the capture's pool membership and order. Pass multiple run directories
to compare repeats.
It also checks pre-action unit rosters in order (type, plot, HP, fortification
turns, Q8 movement, remaining attacks and charges) and visible and discovered
plots, including barbarians. Free Cities are excluded. Minor names in the map
report come from the simulator.

The RNG check needs `--trace-opening` (`--trace-rng` alone starts too late).
It checks the native bound sequence against the recorded all-DLC seed-one
Duel schedule and replays every result and state transition through
`StockRng`. It independently compares gameplay seed and call count after
neutral generation (905), generation with leaders (910) and simulator
construction (919), plus 16 first-impression rolls for the four player slots.
The checkpoints cannot detect every internal bound change. Subsequent draws
and complete game state are outside this comparison.

## Replay recorded CIVVIS controls

Each adapter reads selected polls from a sibling CIVVIS checkout and runs
a focused ignored Rust test. Use `--civvis PATH` for a different checkout.

```sh
python3 scripts/native/civvis_queue.py
python3 scripts/native/civvis_sight.py
python3 scripts/native/civvis_policy.py
```

These check paid production across queue edits, opening Settler and Warrior
sight, and Chiefdom policy changes respectively. They launch no original game.
