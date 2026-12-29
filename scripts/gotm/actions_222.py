"""Dated occurrences and appointment order in Shaka's T211 submission."""

from collections import Counter
import re
import struct


def actions(core, save, pair, policies):
    check = save.require
    # The next section repeats T211 items. Restrict searches to the
    # original occurrences and cross-check against the conquest graph.
    start, end = 19948703, 20013308
    check(struct.unpack_from("<ii", core, start) == (3, 2486), "gossip header")
    check(struct.unpack_from("<ii", core, end) == (3, 9), "visibility header")

    def occurrences(kind):
        marker = struct.pack("<I", save.type_id("GOSSIP_" + kind)) * 2
        for hit in re.compile(re.escape(marker)).finditer(core, start + 8, end):
            turn, owner, v, value = struct.unpack_from("<iiiI", core, hit.end())
            if owner == 0:
                check(v == 6 and 1 <= turn <= 211, "occurrence")
                yield turn, value, hit.end() + 16

    check(Counter(str(t) for t, _, _ in occurrences("CONQUER_CITY")) == pair["conquests"],
          "Zulu captures")
    names = {save.type_id("POLICY_" + k.upper()): k for k in policies["enacted"]}
    cards = {}
    for turn, key, _ in occurrences("POLICY_ENACTED"):
        cards.setdefault(turn, []).append(names[key])
    check(sum(map(len, cards.values())) == 25, "policy occurrences")
    governments = {save.type_id("GOVERNMENT_" + k.upper()): k for k in policies["used"]}
    changes = [[turn, governments[key]] for turn, key, _ in occurrences("CHANGE_GOVERNMENT")]
    check(len(changes) == 3 and changes[-1][0] == policies["adopted"], "government changes")
    units = {save.type_id("UNIT_" + k): k.lower() for k in
             "PERSIAN_IMMORTAL CAVALRY FIELD_CANNON ARTILLERY".split()}
    targets = {save.type_id("IMPROVEMENT_" + k): k.lower() for k in
               "FARM PLANTATION PASTURE ROCK_HEWN_CHURCH MINE".split()}
    raids = []
    for turn, key, pos in occurrences("PILLAGE"):
        imp, building, district = struct.unpack_from("<3i", core, pos)
        check(building == -1 and (imp == -1) != (district == -1), "pillage target")
        if imp == -1:
            check(district & 0xffffffff == save.type_id("DISTRICT_CAMPUS"), "Campus")
            target = dict(district="campus")
        else:
            target = dict(improvement=targets[imp & 0xffffffff])
        raids.append(dict(turn=turn, unit=units[key], **target))
    check(len(raids) == 10, "pillage occurrences")
    influence = [[t, seat] for t, seat, _ in occurrences("CITY_STATE_INFLUENCE")]
    check(len(influence) == 30 and all(6 <= seat <= 18 for _, seat in influence),
          "city-state influence")
    # Count every seat before filtering for Shaka. An occurrence exists
    # even when nobody receives a report about it.
    training = core.count(struct.pack("<I", save.type_id("GOSSIP_TRAIN_UNIT")) * 2,
                          start + 8, end)
    settlers = []
    for turn, unit, _ in occurrences("TRAIN_SETTLER"):
        check(unit == save.type_id("UNIT_SETTLER"), "founder type")
        settlers.append(turn)
    check(len(settlers) == 6, "settler occurrences")

    # CityBuildingData stores the owner-local city ID before the building hash.
    cities = {city["id"]: city["plot"] for city in pair["cities"]}
    buildings = {save.type_id("BUILDING_" + key): key.lower()
                 for key in ("ETEMENANKI", "HANGING_GARDENS", "TEMPLE_ARTEMIS")}
    starts = []
    for turn, city, pos in occurrences("WONDER_STARTED"):
        building, = struct.unpack_from("<I", core, pos)
        check(city in cities and building in buildings, "wonder start")
        starts.append([turn, cities[city], buildings[building]])
    check(len(starts) == 3, "wonder starts")

    universities = [[turn, cities[city]] for turn, city, pos in occurrences("CONSTRUCT_BUILDING")
                    if struct.unpack_from("<I", core, pos)[0] == save.type_id("BUILDING_UNIVERSITY")]
    # The v28 storm retains endpoints and movement hits. The v4 event
    # independently supplies the final center, forecast and aggregate damage.
    key = save.type_id("RANDOM_EVENT_DUST_STORM_HABOOB")
    storm = save.Reader(core, 19538113)
    check(storm.read("iIiB5i") == (28, key, 2, 0, 130, 1206, 915, 1, 3), "dust storm header")
    centers = storm.read("3i")
    affected = storm.read("i" * storm.count(len(pair["start"]["plots"])))
    event = save.Reader(core, 19543296)
    check(event.read("iI8i") == (4, key, -1, -1, -1, centers[0], centers[-1], 1, 130, 133),
          "dust storm history")
    dust = dict(centers=centers, affected=affected, damage=event.read("4i"))
    check(event.string() == storm.string() and len(set(affected)) == len(affected), "storm path")

    capital = pair["cities"][0]["id"]
    structures = []
    for event, prefix, keys in [
        ("CONSTRUCT_DISTRICT", "DISTRICT_", ("CAMPUS", "COMMERCIAL_HUB", "IKANDA")),
        ("CONSTRUCT_BUILDING", "BUILDING_", ("MARKET", "UNIVERSITY", "MILITARY_ACADEMY",
                                             "RESEARCH_LAB")),
    ]:
        labels = {save.type_id(prefix + k): k.lower() for k in keys}
        for turn, city, pos in occurrences(event):
            if city == capital:
                key, = struct.unpack_from("<I", core, pos)
                structures.append([turn, labels[key]])

    # Use the same collection indices as the validated research vectors.
    # Gossip omits obsolete research. Only require complete coverage in
    # the opening where the next sample confirms each individual increase.
    discoveries = {}
    for kind, field, prefix, first, size, total in [
        ("RESEARCH_TECH", "TechsAcquired", "TECH_", "POTTERY", 77, 49),
        ("CULTUREVATE_CIVIC", "CivicsAcquired", "CIVIC_", "CODE_OF_LAWS", 61, 37),
    ]:
        marker = struct.pack("<II", size, save.type_id(prefix + first))
        pos = next(hit.start() for hit in re.finditer(re.escape(marker), core)
                   if core.startswith(marker, hit.start() + 4 + 5 * size))
        ids = {struct.unpack_from("<I", core, pos + 4 + n * 5)[0]: n for n in range(size)}
        rows = [[turn, ids[key]] for turn, key, _ in occurrences(kind)]
        check(len(rows) == total and len({n for _, n in rows}) == total, kind)
        for row in pair["turns"][:100]:
            check(sum(turn < row["turn"] for turn, _ in rows) == row["stats"][field],
                  "opening " + field)
        discoveries[field] = rows
    era_keys = {save.type_id("ERA_" + key): n for n, key in enumerate(
        "ANCIENT CLASSICAL MEDIEVAL RENAISSANCE INDUSTRIAL MODERN ATOMIC INFORMATION FUTURE".split())}
    marker = struct.pack("<I", save.type_id("GOSSIP_ERA_CHANGED")) * 2
    eras = []
    for hit in re.compile(re.escape(marker)).finditer(core, start + 8, end):
        turn, owner, version, old, new = struct.unpack_from("<iiiII", core, hit.end())
        check(version == 6 and 1 <= turn <= 211 and 0 <= owner < 64, "era header")
        eras.append([turn, owner, None if old == 0xffffffff else era_keys[old], era_keys[new]])
    check(len(eras) == 91 and sum(row[1] == 0 for row in eras) == 6, "era changes")
    # Some capital headers record a later recovery. Use the first city
    # graph and initial era assignment for the original conversion date.
    centers = {}
    for owner in range(12, 19):
        for n, plot in enumerate(pair["end"]["plots"]):
            if plot.get("saved_owner") != owner or not plot.get("placed"):
                continue
            header = struct.pack("<9i", 51, 65536, plot["x"], plot["y"], owner, owner, owner, -1, 65536)
            if core.count(header) == 1:
                check(owner not in centers, "multiple original capitals")
                centers[owner] = n
    check(len(centers) == 7, "converted capitals")
    # Match successful missions to the separate v6 gossip archive. The
    # attacker and target city survive even when detection is false.
    spies = []
    for offset, owner, op in [
        (9967469, 4, "STEAL_TECH_BOOST"), (10953843, 5, "SIPHON_FUNDS"),
        (9967557, 4, "NEUTRALIZE_GOVERNOR"), (8973217, 3, "SIPHON_FUNDS"),
    ]:
        version, citizen, operation, city, host, plot, turn, result, escape, level, loot = (
            struct.unpack_from("<iiII7i", core, offset))
        check((version, operation, host, result, escape) ==
              (17, save.type_id("UNITOPERATION_SPY_" + op), 0, 5, -1), "spy mission")
        matching = [(seat, *struct.unpack_from("<iB", core, pos))
                    for t, seat, pos in occurrences("SPY_" + op) if t == turn]
        check(matching == ([] if op == "NEUTRALIZE_GOVERNOR" else [(owner, city, 0)]),
              "spy detection")
        spies.append(dict(turn=turn, owner=owner, citizen=citizen, operation=op,
                          city=cities[city], plot=plot, level=level, loot=loot))
    check([(v["turn"], v["city"]) for v in spies] ==
          [(135, 1578), (173, 1578), (203, 1510), (209, 1510)], "Zulu operations")
    check([t for t, seat, _ in occurrences("RECEIVE_DOW") if seat == 12] == [205],
          "Venice declaration")
    return dict(spies=spies, universities=universities, dust=dust, training=training, capital_structures=sorted(structures),
                eras=eras, centers=centers, cards=cards, changes=changes, pillages=raids,
                hires=hires(core, save, pair), influence=influence, settlers=settlers,
                discoveries=discoveries, wonder_starts=starts)


def hires(core, save, pair):
    check = save.require
    r = save.Reader(core, 2647548)
    check(r.read("6i") == (6, 14, 65537, 16, 8, 7), "governor roster")
    names = {save.type_id("GOVERNOR_THE_" + k): k for k in
             "EDUCATOR BUILDER RESOURCE_MANAGER CARDINAL MERCHANT AMBASSADOR DEFENDER".split()}
    titles = pair["graphs"]["GOVERNORTITLES"]
    results = []
    for n, (turn, count) in enumerate(pair["graphs"]["GOVERNORS"]):
        index, version, uid, kind = r.read("iiiI")
        name = names.pop(kind)
        check(count == 1 and [turn, count] in titles and (index, version, uid) ==
              (n, 16, ((n + 1) << 16) + n), "appointment order")
        check(r.string() == f"LOC_GOVERNOR_THE_{name}_NAME", "governor type")
        owner, city, pressure, domestic = r.read("ii8xii54x")
        postings = [r.read("3i") for _ in range(r.count())]
        check(postings[0][:2] == (owner, city) and owner == 131072, "final assignment")
        flags = dict(r.read("IB") for _ in range(r.count()))
        check(len(flags) == 48 and set(flags.values()) == {0, 1}, "promotion table")
        if not n:
            check({h for h, v in flags.items() if v} == {
                save.type_id("GOVERNOR_PROMOTION_EDUCATOR_" + k)
                for k in ("LIBRARIAN", "CONNOISSEUR", "RESEARCHER", "GRANTS")}, "Pingala")
        check(r.read("Bi") == (int(name == "AMBASSADOR"), 0), "posting suffix")
        plot, = [c["plot"] for c in pair["cities"] if c["id"] == city]
        if name == "DEFENDER":
            check(flags[save.type_id("GOVERNOR_PROMOTION_GARRISON_COMMANDER")] == 1 and
                  (plot, postings[0][2], pressure, domestic) == (1643, 3, 8, 4), "Victor")
        results.append(dict(turn=turn, name=name, titles=sum(flags.values()),
                            plot=plot, turns=postings[0][2], domestic=domestic))
    check(not names and sum(g["titles"] for g in results) == len(titles) == 14, "titles")
    return results
