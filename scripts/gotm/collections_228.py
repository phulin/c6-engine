"""Join the final collections, policies, workers, routes and suzerains of 791528."""

import argparse
from collections import Counter
import json
from pathlib import Path
import re
import struct
import sys
import zlib


def code(key):
    return zlib.crc32(key.encode()) ^ 0xFFFFFFFF


# Start of the GreatWorkBuildings vectors, including their counts.
OFFSETS = {
    2912: 3404801, 2741: 3428053, 2905: 3451279, 2578: 3497679,
    3329: 3520926, 3662: 3544106, 3586: 3567403, 3657: 3590643,
    3151: 3613797, 3750: 3636993, 4090: 3683182, 4009: 3706317,
}


def attach_culture(save, core, pair):
    require = save.require
    require(pair["totals"]["CurrentGovernment"] == {"GOVERNMENT_DIGITAL_DEMOCRACY": 0},
            "unexpected government")
    government, _, _, adopted = save.Reader(core, 3789574).read("Iiii")
    require(government == code("GOVERNMENT_DIGITAL_DEMOCRACY") and adopted == 203,
            "unexpected adoption turn")
    queue, next_civic, overflow, _, _, completed = save.Reader(core, 3794558).read("iIiiBI")
    require(queue == 1 and next_civic == code("CIVIC_ENVIRONMENTALISM")
            and completed == code("CIVIC_DIGITAL_DEMOCRACY") and overflow == 290031,
            "unexpected last civic or overflow")
    pair["culture_overflow"] = overflow
    rival = save.Reader(core, 31399593)
    require(rival.read("iIiiiiiBI") ==
            (8, code("MOMENT_GOVERNMENT_ENACTED_TIER_1_FIRST_IN_WORLD"),
             34, -9999, -9999, 3, 140, 0, code("ERA_ANCIENT"))
            and rival.read("iIi") == (1, code("MOMENT_DATA_GOVERNMENT"), 1)
            and rival.string() == "" and rival.read("iii") == (0, 0, 3),
            "unexpected earlier Autocracy")
    governments = pair["government_moments"] = []
    used = pair["totals"]["GovernmentInUseByType"]
    elapsed = used["GOVERNMENT_CHIEFDOM"]
    for tier, (offset, serial, key, index, era) in enumerate([
            (31407867, 255, "AUTOCRACY", 1, "CLASSICAL"),
            (31456690, 887, "MERCHANT_REPUBLIC", 6, "MEDIEVAL"),
            (31509434, 1574, "DEMOCRACY", 9, "INDUSTRIAL"),
            (31523354, 1755, "DIGITAL_DEMOCRACY", 11, "INDUSTRIAL")], 1):
        r = save.Reader(core, offset)
        kind = f"MOMENT_GOVERNMENT_ENACTED_TIER_{tier}_FIRST"
        if tier > 1:
            kind += "_IN_WORLD"
        require(r.read("iIiiiiiBI") == (8, code(kind), elapsed, -9999, -9999, 0, serial,
                                        0, code("ERA_" + era)), "unexpected government moment")
        require(r.read("iIi") == (1, code("MOMENT_DATA_GOVERNMENT"), index)
                and r.string() == "", "unexpected government data")
        other, extra, points = r.read("iii")
        require(other == extra == 0, "unexpected government context")
        governments.append(dict(turn=elapsed, government=key.lower(), index=index,
                                points=points, serial=serial, era=era.lower()))
        elapsed += used["GOVERNMENT_" + key]
    require(elapsed == adopted + 1, "government tenure mismatch")
    keys = (
        "levee_en_masse ecommerce collective_activism online_communities "
        "satellite_broadcasts market_economy colonial_taxes heritage_tourism "
        "international_space_agency gov_democracy sports_media"
    ).split()
    names = {code("POLICY_" + key.upper()): key for key in keys}
    r = save.Reader(core, 3793328)
    require(r.read("ii") == (11, 11), "unexpected policy count")
    cards = pair["policies"] = []
    for _ in range(11):
        key, slot = r.read("Ii")
        require(key in names and slot in (0, 1, 4), "unexpected card or slot")
        cards.append(dict(key=names.pop(key), slot=slot))

    # Each local city has two radius-three vectors, ordinary and locked jobs.
    offsets = [
        3384406, 3407773, 3431016, 3454252, 3477399, 3500680, 3523860,
        3547140, 3570397, 3593534, 3616747, 3639903, 3662941, 3686071, 3709195,
    ]
    for c, offset in zip(pair["cities"], offsets, strict=True):
        r = save.Reader(core, offset)
        counts = []
        for _ in range(2):
            require(r.count() == 37, "unexpected worker vector")
            counts.append(r.read("i" * 37))
        jobs = [a + b for a, b in zip(*counts)]
        require(jobs[0] == 1 and min(jobs) >= 0 and sum(jobs) == c["pop"] + 1,
                "worker count disagrees with population")
        c["jobs"] = jobs

        # City Culture v17 follows Citizens. Tourism modifiers use two
        # single-byte flags between three leading and two trailing integers.
        culture = offset + 381
        version, ticks, acquired, bonus = save.Reader(core, culture).read("4i")
        require(version == 17 and ticks >= 0, "unexpected city Culture")
        tourism = save.Reader(core, culture + 36).count()
        extra, people, levels, preview, _, _, frozen, gold_version = save.Reader(
            core, culture + 40 + 22 * tourism).read("6iBi")
        require(extra == people == frozen == 0 and gold_version == 11,
                "unexpected city Culture tail")
        require(preview == -1 or (0 <= preview < len(pair["end"]["plots"]) and
                "saved_owner" not in pair["end"]["plots"][preview]), "claimed preview")
        c["border"] = dict(ticks=ticks, acquired=acquired, bonus=bonus,
                           levels=levels, preview=None if preview == -1 else preview)

        # Growth v23 follows the citizen component. The capital has an
        # additional 132 bytes between the job vectors and Growth.
        growth = offset + (5731 if c["capital"] else 5599)
        v = save.Reader(core, growth).read("11iB22i")
        require(v[0] == 23 and v[33] == 0 and all(
            v[i] == 0 for i in (8, 15, 16, 18, 24, 25, 26, 27, 28, 30, 31, 32)),
            "unexpected additional growth modifiers")
        c["amenities"] = dict(civics=v[9], parks=v[17], improvements=v[19])
        require(v[1] >= 0 and not any(v[i] for i in (2, 3, 5, 6, 7, 11, 12, 13, 14, 29)),
                "unexpected growth or housing modifier")
        notices = [None if t == -(1 << 31) else t for t in v[20:24]]
        require(all(t is None or c["founded"] <= t <= 203 for t in notices),
                "unexpected growth notice date")
        c["growth"] = dict(food=v[1], building_housing=v[4], notices=notices)

    # The v8 moment tail has a one-byte flag before the era hash,
    # a map of data keys and integer values, then three empty vectors.
    first = pair["classical"] = []
    for offset, name, data in (
        (31407310, "GAME_ERA_STARTED_WITH_GOLDEN_AGE", {"PLAYER_ERA": 1}),
        (31407798, "CIVIC_CULTURVATED_IN_ERA_FIRST",
         {"PLAYER_ERA": code("ERA_CLASSICAL"), "CIVIC": 8}),
        (31407867, "GOVERNMENT_ENACTED_TIER_1_FIRST", {"GOVERNMENT": 1}),
        (31408738, "PLAYER_GAVE_ENVOY_BECAME_SUZERAIN_FIRST_IN_WORLD",
         {"CITY_STATE_PLAYER": 19}),
    ):
        r = save.Reader(core, offset)
        version, key, turn, _, _, player, _, _, era = r.read("iIiiiiiBI")
        require((version, key, player, era) == (8, code("MOMENT_" + name), 0,
                code("ERA_CLASSICAL")), "unexpected Classical moment")
        entries = dict(r.read("II") for _ in range(r.count()))
        require(entries == {code("MOMENT_DATA_" + k): v for k, v in data.items()},
                "unexpected Classical moment data")
        _, _, _, points = r.read("4i")
        first.append([turn, points])

    # A camp moment contains the coordinates of the clearing unit.
    version, kind, turn, x, y, player = save.Reader(core, 31395341).read("iIiiii")
    require((version, kind, player) == (8, code("MOMENT_BARBARIAN_CAMP_DESTROYED"), 0),
            "unexpected first camp")
    pair["first_camp"] = [turn, y * pair["start"]["width"] + x]

    villages = pair["villages"] = []
    for offset in (31390852, 31392381, 31394091, 31400291):
        version, key, turn, x, y, seat = save.Reader(core, offset).read("iIiiii")
        require((version, key, seat) == (8, code("MOMENT_GOODY_HUT_TRIGGERED"), 0),
                "unexpected village moment")
        villages.append([turn, y * pair["start"]["width"] + x])
    require(save.Reader(core, 3382774).read("Ii") == (code("GOODYHUT_SURVIVORS"), 1),
            "unexpected Survivors count")
    for offset, size, key in ((31462976, 10, "SMALL"), (31515433, 15, "MEDIUM")):
        version, kind, turn, _, _, seat = save.Reader(core, offset).read("iIiiii")
        require((version, kind, seat) == (8, code(f"MOMENT_CITY_SIZE_{key}_FIRST"), 0),
                "unexpected size moment")
        first = min(int(t) for c in pair["cities"] for t, pop in c["population"].items()
                    if pop >= size)
        require(first == turn + 1, "unexpected population sample timing")

    # Influence stores the suzerain, change count, disable count and levy
    # timer just before the six yield modifiers per tributary.
    def rates(offset):
        r = save.Reader(core, offset)
        require(r.count() == 6, "bad influence yield count")
        values = {}
        for key in "food production gold science culture faith".split():
            h, value = r.read("Ii")
            require(h == code("YIELD_" + key.upper()), "bad yield hash")
            values[key] = value
        return values

    modifiers = rates(4066287)
    require(modifiers["science"] == modifiers["culture"] == 5 * 256,
            "unexpected suzerainty bonus")
    minors = [
        20910714, 21549023, 22205802, 22881367, 23516843, 24062578,
        24708690, 25345038, 26022737, 26684096, 27347462, 27993930,
    ]
    pair["suzerains"] = []
    pair["envoys"] = []
    for offset in minors:
        tokens = []
        for start in (offset - 656, offset - 396):
            r = save.Reader(core, start)
            require(r.count() == 64, "bad influence token vector")
            tokens.append(r.read("8i"))
        pair["envoys"].append([n + v for n, v in zip(*tokens)])
        rates(offset)
        suzerain, = save.Reader(core, offset - 16).read("i")
        require(-1 <= suzerain < 8, "bad suzerain")
        pair["suzerains"].append(suzerain)


def attach_routes(save, core, pair):
    """Join active v3 edges to the local cities, excluding expired itineraries."""
    require = save.require
    local = {c["plot"]: c["id"] for c in pair["cities"]}
    plots = pair["end"]["plots"]
    keys = [code("YIELD_" + key) for key in
            ("FOOD", "PRODUCTION", "GOLD", "SCIENCE", "CULTURE", "FAITH")]
    marker = re.escape(struct.pack("<iI", 6, keys[0]))
    routes = pair["routes"] = []
    for hit in re.compile(marker).finditer(core, 30500000, 31400000):
        r = save.Reader(core, hit.start() - 52)
        edge, _, route, uid, start = r.read("5i")
        if (edge, route) != (3, 4) or not core[hit.start() + 104]:
            continue
        r.read("4i")  # Trader and attached resource
        src, src_id, dst, dst_id = r.read("h2xih2xi")
        bonuses = []
        for _ in range(2):
            require(r.count() == 6, "bad route yield count")
            values = []
            for key in keys:
                h, value = r.read("Ii")
                require(h == key, "bad route yield")
                values.append(value)
            bonuses.append(values)
        active, started, completed = r.read("Bii")
        require(active == 1 and started == completed + 1, "invalid active route")
        path = r.read("i" * r.count(256))
        pos, forward = r.read("iB")
        require(0 <= pos < len(path) and forward <= 1, "invalid Trader position")
        if src != 0 and dst != 0:
            continue
        for owner, city, plot in [(src, src_id, path[0]), (dst, dst_id, path[-1])]:
            require(plots[plot]["saved_owner"] == owner, "wrong trade partner")
            if owner == 0:
                require(local[plot] == city, "wrong local trade city")
        routes.append(dict(id=uid, start=start, path=path, bonuses=bonuses,
                           position=pos, forward=bool(forward)))
    require(len(routes) == len({t["id"] for t in routes}) == 21, "unexpected routes")

    # Match each foreign yield district to its city by v15 component ID.
    for offset, uid, plot, key in [
        (16403562, 65536, 2397, "COMMERCIAL_HUB"),
        (11754370, 655367, 1078, "COMMERCIAL_HUB"),
        (20845687, 65536, 1737, "COMMERCIAL_HUB"),
        (18729114, 524295, 2137, "SUGUBA"),
        (16394347, 131073, 2558, "HOLY_SITE"), (11746105, 655367, 1161, "LAVRA"),
        (25291715, 65536, 3482, "HOLY_SITE"),
        (16399631, 65536, 2480, "ENCAMPMENT"),
        (16400501, 65536, 2312, "INDUSTRIAL_ZONE"),
        (18725199, 524295, 2305, "INDUSTRIAL_ZONE"),
        (16392591, 65536, 2309, "CAMPUS"), (16395233, 131073, 2559, "CAMPUS"),
        (18735204, 524295, 2134, "CAMPUS"),
        (16391286, 65536, 2395, "CITY_CENTER"), (16401806, 65536, 2394, "THEATER"),
        (16391721, 131073, 2560, "CITY_CENTER"), (16396570, 131073, 2643, "THEATER"),
        (11743495, 655367, 1247, "CITY_CENTER"), (11746540, 655367, 1162, "THEATER"),
        (20845252, 65536, 1736, "CITY_CENTER"),
        (24002950, 65536, 2237, "CITY_CENTER"),
        (25291280, 65536, 3568, "CITY_CENTER"),
        (18724764, 524295, 2220, "CITY_CENTER"),
    ]:
        r = save.Reader(core, offset)
        version, _, x, y, city, kind = r.read("iiiiiI")
        require((version, city, x + 84 * y, kind, core[offset + 44]) ==
                (15, uid, plot, code("DISTRICT_" + key), 1), "bad trade district")

    # Player Trade stores separate domestic and international gold per
    # specialty district. City Trade holds incoming and resource rates.
    for offset, gold in [(4061180, 0), (4061232, 3)] + [
            (start + 52 * index, value)
            for start in (3428278, 3637218)
            for index, value in ((1, 2), (2, 2), (5, 1), (6, 2), (7, 3))]:
        require(save.Reader(core, offset + 20).read("Ii") == (keys[2], gold * 256),
                "unexpected trade gold")
    # Same 77-entry technology list for the three major destinations.
    foreign = pair["trade_techs"] = {}
    for owner, start in [(4, 11777852), (6, 16433926), (7, 18758536)]:
        techs = foreign[owner] = []
        for delta, key in [(0, "animal_husbandry"), (40, "bronze_working"),
                           (115, "military_engineering"), (170, "industrialization"),
                           (230, "radio"), (260, "combined_arms")]:
            h, flag = save.Reader(core, start + delta).read("IB")
            require(h == code("TECH_" + key.upper()) and flag <= 1, "bad resource technology")
            if flag:
                techs.append(key)
    posts = pair["posts"] = []
    for center, offset in ((2395, 16137352), (2560, 16160965), (1247, 11600683),
                           (1736, 20834914), (3568, 25280922), (2220, 18593096)):
        version, n, active = save.Reader(core, offset - 76).read("iiB")
        require((version, n) == (12, 64) and active <= 1, "bad trading post")
        if active:
            posts.append(center)

    # v6 plot records vary in length. Check each terrain against the map
    # before reading the rail tier and trailing working-city component ID.
    terrain = {code(plot["t"]) for plot in plots}
    marker = re.compile(b"|".join(re.escape(struct.pack("<I", t)) for t in terrain))
    starts = [m.start() - 12 for m in marker.finditer(core, 2701684, 3030007)]
    require(len(starts) == len(plots), "bad plot count")
    rails = pair["rail"] = []
    roads = pair["roads"] = []
    for q, start in enumerate(starts):
        require(struct.unpack_from("<I", core, start + 12)[0] == code(plots[q]["t"]),
                "unexpected terrain")
        if core[start + 38] == 4:
            rails.append(q)
        elif core[start + 38] == 3:
            roads.append(q)
    starts.append(3030007)

    def assigned(q):
        return plots[q].get("saved_owner"), struct.unpack_from("<i", core, starts[q + 1] - 17)[0]

    deposits = pair["trade_resources"] = {}
    for center in (2395, 2560, 1247, 1736, 3568, 2220):
        deposits[center] = [q for q, plot in enumerate(plots)
                            if plot.get("r") and assigned(q) == assigned(center)]


def attach_power(save, core, pair):
    """Read the eight v10 City::Power loads, including the regional Factory."""
    cities = {city["plot"]: city for city in pair["cities"]}
    for plot, start in [(2741, 3429074), (2905, 3452320), (2578, 3498752),
                        (3586, 3568468), (3151, 3614818), (2916, 3475461),
                        (3329, 3521927), (3662, 3545107)]:
        r = save.Reader(core, start)
        version, free, temporary, demand, modifier, ever, _ = r.read("5iBi")
        save.require(version == 10 and not free and not modifier and ever <= 1,
                     "unexpected power header")
        save.require(not r.count(), "unexpected free sources")
        delivered = 0
        for _ in range(r.count()):
            version, amount, source, _, host = r.read("iiIii")
            save.require(version == 10 and source == code("RESOURCE_COAL")
                         and host == cities[3662]["id"], "bad delivery")
            delivered += amount
        city = cities[plot]
        buildings = {code(k): k for k in city["buildings"]}
        loads = {}
        for _ in range(r.count()):
            version, amount, building, project = r.read("iiIi")
            save.require(version == 10 and project == -1 and amount % 256 == 0,
                         "bad building demand")
            loads[buildings[building]] = amount // 256
        if plot in (2741, 2905, 2578, 3586, 3151):
            save.require(loads["BUILDING_FILM_STUDIO"] == 3, "unexpected studio load")
        save.require(sum(loads.values()) * 256 == demand
                     and delivered == temporary and temporary % 256 == 0, "power mismatch")
        city["power"] = dict(delivered=temporary // 256, loads=loads)


def attach_festivals(save, core, pair):
    # m_aProjectYield and m_uiProjectYieldProjectHash in City::Instance.
    marker = re.escape(struct.pack("<I", code("PROJECT_ENHANCE_DISTRICT_THEATER")))
    cities = {city["plot"]: city for city in pair["cities"]}
    for hit in re.compile(marker).finditer(core, 3380000, 3730000):
        start = hit.start() - 120
        if struct.unpack_from("<i", core, start)[0] != 6:
            continue  # also appears in project progress and queue records
        r = save.Reader(core, start + 4)
        for name in "FOOD PRODUCTION GOLD SCIENCE CULTURE FAITH".split():
            h, value = r.read("Ii")
            save.require(h == code("YIELD_" + name), "bad project yield")
            if name == "CULTURE":
                plot = {3407480: 2741, 3477095: 2578}[start]
                cities[plot]["festival_q8"] = value
            else:
                save.require(value == 0, "unexpected Festival yield")
    save.require(sum("festival_q8" in c for c in cities.values()) == 2, "Festival count")


def attach_workshops(save, core, pair):
    """Check the Great Person record and the city's ordinary building changes."""
    r = save.Reader(core, 31364358)
    version, person, cls, _, cost, owner, turn = r.read("iIIIiii")
    save.require((version, person, cls, cost, owner, turn) ==
                 (5, code("GREAT_PERSON_INDIVIDUAL_LEONARDO_DA_VINCI"),
                  code("GREAT_PERSON_CLASS_ENGINEER"), 240, 0, 168), "bad engineer record")
    pair["leonardo_turn"] = turn
    # After the ordinary changes come 15 city-state changes, an empty vector and the
    # GreatWorkBuildings vector. Three cities have no venues.
    starts = dict(OFFSETS)
    starts.update({2916: 3474536, 4169: 3660132, 3991: 3729441})
    for city in pair["cities"]:
        plot = city["plot"]
        end = starts[plot] - 8 - 12 * 15
        count = 5 if plot == 4090 else 4
        r = save.Reader(core, end - 4 - 12 * count)
        save.require(r.count() == count, "unexpected building changes")
        changes = [r.read("IIi") for _ in range(count)]
        save.require(r.count() == 15, "unexpected city-state changes")
        for name in ("SHRINE", "TEMPLE"):
            save.require((code("BUILDING_" + name), code("YIELD_FOOD"), 3) in changes,
                         "bad Feed the World grant")
        culture = [n for b, y, n in changes if b == code("BUILDING_WORKSHOP")
                   and y == code("YIELD_CULTURE")]
        save.require(culture == [6], "unexpected Workshop yield")
        city["workshop_culture"] = culture[0]
        # The location (int16) and pillage (byte) arrays are keyed by
        # building hash. The two Preserve entries are consecutive in both.
        base = end - 4 - 12 * count
        if plot == 3329:
            sites = save.Reader(core, base - 2410 + 12)
            damage = save.Reader(core, base - 1708 + 10)
            for key, expected in (("BUILDING_CONSULATE", 0), ("BUILDING_CHANCERY", 1)):
                building, site = sites.read("Ih")
                flag, pillaged = damage.read("IB")
                save.require(building == flag == code(key) and site == 3497 and
                             pillaged == expected, "bad Diplomatic Quarter building")
            building, progress = save.Reader(core, 3509173).read("Ii")
            save.require(building == code("BUILDING_CHANCERY") and progress == 217 * 256,
                         "unexpected Chancery repair credit")
            city["chancery_credit"] = progress // 256
            grants = {r.read("IIi") for _ in range(15)}
            save.require((building, code("YIELD_SCIENCE"), 3) in grants and
                         (building, code("YIELD_GOLD"), 12) in grants, "bad Chancery grants")
        sites = save.Reader(core, base - 2410)
        damage = save.Reader(core, base - 1708)
        for name in ("GROVE", "SANCTUARY"):
            key = "BUILDING_" + name
            building, site = sites.read("Ih")
            flag, pillaged = damage.read("IB")
            save.require(building == flag == code(key) and not pillaged, "bad Preserve entry")
            if key in city["buildings"]:
                save.require(any(d["plot"] == site and d["complete"] and
                                 d["type"] == "DISTRICT_PRESERVE" for d in city["districts"]),
                             "missing Preserve")
                city[name.lower() + "_site"] = site
            else:
                save.require(site == -1, "unexpected Preserve building")


def attach_progress(save, core, pair):
    import great_people
    people = great_people.timeline(core, save)
    save.require((68, 0, "marcus_licinius_crassus", 60) in people,
                 "unexpected first American merchant")
    save.require((91, 0, "marco_polo", 155) in people and (126, 0, "zheng_he", 120) in people,
                 "unexpected incoming route merchants or admirals")
    save.require((159, 0, "john_spilsbury", 545) in people, "unexpected Toys merchant")
    save.require((181, 0, "john_rockefeller", 855) in people, "unexpected merchant")
    save.require((203, 0, "ada_lovelace", 420) in people, "unexpected last recruitment")
    save.require(save.Reader(core, 16420797).read("Ii") == (code("POLICY_WISSELBANKEN"), 2),
                 "unexpected ally policy")
    save.require(save.Reader(core, 3460847).read("I") == (code("UNIT_BIPLANE"),),
                 "unexpected Aerodrome city order")
    classes = "general admiral engineer merchant prophet scientist writer artist musician".split()
    for field, offset in (("balance_q8", 4065128), ("earned_q8", 4065212)):
        r = save.Reader(core, offset)
        save.require(r.count() == 10, "bad Great Person class count")
        points = pair[field] = {}
        for cls in classes:
            h, value = r.read("Ii")
            save.require(h == code("GREAT_PERSON_CLASS_" + cls.upper()), "bad Great Person class")
            points[cls] = value

    names = """marina_raskova ching_shih shah_jahan mary_katherine_goddard -
               mary_leakey beatrix_potter sofonisba_anguissola peter_ilyich_tchaikovsky""".split()
    offers = pair["offers"] = {}
    for i, (cls, key) in enumerate(zip(classes, names, strict=True)):
        v, person, h, _, cost, seat, turn = save.Reader(core, 31365318 + 32*i).read("iIIIiii")
        save.require((v, h, seat, turn) == (5, code("GREAT_PERSON_CLASS_" + cls.upper()), -1, -1),
                     "unexpected current Great Person class or claimant")
        if key == "-":
            save.require((person, cost) == (0xffffffff, 0x7fffffff), "unexpected Prophet offer")
        else:
            save.require(person == code("GREAT_PERSON_INDIVIDUAL_" + key.upper()), "unexpected offer")
            offers[cls] = dict(person=key, cost=cost)
    version, uid, kind = save.Reader(core, 3957587).read("iiI")
    x, y = save.Reader(core, 3957615).read("ii")
    moves, = save.Reader(core, 3957664).read("i")
    version_gp, person, cls, charges = save.Reader(core, 3961113).read("iIIi")
    save.require((version, uid, kind, version_gp, person, cls) ==
                 (28, 11730974, code("UNIT_GREAT_ENGINEER"), 1,
                  code("GREAT_PERSON_INDIVIDUAL_ADA_LOVELACE"), code("GREAT_PERSON_CLASS_ENGINEER")),
                 "bad surviving Great Engineer")
    pair["ada"] = dict(plot=y * pair["end"]["width"] + x, moves=moves, charges=charges)

    definitions = Path(__file__).resolve().parents[2] / "crates/c6-rules/src/research.rs"
    keys = re.findall(r'node\("([a-z_0-9]+)"', definitions.read_text())
    aliases = {"wheel": "the_wheel", "games_and_recreation": "games_recreation",
               "drama_and_poetry": "drama_poetry"}
    for kind, offset, count, field in [("TECH", 3808189, 77, "TechsAcquired"),
                                       ("CIVIC", 3793448, 61, "CivicsAcquired")]:
        names = {code(kind + "_" + aliases.get(k, k).upper()): k for k in keys}
        r = save.Reader(core, offset)
        save.require(r.count() == count, "bad progress count")
        keys_in_order = []
        known = pair[kind.lower() + "s"] = []
        for _ in range(count):
            h, enabled = r.read("IB")
            keys_in_order.append(h)
            save.require(enabled <= 1, "bad research flag")
            if enabled:
                known.append(names.pop(h))
        save.require(len(known) == pair["turns"][-1]["stats"][field], "bad progress")
        # Parallel boost flags persist after completion, without a date or source.
        save.require(r.count() == count, "bad boost count")
        boosts = [r.read("IB") for _ in range(count)]
        save.require([h for h, _ in boosts] == keys_in_order and
                     all(v <= 1 for _, v in boosts), "bad boost vector")
        if kind == "TECH":
            for key in ["TECH_APPRENTICESHIP", "TECH_SAILING", "TECH_RADIO", "TECH_INDUSTRIALIZATION"]:
                save.require((code(key), 1) in boosts, f"missing boost for {key}")
        else:
            save.require(r.count() == count, "bad civic progress count")
            progress = [r.read("Ii") for _ in range(count)]
            save.require([h for h, _ in progress] == keys_in_order, "bad civic order")
            future = code("CIVIC_NEAR_FUTURE_GOVERNANCE")
            save.require((future, 1) in boosts and (code("CIVIC_DIGITAL_DEMOCRACY"), 1) in boosts
                         and (code("CIVIC_ENVIRONMENTALISM"), 0) in progress,
                         "unexpected closing civic balances")
            pair["future_progress"] = dict(progress)[future]
        target = "TECH_MATHEMATICS" if kind == "TECH" else "CIVIC_RECORDED_HISTORY"
        save.require((code(target), 1) in boosts, f"missing boost for {target}")


def attach_religions(save, core, pair):
    religions = {code("RELIGION_" + name): i for i, name in enumerate(
        ["CONFUCIANISM", "PROTESTANTISM", "ORTHODOXY", "JUDAISM"])}
    religions[0xffffffff] = -1
    for at, key in [(31948836, "FEED_THE_WORLD"), (31948874, "SYNAGOGUE")]:
        save.require(save.Reader(core, at).read("IiI") ==
                     (code("BELIEF_" + key), 2, code("RELIGION_CONFUCIANISM")), "bad belief")
    starts = [3390270, 3413505, 3436748, 3459984, 3483131, 3506412, 3529592,
              3552872, 3576129, 3599266, 3622479, 3645635, 3668673, 3691803, 3714927]
    for city, start in zip(pair["cities"], starts, strict=True):
        r = save.Reader(core, start)
        save.require(r.read("iI") == (5, code("RELIGION_CONFUCIANISM")), "bad majority")
        rows = city["pressure"] = []
        for _ in range(r.count(5)):
            version, key, followers, pressure, paid = r.read("iIiiB")
            save.require(version == 5 and pressure >= 0 and paid <= 1, "bad religion row")
            rows.append([religions[key], followers, pressure])
        save.require(sum(row[1] for row in rows) == city["pop"], "bad followers")


def attach_treasury(save, core, pair):
    require = save.require
    r = save.Reader(core, 3809599)
    version, balance, rate, other, interest, discount, upgrade, weapons, levy, net, penalty = r.read("11i")
    require(version == 10 and not any((rate, interest, upgrade, weapons, levy, penalty)),
            "unexpected treasury")
    require(balance // 256 == pair["turns"][-1]["stats"]["Gold"], "wrong treasury owner")
    account = pair["treasury"] = dict(balance=balance, other=other, net=net, discount=discount)
    require(r.count() == 59, "unexpected improvement count")
    r.read("Ii" * 59)
    refs = [r.read("ii") for _ in range(r.count())]
    require(len(refs) == 330 and len(set(refs)) == 330, "bad deal references")

    # A reference alone does not establish that the item still exists.
    # Scan the surviving deal items, not the treasury's historical ID list.
    payments = account["payments"] = []
    unmatched = set(refs)
    for m in re.finditer(re.escape(struct.pack("<II", 0x05eb0df7, 5)), core):
        item, sub, parent, flags, turn, duration, payer, recipient, a, b, c, version, gold = (
            save.Reader(core, m.end()).read("13i"))
        if payer and recipient:
            continue
        require((sub, parent, flags, a, b, c, version) == (0, 0, 0, 0, 1, 0, 1)
                and item > 0 and duration == 30 and gold > 0 and turn + duration > 203
                and min(payer, recipient) == 0 < max(payer, recipient) < 8, "bad Gold item")
        # In this attachment Gold is the last of one, two or four items.
        matches = []
        for distance, size in [(19, 1), (99, 2), (251, 4)]:
            deal, x, y, active, p, q, n = save.Reader(core, m.start() - distance).read("3i3Bi")
            if ((deal, item) in unmatched and {x, y} == {payer, recipient}
                    and (active, p, q, n) == (1, 0, 0, size)):
                matches.append((deal, item))
        require(len(matches) == 1, "ambiguous treasury item")
        unmatched.remove(matches[0])
        payments.append([payer, recipient, turn + duration, gold])
    require(len(payments) == 74, "unexpected recurring payments")

    # v28 units with stock maintenance. The remaining builders, traders,
    # Great People and Rock Bands have zero base maintenance.
    units = account["units"] = []
    engineers = account["engineers"] = []
    for name, offset in [
        ("line_infantry", 3841591), ("military_engineer", 3888052),
        ("courser", 3893790), ("cuirassier", 3963373), ("spearman", 3974961),
        ("field_cannon", 3986501), ("military_engineer", 3992311),
        ("military_engineer", 3998065), ("biplane", 4021174),
        ("military_engineer", 4027328),
    ]:
        version, uid, kind = save.Reader(core, offset - 8).read("iiI")
        x, y = save.Reader(core, offset + 20).read("ii")
        formation, = save.Reader(core, offset + 45).read("i")
        require(version == 28 and kind == code("UNIT_" + name.upper()) and 0 <= formation <= 2,
                "bad maintenance unit")
        plot = y * pair["end"]["width"] + x
        units.append([name, plot, formation])
        if name == "military_engineer":
            moves, _, _, charges = save.Reader(core, offset + 69).read("4i")
            engineers.append([plot, moves, charges])

    lowlands = []
    for i in range(54):
        version, kind, q = save.Reader(core, 3134598 + i * 33).read("iIi")
        require(version == 9 and kind == code(f"COASTAL_LOWLAND_{1 + i // 18}M"), "bad lowland")
        if pair["end"]["plots"][q].get("o") == 0:
            lowlands.append([q, 1 + i // 18])
    require(lowlands == [[2244, 1]], "unexpected domestic lowlands")
    account["lowland"] = lowlands[0][0]

    # Player::Resources saves the signed domestic balance after exports.
    keys = {code("RESOURCE_" + name.upper()): name for name in (
        "citrus cocoa coffee diamonds dyes incense marble mercury silk spices "
        "wine toys amber olives honey").split()}
    copies = account["luxuries"] = {}
    for i in range(54):
        key, n, domestic, imports, exports = save.Reader(core, 3798131 + i * 20).read("IIiii")
        if key in keys:
            require(n == 3 and domestic + imports > 0, "missing luxury supply")
            copies[keys[key]] = [domestic, imports, exports]
    require(len(copies) == 15, "missing resource ownership row")
    cities = {city["id"]: city["plot"] for city in pair["cities"]}
    r = save.Reader(core, 3799647)
    rows = account["allocations"] = []
    for _ in range(r.count()):
        city, key = r.read("II")
        require(city in cities and key in keys, "unknown luxury assignment")
        rows.append([cities[city], keys[key]])
    require(Counter(k for _, k in rows) == {k: 4 for k in copies}, "bad luxury grants")

    for name, offset, index in [("coal", 3798951, 0), ("oil", 3799031, 4)]:
        key, count, stock, imports, exports = save.Reader(core, offset).read("I4i")
        require(key == code("RESOURCE_" + name.upper()) and count == 3
                and not imports and not exports, "bad resource ownership")

        def value(at):
            k, n = save.Reader(core, at + index * 8).read("Ii")
            require(key == k, "bad resource key")
            return n

        account[name] = dict(stock=stock, extracted=value(3799543), free=value(3802643),
                             power=value(3804387), units=value(4046564))


def attach_sites(save, core, climate):
    require = save.require
    banks = climate["banks"] = {}
    sites = climate["sites"] = []
    events = climate["events"]

    def join(plot, name, rows, kinds, slot):
        matching = [e for e in events if e["plot"] == plot and e["kind"] in kinds]
        require(len(matching) == len(rows), "incomplete site history")
        counts = [0, 0, 0]
        for event, (turn, severity, protected) in zip(matching, rows):
            require(event["turn"] == turn and event["feature"][slot] == name
                    and event["kind"] == kinds[severity], "unmatched site event")
            event.update(severity=severity, protected=protected)
            counts[severity] += 1
        return counts

    r = save.Reader(core, 3085148)
    for river in range(r.count()):
        version, name, index = r.read("iii")
        require(version == 4 and index == river, "bad river registry")
        land = r.read("i" * r.count())
        plots = r.read("i" * r.count())
        r.read("I")
        r.string()
        floods = []
        for _ in range(r.count()):
            v, turn, duration, severity, mitigated = r.read("4iB")
            require(v == 5 and duration == 1, "bad flood")
            floods.append((turn, severity, bool(mitigated)))
        r.read("ii" * r.count())
        require(r.read("8i") == (3, 64000, 85333, 128000, 3, 102, 76, 51),
                "unexpected flood periods")
        if plots:
            banks[plots[0]] = plots
            require(all(p in land for p in plots), "missing bank")
            counts = join(plots[0], name, floods,
                          ["FLOOD_MODERATE", "FLOOD_MAJOR", "FLOOD_1000_YEAR"], 0)
            sites.append(dict(plot=plots[0], river=river, counts=counts))
    require(r.offset == 3093815 and len(banks) == 6, "bad river vector")

    v = save.Reader(core, 3062839)
    for _ in range(v.count()):
        version, name, plot, discoverer, active = v.read("iiiIi")
        require(version == 5 and not v.string(), "bad volcano")
        eruptions = []
        for _ in range(v.count()):
            ver, turn, duration, severity = v.read("4i")
            require(ver == 7 and duration == severity + 1, "bad eruption")
            eruptions.append((turn, severity, False))
        require(v.read("i" * v.count())[0] == plot, "bad eruption footprint")
        require(v.read("8i") == (3, 204, 128, 76, 3, 32000, 51200, 85333),
                "bad eruption periods")
        counts = join(plot, name, eruptions,
                      ["VOLCANO_GENTLE", "VOLCANO_CATASTROPHIC", "VOLCANO_MEGACOLOSSAL"], 1)
        require((name != -1) == bool(discoverer), "unmatched discoverer")
        sites.append(dict(plot=plot, named=name != -1, active=active, counts=counts,
                          discoverer=discoverer))
    require(v.offset == 3066419 and len(sites) == 34, "bad volcano vector")


def opening_volcanoes(save, core, pair):
    v = save.Reader(core, 3002700)
    rows = []
    for _ in range(v.count()):
        version, name, plot, discoverer, active = v.read("iiiIi")
        save.require((version, name, discoverer, active) == (5, -1, 0, -1)
                     and not v.string() and not v.count(), "unexpected opening volcano")
        save.require(v.read("i" * v.count())[0] == plot and
                     v.read("8i") == (3, 204, 128, 76, 3, 32000, 51200, 85333),
                     "bad opening volcano footprint or periods")
        rows.append(plot)
    save.require(rows == [s["plot"] for s in pair["climate"]["sites"][6:]],
                 "changed volcano registry")
    pair["climate"]["opening_cones"] = rows


def attach_climate(save, core, pair, extra):
    require = save.require
    climate = pair["climate"] = {}
    fuels = {code("RESOURCE_" + k.upper()): k for k in ["oil", "coal"]}
    r = save.Reader(core, 31371655)
    require(r.read("ii") == (28, 7), "unexpected climate component")
    rows = climate["fuels"] = []
    for _ in range(7):
        version, seat, key, total, turn, raw, raw_turn = r.read("iiI4i")
        require(version == 28 and seat < 8 and key in fuels, "unexpected fuel")
        rows.append([seat, fuels[key], total, turn, raw, raw_turn])
    require(r.count() == 4, "bad usage vector")
    climate["usage"] = r.read("4i")
    require(r.read("5i") == (0, -1, 0, 0, 0), "unexpected capture or flooding")
    for key in ["initial", "first", "points", "modifier", "category", "ice", "sea"]:
        climate[key], = r.read("i")
    require(climate.pop("category") & 0xffffffff == code("DEFORESTATION_EXTREME"),
            "unexpected deforestation category")
    require(r.read("BBi") == (0, 0, 0), "unexpected fertility loss")
    for key in ["current", "previous"]:
        require(r.count() == 64, "bad footprint count")
        climate[key] = r.read("64i")[:8]
    climate["worst"], climate["average"] = r.read("ii")

    climate["extra"] = list(extra.items())
    # Parse the entire history, including the flood after the T203 spread.
    history = save.Reader(core, 31377494)
    types = {code("RANDOM_EVENT_" + name): name for name in (
        "FLOOD_MODERATE FLOOD_MAJOR FLOOD_1000_YEAR VOLCANO_GENTLE VOLCANO_CATASTROPHIC "
        "VOLCANO_MEGACOLOSSAL FOREST_FIRE JUNGLE_FIRE METEOR_SHOWER TORNADO_FAMILY "
        "DROUGHT_MAJOR DROUGHT_EXTREME HURRICANE_CAT_4 BLIZZARD_SIGNIFICANT "
        "BLIZZARD_CRIPPLING DUST_STORM_GRADIENT DUST_STORM_HABOOB").split()}
    events = []
    for _ in range(history.count()):
        v, key, river, volcano, wonder, plot, current, direction, turn, end, tiles, pop, units, gains = history.read("iI12i")
        require(v == 4 and key in types, "unknown historical event")
        name = history.string()
        spread, = history.read("B")
        events.append(dict(kind=types[key], plot=plot, turn=turn, gains=gains,
                           feature=(river, volcano, wonder), current=current, direction=direction,
                           end=end, tiles=tiles, pop=pop, units=units, name=name, spread=bool(spread)))
    require(len(events) == 123 and history.offset == 31386950, "bad history")
    climate["events"] = events
    # v8 random event category percentages, split around the v4 history.
    odds = save.Reader(core, 31377458)
    require(odds.read("i") == (8,), "unexpected random event version")
    climate["odds"] = odds.read("8i") + history.read("4i")
    attach_sites(save, core, climate)

    # Each archived storm has a center per turn and a separate ordered
    # list of first hits on the movement turns. Join to cumulative damage.
    storms = climate["storms"] = []
    keys = {"BLIZZARD_SIGNIFICANT": ("blizzard", 1), "BLIZZARD_CRIPPLING": ("blizzard", 2),
            "DUST_STORM_GRADIENT": ("dust", 1), "DUST_STORM_HABOOB": ("dust", 2),
            "HURRICANE_CAT_4": ("hurricane", 1)}
    storm = save.Reader(core, 31372465)
    droughts = climate["droughts"] = []
    drought = save.Reader(core, 31375772)
    fires = climate["fires"] = []
    one = save.Reader(core, 31377153)
    for event in events:
        kind = event["kind"]
        key = code("RANDOM_EVENT_" + kind)
        plot, turn, end = event["plot"], event["turn"], event["end"]
        current, direction = event["current"], event["direction"]
        if kind in keys:
            source, severity = keys[kind]
            require(event["feature"] == (-1, -1, -1) and end == turn + 3 and
                    storm.read("iIiB5i") == (28, key, severity, 0, turn, plot, current, direction, 3),
                    "mismatched storm")
            centers = storm.read("3i")
            affected = storm.read("i" * storm.count(len(pair["start"]["plots"])))
            require(centers[0] == plot and centers[-1] == current
                    and len(set(affected)) == len(affected) and storm.string() == event["name"],
                    "unexpected storm path")
            storms.append(dict(event, source=source, severity=severity, centers=centers,
                               affected=affected))
        elif kind.startswith("DROUGHT_"):
            severity = int(kind == "DROUGHT_EXTREME")
            require(event["feature"] == (-1, -1, -1) and (current, direction) == (plot, -1)
                    and not any(event[k] for k in ("pop", "units", "gains"))
                    and drought.read("iIiBiiiii") == (28, key, severity, 0, turn, plot, end, plot, 7),
                    "mismatched drought")
            plots = drought.read("7i")
            require(plots[0] == plot and drought.string() == event["name"],
                    "unexpected drought location")
            droughts.append(dict(event, severity=severity, plots=plots))
        elif kind == "JUNGLE_FIRE":
            require(event["feature"] == (-1, -1, -1) and (current, direction, end) == (plot, -1, turn + 9)
                    and one.read("iIiii") == (28, key, 1, turn, plot)
                    and one.string() == event["name"] and one.read("ii") == (1, plot),
                    "mismatched fire")
            require(extra[plot] == ([1, 1] if end <= 203 else [0, 0]) + [0] * 4,
                    "unexpected saved fire fertility")
            fires.append(event)
    require(len(storms) == 17 and storm.offset == 31375768, "bad storm sequence")
    require(len(droughts) == 12 and drought.offset == 31376832, "bad drought sequence")
    require(len(fires) == 6 and one.offset == 31377458, "bad Jungle Fire sequence")


def opening_occurrences(save, core, pair):
    # Repeated type hashes and v6 payloads, as in actions_218.py. Check
    # occurrences independently of receipt by any foreign observer.
    def check(offset, turn, kind, value):
        marker = code("GOSSIP_" + kind)
        expected = code(value) if isinstance(value, str) else value
        save.require(save.Reader(core, offset).read("IIiiiI") ==
                     (marker, marker, turn, 0, 6, expected), f"bad {kind} at {offset}")

    for offset, turn, name in (
        (31781547, 47, "ARCHERY"), (31782716, 50, "THE_WHEEL"),
        (31784058, 53, "MASONRY"), (31785504, 58, "HORSEBACK_RIDING"),
        (31785704, 59, "ASTROLOGY"), (31787332, 64, "IRON_WORKING"),
        (31790597, 70, "CONSTRUCTION"), (31792051, 73, "ENGINEERING"),
        (31794141, 78, "MATHEMATICS"), (31796247, 84, "APPRENTICESHIP"),
    ):
        check(offset, turn, "RESEARCH_TECH", "TECH_" + name)
    check(31781943, 48, "CHANGE_GOVERNMENT", "GOVERNMENT_AUTOCRACY")
    check(31781967, 48, "POLICY_ENACTED", "POLICY_DIPLOMATIC_LEAGUE")
    for offset, turn in ((31782331, 49), (31782359, 49), (31782789, 50)):
        check(offset, turn, "CITY_STATE_INFLUENCE", 19)
    check(31812999, 125, "POLICY_ENACTED", "POLICY_RAJ")
    check(31813023, 125, "POLICY_ENACTED", "POLICY_COLONIAL_TAXES")
    check(31813584, 127, "RESEARCH_TECH", "TECH_BANKING")
    check(31814328, 128, "CITY_STATE_INFLUENCE", 15)
    check(31822389, 147, "RESEARCH_TECH", "TECH_INDUSTRIALIZATION")
    check(31834846, 178, "RESEARCH_TECH", "TECH_RADIO")
    # v8 moments carry the southern tip and awarded score. Join the
    # separate v6 gossip stream to check the dates and designation order.
    parks = pair["park_history"] = []
    marker = struct.pack("<I", code("GOSSIP_NATIONAL_PARK_CREATED")) * 2
    offsets = [31486305, 31486358, 31486411, 31490941, 31493478,
               31497329, 31502734, 31507509, 31510193]
    for offset, hit in zip(offsets, re.finditer(re.escape(marker), core), strict=True):
        name = "MOMENT_NATIONAL_PARK_CREATED" + ("_FIRST_IN_WORLD" if not parks else "")
        r = save.Reader(core, offset)
        save.require(r.read("iI") == (8, code(name)), "park moment")
        turn, x, y, actor, _, _, _, n = r.read("5iBIi")
        save.require(actor == n == 0 and not r.string() and
                     save.Reader(core, hit.end()).read("5i") == (turn, actor, 6, x, y),
                     "park designation")
        parks.append([turn, y * pair["end"]["width"] + x, r.read("3i")[2]])
    marker = struct.pack("<I", code("GOSSIP_CITY_STATE_INFLUENCE")) * 2
    signals = []
    contest = []
    for hit in re.finditer(re.escape(marker), core):
        turn, seat, version, minor = save.Reader(core, hit.end()).read("4i")
        if minor == 19 and 146 <= turn <= 152:
            save.require(version == 6, "bad Mogadishu influence record")
            contest.append([turn, seat])
        if seat == 0 and minor == 13:
            save.require(version == 6, "bad Taruga influence record")
            signals.append(turn)
    save.require(signals == [91, 100, 121, 125, 125, 125, 176], "Taruga influence timeline")
    pair["taruga_signals"] = signals
    save.require(contest == [[146, 7]] * 2 + [[147, 0]] * 2 + [[151, 7]] * 2 + [[152, 0]] * 2,
                 "Mogadishu influence timeline")
    pair["mogadishu_contest"] = contest
    marker = struct.pack("<I", code("GOSSIP_ALLIED")) * 2
    declarations = []
    for hit in re.finditer(re.escape(marker), core):
        turn, seat, version, partner = save.Reader(core, hit.end()).read("4i")
        if 0 in (seat, partner):
            save.require(version == 6 and partner == 0, "unexpected alliance parties")
            declarations.append((turn, seat))
    save.require(declarations == [(t, p) for t in (94, 125, 156, 187) for p in (6, 5)],
                 "unexpected American alliances")
    # Final relationship clock and the separate player point balances.
    # An earlier declaration does not identify its type.
    r = save.Reader(core, 3749824)
    save.require(r.count() == 64, "bad alliance point count")
    points = r.read("64i")
    pair["alliances"] = []
    for seat, offset, obj, kind in [(6, 31693060, 32011646, "RELIGIOUS"),
                                    (5, 31693108, 32012104, "RESEARCH")]:
        key, turn = save.Reader(core, offset).read("Ii")
        save.require(save.Reader(core, obj - 12).read("iiiI") == (1, 0, seat, key)
                     and key == code("ALLIANCE_" + kind) and (turn, seat) in declarations,
                     "bad final alliance")
        pair["alliances"].append(dict(seat=seat, kind=kind, turn=turn, points=points[seat]))
    check(31787492, 65, "CULTUREVATE_CIVIC", "CIVIC_DEFENSIVE_TACTICS")
    check(31793472, 76, "CULTUREVATE_CIVIC", "CIVIC_FEUDALISM")
    check(31793524, 76, "POLICY_ENACTED", "POLICY_SERFDOM")
    check(31793548, 76, "POLICY_ENACTED", "POLICY_FEUDAL_CONTRACT")
    check(31793884, 77, "CULTUREVATE_CIVIC", "CIVIC_DRAMA_POETRY")
    check(31794433, 79, "CULTUREVATE_CIVIC", "CIVIC_RECORDED_HISTORY")
    check(31794457, 79, "POLICY_ENACTED", "POLICY_FEUDAL_CONTRACT")
    check(31795323, 81, "CULTUREVATE_CIVIC", "CIVIC_THEOLOGY")
    check(31795371, 81, "POLICY_ENACTED", "POLICY_SERFDOM")
    check(31797533, 88, "RESEARCH_TECH", "TECH_MACHINERY")
    check(31797557, 88, "CULTUREVATE_CIVIC", "CIVIC_CIVIL_SERVICE")
    check(31797713, 88, "FOUND_CITY", pair["cities"][5]["id"])
    check(31793908, 77, "FOUND_CITY", pair["cities"][4]["id"])
    marker = struct.pack("<I", code("GOSSIP_TRAIN_SETTLER")) * 2
    dates = []
    for hit in re.compile(re.escape(marker)).finditer(core, 31772417, 31795815):
        turn, seat, version, unit = save.Reader(core, hit.end()).read("iiiI")
        if seat == 0:
            save.require(version == 6 and unit == code("UNIT_SETTLER"), "bad Settler")
            dates.append(turn)
    save.require(dates == [23, 36, 65, 73, 82], "Settler timeline")
    pair["opening_settlers"] = dates


def attach_independence(save, core, pair):
    # Read the manager independently from the two City v51 components.
    free = pair["independent"] = []
    r = save.Reader(core, 30533899)
    save.require(r.read("4i") == (3, 62, 4, 2), "Free Cities manager")
    for index, (city, identity) in enumerate(((28541300, 28563305), (28564109, 28586010))):
        version, seat, serial, x, y, live, timer, defenses, attacker, tree = r.read("5iB4i")
        save.require((version, seat, serial, live) == (5, 62, index, 1), "Free City instance")
        save.require(r.count() == 144, "inherited unit choices")
        r.read("720x")
        save.require(r.count() == 138, "inherited wall choices")
        inherited = [k for k, allowed in (r.read("IB") for _ in range(138)) if allowed]
        q = y * pair["end"]["width"] + x
        v, _, cx, cy, owner, founder, _, _, _, pop, capital = save.Reader(core, city).read("10iB")
        save.require((v, cx, cy, owner, capital) == (51, x, y, 62, 0) and
                     pair["end"]["plots"][q]["saved_owner"] == owner, "Free City center")
        identity = save.Reader(core, identity)
        version, loyalty, rate = identity.read("3i")
        save.require(version == 14, "Free City identity")
        ledger = []
        for _ in range(identity.count()):
            version, source, total, rejected = identity.read("iiiB")
            save.require(version == 14 and not rejected, "identity source")
            ledger.append([source, total])
        trend, turns, _, _, _, _, _, _, _, _, local = identity.read("11i")
        save.require((trend, turns) == (2, 0), "gaining at maximum")
        # Match each live BuildQueue node with the separate production ledger.
        front, balances, sites = [(28548887, 28549779, 28559166),
                                  (28571644, 28572536, 28581923)][index]
        v, count, order, node, tag, cls, flags, key = save.Reader(core, front).read("7iI")
        save.require((v, count, node, cls, flags) == (16, 1, 2, 1, 0) and order == tag,
                     "Free City production queue")
        building = ["MUSEUM_ART", "CASTLE"][index]
        ledger_reader = save.Reader(core, balances)
        site_reader = save.Reader(core, sites)
        save.require(ledger_reader.count() == site_reader.count() == 138, "building ledgers")
        progress = dict(ledger_reader.read("Ii") for _ in range(138))
        placed = dict(site_reader.read("Ih") for _ in range(138))
        save.require(key == code("BUILDING_" + building) and progress[key] > 0
                     and placed[key] == -1 and key not in inherited
                     and placed[code("BUILDING_WALLS")] == q, "ordinary Free City order")
        # BuildQueue v16. Check all production inputs needed by the
        # Library, its host district and the two existing orders.
        save.require(save.Reader(core, front + 48).read("9i") == (256,) * 9,
                     "unexpected general production multiplier")
        for offset, count, base in [(3988, 36, 0), (4808, 138, 256), (7072, 36, 256)]:
            row = save.Reader(core, front + offset)
            save.require(row.count() == count and
                         all(row.read("Ii")[1] == base for _ in range(count)),
                         "district balance or item multiplier")
        save.require(save.Reader(core, front + 8774).read("ii") == (0, 0)
                     and save.Reader(core, sites - 20).read("iiIii") ==
                     (1, 16, code("DISTRICT_CITY_CENTER"), 100, 10),
                     "overflow, salvage or City Center production")
        save.require(progress[code("BUILDING_LIBRARY")] == 0, "Library investment")
        # CityBuild v17 writes the off-turn center separately from the
        # queue. Each plot has a hash array for every building definition.
        ai, first = [(28672409, 28682967), (28755451, 28773027)][index]
        serial = save.Reader(core, city + 4).read("i")[0]
        header = save.Reader(core, ai)
        save.require(header.read("6i") == (17, 131134, serial, serial, 62, serial),
                     "CityBuild owner and local ID")
        yields = dict(header.read("Ii") for _ in range(header.count()))
        threat = save.Reader(core, ai + 560).read("i")[0]
        center = save.Reader(core, first)
        save.require(center.read("ii") == (37, 138), "center evaluations")
        scores = dict(center.read("Ii") for _ in range(138))
        save.require(len(scores) == 138 and scores[key] == max(scores.values()),
                     "queued building leads center array")
        free.append(dict(building=building, progress=progress[key], inherited=len(inherited),
                         production=yields[code("YIELD_PRODUCTION")], threat=threat,
                         library=scores[code("BUILDING_LIBRARY")],
                         score=scores[key], archaeology=scores[code("BUILDING_MUSEUM_ARTIFACT")],
                         plot=q, founder=founder, population=pop, loyalty=loyalty, rate=rate,
                         ledger=ledger, local=local, timer=timer, defenses=defenses,
                         attacker=attacker, tree=tree))

    save.require(save.Reader(core, 3804491).read("ii") == (27, 75),
                 "wartime major peak strength")
    for offset, district in enumerate(("CITY_CENTER", "HOLY_SITE", "THEATER",
                                       "AQUEDUCT", "CITY_CENTER")):
        row = save.Reader(core, 28595618 + 435 * offset)
        city = 131073 if offset == 4 else 65536
        save.require(row.read("i12xiI20xB") == (15, city, code("DISTRICT_" + district), 1),
                     "Free City district roster")
    prices = save.Reader(core, 28597825)
    save.require(prices.count() == 36, "Free City district prices")
    pair["campus_cost"] = dict(prices.read("Ii") for _ in range(36))[code("DISTRICT_CAMPUS")]
    for pos, size, key in [(28615607, 77, "TECH_WRITING"), (28603211, 61, "CIVIC_HUMANISM")]:
        known = save.Reader(core, pos)
        save.require(known.count() == size and
                     dict(known.read("IB") for _ in range(size))[code(key)] == 1, key)
    save.require(save.Reader(core, 28631058).read("iII") ==
                 (2, code("ERA_MODERN"), code("ERA_INDUSTRIAL")), "Free Cities era")
    for pos, tech, known in [(28615736, "CASTLES", 1), (28615836, "STEEL", 0)]:
        save.require(save.Reader(core, pos).read("IB") == (code("TECH_" + tech), known),
                     "independent wall technologies")
    stats = save.Reader(core, 28612052)
    save.require(stats.read("9i") == (27, 30, 40, 0, 0, 0, 0, 0, 0), "Free Cities strength")
    trained = save.Reader(core, 28612179)
    save.require(trained.count() == 144 and
                 [(k, n) for k, n in (trained.read("Ii") for _ in range(144)) if n]
                 == [(code("UNIT_CROSSBOWMAN"), 1)], "Free Cities trained units")

    # Match manager instance, operation and behavior tree by IDs. The three
    # member lists are created by Operation Move, after recruitment succeeds.
    save.require(free[1]["tree"] == free[1]["attacker"] == -1, "second independent city")
    operation = save.Reader(core, 29207206)
    save.require(operation.read("3i") == (6, 62, 7) and operation.string() == "Free Cities Raid",
                 "operation definition")
    tree = save.Reader(core, 29266144)
    save.require(tree.string() == "Free Cities Assault" and tree.string() == "Free City 0"
                 and tree.read("3i") == (3, -1, free[0]["tree"]), "assault tree")
    team = save.Reader(core, 29207394)
    save.require(team.read("i3BI") == (3, 0, 0, 0, code("UNIT_TREBUCHET")), "team v3")
    members, new = team.read("ii")
    save.require((members, new) == (0, 0) and team.read("5i") == (3, 0, 0, 0, 3),
                 "empty team and movement lists")
    points = [team.read("ii") for _ in range(3)]
    save.require(team.read("iBi") == (0, 0, 6), "operation positions")
    rally, target, _, center, _, _ = [team.read("ii") for _ in range(6)]
    save.require(points[1] == target and rally == center and team.read("ii") == (0, 0),
                 "verification target and local strengths")
    width = pair["end"]["width"]
    save.require(team.read("5i") == (1, -1, 1, *target), "combat district")
    home_x, home_y, _, _, manager_id = save.Reader(core, 29207558).read("5i")
    save.require(home_y * width + home_x == free[0]["plot"] and manager_id == free[0]["tree"],
                 "source and tree")
    unit = save.Reader(core, 28617557)
    save.require(unit.read("4iI") == (1, 3, 28, 2031619, code("UNIT_FIELD_CANNON")),
                 "sole surviving Free Cities unit")
    x, y, _, owner, original = save.Reader(core, 28617593).read("5i")
    form, rank, _, activity, damage, defense, _, moves, shots = save.Reader(
        core, 28617614).read("iiiI5i")
    save.require(owner == original == 62 and not (moves or damage or rank or defense)
                 and shots == 1 and activity == code("ACTIVITY_AWAKE"), "independent unit")
    save.require(save.Reader(core, 28540719).read("7i") == (3, 1, form, x, y, owner, moves)
                 and save.Reader(core, 28540771).read("ii") == (1, 2031619),
                 "independent formation")
    save.require(save.Reader(core, 28620311).read("iBB6i") == (7, 0, 0, 0, 1, 0, 0, 256, 145),
                 "independent experience")
    pair["raid"] = dict(target=target[1] * width + target[0], rally=rally[1] * width + rally[0],
                        members=members, cannon=y * width + x, moves=moves)

    # All three surviving cities of the original owner of 1501 lack a Palace.
    survivors = pair["survivors_3"] = []
    for c in pair["city_entities"]:
        if c["owner"] != 3 or "203" not in c["Population"]:
            continue
        y, x = divmod(c["plot"], pair["end"]["width"])
        header = struct.pack("<5i", 51, c["id"], x, y, 3)
        pos = core.index(header)
        population, capital = save.Reader(core, pos + 36).read("iB")
        save.require(population == c["Population"]["203"] and not capital, "seat 3 capital")
        survivors.append(c["plot"])
    save.require(save.Reader(core, 10317176).read("17i")[-1] == -128, "1242 dark age")
    ages = pair["pressure_ages"] = []
    for age in ("DARK", "NORMAL", "GOLDEN", "HEROIC"):
        marker = struct.pack("<II", 8, code(f"MOMENT_GAME_ERA_STARTED_WITH_{age}_AGE"))
        for match in re.finditer(re.escape(marker), core):
            turn, _, _, owner = save.Reader(core, match.end()).read("4i")
            if turn >= 88 and 1 <= owner <= 4:
                ages.append([turn, owner, age])
    save.require(len(ages) == 12, "age changes")


def attach(save, core, pair):
    attach_independence(save, core, pair)
    from sites_228 import excavations, opening_sites
    opening_sites(save, core, pair)
    opening_occurrences(save, core, pair)
    attach_treasury(save, core, pair)
    import alerts_228
    import engineer_228
    alerts_228.attach(save, core, pair, code)
    engineer_228.attach(save, core, pair, code)
    attach_religions(save, core, pair)
    attach_progress(save, core, pair)
    attach_workshops(save, core, pair)
    attach_routes(save, core, pair)
    attach_festivals(save, core, pair)
    attach_power(save, core, pair)
    attach_culture(save, core, pair)
    influence = save.Reader(core, 4065598)
    earned, base, threshold = influence.read("iii")
    save.require((earned, base, threshold) == (110 * 256, 11 * 256, 250 * 256),
                 "unexpected influence account")
    pair["base_influence"] = base // 256
    import fertility
    plots = pair["end"]["plots"]
    extra = fertility.read_ordered(save, core, plots)
    attach_climate(save, core, pair, extra)
    pair["fertility"] = {q: y for q, y in extra.items()
                         if plots[q].get("o") == 0}
    save.require(save.Reader(core, 3797446).read("I") == (code("BELIEF_EARTH_GODDESS"),),
                 "unexpected pantheon")
    require = save.require
    r = save.Reader(core, 31928930)
    require(r.count() == 109, "unexpected work count")
    artifacts = {code(f"GREATWORK_ARTIFACT_{i+1}"): i for i in range(25)}
    relics = {code(f"GREATWORK_RELIC_{i+1}"): i for i in range(24)}
    works = []
    ordinals = Counter()
    for index in range(109):
        version, key, origin, turn = r.read("iIii")
        name = r.string()
        require(version == 6 and 0 <= origin < 64 and 0 < turn <= 203, "bad work")
        work = dict(index=index, origin=origin, turn=turn)
        if key in artifacts:
            work.update(artifact=artifacts[key], citizen=name)
        elif key in relics:
            work["relic"] = relics[key]
        else:
            require(name.startswith("LOC_GREAT_PERSON_INDIVIDUAL_"), "bad creator")
            # In this save, creation order matches work order. In particular
            # all mixed-form artists created their works in definition order.
            person = name.removeprefix("LOC_GREAT_PERSON_INDIVIDUAL_").removesuffix("_NAME").lower()
            work.update(person=person, ordinal=ordinals[person])
            ordinals[person] += 1
        works.append(work)
    excavations(save, core, pair, works)
    occupied = set()
    for city in pair["cities"]:
        if city["plot"] not in OFFSETS:
            continue
        buildings = city["buildings"] + [w["type"] for w in city["wonders"]]
        keys = {code(k): k[9:].lower() for k in buildings}
        r = save.Reader(core, OFFSETS[city["plot"]])
        rows = city["collections"] = {}
        for _ in range(r.count(5)):
            key, = r.read("I")
            require(key in keys and keys[key] not in rows, "bad venue")
            row = rows[keys[key]] = []
            for _ in range(r.count(4)):
                version, kind, index = r.read("iii")
                require(version == 10 and 0 <= kind <= 6, "bad slot")
                if index == -1:
                    row.append(None)
                else:
                    require(0 <= index < len(works) and index not in occupied, "bad index")
                    occupied.add(index)
                    row.append(works[index])
    require(len(occupied) == 73, "unexpected collection size")
    host, = (c for c in pair["cities"] if "bank" in c.get("collections", {}))
    require(host["plot"] == 3586 and list(host["collections"]) ==
            ["bank", "amphitheater", "museum_art", "film_studio"], "unexpected venue order")
    r = save.Reader(core, 33382227)
    for building in ("BUILDING_BANK", "BUILDING_MARKET"):
        require(r.string() == "BuildingsBuiltByType", "unexpected building counter")
        uid, _, numeric, count, _ = r.read("iiBii")
        require(uid == host["uid"] and numeric == count == 1 and r.string() == building,
                "unexpected Bank and Market sequence")
    host["venue_order"] = list(host["collections"])
    r = save.Reader(core, 3795487)
    locations = {}
    counts = pair["location_visitors"] = {}
    for _ in range(r.count(97)):
        plot, lifetime, visitors = r.read("iii")
        require(plot not in locations and 0 <= visitors <= 1, "bad location")
        locations[plot] = lifetime
        source, count = r.read("ii") if visitors else (-1, 0)
        require(source == -1 and count >= visitors, "bad visitor count")
        counts[plot] = count
    require(len(locations) == 97, "unexpected location count")
    pair["tourism_lifetime"] = locations
    majors = pair["major_culture"] = []
    for owner, offset in enumerate((3794591, 6463790, 8371135, 10391479,
                                    11765848, 14348156, 16421988, 18746670)):
        r = save.Reader(core, offset)
        require(r.count() == 64, "bad tourism vector")
        tourism = r.read("i" * 64)
        require(r.count() == 64, "bad dominance vector")
        dominant = r.read("B" * 64)
        require(r.count() == 64, "bad dominance timers")
        timers = r.read("i" * 64)
        r.read("i" * 6)
        lifetime, domestic, last_domestic, last_visitors = r.read("iiii")
        require(r.count() == 64, "bad visitor vector")
        visitors = r.read("i" * 64)
        require(not any(tourism[8:] + visitors[8:]) and
                not tourism[owner] and not visitors[owner], "bad major indices")
        majors.append(dict(tourism_q8=tourism[:8], lifetime_q8=lifetime,
                           domestic=domestic, last_domestic=last_domestic,
                           last_visitors=last_visitors, visitors=visitors[:8],
                           dominant=dominant[:8], timers=timers[:8]))

    # District v15 records for all locations in the seven concert histories.
    venues = pair["concert_sites"] = []
    districts = {code("DISTRICT_" + key.upper()): key for key in
                 ("wonder", "campus", "entertainment_complex", "theater")}
    for offset in (11740450, 11740885, 11743060, 11744365, 11744800, 11745670,
                   11746540, 11755240, 16393042, 16396570, 18713889, 18726504,
                   18728244, 18730419, 18730854, 18735639):
        version, _, x, y, city, kind = save.Reader(core, offset).read("iiiiiI")
        require(version == 15 and kind in districts and core[offset + 44] == 1,
                "bad concert district")
        plot = y * pair["end"]["width"] + x
        owner = pair["end"]["plots"][plot]["saved_owner"]
        center, = (c["plot"] for c in pair["city_entities"]
                   if c["id"] == city and c["owner"] == owner)
        venues.append(dict(plot=plot, city=city, owner=owner, center=center, kind=districts[kind],
                           buildings=[]))

    # The location and damage arrays have different strides.
    for key, sites in {
        "amphitheater": (11458294, 11481455, 11504624, 11597076, 16157406, 18540864),
        "arena": (18418694, 18540828), "university": (11504636, 11573961, 18418742),
        "broadcast_center": (16157526,), "great_bath": (11528428,),
        "apadana": (11435567,), "oracle": (16157628,), "chichen_itza": (18541146,),
        "huey_teocalli": (18590119,),
    }.items():
        for offset in sites:
            building, site = save.Reader(core, offset).read("Ih")
            require(building == code("BUILDING_" + key.upper()), "bad venue building")
            venue, = (v for v in venues if v["plot"] == site)
            if venue["kind"] != "wonder":
                delta = {"amphitheater": 818, "arena": 824, "university": 816,
                         "broadcast_center": 798}[key]
                flag, damaged = save.Reader(core, offset + delta).read("IB")
                require(flag == building and not damaged, "bad venue damage")
            venue["buildings"].append(key)
    require(all(v["buildings"] for v in venues), "missing concert building")

    # Unit v28. Offsets are relative to the unit type. Promotion flags
    # precede the variable length name and the RockBand component.
    names = ("album_cover_art arena_rock glam_rock goes_to indie music_festival "
             "pop reggae_rock religious_rock roadies space_rock surf_rock").split()
    selections = pair["band_selections"] = {}
    r = save.Reader(core, 4044844)
    for key in names:
        group, kind, selected = r.read("iIi")
        require(group == 22 and kind == code("PROMOTION_" + key.upper()) and selected >= 0,
                "bad promotion selection")
        selections[key] = selected
    bands = pair["bands"] = []
    for unit, flags, level_offset in ((3824319, 3325, 3552), (3835851, 3341, 3566),
                                      (3847409, 3389, 3617), (3899552, 3397, 3624),
                                      (3916994, 3365, 3591), (4015371, 3389, 3613),
                                      (4033134, 3381, 3609)):
        x, y = save.Reader(core, unit + 20).read("ii")
        plot = y * pair["end"]["width"] + x
        promotions = []
        r = save.Reader(core, unit + flags)
        for name in names:
            kind, enabled = r.read("IB")
            require(kind == code("PROMOTION_" + name.upper()) and enabled <= 1,
                    "bad band promotion")
            if enabled:
                promotions.append(name)
        r = save.Reader(core, unit - 8)
        version, uid, kind = r.read("iiI")
        require(version == 28 and kind == code("UNIT_ROCK_BAND"), "bad band")
        name = save.Reader(core, unit + flags + 120).string()
        moves, = save.Reader(core, unit + 69).read("i")
        require(name and moves == 0, "unexpected closing band")
        r = save.Reader(core, unit + level_offset)
        level, sales = r.read("ii")
        r.read("i" * 9)
        require(r.count() == 6, "bad band yields")
        r.read("Ii" * 6)
        played = r.read("i" * r.count(8))
        require(len(set(played)) == len(played), "bad band history")
        district_mods = []
        for size in (36, 59, 36, 59):
            require(r.count() == size, "bad venue modifier vector")
            entries = [r.read("Ii") for _ in range(size)]
            require(len(set(k for k, _ in entries)) == size, "duplicate venue modifier")
            if size == 36:
                district_mods.append([amount for _, amount in entries])
                require(entries[31][0] == code("DISTRICT_HIPPODROME"), "wrong district order")
        bands.append(dict(uid=uid, name=name, moves=moves, level=level, sales=sales, played=played,
                          district_levels=district_mods[0], district_values=district_mods[1],
                          plot=plot, promotions=promotions))
    require({p for band in bands for p in band["played"]} == {v["plot"] for v in venues},
            "unmatched concert district")
    attach_shows(save, core, pair)
    # Additional venues in the retiring bands' host cities. These are
    # closing inventories and do not identify the plot of a performance.
    extra = pair["extra_venues"] = []
    for district, building, role, key, host, center in (
            (11750890, 11528092, "wonder", "forbidden_city", 4, 1339),
            (16395233, 16157418, "campus", "university", 6, 2560)):
        version, _, x, y, city, kind = save.Reader(core, district).read("iiiiiI")
        plot = y * pair["end"]["width"] + x
        require(version == 15 and kind == code("DISTRICT_" + role.upper())
                and core[district + 44] == 1 and pair["end"]["plots"][plot]["saved_owner"] == host
                and any((c["owner"], c["id"], c["plot"]) == (host, city, center)
                        for c in pair["city_entities"]), "bad host district")
        require(save.Reader(core, building).read("Ih") == (code("BUILDING_" + key.upper()), plot),
                "bad additional venue")
        extra.append(dict(plot=plot, city=city, owner=host, center=center, kind=role, buildings=[key]))
    require(save.Reader(core, 16157418 + 816).read("IB") == (code("BUILDING_UNIVERSITY"), 0),
            "damaged University")
    require(save.Reader(core, 16139089).read("5i") == (51, 131073, 40, 30, 6),
            "unexpected host city at 2560")
    version, loyalty, change = save.Reader(core, 16161693).read("iii")
    require(version == 14, "bad cultural identity")
    pair["identity_2560"] = dict(loyalty=loyalty, change=change)


def attach_shows(save, core, pair):
    # RockConcertData carries the host city and result but no plot. Only
    # surviving units retain a list of plots in performance order.
    bands = {band["name"]: band for band in pair["bands"]}
    sites = {site["plot"]: site for site in pair["concert_sites"]}
    results = {code("RESULT_" + result): stars for stars, result in enumerate(
        ("AGING_ROCKERS", "CREATIVE_DIFFERENCES", "OPENING_ACT", "RISING_STARS",
         "HEADLINERS", "LEGENDS_OF_ROCK"), 1)}
    shows = pair["concerts"] = []
    counts = Counter()
    retired = set()
    marker = struct.pack("<I", code("GOSSIP_ROCK_CONCERT")) * 2
    for match in re.finditer(re.escape(marker), core):
        r = save.Reader(core, match.end())
        turn, host, version, performer, city = r.read("5i")
        name = r.string()
        result, = r.read("I")
        save.require(version == 6 and performer == 0 and result in results and name not in retired,
                     "bad concert gossip")
        stars = results[result]
        plot = None
        if name in bands:
            plot = bands[name]["played"][counts[name]]
            site = sites[plot]
            save.require((host, city) == (site["owner"], site["city"]) and stars > 2,
                         "concert venue mismatch")
        if stars <= 2:
            retired.add(name)
        shows.append(dict(turn=turn, host=host, city=city, name=name, stars=stars, plot=plot))
        counts[name] += 1
    save.require(all(core.count(name.encode()) == counts[name] for name in retired),
                 "additional retiring band name outside gossip")
    save.require(len(shows) == 26 and len(retired) == 2 and
                 len(bands) + len(retired) == pair["totals"]["UnitsTrainedByType"]["UNIT_ROCK_BAND"]
                 and all(counts[name] == len(b["played"]) for name, b in bands.items()),
                 "unexpected concert totals")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reader", type=Path, required=True)
    parser.add_argument("--start", type=Path)
    parser.add_argument("--finish", type=Path, required=True)
    args = parser.parse_args()
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(args.reader.resolve() / "tools/gotm"))
    import save

    pair = json.load(sys.stdin)
    attach(save, save.game_core(args.finish)[0], pair)
    if args.start:
        from sites_228 import preserve_triggers
        start = save.game_core(args.start)[0]
        opening_volcanoes(save, start, pair)
        preserve_triggers(save, start, pair, "start")
    json.dump(pair, sys.stdout, separators=(",", ":"))
