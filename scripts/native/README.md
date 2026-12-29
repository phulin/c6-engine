# Native XP2 replay checks

Run from the c6-engine root. Existing captures can be checked offline. Keep
private builds, game data, rules databases, traces and captures outside Git.

## Six native AIs on Windows XP2

See [Windows capture and simulator replay](windows/README.md) for the 2024
DLL, full-game seed 42 recordings, saved states and action indexes.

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

For a second fixture where Rome and China both settle in place on turn one,
use a separate clone.

```sh
python3 scripts/native/launch_duel.py --work ../c6-replay-found \
  --tag capitals-a --all-dlc --trace-opening --trace-identities --trace-orders \
  --snapshot --rounds 20 --build-cache ccache --found-capitals
```

`--found-capitals` keeps the external policy draw for each major's first unit
order but selects the legal `found_city` option instead. The fixture fails if
that choice is missing. The policy selects all subsequent orders normally.
Use `run=../c6-replay-found/artifacts/capitals-a` for the checks below.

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

## Replay bounded major orders

Capture in a fresh work directory with the same flags as above plus
`--trace-identities --trace-orders`. Set `run` to the capture directory.

```sh
cargo run -q -p c6-ai --example order_replay -- "$run/runtime.json" > "$run/replay.log"
python3 scripts/native/order_replay_stats.py "$run" "$run/replay.log"
python3 scripts/native/order_audit.py "$run" "$run/replay.log"
```

The Rust example submits recorded orders to two human Prince seats and runs
the simulator's NPCs independently. RNG checkpoint drift returns a nonzero
exit status but permits further comparisons until an order or roster mismatch.
Use the original userdata logs for Player_Stats.csv. XP2 takes this sample
between player income and city processing. The opening comparison uses the
incoming seat's pre-activation city state and yields, and post-activation
balances and unlock counts. Changes during player processing can affect this
comparison. Free Cities and barbarians are excluded from these statistics.

To catch transient unit and sight differences, supply one capture directory
per completed round in ascending order. For example, in Bash with two capture
roots and a 20-round final run, use

```sh
a=../c6-replay-slot1-orders/artifacts
b=../c6-replay-order-policies/artifacts
python3 scripts/native/order_audit.py --rounds "$b"/scout-t1 "$a"/scout-t{2..4} \
  "$a"/orders-a "$a"/scout-t{6..8} "$b"/scout-t9 "$a"/scout-t{10..14} \
  "$b"/scout-t15 "$a"/scout-t16 "$b"/scout-t{17..19} "$b"/policies-a
```

The last capture drives one replay. Each earlier opening map, order sequence
(including policies and draw markers), roster counts, RNG trace and half-turn
boundaries must match its prefix. Round N compares the native after snapshot
with all four seats after NPC upkeep, at seat zero's activation on turn N+1.
The audit reports first differences separately for units, visible plots and
discovered plots. RNG drift still fails the command even if these fields agree.

Add `--combat` to `--rounds` to compare the opening Duel's unit attacks in
order against the final run's userdata CombatLog.csv. Each check uses owner,
local unit or district slot, type, base strength, modifier and actual damage received by
each participant. Strength comes from the pre-command forecast. Damage and
target plot come from the resolved event. The native log omits coordinates,
so this check uses the preceding snapshot for a defender yet to act and
the last actual unit order for an earlier major. This assumes no intervening
displacement. For unit attacks on city centers the target comes from the
surviving district in that round's snapshot. The check also compares each
major and minor center's garrison damage, outer defense damage and last hit
turn after every round. Earlier NPC unit defenders, captured centers and
other district exchanges are unsupported.

## Replay recorded CIVVIS controls

Each adapter reads selected polls from a sibling CIVVIS checkout and runs
a focused ignored Rust test. Use `--civvis PATH` for a different checkout.

```sh
python3 scripts/native/civvis_queue.py
python3 scripts/native/civvis_sight.py
python3 scripts/native/civvis_policy.py
python3 scripts/native/civvis_upgrade.py
```

These check paid production across queue edits, opening Settler and Warrior
sight, Chiefdom policy changes and unit upgrades. They launch no original game.

## Compare city production

Use the final capture's userdata logs and any earlier snapshots in ascending
order. For example, for the two-capital opening run

```sh
c=../c6-replay-found/artifacts
C6_AUDIT_BUILDS=1 cargo run -q -p c6-ai --example order_replay -- "$c/capitals-a/runtime.json" > replay.log
python3 -B scripts/native/build_replay.py replay.log "$c"/capitals-t{8,9,12,16,17} "$c"/capitals-a
```

For the scout replay, use the same capture list as `order_audit.py --rounds`
above and generate the log with `policies-a/runtime.json`. The final
City_BuildQueue.csv checks ordered credits, costs, completion and overflow
at the log's one-decimal precision. Each snapshot checks the queue, all unit
and building progress including suspended work, overflow at full Q8
precision and commissioned buildings. Earlier orders must match the final
prefix. This supports the opening Duel with at most one city per seat and
one queued unit or building per city.
