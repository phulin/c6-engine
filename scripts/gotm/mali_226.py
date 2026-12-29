"""Check the early Mali appointments and the surviving gossip occurrences."""

import re
import struct


def check_mali(core, save):
    check_espionage(core, save)
    check_incidents(core, save)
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
    works = []
    relics = []
    relic_keys = {save.type_id(f"GREATWORK_RELIC_{i}"): i for i in range(1, 25)}
    for n in range(161):
        _, key, origin, turn = r.read("iIii")
        name = r.string()
        works.append((key, origin, turn))
        if key in relic_keys:
            relics.append((n, relic_keys[key], origin, turn, name))
        if key in keys:
            exhibits.append((n, key, origin, turn, name))
    arrivals = [(m["serial"], m["turn"], m["kind"], m["x"] + 84 * m["y"], m["extra"], m["score"])
                for m in ledger if m["seat"] == 0 and m["serial"] in (1436, 2055, 2059, 2081)]
    normal = "MOMENT_GREAT_PERSON_CREATED_GAME_ERA"
    gold = "MOMENT_GREAT_PERSON_CREATED_PATRONAGE_GOLD_OVER_HALF"
    save.require(arrivals == [(1436, 172, normal, 3059, [(3872860004, 203)], 1),
                              (2055, 231, normal, 3059, [(3872860004, 171)], 1),
                              (2059, 232, normal, 3059, [(3872860004, 31)], 1),
                              (2081, 234, gold, 3649, [(3872860004, 204)], 4)],
                 "Cantemir, Wells, Lewis and Joplin arrivals")
    print("Creator arrivals", arrivals)
    tag = struct.pack("<I", save.type_id("GOSSIP_TRADE_DEAL"))
    deals = [struct.unpack_from("<4i", core, m.end()) for m in re.finditer(re.escape(tag * 2), core)]
    save.require([(t, a, b) for t, a, _, b in deals if 170 <= t <= 174 and 0 in (a, b)]
                 == [(170, 0, 6), (174, 0, 3), (174, 0, 2)], "Mali trades around T173")
    save.require([(t, b) for t, a, _, b in deals if 239 <= t and a == 0]
                 == [(239, 4), (239, 6), (239, 5), (239, 7), (240, 6)], "late Mali deals")
    save.require([max(t for t, a, _, b in deals if {a, b} == {0, seat}) for seat in range(1, 8)]
                 == [231, 236, 236, 239, 239, 240, 239], "last Mali deals")
    check_relics(core, save, ledger, works, relics, deals)
    check_writing_session(core, save, works)
    check_displays_2387(core, save, works)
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
    for center, city, offset, indices in [
        (2888, 3813612, 3834339, [155, 157, 158]),
        (2712, 3932489, 3953085, [73, 77, 100]),
        (2550, 3956244, 3976849, [78, 119, 94]),
        (2387, 4003869, 4024578, [101, 125, 38]),
    ]:
        local, = struct.unpack_from("<I", core, city - 1401)
        r = save.Reader(core, offset)
        save.require(centers[local] == center and
                     r.read("Ii") == (save.type_id("BUILDING_MUSEUM_ART"), 3) and
                     [r.read("iii") for _ in indices] == [(10, 0, n) for n in indices],
                     f"Art Museum in city {center}")
    for n, key, owner, turn in [
        (155, "LEWIS_1", 0, 240), (157, "LEWIS_2", 0, 241), (158, "LEWIS_3", 0, 242),
        (73, "TITIAN_3", 6, 186), (77, "REMBRANDT_1", 0, 191), (100, "KAUFFMAN_2", 0, 208),
        (78, "REMBRANDT_2", 0, 192), (119, "ANGUISSOLA_1", 5, 219), (94, "KAUFFMAN_1", 0, 206),
        (101, "KAUFFMAN_3", 0, 210), (125, "ANGUISSOLA_2", 5, 220), (38, "BEHZAD_3", 0, 156),
    ]:
        save.require(works[n] == (save.type_id("GREATWORK_" + key), owner, turn), key)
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


def check_writing_session(core, save, works):
    # Regular session and retained resolution by type. The prior result
    # doesn't carry a date. The current three motions replace it.
    r = save.Reader(core, 35262029)
    save.require(r.read("6i") == (11, 4, 239, 233, 243, 3), "Congress on T239")
    for pos, key in zip((35262313, 35263685, 35264993),
                        ("ESPIONAGE_PACT", "BORDER_CONTROL", "DIPLOVICTORY")):
        save.require(struct.unpack_from("<I", core, pos) == (save.type_id("WC_RES_" + key),),
                     "current resolution " + key)
    r = save.Reader(core, 35263425)
    save.require(r.read("i") == (7,), "Border Control version")
    votes = r.read("64i")
    key, _, winner = r.read("IIi")
    options = r.read("64i")
    save.require(key == save.type_id("WC_RES_BORDER_CONTROL") and winner == 0 and
                 r.read("iiI") == (1, 2, 0), "Mali wins Border Control")
    allowed = [r.read("I" * r.count()) for _ in range(64)]
    choices = r.read("64I")
    save.require(allowed[:8] == [tuple(range(8))] * 8 and
                 choices[:8] == tuple(range(8)) and options[:8] == (1,) * 8 and
                 votes[:8] == (2, 1, 1, 1, 1, 1, 1, 1), "Border Control voting")
    r = save.Reader(core, 35273037)
    heritage = save.type_id("WC_RES_HERITAGE_ORG")
    save.require(r.read("Ii") == (heritage, 7), "retained Heritage Organization")
    votes = r.read("64i")
    key, _, winner = r.read("IIi")
    options = r.read("64i")
    save.require(key == heritage and options[winner] == 1 and
                 r.read("iiI") == (1, 3, save.type_id("GREATWORKOBJECT_WRITING")),
                 "Heritage Organization outcome")
    allowed = [r.read("I" * r.count()) for _ in range(64)]
    choices = r.read("64I")
    save.require(allowed[:8] == [tuple(range(8))] * 8 and
                 choices[:8] == (5, 5, 0, 5, 0, 0, 3, 5) and
                 votes[:8] == (3, 1, 1, 1, 1, 1, 1, 1) and options[:8] == (1,) * 8,
                 "Heritage Organization voting")
    for event, key, turn in [("CULTUREVATE_CIVIC", "CIVIC_CONSERVATION", 194),
                             ("RESEARCH_TECH", "TECH_PRINTING", 139),
                             ("RESEARCH_TECH", "TECH_COMPUTERS", 209),
                             ("CULTUREVATE_CIVIC", "CIVIC_ENVIRONMENTALISM", 237)]:
        tag = save.type_id("GOSSIP_" + event)
        save.require(struct.pack("<IIiiiI", tag, tag, turn, 0, 6, save.type_id(key)) in core, key)
    save.require(struct.unpack_from("<IiIi", core, 4260478) ==
                 (save.type_id("POLICY_HERITAGE_TOURISM"), 4,
                  save.type_id("POLICY_SATELLITE_BROADCASTS"), 4), "final cards")

    # Each museum is immediately preceded by its Amphitheater.
    for offset, pair in [(3834307, (35, 6)), (3881716, (156, -1)), (4000582, (12, 18)), (4048554, (89, 90)),
                         (4120072, (43, 45)), (4143887, (69, 72)), (4191469, (57, 28))]:
        r = save.Reader(core, offset)
        save.require(r.read("Ii") == (save.type_id("BUILDING_AMPHITHEATER"), 2)
                     and [r.read("iii") for _ in pair] == [(10, 6, n) for n in pair],
                     "Amphitheater display")
    broadcast = save.type_id("BUILDING_BROADCAST_CENTER")
    for location, slots, plot, work in [(3830921, 3834383, 2971, 151), (4045216, 4048630, 3648, 154)]:
        save.require(struct.unpack_from("<Ih", core, location) == (broadcast, plot) and
                     struct.unpack_from("<Iiiii", core, slots) == (broadcast, 1, 10, 3, work),
                     "Joplin display")
    for n, key, owner, turn in [(35, "CERVANTES_1", 7, 147), (6, "QU_YUAN_1", 4, 83),
                                (12, "CHAUCER_1", 2, 105), (18, "SUN_TZU", 1, 118),
                                (151, "BABYLON_JOPLIN_1", 0, 235),
                                (154, "BABYLON_JOPLIN_2", 0, 240), (156, "WELLS_1", 0, 240)]:
        save.require(works[n] == (save.type_id("GREATWORK_" + key), owner, turn), key)
    for offset, name, kind, next_work in [(4288160, "SCOTT_JOPLIN", "MUSICIAN", "BABYLON_JOPLIN_3"),
                                           (4427160, "HG_WELLS", "WRITER", "WELLS_2")]:
        save.require(struct.unpack_from("<iIIi", core, offset - 4) ==
                     (1, save.type_id("GREAT_PERSON_INDIVIDUAL_" + name),
                      save.type_id("GREAT_PERSON_CLASS_" + kind), 0) and
                     all(k != save.type_id("GREATWORK_" + next_work) for k, _, _ in works),
                     name + " action charges and unpublished work")
    print("T239 regular Congress, earlier Writing bonus, T240 Joplin and Wells, zero charges")


def check_displays_2387(core, save, works):
    # Join the building locations to their ordered rows, including the
    # Bank's two wildcard slots. The Temple's relic slot remains empty.
    r = save.Reader(core, 4024514)
    for key, plot, slot, indices in [
        ("AMPHITHEATER", 2470, 6, (7, 47)), ("BANK", 2303, 4, (44, 46)),
        ("MUSEUM_ART", 2470, 0, (101, 125, 38)), ("TEMPLE", 2302, 5, (-1,)),
        ("CATHEDRAL", 2302, 2, (80,)), ("BROADCAST_CENTER", 2470, 3, (99,)),
    ]:
        h = save.type_id("BUILDING_" + key)
        save.require(struct.pack("<Ih", h, plot) in core[4021000:4021210] and
                     r.read("Ii") == (h, len(indices)) and
                     all(r.read("iii") == (10, slot, n) for n in indices), key)
    for n, key, owner, turn in [
        (7, "QU_YUAN_2", 4, 93), (47, "LI_BAI_2", 3, 173),
        (44, "BABYLON_CANTEMIR_1", 0, 172), (46, "BABYLON_CANTEMIR_2", 0, 173),
        (49, "BABYLON_CANTEMIR_3", 0, 174), (101, "KAUFFMAN_3", 0, 210),
        (125, "ANGUISSOLA_2", 5, 220), (38, "BEHZAD_3", 0, 156),
        (80, "REMBRANDT_3", 0, 193), (99, "MOZART_2", 0, 207),
    ]:
        save.require(works[n] == (save.type_id("GREATWORK_" + key), owner, turn), key)
    palace = save.type_id("BUILDING_PALACE")
    save.require(struct.unpack_from("<Ih", core, 3806625) == (palace, 3059)
                 and struct.unpack_from("<Iiiii", core, 3810169) == (palace, 1, 10, 4, 49),
                 "Cantemir in Niani")
    tag = save.type_id("GOSSIP_POLICY_ENACTED")
    news = [struct.unpack_from("<iiiI", core, m.end())
            for m in re.finditer(re.escape(struct.pack("<II", tag, tag)), core)]
    for key, turn in [("SATELLITE_BROADCASTS", 217), ("FUTURE_VICTORY_CULTURE", 242)]:
        policy = save.type_id("POLICY_" + key)
        save.require([event for event in news if event[1] == 0 and event[3] == policy]
                     == [(turn, 0, 6, policy)], key)
    print("Cantemir in the Bank and Palace, Satellite Broadcasts T217 and Hallyu T242")

def check_relics(core, save, ledger, works, relics, deals):
    martyr = "LOC_RELIGION_MARTYRED_APOSTLE"
    save.require(relics == [(0, 11, 1, 6, "LOC_RELIC_TRIBAL_VILLAGE"),
                            (19, 22, 7, 133, ""), (102, 1, 4, 212, martyr),
                            (126, 13, 4, 220, martyr), (132, 21, 4, 222, martyr)],
                 "global relics in creation order")
    save.require(struct.unpack_from("<IIIiii", core, 34716277) ==
                 (save.type_id("GREAT_PERSON_INDIVIDUAL_JOAN_OF_ARC"),
                  save.type_id("GREAT_PERSON_CLASS_GENERAL"), save.type_id("ERA_RENAISSANCE"),
                  240, 7, 132), "Joan of Arc recruitment")
    save.require([(m["turn"], m["seat"], 84*m["y"] + m["x"], m["extra"])
                  for m in ledger if m["serial"] == 1099] == [(132, 7, 3438, [(3872860004, 62)])],
                 "Joan arrival")
    save.require([(t, b) for t, a, _, b in deals if a == 0 and b == 4 and 220 <= t <= 225]
                 == [(224, 4), (225, 4), (225, 4), (225, 4)], "Mali deals with seat 4")
    save.require(works[51] == (save.type_id("GREATWORK_GRECO_1"), 0, 177), "Cathedral work")
    for location, plot, key, slots, kind, index in [
        (21540354, 3857, "TEMPLE", 21543620, 5, -1),
        (3925748, 3978, "TEMPLE", 3929218, 5, 19),
        (3830789, 2973, "TEMPLE", 3834267, 5, 126),
        (3830951, 2973, "CATHEDRAL", 3834287, 2, 51),
    ]:
        building = save.type_id("BUILDING_" + key)
        save.require(struct.unpack_from("<Ih", core, location) == (building, plot)
                     and struct.unpack_from("<Iiiii", core, slots) == (building, 1, 10, kind, index),
                     f"submitted {key} at {plot}")
    for offset, key in [(3830801, "AMPHITHEATER"), (3830855, "MUSEUM_ART")]:
        save.require(struct.unpack_from("<Ih", core, offset) ==
                     (save.type_id("BUILDING_" + key), 2971), key)
    print("Joan T132 at 3438 and global relics", relics)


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
    departures = [0] * 8
    supply = []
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
        save.require(visitors == tuple(v // (256 * 200 * 8) for v in influence),
                     "unexpected source allocation")
        extra_trade, _ = r.read("ii")
        save.require(extra_trade == (100 if owner == 0 else 0), "trade tourism modifier")
        supply.append(culture // 25600 - domestic)
        for seat, count in enumerate(visitors[:8]):
            departures[seat] += count
        distributed = 0
        for _ in range(r.count(200)):
            _, _, groups = r.read("iii")
            if groups:
                source, count = r.read("ii")
                save.require(groups == 1 and source == -1 and count > 0, "location visitors")
                distributed += count
        save.require(distributed == last == sum(visitors) - (7 if owner == 1 else 0),
                     "unexpected settlement vs live visitors")
        print("Seat, trade modifier, allocated, live, by source",
              owner, extra_trade, last, sum(visitors), visitors[:8])
        if owner == 1:
            save.require(influence[:8] == (23967997, 0, 2343628, 538560, 2083468, 481536,
                                            3309862, 2082254)
                         and visitors[:8] == (58, 0, 5, 1, 5, 1, 8, 5), "Babylon sources")
        if owner == 0:
            save.require(influence[:8] == (0, 39088305, 22331440, 20482366, 22147696,
                                            20381298, 20208560, 20249636)
                         and visitors[:8] == (0, 95, 54, 50, 54, 49, 49, 49)
                         and last == sum(visitors) == 400 and flags[:8] == (0,) + (1,) * 7
                         and estimates[:8] == (-1,) + (0,) * 7, "Mali dominance")
            print("Mali visitors, dominance and estimates", visitors[:8], flags[:8], estimates[:8])
    save.require(departures == supply, "domestic balances vs departures")
    save.require(struct.unpack_from("<II", core, 4260446) ==
                 (save.type_id("POLICY_ONLINE_COMMUNITIES"), 0), "Online Communities")
    for key in ("AMPHITHEATER", "MUSEUM_ART", "BROADCAST_CENTER"):
        entry = struct.pack("<Ih", save.type_id("BUILDING_" + key), 3142)
        save.require(core.count(entry) == 1, "unexpected Niani venue")


def check_partners(core, save):
    events = []
    maya = []
    late = []
    for key in ("DECLARED_FRIENDSHIP", "ALLIED", "TRADE_DEAL", "MAKE_DOW", "RECEIVE_DOW"):
        tag = struct.pack("<I", save.type_id("GOSSIP_" + key))
        for match in re.finditer(re.escape(tag * 2), core):
            turn, subject, version, partner = struct.unpack_from("<4i", core, match.end())
            if turn > 212 and (key == "ALLIED" or
                               (key == "DECLARED_FRIENDSHIP" and subject < partner)):
                late.append((turn, key, subject, partner))
            if key in ("MAKE_DOW", "RECEIVE_DOW"):
                save.require(11 not in (subject, partner), "Cahokia declaration gossip")
            if key == "ALLIED" and {subject, partner} == {6, 7}:
                maya.append((turn, subject, partner))
            if 0 in (subject, partner):
                save.require(version == 6, key)
                events.append((match.start(), turn, key, subject, partner))
    tag = struct.pack("<I", save.type_id("GOSSIP_CITY_STATE_INFLUENCE"))
    news = [struct.unpack_from("<4i", core, m.end()) for m in re.finditer(re.escape(tag * 2), core)]
    save.require([(t, a) for t, a, v, b in news if b == 11 and 88 <= t <= 190]
                 == [(88, 3), (175, 5), (182, 3), (182, 3)], "Cahokia influence gossip")
    save.require([(t, a, b) for t, k, a, b in late if k == "DECLARED_FRIENDSHIP"] == [
        (215, 6, 7), (217, 3, 5), (225, 2, 3), (225, 2, 7), (228, 0, 1), (229, 1, 2),
        (230, 1, 3), (230, 1, 5), (232, 3, 7), (236, 5, 7), (237, 5, 6), (240, 3, 6),
    ], "late friendship declarations")
    save.require([(t, a, b) for t, k, a, b in late if k == "ALLIED"] == [
        (217, 3, 5), (220, 6, 7), (231, 7, 2), (235, 1, 3), (236, 5, 7), (237, 5, 6),
        (240, 3, 6),
    ], "late alliances")
    save.require(maya == [(151, 6, 7), (184, 6, 7), (220, 6, 7)], "Maya alliances with seat 7")
    events.sort()
    friends = [(t, a, b) for _, t, k, a, b in events if k == "DECLARED_FRIENDSHIP"]
    dates = {1: (135, 166, 197, 228), 2: (73, 104), 3: (44, 75, 108),
             4: (116, 147, 178, 209), 5: (95,), 6: (59, 90), 7: (78, 109)}
    partners = (3, 6, 2, 5, 7)
    turns = (119, 150, 181, 212)
    launches = [(t, p) for p, times in dates.items() for t in times]
    launches += [(t, p) for t in turns[1:] for p in partners]
    save.require(friends == [(t, a, b) for t, p in sorted(launches, key=lambda x: x[0])
                             for a, b in [(0, p), (p, 0)]], "reciprocal friendship declarations")
    allies = []
    for index, (pos, turn, key, a, b) in enumerate(events):
        if key == "ALLIED":
            allies.append((turn, a, b))
            save.require(events[index + 1] == (pos + 24, turn, "TRADE_DEAL", b, a),
                         "alliance recipient before deal sender")
        if {a, b} == {0, 3}:
            save.require(key not in ("MAKE_DOW", "RECEIVE_DOW"), "Mali and Egypt at war")
            if turn == 44:
                save.require(key == "DECLARED_FRIENDSHIP", "extra deal on T44")
    save.require(allies == [(t, p, 0) for t in turns for p in partners], "Mali alliances")
    print("Mali friendship declarations", len(friends), "alliances", allies)
    # Same slot and serial as the route's unit. The map layer also lists
    # this unit at (35, 36) in the submission.
    save.require(struct.unpack_from("<iiiI16xii", core, 4325080) ==
                 (8, 28, 8388616, save.type_id("UNIT_TRADER"), 35, 36) and
                 struct.unpack_from("<4i", core, 3347928) == (3059, 1, 65536, 8388616),
                 "route 115 trader at Niani")
    save.require(struct.unpack_from("<iiiI16xii", core, 12031669) ==
                 (8, 28, 917512, save.type_id("UNIT_TRADER"), 50, 45) and
                 struct.unpack_from("<4i", core, 3348184) == (3830, 1, 65539, 917512),
                 "Egyptian Trader at the destination of route 115")


def check_cursors(core, save, edges):
    interrupted = []
    for route, turn, i, path, active in sorted(edges):
        last = len(path) - 1
        index, outward = struct.unpack_from("<iB", core, i + 117 + len(path) * 4)
        trader, = struct.unpack_from("<i", core, i - 28)
        if route == 141:
            save.require(active and (turn, trader) == (210, 1769484), "route 111 Trader reused")
        if active:
            step = (243 - turn) % (2 * last)
            save.require((index, outward) == (last - abs(step - last), int(0 < step <= last)),
                         "active route cursor " + str(route))
        elif index or outward:
            interrupted.append((route, turn, trader, index, outward))
        if route == 38:
            save.require(struct.unpack_from("<HHI", core, i - 8) == (3, 2, 327684) and path ==
                         (3059, 3143, 3144, 3229, 3230, 3314, 3399, 3482, 3566, 3649),
                         "Niani route to Egyptian Akhetaten")
        if route == 115:
            save.require(struct.unpack_from("<HHI", core, i - 8) == (3, 2, 65536) and path ==
                         (3059, 3060, 3144, 3229, 3230, 3231, 3232, 3316, 3401, 3485, 3570,
                          3654, 3739, 3823, 3824, 3825, 3826, 3827, 3828, 3829, 3830),
                         "Niani route to Egypt")
        if route in (85, 86, 94, 97, 102):
            save.require([struct.unpack_from("<Ii", core, i + offset) for offset in (20, 72)]
                         == [(save.type_id("YIELD_GOLD"), x) for x in (1024, 512)],
                         "Economic route vectors")
    save.require(interrupted == [(38, 99, 1245192, 3, 1), (41, 103, 1245192, 9, 0),
                                 (111, 175, 1769484, 11, 1), (115, 183, 8388616, 20, 1)],
                 "Mali removals away from home")
    for unit, amount in ((1245192, 0), (1769484, 1)):
        save.require(core.count(struct.pack("<iI", unit, save.type_id("UNIT_TRADER"))) == amount,
                     "Cahokia route Trader serial " + str(unit))
    print("Interrupted route, start, Trader, cursor, outward", interrupted)

def check_espionage(core, save):
    def op(key):
        return save.type_id("UNITOPERATION_SPY_" + key)

    choices = ("DISRUPT_ROCKETRY", "GREAT_WORK_HEIST", "RECRUIT_PARTISANS",
               "SABOTAGE_PRODUCTION", "SIPHON_FUNDS", "STEAL_TECH_BOOST",
               "FABRICATE_SCANDAL", "FOMENT_UNREST", "NEUTRALIZE_GOVERNOR", "BREACH_DAM")
    r = save.Reader(core, 35262053)
    save.require(r.read("i") == (7,) and r.read("64i")[:8] == (1,) * 8, "Pact votes")
    key, _, winner = r.read("IIi")
    save.require(key == save.type_id("WC_RES_ESPIONAGE_PACT") and winner == 1
                 and r.read("64i")[:8] == (2,) + (1,) * 7 and r.read("ii") == (1, 3),
                 "Pact option A")
    r.read("I")
    allowed = [r.read("I" * r.count()) for _ in range(64)]
    ballots = [choices[i] for i in (8, 1, 2, 6, 6, 3, 9, 5)]
    save.require(allowed[:8] == [tuple(map(op, choices))] * 8 and
                 r.read("64I")[:8] == tuple(map(op, ballots)), "Pact targets")
    print("T239 Pact choices, B then seven A", ballots)

    r = save.Reader(core, 35264993 - 260)
    save.require(r.read("i") == (7,) and r.read("64i")[:8] == (1, 3, 6, 10, 3, 11, 11, 9)
                 and r.read("I")[0] == save.type_id("WC_RES_DIPLOVICTORY"), "Victory votes")
    r.read("Ii")
    save.require(r.read("64i")[:8] == (1,) * 7 + (2,) and r.read("iii") == (1, 2, 6),
                 "Victory result")
    allowed = [r.read("I" * r.count()) for _ in range(64)]
    save.require(allowed[:8] == [tuple(range(8))] * 8 and
                 r.read("64I")[:8] == (*range(7), 0), "Victory targets")

    # v17 mission history stores the initial and escape results separately.
    history = []
    for seat, offset, rows in [
        (1, 7442193, [(15, 4, 0, 2974, 178, 3, -1, 1, 0),
                      (22, 8, 6, 3115, 208, 5, -1, 2, -1),
                      (34, 8, 6, 3115, 231, 5, -1, 2, -1)]),
        (4, 14223660, [(32, 4, 0, 2974, 153, 4, 0, 1, 2120),
                       (13, 4, 0, 2974, 182, 2, 0, 1, 0),
                       (9, 1, 0, 3142, 194, 4, 1, 1, 27),
                       (12, 4, 0, 2974, 221, 4, 0, 1, 6752)]),
        (6, 18828979, [(24, 8, 1, 1358, 188, 4, 1, 2, -1)]),
    ]:
        r = save.Reader(core, offset - 4)
        save.require(r.count() == len(rows), "history length")
        for citizen, index, *result in rows:
            history.append(r.offset)
            save.require(r.read("iiII7i") == (17, citizen, op(choices[index]), 65536, *result),
                         "spy history seat " + str(seat))
            print("Spy, citizen, operation, host, plot, turn, result, escape, level, loot",
                  seat, citizen, choices[index], *result)
    # Look for additional v17 histories, including interceptions and
    # completed guard orders. Live unit bonus lists have a different layout.
    operations = {op(k) for k in (*choices, "COUNTERSPY", "LISTENING_POST", "GAIN_SOURCES")}
    records = [m.start() for m in re.finditer(re.escape(struct.pack("<i", 17)), core)
               if struct.unpack_from("<I", core, m.start() + 8)[0] in operations]
    save.require(records == history, "additional operation history")
    for offset, seat, citizen in [(4265365, 4, 9), (7442125, 6, 24)]:
        save.require(struct.unpack_from("<iiI4i", core, offset) ==
                     (17, seat, save.type_id("UNIT_SPY"), citizen, 1, -1, 0),
                     "captor record")
    for offset, citizen, xp in [(14223592, 9, 0), (18828911, 24, 15)]:
        save.require(struct.unpack_from("<iI7i", core, offset) ==
                     (17, save.type_id("UNIT_SPY"), citizen, 1, xp, -1, -9999, -9999, -1),
                     "off-map prisoner")

    save.require(struct.unpack_from("<II", core, 7439259) ==
                 (save.type_id("POLICY_MACHIAVELLIANISM"), 2), "Babylon policy slot")
    timers = (choices[0], "GAIN_SOURCES", *choices[1:])
    # The unit component starts after a variable-length name and list
    # of promotions. Anchor its last bonus at the Pact and check the
    # complete vector length before consuming any operation fields.
    units = {}
    tag = struct.pack("<I", save.type_id("UNIT_SPY"))
    pact = struct.pack("<iI?i", 7, op("FABRICATE_SCANDAL"), True, 2)
    for match in re.finditer(re.escape(tag), core):
        unit = match.start() - 4
        if struct.unpack_from("<i", core, unit - 4) != (28,):
            continue
        bonus = core.index(pact, unit + 5100, unit + 5600)
        save.require(any(struct.unpack_from("<ii", core, bonus - 8 - 13 * (n - 1)) == (7, n)
                         for n in range(1, 8)), "unit espionage v7")
        r = save.Reader(core, bonus + len(pact))
        owner, = struct.unpack_from("<i", core, unit + 36)
        expected = timers if owner == 1 else ()
        save.require([r.read("iIi") for _ in range(r.count())] ==
                     [(7, op(k), 25) for k in expected], "unit timer list")
        units[unit] = r.offset
    active = {unit: pos for unit, pos in units.items()
              if struct.unpack_from("<ii", core, pos) != (-1, 0)}
    save.require(len(units) == 19 and active == {7548600: 7554163, 7483980: 7489636,
                                                14259645: 14265081}, "active spy roster")
    for seat, unit, xp, plot, index, start, end, level, peak in [
        (1, 7548600, 7551430, 2974, 4, 238, 246, 1, -9656),
        (1, 7483980, 7486818, 3056, 3, 239, 247, 2, 0),
        (4, 14259645, 14262475, 2974, 4, 242, 250, 1, 0),
    ]:
        offset = active[unit]
        operation = op(choices[index])
        x, y, _, owner = struct.unpack_from("<4i", core, unit + 24)
        save.require(struct.unpack_from("<I", core, unit + 4) == (save.type_id("UNIT_SPY"),)
                     and x + 84 * y == plot and owner == seat
                     and struct.unpack_from("<IBBii", core, xp) == (7, 0, 0, 15 * (level - 1), level),
                     "agent and level")
        flags = struct.iter_unpack("<IB", core[xp + 30:xp + 30 + 145 * 5])
        save.require([h for h, active in flags if active] ==
                     ([save.type_id("PROMOTION_SPY_SEDUCTION")] if level == 2 else []),
                     "active spy promotions")
        save.require(struct.unpack_from("<Ii", core, offset) == (operation, end)
                     and struct.unpack_from("<i", core, offset + 50) == (peak,)
                     and struct.unpack_from("<iiIiiii", core, offset + 66) ==
                     (1, 1, operation, 2, -1, 0, start), "active spy operation")
        print("Agent seat, level, plot, order, start, deadline, peak", seat, level,
              plot, choices[index], start, end, -peak)


def check_incidents(core, save):
    # The global v16 grievance vector retains dispatch order across players.
    r = save.Reader(core, 35157342)
    ledger = []
    for _ in range(r.count()):
        version, victim, actor, amount, turn = r.read("5i")
        key, arg = r.string(), r.string()
        save.require(version == 16 and key.startswith("LOC_DIPLO_GRIEVANCE_LOG_"), "incident")
        ledger.append((turn, actor, victim, amount, key.removeprefix("LOC_DIPLO_GRIEVANCE_LOG_"), arg))
    save.require([row for row in ledger if row[0] == 172] == [
        (172, 6, seat, 100, "CITY_STATE_RAZED", "LOC_CITY_NAME_LA_VENTA")
        for seat in [*range(6), *range(7, 17), 18, 19, 62, 63]
    ], "La Venta listeners")
    save.require([row for row in ledger if row[0] == 71 and row[1] == 6] ==
                 [(71, 6, 1, 50, "CITY_STATE_CONQUERED", "LOC_CITY_NAME_WOLIN")],
                 "Wolin occupation")
    save.require([(turn, victim) for turn, actor, victim, amount, reason, arg in ledger
                  if actor == 4 and reason == "DENOUNCED" and turn >= 230] ==
                 [(230, 5), (235, 3), (237, 7), (238, 6)], "Norwegian denouncements")
    check_maya_opinions(core, save)
    check_final_opinions(core, save)
    wars = [row for row in ledger if "WAR_DECLARED" in row[4] and row[0] >= 79]
    france = "LOC_CIVILIZATION_FRANCE_NAME"
    venta = "LOC_CIVILIZATION_LA_VENTA_NAME"
    norway = "LOC_CIVILIZATION_NORWAY_NAME"
    babylon = "LOC_CIVILIZATION_BABYLON_STK_NAME"
    save.require(wars == [
        (79, 6, 1, 150, "WAR_DECLARED", ""),
        (115, 4, 0, 37, "WAR_DECLARED_FRIEND", france),
        (115, 4, 2, 150, "WAR_DECLARED", ""),
        (146, 6, 1, 100, "CITY_STATE_WAR_DECLARED", venta),
        (146, 6, 14, 150, "CITY_STATE_WAR_DECLARED", venta),
        (153, 2, 0, 25, "WAR_DECLARED_FRIEND", norway),
        (153, 2, 4, 100, "WAR_DECLARED", ""),
        (153, 1, 0, 25, "WAR_DECLARED_FRIEND", norway),
        (153, 1, 4, 100, "WAR_DECLARED", ""),
        (182, 6, 0, 9, "WAR_DECLARED_FRIEND", babylon),
        (182, 6, 1, 150, "WAR_DECLARED", ""),
        (182, 6, 2, 9, "WAR_DECLARED_FRIEND", babylon),
    ], "declaration grievance order")
    save.require([row for row in ledger if row[1:3] == (4, 0) and row[0] >= 153] ==
                 [(t, 4, 0, amount, "PROMISE_BROKEN", "")
                  for t, amount in [(182, 100), (194, 50), (221, 100)]], "Norwegian breaches")

    spy = save.type_id("PROMISE_DONT_SPY_ON_ME")
    settle = save.type_id("PROMISE_DONT_SETTLE_NEAR_ME")
    # Mali's list of incursions and map of last answers. Last answers
    # retain only the turn, not the original acceptance or breach flags.
    r = save.Reader(core, 4213424)
    save.require(r.read("3iIi2iIii") == (4, 1, 2, spy, 2, 194, 221, settle, 1, 195),
                 "Norwegian incursions")
    save.require(r.read("4i") == (1, 4, 1, 2), "last answers")
    for kind in (spy, settle):
        save.require(r.read("I4i") == (kind, 50, 209, 0, -1), "answer turn")
    r = save.Reader(core, 4209274)
    save.require(r.count() == 64 and r.read("64i") == (-1,) * 4 + (222,) + (-1,) * 59,
                 "last promise breach notification")
    r = save.Reader(core, 4202297 - 36)
    save.require(r.read("8i") == (-17 * 256, -18 * 256, -18 * 256, 0, 0, 15, 7, 256)
                 and r.string() == "LOC_TOOLTIP_SAMPLE_DIPLOMACY_ESPIONAGE", "spy opinion")
    print("Norwegian espionage incursions T194/221, last answer T209, breach reported T222")


def check_maya_opinions(core, save):
    # Maya's v13 opinion records are grouped by the subject's seat.
    r = save.Reader(core, 18764976)
    save.require(r.count() == 64, "Maya opinion seats")
    effects = ["DECLARED_FRIENDHIP_With_FRIEND", "ALLIED_WITH_FRIEND", "DENOUNCED_FRIEND"]
    observed = []
    for seat in range(8):
        scores = {}
        for _ in range(r.count()):
            _, version, _, value, *_ = r.read("iiB8i")
            key = r.string().removeprefix("LOC_TOOLTIP_SAMPLE_DIPLOMACY_")
            r.read("i")
            save.require(version == 13, "Maya opinion version")
            if key in effects and value:
                save.require(value % 256 == 0, key)
                scores[key] = value // 256
        observed.append(tuple(scores.get(key, 0) for key in effects))
    save.require(observed == [(0, 0, 0), (8, 7, 0), (6, 6, 0), (5, 2, 0),
                              (0, 0, -8), (6, 8, 0), (0, 0, 0), (8, 7, 0)],
                 "Maya third-party effects")
    print("Maya shared friendships, alliances and denounced friends by seat", observed)


def check_final_opinions(core, save):
    # v13 groups modifiers by subject, then stores three warmonger fields
    # and the 64 directed trade values. Keep absence distinct from zero.
    offsets = (4196690, 7385132, 10065487, 11930805, 14185336, 16158501, 18764976, 21710103)
    observed = []
    shared = []
    meetings = []
    borders = []
    for owner, offset in enumerate(offsets):
        r = save.Reader(core, offset)
        save.require(r.count() == 64, "opinion seats")
        scores = {}
        for seat in range(64):
            for _ in range(r.count()):
                _, version, active, *fields = r.read("iiB8i")
                key = r.string()
                r.read("i")
                save.require(version == 13, "opinion version")
                if owner != seat and max(owner, seat) < 8 and min(owner, seat) == 0:
                    if key == "LOC_DIPLO_MODIFIER_HAD_FRIENDLY_MEETING":
                        save.require(fields[0] == 2 * 256, "friendly meeting score")
                        meetings.append((owner, seat))
                    if key == "LOC_DIPLO_MODIFIER_OPEN_BORDERS":
                        save.require(fields[0] == (3 * 256 if max(owner, seat) in (1, 4) else 0),
                                     "open borders score")
                        borders.append((owner, seat))
                if key == "LOC_DIPLO_MODIFIER_SHARED_RELIGION":
                    save.require(fields[:3] == [active * 1280, 1280, 1280] and fields[5] == 0,
                                 "accepted conversion score")
                    shared.append((owner, seat, active))
                if key == "LOC_TOOLTIP_SAMPLE_DIPLOMACY_ONE_SIDED_TRADES":
                    save.require(not active and fields[5] == 2, "trade recovery")
                    scores[seat] = (fields[0], fields[1], fields[6])
        save.require(r.read("3i") == (-1, 0, 256), "warmonger scratch")
        ledger = r.read("64i")
        if owner == 0:
            save.require(ledger[:8] == (0, 0, 0, 0, 0, 0, 0, 15), "Mali credits")
            save.require([scores[i] for i in range(1, 8)] ==
                         [(v * 256, 10 * 256, t) for v, t in
                          [(4, 0), (7, 1), (7, 1), (8, 0), (8, 0), (8, 0), (8, 0)]],
                         "Mali one-sided opinions")
        else:
            observed.append((ledger[0], scores.get(0)))
    save.require(observed == [(100, None)] * 6 + [(100, (0, 256, 2))], "counterpart credits")
    print("Mali trade values and counterpart opinion entries", observed)
    save.require(meetings == [(0, i) for i in range(1, 7)] + [(1, 0), (2, 0), (6, 0)],
                 "friendly meetings with Mali")
    save.require(borders == [(0, i) for i in range(1, 8)] + [(i, 0) for i in range(1, 8)],
                 "open borders with Mali")
    save.require(shared == [(0, 2, 0), (0, 6, 1), (3, 6, 1), (5, 4, 1), (5, 7, 0)],
                 "accepted conversions")
    founders = {0xffffffff: 0}
    for pos, name, seat, turn in [(3784048, "ORTHODOXY", 4, 25), (3784119, "SHINTO", 1, 36),
                                   (3784190, "BUDDHISM", 6, 42), (3784265, "CATHOLICISM", 2, 48),
                                   (3784336, "ISLAM", 7, 49)]:
        key = save.type_id("RELIGION_" + name)
        save.require(struct.unpack_from("<Iii", core, pos) == (key, seat, turn), name)
        founders[key] = seat
    # Each city v5 religion block stores the majority before the follower list.
    # Check local city IDs in both copies before comparing in slot order.
    for start, end, expected in [
        (3784500, 4196690, [6, 6, 6, 6, 6, 6, 1, 0, 6, 2, 6, 2, 6, 0, 1, 2, 6]),
        (11670000, 11930805, [6, 6, 6, 6, 6, 6, 2, 6, 6, 6, 6]),
        (15884000, 16158501, [4, 4, 4, 7, 7, 4, 7, 4, 7, 7, 4]),
    ]:
        rows = []
        for m in re.finditer(b"LOC_CITY_NAME_", core[start:end]):
            name = start + m.start()
            gap = {3784500: 1401, 11670000: 1123, 15884000: 2515 if len(rows) < 7 else 2315}[start]
            city, copy = struct.unpack_from("<i24xi", core, name - gap)
            save.require(city == copy and city % 65536 == len(rows), "city slot")
            matches = []
            for pos in range(name + 5000, name + 7200):
                version, key, count, first = struct.unpack_from("<iIii", core, pos)
                if version == first == 5 and key in founders and 0 < count <= 6:
                    matches.append(founders[key])
            save.require(len(matches) == 1, "city religion")
            rows.append(matches[0])
        save.require(rows == expected, "majority founders")
    print("Accepted conversion opinions by owner, founder and active flag", shared)
