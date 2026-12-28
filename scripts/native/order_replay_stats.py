"""Compare the opening Duel's activation statistics against the major-order replay.

cargo run -q -p c6-ai --example order_replay -- "$run/runtime.json" > replay.log
python3 scripts/native/order_replay_stats.py "$run" replay.log
python3 scripts/native/order_audit.py "$run" replay.log

The simulator can report RNG drift while still following the recorded orders.
"""
import argparse
import csv
from itertools import zip_longest
import json
from pathlib import Path

# Player_Stats.csv contains repeated column names. Keep their order explicit.
HEADER = ("Game Turn, Player, Num Cities, Population, Techs, Civics, Land Units, corps, Armies, "
          "Naval Units, TILES: Owned, Improved, BALANCE: Gold, Faith, YIELDS: Science, Culture, "
          "Gold, Faith, Production, Food").split(", ")
FIELDS = [2, 3, 4, 5, 10, 12, 13, 14, 15, 16, 17, 18, 19]


def native(run):
    runtime = json.loads((run / "runtime.json").read_text())
    userdata = Path(runtime["execution_paths"]["userdata"])
    stats, = userdata.glob("Sid*/Logs/Player_Stats.csv")
    seats = {}
    for line in runtime["stderr"].splitlines():
        if line.startswith("C6_DUEL_CIV "):
            _, index, _, name = line.split()
            if int(index) < 4:
                seats[name] = int(index)
    if sorted(seats.values()) != list(range(4)):
        raise ValueError("expected four participants from --trace-identities")
    with stats.open(encoding="utf-8-sig", newline="") as f:
        rows = csv.reader(f, skipinitialspace=True)
        if next(rows) != HEADER:
            raise ValueError(f"unsupported columns in {stats}")
        for row in rows:
            if row[1] in seats:
                yield (int(row[0]), seats[row[1]]), [int(row[i]) for i in FIELDS]


def sim(lines):
    before = None
    for line in lines:
        if line.startswith("C6_BEFORE "):
            before = json.loads(line.removeprefix("C6_BEFORE "))
            continue
        if not line.startswith("C6_FRAME "):
            continue
        frame = json.loads(line.removeprefix("C6_FRAME "))
        if frame["owner"] >= 4:
            continue
        # XP2 logs balances and research after player income, but before
        # city growth, border expansion and citizen reassignment.
        if before is None and (frame["turn"], frame["owner"]) == (1, 0):
            before = frame
        if before is None or before["owner"] != frame["owner"]:
            raise ValueError("missing pre-activation frame")
        cities = before["cities"]
        yield (frame["turn"], frame["owner"]), [
            len(cities), sum(c["population"] for c in cities),
            frame["techs"], frame["civics"], before["owned"],
            frame["gold100"] // 100, frame["faith100"] // 100,
            *(v // 256 for v in before["income_q8"]),
            *(sum(c["yields"][k] for c in cities) // 100 for k in ("production", "food")),
        ]
        before = None


def compare(reference, replay):
    compared = errors = 0
    for a, b in zip_longest(reference, replay):
        if not a or not b or a[0] != b[0]:
            print(f"activation mismatch after {compared} frames: native={a} sim={b}")
            return False
        compared += 1
        for column, x, y in zip(FIELDS, a[1], b[1], strict=True):
            if x != y:
                errors += 1
                print(f"turn={a[0][0]} owner={a[0][1]} {HEADER[column]} native={x} sim={y}")
    print(f"{compared} frames, {len(FIELDS)} fields each, {errors} differences")
    return compared > 0 and not errors


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    parser.add_argument("log", type=Path)
    args = parser.parse_args()
    with args.log.open() as log:
        raise SystemExit(0 if compare(native(args.run), sim(log)) else 1)
