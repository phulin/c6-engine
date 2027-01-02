"""Extract the XP2 opening and chronological requests from a recording."""

import argparse
import hashlib
import json
import re
import sqlite3
import struct
import zlib
from collections import Counter
from timeline import request_details, records, transitions
from pathlib import Path

from audit import VICTORIES, gameplay_database
from congress import sessions
from deals import confirmed_deal, deal_effect, read_deals
from parameters import annotate
from promises import warning, warnings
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


def opening_agendas(data, agendas):
    # Player::Instance stores the historical and random agenda hashes,
    # followed by their visibility levels. Players serialize in seat order.
    names = {zlib.crc32(k.encode()) ^ 0xffffffff: k for k in agendas}
    pattern = struct.pack("<I", 2) + rb"(.{8})" + struct.pack("<III", 2, 0, 2)
    result = []
    for match in re.finditer(pattern, data, re.DOTALL):
        historical, random = struct.unpack("<II", match[1])
        if historical in names:
            result.append(names[random])
    if len(result) != 6:
        raise ValueError(f"expected six opening agendas, found {result}")
    return result


def agenda_selected(row, agendas):
    payload = bytes.fromhex(row["payload"])
    agenda, owner = struct.unpack_from("<I16xI", payload, 40)
    return dict(kind="selection", name="agenda", owner=owner, key=agendas[agenda],
                turn=row["turn"], step=row["step"], event_index=row["event_index"])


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


def research_tree(data, names):
    """Game::Culture and Game::Techs roll their shared graphs before the first frame."""
    def nodes(first, version, size):
        code = next(k for k, name in names.items() if name == first)
        tag = struct.pack("<II", size, version) + code + b"\x01"
        if data.count(tag) != 1:
            raise ValueError(f"missing or ambiguous {first} tree")
        pos = data.index(tag) + 4
        result = []
        for _ in range(size):
            v, key, active, cost, count = struct.unpack_from("<I4sBiI", data, pos)
            if v != version or active != 1 or cost % 256 or count > size:
                raise ValueError(f"invalid {first} node at {pos}")
            pos += 17
            prereqs = [names[data[j:j+4]] for j in range(pos, pos + 4 * count, 4)]
            result.append((names[key], cost // 256, prereqs))
            pos += 4 * count
        return result
    return dict(techs=nodes("TECH_POTTERY", 3, 77),
                civics=nodes("CIVIC_CODE_OF_LAWS", 6, 61))


def climate_map(data, plots):
    # The Feature v7 component ends with the vector of Ice v2 records.
    # Each entry contains a plot and a hashed sea-level event (or -1).
    def type_hash(name):
        return zlib.crc32(name.encode()) ^ 0xffffffff

    features = component(data, b"Feature")
    frozen = {i for i, tile in enumerate(plots) if tile[1] == "ICE"}
    start = len(features) - 12 * len(frozen)
    if (features[:4] != struct.pack("<I", 7) or start < 8
            or struct.unpack_from("<I", features, start - 4)[0] != len(frozen)):
        raise ValueError("invalid opening ice count")
    events = {type_hash(f"RANDOM_EVENT_SEA_LEVEL_RISE{i}"): i for i in range(1, 8)}
    ice = []
    for version, plot, event in struct.iter_unpack("<III", features[start:]):
        if version != 2 or plot not in frozen:
            raise ValueError("invalid opening ice registry")
        frozen.remove(plot)
        if event != 0xffffffff:
            ice.append((plot, events[event]))

    terrain = component(data, b"Terrain")
    version, count = struct.unpack_from("<II", terrain)
    if version != 6 or count > len(plots):
        raise ValueError("invalid lowland registry")
    zones = {type_hash(f"COASTAL_LOWLAND_{i}M"): i for i in range(1, 4)}
    lowlands = []
    for i in range(count):
        version, zone, plot = struct.unpack_from("<III", terrain, 8 + 33 * i)
        if version != 9 or plot >= len(plots):
            raise ValueError("invalid opening lowland")
        lowlands.append((plot, zones[zone]))
    return {"melting_ice": ice, "lowlands": lowlands}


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
    version, next_id, size = struct.unpack_from("<3I", data)
    if version != 4 or not size <= next_id <= 3404:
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

    # Array indices are Windows river IDs. Map generation can leave gaps.
    result = [[False, (), (), []] for _ in range(next_id)]
    for _ in range(size):
        version, name, river = read(3)
        banks, flood = vector(), vector()
        read(1)  # civilization that discovered the river
        if (version != 4 or not 0 <= river < next_id or not banks
                or result[river][1] or vector() or vector(4)):
            raise ValueError("expected opening river")
        edges = vector(2)
        vector()  # recurrence periods
        vector()  # probabilities
        if not set(flood) <= set(banks) or not set(edges) <= set(banks):
            raise ValueError("bad river bank")
        result[river] = [name != -1, banks, flood, list(zip(edges[::2], edges[1::2]))]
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


def work_created(row):
    # GreatWorkCreated carries the city location, global list index,
    # building collection index and creator component. Relics have no unit.
    fields = struct.unpack("<28I", bytes.fromhex(row["payload"]))
    if fields[0] != 5 or fields[1] != 0x8C468E3C or (
        fields[12], fields[17], fields[22]
    ) != (0xA1FBC372, 0xD6FCF3E4, 0xF0548BB7):
        raise ValueError("invalid GreatWorkCreated report")
    return dict(
        event_index=row["event_index"], kind="work_created", turn=row["turn"],
        x=fields[5], y=fields[6], work=fields[16], building=fields[21],
        owner=fields[26] & 0xFFFF, creator=fields[27],
    )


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
    db = gameplay_database(run)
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
        agendas = keys("Agendas", "AgendaType")
        limits, labels = label_catalog(conn)
        catalogs.update(labels)
    with (
        (run / "trace.jsonl").open("rb") as f,
        (run / "origins.jsonl").open("rb") as origins,
        (run / "draws.txt").open() as draws,
    ):
        outcomes, strikes = request_details(f, limit)
        f.seek(0)
        header = json.loads(next(f))
        if header["schema"] != "windows-xp2-six-v1":
            raise ValueError("wrong schema")
        yield header
        stack = []
        pending_clear = None
        active = None
        pending_deal = None
        deal_reactions = []
        request = None
        refund = None
        promises = {}
        for event, line, a in records(f, origins, draws, catalogs["civic"], limit):
            if line is None:
                if a["name"] == "tech_added":
                    a["key"] = catalogs["research"][a["tech"]]
                # War and peace terms can generate quest draws or complete
                # a minor's civic before the host confirms the enclosing deal.
                if pending_deal:
                    deal_reactions.append(a)
                else:
                    yield a
                continue
            if refund:
                # A refund identifies only the requester. The following
                # grievance identifies which player refused this request.
                if b'"hash":"7989583f"' not in line:
                    raise ValueError(f"missing refusal grievance at {event}")
                target, owner = struct.unpack_from(
                    "<i16xi", bytes.fromhex(json.loads(line)["payload"]), 40)
                if request["owner"] != owner:
                    raise ValueError(f"wrong grievance owner at {event}")
                yield from warning(promises[owner, request["turn"]], request, refund, target)
                request = refund = None
                continue
            if b'"hash":"7124e66b"' in line and b'"kind":"event"' in line:
                yield agenda_selected(json.loads(line), agendas)
                continue
            if b'"hash":"1a71e9f0"' in line and b'"kind":"event"' in line:
                yield work_created(json.loads(line))
                continue
            if a and a["name"] == "add_belief":
                event_data = json.loads(line)
                a.update(key=selected_belief(event_data, a["owner"], catalogs["found_pantheon"]),
                         turn=event_data["turn"], step=event_data["step"])
                yield a
                continue
            if event in deals:
                if pending_deal:
                    raise ValueError("missing native deal confirmation")
                pending_deal = deals.pop(event)
            if b'"kind":"event"' in line and b'"hash":"01c9372d"' in line:
                order = confirmed_deal(json.loads(line), pending_deal)
                if deal_reactions:
                    order["event_index"] = pending_deal["event_index"]
                yield order
                yield from deal_reactions
                deal_reactions.clear()
                pending_deal = None
                continue
            if pending_deal:
                deal_effect(pending_deal, json.loads(line))
                continue
            if b'"hash":"68e7d3da"' in line:
                event_data = json.loads(line)
                reason, _, delta, owner = struct.unpack_from(
                    "<i16xi16xi16xi", bytes.fromhex(event_data["payload"]), 20)
                call = dict(event_index=event, step=event_data["step"],
                            turn=event_data["turn"], owner=owner, reason=reason)
                if request:
                    key = request["owner"], request["turn"]
                    if key not in promises:
                        promises[key] = warnings(run, *key)
                    if reason == 9 and len({p for p, _, ok in promises[key] if not ok}) > 1:
                        refund = call
                        continue
                    yield from warning(promises[key], request, call)
                    request = None
                elif reason == 10 and delta < 0:
                    request = call
                continue
            if pending_clear:
                if b'"hash":"383669f1"' in line:
                    ref = struct.pack(
                        "<HHI", pending_clear["owner"], 1, pending_clear["unit"]
                    )
                    if bytes.fromhex(json.loads(line)["payload"]).endswith(ref):
                        yield dict(pending_clear, kind="clear")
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
                data = read_save(run / frame["file"])
                if hashlib.sha256(data).hexdigest() != frame["sha256"]:
                    raise ValueError(frame["file"])
                frame["random"] = random_state(data, header.get("seed", 42))
                if frame["turn"] == 1:
                    frame["agendas"] = opening_agendas(data, agendas)
                    frame["plots"] = opening(data, names)
                    frame["volcanoes"] = volcanoes(data, frame["plots"])
                    frame.update(climate_map(data, frame["plots"]))
                    frame["rivers"] = rivers(data)
                    frame["research"] = research_tree(data, names)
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
                a.update(kind="selection", name="civic", key=a.pop("type_key"))
                yield a
            elif a is not None:
                if a["name"] == "player_operation":
                    a["processed_at"] = outcomes.pop(a["event_index"])
                if a["name"] == "unit_start" and stack and a.get("parent_action")==stack[-1][0]:
                    stack[-1][1].append(a["event_index"])
                if a["name"] in (
                    "damage",
                    "restore_moves",
                    "restore_attacks",
                    "unit_start",
                    "production",
                ):
                    continue
                if "parent_action" in a and "before" in a:
                    continue
                if a["name"] in ("activate", "deactivate"):
                    a["kind"] = "phase"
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
                if a.get("type_key") == "CITYCOMMAND_RANGE_ATTACK":
                    a["origin_x"], a["origin_y"] = strikes.pop(event)
                if a.get("type_key") == "CITYCOMMAND_PURCHASE":
                    p = a["parameters"]
                    table = purchases.get(p["purchase_mode"])
                    if table and 0 <= p["item_index"] < len(table):
                        p["item"] = table[p["item_index"]]
                if a["name"] in catalogs and a["choice"] >= 0:
                    a["key"] = catalogs[a["name"]][a["choice"]]
                if a["name"] in ("unit_operation", "unit_command", "finish_moves"):
                    stack.append((a["event_index"], []))
                for k in ("tile", "bonuses", "nearby_commanders", "mathematics"):
                    a.pop(k, None)
                yield a
            elif stack and b'"kind":"result"' in line:
                r = json.loads(line)
                if r["action"] == stack[-1][0]:
                    _, r["starts"] = stack.pop()
                    yield r
            elif b'"kind":"victory"' in line or b'"kind":"footer"' in line:
                footer = json.loads(line)
                footer["condition"] = VICTORIES[footer["victory"]]
                yield footer
    if request:
        raise ValueError("missing promise response")
    if any(promises.values()):
        raise ValueError("missing warning for saved promise")
    if outcomes:
        raise ValueError("unconsumed player operations")
    if pending_deal or (deals and limit is None):
        raise ValueError("unmatched working deals")
    if stack:
        raise ValueError("missing unit result")


def replay(run, limit=None, deals_from=None):
    seed = count = None
    rows = transitions(prepare(run, limit, deals_from))
    for row in sessions(rows, run):
        if row["kind"] == "draw":
            if (row["seed"], row["draw"]) != (seed, count):
                raise ValueError(f"draw out of sequence at {row['event_index']}")
            seed = (1103515245 * seed + 12345) & 0xFFFFFFFF
            count += 1
        elif row["kind"] == "frame":
            if count is None:
                seed, count = row["random"]
            elif [seed, count] != row["random"]:
                raise ValueError(f"wrong draws at {row['file']}")
        elif "before" in row or row["kind"] == "result":
            row["calls"] = count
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
