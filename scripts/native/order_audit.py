"""Check major and city-state units and map knowledge in a Duel replay.

Pass the arena run directory and order_replay stdout for an independent
endpoint comparison, or use --rounds to run and verify the entire replay.
A partial replay cannot pass.
"""
import argparse
import json
from pathlib import Path
import sqlite3
import subprocess
import sys

sys.dont_write_bytecode = True
from order_combat import check_combat
from map_replay import ROOT, snapshot_players, snapshot_reader, unit_parameters


def reports(lines):
    for line in lines:
        if line.startswith("C6_AUDIT "):
            yield json.loads(line.removeprefix("C6_AUDIT "))


def compare(phase, native, sim, first=None):
    ok = True
    if first is None:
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
            if first is not None:
                first.setdefault("units", (phase, seat))
                print(phase, "seat", seat, "native units", expected["units"])
            print("  seat", seat, "sim units", actual["units"])
            ok = False
        for field in ("visible", "discovered"):
            if expected[field] != actual[field]:
                x, y = set(expected[field]), set(actual[field])
                if first is not None:
                    first.setdefault(field, (phase, seat))
                print(phase, "seat", seat, field, "native only", sorted(x - y), "sim only", sorted(y - x))
                ok = False
    return ok


def snapshot(run, phase):
    read = snapshot_reader(run)
    with sqlite3.connect((run / "rules/gameplay.sqlite").as_uri() + "?mode=ro", uri=True) as db:
        types, max_hp = unit_parameters(db)
    return snapshot_players(read, read(f"{phase}-map--1-0.bin"), types, range(4), max_hp, phase)


def audit(run, lines):
    frames = iter(reports(lines))
    ok = True
    for phase in ("before", "after"):
        native = snapshot(run, phase)
        frame = next(frames, None)
        if not frame or frame["phase"] != phase:
            return compare(phase, native, None)
        ok &= compare(phase, native, frame["players"])
    return ok and next(frames, None) is None


def check_rounds(runs, lines):
    frames = reports(lines)
    first = {}
    ok = True
    for i, run in enumerate([runs[-1], *runs]):
        phase = f"round {i}" if i else "before"
        frame = next(frames, None)
        if not frame or frame["phase"] != phase:
            raise ValueError(f"missing or out-of-order {phase} report")
        native = snapshot(run, "after" if i else "before")
        matched = compare(phase, native, frame["players"], first)
        print(phase, run.name, "match" if matched else "mismatch")
        ok &= matched
    for field, (phase, seat) in first.items():
        print("first", field, "divergence", phase, "seat", seat)
    if next(frames, {}).get("phase") != "after" or next(frames, None) is not None:
        raise ValueError("expected a complete replay")
    return ok


def replay_rounds(runs, combat=False):
    opening = snapshot_reader(runs[-1])("before-map--1-0.bin")
    for run in runs[:-1]:
        if snapshot_reader(run)("before-map--1-0.bin") != opening:
            raise ValueError(f"opening map differs in {run}")
    command = ["cargo", "run", "--quiet", "-p", "c6-ai", "--example", "order_replay",
               "--", runs[-1] / "runtime.json", "--audit-rounds",
               *(run / "runtime.json" for run in runs[:-1])]
    result = subprocess.run(command, cwd=ROOT, text=True, stdout=subprocess.PIPE)
    lines = result.stdout.splitlines()
    for line in lines:
        if line.startswith(("first RNG divergence", "command divergence", "executed major=")):
            print(line)
    if result.returncode == 1 and not lines:
        # The adapter already reported a control mismatch before simulation.
        return False
    if result.returncode not in (0, 1):
        raise ValueError(f"replay failed with status {result.returncode}")
    ok = check_rounds(runs, lines)
    if combat:
        ok &= check_combat(runs, lines)
    return ok and result.returncode == 0


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rounds", action="store_true",
                        help="replay once with one capture directory per round in order")
    parser.add_argument("--combat", action="store_true", help="also compare CombatLog.csv with --rounds")
    parser.add_argument("paths", nargs="+", type=Path)
    args = parser.parse_args()
    if args.combat and not args.rounds:
        parser.error("--combat requires --rounds")
    if args.rounds:
        try:
            passed = replay_rounds([path.resolve() for path in args.paths], args.combat)
        except (KeyError, ValueError, OSError, sqlite3.Error) as error:
            parser.error(str(error))
    elif len(args.paths) == 2:
        run, log = args.paths
        with argparse.FileType("r")(str(log)) as lines:
            passed = audit(run.resolve(), lines)
    else:
        parser.error("expected RUN LOG or --rounds RUN1 [RUN2 ...]")
    raise SystemExit(0 if passed else 1)
