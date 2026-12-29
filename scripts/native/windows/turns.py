"""Index all unit deltas between adjacent native saves and their intervening calls."""

import argparse
import json
from collections import Counter, defaultdict
from pathlib import Path


def idle_upkeep(before, calls):
    # Select using the input and the call sequence only. The unit may have
    # disappeared or been moved by another actor between the two snapshots.
    return (
        before
        and before["owner"] < 6
        and before["activity"] == "6b25012e"
        and before["damage"] == before["embarked"] == 0
        and before["x"] >= 0
        and [r["name"] for r in calls if r["name"] != "damage"]
        == ["restore_moves", "restore_attacks"]
        and all(r.get("damage", 0) <= 0 for r in calls)
        and all(r["before"]["queue"] == 0 for r in calls)
    )


def pairs(trace):
    previous = None
    start = turn = 0
    calls = defaultdict(list)
    for line in trace:
        if b'"kind":"action"' in line and b'"before":' in line:
            r = json.loads(line)
            calls[r["owner"], r["unit"]].append(r)
        if b'"kind":"frame"' not in line:
            continue
        frame = json.loads(line)
        units = {(u["owner"], u["id"]): u for u in frame["units"]}
        if previous is not None:
            for key in sorted(previous.keys() | units.keys()):
                before, after = previous.get(key), units.get(key)
                records = calls[key]
                row = {
                    "event_index": start,
                    "next_frame": frame["event_index"],
                    "turn": turn,
                    "owner": key[0],
                    "unit": key[1],
                    "before": before,
                    "after": after,
                    "actions": [a["event_index"] for a in records],
                }
                if idle_upkeep(before, records):
                    restore = next(a for a in records if a["name"] == "restore_moves")
                    row.update(
                        name="idle_upkeep",
                        nearby_commanders=restore.get("nearby_commanders", []),
                        tile=restore["tile"],
                        bonuses=restore.get("bonuses", []),
                        parent_actions=sorted(
                            {
                                r["parent_action"]
                                for r in records
                                if "parent_action" in r
                            }
                        ),
                        mathematics=restore["mathematics"],
                        unit_key=before["unit_key"],
                        restore_event=restore["event_index"],
                        max_moves=restore["before"]["max_moves"],
                        max_attacks=restore["before"]["max_attacks"],
                    )
                yield row
        previous, start, turn = units, frame["event_index"], frame["turn"]
        calls.clear()


def write_turns(run):
    counts = Counter()
    with (
        (run / "trace.jsonl").open("rb") as trace,
        (run / "turns.tmp").open("w") as out,
    ):
        for row in pairs(trace):
            b, a = row["before"], row["after"]
            if b is None:
                counts["added"] += 1
            elif a is None:
                counts["removed"] += 1
            elif a == b:
                counts["unchanged"] += 1
            else:
                counts["changed"] += 1
            if "name" in row:
                counts["idle_upkeep"] += 1
            print(json.dumps(row, separators=(",", ":")), file=out)
    (run / "turns.tmp").replace(run / "turns.jsonl")
    print(run, dict(counts))
    return counts


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    write_turns(parser.parse_args().run)
