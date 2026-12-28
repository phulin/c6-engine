"""Check major and city-state units and map knowledge against both ends of a Duel order replay.

Pass the arena run directory and order_replay stdout. RNG divergences do
not invalidate this independent comparison. A partial replay cannot pass.
"""
import argparse
import json
from pathlib import Path
import sqlite3
import sys

sys.dont_write_bytecode = True
from map_replay import snapshot_players, snapshot_reader, unit_parameters


def reports(lines):
    for line in lines:
        if line.startswith("C6_AUDIT "):
            yield json.loads(line.removeprefix("C6_AUDIT "))


def compare(phase, native, sim):
    ok = True
    for seat, expected in enumerate(native):
        print(phase, "seat", seat, "native units", expected["units"],
              "visible", len(expected["visible"]), "discovered", len(expected["discovered"]))
    if sim is None:
        print(f"missing or out-of-order {phase} report")
        return False
    if len(sim) != len(native):
        print(phase, "expected seats", len(native), "reported", len(sim))
        return False
    for seat, (expected, actual) in enumerate(zip(native, sim, strict=True)):
        if expected["units"] != actual["units"]:
            print("  seat", seat, "sim units", actual["units"])
            ok = False
        for field in ("visible", "discovered"):
            if expected[field] != actual[field]:
                x, y = set(expected[field]), set(actual[field])
                print("  seat", seat, field, "native only", sorted(x - y), "sim only", sorted(y - x))
                ok = False
    return ok


def audit(run, lines):
    read = snapshot_reader(run)
    with sqlite3.connect((run / "rules/gameplay.sqlite").as_uri() + "?mode=ro", uri=True) as db:
        types, max_hp = unit_parameters(db)
    frames = iter(reports(lines))
    ok = True
    for phase in ("before", "after"):
        native = snapshot_players(read, read(f"{phase}-map--1-0.bin"), types, range(4), max_hp, phase)
        frame = next(frames, None)
        if not frame or frame["phase"] != phase:
            return compare(phase, native, None)
        ok &= compare(phase, native, frame["players"])
    return ok and next(frames, None) is None


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    parser.add_argument("log", type=argparse.FileType("r"))
    args = parser.parse_args()
    raise SystemExit(0 if audit(args.run.resolve(), args.log) else 1)
