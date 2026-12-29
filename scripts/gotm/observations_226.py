"""Inspect city names, pantheon and surviving route records in 785829."""

import argparse
from pathlib import Path
import re
import struct
import sys


def check_maya_postings(core, save, ids):
    # Each home posting consists of a city reference, the owning seat,
    # an establishment flag, turns on site and 48 promotion flags.
    for name, offset, city, table, turns, promotions in [
        ("EDUCATOR", 19080981, 3450, 19081129, 1,
         ["EDUCATOR_LIBRARIAN", "EDUCATOR_CONNOISSEUR", "EDUCATOR_RESEARCHER"]),
        ("CARDINAL", 19081386, 3115, 19081534, 0, ["CARDINAL_BISHOP"]),
        ("MERCHANT", 19081791, 2780, 19081927, 5,
         ["MERCHANT_LAND_ACQUISITION", "MERCHANT_FORESTRY_MANAGEMENT",
          "MERCHANT_TAX_COLLECTOR", "MERCHANT_RENEWABLE_ENERGY"]),
        ("DEFENDER", 19082184, 2521, 19082332, 1,
         ["REDOUBT", "DEFENSE_LOGISTICS", "EMBRASURE", "AIR_DEFENSE_INITIATIVE"]),
        ("RESOURCE_MANAGER", 19082589, 2525, 19082733, 5,
         ["RESOURCE_MANAGER_GROUNDBREAKER", "RESOURCE_MANAGER_SURPLUS_LOGISTICS",
          "RESOURCE_MANAGER_INDUSTRIALIST"]),
        ("BUILDER", 19082990, 2361, 19083125, 5,
         ["BUILDER_GUILDMASTER", "ZONING_COMMISSIONER"]),
    ]:
        key, size = struct.unpack_from("<II", core, offset)
        pos = offset + 8 + size
        seat, kind, target, owner = struct.unpack_from("<HHII", core, pos)
        save.require(key == save.type_id("GOVERNOR_THE_" + name) and
                     (seat, kind, ids[target], owner) == (6, 2, city, 6), "unexpected Maya posting")
        count, = struct.unpack_from("<I", core, table - 4)
        flags = struct.iter_unpack("<IB", core[table:table + count * 5])
        save.require(count == 48 and [k for k, v in flags if v] ==
                     [save.type_id("GOVERNOR_PROMOTION_" + p) for p in promotions],
                     "unexpected Maya governor promotions")
        sites, = struct.unpack_from("<I", core, pos + 78)
        save.require(pos + 86 + 12 * sites == table, "unexpected governor site table")
        elapsed = {cid: n for _, _, cid, n in
                   struct.iter_unpack("<HHII", core[pos + 82:table - 4])}
        save.require(elapsed.get(target, 0) == turns and core[pos + 36] == int(turns == 5),
                     "unexpected Maya establishment")
        print("Maya governor, center, titles, turns on site", name, city, len(promotions), turns)

    # The nine occupied slots agree with the active bitmap. Rebuilding a
    # slot table can preserve these flags without attaching modifiers.
    save.require(struct.unpack_from("<I", core, 18824205) == (140,), "unexpected policy count")
    active = {h for h, flag in struct.iter_unpack("<IB", core[18824209:18824909]) if flag}
    slots = list(struct.iter_unpack("<II", core[18825621:18825693]))
    save.require(len(active) == 9 and active == {h for h, _ in slots}, "unexpected active cards")
    for name, index, slot in [("CIVIL_PRESTIGE", 4, 0), ("MUSIC_CENSORSHIP", 5, 2),
                              ("LIBERALISM", 6, 4), ("RATIONALISM", 7, 4),
                              ("THIRD_ALTERNATIVE", 0, 1), ("INTEGRATED_SPACE_CELL", 2, 1)]:
        save.require(slots[index] == (save.type_id("POLICY_" + name), slot), "unexpected policy")

    def rows(key):
        pattern = struct.pack("<I", len(key)) + key.encode()
        return [struct.unpack_from("<IIB", core, m.end()) for m in re.finditer(re.escape(pattern), core)]

    # Met is 0. Match the same fifteen subject objects across all effects.
    population = {c: v for source, c, v in rows("REQUIRES_POPULATION_10") if source == 340}
    save.require(len(population) == 15 and list(population.values()).count(0) == 7,
                 "unexpected Maya population requirements")
    for key, met in [
        ("CAMPUS_HAS_HIGH_ADJACENCY", {658, 940, 2565, 3097}),
        ("CITY_HAS_HIGH_POPULATION", {795, 940}),
        ("CITY_HAS_MILITARY_ACADEMY", {658, 795, 940, 1452, 1800, 2565, 2649}),
        ("CITY_HAS_SEAPORT", set()),
    ]:
        values = {c: v for h, c, v in rows("REQUIRES_" + key) if h == 340}
        save.require(values.keys() == population.keys() and
                     {c for c, v in values.items() if v == 0} == met, "unexpected " + key)
    governors = rows("REQUIRES_CITY_HAS_GOVERNOR")
    for source in (4716, 5832):
        values = {c: v for h, c, v in governors if h == source}
        save.require(values.keys() == population.keys() and list(values.values()).count(0) == 3,
                     "unexpected Maya Audience Chamber requirements")
    for key in ["REQUIRES_CITY_HAS_2_TITLE_GOVERNOR", "REQUIRES_CITY_HAS_2_SPECIALTY_DISTRICTS"]:
        records = rows(key)
        save.require(records and all(c not in population for _, c, _ in records),
                     "unexpected Maya policy attachment")


def check_maya_labs(core, save, centers, citizens):
    # CityHexspace starts with the free center and visits clockwise rings.
    # The Power header contains whole units. Its source lists use Q8.
    coal = save.type_id("RESOURCE_COAL")
    lab = save.type_id("BUILDING_RESEARCH_LAB")
    for slot, site, index, jobs, pct_offset, pct, power, free, temporary, demand, solar in [
        (0, 2947, 12, 0, 855, 40, 18431938, 2, 4, 8, [(3201, 1)]),
        (1, 3365, 14, 3, 861, 50, 18455813, 0, 11, 11, []),
        (2, 2867, 21, 0, 849, 50, 18479319, 4, 4, 8, [(2866, 2)]),
        (4, 2614, 5, 3, 837, 25, 18526223, 0, 0, 8, []),
        (5, 2529, 18, 0, 837, 25, 18549597, 4, 0, 3, [(2363, 1), (2359, 1)]),
        (7, 2353, 12, 1, 826, 25, 18596312, 2, 0, 3, [(2772, 1)]),
    ]:
        offset = citizens[slot]
        table = struct.unpack_from("<76i", core, offset)
        save.require(table[index + 1] == jobs and table[38] == 37 and not any(table[39:]),
                     "unexpected workers or locks")
        save.require(struct.unpack_from("<Ii", core, offset - pct_offset) ==
                     (save.type_id("YIELD_SCIENCE"), pct), "unexpected Maya Science percent")
        save.require(struct.pack("<Ih", lab, site) in core[offset:offset + 19000], "missing Lab")
        save.require(struct.unpack_from("<3i", core, power + 12) == (free, temporary, demand),
                     "unexpected Maya power")
        r = save.Reader(core, power + 32)
        sources = [r.read("6i") for _ in range(r.count())]
        save.require(sources == [(10, n * 512, 1, n, p % 84, p // 84) for p, n in solar],
                     "unexpected Solar Farm sources")
        deliveries = [r.read("5I") for _ in range(r.count())]
        host = 131073 if slot == 1 else 196610
        save.require([d for d in deliveries if d[1]] ==
                     ([(10, temporary * 256, coal, 131078, host)] if temporary else []),
                     "unexpected coal delivery")
        loads = [r.read("4I") for _ in range(r.count())]
        save.require((10, 768, lab, 0xffffffff) in loads and
                     sum(d[1] for d in loads) == demand * 256, "unexpected building loads")
        generated = [r.read("8I") for _ in range(r.count())]
        expected = {1: [(11, 3, 131073, 3702)], 2: [(4, 1, 196610, 2864), (4, 1, 65536, 2864)]}
        save.require([d for d in generated if d[1]] ==
                     [(10, n * 256, coal, fuel * 256, 131078, target, q % 84, q // 84)
                      for n, fuel, target, q in expected.get(slot, [])], "unexpected generation")
        print("Maya center, Observatory, specialists, Science %, free, temporary, demand",
              centers[slot], site, jobs, pct, free, temporary, demand)


def check_maya_growth(core, save):
    # Slot order of the Maya city centers. Slot 10 has a recycled ID.
    centers = [3115, 3450, 2780, 2944, 2615, 2361, 2525, 2521, 2186, 2450,
               2021, 1849, 2870, 3455, 3207]
    citizens = [18410473, 18434316, 18457883, 18481486, 18504825, 18528213,
                18551579, 18574987, 18598270, 18621756, 18644925, 18668071,
                18691204, 18714388, 18737539]
    ids = {((i + 1 + (i >= 10)) << 16) + i: q for i, q in enumerate(centers)}
    for i, ((city, q), offset) in enumerate(zip(ids.items(), citizens, strict=True)):
        district = struct.pack("<4I", q % 84, q // 84, city, save.type_id("DISTRICT_CITY_CENTER"))
        save.require(core.count(district) == 1, "missing Maya center")
        jobs = struct.unpack_from("<38i", core, offset)
        save.require(jobs[:2] == (37, 1), "unexpected Maya citizens")
        pop = sum(jobs[2:])
        g = struct.unpack_from("<11iB22i", core, offset + 5467)
        save.require(g[0] == 23 and g[29:31] == (1, 1), "unexpected Maya Growth flags")
        save.require(g[5] == [3, 5, 2, 0, 2, 0, 0, 4, 5, 2, 0, 0, 0, 0, 0][i]
                     and g[19] == [6, 4, 2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0][i],
                     "unexpected Maya improvement bonus")
        save.require((g[7], g[25]) == ((4, 2) if i in (2, 5, 6) else (0, 0))
                     and g[9] == -int(pop >= 10), "unexpected governor or policy")
        print("Maya center, population, farm housing, improvement amenities", q, pop, g[5], g[19])

    # BuildingYieldModifier rows are independent of the requirement records.
    # All five Campus building types receive the percentage, even those
    # unavailable to Maya. No Scientific envoy grant appears after it.
    science = save.type_id("YIELD_SCIENCE")
    types = [save.type_id("BUILDING_" + k) for k in
             ["LIBRARY", "UNIVERSITY", "MADRASA", "RESEARCH_LAB", "NAVIGATION_SCHOOL"]]
    for center, table, bonus in [(3115, 18430356, 50), (3450, 18454195, 50),
                                 (2780, 18477745, 100), (2361, 18548075, 50),
                                 (2521, 18594866, 50)]:
        def block(pos):
            n, = struct.unpack_from("<I", core, pos - 4)
            end = pos + 12 * n
            return list(struct.iter_unpack("<IIi", core[pos:end])), end + 4

        modifiers, pos = block(table)
        regular, pos = block(pos)
        envoys, _ = block(pos)
        save.require(modifiers == [(k, science, bonus) for k in types]
                     and not any(y == science for _, y, _ in regular + envoys),
                     "unexpected Maya Rationalism modifiers")
        for key in ["MILITARY_ACADEMY", "RESEARCH_LAB", "COAL_POWER_PLANT",
                    "FOSSIL_FUEL_POWER_PLANT", "POWER_PLANT"]:
            for y, n in [("CULTURE", 2), ("GOLD", 4)]:
                save.require((save.type_id("BUILDING_" + key), save.type_id("YIELD_" + y), n)
                             in regular, "unexpected Third Alternative grants")
        print("Maya center, Campus Science percent", center, bonus)
    save.require(core.count(struct.pack("<II", types[0], science), 18400000, 18760000) == 5,
                 "unexpected other Maya Library effects")
    from maya_226 import check_inner
    check_inner(core, save, citizens)
    check_maya_postings(core, save, ids)
    check_maya_labs(core, save, centers, citizens)
    for key, location in [("TEMPLE_ARTEMIS", 3367), ("GOV_TALL", 3701), ("ARENA", 2612),
                          ("PALACE", 3115), ("POTALA_PALACE", 2860)]:
        save.require(struct.pack("<Ih", save.type_id("BUILDING_" + key), location) in core,
                     "missing Maya building")
    # Resources stores owned quantities after exports.
    for offset, name, stock in [
        (18829972, "COCOA", (13, 0, 0)), (18829992, "COFFEE", (8, 0, 1)),
        (18830032, "DIAMONDS", (0, 1, 0)), (18830052, "DYES", (0, 1, 0)),
        (18830312, "SUGAR", (0, 1, 0)), (18830372, "TRUFFLES", (8, 0, 1)),
        (18830412, "WINE", (2, 0, 0)), (18830492, "TOYS", (1, 0, 0)),
        (18830812, "HONEY", (0, 1, 0)),
    ]:
        save.require(struct.unpack_from("<IIiii", core, offset) ==
                     (save.type_id("RESOURCE_" + name), 3, *stock), "unexpected Maya balance")
    r = save.Reader(core, 18831268)
    save.require(r.count() == 36, "unexpected Maya luxury count")
    for name, slots in [
        ("COCOA", [1, 4, 8, 9]), ("COFFEE", [1, 4, 8, 9]), ("DIAMONDS", [1, 4, 7, 8]),
        ("DYES", [1, 4, 7, 9]), ("SUGAR", [3, 1, 4, 7]), ("TRUFFLES", [3, 9, 8, 5]),
        ("WINE", [3, 9, 8, 5]), ("TOYS", [1, 4, 7, 2]), ("HONEY", [6, 11, 13, 1]),
    ]:
        rows = [r.read("II") for _ in slots]
        save.require([(ids[c], h) for c, h in rows] ==
                     [(centers[i], save.type_id("RESOURCE_" + name)) for i in slots],
                     "unexpected Maya luxury allocation")


def check_units(core, save):
    # A counted array of unit hashes and one-byte values. The order is
    # specific to the loaded DLC. Keep gaps for units outside the simulator.
    prefix = struct.pack("<II", 144, save.type_id("UNIT_SETTLER"))
    arrays = []
    for match in re.finditer(re.escape(prefix), core):
        start = match.start() + 4
        if struct.unpack_from("<I", core, start + 5)[0] == save.type_id("UNIT_BUILDER"):
            arrays.append(tuple(h for h, _ in struct.iter_unpack("<IB", core[start:start + 720])))
    save.require(arrays and len(set(arrays)) == 1 and len(set(arrays[0])) == 144,
                 "unexpected unit collection")
    roster = (Path(__file__).resolve().parents[2] / "crates/c6-rules/src/units.rs").read_text()
    units = re.findall(r'unit!\((\d+), "([a-z_0-9]+)"', roster)
    missing = {135: "COMANDANTE_GENERAL",
               136: "COLOMBIAN_LLANERO", 137: "BYZANTINE_DROMON", 138: "BYZANTINE_TAGMA",
               141: "ETHIOPIAN_OROMO_CAVALRY"}
    save.require(set(range(144)) - {int(i) for i, _ in units} == set(missing),
                 "review modeled unit coverage")
    for index, key in missing.items():
        save.require(arrays[0][index] == save.type_id("UNIT_" + key), f"unexpected gap at {index}")
    for index, key in units:
        save.require(arrays[0][int(index)] == save.type_id("UNIT_" + key.upper()),
                     f"unexpected unit index {index} for {key}")
    print("Verified", len(units), "of 144 unit indices in", len(arrays), "arrays")


def check_technologies(core, save):
    prefix = struct.pack("<II", 77, save.type_id("TECH_POTTERY"))
    start = core.index(prefix) + 4
    hashes = [h for h, _ in struct.iter_unpack("<IB", core[start:start + 77 * 5])]
    save.require(len(set(hashes)) == 77, "unexpected technology vector")
    for i, key in [(17, "CONSTRUCTION"), (19, "MILITARY_TACTICS"),
                   (27, "MASS_PRODUCTION"), (42, "RIFLING"),
                   (18, "ENGINEERING"), (67, "BUTTRESS"), (26, "CARTOGRAPHY"),
                   (36, "SCIENTIFIC_THEORY"), (44, "REPLACEABLE_PARTS"),
                   (43, "FLIGHT"), (51, "ROCKETRY"), (59, "SATELLITES"), (68, "REFINING")]:
        save.require(hashes[i] == save.type_id("TECH_" + key), f"unexpected index for {key}")


def check_beliefs(core, save):
    # Each row carries two copies of its belief hash in a 25-byte record.
    source = Path(__file__).resolve().parents[2] / "crates/c6-rules/src/defs/ruleset.rs"
    table = source.read_text().split("const KEYS: [&str; 59] = [", 1)[1].split("];", 1)[0]
    keys = re.findall(r'"([a-z_]+)"', table)
    hashes = [save.type_id("BELIEF_" + key.upper()) for key in keys]
    save.require(len(set(hashes)) == 59, "unexpected belief list")
    prefix = struct.pack("<II", len(keys), hashes[0])
    arrays = list(re.finditer(re.escape(prefix), core))
    save.require(arrays, "missing belief tables")
    for match in arrays:
        for i, h in enumerate(hashes):
            start = match.start() + 4 + 25 * i
            save.require(struct.unpack_from("<I8xI", core, start) == (h, h),
                         f"unexpected belief at index {i}")
    print("Verified 59 belief indices in", len(arrays), "tables")


def check_structures(core, save):
    # The counted eight-byte entries carry a hash and a value per definition.
    for size, first, expected in [
        (138, "BUILDING_MONUMENT", {13: "BUILDING_STAVE_CHURCH",
                                    33: "BUILDING_POWER_PLANT", 50: "BUILDING_PYRAMIDS",
                                    58: "BUILDING_TERRACOTTA_ARMY", 115: "BUILDING_COAL_POWER_PLANT",
                                    116: "BUILDING_FOSSIL_FUEL_POWER_PLANT",
                                    121: "BUILDING_GREAT_BATH", 124: "BUILDING_UNIVERSITY_SANKORE",
                                    126: "BUILDING_PANAMA_CANAL",
                                    134: "BUILDING_PALGUM"}),
        (50, "FEATURE_FLOODPLAINS", {13: "FEATURE_PANTANAL", 22: "FEATURE_ULURU",
                                      23: "FEATURE_DELICATE_ARCH", 24: "FEATURE_EYE_OF_THE_SAHARA",
                                      25: "FEATURE_LAKE_RETBA"}),
        (59, "IMPROVEMENT_BARBARIAN_CAMP", {22: "IMPROVEMENT_SPHINX"}),
        (36, "DISTRICT_CITY_CENTER", {22: "DISTRICT_SEOWON", 26: "DISTRICT_CANAL", 34: "DISTRICT_PRESERVE"}),
    ]:
        prefix = struct.pack("<II", size, save.type_id(first))
        for match in re.finditer(re.escape(prefix), core):
            start = match.start() + 4
            hashes = struct.unpack_from(f"<{size * 2}I", core, start)[::2]
            if len(set(hashes)) == size:
                for index, key in expected.items():
                    save.require(hashes[index] == save.type_id(key), f"unexpected index for {key}")
                break
        else:
            save.require(False, f"missing collection starting with {first}")


def check_tourism(core, save):
    # Major Culture component. The counted location table follows the
    # tourism, dominance, timer and visitor arrays, each with 64 entries.
    for offset, expected in [(4261677, {2875: 216, 2707: 196, 3060: 102, 2971: 117,
                                        2888: 337, 2973: 378,
                                        2797: 27, 2630: 18, 2633: 27, 2635: 18,
                                        2556: 27, 2637: 9, 2387: 349,
                                        2303: 1196, 2302: 126, 2470: 2096}),
                             (7440442, {1772: 182, 1941: 60, 1860: 40, 1194: 226, 1440: 226, 680: 90,
                                        1856: 0, 1940: 0, 2111: 0})]:
        for delta in (0, 260, 328, 628):
            save.require(struct.unpack_from("<I", core, offset + delta) == (64,),
                         "unexpected culture table")
        r = save.Reader(core, offset + 896)
        locations = {}
        for _ in range(r.count(200)):
            plot, lifetime, groups = r.read("iii")
            save.require(plot not in locations and groups in (0, 1), "invalid location")
            if groups:
                source, visitors = r.read("ii")
                save.require(source == -1 and visitors > 0, "invalid visitor count")
            locations[plot] = lifetime
        save.require(expected.items() <= locations.items(), "unexpected lifetime tourism")
        print("Lifetime tourism", expected)

    # Read all eight Culture components to check the competing domestic
    # counts separately from Mali's visitors from those civilizations.
    for owner, (offset, lifetime, domestic) in enumerate([
        (4261677, 17951421, 597), (7440442, 10522368, 305), (10108576, 4872665, 116),
        (11976167, 7039799, 208), (14222306, 4367994, 94), (16215733, 9175883, 288),
        (18826860, 11842319, 387), (21755164, 6063457, 164),
    ]):
        r = save.Reader(core, offset)
        influence = r.read("i" * r.count())
        flags = r.read("B" * r.count())
        estimates = r.read("i" * r.count())
        r.read("6i")
        culture, current, _, last = r.read("4i")
        visitors = r.read("i" * r.count())
        save.require(all(len(v) == 64 for v in (influence, flags, estimates, visitors))
                     and (culture, current) == (lifetime, domestic)
                     and not influence[owner] and not visitors[owner], "major culture rows")
        if owner == 0:
            save.require(influence[:8] == (0, 39088305, 22331440, 20482366, 22147696,
                                            20381298, 20208560, 20249636)
                         and visitors[:8] == (0, 95, 54, 50, 54, 49, 49, 49)
                         and last == sum(visitors) == 400 and flags[:8] == (0,) + (1,) * 7
                         and estimates[:8] == (-1,) + (0,) * 7, "Mali dominance")
            print("Mali visitors, dominance and estimates", visitors[:8], flags[:8], estimates[:8])


def check_borsippa(core, save):
    import fertility

    # Citizens v2 has two counted 37-plot vectors. Index zero is free.
    r = save.Reader(core, 7171706)
    save.require(r.read("ii") == (2, 37), "unexpected citizen table")
    jobs = [(index, n) for index, n in enumerate(r.read("37i")) if n]
    save.require(jobs == [(0, 1), (1, 1), (3, 2), (8, 1), (15, 1),
                          (16, 1), (19, 1), (20, 1), (31, 1)], "unexpected workers")
    save.require(r.count() == 37 and not any(r.read("37i")), "unexpected locks")
    for _ in range(2):
        save.require(r.count() == 6 and not any(r.read("IB" * 6)[1::2]), "unexpected focus")
    save.require(r.read("ii") == (0, 9), "unexpected population")
    growth = struct.unpack_from("<11iB22i", core, 7177177)
    save.require(growth[0] == 23 and growth[19] == 2, "unexpected improvement amenities")
    extra = fertility.read(save, core, range(84 * 54))
    save.require({q: extra[q] for q in (1858, 1942, 1774)} ==
                 {1858: [2, 0, 0, 0, 0, 0], 1942: [1, 0, 0, 0, 0, 0],
                  1774: [1, 0, 0, 0, 0, 0]}, "unexpected flood yields")
    # Buildings. Only the operating buildings use these changes.
    r = save.Reader(core, 7190740 + 138 * 6)
    save.require(r.count() == 0, "unexpected building percentage")
    ordinary = set(r.read("IIi") for _ in range(r.count()))
    envoys = set(r.read("IIi") for _ in range(r.count()))
    academy = save.type_id("BUILDING_MILITARY_ACADEMY")
    gold = save.type_id("YIELD_GOLD")
    save.require({(academy, gold, 4), (academy, save.type_id("YIELD_CULTURE"), 2)}
                 <= ordinary, "unexpected Academy yields")
    for key, n in (("MARKET", 4), ("BANK", 8), ("STOCK_EXCHANGE", 6)):
        save.require((save.type_id("BUILDING_" + key), gold, n) in envoys, "unexpected trade grants")
    print("Borsippa workers", jobs, "improvement amenities", growth[19])


def check_rail(core, save):
    # Plot vector v6. The route and route era are bytes immediately
    # before appeal. Bit 1 marks pillaged track. A tunnel also lays rail.
    cursor = core.index(struct.pack("<II", 6, 84 * 54)) + 8
    rail = []
    tunnels = []
    for plot in range(84 * 54):
        flags, count = struct.unpack_from("<HxI", core, cursor + 48)
        if plot in (1772, 1773):
            save.require(core[cursor + 38] == 3 and not flags & 2,
                         "expected intact Modern roads at Panama")
        if core[cursor + 38] == 4:
            improvement, = struct.unpack_from("<I", core, cursor + 33)
            save.require(not flags & 2, "unexpected rail damage")
            if improvement == save.type_id("IMPROVEMENT_MOUNTAIN_TUNNEL"):
                tunnels.append(plot)
            else:
                rail.append(plot)
        cursor += 55
        if count:
            cursor += 20 * count
            extra, = struct.unpack_from("<I", core, cursor)
            cursor += 4 + extra * 20
        if flags & 0x4000:
            cursor += 17
    save.require(struct.unpack_from("<III", core, cursor) == (1, 84, 54),
                 "unexpected plot vector boundary")
    save.require(rail == [1193, 1276, 1358, 1359, 1360] and len(tunnels) == 11
                 and 2035 in tunnels, "unexpected surviving railroad")
    print("Rail plots", rail, "tunnels", tunnels)


def check_survivors(core, save, shows):
    # Match each surviving veteran string outside the gossip ledger. The
    # Experience v7 table ends at the length of the name. RockBand v10
    # has two bytes followed by level, sales, modifiers and a plot list.
    survivors = [
        (4496905, "Political Hippos", ["SPACE_ROCK", "REGGAE_ROCK", "SURF_ROCK"],
         (1779, 1359, 1191, 1192, 1027), (1, 1)),
        (4456201, "Stolen Penguin", ["MUSIC_FESTIVAL"], (1779, 1696, 1528), (0, 0)),
        (4549267, "Political Jacket", ["GOES_TO"], (1779,), (0, 0)),
        (7481559, "PREFIX_POLITICAL", ["ARENA_ROCK", "GLAM_ROCK", "ROADIES"],
         (2204, 2539, 2545, 2549, 2470, 3143, 3060, 2976, 2979, 3142), (0, 1)),
        (7534638, "PREFIX_MEGA", ["RELIGIOUS_ROCK"], (2204,), (0, 0)),
        (19048803, "PREFIX_MENACING", ["POP"], (2539, 2791), (0, 0)),
    ]
    remaining = {s[4] for s in shows}
    for s in shows:
        save.require(s[4] in remaining, "show after retirement")
        if s[-1] <= 2:
            remaining.remove(s[4])
    for pos, key, promotions, plots, flags in survivors:
        length, = struct.unpack_from("<I", core, pos - 4)
        name = core[pos:pos + length].decode()
        save.require(key in name and name in remaining, "unexpected surviving band")
        remaining.remove(name)
        tour = [s for s in shows if s[4] == name]
        table = pos - 4 - 145 * 5
        earned = {h for h, active in struct.iter_unpack("<IB", core[table:pos - 4]) if active}
        save.require(struct.unpack_from("<I", core, table - 4) == (145,) and
                     earned == {save.type_id("PROMOTION_" + k) for k in promotions},
                     "unexpected band promotions")
        xp, level = struct.unpack_from("<ii", core, table - 24)
        save.require((xp, level) == ((90, 4) if len(earned) == 3 else (15, 2)),
                     "unexpected band experience")
        start = pos + length + 187
        version, full, capped, rank, sales = struct.unpack_from("<IBBii", core, start - 102)
        save.require((version, full, capped) == (10, *flags) and
                     rank == min(4, 1 + sum(s[-1] >= 5 for s in tour)) and
                     sales == sum(50 * (s[-1] - 2) for s in tour), "unexpected band progression")
        save.require(struct.unpack_from(f"<{len(plots)+1}I", core, start) == (len(tour), *plots),
                     "unexpected concert sites")
        # Scalar effects and the yield vector precede the played plots.
        scalar = struct.unpack_from("<9i", core, start - 88)
        festival = int("MUSIC_FESTIVAL" in promotions)
        nearby = int("GOES_TO" in promotions)
        save.require(scalar == (0, festival, festival * 1000, festival, festival * 1000,
                                10 * nearby, -50 * nearby, int("RELIGIOUS_ROCK" in promotions), 0),
                     "unexpected post-concert effect")
        yields = dict(struct.iter_unpack("<Ii", core[start - 48:start]))
        save.require(yields.get(save.type_id("YIELD_GOLD")) == (-75 if "POP" in promotions else 0),
                     "unexpected concert gold modifier")
        # Four dense vectors follow the sites, in district / improvement
        # order for effective level and then additional tourism.
        r = save.Reader(core, start + 4 * (1 + len(plots)))
        for size, domain, effect in [(36, "DISTRICT", "rank"), (59, "IMPROVEMENT", "rank"),
                                     (36, "DISTRICT", "award"), (59, "IMPROVEMENT", "award")]:
            save.require(r.count() == size, "unexpected venue table")
            values = dict(r.read("Ii") for _ in range(size))
            expected = {}
            if "SPACE_ROCK" in promotions:
                venues = (["CAMPUS", "SEOWON", "SPACEPORT", "HARBOR", "ROYAL_NAVY_DOCKYARD",
                           "COTHON", "OBSERVATORY"] if size == 36 else ["BEACH_RESORT"])
                expected = dict.fromkeys(venues, 1 if effect == "rank" else 500)
                if size == 36 and effect == "rank":
                    expected.update(dict.fromkeys(["WATER_ENTERTAINMENT_COMPLEX",
                                                   "WATER_STREET_CARNIVAL"], 2))
            if "ARENA_ROCK" in promotions and size == 36 and effect == "rank":
                expected = dict.fromkeys(["THEATER", "ACROPOLIS", "ENTERTAINMENT_COMPLEX",
                                          "STREET_CARNIVAL", "HIPPODROME"], 2)
            actual = {h: value for h, value in values.items() if value}
            save.require(actual == {save.type_id(domain + "_" + k): v for k, v in expected.items()},
                         f"unexpected {domain} {effect} effects for {key}: {actual}")
        for plot, show in zip(plots, tour):
            kind = ("WONDER" if plot in (1779, 1528, 2539, 3143, 3060, 2976) else
                    "CAMPUS" if plot in (1359, 1192) else
                    "SPACEPORT" if plot in (1191, 1027) else "THEATER")
            district = struct.pack("<IIII", plot % 84, plot // 84, show[3],
                                   save.type_id("DISTRICT_" + kind))
            save.require(core.count(district) == 1, "unexpected concert district")
        print(key, xp, level, rank, sales, flags, plots)
    save.require(not remaining, "unaccounted surviving band")
    # Seat 6 has six potential Space Rock venues and a seventh
    # Observatory still being built. None hosted a recorded show.
    for plot, city in [(3365, 131073), (2529, 393221), (2614, 327684), (2867, 196610),
                       (2947, 65536), (2353, 524295), (2536, 655369)]:
        district = struct.pack("<IIII", plot % 84, plot // 84, city,
                               save.type_id("DISTRICT_OBSERVATORY"))
        pos = core.index(district)
        save.require(core.count(district) == 1 and core[pos + 36] == int(plot != 2536)
                     and core[pos + 422] == 0, "unexpected Observatory state")
        for kind in ("LIBRARY", "UNIVERSITY", "RESEARCH_LAB"):
            entry = struct.pack("<Ih", save.type_id("BUILDING_" + kind), plot)
            save.require((entry in core) == (plot != 2536), "unexpected Observatory building")
    # Adjacent district rows. The Wonder is internal and the unfinished
    # Spaceport does not contribute to the usual pair-of-districts row.
    for plot, city, kind in [
        (3115, 65536, "CITY_CENTER"), (3450, 131073, "CITY_CENTER"),
        (2780, 196610, "CITY_CENTER"), (2615, 327684, "CITY_CENTER"),
        (2361, 393221, "CITY_CENTER"), (2521, 524295, "CITY_CENTER"),
        (2450, 655369, "CITY_CENTER"), (3448, 131073, "ENCAMPMENT"),
        (2528, 393221, "WONDER"), (2444, 393221, "THEATER"),
        (2612, 196610, "ENTERTAINMENT_COMPLEX"), (2698, 196610, "SPACEPORT"),
        (2863, 196610, "ENCAMPMENT"), (2864, 196610, "INDUSTRIAL_ZONE"),
        (2437, 524295, "ENTERTAINMENT_COMPLEX"), (2535, 655369, "DIPLOMATIC_QUARTER"),
        (2451, 655369, "THEATER"),
    ]:
        district = struct.pack("<IIII", plot % 84, plot // 84, city,
                               save.type_id("DISTRICT_" + kind))
        pos = core.index(district)
        save.require(core.count(district) == 1 and core[pos + 36] == int(plot != 2698)
                     and core[pos + 422] == 0, "unexpected Maya district neighbor")
    # Whole empire totals include ordinary tourism as well as concerts.
    for offset in (4261677, 7440442):
        values = struct.unpack_from("<8I", core, offset + 4)
        visits = struct.unpack_from("<8I", core, offset + 632)
        save.require(tuple(v // (256 * 200 * 8) for v in values) == visits,
                     "unexpected visitors by source")
        print("Cumulative tourism Q8", values, "visitors", visits)


def check_concerts(core, save):
    from collections import Counter

    # XP2 Gossip occurrences repeat the type hash before the turn, host,
    # and v6 payload. A band name is a counted string, including on retirement.
    tag = struct.pack("<I", save.type_id("GOSSIP_ROCK_CONCERT"))
    keys = ("LEGENDS_OF_ROCK", "HEADLINERS", "RISING_STARS", "OPENING_ACT",
            "CREATIVE_DIFFERENCES", "AGING_ROCKERS")
    stars = {save.type_id("RESULT_" + key): 6 - n for n, key in enumerate(keys)}
    shows = []
    for match in re.finditer(re.escape(tag * 2), core):
        start = match.end()
        turn, host, version, owner, city, size = struct.unpack_from("<6I", core, start)
        name = core[start + 24:start + 24 + size].decode()
        result, = struct.unpack_from("<I", core, start + 24 + size)
        save.require(version == 6 and name and result in stars, "unexpected concert payload")
        shows.append((turn, host, owner, city, name, stars[result]))
    save.require(Counter((s[1], s[2]) for s in shows) == {(1, 0): 26, (0, 1): 16, (0, 6): 16}
                 and Counter(s[-1] for s in shows) == dict(enumerate([4, 9, 23, 12, 6, 4], 1)),
                 "unexpected host, band owner or concert results")
    save.require([(s[3], s[4], s[5]) for s in shows if s[:3] == (222, 1, 0)]
                 == [(65536, "Middle Beats", 2), (393221, "Petit Books", 2)],
                 "unexpected T222 concert order")
    petit = [(s[0], s[3], s[-1]) for s in shows if s[4] == "Petit Books"]
    save.require(petit == [(215, 262147, 4), (216, 262147, 3), (217, 65536, 3),
                           (219, 131073, 5), (221, 131073, 4), (222, 393221, 2)],
                 "unexpected Petit Books tour")
    arctic = [(s[0], s[-1]) for s in shows if s[4] == "Arctic Buffalo"]
    save.require(arctic == [(t, 3) for t in (225, 226, 227, 228, 230, 231)]
                 + [(232, 4), (233, 3), (234, 2)]
                 and [(s[0], s[4]) for s in shows if s[1:4] == (1, 0, 393221)]
                 == [(222, "Petit Books"), (231, "Arctic Buffalo")], "unexpected Borsippa tour")
    first = {}
    for turn, host, owner, city, _, result in shows:
        first.setdefault(owner, (turn, host, city, result))
    save.require(first == {0: (215, 1, 262147, 4), 1: (219, 0, 983054, 4),
                           6: (221, 0, 589832, 5)}, "unexpected first concert gossip")
    check_survivors(core, save, shows)
    # The final occurrence array is followed by counted TurnVisibility v3
    # entries and an empty pending list. A visibility change replaces the
    # current source for that pair but does not remove the earlier entry.
    header = struct.pack("<5I", 288, 3, 15, 7, 6)
    save.require(core.count(header) == 1, "missing visibility array")
    start = core.index(header) + 4
    end = start + 288 * 28
    rows = list(struct.iter_unpack("<7I", core[start:end]))
    save.require(all(v == 3 for v, *_ in rows) and core[end:end+4] == bytes(4),
                 "unexpected turn visibility or queued gossip")
    access = [(t, viewer, level, source, citizen)
              for _, t, viewer, host, level, source, citizen in rows
              if viewer in (0, 5, 6) and host == 1 and t >= 129]
    save.require(access == [(129, 6, 1, save.type_id("SOURCE_TECH"), 20),
                            (134, 0, 1, save.type_id("SOURCE_DELEGATE"), 5),
                            (139, 0, 2, save.type_id("SOURCE_DELEGATE"), 4),
                            (160, 0, 3, save.type_id("SOURCE_DELEGATE"), 3),
                            (201, 0, 2, save.type_id("SOURCE_DELEGATE"), 16),
                            (203, 0, 3, save.type_id("SOURCE_DELEGATE"), 35),
                            (229, 5, 2, save.type_id("SOURCE_GREAT_PERSON_JOURNALISM"), 10),
                            (230, 5, 3, save.type_id("SOURCE_GREAT_PERSON_JOURNALISM"), 31)],
                 "unexpected visibility into Babylon")
    print("Concerts", len(shows), "Petit Books", petit, "visibility changes", len(rows))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reader", type=Path, required=True)
    parser.add_argument("--start", type=Path, help="Check the opening unit order as well")
    parser.add_argument("--finish", type=Path, required=True)
    parser.add_argument("--data", type=Path, help="Installed DLC/expansion2/data for historic moments")
    args = parser.parse_args()
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(args.reader / "tools/gotm"))
    import save

    core, seat = save.game_core(args.finish)
    from mali_226 import check_mali
    check_mali(core, save)
    check_maya_growth(core, save)
    save.require(seat["leader"] == "LEADER_MANSA_MUSA", "expected Mali")
    # Length-prefixed configuration values have a 1 marker before the string.
    # Ignore pool enumerations and localization keys elsewhere in the header.
    for path in filter(None, [args.start, args.finish]):
        values = re.findall(rb"\x01\x00\x00\x00((?:CIVILIZATION|LEADER)_[A-Z_]+)\x00",
                            path.read_bytes())
        for civ, leader in [(b"CIVILIZATION_BABYLON", b"LEADER_HAMMURABI"),
                            (b"CIVILIZATION_MAYA", b"LEADER_LADY_SIX_SKY"),
                            (b"CIVILIZATION_EGYPT", b"LEADER_RAMSES"),
                            (b"CIVILIZATION_NORWAY", b"LEADER_HARALD_ALT"),
                            (b"CIVILIZATION_KOREA", b"LEADER_SEJONG"),
                            (b"CIVILIZATION_NUBIA", b"LEADER_AMANITORE")]:
            save.require(civ in values and leader in values, f"missing participant {leader}")
    if args.start:
        start_core = save.game_core(args.start)[0]
        check_units(start_core, save)
        check_beliefs(start_core, save)
        check_technologies(start_core, save)
    check_technologies(core, save)
    check_units(core, save)
    check_structures(core, save)
    check_rail(core, save)
    check_tourism(core, save)
    check_borsippa(core, save)
    check_concerts(core, save)
    check_beliefs(core, save)
    save.require(struct.unpack_from("<IiiiiIIIIII", core, 3784048) ==
                 (save.type_id("RELIGION_ORTHODOXY"), 4, 25, 53, 8, 0, 4,
                  save.type_id("BELIEF_CHORAL_MUSIC"), save.type_id("BELIEF_MEETING_HOUSE"),
                  save.type_id("BELIEF_TITHE"), save.type_id("BELIEF_JUST_WAR")),
                 "unexpected Norway religion")
    save.require(struct.unpack_from("<II", core, 29628675) == (63, 9)
                 and core.startswith(b"LOC_CITY_NAME_JERUSALEM", 29594095),
                 "unexpected Jerusalem center")
    # District::Instance v15, ending at the final activation only.
    for plot, district, city, last in [(1985, "SEOWON", 131073, -100),
                                       (2154, "CITY_CENTER", 131073, 70),
                                       (1774, "COMMERCIAL_HUB", 393221, -100),
                                       (1859, "DAM", 393221, -100),
                                       (2027, "ENCAMPMENT", 393221, -100),
                                       (680, "WATER_ENTERTAINMENT_COMPLEX", 458758, -100),
                                       (1771, "WATER_ENTERTAINMENT_COMPLEX", 393221, -100),
                                       (1857, "AQUEDUCT", 393221, -100),
                                       (1772, "WONDER", 393221, -100),
                                       (1773, "CANAL", 393221, -100)]:
        key = struct.pack("<IIII", plot % 84, plot // 84, city, save.type_id("DISTRICT_" + district))
        pos = core.index(key)
        save.require(core.count(key) == 1 and struct.unpack_from("<I", core, pos - 8)[0] == 15
                     and struct.unpack_from("<iii", core, pos + 16) == (0, 0, last)
                     and core[pos + 36] == 1 and core[pos + 422] == 0, "unexpected district state")
        print(plot, district, "last hit", last, "intact at submission")
    # City building plot arrays use six bytes per entry. The wonder
    # moment itself points to the city center.
    for start, buildings in [(7117795, [(16, "UNIVERSITY", 1192)]),
                           (7070376, [(16, "UNIVERSITY", 1359), (69, "OXFORD_UNIVERSITY", 1443)]),
                           (7211757, [(99, "FERRIS_WHEEL", 680)]),
                           (7094098, [(25, "FACTORY", 1607)]),
                           (7141368, [(55, "COLOSSEUM", 1779)]),
                           (7188382, [(126, "PANAMA_CANAL", 1772), (10, "MARKET", 1774),
                                      (21, "BANK", 1774), (27, "STOCK_EXCHANGE", 1774),
                                      (28, "MILITARY_ACADEMY", 2027)]),
                           (13989134, [(48, "STONEHENGE", 897), (13, "STAVE_CHURCH", 1064),
                                      (41, "MEETING_HOUSE", 1064)]),
                           (14012584, [(13, "STAVE_CHURCH", 899), (41, "MEETING_HOUSE", 899)]),
                           (14035881, [(13, "STAVE_CHURCH", 641), (41, "MEETING_HOUSE", 641)]),
                           (14059117, [(13, "STAVE_CHURCH", 1241), (40, "GURDWARA", 1241)]),
                           (11690652, [(121, "GREAT_BATH", 3831), (58, "TERRACOTTA_ARMY", 3914)]),
                           (11736857, [(50, "PYRAMIDS", 3491), (124, "UNIVERSITY_SANKORE", 3492)])]:
        save.require(struct.unpack_from("<II", core, start - 4) ==
                     (138, save.type_id("BUILDING_MONUMENT")), "unexpected building locations")
        for index, kind, plot in buildings:
            save.require(struct.unpack_from("<Ih", core, start + index * 6) ==
                         (save.type_id("BUILDING_" + kind), plot), "unexpected wonder site")
            print(kind, plot)
    if args.data:
        import moments
        ledger = moments.timeline(core, save, args.data)
        from mali_226 import check_excavations
        check_excavations(core, save, ledger)
        early = [(m["serial"], m["turn"], m["kind"], m["extra"][-1][1], m["score"])
                 for m in ledger if m["seat"] == 1 and m["turn"] <= 78
                 and m["kind"].startswith(("MOMENT_BUILDING_CONSTRUCTED", "MOMENT_TECH_RESEARCHED"))]
        save.require(early == [
            (99, 26, "MOMENT_BUILDING_CONSTRUCTED_FIRST_UNIQUE", 134, 4),
            (100, 26, "MOMENT_TECH_RESEARCHED_IN_ERA_FIRST", 17, 1),
            (254, 45, "MOMENT_TECH_RESEARCHED_IN_ERA_FIRST_IN_WORLD", 27, 2),
            (302, 50, "MOMENT_TECH_RESEARCHED_IN_ERA_FIRST_IN_WORLD", 19, 2),
            (564, 78, "MOMENT_TECH_RESEARCHED_IN_ERA_FIRST_IN_WORLD", 42, 2),
        ], "unexpected early Babylon technology history")
        construction = [(m["serial"], m["turn"], m["kind"], m["x"], m["y"],
                         [v for _, v in m["extra"]], m["score"]) for m in ledger
                        if m["seat"] == 1 and m["serial"] in (1076, 1077, 1531, 1886, 1887, 1889)]
        save.require(construction == [
            (1076, 129, "MOMENT_TECH_RESEARCHED_IN_ERA_FIRST_IN_WORLD", -9999, -9999,
             [440626330, 68], 2),
            (1077, 129, "MOMENT_BUILDING_CONSTRUCTED_GAME_ERA_WONDER", 14, 16, [69], 4),
            (1531, 181, "MOMENT_ROUTE_CREATED_RAILROAD_CONNECTS_TWO_CITIES_FIRST_IN_WORLD",
             16, 15, [], 3),
            (1886, 215, "MOMENT_DISTRICT_CONSTRUCTED_CANAL", 9, 21, [26], 2),
            (1887, 215, "MOMENT_BUILDING_CONSTRUCTED_PAST_ERA_WONDER", 10, 22, [126], 3),
            (1889, 215, "MOMENT_IMPROVEMENT_CONSTRUCTED_MOUNTAIN_TUNNEL_FIRST", 19, 24, [46], 2),
        ], "unexpected Babylon construction history")
        save.require([m["era"] for m in ledger if m["serial"] in (1886, 1887)] ==
                     [save.type_id("ERA_MODERN")] * 2, "unexpected Panama game era")
        print("Babylon construction", construction)
        orbit = [(m["seat"], m["kind"], m["extra"][0][1], m["score"])
                 for m in ledger if m["turn"] == 229 and 2031 <= m["serial"] <= 2038]
        save.require(orbit == [
            (1, "MOMENT_FIND_NATURAL_WONDER", 22, 1),
            (1, "MOMENT_PLAYER_MET_MAJOR", 5, 1),
            (5, "MOMENT_PLAYER_MET_ALL_MAJORS", 1, 3),
            (1, "MOMENT_PLAYER_MET_ALL_MAJORS", 3, 3),
            (3, "MOMENT_PLAYER_MET_ALL_MAJORS", 1, 3),
            (1, "MOMENT_FIND_NATURAL_WONDER", 23, 1),
            (1, "MOMENT_FIND_NATURAL_WONDER", 13, 1),
            (1, "MOMENT_PROJECT_FOUNDED_SATELLITE_LAUNCH_FIRST_IN_WORLD", 1, 4),
        ], "unexpected T229 satellite survey")
        print("Babylon early advances and satellite survey", early, orbit)
        pantheons = [(m["turn"], m["seat"], m["extra"][0][1]) for m in ledger
                     if m["kind"].startswith("MOMENT_PANTHEON_FOUNDED")]
        save.require(pantheons == [(9, 0, 19), (10, 1, 1), (21, 6, 14), (22, 2, 18),
                                   (23, 4, 0), (31, 3, 15), (32, 5, 2), (33, 7, 21)],
                     "unexpected pantheons")
        religion = [(m["serial"], m["turn"], m["kind"], m["x"], m["y"],
                     [v for _, v in m["extra"]], m["score"]) for m in ledger
                    if m["seat"] == 4 and m["serial"] in (93, 94, 95, 133, 628, 948, 1116)]
        save.require(religion == [
            (93, 25, "MOMENT_GREAT_PERSON_CREATED_GAME_ERA", 53, 8, [114], 1),
            (94, 25, "MOMENT_BUILDING_CONSTRUCTED_GAME_ERA_WONDER", 56, 10, [48], 4),
            (95, 25, "MOMENT_RELIGION_FOUNDED_FIRST_IN_WORLD", -9999, -9999, [7, 114], 3),
            (133, 32, "MOMENT_PLAYER_GAVE_ENVOY_BECAME_SUZERAIN_FIRST_IN_WORLD", -9999, -9999, [17], 2),
            (628, 83, "MOMENT_DISTRICT_CONSTRUCTED_HIGH_ADJACENCY_HOLY_SITE", 65, 14, [1], 3),
            (948, 115, "MOMENT_INQUISITION_LAUNCHED", -9999, -9999, [7], 1),
            (1116, 134, "MOMENT_BELIEF_ADDED_MAX_BELIEFS_REACHED", -9999, -9999, [7, 51], 3),
        ], "unexpected religion history")
        print("Pantheons", pantheons, "Norway religion", religion)
        egypt = [(m["serial"], m["turn"], m["extra"][0][1], m["x"], m["y"], m["score"])
                 for m in ledger if m["seat"] == 3 and
                 (m["kind"].endswith("_FIRST_UNIQUE") or
                  m["kind"].startswith("MOMENT_BUILDING_CONSTRUCTED_") and
                  m["kind"].endswith("_ERA_WONDER"))]
        save.require(egypt == [(67, 17, 22, 48, 46, 4), (115, 30, 121, 50, 45, 4),
                               (169, 36, 41, -9999, -9999, 4), (351, 56, 50, 47, 42, 3),
                               (1221, 149, 58, 50, 45, 3), (1416, 170, 124, 47, 42, 3)],
                     "unexpected Egypt moments")
        print("Egyptian unique and wonder moments", egypt)
        ships_and_iron = [(m["serial"], m["turn"], m["seat"], m["kind"], m["extra"][0][1],
                           m["score"]) for m in ledger if m["serial"] in (201, 355, 699)]
        save.require(ships_and_iron == [
            (201, 39, 4, "MOMENT_UNIT_CREATED_FIRST_DOMAIN_SEA_IN_WORLD", 26, 3),
            (355, 56, 6, "MOMENT_UNIT_CREATED_FIRST_REQUIRING_STRATEGIC_IN_WORLD", 33, 2),
            (699, 90, 4, "MOMENT_UNIT_CREATED_FIRST_REQUIRING_STRATEGIC", 33, 1),
        ], "unexpected first ship or iron units")
        levies = [(m["turn"], m["extra"][0][1], m["x"], m["y"], m["score"])
                  for m in ledger if m["seat"] == 4 and m["kind"] == "MOMENT_PLAYER_LEVIED_MILITARY"]
        save.require(levies == [(34, 17, 63, 9, 1), (67, 17, 63, 9, 1), (97, 17, 63, 9, 1),
                                (127, 17, 63, 9, 1), (160, 17, 63, 9, 1), (176, 18, 63, 25, 1),
                                (192, 17, 63, 9, 1)], "unexpected Norwegian levies")
        print("Norwegian levies", levies)
        norway = [(m["serial"], m["turn"], m["kind"], m["extra"][0][1],
                   m["x"], m["y"], m["score"]) for m in ledger
                  if m["seat"] == 4 and m["kind"].endswith("_FIRST_UNIQUE")]
        save.require(norway == [
            (898, 110, "MOMENT_BUILDING_CONSTRUCTED_FIRST_UNIQUE", 13, 59, 10, 4),
            (1150, 138, "MOMENT_UNIT_CREATED_FIRST_UNIQUE", 43, -9999, -9999, 4),
        ], "unexpected Norwegian unique moments")
        print("Norwegian unique moments", norway)
        observatory = [(m["serial"], m["turn"], m["extra"][0][1],
                        m["y"] * 84 + m["x"], m["score"]) for m in ledger
                       if m["seat"] == 6 and m["kind"] == "MOMENT_DISTRICT_CONSTRUCTED_FIRST_UNIQUE"]
        save.require(observatory == [(558, 77, 30, 3365, 4)], "unexpected first Observatory")
        print("First Observatory", observatory)
        korea = [m for m in ledger if m["seat"] == 5]
        firsts = [(m["serial"], m["turn"], m["kind"], m["extra"][0][1],
                   m["x"], m["y"], m["score"]) for m in korea
                  if m["kind"].endswith("_FIRST_UNIQUE")]
        save.require(firsts == [
            (109, 28, "MOMENT_DISTRICT_CONSTRUCTED_FIRST_UNIQUE", 22, 53, 23, 4),
            (886, 109, "MOMENT_UNIT_CREATED_FIRST_UNIQUE", 106, -9999, -9999, 4),
        ], "unexpected Korean unique moments")
        advances = [(m["turn"], m["extra"][1][1]) for m in korea
                    if m["kind"].startswith("MOMENT_TECH_RESEARCHED_IN_ERA_FIRST")]
        save.require(advances == [(40, 18), (60, 67), (81, 26), (125, 36),
                                  (179, 44), (211, 51), (227, 59)], "unexpected Korean advances")
        print("Korean unique moments and first technologies", firsts, advances)
        archers = [(m["serial"], m["turn"], m["seat"], m["extra"][0][1], m["score"])
                   for m in ledger if m["kind"] == "MOMENT_UNIT_CREATED_FIRST_UNIQUE"
                   and m["seat"] in (6, 7)]
        save.require(archers == [(85, 22, 7, 100, 4), (112, 29, 6, 133, 4)],
                     "unexpected archer moments")
        print("Archer moments", archers)
        concerts = [(m["serial"], m["turn"], m["seat"], m["y"] * 84 + m["x"], m["score"])
                    for m in ledger if m["kind"].startswith("MOMENT_UNIT_TOURISM_BOMB")]
        save.require(concerts == [(1884, 215, 0, 1779, 4), (1936, 219, 1, 2204, 2),
                                  (1958, 221, 6, 2791, 2)], "unexpected first concerts")
        # Moment v8 stores the unit type, then three strings. The first
        # is the venue city at performance time, even for a visiting act.
        for (serial, turn, owner, plot, score), city in zip(
                concerts, ("MASHKAN_SHAPIR", "KAYES", "KUMBI_SALEH"), strict=True):
            moment = ledger[serial]
            name = ("LOC_CITY_NAME_" + city).encode()
            kind = "MOMENT_UNIT_TOURISM_BOMB" + ("_FIRST_IN_WORLD" if owner == 0 else "")
            payload = struct.pack("<iIiiiiiBIiIiI", 8, save.type_id(kind), turn,
                                  plot % 84, plot // 84, owner, serial, 0, moment["era"],
                                  1, save.type_id("MOMENT_DATA_UNIT"), 121, len(name))
            save.require(core.count(payload + name + struct.pack("<3i", 0, 0, score)) == 1,
                         "unexpected first concert venue or unit")
        local = [m for m in ledger if m["seat"] == 0]
        unit_events = [(m["turn"], m["kind"], m["extra"][0][1]) for m in local
                       if m["kind"].startswith(("MOMENT_UNIT_CREATED_", "MOMENT_FORMATION_",
                                                "MOMENT_UNIT_TOURISM_BOMB"))]
        save.require(unit_events == [
            (93, "MOMENT_UNIT_CREATED_FIRST_DOMAIN_SEA", 26),
            (99, "MOMENT_UNIT_CREATED_FIRST_UNIQUE", 126),
            (99, "MOMENT_UNIT_CREATED_FIRST_REQUIRING_STRATEGIC", 126),
            (128, "MOMENT_UNIT_CREATED_FIRST_REQUIRING_STRATEGIC", 34),
            (167, "MOMENT_FORMATION_CORPS_FIRST", 21),
            (179, "MOMENT_UNIT_CREATED_FIRST_REQUIRING_STRATEGIC", 51),
            (215, "MOMENT_UNIT_TOURISM_BOMB_FIRST_IN_WORLD", 121),
            (224, "MOMENT_FORMATION_ARMY_FIRST", 126),
        ], "unexpected Mali unit moments")
        print("Unit moments", unit_events)
        structures = [(m["turn"], m["y"] * 84 + m["x"], m["extra"][0][1], m["score"])
                      for m in local if m["kind"].startswith(("MOMENT_DISTRICT_CONSTRUCTED_",
                                                             "MOMENT_BUILDING_CONSTRUCTED_"))]
        save.require(structures == [
            (53, 2974, 29, 4), (84, 2804, 2, 3), (108, 3059, 54, 3),
            (123, 3142, 8, 3), (150, 3807, 9, 3), (151, 2973, 1, 3),
            (173, 3059, 96, 4), (178, 3555, 92, 4), (180, 2708, 52, 4),
            (216, 3977, 28, 4), (224, 3059, 72, 5), (224, 3976, 38, 4),
            (233, 3809, 75, 5),
        ], "unexpected construction moments")
        print("Structure moments (turn, reported plot, index, points)", structures)
        save.require([(m["x"], m["y"], m["extra"][0][1], m["score"]) for m in local
                      if m["turn"] == 83 and m["kind"] == "MOMENT_TRADING_POST_CONSTRUCTED_IN_OTHER_CIV"]
                     == [(47, 42, 3, 1)], "missing Memphis post")
        save.require([(m["turn"], m["seat"]) for m in ledger
                      if m["kind"] == "MOMENT_UNIT_CREATED_FIRST_REQUIRING_STRATEGIC_IN_WORLD"
                      and [v for _, v in m["extra"]] == [34, 42]] == [(60, 6)],
                     "unexpected world-first Horseman")
        save.require([(m["turn"], m["kind"].split("_WITH_")[1]) for m in local
                      if m["kind"].startswith("MOMENT_GAME_ERA_STARTED_WITH_")] == [
            (49, "NORMAL_AGE"), (89, "GOLDEN_AGE"), (129, "GOLDEN_AGE"),
            (169, "DARK_AGE"), (209, "HEROIC_AGE"),
        ], "unexpected ages")
        save.require([(m["kind"], m["x"], m["y"], [v for _, v in m["extra"]], m["score"])
                      for m in local if m["turn"] == 128] == [
            ("MOMENT_PLAYER_LEVIED_MILITARY", 34, 24, [10], 1),
            ("MOMENT_UNIT_CREATED_FIRST_REQUIRING_STRATEGIC", -9999, -9999, [34, 42], 1),
            ("MOMENT_CITY_BUILT_BECAME_LARGEST_CIV_BY_MARGIN", 40, 26, [6], 3),
        ], "unexpected levy, Horseman or settlement")
    history = save.history(core)
    cities = {city["id"]: city["plot"] for city in history["cities"]}
    techs = [history["stats"]["TechsAcquired"][t] for t in range(92, 109)]
    save.require(techs == [16, 16, 17, 18, 18, 18, 18, 18, 19, 19, 19, 19, 20, 21, 21, 21, 21],
                 "unexpected technology progression")
    save.require(all(history["stats"]["CivicsAcquired"][t] * 100 // 61 <= n * 100 // 77
                     for t, n in enumerate(techs, 92)), "civics lead project price")
    print("T92–108 technologies", *techs)
    # Offsets are specific to this submission. Join the component IDs
    # to the history instead of inferring city sites from file order.
    for start in (3789591, 3813612, 3837494, 3861101, 3884927, 3908647, 4027881):
        city, = struct.unpack_from("<I", core, start - 1401)
        other, = struct.unpack_from("<I", core, start - 1373)
        length, = struct.unpack_from("<I", core, start - 4)
        save.require(city == other and city in cities, "unexpected city record")
        name = core[start:start + length].decode()
        save.require(name.startswith("LOC_CITY_NAME_"), "unexpected city key")
        print(city, cities[city], name)

    version, _, belief = struct.unpack_from("<iqI", core, 4265441)
    key = "BELIEF_RELIGIOUS_SETTLEMENTS"
    save.require(version == 20 and belief == save.type_id(key), "unexpected religion block")
    print(key)

    from great_people import timeline
    people = timeline(core, save)
    save.require([p for p in people if p[2] in
                  ("giovanni_de_medici", "dimitrie_cantemir", "hg_wells", "edmonia_lewis", "scott_joplin")] ==
                 [(140, 0, "giovanni_de_medici", 310), (172, 0, "dimitrie_cantemir", 420),
                  (231, 0, "hg_wells", 1245), (232, 0, "edmonia_lewis", 1245),
                  (234, 0, "scott_joplin", 660)], "Mali creators")
    save.require(people[:5] == [
        (25, 4, "zoroaster", 60), (33, 1, "confucius", 60), (41, 6, "laozi", 60),
        (46, 2, "simon_peter", 60), (47, 7, "john_the_baptist", 60),
    ], "unexpected Prophet awards")
    for row in people[:5]:
        print(*row)
    awards = [(turn, key, cost) for turn, owner, key, cost in people
              if owner == 0 and turn <= 126]
    save.require(awards == [
        (73, "colaeus", 60), (79, "zhang_qian", 60),
        (82, "marcus_licinius_crassus", 60), (93, "ibn_fadlan", 155),
        (100, "marco_polo", 120), (107, "piero_de_bardi", 120),
        (114, "irene_of_athens", 120), (115, "emilie_du_chatelet", 310),
        (126, "zhou_daguan", 310),
    ], "unexpected early Mali timeline")
    for row in awards:
        print(*row)

    # These foreign records have a different layout from Mali's.
    def foreign_city(start, expected, districts):
        city, x, y = struct.unpack_from("<iii", core, start - 1123)
        length, = struct.unpack_from("<I", core, start - 4)
        name = core[start:start + length].decode()
        save.require((city, x, y, name) == expected, "unexpected foreign city")
        print(city, y * 84 + x, name)
        for offset, plot, key, completed in districts:
            version, _, x, y, owner, code = struct.unpack_from("<iiiiiI", core, offset - 4)
            save.require((version, owner, y * 84 + x, code, core[offset + 40]) ==
                         (15, city, plot, save.type_id(key), completed),
                         "unexpected foreign district")
            print(plot, key, "complete" if completed else "unfinished")

    foreign_city(23635121, (65536, 28, 26, "LOC_CITY_NAME_VATICAN_CITY"), (
        (23665604, 2212, "DISTRICT_CITY_CENTER", True),
        (23666039, 2296, "DISTRICT_HOLY_SITE", True),
        (23666474, 2297, "DISTRICT_NEIGHBORHOOD", False),
    ))
    foreign_city(25735411, (65536, 44, 34, "LOC_CITY_NAME_CAHOKIA"), (
        (25765870, 2900, "DISTRICT_CITY_CENTER", True),
        (25766305, 2984, "DISTRICT_COMMERCIAL_HUB", True),
    ))

    foreign_city(25001523, (65536, 34, 24, "LOC_CITY_NAME_ZANZIBAR"), ())
    foreign_city(11720075, (196610, 47, 42, "LOC_CITY_NAME_MEMPHIS"), (
        (11946850, 3575, "DISTRICT_CITY_CENTER", True),
        (11949895, 3577, "DISTRICT_CAMPUS", True),
    ))
    foreign_city(11743148, (262147, 43, 45, "LOC_CITY_NAME_SWENETT"), (
        (11948155, 3823, "DISTRICT_CITY_CENTER", True),
        (11951635, 3992, "DISTRICT_CAMPUS", True),
    ))

    # A v3 trade edge stores two six-yield vectors, then the active flag,
    # counters and itinerary. A reused edge only retains its last route.
    marker = struct.pack("<II", 6, save.type_id("YIELD_FOOD"))
    routes = []
    vatican = []
    cahokia = []
    later = []
    panama = []
    maya = []
    for match in re.finditer(re.escape(marker), core):
        i = match.start()
        if core[i + 52:i + 60] != marker:
            continue
        version, _, route_version, route, turn = struct.unpack_from("<iiiii", core, i - 52)
        if (version, route_version) != (3, 4) or route < 0:
            continue
        active, starts, finishes, n = struct.unpack_from("<Biii", core, i + 104)
        if starts == 0 or n < 2:
            continue
        path = struct.unpack_from(f"<{n}i", core, i + 117)
        if active and (2780 in path or path[0] in (3115, 3450, 2780)):
            save.require((2780 in path) == (route in (141, 162)), "unexpected 2780 traffic")
            bonuses = [struct.unpack_from("<Ii", core, i + offset) for offset in (28, 80)]
            save.require(all(k == save.type_id("YIELD_SCIENCE") for k, _ in bonuses), "Science")
            maya.append((route, turn, path[0], path[-1], n, *[v for _, v in bonuses]))
        if 1772 in path or 1773 in path or path[0] == 1858:
            panama.append((route, turn, starts, finishes, active, path))
        if (path[0], path[-1]) in ((3059, 3649), (3476, 2900)):
            later.append((turn, route, starts, finishes, active, path))
        if path[0] == 3059 and path[-1] in (3575, 3823):
            later.append((turn, route, starts, finishes, active, path))
        if path[0] == 2888 and path[-1] == 2212:
            vatican.append((route, turn, starts, finishes, active, path))
        if path[0] == 2888 and path[-1] == 2900:
            cahokia.append((route, turn, starts, finishes, active, path))
        if path[0] == 2888 and path[-1] in (3575, 3823):
            print("Tawdenni to Egypt", *path)
        if path[0] in cities.values():
            routes.append((turn, route, path[0], path[-1], n, starts, finishes, active))
    path = (509, 510, 594, 678, 677, 760, 844, 928, 1013, 1097, 1182, 1266, 1350,
            1434, 1519, 1603, 1688, 1772, 1773, 1690, 1606, 1523, 1438, 1354, 1269,
            1185, 1101, 1017, 932, 849)
    save.require(sorted(maya) == [
        (141, 210, 3555, 3450, 45, 0, 0), (150, 218, 3115, 2853, 13, 512, 256),
        (153, 222, 3450, 3774, 15, 512, 256), (162, 227, 3450, 2288, 24, 0, 0)],
        "unexpected inner Maya routes")
    print("Maya routes and Science bonuses", sorted(maya))
    save.require(panama == [(170, 234, 1, 0, 1, path)], "unexpected Panama route")
    print("Panama crossing", *path)
    path = (2888, 2887, 2886, 2885, 2884, 2799, 2716, 2632, 2549, 2465, 2381, 2296, 2212)
    save.require(vatican == [(23, 80, 1, 1, 0, path)], "unexpected Vatican City edge")
    print("Tawdenni to Vatican City", *path)
    path = (2888, 2889, 2890, 2974, 2975, 2976, 2977, 2978, 2979, 2980, 2981, 2982, 2899, 2900)
    save.require(cahokia == [(84, 149, 3, 3, 0, path)], "unexpected Cahokia edge")
    print("Tawdenni to Cahokia", *path)
    save.require(sorted(later) == [
        (99, 38, 2, 2, 0, (3059, 3143, 3144, 3229, 3230, 3314, 3399, 3482, 3566, 3649)),
        (103, 41, 1, 1, 0, (3476, 3477, 3478, 3395, 3396, 3312, 3229, 3230,
                             3231, 3147, 3064, 2980, 2981, 2982, 2899, 2900)),
        (204, 137, 5, 4, 1, (3059, 3060, 3144, 3229, 3230, 3231, 3232, 3316,
                             3401, 3402, 3403, 3487, 3488, 3489, 3490, 3575)),
        (231, 165, 4, 3, 1, (3059, 3060, 3144, 3229, 3230, 3231, 3232, 3316,
                             3401, 3485, 3570, 3654, 3739, 3823)),
    ], "unexpected routes from Niani or Tadmekka")
    for row in sorted(later):
        print(*row)
    # Compare the last start on each edge against a fixed path and no
    # interruption. T243 is the final pre-activation sample. Bound the
    # calculation there because the next era transition is unobserved.
    save.require((len(routes), sum(r[5] for r in routes), sum(r[6] for r in routes),
                  sum(r[7] for r in routes)) == (38, 75, 52, 23), "unexpected route totals")
    print("last_turn route from to plots starts removals active conditional_expiry")
    exceptions = []
    for row in sorted(routes):
        turn, route, _, _, n, starts, removed, active = row
        save.require(starts == removed + active, "inconsistent route counters")
        cycle = 2 * (n - 1)
        expiry = None
        for t in range(turn + cycle - 1, 243, cycle):
            minimum = 20 if t < 89 else 30 if t < 169 else 40
            if t - turn >= minimum:
                expiry = t
                break
        if bool(active) != (expiry is None):
            exceptions.append(route)
        print(*row, expiry if expiry else "after T242")
    save.require(exceptions == [115], "unexpected route timing exceptions")


if __name__ == "__main__":
    main()
