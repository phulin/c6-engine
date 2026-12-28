"""Audit the opening Duel using the original XP2 logs and final player snapshots.

C6_AUDIT_RESEARCH=1 cargo run -q -p c6-ai --example order_replay -- "$run/runtime.json" > replay.log
python3 -B scripts/native/research_replay.py "$run" replay.log

Requires at most one completion per tree per seat. The observed boosts occur
during the recipient's orders, with no intervening research income. Active
turn boundaries cannot identify the trigger command or date off-turn awards.
"""
import argparse
from collections import Counter
import csv
import json
from pathlib import Path
import re
import sqlite3
import struct

from map_replay import snapshot_reader
from order_replay_stats import native


def tree(data, keys):
    # XP2 stores three consecutive arrays in collection order. Validate the
    # entire key sequence in each to distinguish these from AI copies.
    count = re.escape(struct.pack("<I", len(keys)))
    hashes = [re.escape(struct.pack("<i", h)) for _, h in keys]
    flags = count + b"".join(h + rb"([\x00\x01])" for h in hashes)
    values = count + b"".join(h + b"(.{4})" for h in hashes)
    matches = re.findall(flags + flags + values, data, re.DOTALL)
    if len(matches) != 1:
        raise ValueError(f"expected one research block for {keys[0][0]}, got {len(matches)}")
    row, = matches
    n = len(keys)
    return {key: (row[i] == b"\x01", row[n + i] == b"\x01",
                  int.from_bytes(row[2 * n + i], "little", signed=True))
            for i, (key, _) in enumerate(keys)}


def snapshots(run):
    read = snapshot_reader(run)
    with sqlite3.connect((run / "rules/gameplay.sqlite").as_uri() + "?mode=ro", uri=True) as db:
        catalogs = [db.execute(f"SELECT Type, Hash FROM {table} t JOIN Types "
                               f"ON t.{field} = Type ORDER BY t.rowid").fetchall()
                    for table, field in [("Technologies", "TechnologyType"), ("Civics", "CivicType")]]
    for seat in range(4):
        data = read(f"after-player-{seat}-0.bin")
        yield {key: state for keys in catalogs for key, state in tree(data, keys).items()}


def boosts(run):
    runtime = json.loads((run / "runtime.json").read_text())
    userdata = Path(runtime["execution_paths"]["userdata"])
    path, = userdata.glob("Sid*/Logs/Game_Boosts.csv")
    with path.open(encoding="utf-8-sig", newline="") as log:
        rows = csv.reader(log, skipinitialspace=True)
        if next(rows) != ["Game Turn", "Player", "Boosted System", "Progress"]:
            raise ValueError(f"unsupported columns in {path}")
        return Counter((int(t), int(p), key, status) for t, p, key, status in rows)


def compare(stats, expected, final, lines):
    # This opening has at most one unlock per tree per seat. Player_Stats
    # supplies its activation, and the final player block supplies its name.
    frames = [json.loads(line.removeprefix("C6_RESEARCH ")) for line in lines
              if line.startswith("C6_RESEARCH ")]
    phases = [(turn, seat, phase) for (turn, seat), _ in stats for phase in ("start", "end")]
    if not phases or [(f["turn"], f["owner"], f["phase"]) for f in frames] != phases[:-1]:
        raise ValueError("expected a full C6_AUDIT_RESEARCH=1 replay ending at Rome's activation")
    actual = Counter()
    previous = {}
    errors = []
    for i, frame in enumerate(frames):
        turn, seat, phase = phases[i]
        if phase == "start":
            counts = stats[i // 2][1][2:4]
            known = set()
            for prefix, count in zip(("TECH_", "CIVIC_"), counts, strict=True):
                keys = [k for k, (done, _, _) in final[seat].items() if done and k.startswith(prefix)]
                if len(keys) > 1:
                    raise ValueError("multiple unlocks in one tree require intermediate snapshots")
                if count > len(keys):
                    raise ValueError(f"native counts exceed snapshot at {(turn, seat, prefix)}")
                known.update(keys[:count])
            if known != set(frame["completed"]):
                errors.append(f"{turn=} {seat=} native={sorted(known)} sim={frame['completed']}")
        prior = previous.get(seat, {})
        for key in set(frame["boosted"]) - set(prior.get("boosted", [])):
            status = ("Completed" if key in frame["completed"] else
                      "In Progress" if key in prior.get("progress", {}) else "Unstarted")
            actual[turn, seat, key, status] += 1
        previous[seat] = frame

    for seat, tree_state in enumerate(final):
        frame = previous[seat]
        # Sim progress is in 1/6400 points. One native Q8 tick is 25 units.
        native_state = {k: (done, boost, ticks * 25) for k, (done, boost, ticks) in tree_state.items()
                        if done or boost or ticks}
        sim_state = {k: (k in frame["completed"], k in frame["boosted"], frame["progress"].get(k, 0))
                     for k in set(frame["completed"] + frame["boosted"]) | frame["progress"].keys()}
        for k in sorted(native_state.keys() | sim_state.keys()):
            if native_state.get(k) != sim_state.get(k):
                errors.append(f"final {seat=} {k} native={native_state.get(k)} sim={sim_state.get(k)}")
    if expected != actual:
        errors.append(f"boosts native only={expected - actual} sim only={actual - expected}")
    for error in errors:
        print(error)
    unlocked = sum(done for seat in final for done, _, _ in seat.values())
    print(f"{len(stats)} activations, {unlocked} unlocks, {expected.total()} boosts, "
          f"{sum(map(len, final))} final nodes, {len(errors)} differences")
    return not errors


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    parser.add_argument("log", type=Path)
    args = parser.parse_args()
    run = args.run.resolve()
    with args.log.open() as log:
        raise SystemExit(0 if compare(list(native(run)), boosts(run), list(snapshots(run)), log) else 1)
