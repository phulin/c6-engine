"""Check the early Mali appointments and the surviving gossip occurrences."""

import re
import struct


def check_mali(core, save):
    # Allocation serials and slot indices advance together. Join them in
    # order to the seven single hires in the GOVERNORS graph.
    r = save.Reader(core, 4604164)
    save.require(r.read("6i") == (6, 19, 65537, 16, 8, 7), "Mali governor roster")
    roster = [
        ("RESOURCE_MANAGER", 196610, "RESOURCE_MANAGER_GROUNDBREAKER RESOURCE_MANAGER_EXPEDITION"),
        ("EDUCATOR", 65536, "EDUCATOR_LIBRARIAN EDUCATOR_CONNOISSEUR EDUCATOR_RESEARCHER "
         "EDUCATOR_GRANTS MERCHANT_CURATOR EDUCATOR_SPACE_INITIATIVE"),
        ("MERCHANT", 131073, "MERCHANT_LAND_ACQUISITION MERCHANT_HARBORMASTER "
         "MERCHANT_TAX_COLLECTOR MERCHANT_CONTRACTOR"),
        ("CARDINAL", 1114128, "CARDINAL_BISHOP CARDINAL_LAYING_ON_OF_HANDS CARDINAL_CITADEL_OF_GOD "
         "CARDINAL_DIVINE_ARCHITECT"),
        ("AMBASSADOR", 393221, "AMBASSADOR_MESSENGER"),
        ("DEFENDER", 262147, "REDOUBT"),
        ("BUILDER", 327684, "BUILDER_GUILDMASTER"),
    ]
    for n, (name, city, titles) in enumerate(roster):
        key = "GOVERNOR_THE_" + name
        save.require(r.read("iiiI") == (n, 16, (n + 1) * 65536 + n, save.type_id(key))
                     and r.string() == "LOC_" + key + "_NAME", name)
        save.require(r.read("ii70x") == (131072, city) and
                     r.read("4i") == (1, 131072, city, 3 if name == "DEFENDER" else 5), name)
        bits = dict(r.read("IB") for _ in range(r.count()))
        save.require(len(bits) == 48 and set(bits.values()) == {0, 1} and
                     {k for k, b in bits.items() if b} ==
                     {save.type_id("GOVERNOR_PROMOTION_" + k) for k in titles.split()}, name)
        save.require(r.read("Bi") == (int(name == "AMBASSADOR"), 0), name)
        print("Mali governor slot, name, final city, titles", n, name, city, titles)

    def occurrences(key):
        tag = struct.pack("<I", save.type_id("GOSSIP_" + key))
        for match in re.finditer(re.escape(tag * 2), core):
            turn, owner, version, value = struct.unpack_from("<iiiI", core, match.end())
            if owner == 0 and turn <= 94:
                save.require(version == 6, key)
                yield turn, value

    for key, prefix, events in [
        ("CHANGE_GOVERNMENT", "GOVERNMENT_", [(58, "CLASSICAL_REPUBLIC")]),
        ("POLICY_ENACTED", "POLICY_", [(43, "LAND_SURVEYORS"), (43, "DISCIPLINE"),
                                       (58, "DIPLOMATIC_LEAGUE"), (70, "CHARISMATIC_LEADER"),
                                       (93, "SERFDOM"), (94, "SERFDOM")]),
    ]:
        save.require(list(occurrences(key)) == [(t, save.type_id(prefix + k)) for t, k in events],
                     key)
        print("Mali", key, events)
    for key in ("NOTIFICATION_GOVERNOR_CHANGED_CITIES", "NOTIFICATION_DIPLOMACY_SESSION"):
        save.require(struct.pack("<I", save.type_id(key)) not in core, "unexpected " + key)
    deals = list(occurrences("TRADE_DEAL"))
    save.require([d for d in deals if d[0] <= 60 or 85 <= d[0] <= 92] ==
                 [(43, 3), (45, 3), (49, 6), (49, 6), (55, 6), (60, 6), (60, 3),
                  (85, 6), (86, 6), (87, 3), (88, 6), (90, 3), (92, 3)], "Mali deals")
    print("Mali trade deal occurrences by turn and partner", deals)


def check_excavations(core, save, ledger):
    eras = {save.type_id("ERA_" + key): n for n, key in enumerate(
        "ANCIENT CLASSICAL MEDIEVAL RENAISSANCE INDUSTRIAL".split())}
    eras[0xffffffff] = None
    r = save.Reader(core, 34959451)
    save.require(r.read("ii") == (2, 64), "archaeology list")
    sites = {}
    for n in range(64):
        version, kind, x, y, actor, era, other, target = r.read("5iIiI")
        plot = 84 * y + x
        save.require(version == 2 and plot not in sites and (kind == 4) == (n >= 48),
                     "archaeology site")
        sites[plot] = kind, actor, eras[era], other, eras[target]

    # Join three ordered lists. Gossip names the excavator's seat and
    # definition hash. The work list stores the chosen attribution instead.
    keys = {save.type_id(f"GREATWORK_ARTIFACT_{n + 1}"): n for n in range(25)}
    tag = struct.pack("<I", save.type_id("GOSSIP_ARTIFACT_EXTRACTED"))
    news = [struct.unpack_from("<iiiI", core, m.end())
            for m in re.finditer(re.escape(tag * 2), core)]
    r = save.Reader(core, 35340898)
    save.require(r.count() == 161, "global Great Works")
    exhibits = []
    for n in range(161):
        _, key, origin, turn = r.read("iIii")
        name = r.string()
        if key in keys:
            exhibits.append((n, key, origin, turn, name))
    digs = [m for m in ledger if m["kind"] == "MOMENT_ARTIFACT_EXTRACTED"]
    save.require(len(digs) == len(news) == len(exhibits) == 34, "excavation counts")
    counts = [0] * 25
    first = []
    for moment, event, (index, key, origin, turn, name) in zip(digs, news, exhibits):
        q = 84 * moment["y"] + moment["x"]
        source, actor, era, other, target = sites[q]
        k = keys[key]
        start = 5 * min(e for e in (era, target) if e is not None)
        save.require(event == (turn, moment["seat"], 6, key) and moment["turn"] == turn
                     and moment["extra"] == [(604219298, 167 + k)]
                     and origin in (actor, other) and start <= k < start + 5
                     and counts[k] == min(counts[start:start + 5]), f"artifact {index}")
        counts[k] += 1
        if len(first) < 3:
            save.require(name == "LOC_CITIZEN_MALI_MODERN_MALE_5" and moment["seat"] == 0
                         and moment["score"] == 1, "first Mali excavator")
            first.append((turn, q, index, k, origin, sites[q]))
    save.require(first == [(177, 3234, 52, 2, 0, (1, 0, 0, -1, None)),
                           (178, 3319, 56, 1, 0, (3, 0, 0, 63, 1)),
                           (180, 3398, 61, 4, 63, (3, 0, 0, 63, 1))], "first Mali sites")
    print("Verified 64 sites and 34 excavations. First Mali finds", first)

    # Join each collection to its city record and its museum's district plot.
    centers = {city["id"]: city["plot"] for city in save.history(core)["cities"]}
    museum = save.type_id("BUILDING_MUSEUM_ARTIFACT")
    finds = {index: (keys[key] // 5, owner, event[1], name)
             for (index, key, owner, _, name), event in zip(exhibits, news)}
    displayed = set()
    themed = []
    for center, city, building, plot, collection, indices in [
        (3476, 3861101, 3878310, 3477, 3881748, [75, 135, 74]),
        (2708, 3980004, 3997184, 2791, 4000614, [64, 70, 83]),
        (3649, 4027881, 4045156, 3648, 4048586, [140, 143, 139]),
        (2896, 4099460, 4116666, 2979, 4120104, [52, 56, 61]),
        (2288, 4123263, 4140465, 2204, 4143919, [122, 131, 79]),
        (3885, 4170881, 4188071, 3968, 4191501, [136, 138, 149]),
    ]:
        local, = struct.unpack_from("<I", core, city - 1401)
        r = save.Reader(core, collection)
        save.require(centers[local] == center and
                     struct.unpack_from("<Ih", core, building) == (museum, plot)
                     and r.read("Ii") == (museum, 3)
                     and [r.read("iii") for _ in range(3)] == [(10, 1, n) for n in indices],
                     f"museum in city {center}")
        displayed.update(indices)
        periods, origins, excavators, names = zip(*(finds[i] for i in indices))
        if len(set(periods)) == 1 and len(set(origins)) == 3:
            themed.append(center)
        print("Museum", center, plot, indices, periods, origins, excavators, names)
    save.require(len(displayed) == 18 and themed == [2708, 3649, 2288]
                 and {n for n, row in finds.items() if row[2] == 0} <= displayed
                 and {n: finds[n][2] for n in displayed if finds[n][2]} == {138: 2, 139: 2, 140: 3},
                 "Mali themes and foreign finds")
    for suffix, group in (("FEMALE_4", (64, 70, 75)), ("FEMALE_1", (74, 79, 83))):
        save.require(all(finds[i][3] == "LOC_CITIZEN_MALI_MODERN_" + suffix for i in group),
                     "T182–194 excavator")
