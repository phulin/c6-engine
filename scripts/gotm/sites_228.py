"""Join the American district placement sequence to city histories."""

import re
import struct


def preserve_triggers(save, core, pair, snapshot):
    # Player::CultureBombTrigger v45 stores the Building, District and
    # Improvement hashes followed by the capture-owned-territory flag.
    row = struct.pack("<IiIiB", 45, -1, save.type_id("DISTRICT_PRESERVE"), -1, 0)
    count = core.count(row)
    save.require(count == pair["seat"]["players"], "unexpected Preserve trigger count")
    pair.setdefault("preserve_triggers", {})[snapshot] = count


def opening_sites(save, core, pair):
    preserve_triggers(save, core, pair, "finish")
    # District::Instance v15. The serial orders placements (including
    # unfinished sites). Join its saved cost to the first city count step.
    rows = []
    for city in pair["cities"][:8]:
        entity, = (e for e in pair["city_entities"] if e["uid"] == city["uid"])
        counts = entity["DistrictsConstructed"]
        center = dict(plot=city["plot"], type="DISTRICT_CITY_CENTER")
        sites = [center] + city["districts"]
        if city["plot"] == 2578:
            # The city count includes the internal wonder district on
            # placement. Without it, the later Holy Site takes this slot.
            sites.insert(4, dict(plot=2660, type="DISTRICT_WONDER"))
        for n, district in enumerate(sites, 1):
            turn = min(int(t) for t, count in counts.items() if count >= n)
            if turn > 110:
                break
            y, x = divmod(district["plot"], pair["start"]["width"])
            key = struct.pack("<4I", x, y, city["id"], save.type_id(district["type"]))
            save.require(core.count(key) == 1, "ambiguous district site")
            start = core.index(key) - 8
            version, uid = save.Reader(core, start).read("II")
            cost, complete = save.Reader(core, start + 40).read("ii")
            save.require(version == 15 and complete == 1 and (cost > 0) == (n > 1),
                         "unexpected opening district")
            rows.append((uid >> 16, turn, district["plot"], cost))
    rows.sort()
    save.require([row[0] for row in rows] == list(range(1, 31)) and
                 [row[1] for row in rows] == sorted(row[1] for row in rows),
                 "district serials disagree with opening counts")
    pair["opening_sites"] = [row[1:] for row in rows]

    # v8 moments record the two levies and the high adjacency district.
    # City names distinguish them from unlocated strategic-unit moments.
    def moment(offset, serial, kind, extra, city="", player=0):
        r = save.Reader(core, offset)
        version, key, turn, x, y, seat, index, _, _ = r.read("iIiiiiiBI")
        save.require((version, key, seat, index) ==
                     (8, save.type_id("MOMENT_" + kind), player, serial), "bad moment")
        data = dict(r.read("II") for _ in range(r.count()))
        expected = {save.type_id("MOMENT_DATA_" + k) if isinstance(k, str) else k: v
                    for k, v in extra.items()}
        save.require(data == expected and r.string() == city, "bad moment data")
        _, _, points = r.read("3i")
        site = y * pair["start"]["width"] + x if x >= 0 and y >= 0 else None
        return [turn, site, points]

    civic = moment(31420875, 426, "CIVIC_CULTURVATED_IN_ERA_FIRST",
                   dict(PLAYER_ERA=save.type_id("ERA_MEDIEVAL"), CIVIC=15))
    circle = moment(31420944, 427, "WORLD_CIRCUMNAVIGATED_FIRST_IN_WORLD", {})
    save.require(civic == [76, None, 1] and circle == [76, 1429, 5] and
                 pair["turns"][76]["era"] - pair["turns"][75]["era"] == civic[2] + circle[2],
                 "unexpected turn 76 moments")
    pair["circumnavigation"] = circle

    iron = moment(31424266, 469, "UNIT_CREATED_FIRST_REQUIRING_STRATEGIC",
                  dict(UNIT=33, RESOURCE=43))
    vatican = moment(31424335, 470, "PLAYER_LEVIED_MILITARY",
                     dict(CITY_STATE_PLAYER=15), "LOC_CITY_NAME_VATICAN_CITY")
    suzerain = moment(31426653, 500, "PLAYER_GAVE_ENVOY_BECAME_SUZERAIN_FIRST_IN_WORLD",
                      dict(CITY_STATE_PLAYER=12))
    singapore = moment(31426714, 501, "PLAYER_LEVIED_MILITARY",
                       dict(CITY_STATE_PLAYER=12), "LOC_CITY_NAME_SINGAPORE")
    hub = moment(31427613, 513, "DISTRICT_CONSTRUCTED_HIGH_ADJACENCY_COMMERCIAL_HUB",
                 dict(DISTRICT=6), "LOC_CITY_NAME_BOSTON")
    for t, events in [(79, [iron, vatican]), (82, [suzerain, singapore]), (83, [hub])]:
        gain = pair["turns"][t]["era"] - pair["turns"][t - 1]["era"]
        save.require(all(row[0] == t for row in events) and
                     sum(row[2] for row in events) == gain, "inconsistent era score")
    save.require(hub[1] == rows[9][2] and [hub[0], 1] in pair["graphs"]["TOTALDISTRICTSBUILT"],
                 "bad Hub completion")
    pair["boston_hub"] = hub

    # Earlier foreign firsts establish the world priority independently
    # of the American score. Other discoveries need not be firsts.
    first = "TECH_RESEARCHED_IN_ERA_FIRST"
    data = dict(PLAYER_ERA=save.type_id("ERA_MEDIEVAL"), TECHNOLOGY=20)
    earlier = []
    for offset, serial, seat in [(31416400, 368, 1), (31422279, 443, 7), (31427329, 509, 4)]:
        kind = first + "_IN_WORLD" if serial == 368 else first
        turn, _, score = moment(offset, serial, kind, data, player=seat)
        save.require(score == 1 + (serial == 368) and turn < 84, "bad foreign priority")
        earlier.append([seat, turn])
    turn, _, score = moment(31428394, 523, first, data)
    save.require(turn == 84 and score == pair["turns"][84]["era"] - pair["turns"][83]["era"],
                 "bad technology moment")
    pair["apprenticeship"] = dict(turn=turn, earlier=earlier, points=score)

    golden = moment(31433489, 585, "GAME_ERA_STARTED_WITH_GOLDEN_AGE", dict(PLAYER_ERA=2))
    city = "LOC_CITY_NAME_CINCINNATI"
    volcano = moment(31433977, 593, "CITY_BUILT_NEAR_VOLCANO", {0x49a17d1: 52}, city)
    mine = moment(31437178, 636, "IMPROVEMENT_CONSTRUCTED_ON_DISASTER_YIELD_TILE_FIRST",
                  dict(IMPROVEMENT=2), city)
    save.require(golden == [88, None, 0] and volcano[0] == 88 and
                 volcano[1] == rows[16][2] and mine[0] == 91 and
                 pair["end"]["plots"][mine[1]]["im"] == "IMPROVEMENT_MINE",
                 "bad Cincinnati timeline")
    pair["cincinnati"] = dict(golden=golden, volcano=volcano, mine=mine)

    # Multiple major players found the same four-tile feature. The
    # moments identify the feature, not the revealing tile or unit.
    discoveries = []
    for offset, serial, seat in [(31397236, 107, 7), (31398622, 127, 3),
                                 (31436400, 625, 1), (31437263, 637, 0)]:
        kind = "FIND_NATURAL_WONDER" + ("_FIRST_IN_WORLD" if not discoveries else "")
        turn, _, points = moment(offset, serial, kind, dict(FEATURE=13), player=seat)
        discoveries.append([turn, seat, points])
    merchant = moment(31437094, 635, "GREAT_PERSON_CREATED_GAME_ERA",
                      dict(GREAT_PERSON_INDIVIDUAL=78), "LOC_CITY_NAME_BALTIMORE")
    for offset, turn, kind, skip, payload in [
        (31800078, 91, "FIND_NATURAL_WONDER", 0, "FEATURE_PANTANAL"),
        (31799918, 91, "GREATPERSON_CREATED", 8, "GREAT_PERSON_INDIVIDUAL_MARCO_POLO"),
        (31801547, 93, "CONSTRUCT_DISTRICT", 4, "DISTRICT_INDUSTRIAL_ZONE"),
    ]:
        key = save.type_id("GOSSIP_" + kind)
        head = save.Reader(core, offset).read("5I")
        save.require(head == (key, key, turn, 0, 6), "bad American gossip")
        save.require(struct.unpack_from("<I", core, offset + 20 + skip)[0] == save.type_id(payload),
                     "bad American gossip payload")
    save.require(merchant[1] == rows[1][2] and
                 struct.unpack_from("<I", core, 31801547 + 20)[0] == pair["cities"][1]["id"],
                 "bad Baltimore location")
    pair["pantanal"] = discoveries
    pair["marco_polo"] = merchant
    everest = []
    for offset, serial, seat in [(31390122, 4, 4), (31436217, 622, 1),
                                 (31436278, 623, 3), (31451874, 825, 0)]:
        kind = "FIND_NATURAL_WONDER" + ("_FIRST_IN_WORLD" if not everest else "")
        turn, _, points = moment(offset, serial, kind, dict(FEATURE=10), player=seat)
        everest.append([turn, seat, points])
    key = save.type_id("GOSSIP_FIND_NATURAL_WONDER")
    save.require(save.Reader(core, 31805639).read("6I") ==
                 (key, key, 104, 0, 6, save.type_id("FEATURE_EVEREST")), "bad Everest discovery")
    pair["everest"] = everest
    first = "DISTRICT_CONSTRUCTED_HIGH_ADJACENCY_"
    holy = moment(31458708, 913, first + "HOLY_SITE", dict(DISTRICT=1), "LOC_CITY_NAME_ST_LOUIS")
    theater = moment(31458791, 914, first + "THEATER_SQUARE", dict(DISTRICT=8),
                     "LOC_CITY_NAME_PHILADELPHIA")
    save.require(holy == [109, rows[22][2], 3] and theater == [109, rows[23][2], 3]
                 and [109, 2] in pair["graphs"]["TOTALDISTRICTSBUILT"]
                 and pair["turns"][109]["era"] - pair["turns"][108]["era"] == holy[2] + theater[2],
                 "unexpected high adjacency moments")
    cairo = moment(31412014, 311, "CITY_SIZE_SMALL_FIRST_IN_WORLD", {},
                   "LOC_CITY_NAME_CAIRO", player=1)
    save.require(cairo == [58, None, 2], "unexpected size ten world first")
    growth = moment(31462976, 969, "CITY_SIZE_SMALL_FIRST", {}, "LOC_CITY_NAME_WASHINGTON")
    industry = moment(31463053, 970, first + "INDUSTRIAL_ZONE", dict(DISTRICT=9),
                      "LOC_CITY_NAME_BOSTON")
    save.require(growth == [113, None, 1] and industry == [113, rows[29][2], 3]
                 and [113, 1] in pair["graphs"]["TOTALDISTRICTSBUILT"]
                 and pair["turns"][113]["era"] - pair["turns"][112]["era"] == growth[2] + industry[2],
                 "unexpected Boston industry")
    pair["boston_industry"] = industry
    engineer = moment(31465610, 1004, "GREAT_PERSON_CREATED_GAME_ERA",
                      dict(GREAT_PERSON_INDIVIDUAL=194), "LOC_CITY_NAME_BOSTON")
    save.require(engineer == [115, rows[8][2], 1], "bad engineer spawn")
    pair["imhotep"] = engineer
    key = save.type_id("GOSSIP_CULTUREVATE_CIVIC")
    save.require(save.Reader(core, 31810053).read("6I") ==
                 (key, key, 117, 0, 6, save.type_id("CIVIC_MERCANTILISM")), "bad mill unlock")
    save.require(save.Reader(core, 31812591).read("6I") ==
                 (key, key, 125, 0, 6, save.type_id("CIVIC_NATURAL_HISTORY")),
                 "bad site unlock")
    for offset, serial, turn, plot, seat in ((31403825, 198, 40, 1667, 3),
                                            (31406275, 231, 46, 1837, 3),
                                            (31412780, 321, 62, 2089, 2)):
        battle = moment(offset, serial, "BATTLE_FOUGHT",
                        dict(PLAYER_ERA=1, TARGET_PLAYER=63, TARGET_PLAYER_ERA=1), player=seat)
        save.require(battle == [turn, plot, 0], "unexpected battle")
    key = save.type_id("GOSSIP_TRADE_DEAL")
    gold = dict(pair["graphs"]["TOTALGOLD"])
    save.require(gold[114] == 127 + 114 / 256 and gold[115] == 391 + 241 / 256
                 and struct.pack("<5I", key, key, 114, 0, 6) not in core,
                 "unexpected Grove funding history")
    wonders(save, core, pair, moment)
    recruitment(save, core, pair)
    first_specialties(save, core, pair)
    campus = moment(31473577, 1108, first + "CAMPUS", dict(DISTRICT=2), "LOC_CITY_NAME_BOSTON")
    james = moment(31473818, 1111, "GREAT_PERSON_CREATED_GAME_ERA",
                   dict(GREAT_PERSON_INDIVIDUAL=40), "LOC_CITY_NAME_BOSTON")
    boston = pair["cities"][3]
    site, = (d for d in boston["districts"] if d["type"] == "DISTRICT_CAMPUS")
    key = struct.pack("<4I", site["x"], site["y"], boston["id"], save.type_id(site["type"]))
    save.require(core.count(key) == 1, "ambiguous second Campus")
    r = save.Reader(core, core.index(key) - 8)
    version, uid, cost, completed = r.read("II32xII")
    save.require((version, uid >> 16, completed) == (15, 35, 1) and
                 campus == [124, site["plot"], 3] and james == [124, boston["plot"], 1] and
                 pair["recruitment"][4]["person"] == "james_of_st_george" and
                 pair["recruitment"][4]["turn"] == james[0] and
                 [124, 1] in pair["graphs"]["TOTALDISTRICTSBUILT"], "bad second Campus")
    pair["boston_campus"] = dict(moment=campus, james=james, cost=cost)
    first_sea = moment(31395912, 87, "UNIT_CREATED_FIRST_DOMAIN_SEA_IN_WORLD",
                       dict(UNIT=129, PLAYER_ERA=0), player=5)
    sea = moment(31474809, 1123, "UNIT_CREATED_FIRST_DOMAIN_SEA", dict(UNIT=10, PLAYER_ERA=4))
    gold = moment(31474878, 1124, "GREAT_PERSON_CREATED_PATRONAGE_GOLD_OVER_HALF",
                  dict(GREAT_PERSON_INDIVIDUAL=5), "LOC_CITY_NAME_CHICAGO")
    save.require(first_sea == [24, None, 3] and sea == [126, None, 2] and
                 gold == [126, pair["cities"][10]["plot"], 3] and
                 pair["recruitment"][5]["turn"] == sea[0], "unexpected naval recruitment")

    # First mentions in the v0 summary repository preserve cross-city order.
    # Each building occurs once in its city's lifetime counter. Check the
    # opening-count steps independently before attributing these keys to 126.
    index = {city["uid"]: city for city in pair["city_entities"] if city["owner"] == 0}
    sequence = []
    reader = save.Reader(core, 33373598)
    for n in range(6):
        key = reader.string()
        uid, _, numeric, count, _ = reader.read("iiBii")
        item = reader.string()
        save.require(numeric == count == 1, "repeated completion")
        if n == 3:
            save.require((key, uid, item) == ("UnitsTrainedByType", 1, "UNIT_GREAT_ADMIRAL"),
                         "unexpected unit between completions")
            continue
        city = index[uid]
        ordinal = list(city["BuildingsBuiltByType"]).index(item) + 1
        totals = city["BuildingsConstructed"]
        save.require(key == "BuildingsBuiltByType" and totals["126"] < ordinal <= totals["127"],
                     "unexpected building date")
        sequence.append([city["plot"], item])
    save.require([126, len(sequence)] in pair["graphs"]["TOTALBUILDINGSBUILT"],
                 "incomplete building history")
    pair["chicago"] = dict(sea=sea, gold=gold, buildings=sequence)


def first_specialties(save, core, pair):
    """Bracket first type counters with the interleaved city building counters."""
    # GameSummary::Repository v0 writes its data point slots in order.
    # Grouping totals by object loses the order across the two kinds.
    cities = {city["uid"]: city for city in pair["city_entities"] if city["owner"] == 0}
    seen = {}
    sequence = []
    for hit in re.finditer(rb"\x14\0\0\0(?:Buildings|Districts)BuiltByType", core):
        reader = save.Reader(core, hit.start())
        key = reader.string()
        uid, _, numeric, value, _ = reader.read("iiBii")
        if key == "BuildingsBuiltByType" and uid in cities:
            ordinal = seen[uid] = seen.get(uid, 0) + 1
            counts = cities[uid]["BuildingsConstructed"]
            turn = min(int(t) for t, n in counts.items() if n >= ordinal) - 1
            if turn > 101:
                break
            save.require(numeric == value == 1, "repeated early building")
            sequence.append((reader.string(), turn))
        elif key == "DistrictsBuiltByType" and uid == 1:
            sequence.append((reader.string(), None))
    anchors = [t for _, t in sequence if t is not None]
    save.require(anchors == sorted(anchors) and anchors[-1] == 101, "unordered building anchors")
    # Aqueducts are absent from the specialty graph. Repeated types
    # update an existing counter and provide no new anchor of their own.
    graph = dict(pair["graphs"]["TOTALDISTRICTSBUILT"])
    graph.pop(pair["boston_hub"][0])  # T83's only completion has its own moment.
    for name, expected in [("CAMPUS", 78), ("PRESERVE", 91), ("INDUSTRIAL_ZONE", 93),
                           ("THEATER", 93), ("ENTERTAINMENT_COMPLEX", 100)]:
        index = sequence.index(("DISTRICT_" + name, None))
        lower = max(t for _, t in sequence[:index] if t is not None)
        upper = min(t for _, t in sequence[index:] if t is not None)
        candidates = [t for t in graph if lower <= t <= upper]
        save.require(candidates == [expected] and graph[expected] >= 1,
                     "ambiguous first specialty " + name)
        graph[expected] -= 1


def recruitment(save, core, pair):
    """Join the v5 past timeline to the actual unit and individual in v6 gossip."""
    key = save.type_id("GOSSIP_GREATPERSON_CREATED")
    news = []
    for hit in re.finditer(re.escape(struct.pack("<II", key, key)), core):
        turn, owner, version, unit, _, person = save.Reader(core, hit.end()).read("6I")
        if owner == 0:
            # The handler writes neither the class nor a reliable sentinel for it.
            save.require(version == 6, "bad Great Person gossip")
            news.append((turn, person, unit))
    people = """merchant:marcus_licinius_crassus merchant:marco_polo engineer:imhotep
                 merchant:zhou_daguan engineer:james_of_st_george admiral:zheng_he
                 engineer:isidore_of_miletus merchant:giovanni_de_medici merchant:john_spilsbury
                 engineer:leonardo_da_vinci writer:edgar_allen_poe artist:hasegawa_tohaku
                 merchant:john_rockefeller musician:ludwig_van_beethoven artist:katsushika_hokusai
                 writer:mark_twain engineer:ada_lovelace""".split()
    rows = []
    for offset in range(31362314, 31365254 + 1, 28):
        v, person, cls, _, cost, owner, turn = save.Reader(core, offset).read("iIIIiii")
        save.require(v == 5, "bad past timeline entry")
        if owner == 0:
            t, k, unit = news[len(rows)]
            save.require((turn, person) == (t, k), "inconsistent recruitment")
            category, name = people[len(rows)].split(":")
            save.require(cls == save.type_id("GREAT_PERSON_CLASS_" + category.upper())
                         and unit == save.type_id("UNIT_GREAT_" + category.upper())
                         and k == save.type_id("GREAT_PERSON_INDIVIDUAL_" + name.upper()),
                         "unexpected recruitment types")
            rows.append(dict(turn=t, person=name, unit="great_" + category, cost=cost))
    save.require(len(rows) == len(news) == 17 and
                 [[row["turn"], 1] for row in rows] == pair["graphs"]["GREATPEOPLEEARNED"],
                 "unexpected Great People history")
    # The moment stores the collection index while the timeline and
    # gossip use hashes. Join by the unique turn before checking both IDs.
    categories = ("GAME_ERA", "PAST_ERA", "PATRONAGE_GOLD_OVER_HALF",
                  "PATRONAGE_FAITH_OVER_HALF")
    eras = {save.type_id("ERA_" + k): n for n, k in enumerate(
        "ANCIENT CLASSICAL MEDIEVAL RENAISSANCE INDUSTRIAL".split())}
    for category in categories:
        kind = save.type_id("MOMENT_GREAT_PERSON_CREATED_" + category)
        for hit in re.finditer(re.escape(struct.pack("<II", 8, kind)), core):
            r = save.Reader(core, hit.end())
            turn, x, y, owner, serial, _, era = r.read("iiiiiBI")
            if owner != 0:
                continue
            count, data, individual = r.read("iIi")
            name = r.string()
            other, extra, points = r.read("iii")
            save.require(count == 1 and data == save.type_id("MOMENT_DATA_GREAT_PERSON_INDIVIDUAL")
                         and other == extra == 0 and era in eras, "bad recruitment moment")
            row, = (row for row in rows if row["turn"] == turn)
            save.require("moment" not in row, "duplicate recruitment moment")
            row["moment"] = dict(serial=serial, kind=category, era=eras[era], person=individual,
                                 plot=y * pair["start"]["width"] + x, city=name, score=points)
    save.require(all("moment" in row for row in rows), "missing recruitment moment")
    pair["recruitment"] = rows


def wonders(save, core, pair, moment):
    """Join original construction moments to reservations, final sites and both graphs."""
    key = save.type_id("GOSSIP_WONDER_STARTED")
    starts = {}
    for hit in re.finditer(re.escape(struct.pack("<II", key, key)), core):
        turn, owner, version, city, building = save.Reader(core, hit.end()).read("5I")
        if owner == 0:
            save.require(version == 6 and building not in starts, "repeated wonder reservation")
            starts[building] = (turn, city)
    buildings = dict(pair["graphs"]["TOTALBUILDINGSBUILT"])
    rows = []
    for offset, serial, kind, name, past in [
            (31469122, 1050, 55, "PHILADELPHIA", True),
            (31473658, 1109, 54, "NEW_YORK", True),
            (31484012, 1239, 92, "PHILADELPHIA", True),
            (31493084, 1359, 88, "CHICAGO", True),
            (31497248, 1414, 66, "BOSTON", False),
            (31511805, 1606, 94, "WASHINGTON", True),
            (31517000, 1675, 74, "ST_LOUIS", False),
            (31517229, 1678, 72, "DETROIT", False),
            (31519046, 1701, 68, "PHILADELPHIA", False)]:
        event = "BUILDING_CONSTRUCTED_" + ("PAST" if past else "GAME") + "_ERA_WONDER"
        t, center, score = moment(offset, serial, event, dict(BUILDING=kind), "LOC_CITY_NAME_" + name)
        city, = (c for c in pair["cities"] if c["plot"] == center)
        entity, = (c for c in pair["city_entities"] if c["uid"] == city["uid"])
        counts = entity["WondersConstructed"]
        save.require(counts[str(t + 1)] == counts[str(t)] + 1 and score == 4 - past
                     and buildings[t] == pair["turns"][t]["changes"]["BuildingsConstructed"] + 1,
                     "unexpected wonder completion")
        site = city["wonders"][counts[str(t)]]
        start, host = starts.pop(save.type_id(site["type"]))
        save.require(host == city["id"] and start <= t, "wonder changed host")
        rows.append(dict(start=start, turn=t, host=center, plot=site["plot"], kind=kind,
                         building=site["type"], score=score))
    save.require(not starts and [[row["turn"], 1] for row in rows] ==
                 pair["graphs"]["TOTALWONDERSBUILT"], "missing wonder history")
    city = pair["cities"][4]
    report, = (c for c in pair["city_entities"] if c["uid"] == city["uid"])
    names = list(report["BuildingsBuiltByType"])
    counts = report["BuildingsConstructed"]
    save.require([counts[str(t)] for t in (118, 119, 121)] == [4, 5, 6]
                 and names[4:6] == ["BUILDING_AMPHITHEATER", "BUILDING_MUSEUM_ARTIFACT"]
                 and rows[0]["plot"] == 2660 and rows[0]["start"] == 107
                 and rows[2]["plot"] == 2580 and rows[2]["start"] == 115,
                 "unexpected Philadelphia sequence")
    pair["wonder_history"] = rows


def excavations(save, core, pair, works):
    """Join each find to a unique recorded site, extraction moment and Great Work."""
    eras = {save.type_id("ERA_" + key): i for i, key in enumerate(
        "ANCIENT CLASSICAL MEDIEVAL RENAISSANCE INDUSTRIAL".split())}
    eras[0xffffffff] = None
    r = save.Reader(core, 31570117)
    save.require(r.read("ii") == (2, 64), "site count")
    sites = {}
    for i in range(64):
        version, source, x, y, actor, era, other, target = r.read("5iIiI")
        plot = y * pair["end"]["width"] + x
        save.require(version == 2 and plot not in sites and source in (1, 3, 4)
                     and (source == 4) == (i >= 48), "bad site")
        sites[plot] = dict(plot=plot, source=source, actor=actor, era=eras[era],
                           other=other, target=eras[target])

    tag = struct.pack("<iI", 8, save.type_id("MOMENT_ARTIFACT_EXTRACTED"))
    moments = re.finditer(re.escape(tag), core)
    finds = pair["excavations"] = [w for w in works if "artifact" in w]
    save.require(len(finds) == 17, "artifact count")
    for work, match in zip(finds, moments, strict=True):
        r = save.Reader(core, match.end())
        turn, x, y, seat, _, _, _ = r.read("iiiiiBI")
        plot = y * pair["end"]["width"] + x
        site = sites.pop(plot)
        save.require(turn == work["turn"] and work["origin"] in (site["actor"], site["other"])
                     and r.read("iIi") == (1, 604219298, 167 + work["artifact"])
                     and not r.string() and r.read("3i")[2] == 1, "artifact moment")
        save.require(pair["end"]["plots"][plot].get("r") is None, "excavated resource")
        work.update(site=site, excavator=seat)
    for plot, site in sites.items():
        resource = "RESOURCE_SHIPWRECK" if site["source"] == 4 else "RESOURCE_ANTIQUITY_SITE"
        save.require(pair["end"]["plots"][plot].get("r") == resource, "remaining deposit")
