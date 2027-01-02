"""Decode independent Windows XP2 GameCore snapshots. Keep this stream private."""

import argparse
import hashlib
import json
import re
import sqlite3
import struct
from itertools import zip_longest
from pathlib import Path

from audit import gameplay_database
from context import era_table, policy_tables
from game import cities, label_catalog, random_state, territories
from roster import read_roster, read_tiles
from saves import read_save
from territory import contacts, suzerains


def catalog(run):
    db = gameplay_database(run)
    with sqlite3.connect(f"{db.as_uri()}?mode=ro", uri=True) as conn:
        names = {
            struct.pack("<i", h): t
            for h, t in conn.execute("SELECT Hash,Type FROM Types")
        }
        names[b"\xff" * 4] = ""
        units = {
            h & 0xFFFFFFFF: (i, k)
            for i, (k, h) in enumerate(conn.execute(
                "SELECT UnitType,Hash FROM Units JOIN Types ON UnitType=Type ORDER BY Units.rowid"
            ))
        }
        counts = conn.execute("SELECT (SELECT count(*) FROM UnitPromotions), (SELECT count(*) FROM Buildings)").fetchone()
        return names, units, label_catalog(conn), counts


def research(data, names, first, size):
    """PlayerTechs v6 and PlayerCulture have the same three ordered vectors."""
    code = next(k for k, v in names.items() if v == first)
    tag = struct.pack("<I", size) + code
    stride = 4 + 5 * size
    rows = []
    for match in re.finditer(re.escape(tag), data):
        pos = match.start()
        if not all(data.startswith(tag, pos + i * stride) for i in (1, 2)):
            continue
        start = pos + 4
        end = start + 2 * stride
        known = list(struct.iter_unpack("<4sB", data[start:start + 5 * size]))
        boosts = list(struct.iter_unpack("<4sB", data[start + stride:end - 4]))
        progress = list(struct.iter_unpack("<4si", data[end:end + 8 * size]))
        values = []
        for (k, done), (b, boosted), (p, q8) in zip(known, boosts, progress, strict=True):
            if not (b == k == p) or max(done, boosted) > 1 or q8 < 0:
                raise ValueError(f"invalid {first} account for slot {len(rows)}")
            if done or boosted or q8:
                values.append([names[k], bool(done), bool(boosted), q8])
        if first.startswith("TECH_"):
            # Queue length varies, including no current technology.
            offsets = [
                pos - 20 - 4 * n for n in range(size + 1)
                if data.startswith(struct.pack("<II", 6, n), pos - 20 - 4 * n)
            ]
            if len(offsets) != 1:
                rows.append(dict(values=values, queue=None, overflow=None))
                continue
            queue_at = offsets[0] + 4
        else:
            queue_at = end + 8 * size
        length = struct.unpack_from("<I", data, queue_at)[0]
        if length > size:
            raise ValueError("oversized research queue")
        i = queue_at + 4
        keys = [data[j:j+4] for j in range(i, i + length * 4, 4)]
        if not set(keys).issubset(dict(known)):
            raise ValueError("unknown research choice")
        overflow = struct.unpack_from("<i", data, i + length * 4)[0]
        rows.append(dict(values=values, queue=[names[k] for k in keys], overflow=overflow))
    if len(rows) != 17:
        raise ValueError(f"{len(rows)} accounts for {first}")
    return rows


def governments(data, names):
    first = next(k for k, v in names.items() if v == "POLICY_DISCIPLINE")
    tables = policy_tables(data, 140, int.from_bytes(first, "little"), 17)
    result = []
    for start, slots in tables[:6]:
        # PlayerCulture stores the current government before the usage
        # and legacy tables. Keep empty slots and their physical classes.
        current = names[data[start - 234:start - 230]]
        if current and not current.startswith("GOVERNMENT_"):
            raise ValueError(f"invalid government {current}")
        result.append([current, [(kind, names[key.to_bytes(4, "little")])
                                 for key, kind in slots]])
    return result


def ages(data, names):
    start = era_table(data)
    era = names[data[start+4:start+8]]
    flags = list(zip(data[start+22:start+28], data[start+90:start+96]))
    if not era.startswith("ERA_") or any(g + d > 1 for g, d in flags):
        raise ValueError("invalid world era or player age")
    return [era, struct.unpack_from("<I", data, start + 8)[0], [gold - dark for gold, dark in flags]]


def citizens(data, names, cities_at):
    # Citizens v2 serializes working and locked plots before two arrays
    # of six yield flags. The working plot arrays have variable offsets.
    food = next(k for k, v in names.items() if v == "YIELD_FOOD")
    tag = struct.pack("<I", 6) + food
    for p, owner, city in cities_at:
        pos = data.find(tag, p, p + 8000)
        while pos >= 0 and not data.startswith(tag, pos + 34):
            pos = data.find(tag, pos + 1, p + 8000)
        if pos == -1:
            raise ValueError(f"missing citizen yields for {owner}/{city}")
        yield p, owner, city, pos


def focus(data, names, cities_at):
    result = []
    for _, owner, city, pos in citizens(data, names, cities_at):
        masks = []
        for start in (pos, pos+34):
            flags = data[start+8:start+34:5]
            if max(flags) > 1:
                raise ValueError("invalid citizen directive")
            masks.append(sum(flag << i for i, flag in enumerate(flags)))
        if any(masks):
            result.append([owner, city, *masks])
    return result


def experience(data, names, units, count):
    # Experience v7 appears exactly once per Unit v28 in roster order.
    first = next(k for k, v in names.items() if v == "PROMOTION_RANGER")
    tag = re.escape(struct.pack("<I", count) + first)
    for unit, m in zip(units, re.finditer(tag, data), strict=True):
        pos = m.start()
        version, _, _, xp, level, stored, keep_moves, modifier = struct.unpack_from(
            "<IBBiiiii", data, pos - 26
        )
        if version != 7 or level < 1 or xp < 0 or stored < 0:
            raise ValueError(f"invalid experience for {unit['id']}")
        earned = [names[data[i - 4:i]] for i in range(pos + 8, pos + 4 + 5*count, 5) if data[i]]
        unit["experience"] = [xp, level - 1, stored, keep_moves, modifier, earned]


def production(data, names, cities_at, count):
    # BuildQueue stores Q8 investment even after a queue cancellation.
    monument = next(k for k, v in names.items() if v == "BUILDING_MONUMENT")
    tag = struct.pack("<I", count) + monument
    rows = []
    for p, owner, city in cities_at:
        start = data.find(tag, p, p + 14000)
        while start >= 0 and not data.startswith(tag, start + 4 + 8*count):
            start = data.find(tag, start + 1, p + 14000)
        if start < 0:
            raise ValueError(f"missing build queue for {owner}/{city}")
        at = start
        for prefix in ("BUILDING_", "UNIT_", "DISTRICT_", "PROJECT_"):
            n, = struct.unpack_from("<I", data, at)
            if not 0 < n < 512 or not names[data[at+4:at+8]].startswith(prefix):
                raise ValueError(f"invalid {prefix} queue at {at}")
            end = at + 4 + 8*n
            for key, value in struct.iter_unpack("<4si", data[at+4:end]):
                if value:
                    rows.append([owner, city, names[key], value])
            at = end + (4 + 6*count if prefix == "BUILDING_" else 0)
    return rows


def buildings(data, names, cities_at, count):
    # CityBuildings writes parallel arrays for completed sites, damage,
    # construction eras and repairs. The separate production arrays include
    # incomplete wonder districts and cannot identify finished buildings.
    first = next(k for k, v in names.items() if v == "BUILDING_MONUMENT")
    tag = struct.pack("<I", count) + first
    damage = 4 + 6*count
    eras = damage + 4 + 5*count
    tables = [m.start() for m in re.finditer(re.escape(tag), data)
              if all(data.startswith(tag, m.start() + i) for i in (damage, eras, eras + damage))]
    ends = ([pos for pos, _, _ in cities_at] + [len(data)])[1:]
    result = []
    for (start, owner, city), p, stop in zip(cities_at, tables, ends, strict=True):
        if not start < p < stop:
            raise ValueError("building inventory outside city record")
        for i in range(count):
            h, plot = struct.unpack_from("<4sh", data, p + 4 + 6*i)
            if plot == -1:
                continue
            b, damaged = struct.unpack_from("<4sB", data, p + damage + 4 + 5*i)
            e, era = struct.unpack_from("<4sh", data, p + eras + 4 + 6*i)
            if b != h or e != h or not 0 <= plot < 3404 or damaged > 1 or not 0 <= era <= 8:
                raise ValueError(f"invalid building at {plot}, era {era}, damage {damaged}")
            result.append([owner, city, names[h], plot, bool(damaged), era])
    return result


def districts(data, names, tiles):
    # City and district handles are local to a seat. Join on location as well.
    sites = {}
    for match in re.finditer(b"\x0f\0\0\0", data):
        start = match.end()
        if start + 41 > len(data):
            break
        uid, x, y, city, code = struct.unpack_from("<IiiI4s", data, start)
        tile = tiles.get((x, y))
        if not tile or tile.get("district") != uid or tile["city_id"] != city:
            continue
        kind = names.get(code, "")
        if not kind.startswith("DISTRICT_") or data[start + 40] > 1:
            continue
        plot = y * 74 + x
        if plot in sites:
            raise ValueError(f"duplicate district at {plot}")
        sites[plot] = [plot, uid, kind, bool(data[start + 40])]
    return sites


# Player::Governors v6, allocation header and Governor::Instance v16.
GOVERNORS = re.compile(rb"\x06\0\0\0.\0\0\0\x01\x00\x01\x00\x10\0\0\0", re.S)


def governors(data):
    players = []
    for table in GOVERNORS.finditer(data):
        points, capacity, count = struct.unpack_from("<I8xII", data, table.start() + 4)
        # Appointed governors retain their slots even while unassigned.
        # An empty roster has no allocated block (76, turn 259).
        if points > 48 or count > 8 or capacity != (8 if count else 0):
            continue
        if count and not data.startswith(b"LOC_GOVERNOR_", table.start() + 44):
            continue
        p = table.start() + 24
        posts = []
        for index in range(count):
            slot, version, _, _, length = struct.unpack_from("<5I", data, p)
            if slot != index or version != 16 or length > 128:
                raise ValueError("invalid governor slot")
            p += 20 + length
            host, _, city, owner = struct.unpack_from("<hhIi", data, p)
            neutralized, = struct.unpack_from("<i", data, p + 37)
            size, = struct.unpack_from("<I", data, p + 78)
            sites = list(struct.iter_unpack("<hhIi", data[p+82:p+82+12*size]))
            p += 82 + 12 * size
            if owner != len(players) or struct.unpack_from("<I", data, p)[0] != 48:
                raise ValueError("invalid governor promotion table")
            # The pinned XP2 catalog has six promotions per governor,
            # including the base ability granted by appointment.
            earned = [j for j in range(48) if data[p + 8 + 5*j]]
            if not earned or earned[0] % 6 or earned[-1] >= earned[0] + 6:
                raise ValueError("mixed governor promotions")
            # EditTurnsOnSite keeps zeroes until the following tick and
            # writes one turn against the invalid city while unassigned.
            # Neither grants progress at any location.
            sites = [(raw, local, n) for raw, _, local, n in sites if raw >= 0 and n]
            posts.append([host, city, earned, sites, neutralized])
            p += 4 + 5 * 48 + 5
        players.append([points, posts])
    if len(players) != 17:
        raise ValueError(f"expected 17 governor tables, found {len(players)}")
    return players[:6]


def visibility(data, players):
    """XP2 visibility instances in save seat order. Layer zero is combined sight."""
    n = 74 * 46
    # Layer ID, index, plot count, width and length of the signed count vector.
    tag = struct.pack("<IIIII", 0x11351026, 0, n, 74, n)
    layers = []
    for match in re.finditer(re.escape(tag), data):
        # The player's discovery bytes precede the five visibility layers.
        start = match.start() - n - 4
        if struct.unpack_from("<I", data, start - 4)[0] != n or struct.unpack_from(
            "<I", data, match.start() - 4
        )[0] != 5:
            raise ValueError("invalid visibility layer")
        known = data[start:start + n]
        counts = struct.unpack_from(f"<{n}h", data, match.end())
        if max(known) > 1 or any(c > 0 and not k for c, k in zip(counts, known)):
            raise ValueError("inconsistent plot visibility")
        layers.append([
            [i for i, k in enumerate(known) if k],
            [i for i, c in enumerate(counts) if c > 0],
        ])
    if len(layers) != len(players):
        raise ValueError(f"expected {len(players)} visibility tables, found {len(layers)}")
    return layers


def labels(data, header, names, catalog, rivers):
    # The bank vector identifies each River v4 record even after flood
    # history makes its tail variable in size. Read only the name marker.
    named = []
    for i, (_, banks, _, _) in enumerate(rivers):
        if not banks:  # Unused river ID in the opening.
            continue
        tag = struct.pack(f"<{2 + len(banks)}I", i, len(banks), *banks)
        pos = data.index(tag)
        version, name = struct.unpack_from("<Ii", data, pos - 8)
        if version != 4 or data.find(tag, pos + 1) >= 0:
            raise ValueError(f"unbound river {i}")
        if name != -1:
            named.append(i)
    seats = [s["civ"] for s in header["seats"]]
    places = territories(data, names, *catalog, seats)
    return dict(named_rivers=named, named_places=[
        [plots[0], *name] for _, plots, name in places if name is not None
    ])


def decode(data, header, frame, names, unit_types, counts):
    if len(data) != frame["size"] or hashlib.sha256(data).hexdigest() != frame["sha256"]:
        raise ValueError("save digest mismatch")
    players = [p["owner"] for p in header["seats"]]
    units = read_roster(data, players, unit_types, frame["units"])
    experience(data, names, units, counts[0])
    if len(units) != frame["unit_count"]:
        raise ValueError("roster count differs")
    tiles = read_tiles(data, names, details=True)
    sites = districts(data, names, tiles)
    unknown = []
    land = []
    layers = []
    roads = []
    for (x, y), tile in tiles.items():
        plot = y * 74 + x
        if tile.get("owner", -1) >= 0:
            land.append([plot, tile["owner"], tile["city_id"]])
        if "district" in tile and plot not in sites:
            unknown.append(f"plot/{plot}/district")
        if tile["route"] != 255:
            if tile["route"] > 4:
                raise ValueError(f"invalid road at {plot}")
            roads.append([plot, tile["route"], tile["route_pillaged"]])
        fields = ("terrain", "feature", "resource", "improvement", "pillaged")
        for field in fields:
            if tile[field] is None:
                unknown.append(f"plot/{plot}/{field}")
        layers.append([tile[k] for k in fields])
    offsets = []
    roster = cities(data, capitals=True, offsets=offsets)
    return {
        "kind": "frame",
        "turn": frame["turn"],
        "step": frame["step"],
        "file": frame["file"],
        "event_index": frame["event_index"],
        "terminal": frame["terminal"],
        "random": random_state(data, header["seed"]),
        "units": units,
        "cities": roster,
        "buildings": buildings(data, names, offsets, counts[1]),
        "focus": focus(data, names, offsets),
        "production": production(data, names, offsets, counts[1]),
        "ages": ages(data, names),
        "land": land,
        "roads": roads,
        "sight": visibility(data, players),
        "districts": list(sites.values()),
        "wonders": {y * 74 + x: t["wonder"] for (x, y), t in tiles.items() if t.get("wonder")},
        "tiles": layers,
        "tech": research(data, names, "TECH_POTTERY", 77),
        "civic": research(data, names, "CIVIC_CODE_OF_LAWS", 61),
        "suzerains": suzerains(data),
        "contacts": contacts(data, players),
        "governors": governors(data),
        "governments": governments(data, names),
        "unknown": unknown,
    }


def align_routes(run, detail, output):
    """Bind CopyPath to requests, even if incidental native events shifted."""
    def rows(folder, file):
        with (folder / file).open("rb") as stream:
            for line in stream:
                if file == "draws.txt":
                    # The first field is the next event number. Compare every
                    # seed, cursor, bound, call site and label in draw order.
                    yield line.split(b" ", 1)[1]
                elif b'"name":"unit_operation"' in line:
                    yield json.loads(line)

    actions = {}
    for file in ("draws.txt", "native.jsonl"):
        streams = rows(run, file), rows(detail, file)
        for i, (original, repeated) in enumerate(zip_longest(*streams)):
            if original is None or repeated is None:
                raise ValueError(f"different length for {file}")
            if file == "native.jsonl":
                actions[repeated.pop("event_index")] = original.pop("event_index")
            if original != repeated:
                raise ValueError(f"different input in {file} at index {i}")

    with (detail / "routes.jsonl").open() as src, output.open("x") as dst:
        for line in src:
            row = json.loads(line)
            action = actions.get(row.get("action"))
            if action is not None and "path" in row:
                print(json.dumps(dict(action=action, path=row["path"])), file=dst)
    return len(actions)


def frames(run, turn=None, detail=None):
    names, units, geography, counts = catalog(run)
    with (run / "game.jsonl").open("rb") as index:
        header = json.loads(next(index))
        yield header
        seen = set()
        rivers = None
        for line in index:
            if b'"kind":"frame"' not in line:
                continue
            f = json.loads(line)
            if "rivers" in f:
                rivers = f["rivers"]
            if turn is not None and f["turn"] != turn:
                continue
            file = f["file"]
            seen.add(file.removesuffix(".gz"))
            try:
                data = read_save(run / file)
                row = decode(data, header, f, names, units, counts)
                if rivers is None:
                    raise ValueError("missing opening river registry")
                row.update(labels(data, header, names, geography, rivers))
                if detail is not None:
                    # Padding bytes can vary. Bind the new capture to the
                    # original frame size, roster and all decoded fields.
                    repeated = read_save(detail / file)
                    other = decode(repeated, header, dict(
                        f, sha256=hashlib.sha256(repeated).hexdigest()
                    ), names, units, counts)
                    other.update(labels(repeated, header, names, geography, rivers))
                    if other != row:
                        raise ValueError("route capture diverged at this boundary")
                yield row
            except (ValueError, KeyError, OSError, EOFError, IndexError, struct.error) as e:
                yield dict(kind="error", turn=f["turn"], file=file, error=str(e))
        if turn is None:
            for path in sorted(run.glob("state-*.bin*")):
                if path.name.removesuffix(".gz") not in seen:
                    yield dict(kind="error", file=path.name, error="unindexed save")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    parser.add_argument("--turn", type=int)
    parser.add_argument("--detail", type=Path, nargs=2, metavar=("CAPTURE", "ALIGNED_ROUTES"),
                        help="verify a second recording and align its paths to the original requests")
    args = parser.parse_args()
    detail = None
    if args.detail:
        detail, output = args.detail
        align_routes(args.run, detail, output)
    for row in frames(args.run, args.turn, detail):
        print(json.dumps(row, separators=(",", ":")))
