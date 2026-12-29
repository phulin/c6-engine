"""Read submission 771432's rate records separately from the opening graph."""

import json
from pathlib import Path
import re
import struct
import sys


def job_plots(center, width):
    # CityHexspace starts each ring at its northeast corner.
    yield center
    y, x = divmod(center, width)
    for radius in range(1, 4):
        q, row = x - y // 2, y + radius
        for dx, dy in ((1, -1), (0, -1), (-1, 0), (-1, 1), (0, 1), (1, 0)):
            for _ in range(radius):
                yield row * width + (q + row // 2) % width
                q += dx
                row += dy


def city_activation(save, core, board, city, rates, specialists, assignments):
    width = board["width"]
    # City::Instance v51. Match both packed IDs and the actual center.
    plot, uid = city["plot"], city["id"]
    x, y = plot % width, plot // width
    record = struct.pack("<IIII", 51, uid, x, y)
    save.require(core.count(record) == 1, f"city header at {plot}")
    start = core.index(record) + 8
    save.require(struct.unpack_from("<I", core, start + 24)[0] == uid, "city AI ID")
    population = struct.unpack_from("<i", core, start + 28)[0]

    # Citizens stores the free worker and normal assignments, then locks.
    # The city name and district list ahead of these vectors vary in size.
    jobs = struct.Struct("<37i")
    count = struct.pack("<I", 37)
    candidates = [pos for pos in range(start + 2500, start + 2700)
                  if core.startswith(count, pos) and core.startswith(count, pos + 152)]
    save.require(len(candidates) == 1, "citizen vectors")
    pos = candidates[0]
    workers = jobs.unpack_from(core, pos + 4)
    locks = jobs.unpack_from(core, pos + 156)
    save.require(workers[0] == 1 and sum(workers) == population + 1 and not any(locks),
                 f"citizen count at {plot}")

    # In 771432 the capital has a longer intervening building component.
    growth = pos + (5577 if plot == 3733 else 5445)
    version, stored, other = struct.unpack_from("<iii", core, growth)
    save.require(version == 23, f"growth component at {plot}")
    notices = tuple(None if t == -(1 << 31) else t
                    for t in struct.unpack_from("<4i", core, growth + 77))
    save.require(all(t is None or 0 <= t <= 147 for t in notices), "growth notice bounds")
    save.require((147 in notices) == (plot in (3350, 2880)), "turn 147 notices")
    expected = {
        3350: (147, 145, 118, 140),
        3685: (None, 122, None, 143),
        2880: (147, None, None, None),
        2214: (None, None, None, None),
        3733: (None, None, None, None),
        3008: (None, 140, None, 140),
        3464: (None, 141, None, 141),
    }
    if plot in expected:
        save.require(notices == expected[plot], f"growth notices at {plot}")
    sites = {s["plot"] for s in board["sites"] if s["city"] == uid and s["complete"]}
    worked = []
    for tile, n in zip(job_plots(plot, width), workers, strict=True):
        if tile == plot or not n:
            continue
        save.require(n > 0 and board["plots"][tile]["oc"] == uid, f"job at {tile}")
        worked.extend([tile] * n)
        if tile in sites:
            specialists[tile] = n
        else:
            save.require(n == 1, f"single job at {tile}")
    assignments[plot] = worked
    if plot == 3685:
        save.require(worked == [3686, 3769, 3852, 3853, 3599, 3936], "submitted jobs at 3685")

    history = [city[k]["147"] for k in "Food Production Gold Science Culture Faith".split()]
    if history != [v // 256 for v in rates] or population != city["Population"]["147"]:
        if plot in (2214, 2880):
            housing, amenities = struct.unpack_from("<i4xi", core, growth + 28)
            save.require((housing, amenities) == (1, 1), f"civic modifiers at {plot}")
            print(plot, "civic Housing", housing, "civic Amenities", amenities)
        print(plot, "population", city["Population"]["147"], "->", population,
              "stored Food", stored / 256, "other growth Q8", other,
              "starvation, focus, housing, amenities", notices,
              "workers", [i for i, n in enumerate(workers) for _ in range(n)],
              "yields", history, "->", [v / 256 for v in rates])
    return population


def queue_end(save, core, city):
    plot = city["plot"]
    start = core.index(struct.pack("<IIII", 51, city["id"], plot % 84, plot // 84))
    marker = struct.pack("<iII", 10, 138, save.type_id("BUILDING_MONUMENT"))
    return core.index(marker, start + 19000, start + 20000)


def unit_modifiers(save, core, city):
    # BuildQueue v16, local Q8 multipliers keyed by unit definition hash.
    end = queue_end(save, core, city)
    r = save.Reader(core, end - 4571)
    rows = dict(r.read("Ii") for _ in range(r.count()))
    save.require(len(rows) == 144 and list(rows)[26] == save.type_id("UNIT_GALLEY"),
                 "unit multipliers")
    return rows


def build_queue(save, core, city, end):
    # The v16 queue immediately precedes Buildings v10. Each of the
    # surviving queues has zero or one 36-byte operation in this save.
    check = save.require
    plot = city["plot"]
    count = int(plot != 1105)
    start = end - 10675 - 36 * count
    check(struct.unpack_from("<ii", core, start) == (16, count), f"queue at {plot}")
    previous, = struct.unpack_from("<I", core, end - 13)
    park = save.type_id("DISTRICT_WATER_ENTERTAINMENT_COMPLEX")
    check(previous == (0 if count else park) and not any(core[end-9:end]),
          f"previous production at {plot}")

    def progress(offset, size):
        r = save.Reader(core, end - offset)
        check(r.count() == size, "production type count")
        amounts = dict(r.read("Ii") for _ in range(size))
        check(len(amounts) == size, "production type hashes")
        return amounts

    districts = progress(6723, 36)
    buildings = progress(9819, 138)
    if plot == 1105:
        check(districts[park] == 0 and city["DistrictsConstructed"]["137"] == 3
              and city["DistrictsConstructed"]["138"] == 4, "Water Park progress")
        check(districts[save.type_id("DISTRICT_CAMPUS")] == 80 * 256,
              "107-production pillaged Campus")
        print(plot, "empty queue, previous Water Park, Campus repair credit", 80)
    elif plot in (3350, 2880):
        order, kind = struct.unpack_from("<i4xI", core, start + 20)
        if plot == 3350:
            check((order, kind) == (1, save.type_id("BUILDING_WALLS"))
                  and buildings[kind] == 9456, "Walls progress")
            check([(city["Population"][t], city["Food"][t]) for t in ("145", "146", "147")]
                  == [(8, 16), (9, 17), (9, 17)], "3350 food history")
            print(plot, "Walls progress", buildings[kind] / 256)
        else:
            check((order, kind) == (2, save.type_id("DISTRICT_HARBOR"))
                  and districts[kind] == 25676, "Harbor repair")
            check(buildings[save.type_id("BUILDING_MONUMENT")] == 45 * 256,
                  "Monument repair credit")
            print(plot, "Harbor progress", districts[kind] / 256, "Monument credit", 45)


def builder_production(save, core, pair):
    check = save.require
    # Culture has consecutive 140-row policy tables for prior and active cards.
    for offset, expected in ((3148179, 1), (3148883, 0)):
        reader = save.Reader(core, offset)
        check(reader.count() == 140, "policy flags")
        flags = dict(reader.read("IB") for _ in range(140))
        for card in ("ILKUM", "SERFDOM", "PUBLIC_WORKS"):
            check(flags[save.type_id("POLICY_" + card)] == expected, card)
    # Stats and Player::Units v22 use the same 144 unit hashes.
    check(save.Reader(core, 3167802).read("i")[0] == 22, "Units v22")
    tables = []
    for offset in (3161884, 3598472, 3599628, 3602855):
        reader = save.Reader(core, offset)
        check(reader.count() == 144, "unit table")
        tables.append(dict(reader.read("Ii") for _ in range(144)))
    built, costs, production, extra = tables
    check(len(built) == 144 and all(t.keys() == built.keys() for t in tables), "unit keys")
    builder = save.type_id("UNIT_BUILDER")
    check(built[builder] == 37 and costs[builder] == 50 + 4 * built[builder], "Builder cost")
    summary = pair["totals"]["UnitsTrainedByType"]
    for unit, counts in (("BUILDER", (55, 37)), ("SETTLER", (7, 3)), ("TRADER", (13, 13)),
                         ("CARAVEL", (4, 0)), ("INDONESIAN_JONG", (17, 11)),
                         ("GREAT_MERCHANT", (2, 0)), ("SPY", (4, 1))):
        key = "UNIT_" + unit
        check((summary[key], built[save.type_id(key)]) == counts, f"{key} credits")
    # RecycledIDContainer stores current ID bits just before the free list.
    check(struct.unpack_from("<4I", core, 3167806) == (0x10001, 16, 80, 74),
          "unit container layout")
    generation, free, head, tail, *slots = struct.unpack_from("<10I", core, 3598472 - 40)
    check(generation == sum(summary.values()) << 16 == 168 << 16 and free == 6
          and slots == [head, 75, 76, 77, 78, tail] and (head, tail) == (17, 79),
          "unit generation and recycled slots")
    check({k: v for k, v in production.items() if v != 256} == {builder: 254},
          "unit production Q8")
    check(extra[builder] == 2, "player extra charge counter")
    # Seat 2 retains a Builder at its capital. The previous charge count
    # and the time of capture for Indonesia's slot 70 are unavailable.
    start = 7319633
    check(struct.unpack_from("<4I", core, start - 8)[:2] == (12, 28)
          and struct.unpack_from("<I", core, start + 4)[0] == builder
          and struct.unpack_from("<ii", core, start + 36) == (2, 2)
          and struct.unpack_from("<i", core, start + 85)[0] == 1, "Vietnamese Builder")
    x, y = struct.unpack_from("<ii", core, start + 24)
    check(x + y * 84 == 2543 and struct.unpack_from("<Ii", core, 7359352) == (builder, 0),
          "Vietnamese Builder at capital and player charge counter")
    print("Builder count, price, multiplier Q8, extra charge counter",
          built[builder], costs[builder], production[builder], extra[builder])


def listening_post(save, core, records):
    check = save.require
    generation, start = records[53]
    check((generation, start) == (155, 3470440)
          and struct.unpack_from("<I", core, start + 4)[0] == save.type_id("UNIT_SPY"),
          "Indonesian Spy")
    check(struct.unpack_from("<i", core, start + 73) == (256,), "Spy movement Q8")
    xp = save.Reader(core, start + 2806)
    check(xp.read("IBBiiiiiI") == (7, 0, 0, 0, 1, 0, 0, 256, 145), "Spy experience")
    promotions = dict(xp.read("IB") for _ in range(145))
    check(len(promotions) == 145 and not any(promotions.values()), "Spy promotions")
    operation = save.type_id("UNITOPERATION_SPY_LISTENING_POST")
    # Espionage v7 has empty bonus and time-reduction vectors here.
    check(struct.unpack_from("<iiiIi", core, start + 5416) == (7, 0, 0, operation, 149),
          "Listening Post deadline")
    # Queue v1, one node. BaseHandler v2 stores directive and flags
    # before the original push turn.
    check(struct.unpack_from("<iiIiiii", core, start + 5494)
          == (1, 1, operation, 2, -1, 0, 141), "Listening Post queue")
    print("Spy slot 53, generation", generation, "Listening Post 141 to 149, movement Q8", 256)


def naval_experience(save, core, pair, records):
    check = save.require
    graph = pair["graphs"]["FAITHPERTURN"]
    check([turn for turn, _ in graph] == list(range(1, 148)) and
          sum(rate * 256 for _, rate in graph) == 1239269 and
          sum(rate for _, rate in graph[:15]) == 28 and
          pair["graphs"]["TOTALPANTHEONSFOUNDED"] == [[15, 1]], "Faith history")
    # GameSummary truncates the rate. It does not record the balance.
    mismatches = [(turn, row["stats"]["Faith"], rate) for row, (turn, rate)
                  in zip(pair["turns"], graph, strict=True) if row["stats"]["Faith"] != int(rate)]
    check(mismatches == [(146, 170, 163.62109375)], "Faith samples")
    # Slot, XP, one-based level, general XP multiplier in Q8. The prefix
    # before Experience v7 varies. Anchor the 145-row promotion table.
    ships = [(25, 52, 3, 320), (31, 134, 4, 322), (35, 116, 4, 322),
             (37, 114, 4, 258), (42, 45, 2, 320), (43, 144, 4, 320),
             (44, 87, 3, 320), (45, 138, 4, 320), (47, 112, 4, 320),
             (50, 29, 2, 320), (63, 103, 4, 322), (64, 39, 2, 258)]
    for slot, xp, level, multiplier in ships:
        _, start = records[slot]
        unit = "CARAVEL" if slot in (37, 63, 64) else "INDONESIAN_JONG"
        check(struct.unpack_from("<I", core, start + 4)[0] == save.type_id("UNIT_" + unit),
              f"naval type {slot}")
        anchor = core.index(struct.pack("<I", save.type_id("PROMOTION_BATTLECRY")),
                            start + 2500, start + 3100)
        r = save.Reader(core, anchor - 65)
        ready = int(slot == 42)
        check(r.read("IBBiiiiiI") == (7, ready, ready, xp, level, 0, 0, multiplier, 145),
              f"naval experience {slot}")
        earned = {key for key, enabled in (r.read("IB") for _ in range(145)) if enabled}
        if ready:
            x, y = struct.unpack_from("<ii", core, start + 24)
            check(earned == {save.type_id("PROMOTION_LINE_OF_BATTLE")} and
                  x + y * 84 == 2712 and records[slot][0] == 65 and
                  struct.unpack_from("<i", core, start + 49)[0] == 0, "promotable Jong")
    # Notification v5 stores the target component and turn after its text.
    notice = 19346133
    key = save.type_id("NOTIFICATION_UNIT_PROMOTION_AVAILABLE")
    check(struct.unpack_from("<II", core, notice) == (key, 5) and
          struct.unpack_from("<I", core, notice + 16)[0] == key and
          struct.unpack_from("<III", core, notice + 142) == (1 << 16, 65 << 16 | 42, 147),
          "turn 147 promotion notification")
    print("Faith graph sum", 1239269 / 256, "promotion target", 42, "Jong at", 2712)


def submitted_upkeep(save, core, pair, buildings):
    """Inventory after activation. Values group the present XP2 types by base cost."""
    check = save.require
    unit_cost = {
        save.type_id("UNIT_" + key): cost
        for cost, keys in enumerate((
            "SCOUT BUILDER TRADER ARCHAEOLOGIST GREAT_ARTIST GREAT_ADMIRAL GREAT_GENERAL "
            "GREAT_MERCHANT GREAT_WRITER GREAT_MUSICIAN",
            "ARCHER", "HORSEMAN OBSERVATION_BALLOON", "COURSER MAN_AT_ARMS TREBUCHET",
            "KNIGHT SPY BOMBARD CARAVEL", "INDONESIAN_JONG",
        ))
        for key in keys.split()
    }
    # Units v28, including non-military formations (-1) at standard cost.
    # Check the slot and generated ID against the owner's container count.
    count, = struct.unpack_from("<I", core, 3167818)
    slots, posts, builders = set(), [], {}
    units = 0
    records = {}
    for match in re.compile(struct.pack("<I", 28)).finditer(core, 3167822, 3598000):
        start = match.end()
        slot, _, uid, kind = struct.unpack_from("<4I", core, start - 8)
        if slot != uid & 65535 or kind not in unit_cost:
            continue
        formation, = struct.unpack_from("<i", core, start + 49)
        check(slot not in slots and formation in (-1, 0, 1) and not core[start + 44],
              "unit slot, formation or levy")
        slots.add(slot)
        records[slot] = (uid >> 16, start)
        units += (unit_cost[kind] * (3 if formation == 1 else 2) + 1) // 2
        if kind == save.type_id("UNIT_BUILDER"):
            x, y = struct.unpack_from("<ii", core, start + 24)
            owner, original = struct.unpack_from("<ii", core, start + 36)
            fortify, _, movement, _, _, charges = struct.unpack_from("<6i", core, start + 65)
            plot = x + y * 84
            check(owner == 0 and original == (6 if slot == 70 else 0), "Builder owner")
            check(movement == 256 * (5 if slot in (30, 62) else 2), "Builder moves")
            check(fortify == (2 if slot in (29, 55) else 0), "Builder fortification")
            builders[slot] = plot, charges
        if kind == save.type_id("UNIT_SPY"):
            x, y = struct.unpack_from("<ii", core, start + 24)
            posts.append((slot, x + y * pair["end"]["width"]))
    listening_post(save, core, records)
    naval_experience(save, core, pair, records)
    # Unit::GreatPerson v1 follows a variable-length prefix. The unit
    # instance stores the build allowance separately at offset 85.
    for slot, generation, person, offset in (
        (21, 145, "TIMUR", 3287718), (69, 149, "HORATIO_NELSON", 3567100),
        (54, 137, "PIERO_DE_BARDI", 3479861), (61, 95, "IRENE_OF_ATHENS", 3520472),
    ):
        number, start = records[slot]
        version, individual, role, actions = struct.unpack_from("<4I", core, offset)
        check(number == generation and start < offset < records[slot + 1][1] - 8
              and version == 1 and individual == save.type_id("GREAT_PERSON_INDIVIDUAL_" + person),
              f"generation and identity for {person}")
        if slot in (54, 61):
            x, y = struct.unpack_from("<ii", core, start + 24)
            plot = 84 * y + x
            check(role == save.type_id("GREAT_PERSON_CLASS_MERCHANT") and actions == 1
                  and struct.unpack_from("<I", core, start + 85)[0] == 1
                  and plot == (3908 if slot == 54 else 3234)
                  and pair["end"]["plots"][plot]["im"] == "IMPROVEMENT_INDUSTRY",
                  f"Merchant charges at {plot}")
    check(records[70][0] == 148, "seat 6 Builder creation in Indonesian container")
    check(builders == {
        3: (2904, 3), 4: (3379, 5), 14: (2229, 2), 15: (3400, 5), 18: (3600, 2),
        26: (3568, 4), 28: (2650, 4), 29: (3433, 2), 30: (3314, 3), 41: (3647, 5),
        49: (3567, 2), 55: (1860, 4), 58: (2736, 3), 62: (3149, 3), 65: (2570, 2),
        70: (3506, 3), 71: (3637, 5),
    }, "Builder locations and remaining charges")
    check(len(slots) == count == 74 and units == 133, "unit inventory")
    check(posts == [(53, 2543)] and any(c["owner"] == 2 and c["plot"] == 2543
          and "147" in c.get("Population", {}) for c in pair["city_entities"]), "Spy post")

    free = {"CITY_CENTER", "HARBOR", "COMMERCIAL_HUB", "AQUEDUCT", "WONDER"}
    districts = 0
    damaged = []
    centers = {}
    for site in pair["end"]["sites"]:
        x = site["plot"]
        key = struct.pack("<IIII", x % 84, x // 84, site["city"], save.type_id(site["type"]))
        pos = core.index(key)
        check(core.count(key) == 1 and struct.unpack_from("<I", core, pos - 8)[0] == 15
              and core[pos + 36] == site["complete"], "district v15")
        if site["type"] == "DISTRICT_CITY_CENTER":
            centers[x] = struct.unpack_from("<4i", core, pos + 16)
        if x in (1103, 1272, 2796):
            price, = struct.unpack_from("<i", core, pos + 32)
            check(price == {1103: 107, 1272: 176, 2796: 131}[x], f"district price at {x}")
        if core[pos + 422]:
            damaged.append(x)
        elif site["complete"] and site["type"].removeprefix("DISTRICT_") not in free:
            districts += 1
    # Garrison and outer damage, last turn damaged and remaining attacks.
    check(len(centers) == 27 and {x: row for x, row in centers.items()
                                 if row != (0, 0, -100, 0)} == {
        3733: (0, 0, -100, 1), 2317: (0, 0, -100, 1),
        2817: (0, 0, 104, 0), 2057: (0, 0, 103, 0),
        1105: (12, 0, 144, 0), 3464: (44, 0, 145, 0),
        2880: (80, 0, -100, 0), 2214: (80, 0, -100, 0),
    }, "center defenses")
    check(sorted(damaged) == [1103, 2796] and districts == 50, "district inventory")
    check(buildings == 86, "building inventory")
    check(pair["turns"][-1]["stats"]["DistrictsConstructed"] == 1, "district credit")
    print("Submitted unit, building, district upkeep", units, buildings, districts,
          "Spy slot and post", posts)


def treasury(save, core, pair):
    # Treasury v10. The ex-deal sample precedes the bankruptcy field.
    # The final two integers are the signed tax result and interest rate.
    check = save.require

    def account(offset, expected, count):
        r = save.Reader(core, offset)
        version, balance, rate, other, penalty, discount, upgrade, weapons, levy, net, interest = (
            r.read("11i"))
        check(version == 10 and (balance, other, penalty, net) == expected
              and not any((rate, discount, upgrade, weapons, levy, interest)), "treasury")
        check(r.count() == 61, "treasury improvement count")
        r.read("Ii" * 61)
        refs = [r.read("ii") for _ in range(r.count())]
        check(len(refs) == len(set(refs)) == count, "historical Gold item references")
        return set(refs)

    refs = account(3166942, (670073, 198677, 0, 153877), 40)
    seven = account(11490657, (0, 42648, 1, -1384), 4)
    turn, opening = pair["graphs"]["TOTALGOLD"][-1]
    check(turn == 147 and opening * 256 + 153877 == 670073, "tax credit")

    # A surviving payment is the final item of an active deal. Earlier
    # surviving items here are resources (80 bytes) or access (76).
    receipts = {}
    for m in re.finditer(re.escape(struct.pack("<II", save.type_id("DEAL_ITEM_GOLD"), 5)), core):
        item, parent, kind, sub, turn, duration, payer, recipient, flags, params, rows, v, gold = (
            save.Reader(core, m.end()).read("13i"))
        if payer and recipient:
            continue
        check((parent, kind, sub, duration, recipient, flags, params, rows, v) ==
              (0, 0, 0, 30, 0, 0, 1, 0, 1) and 0 < payer < 8 and turn <= 147 < turn + duration,
              "recurring Gold item")
        matches = []
        for distance, count in [(19, 1), (95, 2), (99, 2), (179, 3)]:
            deal, a, b, live, x, y, n = save.Reader(core, m.start() - distance).read("3i3Bi")
            if ((deal, item) in refs and {a, b} == {payer, recipient}
                    and (live, x, y, n) == (1, 0, 0, count)):
                matches.append((deal, item))
        check(len(matches) == 1 and matches[0] not in receipts, "live Gold reference")
        receipts[matches[0]] = (turn, payer, gold)
    check(list(receipts.values()) == [(120, 3, 4), (125, 7, 53), (126, 7, 10), (126, 5, 2),
                                      (131, 1, 16), (134, 5, 2), (135, 3, 4), (141, 3, 2)]
          and seven.intersection(receipts) == {(1063, 8), (1065, 4)}, "active receipts")
    print("Gold receipts (turn, payer, amount)", receipts, "total", sum(v[2] for v in receipts.values()))
    print("Gold Q8 opening, net, balance", int(opening * 256), 153877, 670073)


def bilateral(save, core, pair):
    check = save.require
    code = save.type_id
    # Government IDs immediately before the policy collections. All
    # these XP2 governments have zero OtherGovernmentIntolerance.
    seats = [
        (3146537, "MERCHANT_REPUBLIC", 100), (6622393, "MONARCHY", 138),
        (7271710, "OLIGARCHY", 145), (8086877, "AUTOCRACY", 102),
        (8761747, "MONARCHY", 130), (9494329, "AUTOCRACY", 130),
        (10377024, "OLIGARCHY", 115), (11472404, "AUTOCRACY", 103),
    ]
    for offset, name, turn in seats:
        check(save.Reader(core, offset).read("Iiii") == (code("GOVERNMENT_" + name), -1, -1, turn),
              "government and adoption")

    # The effective count and most recent ending turn are separate
    # 64-seat arrays in Player::Diplomacy. Join with active deals.
    access = save.Reader(core, 3081339)
    grants, ended = access.read("64i")[:8], access.read("64i")[:8]
    check(ended == (-1, 93, 136, 141, 106, 113, 113, 115), "previous border closures")
    deals = {}
    marker = re.escape(struct.pack("<II", code("DEAL_ITEM_AGREEMENTS"), 5))
    for m in re.compile(marker).finditer(core, 19342000):
        item, sub, parent, action, turn, duration, host, guest = (
            save.Reader(core, m.end()).read("iiiIiiii"))
        if host and guest:
            continue
        deal, x, y, live, a, b, n = save.Reader(core, m.start() - 19).read("3i3Bi")
        check((live, a, b, n) in [(1, 0, 0, 1), (1, 0, 0, 2)]
              and {x, y} == {host, guest} and guest == 0 and host not in deals
              and (sub, parent, action) == (0, 0, code("DIPLOACTION_OPEN_BORDERS"))
              and item > 0 and duration == 30 and turn < 147 < turn + duration,
              "active border grant")
        deals[host] = (deal, turn)
    check(deals == {7: (1064, 125), 5: (1067, 129), 1: (1069, 133), 3: (1074, 141)}
          and grants == tuple(int(i in deals) for i in range(8)), "bilateral grants")

    # V3 directed trade edges keep their last itinerary after removal.
    # Check both endpoint IDs and the stored cursor on each active edge.
    cities = {(c["owner"], c["id"]): c["plot"] for c in pair["city_entities"]
              if "147" in c.get("Population", {})}
    routes = {}
    marker = re.escape(struct.pack("<iI", 6, code("YIELD_FOOD")))
    for m in re.finditer(marker, core):
        r = save.Reader(core, m.start() - 52)
        edge, _, version, uid, turn = r.read("5i")
        if (edge, version) != (3, 4):
            continue
        r.read("4i")
        src, origin, dst, dest = r.read("h2xih2xi")
        if src and dst or uid < 0:
            continue
        for _ in range(2):
            check(r.count() == 6, "route yields")
            r.read("Ii" * 6)
        active, starts, removed = r.read("Bii")
        check(starts == removed + active, "trade counters")
        if not active or src:
            check(not active or src >= 8, "unexpected incoming major route")
            continue
        path = r.read("i" * r.count(256))
        position, forward = r.read("iB")
        check(cities[src, origin] == path[0] and pair["end"]["plots"][path[-1]]["saved_owner"] == dst
              and (dst >= 8 or cities[dst, dest] == path[-1]), "trade endpoints")
        leg = len(path) - 1
        step = (147 - turn) % (2 * leg)
        check(position == leg - abs(leg - step) and forward == (0 < step <= leg), "route step")
        check(uid not in routes, "duplicate active edge")
        routes[uid] = (turn, dst, path[0], path[-1], path[position])
        if uid == 71:
            check(path == (3096, 3097, 3098, 3099, 3100, 3101, 3017, 2934, 2850, 2767,
                           2683, 2600, 2601), "route 71 itinerary")
        if uid == 86:
            check(path == (3733, 3734, 3735, 3736, 3737, 3653)
                  and (starts, removed) == (2, 1), "return from the capital")
    check(routes[86] == (145, 0, 3733, 3653, 3735), "slot 5 itinerary")
    check(len(routes) == 13 and sorted(uid for uid, row in routes.items() if 0 < row[1] < 8)
          == [66, 71, 72, 74, 77, 82, 87], "active outgoing routes")
    check({(v[2], v[3]) for v in routes.values() if v[1] == 7} == {(893, 906), (893, 825)},
          "routes to the two Lavras")
    partners = {row[1] for row in routes.values() if 0 < row[1] < 8}
    check(partners == deals.keys(), "outgoing partners")
    print("Active routes (start, seat, origin, destination, current)", routes)
    print("Borders (deal, start)", deals, "previous endings", ended)
    return [331 + 25 * (seat in partners) + 25 * grants[seat] for seat in range(1, 8)]


def dominance(save, core, pair):
    # Player::Culture vectors in 771432, in major seat order.
    rows = []
    for seat, offset in enumerate((3151506, 6627362, 7276663, 8091830,
                                   8766716, 9499282, 10381977, 11477357)):
        reader = save.Reader(core, offset)

        def vector(kind):
            save.require(reader.count() == 64, "culture vector length")
            return reader.read(kind * 64)

        tourism = vector("i")
        flags = vector("B")
        timers = vector("i")
        modifier, ally, _, _, reduction, _ = reader.read("i" * 6)
        save.require(reduction == 0, "overall Tourism reduction")
        lifetime, domestic, _, visitors = reader.read("iiii")
        sources = vector("i")
        save.require(not any(tourism[8:] + sources[8:]) and not tourism[seat]
                     and not sources[seat], "major tourism indices")
        save.require(tuple(v // (256 * 200 * 8) for v in tourism) == sources,
                     "visitor thresholds")
        save.require(sum(sources) == visitors, "visiting tourists")
        rows.append((lifetime, domestic, sources[:8]))
        if seat == 7:
            save.require(tourism[:7] == (668810, 764387, 667808, 584795, 854577, 1156765, 768623),
                         "other visitor destination")
        if seat == 0:
            save.require(modifier == 25 and ally == 0, "tourism modifier and alliance")
            save.require(tourism[1:8] == (4703198, 4602231, 3881529, 4332603,
                                           4770270, 4298910, 4779244), "international Tourism")
            # No founded religion, no held relics. Hold city output fixed
            # and isolate the four monopoly bonuses from bilateral changes.
            local = [c["Tourism"]["147"] for c in pair["city_entities"]
                     if c["owner"] == 0 and "147" in c.get("Population", {})]
            base = sum(n * (100 + modifier) // 100 for n in local)
            save.require((len(local), sum(local), base) == (27, 305, 372), "city forecasts")
            gains = [base * pct * 256 // 100 for pct in bilateral(save, core, pair)]
            prior = [(n - gain) // (1600 * 256) for n, gain in zip(tourism[1:8], gains)]
            save.require(prior == [10, 10, 8, 9, 10, 9, 10], "controlled prior visitors")
            print("Tourism Q8", tourism[1:8], "projected gains", gains, "prior visitors", prior)
            save.require(reader.read("ii") == (0, -1), "extra trade Tourism and auto theme")
            locations = {}
            for _ in range(reader.count(4536)):
                plot, amount = reader.read("ii")
                save.require(0 <= plot < 4536 and plot not in locations, "tourism location")
                origin, count = reader.read("ii") if reader.count(1) else (-1, 0)
                save.require(origin == -1 and count >= 0, "aggregate tourist count")
                locations[plot] = amount, count
            save.require(len(locations) == 144 and sum(v[0] for v in locations.values()) == 5212
                         and sum(v[1] for v in locations.values()) == visitors, "tourism totals")
            hill = pair["end"]["plots"][3600]
            save.require(locations[3600] == (0, 0) and hill["t"] == "TERRAIN_PLAINS_HILLS"
                         and not hill.get("im"), "former Tourism site on the hill")
            save.require(locations[3048] == (8, 0), "Pyramids lifetime and visitors")
            print("Tourism locations", len(locations), "Pyramids", locations[3048])
            save.require(flags[:8] == (0,) + (1,) * 7 and timers[:8] == (-1,) + (0,) * 7,
                         "Indonesia dominance")
    for seat, (lifetime, domestic, _) in enumerate(rows):
        departures = sum(sources[seat] for _, _, sources in rows)
        save.require(lifetime // (256 * 100) - departures == domestic, "domestic tourists")
    save.require([r[0] for r in rows] == [4752976, 964629, 1990698, 786263,
                                         983951, 1042272, 1652894, 1767360],
                 "lifetime Culture Q8")
    save.require([r[1] for r in rows] == [184, 25, 65, 20, 26, 27, 53, 58],
                 "submitted domestic counts")
    print("Indonesia visitors", sum(rows[0][2]), "by source", rows[0][2],
          "domestic by seat", [row[1] for row in rows])


def identity(save, core, pair):
    # Submission-specific City::CulturalIdentity v14. No accumulated
    # identities in these cities. The loyalty level is a definition hash.
    width = pair["end"]["width"]
    for plot in (2543, 1882, 2332, 3008, 1969, 3464, 3636, 2880, 2214):
        city, = [c for c in pair["city_entities"]
                 if c["plot"] == plot and "147" in c.get("Population", {})]
        header = struct.pack("<IIII", 51, city["id"], plot % width, plot // width)
        save.require(core.count(header) == 1, "identity city header")
        start = core.index(header)
        owner, founder, _, liberator, uid, pop, capital = struct.unpack_from("<6i?", core, start + 16)
        save.require(owner == city["owner"] and uid == city["id"], "identity city ID")
        if plot in (1882, 2332):
            expected = (3, 3, 0, True) if plot == 1882 else (3, 0, -1, False)
            save.require((owner, founder, liberator, capital) == expected, "seat 3 transfers")
        levels = {save.type_id(f"LOYALTY_LEVEL_{i}"): i for i in range(4)}
        records = []
        for m in re.finditer(struct.pack("<I", 14), core[start+22000:start+24500]):
            row = struct.unpack_from("<15iIi", core, start + 22000 + m.start())
            if row[3] == 0 and row[15] in levels:
                records.append(row)
        row, = records
        print(plot, "population", pop, "capital", capital, "extra pressure", row[16] / 256)
        if plot in (1882, 2332, 2880, 2214):
            expected = {1882: (25600, 7168, 2, 0), 2332: (25600, 2928, 2, 0),
                        2880: (5888, -6912, 1, 1), 2214: (10768, -2032, 1, 6)}
            save.require((row[1], row[2], row[4], row[5]) == expected[plot],
                         f"loyalty change and trend at {plot}")
            print(plot, "founder", founder, "liberator", liberator, "last change",
                  row[2] / 256, "outcome", row[4], "turns", row[5])
        if plot in (2880, 2214):
            save.require(founder == row[12] == 2 and core[start + 58] == 1, "occupation")
            save.require(row[1] - row[2] == 50 * 256, "capture loyalty")
            if plot == 2880:
                # Districts v4 keeps the owner's packed IDs in city order.
                ids = []
                for tile, kind in [(2880, "CITY_CENTER"), (3048, "WONDER"), (2796, "HARBOR")]:
                    key = struct.pack("<IIII", tile % width, tile // width, uid,
                                      save.type_id("DISTRICT_" + kind))
                    version, district = struct.unpack_from("<II", core, core.index(key) - 8)
                    save.require(version == 15 and core.count(key) == 1, "district identity")
                    ids.append(district)
                order = struct.pack("<5I", 4, 3, *ids)
                save.require(core.count(order, start, start + 2700) == 1, "district order")
            print(plot, "loyalty", row[1] / 256, "change", row[2] / 256,
                  "modifiers", row[14] / 256, "level", levels[row[15]])
    # DiplomaticRelations v16, 64 seats. Symmetric entries hold a value
    # followed by the turn. Pair (0,2) is three entries from the end.
    start = core.index(struct.pack("<III", 16, 64, 2016)) + 147221
    for offset, label in [(0, "grievances"), (4 + 2016 * 8, "holder")]:
        save.require(struct.unpack_from("<I", core, start + offset)[0] == 2016, label)
        value, turn = struct.unpack_from("<ii", core, start + offset + 4 + 2013 * 8)
        print("Seats 0 and 2", label, value, "turn", turn)


def prophet_sources(save, core, pair, local):
    from great_people import timeline

    prophets = {"john_the_baptist", "laozi", "zoroaster", "songtsan_gampo", "o_no_yasumaro"}
    people = timeline(core, save)
    claims = [row for row in people if row[2] in prophets]
    end = pair["end"]
    save.require((end["width"], end["height"]) == (84, 54) and len(claims) == 5,
                 "Standard Prophet cap")
    print("Prophets", claims)
    check = save.require
    check((140, 0, "james_young", 545) in people, "Young recruitment")
    for turn, person in ((118, "irene_of_athens"), (133, "piero_de_bardi"),
                         (135, "timur"), (138, "horatio_nelson")):
        check(any(row[:3] == (turn, 0, person) for row in people), f"{person} recruitment")
    # Resources::m_aFreeResourceVisibility and Techs::m_abHasTech.
    def flags(start, length):
        reader = save.Reader(core, start)
        check(reader.count() == length, "flag vector length")
        values = dict(reader.read("IB") for _ in range(length))
        check(len(values) == length and max(values.values()) == 1, "flag values")
        return values
    free = flags(3155127, 54)
    tech = flags(3165532, 77)
    check(not tech[save.type_id("TECH_ECONOMICS")], "Corporations still locked")
    check(tech[save.type_id("TECH_MASS_PRODUCTION")] and end["plots"][3685]["ri"],
          "Kampung housing and river at 3685")
    for plot, improvement in ((3599, "FARM"), (3686, "ALCAZAR"), (3852, "FISHING_BOATS"),
                              (3769, "KAMPUNG"), (3853, "KAMPUNG"), (3936, "KAMPUNG")):
        tile = end["plots"][plot]
        check(tile["oc"] == end["plots"][3685]["oc"] and not tile["p"]
              and tile["im"] == "IMPROVEMENT_" + improvement, f"active site {plot}")
    check(end["plots"][3599]["r"] == "RESOURCE_WHEAT" and
          end["plots"][3852]["r"] == "RESOURCE_FISH", "3685 resources")
    check(sum(free.values()) == free[save.type_id("RESOURCE_OIL")] == 1, "free Oil")
    boosts = flags(3165921, 77)
    refining = save.type_id("TECH_REFINING")
    check(not tech[refining] and boosts[refining], "Refining")
    check(sum(tech.values()) == 42 and list(tech)[55] == save.type_id("TECH_COMPUTERS")
          and tech[save.type_id("TECH_COMPUTERS")], "Computers")
    print("Free Oil without Refining, known technologies", sum(tech.values()))
    totals = [0, 0, 0]
    upkeep = 0
    for city in local:
        plot = city["plot"]
        # Buildings v10, sorted hash arrays of int16 plot IDs and bool damage.
        base = queue_end(save, core, city) + 8
        build_queue(save, core, city, base - 8)
        damage = base + 138 * 6 + 4
        save.require(struct.unpack_from("<I", core, damage - 4)[0] == 138, "building count")

        def building(kind):
            code = struct.pack("<I", save.type_id("BUILDING_" + kind))
            loc = core.index(code, base, base + 138 * 6)
            flag = damage + 5 * ((loc - base) // 6)
            save.require((loc - base) % 6 == 0 and core[flag:flag+4] == code, kind)
            return struct.unpack_from("<h", core, loc + 4)[0], bool(core[flag + 4])

        for cost, names in enumerate((
            "LIBRARY AMPHITHEATER SHIPYARD FERRIS_WHEEL GOV_TALL CONSULATE ARENA WORKSHOP "
            "BARRACKS SHRINE",
            "UNIVERSITY MUSEUM_ARTIFACT GOV_FAITH FACTORY ZOO MUSEUM_ART TEMPLE ARMORY",
            "COAL_POWER_PLANT",
        ), 1):
            for name in names.split():
                site, damaged = building(name)
                if site >= 0 and not damaged:
                    upkeep += cost
        worship = {1105: 1019, 1442: 1359}
        check(building("SYNAGOGUE") == (worship.get(plot, -1), False), "Synagogue")
        if plot in worship:
            previous, = [c for c in pair["city_entities"] if c["plot"] == plot and c["owner"] == 4]
            check(previous["BuildingsBuiltByType"]["BUILDING_SYNAGOGUE"] == 1,
                  "Cree worship building")
        if plot == 3733:
            check(building("GOV_FAITH")[0] >= 0 and not building("GOV_FAITH")[1], "Chapel")
        if plot == 3824:
            check(building("HALICARNASSUS_MAUSOLEUM")[0] >= 0 and
                  not building("HALICARNASSUS_MAUSOLEUM")[1], "Mausoleum")
        if plot == 2880:
            save.require(building("MONUMENT") == (plot, True), "pillaged Monument")
        for site in end["sites"]:
            if (site["city"] != city["id"] or site["type"] != "DISTRICT_HOLY_SITE"
                    or not site["complete"]):
                continue
            x = site["plot"]
            key = struct.pack("<IIII", x % 84, x // 84, city["id"], save.type_id(site["type"]))
            position = core.index(key)
            save.require(core.count(key) == 1 and core[position + 422] == 0, "Holy Site")
            check((building("TEMPLE") == (x, False)) == (plot in (1859, 1105, 1442)),
                  "operating Temple")
            totals[0] += 1
            for i, name in enumerate(("SHRINE", "TEMPLE"), 1):
                totals[i] += building(name) == (x, False)
    submitted_upkeep(save, core, pair, upkeep)
    print("Intact Holy Sites, Shrines, Temples", totals)
    return sum(totals)


def corporations(save, core, pair):
    check = save.require
    types = {"IMPROVEMENT_INDUSTRY", "IMPROVEMENT_CORPORATION"}
    check(not any(p.get("im") in types for p in pair["start"]["plots"]), "opening enterprises")
    final = [(i, p["saved_owner"], p["im"], p["p"])
             for i, p in enumerate(pair["end"]["plots"]) if p.get("im") in types]
    check(final == [(i, seat, "IMPROVEMENT_INDUSTRY", i == 1024) for i, seat in
                    [(567, 7), (788, 0), (892, 0), (1024, 4), (1153, 7),
                     (1972, 0), (3234, 0), (3908, 0)]], "final enterprises")

    # Only Stock Exchanges and Seaports have Product slots. Check every
    # Buildings v10 location vector, including those outside major cities.
    marker = struct.pack("<iII", 10, 138, save.type_id("BUILDING_MONUMENT"))
    bases = {hit.start() + 8 for hit in re.finditer(re.escape(marker), core)
             if struct.unpack_from("<I", core, hit.start() + 8 + 138 * 6)[0] == 138}
    check(len(bases) == 51, "building inventories")
    for base in bases:
        locations = dict(struct.iter_unpack("<Ih", core[base:base + 138 * 6]))
        check(len(locations) == 138, "building location hashes")
        for key in ("BUILDING_STOCK_EXCHANGE", "BUILDING_SEAPORT"):
            check(locations[save.type_id(key)] == -1, f"unexpected Product venue {base}")
    majors = set()
    for c in pair["city_entities"]:
        if "147" not in c.get("Population", {}):
            continue
        plot = c["plot"]
        header = struct.pack("<IIII", 51, c["id"], plot % 84, plot // 84)
        check(core.count(header) == 1, f"major city header {plot}")
        start = core.index(header)
        base = core.index(marker, start, start + 22000) + 8
        check(base in bases and base not in majors, f"major city inventory {plot}")
        majors.add(base)
    check(len(majors) == 44, "final major city count")
    print("Eight Industries, no Corporation or Product venue in 51 inventories")


def city_faith(save, core, pair, local, assignments, bases):
    check = save.require
    tiles = pair["end"]["plots"]
    # Governor v16. The packed city component follows the localization key.
    check(struct.unpack_from("<III", core, 3630052) ==
          (16, 327684, save.type_id("GOVERNOR_THE_CARDINAL")), "Moksha")
    check(struct.unpack_from("<II", core, 3630098) == (2 << 16, tiles[3464]["oc"]) and
          struct.unpack_from("<IB", core, 3630256) ==
          (save.type_id("GOVERNOR_PROMOTION_CARDINAL_BISHOP"), 1), "Bishop posting")
    for center, site in ((906, 1073), (825, 743)):
        target, = [c for c in pair["city_entities"] if c["plot"] == center and c["owner"] == 7
                   and "147" in c.get("Population", {})]
        key = struct.pack("<IIII", site % 84, site // 84, target["id"], save.type_id("DISTRICT_LAVRA"))
        start = core.index(key)
        check(core.count(key) == 1 and tiles[site]["saved_owner"] == 7 and
              core[start + 36] == 1 and core[start + 422] == 0, "completed Lavra")

    def neighbors(x):
        return list(job_plots(x, 84))[1:7]

    def coast(x):
        return tiles[x]["t"] == "TERRAIN_COAST"

    districts = {s["plot"]: s for s in pair["end"]["sites"] if s["complete"] and
                 s["type"] != "DISTRICT_WONDER" and s["plot"] not in (2796, 1103)}
    check({s["type"] for s in districts.values() if s["city"] == tiles[3464]["oc"]} ==
          {"DISTRICT_CITY_CENTER", "DISTRICT_CAMPUS", "DISTRICT_ENCAMPMENT"}, "Bishop districts")
    check(tiles[3212]["f"] == "FEATURE_DELICATE_ARCH" and
          [x for x in assignments[3464] if 3212 in neighbors(x)] == [3296], "Arch job")
    for c in local:
        center = c["plot"]
        worked = assignments[center]
        faith = 2 * any(coast(n) for n in neighbors(center))
        faith += sum(tiles[n].get("r") == "RESOURCE_TOBACCO" for n in worked)
        if center == 3824:
            faith += sum(map(coast, worked))
        # Chapel, two international destinations, Arch and Bishop.
        faith += {3733: 5, 893: 2, 3464: 2 + 4}.get(center, 0)
        for x, site in districts.items():
            if site["city"] != c["id"] or site["type"] != "DISTRICT_HOLY_SITE":
                continue
            ring = neighbors(x)
            faith += sum(tiles[n]["t"].endswith("_MOUNTAIN") for n in ring)
            faith += sum(n in districts for n in ring) // 2 + sum(map(coast, ring)) // 2
            faith += 2 * sum(tiles[n].get("f") == "FEATURE_VESUVIUS" for n in ring)
            synagogue = x in (1019, 1359)
            faith += 2 + 4 * (x in (1776, 1019, 1359)) + 5 * synagogue
            faith += worked.count(x) * (2 + synagogue)
        check(bases[center] == 256 * faith, f"base Faith at {center}")
    check(sum(bases.values()) == 144 * 256, "base total")
    print("All 27 base Faith rates", sum(bases.values()) / 256)


def current_offers(save, core, points, classes):
    check = save.require
    # Player Religion v20 and GreatPeoplePoints v13.
    check(struct.unpack_from("<IiiIIii", core, 3154721) ==
          (20, 996093, 0, save.type_id("BELIEF_LADY_OF_THE_REEDS_AND_MARSHES"), 0, -9999, -9999),
          "Faith reserve, direct rate, pantheon and holy city")
    check((points[0]["PROPHET"], points[0]["SCIENTIST"]) == (185686, 107280), "GP reserves")
    r = save.Reader(core, 3624959 + 252)
    check(r.read("iiBB") == (0, 0, 0, 0) and r.count() == 6, "free points, refund and bans")
    check(not any(r.read("Ii")[1] for _ in range(6)) and r.count() == 10, "patronage discounts")
    rates = dict(r.read("Ii") for _ in range(10))
    check({k: v for k, v in rates.items() if v} ==
          {save.type_id("GREAT_PERSON_CLASS_ADMIRAL"): 100}, "Admiral rate")
    # Present timeline is keyed by class. Empty rows have no individual.
    r = save.Reader(core, 18234738)
    check(r.count() == 10, "timeline length")
    offers = [("ana_nzinga", 240), ("matthew_perry", 1685), ("leonardo_da_vinci", 240),
              ("zhou_daguan", 240), (None, 2147483647), ("dmitri_mendeleev", 545),
              ("william_shakespeare", 240), ("hieronymus_bosch", 240), ("dimitrie_cantemir", 545)]
    for name, (person, price) in zip(classes, offers, strict=True):
        key, version, uid, role, _, cost, claimant, turn = r.read("5I3i")
        expected = save.type_id("GREAT_PERSON_INDIVIDUAL_" + person.upper()) if person else 0xffffffff
        check(key == role == save.type_id("GREAT_PERSON_CLASS_" + name) and version == 5 and
              uid == expected and (cost, claimant, turn) == (price, -1, -1), f"offer {name}")
    print("Faith reserve", 996093 / 256, "empty Prophet offer, Mendeleev", offers[5][1])


def audit(save, core, pair):
    check = save.require
    check(pair["seat"]["leader"] == "LEADER_GITARJA", "wrong seat")
    check(pair["seat"]["difficulty"] == "DIFFICULTY_DEITY", "wrong difficulty")
    check(pair["seat"]["size"] == "MAPSIZE_STANDARD", "wrong map size")
    corporations(save, core, pair)
    # The local culture component stores policy hashes paired with slot kinds.
    cards = "RAID NAVAL_INFRASTRUCTURE SKYSCRAPERS WISSELBANKEN RAJ GOV_CLASSICAL_REPUBLIC"
    policies = {save.type_id("POLICY_" + key): key for key in cards.split()}
    r = save.Reader(core, 3150291)
    check(r.read("ii") == (6, 6), "policy vector")
    active = []
    for _ in range(6):
        code, slot = r.read("Ii")
        check(slot in (0, 1, 2, 4) and code in policies, "policy or slot")
        active.append(policies.pop(code))

    def vector(prefix, names):
        return re.compile(struct.pack("<I", len(names)) + b"".join(
            re.escape(struct.pack("<I", save.type_id(prefix + name))) + b"(.{4})"
            for name in names
        ), re.DOTALL)

    def ticks(hit):
        return [int.from_bytes(n, "little", signed=True) for n in hit.groups()]

    yields = vector("YIELD_", "FOOD PRODUCTION GOLD SCIENCE CULTURE FAITH".split())
    # Influence stores a yield vector, four integers (suzerain, changes,
    # disable count and levy timer), then two more yield vectors.
    influence = [m for m in yields.finditer(core)
                 if yields.match(core, m.end() + 16) and yields.match(core, m.end() + 68)]
    check(len(influence) == 18, "unexpected player records")
    player = influence[0]
    rates = ticks(yields.match(core, player.end() + 68))
    patrons = [struct.unpack_from("<i", core, m.end())[0] for m in influence[8:]]
    check(all(-1 <= n < 8 for n in patrons), "suzerain")
    # The v51 capital's owner indexes the corresponding Influence component.
    bologna = save.Reader(core, 15522342)
    check(bologna.read("10i") == (51, 65536, 48, 40, 14, 14, 14, -1, 65536, 8)
          and save.Reader(core, 15523465).string() == "LOC_CITY_NAME_BOLOGNA"
          and patrons[14 - 8] == 0, "Bologna suzerainty")
    local = sorted((c for c in pair["city_entities"]
                    if c["owner"] == 0 and "147" in c.get("Population", {})),
                   key=lambda c: c["id"] & 65535)
    # The two consecutive city vectors are modified and base yields.
    rows = [m for m in yields.finditer(core, 3651388, 6063749 + 52)
            if yields.match(core, m.end())]
    population = 0
    specialists = {}
    assignments = {}
    for c, hit in zip(local, rows, strict=True):
        check(struct.unpack_from("<I", core, hit.start() - 4)[0] == c["id"], "rate ID")
        row = ticks(hit)
        population += city_activation(save, core, pair["end"], c, row, specialists, assignments)
        check(c["Faith"]["147"] == row[-1] // 256, f"Faith at {c['plot']}")

    check(specialists == {3817: 2, 3569: 2, 3909: 1, 2059: 1, 1888: 1, 1359: 3},
          "district workers")
    print("Submission population", population, "specialists", specialists)
    bases = {c["plot"]: ticks(yields.match(core, hit.end()))[-1]
             for c, hit in zip(local, rows, strict=True)}
    city_faith(save, core, pair, local, assignments, bases)
    rows = [ticks(hit) for hit in rows]

    # The two captured cities have one non-wonder district apiece.
    # District::Instance v15 ends in siege and pillage flags.
    width = pair["end"]["width"]
    for center, plot, kind in [(2880, 2796, "HARBOR"), (2214, 2130, "THEATER")]:
        uid = next(c["id"] for c in local if c["plot"] == center)
        key = struct.pack("<IIII", plot % width, plot // width, uid,
                          save.type_id("DISTRICT_" + kind))
        pos = core.index(key)
        check(core.count(key) == 1 and struct.unpack_from("<i", core, pos - 8)[0] == 15,
              f"district header at {plot}")
        print(plot, kind, "pillaged", bool(core[pos + 422]))
    print("Hanging Gardens", [i for i, p in enumerate(pair["end"]["plots"])
                              if p.get("o") == 0 and p.get("wonder_type") ==
                              "BUILDING_HANGING_GARDENS"])

    # GreatPeoplePoints has consecutive balance, earned and flat-bonus
    # vectors. Only the first nine of the ten classes matter here.
    classes = "GENERAL ADMIRAL ENGINEER MERCHANT PROPHET SCIENTIST WRITER ARTIST MUSICIAN"
    first = 3624959
    points = []
    for start in range(first, first + 3 * 84, 84):
        check(struct.unpack_from("<I", core, start)[0] == 10, "class count")
        reader = save.Reader(core, start + 4)
        values = {}
        for name in classes.split():
            code, amount = reader.read("Ii")
            check(code == save.type_id("GREAT_PERSON_CLASS_" + name), "class hash")
            values[name] = amount
        points.append(values)
    current_offers(save, core, points, classes.split())
    city = sum(row[-1] for row in rows)
    raj = rates[-1] * patrons.count(0)
    unused = points[1]["PROPHET"]
    builder_production(save, core, pair)
    treasury(save, core, pair)
    dominance(save, core, pair)
    identity(save, core, pair)
    base = prophet_sources(save, core, pair, local)
    check(base * 256 + points[2]["PROPHET"] == unused, "earned Prophet points")
    check(city == 33286 and raj == 3072 and unused == 7680, "submission components")
    check(pair["graphs"]["FAITHPERTURN"][-1] == [147, 43731 / 256], "opening rate")
    print("Cards", active)
    print("Suzerains", patrons, "per tributary Q8", rates)
    print("City Faith", city / 256, "whole", sum(row[-1] // 256 for row in rows))
    print("Prophet balance, earned, bonus", [p["PROPHET"] / 256 for p in points])
    print("With Raj and unused Prophets", (city + raj + unused) / 256)
    print("Opening graph", pair["graphs"]["FAITHPERTURN"][-1])


if __name__ == "__main__":
    reader, finish, pair = map(Path, sys.argv[1:])
    sys.path.insert(0, str(reader / "tools/gotm"))
    import save

    audit(save, save.game_core(finish)[0], json.loads(pair.read_text()))
