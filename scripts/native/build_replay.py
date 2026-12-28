"""Compare opening Duel production credits and city snapshots against XP2.

C6_AUDIT_BUILDS=1 cargo run -q -p c6-ai --example order_replay -- "$run/runtime.json" > replay.log
python3 -B scripts/native/build_replay.py replay.log [earlier_runs ...] "$run"

The final capture supplies City_BuildQueue.csv. Every supplied snapshot
checks all four participants after seat zero has entered its next activation.
Supports the seed-one opening with one city per settled seat and a single
unit or building order per queue.
"""
import argparse
import csv
from itertools import zip_longest
import json
from pathlib import Path
import re
import sqlite3
import struct

from map_replay import snapshot_reader

CITIES = ["ROME", "XIAN", "AYUTTHAYA", "ZANZIBAR"]
HEADER = ("Game Turn, City, Production Added, Current Item, Current Production, "
          "Production Needed, Overflow").split(", ")


def native(runtime):
    userdata = Path(runtime["execution_paths"]["userdata"])
    path, = userdata.glob("Sid*/Logs/City_BuildQueue.csv")
    with path.open(encoding="utf-8-sig", newline="") as stream:
        rows = csv.reader(stream, skipinitialspace=True)
        if next(rows) != HEADER:
            raise ValueError(f"unsupported columns in {path}")
        for turn, city, added, key, progress, cost, overflow in rows:
            seat = CITIES.index(city.removeprefix("LOC_CITY_NAME_"))
            yield (int(turn), seat, added, key, progress, int(cost) * 100, overflow,
                   float(progress) >= int(cost))


def credit(row):
    # XP2's logger prints Q8 values with %3.1f, even when exact player
    # snapshots retain more precision. Match its display rounding here.
    turn, seat, added, key, progress, cost, overflow, done = row
    return (turn, seat, f"{added/6400:.1f}", key, f"{progress/6400:.1f}", cost,
            f"{overflow/6400:.1f}", done)


def array(keys, width, capture=False):
    # Serialized arrays include a count and a typed hash before every
    # value. Match the entire collection in database order.
    value = b"." * width
    if capture:
        value = b"(" + value + b")"
    return re.escape(struct.pack("<I", len(keys))) + b"".join(
        re.escape(struct.pack("<i", h)) + value for _, h in keys)


def queue(data, start, units, buildings):
    # Linux XP2 version 16. The variable-length order list ends 848 bytes
    # before building progress, ahead of the yield and multiplier fields.
    end = start - 848
    if end < 48:
        raise ValueError("truncated production queue")
    if struct.unpack_from("<ii", data, end - 8) == (16, 0):
        return []
    for directive, keys, size in [(0, units, 48), (1, buildings, 44)]:
        version, count, tag, revision, repeat, kind, _, item = struct.unpack_from(
            "<8i", data, end - size)
        if (version, count, revision, kind) == (16, 1, 2, directive) and tag == repeat:
            key, = [key for key, h in keys if h == item]
            return [key]
    raise ValueError("unsupported build queue")


def city_reader(units, buildings, projects):
    # Locate progress and overflow independently. The building plot array
    # after the project multipliers records commissioned buildings only.
    accounts = re.compile(array(buildings, 4, True) + array(buildings, 2)
                          + array(units, 4, True), re.DOTALL)
    balances = re.compile(b"(.{4}).{8}" + array(units, 4) + array(projects, 4)
                          + b".{17}" + array(buildings, 2, True), re.DOTALL)

    def read(data):
        work = list(accounts.finditer(data))
        held = list(balances.finditer(data))
        if not work and not held:
            return None
        if len(work) != 1 or len(held) != 1 or work[0].end() > held[0].start():
            raise ValueError("expected one city and one production block")
        progress = {}
        for (key, _), raw in zip(buildings + units, work[0].groups(), strict=True):
            ticks, = struct.unpack("<i", raw)
            if ticks:
                progress[key] = ticks * 25
        overflow, *plots = held[0].groups()
        return dict(queue=queue(data, work[0].start(), units, buildings),
                    progress=progress, overflow=struct.unpack("<i", overflow)[0] * 25,
                    buildings=sorted(k for (k, _), p in zip(buildings, plots, strict=True)
                                     if p != b"\xff\xff"))
    return read


def snapshot(run):
    read = snapshot_reader(run)
    with sqlite3.connect((run / "rules/gameplay.sqlite").as_uri() + "?mode=ro", uri=True) as db:
        city = city_reader(*(db.execute(f"SELECT Type, Hash FROM {table} t JOIN Types "
                                        f"ON t.{field} = Type ORDER BY t.rowid").fetchall()
                             for table, field in [("Units", "UnitType"), ("Buildings", "BuildingType"),
                                                  ("Projects", "ProjectType")]))
    return {seat: c for seat in range(4) if (c := city(read(f"after-player-{seat}-0.bin")))}


def controls(runs):
    final = json.loads((runs[-1] / "runtime.json").read_text())

    def orders(runtime):
        if not runtime["fixture_success"]:
            raise ValueError("failed native fixture")
        return [line for line in runtime["stderr"].splitlines() if line.startswith("C6_DUEL_ORDER ")]

    reference = orders(final)
    snapshots = {}
    for run in runs:
        trace = orders(json.loads((run / "runtime.json").read_text()))
        halves = sum(line.split()[4] == "end_turn" for line in trace)
        if (not halves or halves % 2 or halves // 2 <= max(snapshots, default=0)
                or trace != reference[:len(trace)]):
            raise ValueError(f"expected ascending complete round order prefixes at {run}")
        cities = snapshot(run)
        settled = {2, 3} | {int(row[3]) for row in map(str.split, trace)
                            if row[4:6] == ["unit", "found_city"]}
        if cities.keys() != settled:
            raise ValueError(f"city blocks disagree with founding orders at {run}")
        snapshots[halves // 2] = cities
    return list(native(final)), snapshots


def compare(expected, snapshots, lines):
    credits, rounds = [], []
    for line in lines:
        if line.startswith("C6_CREDIT "):
            credits.append(credit(json.loads(line.removeprefix("C6_CREDIT "))))
        if line.startswith("C6_BUILDS "):
            rounds.append(json.loads(line.removeprefix("C6_BUILDS ")))
    errors = 0
    for index, (a, b) in enumerate(zip_longest(expected, credits)):
        if a != b:
            errors += 1
            print(f"credit {index} native={a} sim={b}")
    if [n for n, _ in rounds] != list(range(1, max(snapshots) + 1)):
        print("missing or out-of-order rounds, expected a complete C6_AUDIT_BUILDS=1 replay")
        errors += 1
    checked = 0
    for n, cities in rounds:
        if n not in snapshots:
            continue
        checked += 1
        actual = {}
        for c in cities:
            seat = c.pop("owner")
            if seat in actual:
                raise ValueError("multiple cities per seat")
            c["buildings"].sort()
            actual[seat] = c
        for seat in sorted(snapshots[n].keys() | actual.keys()):
            a, b = snapshots[n].get(seat), actual.get(seat)
            if a != b:
                errors += 1
                print(f"round={n} seat={seat} native={a} sim={b}")
    print(f"{len(credits)}/{len(expected)} credits, {checked}/{len(snapshots)} snapshots, {errors} differences")
    return errors == 0


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    parser.add_argument("runs", nargs="+", type=Path)
    args = parser.parse_args()
    with args.log.open() as log:
        raise SystemExit(0 if compare(*controls([run.resolve() for run in args.runs]), log) else 1)
