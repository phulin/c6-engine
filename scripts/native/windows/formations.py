"""Cross-check tactical FinishMoves against serialized XP2 Formation v1 flags."""

import argparse
import json
import re
import struct
from collections import Counter, defaultdict
from pathlib import Path

from saves import read_save


def read_formation(data, unit):
    # Formation v1 has a variable length path before its list of unit IDs.
    # Match position, owner, version and membership, including the generation.
    signature = struct.pack("<iii", unit["x"], unit["y"], unit["owner"])
    found = []
    for match in re.finditer(re.escape(signature), data):
        start = match.start() - 8
        if (
            start < 0
            or start + 40 > len(data)
            or not data.startswith(b"\1\0\0\0", start)
        ):
            continue
        (path,) = struct.unpack_from("<I", data, start + 36)
        end = start + 48 + 20 * path
        if end + 4 > len(data):
            continue
        (count,) = struct.unpack_from("<I", data, end)
        if (
            count > 4
            or end + 4 + 4 * count > len(data)
            or unit["id"] not in struct.unpack_from(f"<{count}I", data, end + 4)
        ):
            continue
        if max(data[start + 28 : start + 36]) > 1:
            raise ValueError("invalid formation flags")
        moved = bool(data[start + 33])
        found.append((count, moved))
    if len(found) != 1:
        raise ValueError(f"expected one formation for {unit}, found {found}")
    return found[0]


def verify(run):
    saves = {
        s["event_index"]: s["file"]
        for s in json.loads((run / "summary.json").read_text())["states"]
    }
    finishes = {}
    with (run / "units.jsonl").open() as units:
        for line in units:
            if '"name":"finish_moves"' not in line:
                continue
            action = json.loads(line)
            u = action["before"]
            if (
                6 <= u["owner"] < 15
                and u["x"] >= 0
                and u["moves"] == 256 * u["max_moves"] > 0
                and not u["queue"]
                and not u["embarked"]
                and "parent_action" not in action
            ):
                finishes[action["event_index"]] = action
    checks = defaultdict(list)
    counts = Counter()
    with (run / "turns.jsonl").open() as turns:
        for line in turns:
            row = json.loads(line)
            for i in row["actions"]:
                if i not in finishes:
                    continue
                u = finishes[i]["after"]
                last = row["after"]
                if (
                    not u
                    or not last
                    or any(
                        last[k] != u[k] for k in ("x", "y", "type", "moves", "activity")
                    )
                ):
                    counts["changed later"] += 1
                    continue
                checks[saves[row["next_frame"]]].append((i, u))
    for file, pairs in checks.items():
        data = read_save(run / file)
        for event, unit in pairs:
            count, moved = read_formation(data, unit)
            if not moved:
                raise ValueError(f"event {event} in {file} has no movement flag")
            counts["single" if count == 1 else "group"] += 1
    if not checks:
        raise ValueError("no tactical finishes")
    print(run, dict(counts))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    verify(parser.parse_args().run)
