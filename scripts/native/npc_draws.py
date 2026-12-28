"""Compare NPC decisions with an XP2 opening trace.

Run python3 scripts/native/npc_draws.py RUN REPLAY.log after order_replay.
Only the draws printed before execute_decision are checked. Gaps can include
command execution, major orders and turn processing. Sequence numbers and
NPC indices are zero-based.
"""
import argparse
import ast
import json
from pathlib import Path
import re

from camps_replay import capture


def compare(trace, lines):
    draws = []
    for i, row in enumerate(trace):
        data = json.loads(row.removeprefix("C6_RNG_TRACE "))
        if data["sequence"] != i or data["stream"] != 0 or data["before"][1] != i:
            raise ValueError(f"invalid native draw sequence at {i}")
        draws.append((data["bound"], data["result"]))

    decisions = checked = end = 0
    finished = False
    for line in lines:
        if line.startswith("executed "):
            finished = line.rstrip().endswith(f" npc={decisions}")
        if not line.startswith("npc "):
            continue
        m = re.fullmatch(r"npc (\d+) (.+) rng=(\d+) decision draws (\[.*\])", line.rstrip())
        if not m or int(m[1]) != decisions or int(m[3]) < end or finished:
            raise ValueError(f"invalid replay decision at npc {decisions}")
        end = int(m[3])
        for actual in ast.literal_eval(m[4]):
            expected = draws[end] if end < len(draws) else None
            if actual != expected:
                return False, (f"{checked} matched, first mismatch at rng={end} "
                               f"(draw #{end+1}), npc {decisions} {m[2]} "
                               f"native={expected} sim={actual}")
            end += 1
            checked += 1
        decisions += 1
    if not finished or not checked:
        raise ValueError("missing replay summary or NPC draws")
    return True, f"{checked} NPC draws match across {decisions} decisions"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    parser.add_argument("log", type=Path)
    args = parser.parse_args()
    _, trace = capture(args.run)
    with args.log.open() as log:
        ok, message = compare(trace, log)
    print(message)
    return 0 if ok else 1


if __name__ == "__main__":
    raise SystemExit(main())
