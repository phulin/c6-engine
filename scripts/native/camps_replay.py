"""Compare opening XP2 outposts and the barbarian roster after a Duel replay.

Run python3 scripts/native/camps_replay.py /path/to/artifacts/ORDERS [CHECKPOINT ...]
Use --trace-opening --trace-orders for ORDERS. Optional shorter control runs
need only --trace-opening. Their opening map and RNG prefix must match.
The supported snapshots have only active camps, no queued or launched raids
and no roster losses. No recorded camp or unit is injected into the replay.
"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import sqlite3
import struct
import subprocess
import zlib

from map_replay import ROOT


def reader(run):
    entries = json.loads((run / "snapshots/index.json").read_text())["entries"]
    blobs = {entry["native_file"]: entry["sha256"] for entry in entries}

    def read(key):
        digest = blobs[key]
        if not re.fullmatch("[0-9a-f]{64}", digest):
            raise ValueError(f"invalid digest for {key}")
        data = (run.parents[1] / "captures/sha256" / digest).read_bytes()
        if hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(f"capture digest mismatch for {key}")
        return data

    return read


def plot(x, y):
    if not (0 <= x < 44 and 0 <= y < 26):
        raise ValueError("invalid Duel coordinates")
    return y * 44 + x


def tribes(data, names):
    # XP2 Barbarian::Manager v5. With all tribes alive and no variable
    # attack records, the v15 instances have a fixed size. Cross-check
    # the history vector independently against the stored camp coordinates.
    version, owner, target, active, placed = struct.unpack_from("<5I", data)
    count, = struct.unpack_from("<I", data, 289)
    end = 293 + 3469 * count
    if ((version, owner, target) != (5, 63, 6) or active != placed or placed != count
            or len(data) != end + 16 + count * 8 or struct.unpack_from("<I", data, end) != (count,)):
        raise ValueError("expected v5 opening outposts with no dispersal or queued raids")
    result = []
    for i in range(count):
        pos = 293 + 3469 * i
        version, owner, name, index, x, y, alive = struct.unpack_from("<6IB", data, pos)
        location = plot(x, y)
        if ((version, owner, index, alive) != (15, 63, i, 1)
                or struct.unpack_from("<II", data, end + 4 + i*8) != (1, location)):
            raise ValueError("invalid tribe header or camp history")
        boldness, scouts, _, military, _, scout_turns, turns, ranged, interval = struct.unpack_from(
            "<9i", data, pos + 29)
        needed = list(struct.unpack_from("<4i", data, pos + 65))
        _, raid, assault = struct.unpack_from("<3i", data, pos + 85)
        result.append(dict(plot=location, name=names[name], alive=bool(alive), boldness=boldness,
                           scouts=scouts, military_count=military, military_turns=turns,
                           scout_turns=scout_turns, ranged_percent=ranged, interval=interval,
                           needed=needed, attack=raid != -1 or assault != -1))
    return result


def roster(read, types, max_hp):
    rows = [json.loads(line) for line in read("after-components.jsonl").splitlines()]
    units = []
    expected = []
    for r in rows:
        if r.get("owner") != 63:
            continue
        if r["kind"] == "roster_end" and r["component"] == "unit" and r["complete"]:
            expected.append(r["records"])
        if r["kind"] != "unit":
            continue
        data = read(r["file"])
        version, uid, kind = struct.unpack_from("<3I", data)
        if ((version, uid, r["iteration"]) != (28, r["id"], len(units))
                or struct.unpack_from("<I", data, 40) != (63,)):
            raise ValueError("invalid barbarian unit header")
        location = plot(*struct.unpack_from("<ii", data, 28))
        damage, fortify, _, moves, attacks = struct.unpack_from("<5i", data, 65)
        units.append([types[kind], location, max_hp - damage, fortify, moves, attacks])
    if expected != [len(units)]:
        raise ValueError("incomplete barbarian roster")
    return units


def native(run):
    read = reader(run)
    with sqlite3.connect((run / "rules/gameplay.sqlite").as_uri() + "?mode=ro", uri=True) as db:
        names = {}
        for key, kind in db.execute("SELECT TribeNameType, TribeType FROM BarbarianTribeNames"):
            # Melee entries also include a localization prefix in their type key.
            names[zlib.crc32(key.encode()) ^ 0xffffffff] = dict(
                kind=kind.removeprefix("TRIBE_").title(), number=int(key.split("_")[-1]))
        units = {h & 0xffffffff: key[5:].lower() for key, h in db.execute(
            "SELECT Type, Hash FROM Types WHERE Type GLOB 'UNIT_*'")}
        hp = db.execute("SELECT Value FROM GlobalParameters WHERE Name='COMBAT_MAX_HIT_POINTS'")
        return dict(tribes=tribes(read("after-barbarian.bin"), names),
                    units=roster(read, units, int(hp.fetchone()[0])))


def capture(run):
    runtime = json.loads((run / "runtime.json").read_text())
    halves = re.findall(r"^C6_ARENA result status 0 phase complete .* completed_half_turns (\d+)$",
                        runtime["stderr"], re.M)
    if not runtime["fixture_success"] or len(halves) != 1 or int(halves[0]) % 2:
        raise ValueError("expected a complete round")
    rows = [line for line in runtime["stderr"].splitlines() if line.startswith("C6_RNG_TRACE ")]
    if not rows or rows.pop() != f"C6_RNG_TRACE complete calls {len(rows)} streams 1":
        raise ValueError("expected a complete --trace-opening capture")
    return int(halves[0]) // 2, rows


def replay(run):
    rounds, trace = capture(run)
    command = ["cargo", "run", "--quiet", "-p", "c6-ai", "--example", "order_replay",
               "--", str(run / "runtime.json")]
    result = subprocess.run(command, cwd=ROOT, text=True, stdout=subprocess.PIPE)
    reports = [json.loads(line[9:]) for line in result.stdout.splitlines() if line.startswith("C6_CAMPS ")]
    if result.returncode not in (0, 1) or [r["turn"] for r in reports] != list(range(1, rounds + 2)):
        raise ValueError("incomplete order replay or missing barbarian report")
    print(run.name, "order replay status", result.returncode)
    return reports, trace, reader(run)("before-map--1-0.bin")


def compare(run, reports, trace, opening):
    rounds, draws = capture(run)
    if (rounds >= len(reports) or draws != trace[:len(draws)]
            or reader(run)("before-map--1-0.bin") != opening):
        raise ValueError("expected a checkpoint of the same opening and draw sequence")
    expected = native(run)
    actual = reports[rounds]
    print(run.name, "round", rounds)
    ok = True
    for key, rows in expected.items():
        observed = actual[key]
        if rows == observed:
            print(len(rows), key, "match")
            continue
        ok = False
        print(key, "native/sim counts", len(rows), len(observed))
        for i, (a, b) in enumerate(zip(rows, observed)):
            if a != b:
                if key == "tribes":
                    print(i, {k: (v, b[k]) for k, v in a.items() if b[k] != v})
                else:
                    print(i, a, b)
    return ok


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("orders", type=Path)
    parser.add_argument("checkpoints", nargs="*", type=Path)
    try:
        args = parser.parse_args()
        data = replay(args.orders.resolve())
        passed = [compare(run.resolve(), *data) for run in [args.orders, *args.checkpoints]]
    except (ValueError, KeyError, struct.error, sqlite3.Error) as error:
        parser.error(str(error))
    raise SystemExit(0 if all(passed) else 1)
