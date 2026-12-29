"""Join GOTM 218's village, civic and governor histories to surviving modifiers."""

import json
import re
from pathlib import Path
import struct
import sys
import xml.etree.ElementTree as ET

import actions_218
import disasters_218
import faith_218
import great_people
import moments
import research_218


def governor_titles(save, core, pair, research, modifiers):
    check = save.require
    check(pair["graphs"]["GOVERNORS"][0] == [39, 1], "first appointment")
    r = save.Reader(core, 3628444)
    check(r.read("6i") == (6, 12, 65537, 16, 8, 7), "governor roster")
    check(r.read("iiiI") == (0, 16, 65536, save.type_id("GOVERNOR_THE_EDUCATOR"))
          and r.string() == "LOC_GOVERNOR_THE_EDUCATOR_NAME", "first governor")
    host = (131072, pair["cities"][0]["id"])
    check(r.read("ii70x") == host and r.read("4i") == (1, *host, 5), "final posting")
    bits = dict(r.read("IB") for _ in range(r.count()))
    learned = "EDUCATOR_LIBRARIAN EDUCATOR_CONNOISSEUR EDUCATOR_RESEARCHER EDUCATOR_GRANTS MERCHANT_CURATOR"
    check(len(bits) == 48 and {k for k, v in bits.items() if v} ==
          {save.type_id("GOVERNOR_PROMOTION_" + name) for name in learned.split()}, "Pingala titles")

    # Each civic's permanent grant is attached to its own player reference.
    # The Plaza and its buildings use pre-existing game modifiers instead.
    def ref(offset, owner, fields):
        ident, live, version, tag, *rest = save.Reader(core, offset).read("iBB16s3iI")
        check((ident, live, version, *rest) == (owner, 1, 1, *fields), "title reference")
        return tag

    player = ref(18716235, 334, (2, 0, 0, 0))
    governor = ref(18724011, 1391, (1, 0, 65536, 0))
    check(governor != player, "governor object")
    # Each established Messenger attaches to its own governor. Match the
    # posted city to the host in the Influence vectors below. Seat 6 is
    # established at home and seat 5 is still travelling.
    for seat, offset, uid, host, city, obj, owner, serial in [
            (0, 3630845, 458758, 8, 65536, 18756619, 6109, 5216),
            (1, 6681927, 65536, 9, 65536, 18744943, 4287, 4087),
            (2, 7384139, 65536, 9, 65536, 18722631, 1196, 1513),
            (3, 8140766, 65536, 11, 131072, 18746691, 4553, 4303),
            (4, 8856627, 65536, 9, 65536, 18759101, 6501, 5376),
            (6, 10454566, 131073, 6, 458757, 18770353, 7516, 5947),
            (7, 11650508, 262147, 10, 65536, 18751963, 5460, 4734)]:
        r = save.Reader(core, offset - 8)
        post = (131072 + host, city)
        check(r.read("iiI") == (16, uid, save.type_id("GOVERNOR_THE_AMBASSADOR"))
              and r.string() == "LOC_GOVERNOR_THE_AMBASSADOR_NAME"
              and r.read("ii70x") == post and r.read("4i") == (1, *post, 5)
              and ref(obj, owner, (1, seat, uid, 0)) == governor
              and modifiers[serial] == (owner, "MESSENGER_GRANT_FREE_ENVOYS", (owner,)),
              "established Amani")
    # Seat 5 is moving from Samarkand to Bologna. Only the previous
    # site has decayed and neither city is receiving virtual envoys.
    r = save.Reader(core, 9577574)
    check(r.read("iiI") == (16, 65536, save.type_id("GOVERNOR_THE_AMBASSADOR"))
          and r.string() == "LOC_GOVERNOR_THE_AMBASSADOR_NAME"
          and r.read("ii70x") == (131086, 65536) and r.count() == 2, "travelling Amani")
    pair["travelling_ambassador"] = [r.read("iii"), r.read("iii")]
    check(r.count() == 48, "travelling Amani promotions")
    dates = {name: t for t, name in research}
    check(dates["CIVIC_CRAFTSMANSHIP"] == 43 and dates["TECH_SAILING"] == 34,
          "opening research dates")
    grants = {}
    for offset, owner, serial, civic in [
            (18723465, 1306, 1611, "EARLY_EMPIRE"), (18724955, 1520, 1871, "STATE_WORKFORCE"),
            (18729191, 2103, 2302, "DEFENSIVE_TACTICS"), (18734055, 2806, 2982, "MEDIEVAL_FAIRES"),
            (18734879, 2853, 3059, "RECORDED_HISTORY"), (18740551, 3523, 3610, "GUILDS"),
            (18752123, 5464, 4744, "NATIONALISM"), (18761525, 6753, 5506, "CIVIL_ENGINEERING"),
            (18768373, 7406, 5863, "MASS_MEDIA")]:
        name = "CIVIC_" + civic
        check(ref(offset, owner, (2, 0, 1, save.type_id(name))) == player, "title civic")
        check(modifiers[serial] == (owner, "CIVIC_GRANT_PLAYER_GOVERNOR_POINTS", (owner,)),
              "civic grant")
        grants[dates[name]] = name
    capital = pair["cities"][0]
    check(any(d["type"] == "DISTRICT_GOVERNMENT" and d["plot"] == 3734 and d["complete"]
              for d in capital["districts"]) and
          {"BUILDING_GOV_TALL", "BUILDING_GOV_FAITH"} <= set(capital["buildings"]), "Plaza chain")
    for turn, serial, source, modifier in [
            (56, 1044, "DISTRICT_GOVERNMENT", "DISTRICT_GRANT_PLAYER_GOVERNOR_POINTS"),
            (88, 1061, "BUILDING_GOV_TALL", "GOV_BUILDING_TALL_GRANT_GOVERNOR_POINTS"),
            (128, 1057, "BUILDING_GOV_FAITH", "GOV_BUILDING_FAITH_GRANT_GOVERNOR_POINTS")]:
        check(modifiers[serial] == (561, modifier, (334,)), "Plaza grant")
        stats = pair["turns"][turn - 1]["stats"]
        check(stats["DistrictsConstructed" if turn == 56 else "BuildingsConstructed"] > 0,
              "construction interval")
        grants[turn] = source
    check([[t, 1] for t in sorted(grants)] == pair["graphs"]["GOVERNORTITLES"], "title intervals")
    for serial, name in [(1694, "LIBRARIAN_SCIENCE_YIELD_BONUS"),
                         (1695, "LIBRARIAN_CULTURE_YIELD_BONUS"),
                         (1872, "CONNOISSEUR_CULTURE_CITIZEN"),
                         (1944, "RESEARCHER_SCIENCE_CITIZEN")]:
        check(modifiers[serial] == (1391, name, (1391,)), "governor modifier")
    # Messenger 4303 predates Indonesia's Nationalism title. Seat 3
    # disappears after turn 127 and returns with two new city IDs.
    check(dates["CIVIC_NATIONALISM"] == 127 and
          not any(128 <= int(t) <= 135 for c in pair["city_entities"]
                  if c["owner"] == 3 for t in c["Population"]), "seat 3 absence")
    for obj, offset, local, plot in [(6561, 18759769, 327682, 1882), (6585, 18759895, 393216, 2332)]:
        check(ref(offset, obj, (2, 3, local, 0)) == ref(18717121, 611, (2, 0, 65536, 0))
              and any(c["owner"] == 3 and c["id"] == local and c["plot"] == plot
                      and "136" in c["Population"] for c in pair["city_entities"]), "restored city")
    for serial, target, cities in [(5402, "CAPITAL", (6561,)), (5403, "MARKET", (6561, 6585)),
                                   (5404, "LIGHTHOUSE", (6561, 6585))]:
        check(modifiers[serial] ==
              (337, "MINOR_CIV_TRADE_YIELD_FOR_" + target + "_ETHIOPIA", cities),
              "restored Trade recipients")
    check([serial for serial, (owner, name, _) in modifiers.items()
           if owner == 337 and name.startswith("MINOR_CIV_TRADE_YIELD_")] == [5402, 5403, 5404],
          "single restored Trade tier")
    check(save.Reader(core, 12634728).read("5i") == (51, 65536, 70, 44, 8) and
          save.Reader(core, 12635851).string() == "LOC_CITY_NAME_GRANADA", "Granada")
    check(modifiers[5217] == (334, "MINOR_CIV_GRANADA_UNLOCK_ALCAZAR_BONUS", (334,))
          and modifiers[5218] == (334, "MINOR_CIV_MILITARISTIC_PRODUCTION_FOR_ARMORY_ETHIOPIA", (6279,))
          and modifiers[5219] == (334, "MINOR_CIV_MILITARISTIC_PRODUCTION_FOR_CONSULATE", (611,)),
          "Granada benefits after Messenger")
    pair["title_sources"] = sorted(grants.items())


def trading_posts(save, core, pair):
    # Player Trade v35 stores effective capacity, then the last checked
    # capacity. Verify the following two lists and first yield vector.
    r = save.Reader(core, 3606175)
    save.require(r.read("4i") == (35, 0, 14, 14)
                 and r.read("13i") == (0,) * 13
                 and r.read("i64si64s") == (64, bytes(64), 64, bytes(64))
                 and r.read("iI") == (6, save.type_id("YIELD_FOOD")), "route capacity")
    # A removed edge retains the latest dispatch and the lifetime counters.
    marker = re.escape(struct.pack("<iI", 6, save.type_id("YIELD_FOOD")))
    rows = []
    linked = []
    recalled = []
    to_capital = {(0, c["id"], 0, pair["cities"][0]["id"]) for c in pair["cities"][1:4]}
    for hit in re.finditer(marker, core):
        r = save.Reader(core, hit.start() - 52)
        edge, _, version, uid, turn = r.read("5i")
        if (edge, version) != (3, 4):
            continue
        _, trader, _, _ = r.read("4i")
        endpoints = r.read("h2xih2xi")
        if endpoints[::2] != (0, 2) and endpoints not in to_capital and not (
                endpoints[:2] == (0, pair["cities"][2]["id"]) and uid in (25, 52)):
            continue
        for _ in range(2):
            save.require(r.count() == 6, "domestic yields")
            r.read("Ii" * 6)
        active, starts, removed = r.read("Bii")
        path = r.read("i" * r.count(256))
        position, forward = r.read("iB")
        if endpoints[::2] == (0, 2) and uid >= 0:
            save.require((active, starts, removed) == (0, 1, 1), "seat 2 dispatch count")
            recalled.append((uid, trader, turn, path, position, forward))
        if uid == 25 or endpoints in to_capital:
            save.require((position, forward) == (0, 0), "last step back home")
        if uid in (25, 52):
            linked.append((uid, trader, turn, *endpoints[2:], active, starts, removed, path))
        elif endpoints in to_capital:
            rows.append((uid, turn, active, starts, removed, path))
    recalled.sort()
    save.require([(uid, turn, path[0], path[-1], pos, forward)
                  for uid, _, turn, path, pos, forward in recalled] == [
        (49, 112, 3733, 2543, 24, 1), (50, 114, 3653, 2543, 22, 1),
        (52, 115, 3824, 2543, 21, 1), (62, 125, 3653, 3464, 11, 1),
        (64, 126, 3733, 3636, 10, 1)], "five outward cursors at war")
    save.require(len({row[1] for row in recalled}) == len(recalled), "distinct Traders")
    pair["seat_two_routes"] = recalled
    linked.sort()
    save.require(len(linked) == 2 and linked[0] ==
                 (25, 1376264, 83, 0, pair["cities"][1]["id"], 0, 1, 1,
                  (3824, 3740, 3739, 3654, 3653))
                 and linked[1][:-1] == (52, 1376264, 115, 2, 65536, 0, 1, 1)
                 and linked[1][-1][0] == 3824 and linked[1][-1][-1] == 2543,
                 "same Trader on the fourth domestic route and next dispatch")
    pair["linked_routes"] = linked
    rows.sort()
    tail = (3653, 3737, 3736, 3735, 3734, 3733)
    save.require(rows == [(23, 74, 0, 2, 2, tail),
                          (43, 107, 0, 2, 2, (3824, 3740, 3739, 3654) + tail),
                          (45, 108, 0, 2, 2, (3319, 3403, 3486, 3570) + tail)],
                 "three repeated routes to the capital")
    pair["return_route"] = rows[0]
    pair["other_domestic"] = rows[1:]

    # The v12 city trade component retains post owners even without an active
    # route. Check the city header and the first yield vector on either side.
    width = pair["end"]["width"]
    for city, offset in zip(pair["cities"][:4], (23342, 23200, 23154, 23112), strict=True):
        plot = city["plot"]
        header = struct.pack("<5i", 51, city["id"], plot % width, plot // width, 0)
        save.require(core.count(header) == 1, "opening city header")
        trade = save.Reader(core, core.index(header) + offset)
        save.require(trade.read("ii64s") == (12, 64, bytes([1]) + bytes(63))
                     and trade.read("iiI") == (0, 6, save.type_id("YIELD_FOOD")),
                     "Indonesian trading post")


def construction_tables(save, core, pair):
    check = save.require
    for offset, expected in [(3148179, [1, 1, 0, 1]), (3148883, [0, 0, 0, 1])]:
        reader = save.Reader(core, offset)
        flags = dict(reader.read("IB") for _ in range(reader.count()))
        keys = "CORVEE VETERANCY GOTHIC_ARCHITECTURE SKYSCRAPERS".split()
        check(len(flags) == 140 and [flags[save.type_id("POLICY_" + k)] for k in keys]
              == expected, "past and active construction policies")

    # BuildQueue v16 stores the Q8 factors in definition order. Validate
    # each key against its matching investment table in the same queue.
    def table(offset, size):
        reader = save.Reader(core, end - offset)
        rows = dict(reader.read("Ii") for _ in range(reader.count()))
        check(len(rows) == size, "construction table length")
        return rows

    groups = []
    for city in pair["city_entities"]:
        if city["owner"] or "147" not in city.get("Population", {}):
            continue
        end = faith_218.queue_end(save, core, city)
        buildings = table(5679, 138)
        districts = table(3415, 36)
        accounts = table(9819, 138)
        if city["plot"] in (3733, 1105, 2880):
            # Buildings v10 immediately follows the queue. Match the
            # account hashes with locations and pillage flags independently.
            reader = save.Reader(core, end + 4)
            locations = dict(reader.read("Ih") for _ in range(reader.count()))
            damage = dict(reader.read("IB") for _ in range(reader.count()))
            check(list(locations) == list(damage) == list(accounts), "building keys")
        if city["plot"] == 3733:
            cristo = save.type_id("BUILDING_CRISTO_REDENTOR")
            aquarium = save.type_id("BUILDING_AQUARIUM")
            start = end - 10711
            check(struct.unpack_from("<ii", core, start) == (16, 1)
                  and struct.unpack_from("<i4xI", core, start + 20) == (1, cristo),
                  "capital queue")
            check({k: v for k, v in accounts.items() if v}
                  == {cristo: 242580, aquarium: 60671}, "capital accounts")
            wheel = save.type_id("BUILDING_FERRIS_WHEEL")
            check(locations[wheel] == 3818 and not damage[wheel]
                  and locations[aquarium] == locations[cristo] == -1, "capital Water Park")
            pair["capital_progress_q8"] = [accounts[cristo], accounts[aquarium]]
        if city["plot"] in (1105, 2880):
            repairs = (("LIBRARY", 1103, 67), ("WATER_MILL", 1105, 60)) if city["plot"] == 1105 else (
                ("MONUMENT", 2880, 45),)
            for name, site, credit in repairs:
                key = save.type_id("BUILDING_" + name)
                check(locations[key] == site and damage[key] and accounts[key] == credit * 256,
                      "repair balance for " + name)
        check(list(buildings) == list(accounts)
              and list(districts) == list(table(6723, 36)), "queue keys")
        row = [list(buildings.values()), list(districts.values())]
        for previous in groups:
            if previous[1:] == row:
                previous[0].append(city["plot"])
                break
        else:
            groups.append([[city["plot"]], *row])
    check([g[0] for g in groups[:3]] == [[3733, 3653, 3824, 3319], [2817], [2482]]
          and [len(g[0]) for g in groups] == [4, 1, 1, 11, 10], "construction cohorts")
    first = groups[0]
    check([first[1].count(tick) for tick in (253, 256, 288, 294)] == [9, 76, 19, 34]
          and [first[2].count(tick) for tick in (253, 256)] == [2, 34],
          "original cities' construction multipliers")
    pair["construction_q8"] = groups


def trade_states(save, core, modifiers):
    check = save.require
    # DiplomaticRelations v16 stores symmetric pairs in reverse triangular
    # order. Contact uses a byte and turn, war uses two integers.
    start = core.index(struct.pack("<III", 16, 64, 2016))
    check(struct.unpack_from("<i", core, start + 56476) == (2016,), "war table")
    for seat, name, city, uid, plot, influence, met, peace, tokens in [
            (10, "SAMARKAND", 13659207, 65536, 765, 13779844, 78, -1, 5),
            (11, "ZANZIBAR", 14175249, 131072, 1978, 14256223, 71, 111, 4)]:
        check(save.Reader(core, city).read("5i") == (51, uid, plot % 84, plot // 84, seat)
              and save.Reader(core, city + 1123).string() == "LOC_CITY_NAME_" + name,
              "Trade city")
        index = 2016 - seat * (seat + 1) // 2
        check(struct.unpack_from("<Bi", core, start + 12 + 5*index) == (1, met)
              and struct.unpack_from("<ii", core, start + 56480 + 8*index) == (-1, peace),
              "Trade state contact and last war change")
        check(save.Reader(core, influence - 588).read("ii") == (64, tokens)
              and save.Reader(core, influence - 328).read("ii") == (64, 0)
              and save.Reader(core, influence + 52).read("i4xi") == (0, 0),
              "Indonesia's real and virtual envoys, patron and disable count")
    # Trade state 10 grants Indonesia the first two tiers at submission.
    # Attachment to all cities does not mean each has the building.
    for seat in (0, 3, 5, 7, 10, 11):
        check(save.Reader(core, 18716235 + seat * 38).read("iBB16xii") ==
              (334 + seat, 1, 1, 2, seat), "Trade player reference")
    for seat, first, small, medium in [(10, 815, (334, 339, 341), (334, 341)),
                                       (11, 832, (337,), ())]:
        for step, key, recipients in [(0, "MEDIUM_INFLUENCE_SHIPYARD", medium),
                                      (2, "SMALL_INFLUENCE_CAPITAL", small),
                                      (4, "SMALL_INFLUENCE_LIGHTHOUSE", small)]:
            check(modifiers[first + step] == (334 + seat, "MINOR_CIV_TRADE_" + key, recipients),
                  "Trade recipients")
    for serial, luxury in [(837, "CINNAMON"), (838, "CLOVES")]:
        check(modifiers[serial] ==
              (345, "MINOR_CIV_ZANZIBAR_UNIQUE_INFLUENCE_" + luxury + "_RESOURCE_BONUS", ()),
              "Zanzibar grants")
    for serial, target in [(4735, "CAPITAL"), (4737, "LIGHTHOUSE"), (5023, "SHIPYARD")]:
        owner, key, cities = modifiers[serial]
        check(owner == 334 and key == "MINOR_CIV_TRADE_YIELD_FOR_" + target + "_ETHIOPIA"
              and (cities == (611,) if serial == 4735 else cities == modifiers[1252][2]),
              "Trade city coverage")


def harbors(save, core, pair, research, ledger, modifiers, actions):
    check = save.require
    check([e["turn"] for e in ledger if e["seat"] == 0 and
           e["kind"] == "MOMENT_GAME_ERA_STARTED_WITH_DARK_AGE"][0] == 47, "Classical Dark Age")
    check([(e["turn"], e["score"]) for e in ledger if e["seat"] == 0 and
           e["kind"] == "MOMENT_DISTRICT_CONSTRUCTED_HIGH_ADJACENCY_HARBOR"] == [(65, 3)],
          "Harbor moment")
    check(any(e["turn"] == 66 and e["seat"] == 0 and e["score"] == 2
              and e["kind"] == "MOMENT_PLAYER_GAVE_ENVOY_BECAME_SUZERAIN_FIRST_IN_WORLD"
              and e["extra"][0][1] == 14 for e in ledger), "suzerainty")
    check(save.Reader(core, 15522342).read("5i") == (51, 65536, 48, 40, 14)
          and save.Reader(core, 15523465).string() == "LOC_CITY_NAME_BOLOGNA", "seat 14")
    milestones = {"MOMENT_DISTRICT_CONSTRUCTED_HIGH_ADJACENCY_CAMPUS",
                  "MOMENT_GAME_ERA_STARTED_WITH_HEROIC_AGE",
                  "MOMENT_BUILDING_CONSTRUCTED_PAST_ERA_WONDER"}
    check([(e["turn"], e["extra"][0][1], e["score"]) for e in ledger
           if e["seat"] == 0 and 80 <= e["turn"] <= 89 and e["kind"] in milestones]
          == [(83, 2, 3), (87, 2, 0), (89, 55, 3)], "Campus, Heroic Age and Colosseum")
    check([(e["turn"], e["x"] + 84 * e["y"]) for e in ledger if not e["seat"]
           and e["kind"] == "MOMENT_DISTRICT_CONSTRUCTED_HIGH_ADJACENCY_CAMPUS"] ==
          [(83, 3649)], "capital Campus")
    # Military Engineering comes after the transition. The T87 sample
    # includes its point, while T86 excludes the first Medieval civic.
    before = [(e["turn"], e["kind"], e["score"]) for e in ledger if not e["seat"]
              and 86 <= e["turn"] <= 87]
    check(before == [(86, "MOMENT_CIVIC_CULTURVATED_IN_ERA_FIRST", 1),
                     (87, "MOMENT_GAME_ERA_STARTED_WITH_HEROIC_AGE", 0),
                     (87, "MOMENT_TECH_RESEARCHED_IN_ERA_FIRST", 1)],
          "Medieval score boundary")
    pair["classical_score"] = pair["turns"][85]["era"] + before[0][2]
    check(pair["classical_score"] == pair["turns"][86]["era"] - before[2][2],
          "civic and tech straddle transition")
    dates = {name: t for t, name in research}
    check(dates["TECH_MILITARY_ENGINEERING"] == 87 and dates["CIVIC_NAVAL_TRADITION"] == 102,
          "Military Engineering and Naval Infrastructure unlock")
    # Eras v30 overwrites the previous selection. Only the Renaissance
    # choices can be read from the submission.
    options = [save.type_id("COMMEMORATION_" + k) for k in
               ("INFRASTRUCTURE", "RELIGIOUS", "EXPLORATION", "ECONOMIC")]
    check(save.Reader(core, 18337668).read("13I") ==
          (64, 30, 4, *options, 0, 1, options[-1], 0, 30, 4), "Reform the Coinage")
    check([e["turn"] for e in ledger if not e["seat"] and
           e["kind"] == "MOMENT_GAME_ERA_STARTED_WITH_GOLDEN_AGE"] == [127],
          "Renaissance Golden Age")
    check([dates[k] for k in ("TECH_CELESTIAL_NAVIGATION", "CIVIC_POLITICAL_PHILOSOPHY",
                              "CIVIC_MILITARY_TRADITION", "CIVIC_GAMES_RECREATION")] ==
          [48, 57, 62, 64], "opening unlocks")
    check([(e["turn"], e["name"]) for e in actions if "name" in e and 57 <= e["turn"] < 69] ==
          [(57, "GOVERNMENT_AUTOCRACY")] + [(t, "POLICY_CHARISMATIC_LEADER") for t in (57, 62, 64)],
          "Autocracy and policy")
    def opening_reports(kind):
        marker = struct.pack("<I", save.type_id("GOSSIP_" + kind)) * 2
        for hit in re.compile(re.escape(marker)).finditer(core, 18591736, 18635232):
            turn, seat, version, payload = struct.unpack_from("<3iI", core, hit.end())
            if not seat and turn <= 66:
                check(version == 6, "opening report version")
                yield turn, payload

    check(list(opening_reports("FIND_NATURAL_WONDER")) ==
          [(26, save.type_id("FEATURE_GIANTS_CAUSEWAY"))], "Causeway discovery")
    check(list(opening_reports("TRAIN_SETTLER")) ==
          [(t, save.type_id("UNIT_SETTLER")) for t in (23, 46, 52)], "Settler creation")
    check(list(opening_reports("CITY_STATE_INFLUENCE")) ==
          [(26, 14), (40, 14), (62, 12), (66, 14)], "influence reports")
    check(774 in modifiers[1049][2] and modifiers[1049][1] == "GIANTS_CAUSEWAY_GRANT_UNIT_ABILITY",
          "Causeway grant for first Scout")
    trade_states(save, core, modifiers)
    pair["trade_recipients"] = {
        key: [player - 334 for player in modifiers[serial][2]]
        for key, serial in [("samarkand_small", 817), ("samarkand_medium", 815),
                            ("zanzibar_small", 834), ("zanzibar_medium", 832),
                            ("cinnamon", 837), ("cloves", 838)]
    }
    pair["zanzibar_transfers"] = [[a["turn"], a["other"], a["city"]] for a in actions
                                   if a["kind"] in ("CONQUER_CITY", "CITY_LIBERATED")
                                   and a["turn"] in (111, 114)]
    sites = {c["id"]: d["plot"] for c in pair["cities"][:4] for d in c["districts"]
             if d["type"] == "DISTRICT_HARBOR" and d["complete"]}
    events = []
    for kind, item in [("DISTRICT", "DISTRICT_HARBOR"), ("BUILDING", "BUILDING_LIGHTHOUSE")]:
        marker = struct.pack("<I", save.type_id("GOSSIP_CONSTRUCT_" + kind)) * 2
        for hit in re.compile(re.escape(marker)).finditer(core, 18591736, 18635232):
            turn, seat, version, city, value = struct.unpack_from("<4iI", core, hit.end())
            if not seat and turn <= 84 and value == save.type_id(item):
                check(version == 6, "construction gossip")
                events.append((turn, sites[city], item))
    pair["harbors"] = sorted(events)
    # The five surviving improvement references include the plot and owning
    # city. Their serials order creation, not activation of the amenity.
    sites = []
    for offset, owner, serial, plot, name, city in [
            (18719417, 955, 1316, 3735, "PLANTATION", 65536),
            (18720453, 1042, 1383, 3564, "CAMP", 65536),
            (18722585, 1195, 1512, 3565, "PASTURE", 65536),
            (18723381, 1271, 1596, 3568, "CAMP", 131073),
            (18723583, 1325, 1635, 3654, "PASTURE", 131073)]:
        key = "IMPROVEMENT_" + name
        check(save.Reader(core, offset).read("iBB16xiiIii") ==
              (owner, 1, 1, 3, plot, save.type_id(key), 131072, city), "Artemis reference")
        check(pair["end"]["plots"][plot]["im"] == key and
              modifiers[serial] == (owner, "TEMPLE_ARTEMIS_" + name + "_AMENITY", (owner,)),
              "Artemis subject")
        sites.append(plot)
    marker = struct.pack("<I", save.type_id("GOSSIP_WONDER_STARTED")) * 2
    starts = [struct.unpack_from("<4iI", core, hit.end())
              for hit in re.compile(re.escape(marker)).finditer(core, 18591736, 18635232)]
    check([row for row in starts if not row[1] and row[0] <= 68] ==
          [(65, 0, 6, 65536, save.type_id("BUILDING_TEMPLE_ARTEMIS"))], "Artemis start")
    check([(e["turn"], e["x"] + 84 * e["y"], e["extra"][0][1], e["score"]) for e in ledger
           if not e["seat"] and e["turn"] <= 68 and
           e["kind"] == "MOMENT_BUILDING_CONSTRUCTED_PAST_ERA_WONDER"] ==
          [(68, 3733, 91, 3)], "Artemis completion")
    check([dates[k] for k in ("TECH_MINING", "TECH_ASTROLOGY", "TECH_ARCHERY",
                              "TECH_MASONRY", "TECH_SHIPBUILDING", "TECH_THE_WHEEL",
                              "TECH_HORSEBACK_RIDING")] == [35, 40, 61, 64, 65, 67, 68],
          "Artemis research")
    # The two construction reports and the wonder start name the same
    # second city. Only the submission supplies their plot locations.
    records = []
    for kind, item in [("CONSTRUCT_DISTRICT", "DISTRICT_ENTERTAINMENT_COMPLEX"),
                       ("CONSTRUCT_BUILDING", "BUILDING_ARENA"),
                       ("WONDER_STARTED", "BUILDING_COLOSSEUM")]:
        marker = struct.pack("<I", save.type_id("GOSSIP_" + kind)) * 2
        for hit in re.compile(re.escape(marker)).finditer(core, 18591736, 18635232):
            row = struct.unpack_from("<4iI", core, hit.end())
            if row == (78, 0, 6, pair["cities"][1]["id"], save.type_id(item)):
                records.append((hit.start(), item))
    check(len(records) == 3 and records == sorted(records), "entertainment construction order")
    check([dates[k] for k in ("TECH_CONSTRUCTION", "TECH_WRITING", "TECH_CURRENCY")] ==
          [73, 75, 88], "mill, Campus and Industry unlocks")
    check(dates["CIVIC_FEUDALISM"] == 86 and
          [e["name"] for e in actions if "name" in e and e["turn"] == 86] ==
          ["GOVERNMENT_CLASSICAL_REPUBLIC", "POLICY_SERFDOM"], "Republic and Serfdom")
    queues = {c["plot"]: faith_218.unit_modifiers(save, core, c)
              for c in pair["city_entities"] if c["owner"] == 0 and "147" in c.get("Population", {})}
    military = queues[3319]
    check(len(queues) == 27 and list(military.values()).count(76) == 123 and
          list(military.values()).count(0) == 21 and all(
              (row == military if plot in (3319, 872) else not any(row.values()))
              for plot, row in queues.items()), "local production multipliers")
    pair["industry_unit_q8"] = list(military.values())
    pair["entertainment"] = [item for _, item in records]
    pair["artemis_sites"] = sites
    # Player Improvements v1 appends on acquisition and erases on loss.
    # Check the entire list against the final map and the following header.
    r = save.Reader(core, 3627588)
    check(r.read("ii") == (1, 211), "improvements v1")
    plots = r.read("211i")
    check(sorted(plots) == [i for i, row in enumerate(pair["end"]["plots"])
                            if row.get("o") == 0 and row.get("im")]
          and r.read("4i") == (0, 6, 12, 65537), "Indonesian improvement roster")
    pair["first_improvements"] = plots[:13]
    check(plots[12:16] == (3152, 3318, 3234, 3908) and
          [pair["end"]["plots"][i]["im"] for i in plots[12:16]] ==
          ["IMPROVEMENT_FISHING_BOATS", "IMPROVEMENT_LUMBER_MILL",
           "IMPROVEMENT_INDUSTRY", "IMPROVEMENT_INDUSTRY"], "fourth city improvements")
    # The grant follows the first two visits and precedes the permanent
    # Defensive Tactics grant. Only one village is recorded in that interval.
    visits = [t["turn"] for t in pair["turns"] if t["stats"].get("GoodyHutsPopped")]
    check(dates["CIVIC_DEFENSIVE_TACTICS"] == 75 and visits[2:4] == [72, 77] and
          modifiers[2254] == (823, "GOODY_SURVIVORS_GRANT_BUILDER", (1656,)) and
          modifiers[2302][1] == "CIVIC_GRANT_PLAYER_GOVERNOR_POINTS", "Builder grant interval")
    pair["builder_grant"] = [visits[2], pair["cities"][3]["plot"]]
    check(dates["CIVIC_MILITARY_TRAINING"] == 69 and
          [a["name"] for a in actions if a["turn"] == 69 and a["kind"] == "POLICY_ENACTED"]
          == ["POLICY_CHARISMATIC_LEADER", "POLICY_VETERANCY"], "Military Training cards")
    check([i for i in plots if i in sites] == sites, "Artemis improvement order")
    for i in (3816, 3901):
        row = pair["end"]["plots"][i]
        check((row["oc"], row["im"], row["r"]) ==
              (65536, "IMPROVEMENT_FISHING_BOATS", "RESOURCE_CRABS"), "capital boats")
    people = great_people.timeline(core, save)
    check([row for row in people if row[2] in ("artemisia", "themistocles", "gaius_duilius")] ==
          [(62, 1, "artemisia", 60), (72, 2, "themistocles", 60), (78, 0, "gaius_duilius", 60)],
          "Classical Admirals")
    claims = [row for row in people if row[1] == 0]
    check(claims[0] == (78, 0, "gaius_duilius", 60) and
          (140, 0, "james_young", 545) in claims and (143, 0, "ching_shih", 545) in claims,
          "recruitments")
    check((121, 0, "ferdinand_magellan", 310) in claims and (125, 0, "yi_sun_sin", 310) in claims,
          "Renaissance Admirals")

    # Unit v28. The formation is relative to the packed ID, and the
    # Admiral's GreatPerson v1 component identifies the individual.
    stack = []
    for start, slot, kind in [(3226088, 10, "GREAT_ADMIRAL"), (3412350, 43, "INDONESIAN_JONG"),
                              (3353848, 33, "ARCHER"), (3418155, 44, "INDONESIAN_JONG"),
                              (3563570, 69, "GREAT_ADMIRAL")]:
        index, v, uid, key, x, y, rank = struct.unpack_from("<iiII16xii17xi", core, start)
        check(index == slot == uid & 65535 and v == 28 and key == save.type_id("UNIT_" + kind),
              "Admiral and military units")
        stack.append([slot, x + 84*y, rank])
    check(struct.unpack_from("<I", core, 3226088 + 12 + 3530)[0] ==
          save.type_id("GREAT_PERSON_INDIVIDUAL_GAIUS_DUILIUS"), "surviving Admiral")
    pair["admiral_stacks"] = stack

    # The district reference joins the two scientists' actions to the capital Campus.
    check(save.Reader(core, 18730999).read("iBB16x4i") == (2286, 1, 1, 2, 0, 720906, 0)
          and save.Reader(core, 3103045).read("5iI") ==
          (15, 720906, 37, 43, 65536, save.type_id("DISTRICT_CAMPUS")), "Campus at 3649")
    check(modifiers[4012] == (2286, "GREATPERSON_3RENAISSANCEINDUSTRIALTECHBOOSTS", (2286,)),
          "earlier Campus activation")
    check(modifiers[5681] == (2286, "GREATPERSON_2INDUSTRIALMODERNTECHBOOSTS", (2286,))
          and modifiers[5682] == (2286, "GREATPERSON_REVEAL_OIL", (2286,)), "Young order")
    check(modifiers[5811] == (334, "GREATPERSON_CHING_SHIH_ACTIVE", (334,))
          and modifiers[5812][:2] == (334, "GREATPERSON_CHING_SHIH_ACTIVE_PLUNDER_BONUS")
          and len(modifiers[5812][2]) == 74, "Ching Shih order")
    check([k for k, (_, name, _) in modifiers.items() if name == "CHING_SHIH_PLUNDER_BONUS"]
          == list(range(5813, 5825)), "twelve naval bonuses")
    pair["person_actions"] = [modifiers[k][1] for k in (5681, 5682, 5811, 5812)]


def classical(save, assets, pair, ledger, research, actions):
    check = save.require
    base = assets / "Base/assets/gameplay/data"

    def definition(table, index):
        rows = ET.parse(base / (table.lower() + "s.xml")).find(table + "s")
        return rows[index].get(table + "Type")

    check(definition("Unit", 26) == "UNIT_GALLEY" and
          definition("Resource", 26) == "RESOURCE_SILVER" and
          definition("Resource", 30) == "RESOURCE_TOBACCO", "collection indices")
    check([(t, name) for t, seat, name, _ in research if seat == 1 and name in
           ("TECH_CELESTIAL_NAVIGATION", "CIVIC_POLITICAL_PHILOSOPHY")] ==
          [(35, "TECH_CELESTIAL_NAVIGATION"), (45, "CIVIC_POLITICAL_PHILOSOPHY")],
          "earlier Classical discoveries")
    check(any(t == 88 and seat == 0 and name == "TECH_CURRENCY"
              for t, seat, name, _ in research), "Currency")
    for turn, seat, name, kind, points in [
            (24, 4, "UNIT_CREATED_FIRST_DOMAIN_SEA_IN_WORLD", 26, 3),
            (40, 0, "PLAYER_MET_MAJOR", 1, 1),
            (45, 1, "GOVERNMENT_ENACTED_TIER_1_FIRST", 3, 2),
            (48, 0, "UNIT_CREATED_FIRST_DOMAIN_SEA", 26, 2),
            (51, 0, "FIRST_LUXURY_RESOURCE_MONOPOLY_IN_WORLD", 26, 3),
            (63, 0, "PLAYER_MET_MAJOR", 5, 1),
            (67, 2, "FIRST_INDUSTRY_IN_WORLD", 12, 3),
            (88, 0, "FIRST_INDUSTRY", 30, 1)]:
        key = "MOMENT_" + name
        row, = [e for e in ledger if e["turn"] == turn and e["seat"] == seat and
                e["kind"] in (key, save.type_id(key))]
        check(row["extra"][0][1] == kind and row["score"] == points, key)
        if name == "FIRST_INDUSTRY":
            check(row["x"] + 84 * row["y"] == 3234, "Tobacco Industry")
    pair["early_deals"] = [(a["turn"], a["other"]) for a in actions
                           if a["kind"] == "TRADE_DEAL" and a["turn"] <= 63]
    for key, sites in [("SILVER", [3824, 3908, 3993]), ("TOBACCO", [2058, 3234, 3735])]:
        for stage in ("start", "end"):
            check([i for i, p in enumerate(pair[stage]["plots"])
                   if p.get("r") == "RESOURCE_" + key] == sites, key)


def sight_links(save, core, pair):
    # Visibility v6 stores explicit counts, then outgoing grants and
    # suspensions. Only direct unblocked donors enter combined sight.
    n = len(pair["end"]["plots"])
    marker = struct.pack("<5I", 0x11351026, 0, n, 84, n)
    offsets = [m.start() for m in re.finditer(re.escape(marker), core[:910000])]
    save.require(len(offsets) == 18 and offsets[0] == 7363, "visibility seats")
    sight, grants, blocks = [], [], []
    detection = []
    for seat, offset in enumerate(offsets[:16]):
        counts = struct.unpack_from(f"<{n}h", core, offset + 20)
        sight.append({i for i, count in enumerate(counts) if count > 0})
        layer = offset + 4 * (20 + 2*n)
        save.require(struct.unpack_from("<5I", core, layer) ==
                     (0xc1f3bebd, 4, n, 84, n), "explicit hidden layer")
        hidden = struct.unpack_from(f"<{n}h", core, layer + 20)
        detection.append([sum(hidden), sum(x > 0 for x in hidden),
                          [i for i, x in enumerate(hidden) if x and i not in sight[-1]]])
        r = save.Reader(core, offset + 5 * (20 + 2*n))
        for table in (grants, blocks):
            links = {}
            for _ in range(r.count()):
                version, player, strength = r.read("3i")
                save.require(version == 6 and strength > 0 and player not in links, "sight link")
                links[player] = strength
            table.append(links)
        save.require(grants[seat].get(seat) == 1 and seat not in blocks[seat], "own visibility")
    donors = [i for i in range(16) if 0 in grants[i] and 0 not in blocks[i]]
    save.require(donors == [0, 8, 10, 12, 14, 15] and grants[11] == {0: 1, 11: 1}
                 and len(sight[11]) == 36, "Zanzibar sight suspended")
    pair["zanzibar_exclusive"] = sorted(sight[11].difference(*(sight[i] for i in donors)))
    suspended = [(i, j) for i in range(16) for j in grants[i] if j in blocks[i]]
    save.require(sorted(suspended) == [(5, 6), (6, 5), (6, 7), (7, 6), (11, 0)],
                 "registered but suspended donors")
    save.require(all(v == 1 for table in grants for v in table.values()), "single donor grants")
    pair["blocked_detection"] = [detection[i] for i in (5, 6, 7, 11)]
    pair["sight_blocks"] = [[blocks[i][j], blocks[j][i]]
                            for i, j in [(11, 0), (2, 15), (7, 6), (1, 12)]]


def diplomacy(save, core, pair):
    check = save.require
    # OnDealEnacted and OnWarDeclared occurrences are stored globally,
    # before filtering by access. Keep both directions of each declaration.
    rows = []
    for name in ("TRADE_DEAL", "TRADE_RENEGE", "RECEIVE_DOW", "MAKE_DOW",
                 "FIND_NATURAL_WONDER", "CITY_STATE_INFLUENCE"):
        key = struct.pack("<I", save.type_id("GOSSIP_" + name)) * 2
        for hit in re.compile(re.escape(key)).finditer(core, 18591736, 18635232):
            turn, seat, version, value = struct.unpack_from("<iiiI", core, hit.end())
            check(version == 6, "gossip version")
            rows.append((hit.start(), (turn, name, seat, value)))
    ordered = [item for _, item in sorted(rows)]
    check([(t, minor) for t, kind, seat, minor in ordered
           if not seat and kind == "CITY_STATE_INFLUENCE" and minor in (10, 11)] ==
          [(114, 11), (129, 10), (129, 10), (136, 10), (136, 11)], "Trade influence leads")
    wars = [row for row in ordered if row[1].endswith("_DOW")]
    check(len(wars) == 382 and all(
        first == (t, "RECEIVE_DOW", target, actor) and name == "MAKE_DOW"
        for first, (t, name, actor, target) in zip(wars[::2], wars[1::2], strict=True)),
        "war report order")
    check((84, "MAKE_DOW", 1, 12) in wars, "war on seat 12")
    access = save.Reader(core, 3081339)
    access.read("64i")
    check(access.read("64i")[1] == 93, "last closure by seat 1")
    dates = [item for item in ordered if item[0] in (93, 97) and
             (item[1] != "CITY_STATE_INFLUENCE" or item[2:] == (1, 11))]
    check(dates[7] == (97, "FIND_NATURAL_WONDER", 3, save.type_id("FEATURE_GIANTS_CAUSEWAY"))
          and pair["end"]["plots"][3408]["saved_owner"] == 14
          and pair["start"]["plots"][3409]["f"] == "FEATURE_GIANTS_CAUSEWAY",
          "Bologna survey")
    dates[7] = (*dates[7][:3], None)
    pair["war_reports"] = dates
    # The five earlier followers also answer seat 9 alongside the
    # liberated player. None declared against 15 in either direction.
    followers = sorted({a for t, name, a, b in wars if t == 136 and name == "MAKE_DOW"
                        and b == 2 and a >= 8})
    check(followers == [8, 10, 11, 12, 14] and
          [a for t, name, a, b in wars if t == 143 and name == "MAKE_DOW"
           and b == 9] == followers + [15], "followers before and after liberation")
    start = core.index(struct.pack("<III", 16, 64, 2016))
    clocks = []
    for a in [0] + followers:
        index = 2016 - 15 * 16 // 2 + a
        contact = struct.unpack_from("<Bi", core, start + 12 + 5*index)
        war, change = struct.unpack_from("<ii", core, start + 56480 + 8*index)
        check(contact == ((1, 140) if a == 0 else (0, -1)) and (war, change) == (-1, 140)
              and not any({x, y} == {a, 15} for _, _, x, y in wars), "neutral peace with 15")
        clocks.append([a, contact[1], change])
    check(save.Reader(core, 16042989).read("5i") == (51, 131072, 28, 39, 15)
          and save.Reader(core, 16042989 + 1123).string() == "LOC_CITY_NAME_PRESLAV",
          "liberated Preslav")
    pair["liberation_peace"] = clocks
    # The per-sender block flags follow the virtual delegation vector.
    # Compare both directions even where the last declarer changed.
    flags = {}
    virtual = {}
    for seat, offset in [(8, 12737427), (9, 13248933), (10, 13779256),
                         (11, 14255635), (12, 14747832), (13, 15226514),
                         (14, 15625938), (15, 16123342)]:
        check(all(struct.unpack_from("<i", core, offset + n)[0] == 64
                  for n in (0, 260, 520)), "influence vectors")
        for sender, n in enumerate(struct.unpack_from("<64i", core, offset + 264)):
            if n:
                virtual[sender, seat] = n
        flags[seat] = struct.unpack_from("<64B", core, offset + 524)
        check(set(flags[seat]) <= {0, 1}, "influence blocks")
    asymmetric = {(host, sender) for host in flags for sender in flags
                  if flags[host][sender] and not flags[sender][host]}
    check(asymmetric == {(host, sender) for host in (8, 10) for sender in (11, 12, 14)}
          and {(host, sender) for host in flags for sender in range(8) if flags[host][sender]}
          == {(12, 1), (15, 2)}, "all asymmetric influence blocks")
    check(virtual == {(0, 8): 2, (1, 9): 2, (2, 9): 2, (3, 11): 2, (4, 9): 2, (7, 10): 2},
          "virtual envoys from Messenger")
    check(struct.unpack_from("<8i", core, 12737427 + 4) == (3, 0, 0, 0, 2, 3, 3, 0)
          and struct.unpack_from("<ii", core, 12737427 + 640) == (0, 3),
          "seat 8 real delegations, patron and changes")

    pair["granada_reports"] = [[a, b] for t, name, a, b in ordered if t == 132 and
                               name in ("MAKE_DOW", "CITY_STATE_INFLUENCE") and 8 in (a, b)]
    pair["zanzibar_delegation"] = [struct.unpack_from("<i", core, 14255635 + 4 + 3 * 4)[0],
                                   virtual[3, 11]]
    check(all(struct.unpack_from("<i", core, offset + 4 + 3 * 4)[0] == 0
              for offset in (13779256, 14255635)), "no real Trade envoys after revival")

    def relation(a, b):
        index = 2016 - b * (b + 1) // 2 + a
        return struct.unpack_from("<ii", core, start + 56480 + 8*index)

    def declarations(a, b):
        return [[t, x, y] for t, name, x, y in wars if name == "MAKE_DOW"
                and {a, b} == {x, y}]

    sight_links(save, core, pair)
    check(declarations(0, 11) == [[t, 11, 0] for t in (97, 108, 111, 111)]
          and relation(0, 11) == (-1, 111) and declarations(6, 7) == [[143, 7, 6]],
          "Zanzibar and emergency declarations")
    marker = struct.pack("<I", save.type_id("GOSSIP_CONQUER_CITY")) * 2
    captures = [struct.unpack_from("<5i", core, hit.end())
                for hit in re.compile(re.escape(marker)).finditer(core, 18591736, 18635232)]
    check((65, 2, 6, 15, 393221) in captures and (121, 0, 6, 13, 1376274) in captures,
          "captures on both reset dates")
    check(declarations(2, 15) == [[52, 2, 15], [140, 15, 2]]
          and relation(2, 15) == (0x5064ce64, 140)
          and all(relation(a, 15) == (-1, 65) for a in (1, 5, 7)), "Preslav reset")
    check(declarations(1, 12) == [[84, 1, 12], [102, 12, 1]]
          and relation(1, 12) == (-1, 131), "seat 12 peace")
    pair["former_attackers"] = [flags[15][2], flags[12][1]]
    pair["seat_thirteen_blocks"] = []
    for other in (11, 12, 14):
        a, b = sorted((other, 13))
        edges = declarations(a, b)
        check(len(edges) == 4 and all(t == 115 for t, _, _ in edges)
              and {x for _, x, _ in edges} == {a, b}
              and relation(a, b) == (-1, 121), "seat 13 reset")
        pair["seat_thirteen_blocks"].append([flags[13][other], flags[other][13]])
    check(struct.unpack_from("<8i", core, 13248933 + 4) == (1, 4, 4, 0, 5, 1, 0, 0)
          and struct.unpack_from("<8i", core, 13248933 + 264) == (0, 2, 2, 0, 2, 0, 0, 0)
          and struct.unpack_from("<ii", core, 13248933 + 640) == (4, 7),
          "seat 9 real and virtual delegations, patron and changes")
    check((119, "CITY_STATE_INFLUENCE", 6, 8) in ordered, "seat 8 challenge")
    edges = [(t, a, b) for t, name, a, b in wars if name == "MAKE_DOW" and
             113 <= t <= 114 and 8 in (a, b) and a in flags and b in flags]
    check([a for t, a, b in edges if {a, b} == {8, 11}] == [8, 8, 8, 11],
          "Zanzibar declares last")
    pair["withdrawal_wars"] = edges
    pair["withdrawal_blocks"] = []
    for b in (11, 12, 14):
        index = 2016 - b * (b + 1) // 2 + 8
        check(struct.unpack_from("<ii", core, start + 56480 + 8*index) == (-1, -1),
              "no residual treaty")
        pair["withdrawal_blocks"].append([flags[8][b], flags[b][8]])
    pair["seat_nine_reports"] = [[a, b] for t, name, a, b in ordered
                                 if t == 143 and 9 in (a, b) and
                                 name in ("MAKE_DOW", "CITY_STATE_INFLUENCE")]
    for b in followers + [15]:
        lo, hi = sorted([9, b])
        index = 2016 - hi * (hi + 1) // 2 + lo
        check(flags[9][b] == flags[b][9] == 1 and
              struct.unpack_from("<ii", core, start + 56480 + 8*index) == (0x5064ce64, 143),
              "reciprocal suzerain declarations")
    check([t for t, name, a, b in wars if name == "MAKE_DOW" and a == 0 and b == 2]
          == [136], "war with route 52 recipient")

    # Match the monotonically assigned enacted IDs against all eight
    # Treasury v10 reference lists, including items destroyed by cleanup.
    deals = [(t, a, b) for t, name, a, b in ordered if name == "TRADE_DEAL"]
    check(len(deals) == 76, "enacted deal count")
    parties = {}
    for seat, offset in enumerate((3166942, 6640427, 7289795, 8104939,
                                   8779689, 9512338, 10395074, 11490657)):
        r = save.Reader(core, offset)
        check(r.read("11i")[0] == 10 and r.count() == 61, "treasury layout")
        r.read("Ii" * 61)
        for _ in range(r.count()):
            parties.setdefault(r.read("ii"), []).append(seat)
    check(len(parties) == 43 and all(1000 <= d < 1076 and
          sorted(deals[d - 1000][1:]) == seats for (d, _), seats in parties.items()),
          "recurring Gold counterparties")
    pair["early_gold_items"] = [[d, item, *deals[d - 1000]]
                                for d, item in sorted(parties) if d <= 1012]


def events(save, core, assets, pair):
    check = save.require
    ledger = moments.timeline(core, save, assets / "DLC/expansion2/data")
    all_research = list(research_218.research(save, core, assets))
    research = [(t, name) for t, seat, name, _ in all_research if seat == 0]
    opening = [(t, name) for t, name in research if t <= 31]
    check(opening == [(19, "TECH_IRRIGATION"), (25, "TECH_ANIMAL_HUSBANDRY"),
                       (31, "CIVIC_FOREIGN_TRADE")], "opening research")
    early = [(e["turn"], e["seat"], e["kind"], e["score"], e["x"] + 84 * e["y"] if e["x"] >= 0 else None)
             for e in ledger if e["turn"] <= 31 and e["score"] and
             (e["seat"] == 0 or (e["turn"] <= 15 and "PANTHEON" in str(e["kind"])))]
    check(early == [(12, 0, "MOMENT_GOODY_HUT_TRIGGERED", 1, 3400),
                    (14, 7, "MOMENT_PANTHEON_FOUNDED_FIRST_IN_WORLD", 2, None),
                    (15, 0, "MOMENT_GOODY_HUT_TRIGGERED", 1, 4074),
                    (15, 0, "MOMENT_PANTHEON_FOUNDED", 1, None),
                    (18, 0, "MOMENT_BARBARIAN_CAMP_DESTROYED", 2, 3907),
                    (26, 0, "MOMENT_FIND_NATURAL_WONDER_FIRST_IN_WORLD", 3, None)], "early moments")
    check([e["extra"][0][1] for e in ledger if e["turn"] <= 15
           and "PANTHEON" in str(e["kind"])] == [0, 6], "pantheon sequence")
    r = save.Reader(core, 2414218)
    check(r.read("ii") == (1, 8), "Goody Hut v1")
    counts = dict(r.read("Ii") for _ in range(8))
    check([counts[save.type_id("GOODYHUT_" + k)] for k in
           "CULTURE GOLD FAITH MILITARY SCIENCE SURVIVORS DIPLOMACY".split()]
          == [1, 1, 1, 1, 2, 1, 0] and sum(counts.values()) == 7, "village categories")
    check([t["turn"] for t in pair["turns"] if t["stats"].get("GoodyHutsPopped")]
          == [12, 15, 72, 77, 80, 112, 117], "village dates")

    # Modifier object pool v4. Unit and city references carry the
    # owner's local ID including its generation.
    def reference(offset, uid, local):
        ident, live, version, tag, v, seat, packed, extra = save.Reader(core, offset).read("iBB16s4i")
        check((ident, live, version, v, seat, packed, extra) == (uid, 1, 1, 2, 0, local, 0),
              "object reference")
        return tag

    scout = reference(18718469, 774, 196608)
    check(scout == reference(18718645, 823, 262146), "Scout references")
    capital = reference(18717121, 611, pair["cities"][0]["id"])
    check(capital != scout and capital == reference(18725863, 1656, pair["cities"][3]["id"])
          and pair["cities"][3]["plot"] == 3319, "city references")
    for offset, local in ((3167826, 196608), (3179428, 262146)):
        check(struct.unpack_from("<iiI", core, offset) == (28, local, save.type_id("UNIT_SCOUT")),
              "Scout instance")
    check(pair["totals"]["UnitsTrainedByType"]["UNIT_SCOUT"] == 2, "Scout total")

    r = save.Reader(core, 18978482)
    check(r.read("Bii") == (5, 5978, 1162), "modifier system")
    names = []
    for _ in range(1162):
        check(r.read("B") == (3,), "definition version")
        names.append(r.string())
        r.read("I2B")
        r.string()
        r.string()
        for _ in range(6 * r.count()):
            r.string()
        r.read("BHHB")
    rows = []
    modifiers = {}
    for _ in range(r.count()):
        owner, key = r.read("ii")
        subjects = r.read("i" * r.count())
        active, was, serial = r.read("BBi")
        tracked = r.read("i" * r.count())
        ignored = r.read("i" * r.count())
        if serial in (832, 834, 836, 837, 838):
            check(334 in tracked and 334 not in ignored, "Zanzibar still tracks Indonesia")
        if active and was:
            modifiers[serial] = owner, names[key], subjects
        if owner in (774, 823) and names[key].startswith("GOODY_"):
            check(active == was == 1 and subjects == tracked and not ignored, "village modifier")
            rows.append((serial, owner, names[key], subjects))
        if names[key] == "LADY_OF_THE_REEDS_PRODUCTION2":
            check(serial == 1252 and subjects[0] == 611 and len(subjects) == 27, "pantheon cities")
            rows.append((serial, owner, names[key], (subjects[0],)))
    check(r.string() == "GAME_EFFECTS" and rows == [
        (1206, 774, "GOODY_MILITARY_GRANT_SCOUT", (611,)),
        (1251, 823, "GOODY_GOLD_SMALL_MODIFIER", (823,)),
        (1252, 880, "LADY_OF_THE_REEDS_PRODUCTION2", (611,)),
        (2254, 823, "GOODY_SURVIVORS_GRANT_BUILDER", (1656,)),
        (2363, 823, "GOODY_SCIENCE_GRANT_ONE_TECH_BOOST", (823,))], "reward order")
    # The first two serials precede the pantheon. They exhaust the
    # two village moments before that event, in the same order.
    pair["opening_events"] = [[moment[0], moment[4], modifier[2]]
                              for moment, modifier in zip((early[0], early[2]), rows[:2], strict=True)]
    pair["opening_research"] = opening
    governor_titles(save, core, pair, research, modifiers)
    actions = actions_218.actions(save, core, assets, pair)
    diplomacy(save, core, pair)
    disasters_218.audit(save, core, pair)
    check(any(row["kind"] == "CITY_LIBERATED" and row["turn"] == 140
              and row["other"] == 15 and row["city"] == 131072 for row in actions),
          "seat 15 liberation")
    classical(save, assets, pair, ledger, all_research, actions)
    trading_posts(save, core, pair)
    construction_tables(save, core, pair)
    harbors(save, core, pair, research, ledger, modifiers, actions)
    pair["opening_policies"] = [[e["turn"], e["name"]]
                                for e in actions
                                if e["kind"] == "POLICY_ENACTED" and e["turn"] < 57]


if __name__ == "__main__":
    reader, finish, assets, path = map(Path, sys.argv[1:])
    sys.path.insert(0, str(reader / "tools/gotm"))
    import save

    pair = json.loads(path.read_text())
    events(save, save.game_core(finish)[0], assets, pair)
    json.dump(pair, sys.stdout)
