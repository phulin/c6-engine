# Comparing native XP2 recordings

The [example](../../../crates/c6-ai/examples/native_replay.rs) runs outside
the simulation. See [recording and import instructions](README.md#import-saves).
All inputs and reports are private. No replay mode, event queue or verification
callbacks run in a normal game.

## Compiling a recording

Run `native_replay --compile RUN` once after generating `game.jsonl` and
`boundaries.jsonl`. This writes `RUN/game.c6replay`. Keep the JSONL inputs
and recompile when the inputs or the archive schema change. The archive
is a disposable local file for the current build. Keep it private with
the recording. Conversion publishes by rename, so active readers can
finish using the previous version. Never modify a mapped file in place.

`--from-start` accepts the directory or the archive itself. It maps and
validates the archive once. It reads the opening, ordered events and
checkpoint arrays directly from that mapping. Each checkpoint indexes
the frame by row, turn and player step. Row order matters because multiple
events may share a native event index. Controller calls use the same cursor
as the driver. They can pass over observations to find a requested input,
leaving the observation indices for the driver to check on return.

The separate interval diagnostic still uses JSONL so it can inspect raw,
incomplete and deliberately modified saves independently.

## Continuous comparison

`--from-start` initializes the simulator once from the recorded map, leaders,
city-states, starting locations and synchronized random cursor. It follows
the request stream in order and stops on the first unsupported request,
command error or checked difference. It compares unit samples and save
boundaries against the running game. Windows can retain dead or spent units
off the map until roster cleanup. A previously bound departing unit must
already be absent from the simulation. Spent units also require a prior
binding. Spies have a separate lifecycle.

Two checks have narrower scope than an ordinary operation.

- Windows can still move a reinforcement after merging it into a corps.
  The runner checks that move against an isolated copy of the last live
  formation. The ongoing game keeps the reinforcement consumed.
- During conquest or annexation, removing visiting governors can change the
  suzerain and trigger war or peace requests. Windows records a declaration
  before checking whether it can succeed. The runner checks that the defeated
  city-state has no cities, suzerain or wars when the command finishes.
  It cannot establish which temporary requests succeeded inside the command.

Windows records barbarian unit requests but omits AI decisions such as
notifying an outpost or recruiting a raid. At controller entry the runner
uses the NPC scheduler and the simulated scouts, armies and camps to issue
these orders. It checks outstanding recruit classes against each save.
These decisions are reconstructed. Their timing can differ when a native
tree issues unit orders between decisions or an escort takes a slot.

Passing a prefix establishes agreement only for the fields checked there.

### Finding the first state difference

Use a new private trace path for each run. The trace stays usable when the
action comparison stops early. Run the second command even if the first
reports a divergence.

```sh
target/debug/examples/native_replay --from-start "$run" --trace-state "$trace"
python3 scripts/native/windows/compare_state.py "$run" "$trace"
```

The offline comparison prints one JSON array per difference, in save order.
The fields are the save file, field name, subject, Windows value and simulator
value. Workers are keyed by city center plot and include repeated specialist
slots. Shore exemptions use the native owner and unit ID for bound units.
Danger uses the recorded activation turn, owner and plot. The simulator takes
that snapshot before resuming orders. Windows stores the map in the next save.
Only activations followed by a recorded save can be compared.

These extra comparisons are diagnostic. They do not change the replay result.
A different influence score may have no effect on a route that only checks
whether the score is positive.

## Reading the version 2 timeline

`game.py` joins the raw trace, the controller probes in `origins.jsonl` and
`draws.txt` into `game.jsonl`. The header keeps the native schema and sets
`replay_version` to 2. Preserve file order for ties. Each probe uses the
index of the next raw event. A draw, controller input and report can all
have the same index. A host `step` can contain several decisions.

| Phase marker | What has happened |
| --- | --- |
| `selected` | The roster has selected a player. Income has yet to run. |
| `activate` | Opening processing starts. A civic can complete during culture income. |
| `controller` | Native AI activation begins after city processing and unit refresh. |
| `ready` | AI activation has returned. The controller can already have issued orders. |
| `deactivate` | Closing automation starts. A queued order can still execute. |
| `closed` | The player has finished. World processing can run before the next selection. |

The simulator's `step` stops at `Phase::Starting`. Ordinary `execute` continues
through `activate_selected`. In the five Standard games, intermediate saves
occur immediately after seat 1 is selected. Check the save before opening
seat 1. The first player has already opened when `from_map` returns.

A `congress` row carries individual ballots after the AI has made its draws.
XP2 keeps vote counts, options and per-player targets in the next save.
Emergency and competition discussions store signed votes. Only discussions
activated on the voting turn belong to that session. The
runner submits the votes against its own agenda and resolves the session
in the simulator. The save also contains the winner, which the extractor
skips. Default votes and explicit votes are indistinguishable in that save.

The two favor calls for a paid diplomatic warning locate the request and
reply in the trace. The next save identifies the promise, the other player
and whether they agreed. Both players issue ordinary diplomacy orders.
The simulator calculates favor and grievances.

The city attack packet omits the district argument. The combat record
identifies the firing plot. The extractor checks the attacker and target
coordinates against the request before passing the firing plot to the runner.

An `action` is a request to a native handler. It can be declined or queued.
For a `player_operation`, `processed_at` identifies the matching native
report (059d6cc2) by step, player and operation hash. A null value means
the operation had no execution report. Nested calls are `effect` records
linked by `parent_action`. An appointment and its base promotion therefore
consume one governor title.

`Economic::PayOffTribes` requests bribes in Standard games with clans
disabled. The runner submits the order and checks its rejection.

A unit `result` identifies the request, direct Start calls and the state on
return. `effect` marks automatic movement exhaustion during opening, closing or
world processing. Compare the return without issuing another command.
`clear` denotes a matched operation deactivation and queue clear outside
a unit request. It records the observed change. It does not identify the
caller that initiated the cancellation.

The five Standard captures (52–56) include 204 requests with handler
`-1`, hash zero, no parameters and no append flag. XP2's
`Unit::Operations::Manager::Add` clears a replacement queue before handler
lookup. In 198 cases the queue was empty. In six cases this cancelled a
move (handler 19). The runner checks the old queue, applies any cancellation
and compares the resulting queue, operation starts and unit counters.
Other unknown requests still stop continuous comparison.

The runner submits each replacement once through `submit_operation`.
The simulator deactivates the previous operation, including the movement
cost of clearing a trader's dispatch. An accepted request can start,
stay pending or be discarded. The runner compares the simulator's start
flag to the recorded Start calls. If nothing started, it also compares
the queue length and front handler. A unit can remain on sentry duty
after its operation completes. Appended requests are unsupported and stop
continuous comparison.

Spies use player-local agent slots in the simulator. The runner binds a
native ID at an unambiguous post, retires IDs as units disappear, and
resolves escape choices against that player's bindings. It checks post,
damage, spent movement, level and promotions. The simulator has no separate
spy XP balance or exact remaining movement counter. A declined spy operation
must have no Start and identical before and after records.

`work_created` projects event `1a71e9f0`. Regenerate `game.jsonl` with
`game.py` for captures projected before this record was added. The runner
binds the global list index to a unique simulated work at the recorded
city and venue, checking the creator when supplied. `MOVE_GREAT_WORK`
names that index and a destination slot. It must find the work at the
specified source even if an earlier transfer changed its slot.

`offer_delegation` and `offer_embassy` record the sender's proposal.
The host answers with `mission_reply` before the sender's treasury check.
The reply belongs to the host even though the sender is still active.
Both records can share an event index. The simulator asks the host's
controller for the reply while processing the offer. The later
`delegation` or `embassy` effect checks the resulting relationship.
A refusal produces no setter call. Captures likewise request a disposition
from the recorded controller during the capturing action.

The driver and recorded controller read one chronological stream.
`review` opens a policy call for a civic or a change in government slots.
`reaction` opens a `tech_added`, `religion_created` or `belief_earned` call.
The converter checks parentage and pairs each opening with `reaction_end`,
including empty calls. A simulation signal must match the recorded
player, turn and trigger. The controller issues each command immediately.
A command can enter a nested call before its parent resumes. Observations
encountered along the way are checked when control returns to the driver.
An unconsumed callback stops continuous comparison.

Only the simulation grants research and governor titles in continuous
comparison. A government change determines physical card positions for
subsequent `slot_policy` commands. `next_civic` can accompany a discovery.
`unlock` checks discovery and `selection` records a progress notification,
which can also come from an inspiration. A save's civic queues and camp
requests are never sent back as controller inputs.

Each `draw` retains the purpose, pre-draw seed, count, bound and callers.
The converter looks up the purpose in the local GameCore sources and
rejects missing or ambiguous ownership. The runner advances controller
draws and checks the gameplay cursor. Cursor agreement alone cannot
establish that the simulation used the same bounds. The barbarian
research fallback runs in the simulator. The recorded controller checks
the roll count and chosen technology during the callback.

## Independent interval diagnostics

Each interval starts from an independent decode of save N. The runner
rebuilds handles by owner and full native ID, including the allocation
serial. It joins the decoded stream to the recording by file, step and
event index. Two saves can share a turn when victory occurs mid-turn.
An unreadable save breaks the two adjacent intervals. The next good save
starts a new interval.

The runner replays supported requests through ordinary commands, with
the recorded actor, turn, unit input and synchronized random cursor.
The same recorded controller handles nested calls inside supported unit
requests. The runner keeps the simulation across requests within the interval. A unit's
next recorded input can correct its own state after a prior discrepancy.
Predictions for the next save come from executed operations. Results,
future saves and copied native paths are only used for comparisons.
The isolated controller checks take completed research and external title
awards as inputs. XP2 calls the major controller before it reports civic
completion. Consecutive government and policy commands in that callback
therefore see the new unlock. The comparison does not establish what
produced the unlock or award. A title awarded inside a unit operation
remains an output of that operation.

A separate scratch world handles nested counter operations so an attack
cannot apply its damage twice.

For a separate route capture, the decoder matches unit operations in
order and checks every input except the local event number. It also
compares the ordered gameplay draw records independently of event numbers.
The runner uses the first copied plan per request and skips it
if its origin, destination or movement budget differs.
Windows lists nodes backwards. The report gives the first differing
step as `[plot, turn, remaining Q8 movement]`, with the current turn
numbered one and `plot = x + 74 * y`. Execution still chooses its own path.

## Reading differences

Each JSON line identifies the recording, turn, step, event, entity, scope,
field, expected value and simulator value. The last line summarizes coverage.
One command can differ in several fields and still counts once.

| Scope | Check |
| --- | --- |
| `draws`, `cursors`, `save_fields` | Replay each logged bound with StockRng and compare seed and count before draws, count at requests and the cursor in the next save. This tests stream arithmetic and alignment. |
| `recording` | Cross-check matching unit results in the two input logs. |
| `unit_calls` | Reset movement or attacks using the supplied maximum, finish movement or apply requested damage. Compare the affected counter. These checks do not establish how the maximum or combat roll was chosen. |
| `commands`, `command_rng` | Compare the acting unit after an accepted request and the actual draws consumed by that command. |
| `operation_start` | Compare whether a submitted operation started, including requests with no recorded Start. |
| `controller` | Report mismatched or unconsumed inputs inside a unit request. |
| `routes` | Compare independently planned paths with native copies before executing the order. |
| `unit_save` | Compare the last available predictions for position, moves, attacks, damage, embarkation and fortification. Unsupported top-level calls clear predictions. |
| `research_save` | Compare the resulting queue after the last accepted selection per player and research tree. |
| `government_orders`, `government_save` | Apply major government changes and ordered card edits. Compare government, occupied count and each slot against the next save. |
| `governor_orders`, `governor_calls`, `governor_save` | Apply title spending and postings once, check native calls and compare promotions, unspent titles, assignments, neutralization and progress. XP2 ignores invalid targets, duplicate postings and attempts while neutralized. |
| `city_save` | Compare presence, owner, location and population. New city handles are matched by founding site. |

A difference marked `conditional` needs investigation. The importer restores
the fields listed in the [inventory](README.md#import-saves). It can recover
which plots were discovered and which are currently visible. An unseen
plot starts with opening map memory. Orders can depend on later observations,
policies, promotions, trade access, pending operations and other missing
inputs. The runner does not simulate a complete activation between actors.
For example, a population change can be unmodeled growth, and a unit can
fortify again at deactivation. A match on these projections cannot certify
full-game parity.

The summary distinguishes compared, divergent, unknown, unsupported and
skipped records. It lists unsupported request types and rejected commands
separately. Rejected commands have unknown outcomes. A skipped unit call
can already be covered by an enclosing command. Research selections are
counted separately from direct unit results. Missing save fields never
become evidence that an unobserved action succeeded.

The retired continuous runner at `fc2c3a08` first diverged on turns 107, 80,
88, 89 and 89. Its uninterrupted execution measured a different property.
The independent comparisons continue past those turns and do not establish
that a continuous replay would reach them.
