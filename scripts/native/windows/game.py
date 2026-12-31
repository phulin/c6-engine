"""Extract the XP2 opening and chronological requests from a recording."""

import argparse
import hashlib
import json
import re
import sqlite3
import struct
from collections import Counter
from itertools import chain, pairwise
from pathlib import Path

from audit import RULES, VICTORIES, digest
from capture import RE
from deals import confirmed_deal, deal_effect, read_deals
from parameters import annotate
from roster import read_tiles
from saves import read_save
from territory import city_centers

RANDOM = re.compile(
    re.escape(struct.pack("<I", 1))
    + b"........"
    + re.escape(bytes.fromhex("0000000001000100000001000000")),
    re.DOTALL,
)


def random_state(data, initial_seed=42):
    # The RNG object stores its advancing seed immediately before the call
    # count. Verify the pair against the configured seed before accepting it.
    found = []
    for m in RANDOM.finditer(data):
        seed, n = struct.unpack_from("<II", data, m.start() + 4)
        if not 1 <= n <= 10000000:
            continue
        current = initial_seed
        a, b = 1103515245, 12345
        k = n
        while k:
            if k & 1:
                current = (a * current + b) & 0xFFFFFFFF
            a, b = a * a & 0xFFFFFFFF, (a + 1) * b & 0xFFFFFFFF
            k >>= 1
        if current == seed:
            found.append([seed, n])
    if len(found) != 1:
        raise ValueError(f"unexpected synchronized random state {found}")
    return found[0]


def opening(data, names):
    # The first frame is unsettled. Each plot follows the Map v4 header
    # with twelve bytes for the area, landmass and region identifiers.
    width, height = 74, 46
    p = data.index(struct.pack("<III", 4, width, height))
    while True:
        p = data.index(struct.pack("<I", width * height), p + 1)
        if names.get(data[p + 16 : p + 20], "").startswith("TERRAIN_"):
            break
    i = p + 16
    result = []
    continents = {"": 0}
    for _ in range(width * height):
        terrain, feature, continent, resource, improvement = [
            names[data[i + off : i + off + 4]] for off in (0, 4, 10, 15, 21)
        ]
        if (
            not terrain.startswith("TERRAIN_")
            or data[i + 37] & 64
            or improvement not in ("", "IMPROVEMENT_GOODY_HUT")
        ):
            raise ValueError("expected an unsettled opening")
        result.append(
            [
                terrain[8:],
                feature[8:],
                continents.setdefault(continent, len(continents)),
                resource[9:].lower(),
                data[i + 34],
                data[i + 35],
                bool(improvement),
                *struct.unpack_from("<iii", data, i - 12),
            ]
        )
        (count,) = struct.unpack_from("<I", data, i + 39)
        i += 55 + (4 + 20 * count if count else 0)
    sizes = Counter(row[-3] for row in result)
    for row in result:
        region = row.pop()
        row.pop()  # landmass
        area = row.pop()
        if row[0] in ("COAST", "OCEAN") and sizes[area] <= 9:
            row[1] = "LAKE"
        row.append(region >> 16 if region >= 0 and sizes[area] > 10 else 0)
    return result


def component(data, name):
    pos = data.index(struct.pack("<I", len(name)) + name) + 4 + len(name)
    (length,) = struct.unpack_from("<I", data, pos)
    return data[pos + 4 : pos + 4 + length]


def label_catalog(conn):
    limits = dict(
        zip(
            ("Desert", "Mountain", "Sea", "Lake", "Ocean"),
            conn.execute(
                "SELECT DesertPlotCountToLabel,MountainPlotCountToLabel,SeaPlotCountToLabel,LakePlotCountToLabel,OceanPlotCountToLabel FROM Maps_XP2 WHERE MapSizeType='MAPSIZE_SMALL'"
            ).fetchone(),
            strict=True,
        )
    )
    labels = {
        k: [row[0] for row in conn.execute(f"SELECT Named{k}Type FROM Named{k}s ORDER BY rowid")]
        for k in ("Desert", "Mountain")
    }
    return limits, labels


def territories(data, names, limits, catalogs, seats):
    # Terrain v6 records which places have names at the opening. Territories
    # v1 has the plot table and the DLL's count for each label threshold.
    terrain = component(data, b"Terrain")
    version, lowlands = struct.unpack_from("<II", terrain)
    if version != 6:
        raise ValueError("unexpected Terrain")
    pos = 8 + 33 * lowlands
    named = {}
    for kind in ("Desert", "Mountain", "Lake", "Ocean", "Sea"):
        (n,) = struct.unpack_from("<I", terrain, pos)
        pos += 4
        for _ in range(n):
            _, name, civ, territory, length = struct.unpack_from("<5I", terrain, pos)
            pos += 20 + length
            if kind in ("Desert", "Mountain"):
                name = catalogs[kind].index(names[struct.pack("<I", name)])
            owner = seats.index(
                names[struct.pack("<I", civ)].removeprefix("CIVILIZATION_")
            )
            named[territory] = [name, owner]
    if pos != len(terrain):
        raise ValueError("lost terrain alignment")
    table = component(data, b"Territories")
    n, *ids = struct.unpack_from("<3405I", table, len(table) - 3405 * 4)
    if n != 3404:
        raise ValueError("bad territory table")
    result = []
    for ident in sorted(set(ids)):
        p = table.index(struct.pack("<III", ident & 65535, 2, ident))
        terrain, count = struct.unpack_from("<II", table, p + 12)
        lake, sea = table[p + 40 : p + 42]
        kind = {
            0x6F69CD12: "Desert",
            0x08CE9142: "Mountain",
            0x74D79F02: "Lake" if lake else "Sea" if sea else "Ocean",
        }.get(terrain)
        if kind and count >= limits[kind]:
            result.append(
                [
                    kind,
                    [i for i, t in enumerate(ids) if t == ident],
                    named.pop(ident, None),
                ]
            )
    if named:
        raise ValueError("unmapped named territory")
    return result


def volcanoes(data, plots):
    # Feature v7 stores ordinary volcanoes in registration order. XP2
    # indexes that vector for both activation and the eruption lottery.
    features = component(data, b"Feature")
    version, table, kinds = struct.unpack_from("<3I", features)
    offset = 12 + 8 * kinds
    (tiles,) = struct.unpack_from("<I", features, offset)
    if (version, table, tiles) != (7, 4, len(plots)):
        raise ValueError("unexpected Feature component")
    offset += 4 + 4 * tiles
    extra, count = struct.unpack_from("<II", features, offset)
    offset += 8
    remaining = {i for i, row in enumerate(plots) if row[1] == "VOLCANO"}
    if extra or count != len(remaining):
        raise ValueError("unexpected volcano registry")
    rows = []
    for _ in range(count):
        version, name, plot, _, active, length, eruptions, size = struct.unpack_from(
            "<8i", features, offset
        )
        if (
            version != 5
            or plot not in remaining
            or length
            or eruptions
            or not 1 <= size <= 7
        ):
            raise ValueError("invalid opening volcano")
        footprint = struct.unpack_from(f"<{size}i", features, offset + 32)
        if footprint[0] != plot:
            raise ValueError("invalid volcano footprint")
        remaining.remove(plot)
        rows.append([plot, name != -1, active])
        offset += 32 + 4 * size + 32  # footprint and two eruption frequency vectors
    return rows


def rivers(data):
    data = component(data, b"River")
    version, count, size = struct.unpack_from("<3I", data)
    if version != 4 or count != size or size > 3404:
        raise ValueError("unexpected river component")
    offset = 12

    def read(n):
        nonlocal offset
        values = struct.unpack_from(f"<{n}i", data, offset)
        offset += 4 * n
        return values

    def vector(width=1):
        (count,) = read(1)
        if not 0 <= count <= 3404:
            raise ValueError("bad river list")
        return read(count * width)

    result = []
    for n in range(count):
        version, name, river = read(3)
        banks, flood = vector(), vector()
        read(1)  # civilization that discovered the river
        if version != 4 or river != n or vector() or vector(4):
            raise ValueError("expected opening river")
        edges = vector(2)
        vector()  # recurrence periods
        vector()  # probabilities
        if not set(flood) <= set(banks) or not set(edges) <= set(banks):
            raise ValueError("bad river bank")
        result.append([name != -1, banks, flood, list(zip(edges[::2], edges[1::2]))])
    return result


def cities(data, *, capitals=False, offsets=None):
    # City v51. Cross-check with the independent city-center district list.
    centers = {(x, y) for ident, x, y in city_centers(data) if ident >= 65536}
    result = []
    for m in re.finditer(struct.pack("<I", 51), data):
        if len(data) - m.start() < 42:
            continue
        _, city, x, y, owner, founder, _, _, _, population = struct.unpack_from(
            "<10i", data, m.start()
        )
        if (
            (x, y) in centers
            and 0 <= owner <= 63
            and city >= 65536
            and 0 < population <= 1000
            and data[m.start() + 40 : m.start() + 42]
            in (b"\0\0", b"\0\1", b"\1\0", b"\1\1")
        ):
            if offsets is not None:
                offsets.append((m.start(), owner, city))
            result.append([x, y, owner, population, city])
            if capitals:
                current, original = data[m.start() + 40 : m.start() + 42]
                result[-1].extend([founder, bool(current), bool(original)])
    if len(result) != len(centers) or {(x, y) for x, y, *_ in result} != centers:
        raise ValueError("city headers disagree with city centers")
    return sorted(result)


def canceled_order(row):
    # UnitOperationDeactivated. The caller requires a matching
    # UnitOperationsCleared outside a unit request for a separate AI order.
    payload = bytes.fromhex(row["payload"])
    name = {
        "682f0f58": "cancel_move",
        "e8f7a6d3": "cancel_fortify",
        "d105a27f": "cancel_swap",
        "78e7601d": "cancel_build_improvement",
    }.get(payload[60:64].hex())
    if len(payload) != 88 or not name:
        return None
    if payload[-24:-8] != bytes.fromhex("b78b54f0000400000100002108000000"):
        raise ValueError("unknown unit reference")
    owner, kind, unit = struct.unpack_from("<HHI", payload, 80)
    if kind != 1:
        raise ValueError("not a unit")
    return {
        "kind": "action",
        "name": name,
        "event_index": row["event_index"],
        "step": row["step"],
        "turn": row["turn"],
        "owner": owner,
        "unit": unit,
    }


def camp_orders(data):
    # Barbarian Instance v15 (game_barbarian.rs). The AI can start a raid
    # before it requests any troops. Read only the types it has requested.
    header = struct.Struct("<6iB15i")
    records = {}
    for m in re.finditer(re.escape(struct.pack("<ii", 15, 63)), data):
        if m.start() + header.size > len(data):
            continue
        v = header.unpack_from(data, m.start())
        x, y, alive = v[4:7]
        if not (
            0 <= x < 74 and 0 <= y < 46 and alive == 1 and v[9] == 1 and v[12] == 5
        ):
            continue
        pos = m.start() + header.size
        if not 0 <= v[-1] <= 32:
            raise ValueError("invalid request count")
        requests = []
        for _ in range(v[-1]):
            (size,) = struct.unpack_from("<I", data, pos)
            pos += 4
            tag = data[pos : pos + size]
            if len(tag) != size or not re.fullmatch(rb"CLASS_[A-Z_]+", tag):
                raise ValueError(f"invalid recruitment class {tag[:32]!r}")
            requests.append(tag.decode())
            pos += size
        if requests:
            if (x, y) in records:
                raise ValueError("duplicate camp")
            records[x, y] = requests
    return [{"x": x, "y": y, "requests": tags} for (x, y), tags in records.items()]


def civic_queues(data, names):
    # Player Culture has two hash/bool tables, followed by a hash/int
    # table for progress and the queue of pending civic choices. Read
    # choices only. A civic can complete without a progress notification.
    n = 61
    tag = struct.pack("<II", n, 996177632)  # Code of Laws
    stride = 4 + 5 * n
    result = []
    for m in re.finditer(re.escape(tag), data):
        start = m.start()
        if not all(data.startswith(tag, start + i * stride) for i in (1, 2)):
            continue
        pos = start + 2 * stride + 4 + n * 8
        (length,) = struct.unpack_from("<I", data, pos)
        if length > n:
            raise ValueError("invalid civic queue")
        queue = [names[data[pos + 4 + 4 * j : pos + 8 + 4 * j]] for j in range(length)]
        if not all(key.startswith("CIVIC_") for key in queue):
            raise ValueError("unknown civic")
        result.append(queue)
    if len(result) != 17:
        raise ValueError(f"found {len(result)} civic queues")
    return result


def with_camp_orders(rows):
    # Read pending orders from the first save after the AI's turn.
    # Only the decisions are replayed. Never import research progress or
    # inject troops. The next activation is still simulated in full.
    pending = []
    for row in rows:
        if pending and row["kind"] == "frame":
            for order in pending:
                if order.get("name") != "deactivate":
                    continue
                owner = order["owner"]
                if owner == 63:
                    order["camps"] = row.pop("camps")
                elif owner == 62:
                    # Windows stores Free Cities after the 15 regular seats
                    # and before Barbarians, even while they own no cities.
                    order["civic_queue"] = row["civic_queues"][15]
                elif 0 <= owner < 15:
                    order["civic_queue"] = row["civic_queues"][owner]
            yield from pending
            pending.clear()
        if pending or row.get("name") == "deactivate":
            pending.append(row)
        else:
            yield row
    yield from pending


def selected_belief(row, owner, beliefs):
    # The second and third fields carry the belief choice and player.
    payload = bytes.fromhex(row["payload"])
    if len(payload) != 64 or struct.unpack_from("<I", payload)[0] != 3:
        raise ValueError("invalid belief event")
    belief, player = struct.unpack_from("<i16xi", payload, 40)
    if player != owner or not 0 <= belief < len(beliefs):
        raise ValueError("invalid belief selection")
    return beliefs[belief]


def prepare(run, limit=None, deals_from=None):
    db = RE / "artifacts/rules/run-1/gameplay.sqlite"
    if digest(db) != RULES:
        raise ValueError("wrong XP2 catalog")
    with sqlite3.connect(f"{db.as_uri()}?mode=ro", uri=True) as conn:
        names = {
            struct.pack("<i", h): t
            for h, t in conn.execute("select Hash,Type from Types")
        }
        names[bytes([255]) * 4] = ""

        def keys(table, column):
            return [
                k
                for (k,) in conn.execute(f"SELECT {column} FROM {table} ORDER BY rowid")
            ]

        deals = read_deals(run, deals_from, keys("Resources", "ResourceType"))
        purchases = {
            0: keys("Units", "UnitType"),
            1: keys("Buildings", "BuildingType"),
        }
        catalogs = {
            "research": keys("Technologies", "TechnologyType"),
            "civic": keys("Civics", "CivicType"),
            "slot_policy": keys("Policies", "PolicyType"),
            "found_pantheon": keys("Beliefs", "BeliefType"),
            "recruit_person": keys("GreatPersonIndividuals", "GreatPersonIndividualType"),
        }
        limits, labels = label_catalog(conn)
        catalogs.update(labels)
    with (run / "trace.jsonl").open("rb") as f:
        header = json.loads(next(f))
        if header["schema"] != "windows-xp2-six-v1":
            raise ValueError("wrong schema")
        yield header
        stack = []
        pending_clear = None
        active = None
        pending_deal = None
        founding = None
        evangelize = None
        for event, line in enumerate(f, 1):
            # FoundReligion selects the identity, then the follower and
            # secondary beliefs before the prophet operation returns.
            if founding is not None:
                if b'"hash":"486d648e"' in line:
                    founding["beliefs"].append(
                        selected_belief(
                            json.loads(line), founding["owner"], catalogs["found_pantheon"]
                        )
                    )
                    if len(founding["beliefs"]) == 2:
                        yield founding
                        founding = None
                    continue
                if b'"kind":"action"' in line or b'"kind":"result"' in line:
                    raise ValueError("missing founding beliefs")
            # The Apostle operation has no parameters. Its nested belief
            # selection uses the same event as a Prophet's founding choices.
            # Rejected requests reach their result without a selection.
            if evangelize is not None and b'"hash":"486d648e"' in line:
                evangelize["belief"] = selected_belief(
                    json.loads(line), evangelize["owner"], catalogs["found_pantheon"]
                )
                yield evangelize
                evangelize = None
                continue
            if event in deals:
                if pending_deal:
                    raise ValueError("missing native deal confirmation")
                pending_deal = deals.pop(event)
            if b'"kind":"event"' in line and b'"hash":"01c9372d"' in line:
                yield confirmed_deal(json.loads(line), pending_deal)
                pending_deal = None
                continue
            if pending_deal:
                deal_effect(pending_deal, json.loads(line))
                continue
            if pending_clear:
                if b'"hash":"383669f1"' in line:
                    ref = struct.pack(
                        "<HHI", pending_clear["owner"], 1, pending_clear["unit"]
                    )
                    if bytes.fromhex(json.loads(line)["payload"]).endswith(ref):
                        yield pending_clear
                pending_clear = None
            if not stack and b'"hash":"a60328c5"' in line:
                pending_clear = canceled_order(json.loads(line))
                # During upkeep, completing a fortification can also emit
                # both events. The simulator handles that on deactivation.
                if pending_clear and pending_clear["owner"] != active:
                    pending_clear = None
                continue
            if b'"kind":"frame"' in line:
                frame = json.loads(line)
                if limit and frame["turn"] > limit:
                    return
                data = read_save(run / frame["file"])
                if hashlib.sha256(data).hexdigest() != frame["sha256"]:
                    raise ValueError(frame["file"])
                frame["random"] = random_state(data, header.get("seed", 42))
                if frame["turn"] == 1:
                    frame["plots"] = opening(data, names)
                    frame["volcanoes"] = volcanoes(data, frame["plots"])
                    frame["rivers"] = rivers(data)
                    frame["territories"] = territories(
                        data,
                        names,
                        limits,
                        catalogs,
                        [s["civ"] for s in header["seats"]],
                    )
                frame["cities"] = cities(data)
                frame["land"] = [
                    [y * 74 + x, tile["owner"]]
                    for (x, y), tile in read_tiles(data, names).items()
                    if tile.get("owner", -1) >= 0
                ]
                frame["camps"] = camp_orders(data)
                frame["civic_queues"] = civic_queues(data, names)
                yield frame
            elif b'"name":"civic_completed"' in line or b'"name":"research_completed"' in line:
                done = json.loads(line)
                done.pop("payload")
                yield dict(done, kind="unlock")
            elif not stack and b'"hash":"da3ef23d"' in line:
                # Title changes are inputs to the isolated governor checks.
                # A village grant inside a unit order belongs to its result.
                grant = json.loads(line)
                payload = bytes.fromhex(grant.pop("payload"))
                amount, owner = struct.unpack_from("<i16xi", payload, 40)
                yield dict(grant, kind="grant", owner=owner, titles=amount)
            # XP2 also emits this event for progress awarded by a village.
            # Only use the report at activation as a choice of current civic.
            elif not stack and b'"name":"civic_selected"' in line:
                a = json.loads(line)
                # Completing a civic can also update every city-state
                # together while another player is active (Online 25367).
                if a["owner"] != active:
                    continue
                a.update(kind="action", name="civic", key=a.pop("type_key"))
                yield a
            elif b'"kind":"action"' in line:
                a = json.loads(line)
                if a["name"] in (
                    "damage",
                    "restore_moves",
                    "restore_attacks",
                    "unit_start",
                    "production",
                ):
                    continue
                if "parent_action" in a:
                    continue
                if evangelize is not None:
                    raise ValueError("unexpected order during evangelization")
                if a["name"] == "found_religion":
                    founding = dict(a, beliefs=[])
                    continue
                if a["name"] == "activate":
                    active = a["owner"]
                elif a["name"] == "deactivate":
                    active = None
                if a["name"] == "finish_moves" and (
                    a["before"]["x"] < 0 or not a["before"]["moves"]
                ):
                    continue
                if a.get("type_key") == "UNITOPERATION_MAKE_TRADE_ROUTE":
                    # Earlier traces labeled the two ends in reverse order.
                    # Read the original parameters without relying on the labels.
                    annotate(a, {a["hash"]: a["type_key"]})
                if a.get("type_key") == "CITYCOMMAND_PURCHASE":
                    p = a["parameters"]
                    table = purchases.get(p["purchase_mode"])
                    if table and 0 <= p["item_index"] < len(table):
                        p["item"] = table[p["item_index"]]
                if a["name"] in catalogs and a["choice"] >= 0:
                    a["key"] = catalogs[a["name"]][a["choice"]]
                if a["name"] in ("unit_operation", "unit_command", "finish_moves"):
                    stack.append(a["event_index"])
                for k in ("tile", "bonuses", "nearby_commanders", "mathematics"):
                    a.pop(k, None)
                if a.get("type_key") == "UNITOPERATION_EVANGELIZE_BELIEF":
                    evangelize = a
                    continue
                yield a
            elif stack and b'"kind":"result"' in line:
                r = json.loads(line)
                if r["action"] == stack[-1]:
                    stack.pop()
                    if evangelize is not None:
                        yield evangelize
                        evangelize = None
                    yield r
            elif b'"kind":"victory"' in line or b'"kind":"footer"' in line:
                footer = json.loads(line)
                footer["condition"] = VICTORIES[footer["victory"]]
                yield footer
    if founding is not None:
        raise ValueError("incomplete religion choice")
    if pending_deal or deals:
        raise ValueError("unmatched working deals")
    if stack:
        raise ValueError("missing unit result")


# Native AI calls for civics, research, religion, districts and tactical direction.
# Geography and all other game rules must consume their own random draws.
CIVIC_CHOICE = "418a51"
RELIGION_CHOICE = "4eead9"
SETTLER_FALLBACK = "4be513"  # Homeland chooses an opening destination at sea.
CHOICES = {CIVIC_CHOICE, RELIGION_CHOICE, SETTLER_FALLBACK, "4fab8f", "3e4b5f", "50e141", "50db00", "50d67d"}


def random_calls(path):
    with path.open("rb") as f:
        for line in f:
            event, seed, count, bound, site, *_ = line.split()
            site = site.decode()
            yield int(event), int(seed), int(count), int(bound), site


def replay(run, limit=None, deals_from=None):
    calls = iter(random_calls(run / "draws.txt"))
    draw = next(calls, None)
    seed = count = None
    buffered = []
    rows = with_camp_orders(prepare(run, limit, deals_from))
    for row, following in pairwise(chain(rows, [None])):
        # CultureAi can vote during activation before city border growth.
        # Only leading votes can be supplied at this boundary. Never move
        # a vote across a game draw or a subsequent action.
        opening = row.get("name") == "activate" and following is not None
        while draw and (
            draw[0] <= row["event_index"]
            or (opening and draw[4] == CIVIC_CHOICE and draw[0] < following["event_index"])
        ):
            event, old, n, bound, site = draw
            if (old, n) != (seed, count):
                raise ValueError(f"draw {n} out of sequence at {event}")
            if site in CHOICES:
                buffered.append([event, old, n, bound])
            seed = (1103515245 * seed + 12345) & 0xFFFFFFFF
            count += 1
            draw = next(calls, None)
        if row["kind"] == "frame":
            if count is None:
                seed, count = row["random"]
            elif [seed, count] != row["random"]:
                raise ValueError(f"wrong draws at {row['file']}")
        if (
            row["kind"] == "result"
            or (row["kind"] == "action" and "before" in row)
            or (row.get("name") == "activate" and row["step"] == 0)
        ):
            row["calls"] = count
        if buffered:
            row["choices"] = buffered
            buffered = []
        if row["kind"] == "footer" and (draw or buffered):
            raise ValueError("unconsumed draws")
        yield row


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    parser.add_argument("--through", type=int)
    parser.add_argument("--deals-from", type=Path)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    name = "game.jsonl" if args.through is None else f"through-{args.through}.jsonl"
    output = args.output or args.run / name
    tmp = output.with_suffix(".tmp")
    with tmp.open("w") as f:
        for row in replay(args.run, args.through, args.deals_from):
            print(json.dumps(row, separators=(",", ":")), file=f)
    tmp.replace(output)
