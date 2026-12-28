"""Compare opening XP2 outposts and the barbarian roster after a Duel replay.

Run python3 scripts/native/camps_replay.py /path/to/artifacts/ORDERS [CHECKPOINT ...]
Use --trace-opening --trace-orders for ORDERS. Optional shorter control runs
need only --trace-opening. Their opening map and RNG prefix must match.
Supports active camps, including recruitment during and after a raid.
No recorded camp or unit is injected into the replay. Partial replays
compare available checkpoints but always fail the audit.
"""
import argparse
import json
from pathlib import Path
import re
import sqlite3
import struct
import subprocess
import zlib

from map_replay import ROOT, snapshot_reader as reader


def plot(x, y):
    if not (0 <= x < 44 and 0 <= y < 26):
        raise ValueError("invalid Duel coordinates")
    return y * 44 + x


def tribes(data, names):
    # XP2 Barbarian::Manager v5, active camps with no dispersals.
    if len(data) < 293:
        raise ValueError("truncated manager")
    version, owner, target, active, placed = struct.unpack_from("<5I", data)
    count, = struct.unpack_from("<I", data, 289)
    pos = 293
    history_size = 16 + count * 8
    fixed = 3469
    if ((version, owner, target) != (5, 63, 6) or active != placed or placed != count
            or len(data) < pos + fixed * count + history_size):
        raise ValueError("expected v5 opening outposts without dispersal")
    end = len(data) - history_size
    if struct.unpack_from("<I", data, end) != (count,):
        raise ValueError("invalid camp history length")
    result = []
    for i in range(count):
        version, owner, name, index, x, y, alive = struct.unpack_from("<6IB", data, pos)
        location = plot(x, y)
        if ((version, owner, index, alive) != (15, 63, i, 1)
                or struct.unpack_from("<II", data, end + 4 + i*8) != (1, location)):
            raise ValueError("invalid tribe header or camp history")
        (boldness, scouts, max_scouts, scout_turns, max_military, military,
         turns, ranged, interval) = struct.unpack_from("<9i", data, pos + 29)
        if ((max_scouts, max_military) != (1, 5) or not 0 <= scouts <= max_scouts
                or not 0 <= scout_turns <= 4 or turns < 0 or interval <= 0 or not 0 <= ranged <= 100):
            raise ValueError("invalid recruitment counters")
        # Instance v15 uses an ordered vector of tags for operation requests.
        # The four older spawn counters are independent and unused in this Duel.
        if any(struct.unpack_from("<4i", data, pos + 65)):
            raise ValueError("unsupported legacy spawn request")
        size, = struct.unpack_from("<I", data, pos + 81)
        cursor = pos + 85
        # Reserve the suffix of this instance and all later fixed records.
        limit = end - fixed * (count - i) + 85
        if size > (limit - cursor) // 5:
            raise ValueError("invalid spawn queue length")
        needed = []
        for _ in range(size):
            if cursor + 4 > limit:
                raise ValueError("truncated spawn tag length")
            length, = struct.unpack_from("<I", data, cursor)
            cursor += 4
            if cursor + length > limit:
                raise ValueError("truncated spawn tag")
            tag = data[cursor:cursor+length].decode("ascii")
            if not re.fullmatch("CLASS_[A-Z0-9_]+", tag):
                raise ValueError("invalid spawn tag")
            needed.append(tag)
            cursor += length
        scout, raid, assault = struct.unpack_from("<3i", data, cursor)
        if raid != -1 and assault != -1:
            raise ValueError("simultaneous raid and assault")
        result.append(dict(plot=location, name=names[name], alive=bool(alive), boldness=boldness,
                           scouts=scouts, military_count=military, military_turns=turns,
                           scout_turns=scout_turns, ranged_percent=ranged, interval=interval,
                           needed=needed, scouting=scout != -1, attack=raid != -1 or assault != -1,
                           assault=assault != -1))
        pos = cursor + fixed - 85
    if pos != end:
        raise ValueError("unexpected data before camp history")
    return result


def roster(read, types, max_hp):
    rows = [json.loads(line) for line in read("after-components.jsonl").splitlines()]
    units = []
    seen = set()
    complete = False
    for r in rows:
        if r.get("owner") != 63:
            continue
        if r["kind"] == "roster_end" and r["component"] == "unit":
            if complete or not r["complete"] or r["records"] != len(units):
                raise ValueError("invalid barbarian roster end")
            complete = True
        if r["kind"] != "unit":
            continue
        if complete or r["id"] in seen or r["file"] != f"after-unit-63-{r['id']}.bin":
            raise ValueError("unexpected barbarian unit")
        seen.add(r["id"])
        data = read(r["file"])
        version, uid, kind = struct.unpack_from("<3I", data)
        if ((version, uid, r["iteration"]) != (28, r["id"], len(units))
                or struct.unpack_from("<I", data, 40) != (63,)):
            raise ValueError("invalid barbarian unit header")
        location = plot(*struct.unpack_from("<ii", data, 28))
        damage, fortify, _, moves, attacks, _, charges = struct.unpack_from("<7i", data, 65)
        units.append([types[kind], location, max_hp - damage, fortify, moves, attacks, charges])
    if not complete:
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
    print(run.name, "order replay status", result.returncode)
    for line in result.stdout.splitlines():
        if line.startswith(("first RNG divergence", "command divergence", "executed major=")):
            print(line)
    if (result.returncode not in (0, 1) or not reports or len(reports) > rounds + 1
            or [r["turn"] for r in reports] != list(range(1, len(reports) + 1))
            or (result.returncode == 0 and len(reports) != rounds + 1)):
        raise ValueError("incomplete order replay or missing barbarian report")
    return (reports, trace, reader(run)("before-map--1-0.bin")), result.returncode == 0


def compare(run, reports, trace, opening):
    rounds, draws = capture(run)
    if (draws != trace[:len(draws)]
            or reader(run)("before-map--1-0.bin") != opening):
        raise ValueError("expected a checkpoint of the same opening and draw sequence")
    if rounds >= len(reports):
        print(run.name, "round", rounds, "not reached")
        return False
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
        data, success = replay(args.orders.resolve())
        passed = [compare(run.resolve(), *data) for run in [*args.checkpoints, args.orders]]
    except (OSError, ValueError, KeyError, struct.error, sqlite3.Error) as error:
        parser.error(str(error))
    raise SystemExit(0 if success and all(passed) else 1)
