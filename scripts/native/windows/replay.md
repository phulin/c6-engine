# Offline XP2 replay design

The [import-only example](../../../crates/c6-sim/examples/native_replay.rs)
reads private recordings using the [import instructions](README.md#import-saves).
It checks that each decoded save can populate a partial `GameState`. It does
not execute commands. The [field inventory](README.md#import-saves) lists
what the importer can recover.

## One independent interval per pair of saves

1. Index saves by recording, step and event index. Turn numbers can repeat,
   including the last two saves of Standard seed 46. Verify size, digest,
   rules, map and seat mapping before decoding.
2. Import save N. Rebuild native identities from the owner and full local
   ID, including its allocation serial. Bind cities, districts, units and
   their references in this save's namespace. Restore the gameplay RNG
   seed and call count. The opening supplies static setup only.
3. Translate the recorded requests between the two event indices into
   ordinary commands. The runner supplies external controller choices
   and checks their RNG positions. Simulation draws come from executing
   the commands. Keep this translation and all diagnostics outside the engine.
4. Compare the predicted state with an independent decode of N+1.
   Join entities by native identity and report births, removals and changes.
   Check ownership, city populations, unit counters, research and the RNG
   cursor wherever their inputs are known. Preserve native precision and
   compare at the correct phase of activation.
5. Discard the simulation and all bindings. Start the next interval from
   the real N+1, even after an error. A corrupt save breaks both adjacent
   intervals. Never join across it or infer an input from the expected result.

## Unknown inputs

GameState needs concrete storage even when the reader cannot recover a
field. Keep validity information alongside the imported state. For example,
an empty production queue and an undecoded queue have different meanings.
Until visibility, diplomacy and pending orders are recovered, a move that
depends on them cannot certify a route. Track dependencies per action and
invalidate affected fields after unsupported actions. Independent checks
can continue. Avoid adding verification state or callbacks to live matches.

## Individual unit calls

Use `units.jsonl` for calls inside a turn. Match event and result indices,
including nested operations. Reconstruct the before image, execute the
operation and compare the outputs it owns. A recorded maximum movement
allowance can test a counter reset. It provides no evidence for the
calculation of that allowance. Likewise, a civic progress message can mean
an inspiration, a village reward or ordinary progress.

Check activation boundaries carefully. A fortify order can advance again
during deactivation. A trader can reveal terrain and consume draws before
settlement. An external controller can change policies before faith or
between growth and loyalty. Civilian routes can use the danger map from
the start of activation even after an enemy dies.

## Acceptance checks for a future implementation

* Report seed, turn, event, entity, field, expected and actual values.
  Separate compared, divergent, unknown, unsupported and skipped counts
  for commands, unit calls, draws and save fields. Reject empty comparisons.
* Corrupt an action result and a later save field in a temporary copy.
  Require both diagnostics and a successful check in the following interval.
* Account for all five private Standard recordings, seeds 42–46. The current
  corpus has 1,858 saves, 1,853 intervals and 1,466,700 unit records.
* Compare coverage with the retired continuous runner at commit
  `fc2c3a08`. Its first divergences were on turns 107, 80, 88, 89 and 89
  respectively. Those are reference points for an audit, never pass criteria.
