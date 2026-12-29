"""Recover XP2 PlayerStats and unit records for GOTM 222."""

import argparse
import json
from pathlib import Path
import re
import struct
import sys


def minor_slots(path, save):
    # Configuration properties are grouped by player, not sorted by seat.
    data = path.read_bytes()

    def integer(key, kind, end):
        marker = struct.pack("<4I", save.type_id(key), kind, 0, 0)
        offset = data.rindex(marker, 0, end)
        return struct.unpack_from("<I", data, offset + 16)[0]

    seed = integer("GAME_SYNC_RANDOM_SEED", 3, len(data))
    slots = []
    for m in re.finditer(rb"LEADER_MINOR_CIV_([A-Z_]+)\0", data):
        pos = m.start()
        seat = integer("PLAYER_ID", 2, pos)
        status = integer("SLOT_STATUS", 2, pos)
        slots.append((seat, status, m[1].decode()))
    slots.sort()
    save.require([seat for seat, _, _ in slots] == list(range(6, 54)), "minor seats")
    return seed, slots


def ratings(core, stats, save, *, activated=False):
    # The v27 prefix serializes the gold contribution immediately after
    # total strength. Use the independent turn history to identify the seat.
    row = struct.Struct("<10i")
    candidates = []
    for marker in re.finditer(b"\x1b\0\0\0", core):
        if marker.end() + row.size > len(core):
            break
        melee, ranged, bombard, total, gold, air, land, naval, kills, camps = row.unpack_from(
            core, marker.end()
        )
        if (gold, kills, camps) != (stats["Gold"] // 12, stats["BarbariansKilled"],
                                    stats["BarbarianCampsCleared"]):
            continue
        # Total truncates once, while each domain and gold truncate separately.
        # The opening's other major players have not activated yet.
        if activated and land == 0:
            continue
        if min(melee, ranged, bombard, air, land, naval) < 0:
            continue
        if 0 <= total - gold - air - land - naval <= 3:
            candidates.append(dict(melee=melee, ranged=ranged, bombard=bombard,
                                   total=total, gold=gold, air=air, land=land, naval=naval))
    save.require(len(candidates) == 1, "no unique military stats record")
    return candidates[0]


def global_construction(core, save):
    # Game::Stats v4 serializes units and buildings together. The player
    # construction vector instead precedes projects in Player::Stats v27.
    header = struct.pack("<III", 4, 144, save.type_id("UNIT_SETTLER"))
    hit, = re.finditer(re.escape(header), core)
    pos = hit.start() + 8
    units = dict(struct.iter_unpack("<II", core[pos:pos + 144 * 8]))
    pos += 144 * 8
    save.require(len(units) == 144 and struct.unpack_from("<I", core, pos)[0] == 138,
                 "Game::Stats unit and building counts")
    buildings = dict(struct.iter_unpack("<II", core[pos + 4:pos + 4 + 138 * 8]))
    save.require(len(buildings) == 138, "global building vector")
    return dict(units=sum(units.values()), buildings=sum(buildings.values()),
                markets=buildings[save.type_id("BUILDING_MARKET")])


def construction_counts(core, stats, save, peaks):
    # Seat zero's Stats v27 ends its construction counters with the project
    # vector. The first Units cost table follows in the same player block.
    prefix = struct.pack("<11I", 27, *(peaks[k] for k in
                         ("melee", "ranged", "bombard", "total", "gold", "air", "land", "naval")),
                         stats["BarbariansKilled"], stats["BarbarianCampsCleared"])
    start, = re.finditer(re.escape(prefix), core)
    projects = struct.pack("<II", 38, save.type_id("PROJECT_REPAIR_OUTER_DEFENSES"))
    end = core.index(projects, start.end())
    counters = end - 144 * 8
    favor, _, _, _, count = struct.unpack_from("<5I", core, counters - 20)
    save.require(count == 144 and favor == stats["Favor"], "construction counters")
    marker = struct.pack("<II", count, save.type_id("UNIT_SETTLER"))
    prices = core.index(marker, end) + 4
    def vector(offset):
        return dict(struct.iter_unpack("<II", core[offset:offset + count * 8]))
    built, costs = vector(counters), vector(prices)
    save.require(len(built) == count and list(built) == list(costs), "unit vector order")
    save.require(core.startswith(marker, prices + count * 8), "unit cost modifiers")
    # Moment payloads give a collection index, while both v27 vectors
    # store type hashes in collection order.
    military = {}
    for name in ("SCOUT", "SPEARMAN", "ZULU_IMPI", "HEAVY_CHARIOT", "KNIGHT", "BOMBARD", "ARTILLERY"):
        key = save.type_id("UNIT_" + name)
        military[name.lower()] = dict(index=list(built).index(key), constructed=built[key])
    return military, {k.lower(): [built[key], costs[key]] for k in ("SETTLER", "BUILDER", "TRADER")
            for key in [save.type_id("UNIT_" + k)]}


def power_table(core, save, base, width, names):
    # Power v10. No free sources, project loads or modifier demand in 777255.
    matches = []
    for pos in range(base + 4400, base + 4800):
        v, free, temp, demand, extra, ever, last, count = struct.unpack_from("<5iB2i", core, pos)
        if (v == 10 and free == extra == count == 0 and ever <= 1 and 0 <= last <= 211
                and 0 <= temp <= demand <= 20*256 and temp % 256 == demand % 256 == 0):
            matches.append((pos, temp, demand, ever, last))
    (pos, temp, demand, ever, last), = matches
    r = save.Reader(core, pos + 29)
    coal = save.type_id("RESOURCE_COAL")
    received, loads, generated = [], [], []
    for _ in range(r.count()):
        v, amount, fuel, owner, host = r.read("iiIii")
        save.require((v, fuel, owner) == (10, coal, 131072), "temporary source")
        received.append([host, amount])
    for _ in range(r.count()):
        v, amount, building, project = r.read("iiIi")
        save.require((v, project) == (10, -1), "consumer")
        loads.append([names[building], amount])
    for _ in range(r.count()):
        v, amount, fuel, cost, owner, dest, x, y = r.read("iiI5i")
        save.require((v, fuel, owner) == (10, coal, 131072), "generator")
        generated.append([dest, amount, cost, x + width*y])
    save.require(r.read("i") == (0,) and sum(n for _, n in received) == temp
                 and sum(n for _, n in loads) == demand, "city power totals")
    return dict(received=received, loads=loads, generated=generated, ever=bool(ever), last=last)


def check_marsh_routes(core, save, pair):
    # Active Trade v3 edges carry a v4 itinerary. Only the submitted
    # snapshot can rule out a route. Earlier paths are unknown.
    ids = {c["plot"]: c["id"] for c in pair["cities"]}
    marker = struct.pack("<iI", 6, save.type_id("YIELD_FOOD"))
    routes = set()
    venice = []
    incoming = []
    foreign = []
    domestic = []
    for hit in re.finditer(re.escape(marker), core):
        r = save.Reader(core, hit.start() - 52)
        edge, _, version, uid, turn = r.read("5i")
        if (edge, version) != (3, 4):
            continue
        trader, unit, _, _ = r.read("4i")
        src, origin, dst, dest = r.read("h2xih2xi")
        if (src and dst) or (not core[hit.start() + 104] and (src, dst, turn) != (0, 12, 197)):
            continue
        for _ in range(2):
            save.require(r.count() == 6, "trade yields")
            r.read("Ii" * 6)
        active, starts, ends = r.read("Bii")
        path = r.read("i" * r.count(256))
        cursor, outbound = r.read("iB")
        if src == 0:
            header = struct.pack("<iiII", unit & 65535, 28, unit, save.type_id("UNIT_TRADER"))
            pos = core.find(header, 2334231, 2618000)
            if not active:
                save.require(pos == -1 and starts == ends == outbound == 1, "Venice traders")
                venice.append((path[0], path[-1], cursor, path[cursor]))
                continue
            save.require(pos >= 0 and trader & 65535 == src, "active Zulu trader")
            x, y = struct.unpack_from("<ii", core, pos + 32)
            save.require(path[cursor] == x + 74*y, "active trader position")
            leg = len(path) - 1
            steps = max(1, pair["end"]["turn"] - turn)
            save.require(cursor == leg - abs(leg - steps % (2*leg)), "trader progress")
        save.require(active == 1 and starts == ends + 1 and 2238 not in path, "2238 trade")
        for owner, city, plot in [(src, origin, path[0]), (dst, dest, path[-1])]:
            if owner == 0:
                save.require(ids[plot] == city, "trade endpoint")
        save.require(path[0] not in (1510, 1762, 1833, 1543), "outgoing trade")
        if src == dst:
            domestic.append(uid)
        else:
            foreign.append((turn, src, path[0], dst, path[-1]))
        if path[-1] == 1510:
            save.require(src == dst == 0 and trader & 65535 == src, "domestic route")
            incoming.append(dict(turn=turn, path=path, plot=x + 74*y))
        routes.add(uid)
    save.require(sorted(venice) == [(1578, 1058, 5, 1279), (1798, 1058, 6, 1354)],
                 "last Venice paths")
    save.require(len(routes) == 15 and len(incoming) == 1, "active routes")
    save.require(len(domestic) == 8 and sorted(foreign) == [
        (172, 14, 2475, 0, 2322), (197, 0, 1578, 14, 2475),
        (197, 0, 1578, 18, 2765), (202, 14, 2475, 0, 2180),
        (205, 8, 1942, 0, 1643), (209, 1, 2632, 0, 2026),
        (211, 0, 1454, 11, 1444)], "international routes")
    # The three international destinations are single-city players. Check
    # every placed district through the City ID and IsComplete in v15.
    board = pair["end"]
    for seat, sites in [(11, [(1444, "CITY_CENTER", 1), (1520, "THEATER", 1),
                              (1442, "NEIGHBORHOOD", 0)]),
                        (14, [(2475, "CITY_CENTER", 1), (2550, "HARBOR", 1)]),
                        (18, [(2765, "CITY_CENTER", 1)])]:
        placed = {n for n, p in enumerate(board["plots"])
                  if p.get("saved_owner") == seat and p.get("placed")}
        save.require(placed == {n for n, _, _ in sites}, "foreign district plots")
        for n, kind, complete in sites:
            y, x = divmod(n, board["width"])
            marker = struct.pack("<iiiI", x, y, 65536, save.type_id("DISTRICT_" + kind))
            hit, = re.finditer(re.escape(marker), core)
            save.require(struct.unpack_from("<i", core, hit.start()-8) == (15,) and
                         core[hit.end()+20] == complete, "foreign district completion")
    return incoming[0]


def queue_222(core, save, start, end, locations, damage):
    # City v51 stores the three flat production changes immediately before
    # its yield vectors. BuildQueue v16 ends at Buildings v10. This save
    # has at most two orders and four extra bytes on a training front.
    bonuses = struct.unpack_from("<3i", core, start + 315)
    save.require(struct.unpack_from("<iI", core, start + 333) ==
                 (6, save.type_id("YIELD_FOOD")), "city yield vector")
    (pos, count, train), = [
        (pos, n, unit) for unit in (0, 1) for n in range(3)
        for pos in [end - 10227 - 36*n - 4*unit]
        if struct.unpack_from("<2i", core, pos) == (16, n)
    ]
    orders = [struct.unpack_from("<i4xI", core, pos + 20 + 36*i) for i in range(count)]
    save.require(train == bool(orders and orders[0][0] == 0) and all(
        (t == 1 and k in locations) or (t == 0 and k in [
            save.type_id("UNIT_" + name) for name in ("TANK", "BUILDER", "TRADER")
        ]) for t, k in orders), "production orders")

    def table(offset):
        r = save.Reader(core, end - offset)
        rows = dict(r.read("Ii") for _ in range(r.count()))
        save.require(list(rows) == list(locations), "building account keys")
        return rows

    factors = table(5455)
    progress = table(9371)

    def building(key):
        return save.type_id("BUILDING_" + key.upper())

    kinds = "stable barracks armory military_academy workshop factory coal_power_plant consulate".split()
    intact = [k for k in kinds if locations[building(k)] >= 0 and not damage[building(k)]]
    # Unit progress and local modifiers use the same collection order as
    # the player-wide multiplier immediately following the cost vector.
    def units(offset):
        r = save.Reader(core, end - offset)
        rows = dict(r.read("Ii") for _ in range(r.count()))
        save.require(len(rows) == 144, "queue unit accounts")
        return rows

    invested = units(7431)
    modifiers = units(4347)
    save.require(list(invested) == list(modifiers), "local multiplier order")
    return dict(bonuses=bonuses, orders=orders, intact=intact,
                unit_keys=list(invested), military_q8=list(modifiers.values()),
                invested_q8={i: n for i, n in enumerate(invested.values()) if n},
                lab=building("research_lab"), lab_progress=progress[building("research_lab")],
                consulate_progress=progress[building("consulate")],
                wonders={k: factors[building(k)] for k in
                         ("oracle", "petra", "forbidden_city", "ruhr_valley", "eiffel_tower")})


def strategic_production(core, pair, save):
    from faith_218 import job_plots
    import fertility
    incoming = check_marsh_routes(core, save, pair)
    extra = fertility.read(save, core, pair["end"]["plots"])
    # Player::Resources v16. The accumulated rates are Q8. Reservations,
    # free extraction and cap modifiers follow the luxury assignments.
    names = "ALUMINUM COAL HORSES IRON NITER OIL URANIUM".split()
    stock = {}
    for i, name in enumerate(names):
        key = save.type_id("RESOURCE_" + name)
        k, size, amount, imports, exports = struct.unpack_from("<I4i", core, 2322807 + i * 20)
        save.require(k == key and size == 3 and imports == exports == 0, "resource stock")
        def field(start):
            k, n = struct.unpack_from("<Ii", core, start + i * 8)
            save.require(k == key, "resource ledger order")
            return n
        stock[name.lower()] = dict(amount=amount, extracted_q8=field(2323411),
                                   reserved=field(2324235), free=field(2326415),
                                   cap_bonus=field(2327287), power_q8=field(2328159),
                                   units=field(2625383))

    # Climate v28 is independent of the demand counters. The first pair
    # of quantities includes the unit usage factor and the second does not.
    climate = save.Reader(core, 19536140)
    save.require(climate.read("ii") == (28, 3), "consumption table")
    for seat, name in [(0, "coal"), (2, "coal"), (0, "oil")]:
        version, player, k, total, turn, raw, raw_turn = climate.read("iiI4i")
        save.require((version, player, k) == (28, seat, save.type_id("RESOURCE_" + name.upper())),
                     "consumption row")
        if not seat:
            stock[name].update(total=total, turn=turn, raw=raw, raw_turn=raw_turn)

    # Construction histories omit inherited buildings. Check the locations
    # and pillage flags in each city's complete Buildings v10 arrays.
    sites, power, science = [], {}, {}
    count = 138
    marker = struct.pack("<iiI", 10, count, save.type_id("BUILDING_MONUMENT"))
    for c in pair["cities"]:
        y, x = divmod(c["plot"], pair["end"]["width"])
        start = core.index(struct.pack("<5i", 51, c["id"], x, y, 0))
        base = core.index(marker, start + 18000, start + 22000) + 8
        flags = base + count * 6 + 4
        save.require(struct.unpack_from("<i", core, flags - 4)[0] == count, "damage vector")
        locations = dict(struct.iter_unpack("<Ih", core[base:flags-4]))
        damage = dict(struct.iter_unpack("<IB", core[flags:flags + count * 5]))
        save.require(len(locations) == count and list(locations) == list(damage), "building order")
        # Buildings v10 has separate percentage, flat and envoy arrays.
        # Flat changes can precede construction of the target building.
        r = save.Reader(core, base + 3186)
        percent, flat, envoys = [[r.read("IIi") for _ in range(r.count())] for _ in range(3)]
        y = save.type_id("YIELD_SCIENCE")
        campus = [save.type_id("BUILDING_" + b) for b in ("LIBRARY", "UNIVERSITY", "RESEARCH_LAB")]
        save.require(len(envoys) == 26 and all(k in locations for k, _, _ in percent + flat + envoys),
                     "building yield arrays")
        def bonuses(rows):
            return [sum(n for k, t, n in rows if k == b and t == y) for b in campus]
        original, previous, liberator = struct.unpack_from("<3i", core, start + 20)
        science[c["plot"]] = dict(original=original, occupied=core[start + 58],
                                 percent=bonuses(percent), flat=bonuses(flat), envoys=bonuses(envoys))
        monument = save.type_id("BUILDING_MONUMENT")
        science[c["plot"]]["amenities"] = local_amenities(core, save, start, locations, damage)
        science[c["plot"]]["monument"] = locations[monument] >= 0 and not damage[monument]
        science[c["plot"]]["queue"] = queue_222(core, save, start, base-8, locations, damage)
        consulate = save.type_id("BUILDING_CONSULATE")
        faith = save.type_id("YIELD_FAITH")
        def grants(rows, building, yields):
            return [sum(n for b, t, n in rows if b == building and t == save.type_id("YIELD_" + key))
                    for key in yields]
        save.require(locations[consulate] == (2323 if c["plot"] == 2322 else -1)
                     and not damage[consulate], "Consulate site")
        science[c["plot"]]["consulate"] = dict(
            faith=sum(n for b, t, n in flat if b == consulate and t == faith),
            envoys=grants(envoys, consulate, ["GOLD", "CULTURE", "FAITH"]),
            temple=grants(envoys, save.type_id("BUILDING_TEMPLE"), ["FAITH"])[0])
        # Signed, ordinary building adjustments. These are independent
        # of the separate envoy table and of whether a building exists.
        changes = {}
        for name in ("BARRACKS STABLE ARMORY MILITARY_ACADEMY SEAPORT STAR_FORT "
                     "RESEARCH_LAB COAL_POWER_PLANT FOSSIL_FUEL_POWER_PLANT POWER_PLANT").split():
            b = save.type_id("BUILDING_" + name)
            save.require(b in locations, "policy target")
            key = {"STAR_FORT": "renaissance_walls", "FOSSIL_FUEL_POWER_PLANT": "oil_power_plant",
                   "POWER_PLANT": "nuclear_power_plant"}.get(name, name.lower())
            changes[key] = [sum(n for k, t, n in flat if k == b and t == save.type_id("YIELD_" + label))
                            for label in ("GOLD", "SCIENCE", "CULTURE")]
        science[c["plot"]]["changes"] = changes
        if c["plot"] == 2238:
            save.require([locations[b] for b in campus] == [2237, 2237, -1]
                         and not any(damage[b] for b in campus), "2238 Campus")
        if c["plot"] == 2180:
            save.require((original, previous, liberator) == (1, 1, -1), "2180 ownership")
            save.require([locations[b] for b in campus] == [2033]*3 and not any(damage[b] for b in campus),
                         "2180 Campus buildings")
            save.require(all(locations[save.type_id("BUILDING_" + b)] < 0 for b in
                             ("MILITARY_ACADEMY", "SEAPORT", "STAR_FORT", "PALACE")),
                         "2180 other Science sources")
        # Citizens v2 stores ordinary workers (including the free center)
        # and forced workers separately. The last conquest has a graph
        # sample before its actual population is restored.
        pos = core.index(struct.pack("<3i", 2, 37, 1), start + 2200, start + 2500)
        _, count1, *jobs = struct.unpack_from("<78i", core, pos)
        save.require(count1 == jobs[37] == 37 and jobs[-1] == 6, "city assignments")
        worked = [q for q, regular, forced in zip(job_plots(c["plot"], pair["end"]["width"]),
                  jobs[:37], jobs[38:-1], strict=True) if q != c["plot"]
                  for _ in range(forced + regular)]
        population, = struct.unpack_from("<i", core, start + 36)
        save.require(len(worked) == population and all(pair["end"]["plots"][q]["oc"] == c["id"]
                      for q in worked), "working citizens")
        science[c["plot"]]["worked"] = worked
        idle, ordinary = struct.unpack_from("<ii", core, pos + 376)
        save.require((idle, ordinary) == (0, sum(jobs[1:37])) and jobs[38] == 0,
                     "citizen counters")
        science[c["plot"]]["locked"] = [q for q, n in zip(
            job_plots(c["plot"], pair["end"]["width"]), jobs[38:-1], strict=True)
            for _ in range(n)]
        if c["plot"] == 2322:
            save.require(all(q not in extra for q in worked + [2322]), "2322 disaster yields")
        if c["plot"] in (1510, 1762, 1833, 1543, 2602):
            save.require(all(extra.get(q, [0]*6)[3] == 0 for q in worked + [c["plot"]]),
                         "worked Science from disasters")
            expected = {
                1510: {"LIBRARY": 1659, "UNIVERSITY": 1659, "RESEARCH_LAB": 1659,
                       "STABLE": 1434, "ARMORY": 1434, "MILITARY_ACADEMY": 1434, "ZOO": 1657},
                1762: {"LIBRARY": 1836, "ZOO": 1760, "MILITARY_ACADEMY": 1911,
                       "AMPHITHEATER": 1761, "MUSEUM_ARTIFACT": 1761},
                1833: {"LIBRARY": 1757, "UNIVERSITY": 1757},
                1543: {"MILITARY_ACADEMY": 1393},
                2602: {"LIBRARY": 2453, "UNIVERSITY": 2453, "SHRINE": 2601,
                       "TEMPLE": 2601, "SYNAGOGUE": 2601},
            }[c["plot"]]
            targets = {"LIBRARY", "UNIVERSITY", "RESEARCH_LAB", "ZOO", "MILITARY_ACADEMY",
                       "SEAPORT", "STAR_FORT"}
            if c["plot"] == 2602:
                targets.update(["ARENA", "STADIUM"])
            for name in sorted(targets.union(expected)):
                b = save.type_id("BUILDING_" + name)
                save.require(locations[b] == expected.get(name, -1) and not damage[b], name)
        if c["plot"] == 2238:
            save.require(all(extra.get(q, [0]*6)[3] == 0 for q in worked + [2238]), "fertility")
        # CulturalIdentity v14. The T211 acquisition has no previous
        # activation and therefore no cached loyalty level yet.
        row = identity_row(core, save, start)
        level = sum(row[1] // 256 > limit for limit in (25, 50, 75))
        expected = 0xffffffff if c["plot"] == 2602 else save.type_id(f"LOYALTY_LEVEL_{level}")
        save.require(0 <= row[1] <= 25600 and row[15] == expected, "city loyalty level")
        if c["plot"] == 2238:
            save.require(row[1] == 100 * 256, "2238 loyalty")
        science[c["plot"]].update(loyalty_q8=row[1], last_q8=row[2], trend=row[4],
                                  trend_turns=row[5], loyalty_modifiers_q8=row[14])

        # Gold v11 follows Culture v17. The debt lies between the last
        # district cost and the building faith purchase flags.
        gold = core.index(struct.pack("<iii", 11, 0, 144), pos + 400, pos + 1100)
        debt, flags_count, first = struct.unpack_from("<iiI", core, gold + 2704)
        save.require(flags_count == count and first == save.type_id("BUILDING_MONUMENT")
                     and debt >= 0, "siphon balance")
        science[c["plot"]]["siphoned"] = debt

        names = {}
        for name in ("BARRACKS STABLE ARMORY MILITARY_ACADEMY COAL_POWER_PLANT FACTORY "
                     "RESEARCH_LAB BROADCAST_CENTER STOCK_EXCHANGE").split():
            k = save.type_id("BUILDING_" + name)
            if locations[k] >= 0:
                save.require(any(d["plot"] == locations[k] and d["complete"] for d in c["districts"]),
                             "building host")
                sites.append([c["plot"], locations[k], name.lower(), damage[k]])
                names[k] = name.lower()
        power[c["plot"]] = power_table(core, save, base, pair["end"]["width"], names)

        # District v15 ends with four integers, siege and pillage after
        # the ten Great Person classes. The preceding arrays vary by site.
        for d in c["districts"]:
            if d["type"] == "DISTRICT_CAMPUS":
                loc = struct.pack("<3iI", d["x"], d["y"], c["id"], save.type_id(d["type"]))
                pos = core.index(loc, 2240000, 2313457) - 8
                # District v15 follows flat and base changes with the adjacency vector.
                save.require(struct.unpack_from("<i", core, pos)[0] == 15, "Campus version")
                key, value = struct.unpack_from("<Ii", core, pos + 153 + 4 + 3*8)
                save.require(key == y, "Campus Science")
                science[c["plot"]]["adjacency_percent"] = value
                mirror = struct.unpack_from("<iiII", core, pos + 325)
                save.require(mirror == (1, 15, y, save.type_id("YIELD_PRODUCTION")),
                             "one Campus Science to Production mirror")
            if (d["type"] not in ("DISTRICT_COMMERCIAL_HUB", "DISTRICT_ENTERTAINMENT_COMPLEX",
                                  "DISTRICT_DAM")
                    and d["plot"] not in (2676, 1344, 2237, 2249, 2323, 2601, 1757, 1836, 1761, 1835)
                    and not any(b[1] == d["plot"] for b in sites)):
                continue
            loc = struct.pack("<3iI", d["x"], d["y"], c["id"], save.type_id(d["type"]))
            pos = core.index(loc, 2240000, 2313457) - 8
            save.require(struct.unpack_from("<i", core, pos)[0] == 15, "district version")
            classes = struct.pack("<iI", 10, save.type_id("GREAT_PERSON_CLASS_GENERAL"))
            first = core.index(classes, pos, pos + 512) + 4
            save.require(core[first + 10 * 8 + 17] == 0, "pillaged strategic district")

    # Join the v51 city to its v16 queue. Of the unit arrays followed by
    # district arrays, only progress is immediately followed by projects.
    city, = [c for c in pair["cities"] if c["plot"] == 1798]
    y, x = divmod(city["plot"], pair["end"]["width"])
    header = struct.pack("<5i", 51, city["id"], x, y, 0)
    save.require(core.count(header) == 1, "Zulu city header")
    pos = core.index(header)
    save.require(struct.unpack_from("<i", core, pos + 32)[0] == city["id"], "city AI ID")
    unit = struct.pack("<II", 144, save.type_id("UNIT_SETTLER"))
    district = struct.pack("<II", 36, save.type_id("DISTRICT_CITY_CENTER"))
    project = struct.pack("<II", 38, save.type_id("PROJECT_REPAIR_OUTER_DEFENSES"))
    start, = [pos + m.start() + 4 for m in re.finditer(re.escape(unit), core[pos:pos + 23000])
              if core.startswith(district, pos + m.start() + 1156)
              and core.startswith(project, pos + m.start() + 1448)]
    progress = list(struct.iter_unpack("<Ii", core[start:start + 144 * 8]))
    save.require(len(dict(progress)) == 144 and progress[54][0] == save.type_id("UNIT_BOMBARD"),
                 "unit production accounts")
    # Game::Eras PlayerChoices v30. Seat zero has no remaining choices,
    # and three active dedications in the four-option Industrial list.
    options = [save.type_id("COMMEMORATION_" + key) for key in
               ("EXPLORATION", "ECONOMIC", "INDUSTRIAL", "MILITARY")]
    choices = struct.pack("<15I", 64, 30, 4, *options, 0, 3, *options[1:], 0, 30, 4)
    save.require(core.count(choices) == 1, "Zulu Heroic Age choices")

    r = save.Reader(core, 2618960)
    multipliers = dict(r.read("Ii") for _ in range(r.count()))
    save.require(list(multipliers) == list(dict(progress)), "player multiplier order")
    for record in science.values():
        save.require(record["queue"].pop("unit_keys") == list(multipliers), "city unit order")
    return dict(stock=stock, sites=sites, power=power, science=science, incoming=incoming,
                unit_q8=list(multipliers.values()),
                city=city["plot"], bombard_q8=progress[54][1])


def policies(core, save, offset, government):
    # Five player Culture policy vectors precede the live slot table.
    # Distinct enactments have no associated date or ordering.
    check = save.require
    check(struct.unpack_from("<I", core, offset - 234)[0] ==
          save.type_id("GOVERNMENT_" + government), "government")
    # v45 Culture stores last adoption, usage flags and one last government
    # per tier. Moment extras use the index into the usage vector.
    version, current, pending, anarchy, turn = struct.unpack_from("<iIiii", core, offset - 238)
    check(version == 45 and pending == anarchy == -1, "government header")
    history = save.Reader(core, offset - 213)
    check(history.count() == 13, "government unlock count")
    unlock = [history.read("IB") for _ in range(13)]
    check(history.count() == 13, "government usage count")
    usage = [history.read("Ii") for _ in range(13)]
    check(unlock == [(h, 0) for h, _ in usage] and len(dict(usage)) == 13,
          "government unlocks")
    governments = {save.type_id("GOVERNMENT_" + k.upper()): k for k in
                   ("chiefdom", "classical_republic", "merchant_republic", "fascism")}
    used = {governments[h]: n for n, (h, v) in enumerate(usage) if v}
    check(all(v in (0, 1) for _, v in usage) and governments[current] in used,
          "government usage")
    check(history.count() == 4, "tier count")
    last = []
    for i in range(1, 5):
        tier, h = history.read("II")
        check(tier == save.type_id(f"Tier{i}"), "tier key")
        last.append(None if h == 0xffffffff else governments[h])
    keys = """
        discipline survey god_king urban_planning maneuver corvee conscription
        colonization inspiration charismatic_leader diplomatic_league limes
        natural_philosophy feudal_contract serfdom retainers professional_army
        trade_confederation merchant_confederation aesthetics colonial_offices
        logistics rationalism liberalism colonial_taxes raj public_works
        national_identity military_research lightning_warfare third_alternative
        five_year_plan sports_media gov_classical_republic limitanei praetorium
        wisselbanken force_modernization gov_merchant_republic
    """.split()
    names = {save.type_id("POLICY_" + k.upper()): k for k in keys}
    reader = save.Reader(core, offset)
    types = None
    flags = []
    for _ in range(5):
        check(reader.count() == 140, "policy vector length")
        rows = [reader.read("IB") for _ in range(140)]
        ids = [h for h, _ in rows]
        check(len(set(ids)) == 140 and (types is None or ids == types), "policy IDs")
        check(all(b in (0, 1) and (not b or h in names) for h, b in rows), "policy flag")
        types = ids
        flags.append([names[h] for h, b in rows if b])
    unlocked, purchased, enacted, active, banned = flags
    count, capacity = reader.read("ii")
    check(count == capacity and count in (2, 12), "policy slot count")
    slots = []
    for _ in range(count):
        h, slot = reader.read("Ii")
        check(slot in (0, 1, 2, 4), "unknown slot")
        slots.append(dict(key=None if h == 0xffffffff else names[h], slot=slot))
    check(sorted(active) == sorted(s["key"] for s in slots if s["key"]), "active flags")
    check(set(active) <= set(enacted) and not purchased and not banned, "policy history")
    count, capacity = reader.read("ii")
    check(count == capacity and count in (0, 4), "modified slot count")
    grants = []
    for _ in range(count):
        card, slot = reader.read("ii")
        check(card == -1 and slot in (0, 1, 2, 4), "modified slot")
        grants.append(slot)
    check(reader.read("ii") == (0, 0), "removed slots")
    return dict(enacted=enacted, slots=slots, unlocked=unlocked, grants=grants,
                adopted=turn, used=used, last=last)


def research(core, save, opening, science=False):
    """Technology or v45 Culture vectors in player creation order."""
    check = save.require
    labels = {
        0: "CODE_OF_LAWS", 1: "CRAFTSMANSHIP", 2: "FOREIGN_TRADE", 3: "MILITARY_TRADITION", 8: "POLITICAL_PHILOSOPHY",
        10: "MILITARY_TRAINING", 11: "DEFENSIVE_TACTICS", 15: "FEUDALISM", 21: "EXPLORATION",
        29: "NATIONALISM", 31: "NATURAL_HISTORY", 32: "SCORCHED_EARTH",
        33: "URBANIZATION", 35: "CAPITALISM", 36: "NUCLEAR_PROGRAM",
        37: "MASS_MEDIA", 38: "MOBILIZATION", 39: "IDEOLOGY",
        41: "TOTALITARIANISM", 42: "CLASS_STRUGGLE",
        44: "PROFESSIONAL_SPORTS", 45: "CULTURAL_HERITAGE", 46: "RAPID_DEPLOYMENT",
    }
    if science:
        labels = {
            0: "POTTERY", 3: "SAILING", 4: "ASTROLOGY", 5: "IRRIGATION",
            18: "ENGINEERING", 25: "CASTLES", 26: "CARTOGRAPHY", 31: "SQUARE_RIGGING",
            35: "INDUSTRIALIZATION", 36: "SCIENTIFIC_THEORY", 39: "STEAM_POWER", 41: "ECONOMICS",
            42: "RIFLING", 49: "COMBUSTION", 55: "COMPUTERS",
        }
    size, prefix = (77, "TECH_") if science else (61, "CIVIC_")
    header = struct.pack("<II", size, save.type_id(prefix + labels[0]))
    stride = 4 + 5 * size
    tables = []
    for hit in re.finditer(re.escape(header), core):
        start = hit.start()
        if not all(core.startswith(header, start + n * stride) for n in (1, 2)):
            continue
        if not science:
            policy = struct.pack("<II", 140, save.type_id("POLICY_DISCIPLINE"))
            first = core.index(policy, start - 4000, start)
            check(struct.unpack_from("<i", core, first - 238) == (45,), "culture version")
        reader = save.Reader(core, start)
        vectors = []
        for fmt in ("IB", "IB", "Ii"):
            check(reader.count() == size, "research count")
            rows = [reader.read(fmt) for _ in range(size)]
            ids = [h for h, _ in rows]
            if not vectors:
                keys = ids
                check(len(set(keys)) == size and all(
                    keys[n] == save.type_id(prefix + label) for n, label in labels.items()
                ), "research order")
            check(ids == keys, "parallel research keys")
            vectors.append([v for _, v in rows])
        known, boosted, progress = vectors
        check(all(v in (0, 1) for v in known + boosted), "research flags")
        # Barbarian direct grants can leave old research on known techs.
        direct = science and len(tables) == 13
        check(all(v >= 0 and (direct or not (known[n] and v))
                  for n, v in enumerate(progress)), "research progress")
        tables.append({
            "known": [i for i, v in enumerate(known) if v],
            "boosted" if science else "inspired": [i for i, v in enumerate(boosted) if v],
            "progress_q8": {i: v for i, v in enumerate(progress) if v},
        })
    # The opening 14 records persist. Seven new players follow Free Cities
    # and Barbarians. Their indices in the table are not their seat IDs.
    check(len(tables) == (14 if opening else 21), "research records")
    return tables


def hunza(core, pair, save):
    # Last player created. Match the v51 city, district, and the v45
    # government before reading the final minor's PlayerStats prefix.
    check = save.require
    plots = pair["end"]["plots"]
    centers = [n for n, p in enumerate(plots) if p.get("saved_owner") == 18 and p.get("placed")]
    check(centers == [2765], "Hunza sites")
    y, x = divmod(centers[0], pair["end"]["width"])
    city = struct.pack("<9i", 51, 65536, x, y, 18, 18, 18, -1, 65536)
    check(core.count(city) == 1, "Hunza header")
    start = core.index(city)
    pop, capital, original, founded = struct.unpack_from("<iBB12xi", core, start + len(city))
    check(capital == original == 1 and b"LOC_CITY_NAME_HUNZA" in core[start:start + 1200],
          "Hunza capital")
    district = struct.pack("<iiiiiI", 15, 65536, x, y, 65536, save.type_id("DISTRICT_CITY_CENTER"))
    check(district in core[start:start + 35000], "Hunza center")
    check(struct.unpack_from("<iI", core, 18589862 - 238) == (45, 0xffffffff), "Hunza government")
    version, melee, ranged, bombard = struct.unpack_from("<4i", core, 18602247)
    check(version == 27, "Hunza stats")
    # v6 plot vector. Route index and route era follow the improvement owner.
    cursor = core.index(struct.pack("<II", 6, len(plots))) + 8
    for n in range(len(plots)):
        flags, count = struct.unpack_from("<HxI", core, cursor + 48)
        if n == centers[0]:
            road = struct.unpack_from("<bb", core, cursor + 38)
        cursor += 55
        if count:
            cursor += 20 * count
            cursor += 4 + 20 * struct.unpack_from("<I", core, cursor)[0]
        if flags & 0x4000:
            cursor += 17
    check(struct.unpack_from("<III", core, cursor) == (1, 74, 46), "plot boundary")
    reader = save.Reader(core, core.index(save.SUMMARY) + len(save.SUMMARY))
    check(reader.read("I") == (3,), "graph version")
    graphs = {}
    for _ in range(reader.count(256)):
        key = reader.string().removeprefix("REPLAYDATASET_")
        reader.string()
        reader.read("iBi")
        rows = [reader.read("iii") for _ in range(reader.count())]
        if key in ("SCIENCEPERTURN", "CULTURE", "SCOREPERTURN", "TOTALBUILDINGSBUILT"):
            graphs[key] = sorted((t, v) for seat, t, v in rows if seat == 18)
    return dict(plot=centers[0], founded=founded, population=pop, road=road,
                strengths=[melee, ranged, bombard], graphs=graphs)


def declarations(core, save):
    reader = save.Reader(core, core.index(save.SUMMARY) + len(save.SUMMARY))
    save.require(reader.read("I") == (3,), "graph version")
    result = {}
    for _ in range(reader.count(256)):
        key = reader.string().removeprefix("REPLAYDATASET_")
        reader.string()
        reader.read("iBi")
        count = reader.count()
        if key not in ("TOTALCITIESBUILT", "TOTALWARSDECLARED", "TOTALWARSAGAINSTPLAYER"):
            reader.read(f"{12 * count}s")
            continue
        entries = []
        for _ in range(count):
            seat, turn, value = reader.read("iii")
            save.require(value % 256 == 0, "fractional count")
            entries.append((turn, seat, value // 256))
        result[key] = sorted(entries)
    return result


def government_eurekas(techs):
    return {key: dict(known=int(n in techs["known"]), boosted=int(n in techs["boosted"]),
                      progress_q8=techs["progress_q8"].get(n, 0))
            for n, key in ((25, "castles"), (55, "computers"))}


def opening(core, pair, save):
    # The opening has its own v28 unit table bounds.
    stats = ratings(core, pair["turns"][0]["stats"], save, activated=True)
    kinds = {save.type_id("UNIT_" + k): k for k in ("SETTLER", "WARRIOR")}
    rows = []
    start = 1264319
    save.require(struct.unpack_from("<ii", core, start - 8) == (8, 2), "opening unit table")
    for marker in re.finditer(b"\x1c\0\0\0", core[start:1276000]):
        i = start + marker.start() - 4
        slot, _, packed, kind = struct.unpack_from("<iiII", core, i)
        if slot != packed & 65535 or slot not in (0, 1):
            continue
        if kind not in kinds:
            continue
        x, y, _, owner = struct.unpack_from("<4i", core, i + 32)
        rank, _, _, damage = struct.unpack_from("<iIIi", core, i + 57)
        save.require(owner == damage == 0 and rank == slot - 1, "opening unit")
        rows.append(dict(kind=kinds[kind].lower(), plot=x + 74*y))
    save.require(len(rows) == 2, "opening roster")
    stats["policies"] = policies(core, save, 1246396, "CHIEFDOM")
    stats["civics"] = research(core, save, True)
    stats["techs"] = research(core, save, True, science=True)
    stats["units"] = rows
    return stats


def roster(core, pair, save, names):
    # The local v28 unit table follows its capacity and active count.
    # Keep the complete slot check, including civilians in transit.
    start = 2334231
    check = save.require
    check(struct.unpack_from("<ii", core, start - 8) == (56, 49), "unit table size")
    kinds = {save.type_id(k): k for k in pair["totals"]["UnitsTrainedByType"]}
    slots = []
    combat = []
    battery = []
    builders = []
    for marker in re.finditer(b"\x1c\0\0\0", core[start:2618000]):
        i = start + marker.start() - 4
        slot, _, packed, kind = struct.unpack_from("<iiII", core, i)
        if kind not in kinds or slot != packed & 65535:
            continue
        slots.append(slot)
        x, y, _, owner = struct.unpack_from("<4i", core, i + 32)
        check(owner == 0, "foreign unit")
        key = kinds[kind][5:]
        moves, attacks = struct.unpack_from("<ii", core, i + 81)
        # Match a v1 formation by the ID on the unit and check the
        # entire member list against the packed unit ID. Sharing a
        # plot alone gives no evidence that the units were linked.
        formation = struct.unpack_from("<I", core, i + 53)[0]
        marker = struct.pack("<iiI", formation & 65535, 1, formation)
        at = core.index(marker, 1540600, 1543700)
        fx, fy, player = struct.unpack_from("<iii", core, at + 12)
        check(player == owner and 0 <= fx < 74 and 0 <= fy < 46, "formation location")
        if slot == 24:
            check(key == "BUILDER" and (x, y) == (-9999, -9999) and fx + 74*fy == 2182,
                  "unplaced Builder")
        else:
            check((x, y) == (fx, fy), "unit and formation locations")
        check(struct.unpack_from("<i", core, at + 24)[0] == moves, "formation moves")
        check(struct.unpack_from("<iI", core, at + 52) == (1, packed), "single member")
        moved = core[at + 37]
        check(moved in (0, 1), "formation moved")
        if key == "BUILDER":
            original = struct.unpack_from("<i", core, i + 48)[0]
            embarked, can_embark = struct.unpack_from("<BB", core, at + 32)
            check(embarked == 0 and can_embark == 1, "builder embarkation")
            # The v28 operation timer precedes the build charge pool.
            timer, charges = struct.unpack_from("<ii", core, i + 89)
            version, _, visible = struct.unpack_from("<iii", core, i + 358)
            check(version == 1 and 0 <= visible <= 37 and timer == 0, "builder sight and timer")
            check(charges >= 0 and moves >= 0, "builder balances")
            builders.append(dict(slot=slot, original=original, can_embark=bool(can_embark),
                                 plot=None if x == -9999 else x + 74*y,
                                 formation_plot=fx + 74*fy, moves_q8=moves,
                                 moved=bool(moved), charges=charges, visible=visible))
        if key in {"ARTILLERY", "GREAT_GENERAL", "OBSERVATION_BALLOON", "SUPPLY_CONVOY", "TANK"}:
            extra, clear = struct.unpack_from("<ii", core, i + 320)
            sight, _, version, reach, count = struct.unpack_from("<5i", core, i + 350)
            check(version == 1 and 0 < count <= 37, "unit range and sight")
            seen = list(struct.iter_unpack("<ii", core[i + 370:i + 370 + count * 8]))
            check(seen[0] == (0, x + 74*y) and len(set(seen)) == count and
                  all(0 <= d <= sight and 0 <= q < 74 * 46 for d, q in seen), "unit sight plots")
            j = i + 370 + count * 8
            check(struct.unpack_from("<i", core, j)[0] == 205, "unit ability vector")
            abilities = dict(struct.iter_unpack("<Ii", core[j+4:j+4+205*8]))
            command = [abilities[save.type_id("ABILITY_GREAT_GENERAL_" + suffix)]
                       for suffix in ("MOVEMENT", "STRENGTH")]
            check(command[0] == command[1] and command[0] in (0, 1), "general abilities")
            battery.append(dict(slot=slot, kind=key.lower(), plot=x + 74*y, sight=sight,
                                seen=[q for d, q in seen], reach=reach, moves_q8=moves,
                                attacks=attacks, extra=extra, clear=clear, general=command[0], moved=bool(moved)))
        if key in {"SETTLER", "BUILDER", "TRADER", "GREAT_GENERAL",
                   "OBSERVATION_BALLOON", "SUPPLY_CONVOY"}:
            continue
        rank, _, _, damage = struct.unpack_from("<iIIi", core, i + 57)
        check(rank in range(3) and 0 <= damage < 100 and 0 <= x < 74 and 0 <= y < 46,
              "combat header")
        check(moves >= 0 and attacks in (0, 1), "combat action counters")
        # Variable-length records precede Experience. Locate the v7
        # promotion array by count and first key, then read its prefix.
        first = struct.pack("<II", 145, save.type_id("PROMOTION_RANGER"))
        j = core.index(first, i + 2700, i + 2900) + 4
        version, ready, _, xp, level = struct.unpack_from("<iBBii", core, j - 30)
        promotions = []
        for code, earned in struct.iter_unpack("<IB", core[j:j + 145 * 5]):
            check(earned in (0, 1), "promotion flag")
            if earned:
                check(names[code].startswith("PROMOTION_"), "unknown promotion")
                promotions.append(names[code][10:].lower())
        check(version == 7 and level == len(promotions) + 1, "experience prefix")
        check(ready == (xp == 15 * level * (level + 1) // 2), "promotion threshold")
        combat.append(dict(slot=slot, kind=key.lower(), plot=x + 74*y, rank=rank,
                           damage=damage, xp=xp, level=level, promotions=promotions,
                           moves_q8=moves, moved=bool(moved), attacks=attacks))
    check(slots == [n for n in range(50) if n != 7], "unexpected unit slots")
    check(len(combat) == 23, "combat roster size")
    check(len(builders) == 8, "builder roster size")
    return combat, battery, builders


def identity_row(core, save, start):
    rows = []
    for hit in re.finditer(struct.pack("<I", 14), core[start+21500:start+26000]):
        row = struct.unpack_from("<15iIi", core, start+21500+hit.start())
        if row[3] == 0 and row[11] == -(1 << 31) and row[4] in (1, 2):
            rows.append(row)
    save.require(len(rows) == 1, "city identity")
    return rows[0]


def local_amenities(core, save, start, locations, damage):
    rows = []
    for hit in re.finditer(struct.pack("<i", 23), core[start+7700:start+7840]):
        v = struct.unpack_from("<11iB22i", core, start+7700+hit.start())
        if all(x == -(1 << 31) or 0 < x <= 211 for x in v[20:24]):
            rows.append(v)
    v, = rows
    save.require(not any(v[8:10] + v[15:19] + v[26:29] + v[30:]), "other Growth amenities")
    buildings = {}
    for name in "PALACE ARENA ZOO STADIUM SHOPPING_MALL ALHAMBRA COLOSSEUM".split():
        k = save.type_id("BUILDING_" + name)
        if locations[k] >= 0 and not damage[k]:
            buildings[name.lower()] = locations[k]
    return dict(buildings=buildings, improvements=v[19], minor=v[24], governor=v[25])


def acquisition_amenities(core, save, pair):
    plots = {c["id"]: c["plot"] for c in pair["cities"]}
    # Player Resources v16 records a separate city and type per amenity.
    reader = save.Reader(core, 2323523)
    # Ownership and the ban are independent of the grant list.
    supply = {}
    bans = dict(struct.iter_unpack("<Ii", core[2324351:2324783]))
    save.require(len(bans) == 54 and [k for k, v in bans.items() if v] ==
                 [save.type_id("RESOURCE_DIAMONDS")], "Diamonds ban")
    uncapped = dict(struct.iter_unpack("<Ii", core[2324787:2325219]))
    save.require(list(uncapped) == list(bans) and not any(uncapped.values()), "luxury caps")
    types = ("citrus cocoa coffee cotton diamonds dyes furs gypsum incense ivory jade marble "
             "mercury pearls salt silk silver spices sugar tea tobacco truffles whales wine "
             "jeans perfume cosmetics toys cinnamon cloves amber olives turtles honey").split()
    keys = {save.type_id("RESOURCE_" + name.upper()): name for name in types}
    save.require(set(keys) <= set(bans), "luxury vector")
    ownership = struct.iter_unpack("<I4i", core[2322007:2323087])
    for idx, (k, size, owned, imported, exported) in enumerate(ownership):
        save.require(size == 3 and k == list(bans)[idx], "ownership vector")
        if k in keys and (owned or imported):
            supply[keys[k]] = [owned, imported, exported, bans[k]]
    save.require(len(supply) == 13, "supplied luxury types")
    names = [name for name, row in supply.items() if not row[3]]
    save.require(reader.count() == 4 * len(names), "luxury grants")
    grants = {}
    for name in names:
        group = []
        for _ in range(4):
            city, resource = reader.read("II")
            save.require(resource == save.type_id("RESOURCE_" + name.upper()), "luxury type")
            group.append(plots[city])
        save.require(len(set(group)) == 4, "repeated grant")
        grants[name] = group
    reader = save.Reader(core, 2237490)
    losses = {plots[k]: n for k, n in (reader.read("Ii") for _ in range(reader.count()))}
    save.require(losses == {2322: 7, 1235: 7, 1680: 1}, "weariness")
    # Orthodox founding and the follower and worship beliefs in ReligionData v7.
    save.require(struct.unpack_from("<iIiiiiiiII", core, 1540282) ==
                 (7, save.type_id("RELIGION_ORTHODOXY"), 4, 37, 12, 35, 0, 4,
                  save.type_id("BELIEF_FEED_THE_WORLD"), save.type_id("BELIEF_SYNAGOGUE")),
                 "Orthodox beliefs")
    city, = [k for k, q in plots.items() if q == 2602]
    start = core.index(struct.pack("<5i", 51, city, 12, 35, 0))
    growth = start + 7778
    v = struct.unpack_from("<11iB22i", core, growth)
    save.require(v[0] == 23 and v[4] == 5 and not any(v[8:20] + v[24:]), "capital growth")
    reader = save.Reader(core, growth + 129)
    save.require(reader.count() == 0, "appeal")
    faith = save.type_id("RELIGION_ORTHODOXY")
    save.require(reader.read("iII") == (5, faith, 2), "capital majority")
    rows = [reader.read("iIiiB") for _ in range(2)]
    save.require([r[:3] for r in rows] == [(5, 0xffffffff, 0), (5, faith, 8)], "followers")
    return dict(supply=supply, grants=grants, losses=losses, pressure=[r[3] for r in rows])


def pressure_sources(core, save, pair):
    # DiplomaticRelations v16 symmetric arrays, pair (0,n) in reverse
    # triangular order. Holder and balance are separate value/turn pairs.
    start = core.index(struct.pack("<III", 16, 64, 2016)) + 147221
    balances = []
    for seat in range(1, 6):
        index = 2016 - seat * (seat + 1) // 2
        entries = []
        for base in (start, start + 4 + 2016 * 8):
            save.require(struct.unpack_from("<I", core, base)[0] == 2016, "relations")
            entries.append(struct.unpack_from("<ii", core, base + 4 + index * 8))
        (value, turn), (holder, _) = entries
        save.require(holder == seat and value > 0, "grievances against Zulu")
        balances.append([seat, value, turn])
    cities = []
    for c in pair["city_entities"]:
        owner, q = c["owner"], c["plot"]
        if owner >= 6 or "211" not in c["Population"]:
            continue
        y, x = divmod(q, pair["end"]["width"])
        key = struct.pack("<5i", 51, c["id"], x, y, owner)
        if (q, owner) == (2602, 4):
            save.require(key not in core and c["Population"]["211"] == 11, "prior capital")
            continue
        pos = core.index(key)
        population, capital, original, _, pending = struct.unpack_from("<iBBii", core, pos + 36)
        if q == 2602:
            save.require((population, capital, original, pending) == (8, 0, 1, 4), "pending conquest")
        row = identity_row(core, save, pos)
        save.require(row[7:11] == (0, 0, 0, 0) and row[13] == 0, "other pressure flags")
        cities.append(dict(owner=owner, plot=q, population=population, capital=capital,
                           extra_q8=row[16]))
    save.require(len(cities) == 52 and sum(c["capital"] for c in cities) == 6, "major cities")
    return dict(cities=cities, grievances=balances)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reader", type=Path, required=True)
    parser.add_argument("--start", type=Path)
    parser.add_argument("--finish", type=Path, required=True)
    parser.add_argument("--pair", type=Path, required=True)
    args = parser.parse_args()
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(args.reader.resolve() / "tools/gotm"))
    import save

    raw, seat = save.game_core(args.finish)
    pair = json.loads(args.pair.read_text())
    save.require(all(pair["seat"][k] == v for k, v in seat.items()), "seat mismatch")
    result = ratings(raw, pair["turns"][-1]["stats"], save)
    result["amenities"] = acquisition_amenities(raw, save, pair)
    result["pressure"] = pressure_sources(raw, save, pair)
    result["production"] = strategic_production(raw, pair, save)
    result["global_construction"] = global_construction(raw, save)
    result["military_counts"], result["civilian_costs"] = construction_counts(
        raw, pair["turns"][-1]["stats"], save, result)
    from great_people import timeline
    people = timeline(raw, save)
    for name, person in [("newton", "isaac_newton"), ("einstein", "albert_einstein")]:
        result[name], = [turn for turn, seat_id, key, _ in people if seat_id == 0 and key == person]
    if args.start:
        first, first_seat = save.game_core(args.start)
        save.require(first_seat == seat, "opening seat mismatch")
        result["opening"] = opening(first, pair, save)
        result["opening"]["global_construction"] = global_construction(first, save)
        seed, initial = minor_slots(args.start, save)
        final_seed, final = minor_slots(args.finish, save)
        save.require(seed == final_seed and
                     [s[2] for s in initial] == [s[2] for s in final], "minor order")
        save.require([s[1] for s in initial] == [1]*6 + [5]*42 and
                     [s[1] for s in final] == [1]*13 + [5]*35, "minor status")
        result["minor_slots"] = dict(seed=seed, leaders=[s[2] for s in initial])
    result["policies"] = policies(raw, save, 2313457, "FASCISM")
    from actions_222 import actions
    result["actions"] = actions(raw, save, pair, result["policies"])
    result["civics"] = research(raw, save, False)
    # Player Treasury v10. Excluding deals and the net tax sample
    # precede the improvement array. Purchases would break this equality.
    ledger = struct.unpack_from("<12i", raw, 2333319)
    save.require(ledger[0] == 10 and ledger[-1] == 59 and
                 ledger[1] == pair["graphs"]["TOTALGOLD"][-1][1]*256 + ledger[9],
                 "Zulu treasury")
    result["treasury"] = dict(balance=ledger[1], excluding_deals=ledger[3], net=ledger[9])
    result["techs"] = research(raw, save, False, science=True)
    result["hunza"] = hunza(raw, pair, save)
    result["declarations"] = declarations(raw, save)
    result["eurekas"] = government_eurekas(result["techs"][0])
    result["combat"], result["battery"], result["builders"] = roster(raw, pair, save, save.vocabulary(args.reader))
    print(json.dumps(result, indent=2))
