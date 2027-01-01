"""Compare --trace-state output against the original Windows saves, offline."""

import argparse
import json
import re
import struct
from pathlib import Path

from boundaries import catalog, citizens
from context import era_table
from game import cities
from roster import read_roster
from saves import read_save


def working_area(x, y):
    # CityHexspace enumerates rings clockwise from northeast.
    directions = [(0, 1), (1, 0), (1, -1), (0, -1), (-1, 0), (-1, 1)]
    for radius in (1, 2, 3):
        for i, (a, b) in enumerate(directions):
            dx, dy = directions[(i + 2) % 6]
            for j in range(radius):
                row = y + b * radius + dy * j
                col = x - y // 2 + a * radius + dx * j + row // 2
                yield col % 74 + 74 * row


def workers(data, names):
    offsets = []
    cities(data, offsets=offsets)
    for p, owner, city, pos in citizens(data, names, offsets):
        x, y = struct.unpack_from("<ii", data, p + 8)
        version, length, *jobs, locks = struct.unpack_from("<40i", data, pos - 308)
        if (version, length, locks) != (2, 37, 37) or not all(0 <= n <= 255 for n in jobs):
            raise ValueError(f"invalid citizen array for {owner}/{city}")
        # The center is implicit. A district may have several specialists.
        yield x + y * 74, sorted(
            plot for plot, n in zip(working_area(x, y), jobs[1:], strict=True)
            for _ in range(n)
        )


def balances(data, seats):
    # Treasury v10 is followed by the 59-entry resource table. Both
    # balances use the DLL's original fixed-point ticks (256 per unit).
    offsets = []
    for match in re.finditer(re.escape(struct.pack("<ii", 59, -567604548)), data):
        pos = match.start() - 44
        version, gold, _, _, _, _, _, lo, hi, _, reserved = struct.unpack_from("<11i", data, pos)
        if version == 10 and gold >= 0 and lo == hi == reserved == 0:
            offsets.append((pos, gold))
    if len(offsets) != len(seats):
        raise ValueError(f"expected {len(seats)} treasuries, found {len(offsets)}")
    for pos, gold in offsets[:6]:
        # Religion v20 precedes Treasury. The intervening player
        # components have variable length. Check the holy city coordinates.
        for match in reversed(list(re.finditer(rb"\x14\0\0\0", data[pos - 18000:pos - 11000]))):
            start = pos - 18000 + match.start()
            faith, pantheon, religion, x, y = struct.unpack_from("<q4i", data, start + 4)
            if (0 <= faith < 2**31 and (pantheon == -1 or abs(pantheon) > 100000)
                    and 0 <= religion <= 5 and (x == y == -9999 or 0 <= x < 74 and 0 <= y < 46)):
                yield gold, faith
                break
        else:
            raise ValueError(f"missing Religion record before treasury at {pos}")


def era_scores(data):
    # Eras v30 writes 64 variable-length PlayerChoices, then three
    # generations of 64 PlayerScores. Only the first is current.
    start = era_table(data)
    scores = data.index(struct.pack("<3i", 64, 30, 22), start + 158, start + 9000)
    for seat in range(6):
        version, length, *points = struct.unpack_from("<46i", data, scores + 4 + seat * 184)
        if (version, length) != (30, 22):
            raise ValueError(f"invalid player era scores for {seat}")
        age = data[start + 22 + seat] - data[start + 90 + seat]
        yield age, sum(points[:22])


def influence(data, seats):
    # Each player's saved influence field is followed immediately by
    # another map-sized array. Check the complete seat sequence.
    size = 74 * 46
    starts = [m.start() for m in re.finditer(struct.pack("<I", size), data)]
    maps = [i + 4 for i, j in zip(starts, starts[1:]) if j - i == 4 + 2 * size]
    return dict(zip(seats, maps, strict=True))


def danger(file, data, seats, risks):
    maps = influence(data, seats)
    for owner, phase in risks.items():
        got = dict(phase["risk"])
        for plot, expected in enumerate(struct.unpack_from("<3404H", data, maps[owner])):
            if expected != got.get(plot, 0):
                yield file, "danger", (phase["turn"], owner, plot), expected, got.get(plot, 0)


def compare(run, trace):
    names, types, _, _ = catalog(run)
    with (run / "game.jsonl").open() as src:
        seats = [p["owner"] for p in json.loads(next(src))["seats"]]
    risks = {}
    for line in trace:
        row = json.loads(line)
        if "risk" in row:
            risks[row["owner"]] = row
            continue
        file = row["file"]
        data = read_save(run / file)
        for seat, (expected, got) in enumerate(zip(balances(data, seats), row["balances"], strict=True)):
            for kind, want, found in zip(("gold", "faith"), expected, got, strict=True):
                if want != found:
                    yield file, kind, seat, want, found
        for seat, (expected, got) in enumerate(zip(era_scores(data), row["ages"], strict=True)):
            if expected != tuple(got):
                yield file, "age_score", seat, expected, got
        actual = dict(row["workers"])
        for plot, expected in workers(data, names):
            got = sorted(actual.pop(plot))
            if expected != got:
                yield file, "workers", plot, expected, got
        if actual:
            raise ValueError(f"unmatched cities {list(actual)}")
        shores = {}
        read_roster(data, seats, types, [], shores=shores)
        for owner, uid, got in row["shores"]:
            expected = shores[owner, uid]
            if expected != got:
                yield file, "ignore_shores", (owner, uid), expected, got
        yield from danger(file, data, seats, risks)
        risks.clear()

    # A failed order has no following simulated frame. Its activation map
    # is already available, and the native run continued to the next save.
    if risks:
        last_event = max(r["event"] for r in risks.values())
        with (run / "boundaries.jsonl").open() as frames:
            for line in frames:
                frame = json.loads(line)
                if frame.get("event_index", -1) > last_event:
                    file = frame["file"]
                    yield from danger(file, read_save(run / file), seats, risks)
                    break


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    parser.add_argument("trace", type=argparse.FileType())
    args = parser.parse_args()
    for difference in compare(args.run.resolve(), args.trace):
        print(json.dumps(difference))
