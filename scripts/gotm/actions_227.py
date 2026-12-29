"""Gaul's dated signals. The private ledger precedes report visibility filtering."""

from collections import Counter
import re
import struct


def stationary_sight(core, save, pair, offsets):
    # Remove the saved Unit v28 sight arrays from the explicit counts.
    # This leaves the two Plot v6 sources without assuming any unit paths
    # or recomputing footprints against potentially changed terrain.
    result = pair["stationary_sight"] = {}
    witnesses = pair["survey_witnesses"] = []
    units = {save.type_id(name): name for name in pair["totals"]["UnitsTrainedByType"]}
    for name in ("HEAVY_CHARIOT", "PIKE_AND_SHOT", "INFANTRY", "AT_CREW"):
        units[save.type_id("UNIT_" + name)] = "UNIT_" + name
    for seat, start, end, count in [(0, 3909859, 4149434, 40), (9, 22768584, 22786000, 3),
                                    (11, 24173118, 24196500, 4), (14, 26272955, 26290500, 3),
                                    (16, 27699204, 27711000, 2)]:
        sight = list(struct.unpack_from("<4536h", core, offsets[seat] + 20))
        if seat == 0:
            layer = offsets[seat] + 4 * 9092
            save.require(struct.unpack_from("<5I", core, layer) ==
                         (0xc1f3bebd, 4, 4536, 84, 4536), "hidden visibility layer")
            hidden = list(struct.unpack_from("<4536h", core, layer + 20))
            detectors = []
        ids = set()
        for m in re.compile(re.escape(struct.pack("<i", 28))).finditer(core, start, end):
            pos = m.start() + 8
            uid, key = struct.unpack_from("<iI", core, pos - 4)
            if key not in units:
                continue
            x, y, _, owner = struct.unpack_from("<4i", core, pos + 20)
            size, = struct.unpack_from("<i", core, pos + 354)
            origin = 84 * y + x
            save.require(owner == seat and uid not in ids and 0 < size <= 91 and
                         struct.unpack_from("<ii", core, pos + 358) == (0, origin),
                         "unit sight header")
            ids.add(uid)
            if seat == 0:
                see_hidden, = struct.unpack_from("<i", core, pos + 342)
                save.require(see_hidden in (-1, 0), "hidden visibility type")
                if see_hidden == 0:
                    detectors.append([units[key], origin])
            for ring, i in struct.iter_unpack("<ii", core[pos+358:pos+358+8*size]):
                save.require(0 <= ring <= 5 and 0 <= i < len(sight) and sight[i] > 0,
                             "unit sight contribution")
                sight[i] -= 1
                if seat == 0 and (ring < 2 or
                                  see_hidden == 0 and pair["end"]["plots"][i]["w"] ==
                                  (units[key] == "UNIT_PRIVATEER")):
                    hidden[i] -= 1
                if any(seat == donor and i == plot for donor, plot, _ in pair["survey_shared"]):
                    witnesses.append([seat, origin, units[key], i])
        save.require(len(ids) == count, "complete sight roster")
        if seat == 0:
            save.require(detectors == [["UNIT_SCOUT", 3726], ["UNIT_PRIVATEER", 3267]],
                         "closing land and naval detectors")
            save.require(Counter(hidden) == {0: 4522, 1: 14}, "unattributed hidden counts")
            pair["retained_detection"] = [i for i, value in enumerate(hidden) if value]
        result[seat] = [[i, value] for i, value in enumerate(sight) if value]


def surveyed_resources(core, save, pair, moments):
    # Seat zero Visibility v6. Revealed plots and the signed, explicit
    # resource layer are independent of the map's actual resource types.
    n = len(pair["end"]["plots"])
    save.require(struct.unpack_from("<iiiBi", core, 2806) == (6, 0, n, 0, n)
                 and core[2823:2823+n] == bytes([1]) * n, "complete satellite survey")
    save.require(struct.unpack_from("<5I", core, 25547) == (0xd180288f, 2, n, 84, n),
                 "seat zero resource layer")
    layer = struct.unpack_from(f"<{n}h", core, 25567)
    names = {}
    hidden = []
    for i, (value, plot) in enumerate(zip(layer, pair["end"]["plots"])):
        if value == -1:
            if "r" in plot:
                hidden.append(i)
        else:
            save.require(0 <= value < 54 and "r" in plot and
                         names.setdefault(value, plot["r"]) == plot["r"], "reported resource")
    save.require(len(set(names.values())) == len(names) and names[5] == "RESOURCE_FISH",
                 "resource indices")
    pair["survey_hidden"] = hidden

    # The first, second and fourth explicit layers hold sight counts,
    # improvements and routes. A nonempty improvement report can outlast
    # its improvement. Only join a name when the board still has one.
    def explicit(offset, index, tag):
        save.require(struct.unpack_from("<5I", core, offset) == (tag, index, n, 84, n),
                     "seat zero visibility layer")
        return struct.unpack_from(f"<{n}h", core, offset + 20)

    sight = explicit(7363, 0, 0x11351026)
    # Visibility v6 serializes explicit counts and outgoing links. Combined
    # sight can be reconstructed from each unblocked direct donor.
    shared = pair["survey_shared"] = []
    missing = pair["donor_missing"] = []
    offsets = [m.start() for m in re.finditer(
        re.escape(struct.pack("<5I", 0x11351026, 0, n, 84, n)), core[:1004298])]
    save.require(len(offsets) == 20 and offsets[0] == 7363, "visibility seats")
    for seat, offset in enumerate(offsets):
        counts = explicit(offset, 0, 0x11351026)
        resources = explicit(offset + 2 * (20 + 2*n), 2, 0xd180288f)
        cursor = offset + 5 * (20 + 2*n)

        def links():
            nonlocal cursor
            count, = struct.unpack_from("<i", core, cursor)
            cursor += 4
            players = set()
            for _ in range(count):
                version, player, strength = struct.unpack_from("<3i", core, cursor)
                save.require(version == 6 and strength > 0, "visibility link")
                players.add(player)
                cursor += 12
            return players

        outgoing, blockers = links(), links()
        expected = {seat}
        if seat >= 8:
            patron = pair["minor_imports"][seat-8]["patron"]
            if patron >= 0:
                expected.add(patron)
        save.require(outgoing == expected and outgoing.isdisjoint(blockers)
                     and 0 not in blockers and (seat or not blockers),
                     "closing sight links and blockers")
        if seat and 0 in outgoing - blockers:
            save.require(8 <= seat < 20 and pair["minor_imports"][seat-8]["patron"] == 0,
                         "Gaul patronage")
            for i, value in enumerate(resources):
                if value == -1 and counts[i] and layer[i] >= 0:
                    missing.append([seat, i, counts[i], names[layer[i]]])
            for i in hidden:
                if counts[i] > 0:
                    save.require(not sight[i] and resources[i] >= 0 and
                                 names[resources[i]] == pair["end"]["plots"][i]["r"],
                                 "donor resource")
                    shared.append([seat, i, counts[i]])
    save.require(len(shared) == 7, "visible without Gaul resource reports")
    save.require(missing == [[11, 2713, 2, "RESOURCE_URANIUM"],
                             [12, 1758, 7, "RESOURCE_ALUMINUM"],
                             [14, 2789, 1, "RESOURCE_SHIPWRECK"]], "missing donor reports")
    stationary_sight(core, save, pair, offsets)
    improvements = explicit(16455, 1, 0xf7a356cf)
    routes = explicit(34639, 3, 0xa8a6f95c)
    kinds = {}
    counts = Counter()
    for plot, report, visible in zip(pair["end"]["plots"], improvements, sight):
        if "im" in plot:
            save.require(report >= 0 and kinds.setdefault(report, plot["im"]) == plot["im"],
                         "reported improvement")
            counts[bool(visible)] += 1
        elif report >= 0:
            counts["removed"] += 1
    save.require(len(set(kinds.values())) == len(kinds) and
                 counts == Counter({False: 376, True: 291, "removed": 47}),
                 "closing improvement layers")
    sites = [i for i in hidden if not sight[i] and improvements[i] >= 0]
    save.require(len(sites) == 14 and not sight[2382] and routes[2382] == -1 and
                 kinds[improvements[2382]] == "IMPROVEMENT_MOUNTAIN_TUNNEL",
                 "selective improvement reports")
    pair["survey_improvements"] = [[i, kinds[improvements[i]]] for i in sites]
    dated = pair["survey_builds"] = []
    for m in moments:
        if m["serial"] in (1574, 1732):
            i = 84 * m["y"] + m["x"]
            save.require(m["kind"].startswith("MOMENT_IMPROVEMENT_CONSTRUCTED_")
                         and m["extra"] == [(1386954814, improvements[i])]
                         and m["seat"] == pair["end"]["plots"][i]["saved_owner"]
                         and not sight[i], "dated improvement in fog")
            dated.append([m["turn"], m["seat"], i, kinds[improvements[i]]])


def actions(core, save, data, pair, moments):
    surveyed_resources(core, save, pair, moments)
    start, end = 33711548, 33785827
    save.require(struct.unpack_from("<ii", core, start - 8) == (3, 2849), "gossip ledger")
    # Every occurrence has two type hashes, turn, subject and payload version.
    headers = list(re.compile(rb"(?=(.{4})\1.{8}\x06\0\0\0)", re.S).finditer(core, start, end))
    headers = [hit.start() for hit in headers
               if 1 <= struct.unpack_from("<i", core, hit.start()+8)[0] <= 221
               and 0 <= struct.unpack_from("<i", core, hit.start()+12)[0] <= 65]
    save.require(len(headers) == 2849 and headers[0] == start and headers[-1] == end-24,
                 "gossip boundaries")
    names = {}
    assets = data.parents[2]
    for folder in [assets / "Base/assets/gameplay/data", data.parent.parent / "expansion1/data", data]:
        for path in folder.glob("*.xml"):
            for name in set(re.findall(r"\b(?:POLICY|GOVERNMENT|TECH|CIVIC|ERA|UNIT|BELIEF|PROJECT)_[A-Z0-9_]+\b",
                                       path.read_text(errors="ignore"))):
                names[save.type_id(name)] = name
    for plot in pair["start"]["plots"]:
        if plot.get("f"):
            names[save.type_id(plot["f"])] = plot["f"]
    research(core, save, pair, names)
    # FreeCities Manager v3 retains each period of independence, even
    # after a location changes hands and rebels again.
    pair["pressure_ages"] = [
        [m["turn"], m["seat"], m["kind"].split("_")[-2]] for m in moments
        if str(m["kind"]).startswith("MOMENT_GAME_ERA_STARTED_WITH_")]
    save.require(len(pair["pressure_ages"]) == 40, "major age moments")
    records = pair["independent_cities"] = []
    options = pair["independent_units"] = []
    r = save.Reader(core, 32608581)
    save.require(r.read("3i") == (3, 62, 4), "Free Cities manager")
    for index in range(r.count()):
        version, owner, serial, x, y, live, ticks, defenses, _, _ = r.read("5iB4i")
        save.require((version, owner, serial) == (5, 62, index) and live in (0, 1),
                     "independence instance")
        records.append([84*y+x, live, ticks, defenses])
        for size in (144, 138):
            save.require(r.count() == size, "inherited production vector")
            entries = dict(r.read("IB") for _ in range(size))
            save.require(len(entries) == size and set(entries.values()) <= {0, 1},
                         "inherited production flags")
            if size == 144:
                options.append([names[key] for key, can in entries.items() if can])
    # Stats v27 precedes the last reinforcement. In Unit v28 the tribe
    # index links both survivors to independence instance 5 at 2181.
    stats = save.Reader(core, 30565785).read("9i")
    save.require(stats == (27, 0, 0, 0, 75, 0, 0, 75, 0), "Free Cities military snapshot")
    pair["free_forces"] = stats[1:]
    # Treasury v10 precedes the unit list. The cached net income is Q8.
    treasury = save.Reader(core, 30570750).read("12i")
    save.require(treasury == (10, 0, 0, 0, 1, 0, 0, 0, 0, -1536, 0, 59),
                 "Free Cities treasury and improvement vector")
    pair["free_treasury"] = dict(balance=treasury[1], penalty=treasury[4], net=treasury[9])
    # The independent stock vector includes carried inventory from prior
    # accessions. No deposit worked by 2181 can supply Oil or Horses.
    for slot, name, stock, demand in [(1, "HORSES", 40, 0), (4, "OIL", 0, 1)]:
        key = save.type_id("RESOURCE_" + name)
        save.require(save.Reader(core, 30560725 + 20 * slot).read("I4i") ==
                     (key, 3, stock, 0, 0), "Free Cities strategic stock")
        for base, amount in [(30561317, 0), (30590419, demand)]:
            save.require(save.Reader(core, base + 8 * slot).read("Ii") == (key, amount),
                         "Free Cities extraction or unit demand")
    for pos, unit in [(30571298, "UNIT_MACHINE_GUN"), (30577023, "UNIT_INFANTRY")]:
        version, uid, key, x, y, owner, original, index = (
            save.Reader(core, pos).read("iiI16xii4xii58xi"))
        save.require(version == 28 and uid > 0 and key == save.type_id(unit) and
                     owner == original == 62 and index == 5 and records[index][0] == 2181 and
                     unit in options[index] and y == 24 and x in (80, 81),
                     "closing Free Cities defender")
    closing_claimants(core, save, pair)
    free_eras = pair["independent_eras"] = []
    counts = dict(POLICY_ENACTED=33, CHANGE_GOVERNMENT=4, ERA_CHANGED=8,
                  RESEARCH_TECH=71, CULTUREVATE_CIVIC=40, CITY_STATE_INFLUENCE=39,
                  FOUND_CITY=13, TRAIN_SETTLER=13, CREATE_PANTHEON=1, POWERED_CITY=15,
                  FIND_NATURAL_WONDER=5, PROJECT_STARTED=4, SPACE_RACE_PROJECT_COMPLETED=21)
    kinds = {save.type_id("GOSSIP_" + key): key for key in counts}
    gardens = save.type_id("BUILDING_HANGING_GARDENS")
    camps = pair["camp_clears"] = []
    resorts = []
    barkal = pair["barkal_starts"] = []
    placements = []
    rows = pair["actions"] = []
    alliances = []
    last = 0
    for pos, stop in zip(headers, headers[1:] + [end]):
        key, _, turn, owner, _, value = struct.unpack_from("<6I", core, pos)
        save.require(last <= turn, "gossip chronology")
        last = turn
        save.require(key != save.type_id("GOSSIP_SPY_NEUTRALIZE_GOVERNOR"),
                     "unexpected governor neutralization report")
        if key == save.type_id("GOSSIP_CLEAR_CAMP"):
            save.require(owner < 8 and stop-pos == 28 and struct.unpack_from("<I", core, pos+24)[0]
                         == save.type_id("IMPROVEMENT_BARBARIAN_CAMP"), "major camp clearance")
            if not owner:
                camps.append([turn, names[value]])
        if not owner and key == save.type_id("GOSSIP_BEACH_RESORT_CREATED"):
            save.require(stop-pos == 28, "resort coordinates")
            resorts.append([turn, value, struct.unpack_from("<I", core, pos+24)[0]])
        if key == save.type_id("GOSSIP_WONDER_STARTED") and owner in (0, 7):
            if struct.unpack_from("<I", core, pos+24)[0] == save.type_id("BUILDING_JEBEL_BARKAL"):
                barkal.append([turn, owner, value])
        if not owner and key == save.type_id("GOSSIP_WONDER_STARTED"):
            save.require(stop-pos == 28, "wonder payload")
            if struct.unpack_from("<I", core, pos+24)[0] == gardens:
                placements.append([turn, value])
        if key == save.type_id("GOSSIP_ALLIED") and 0 in (owner, value):
            save.require(stop-pos == 24, "alliance parties only")
            alliances.append((turn, owner, value))
        if owner == 62 and key == save.type_id("GOSSIP_ERA_CHANGED"):
            save.require(stop-pos == 28, "independent era transition")
            free_eras.append([turn, names[value], names[struct.unpack_from("<I", core, pos+24)[0]]])
        if owner or key not in kinds:
            continue
        kind = kinds[key]
        save.require(stop-pos == (28 if kind in ("ERA_CHANGED", "CITY_STATE_INFLUENCE") else 24),
                     f"payload {kind}")
        if kind == "ERA_CHANGED":
            value = [names[value], names[struct.unpack_from("<I", core, pos+24)[0]]]
        elif kind not in ("CITY_STATE_INFLUENCE", "FOUND_CITY", "POWERED_CITY"):
            value = names[value]
        rows.append([turn, kind, value])
    save.require(Counter(row[1] for row in rows) == counts, "Gaul action totals")

    # Alliance gossip identifies the parties, but gives neither treaty
    # kind nor level. It cannot add a donor to the closing sight table.
    save.require(alliances == [(118, 6, 0), (149, 6, 0)]
                 + [(162, seat, 0) for seat in (3, 1, 7, 2)] + [(180, 6, 0)]
                 + [(193, seat, 0) for seat in (3, 7, 1, 2)] + [(211, 6, 0)],
                 "Gaul alliance chronology")
    pair["resort_start"], = resorts
    cities = {c["id"]: c for c in pair["cities"]}
    save.require(len(placements) == 1 and placements[0][1] in cities, "Gardens host")
    pair["gardens_start"] = placements[0]
    launches = Counter(v.removeprefix("PROJECT_") for _, kind, v in rows
                       if kind == "SPACE_RACE_PROJECT_COMPLETED")
    save.require(len(launches) == 6 and all(pair["project_counts"][k] == count
                                            for k, count in launches.items()), "launch totals")
    foundings = [(t, uid) for t, kind, uid in rows if kind == "FOUND_CITY"]
    save.require(foundings == [(c["founded"], c["id"]) for c in pair["cities"][1:]
                                if c["founded"] is not None], "post-contact foundings")
    powered = [(t, uid) for t, kind, uid in rows if kind == "POWERED_CITY"]
    save.require({uid for _, uid in powered} == set(cities), "one first power per city")
    change = rows.index([208, "CHANGE_GOVERNMENT", "GOVERNMENT_SYNTHETIC_TECHNOCRACY"])
    save.require(rows[change-4:change] == [[208, "POWERED_CITY", c["id"]]
                                         for c in pair["cities"][-4:]], "T208 power order")


def research(core, save, pair, names):
    # The two components retain boost flags after discovery. Each stores
    # ownership, boosts and Q8 investment in the same definition order.
    accounts = pair["research_accounts"] = [{} for _ in pair["unused_envoys"]]
    for offset, size, first, total, flags, balances in (
            (3907317, 77, "TECH_POTTERY", "techs", "eurekas", "tech_progress_q8"),
            (3890976, 61, "CIVIC_CODE_OF_LAWS", "civics", "inspirations", "civic_progress_q8")):
        r = save.Reader(core, offset)
        rows = []
        for fmt in ("IB", "IB", "Ii"):
            save.require(r.count() == size, f"{total} count")
            rows.append([r.read(fmt) for _ in range(size)])
        known, boosts, progress = rows
        keys = [key for key, _ in known]
        save.require(len(set(keys)) == size and keys[0] == save.type_id(first)
                     and all([key for key, _ in row] == keys for row in (boosts, progress)),
                     f"{total} order")
        save.require(all(value in (0, 1) for row in (known, boosts) for _, value in row)
                     and sum(value for _, value in known) == pair["turns"][-1][total],
                     f"{total} flags")
        save.require(all(value >= 0 and (not complete or not value or
                         key == save.type_id("TECH_FUTURE_TECH"))
                         for (_, complete), (key, value) in zip(known, progress)),
                     f"remaining {total} investment")
        # Every seat retains all three vectors, including the barbarians
        # whose direct grants can leave balances on completed technologies.
        header = core[offset:offset+8]
        stride = 4 + size * 5
        starts = [m.start() for m in re.finditer(re.escape(header), core)
                  if core.startswith(header, m.start()+stride)
                  and core.startswith(header, m.start()+2*stride)]
        save.require(starts[0] == offset and len(starts) == len(accounts), "research seats")
        for pos, account in zip(starts, accounts):
            reader = save.Reader(core, pos)
            for fmt, field in (("IB", total), ("IB", flags), ("Ii", balances)):
                vector = [reader.read(fmt) for _ in range(reader.count())]
                save.require([k for k, _ in vector] == keys and
                             all(v >= 0 and (fmt == "Ii" or v <= 1) for _, v in vector),
                             "research account")
                account[field] = {names[k]: v for k, v in vector if v}
            # PlayerTechs v6 places the queue before the three vectors.
            # PlayerCulture writes its queue immediately after the vectors.
            if total == "techs":
                reader = save.Reader(core, pos - 24)
                save.require(reader.read("II") == (6, 1), "single tech selection")
                queue = [reader.read("I")[0]]
                prefix = "tech"
            else:
                queue = [reader.read("I")[0] for _ in range(reader.count(size))]
                prefix = "civic"
            save.require(all(k in keys for k in queue), "research queue")
            account[prefix + "_queue"] = [names[k] for k in queue]
            account[prefix + "_overflow_q8"] = reader.read("i")[0]
        pair[flags] = [names[key] for key, value in boosts if value]
        pair[balances] = {names[key]: value for key, value in progress if value}


def excavations(core, save, moments, pair):
    """Match extraction moments to deposits, gossip, global works and final slots."""
    eras = {save.type_id("ERA_" + key): i for i, key in enumerate(
        "ANCIENT CLASSICAL MEDIEVAL RENAISSANCE INDUSTRIAL".split())}
    eras[0xffffffff] = None
    r = save.Reader(core, 33509673)
    save.require(r.read("ii") == (2, 64), "site count")
    sites = {}
    for i in range(64):
        version, source, x, y, actor, era, other, target = r.read("5iIiI")
        plot = 84 * y + x
        save.require(version == 2 and plot not in sites and (source == 4) == (i >= 48),
                     "archaeological record")
        sites[plot] = (source, actor, eras[era], other, eras[target])

    keys = {save.type_id(f"GREATWORK_ARTIFACT_{i + 1}"): i for i in range(25)}
    r = save.Reader(core, 33872392)
    save.require(r.count() == 112, "global Great Works")
    works = []
    finds = []
    for index in range(112):
        version, key, origin, turn = r.read("iIii")
        name = r.string()
        save.require(version == 6, "Great Work version")
        works.append((key, origin, turn, name))
        if key in keys:
            finds.append((index, key, origin, turn, name))
    tag = struct.pack("<I", save.type_id("GOSSIP_ARTIFACT_EXTRACTED"))
    gossip = [struct.unpack_from("<iiiI", core, m.end())
              for m in re.finditer(re.escape(tag * 2), core)]
    digs = [m for m in moments if m["kind"] == "MOMENT_ARTIFACT_EXTRACTED"]
    save.require(len(gossip) == len(finds) == len(digs) == 14, "excavation signals")
    rows = pair["excavations"] = []
    for m, news, (index, key, origin, turn, name) in zip(digs, gossip, finds):
        plot = 84 * m["y"] + m["x"]
        source, actor, era, other, target = sites[plot]
        kind = keys[key]
        save.require(news == (turn, m["seat"], 6, key) and m["turn"] == turn
                     and m["extra"] == [(604219298, 167 + kind)] and m["score"] == 1
                     and origin in (actor, other)
                     and kind // 5 == min(e for e in (era, target) if e is not None),
                     f"artifact at {plot}")
        if m["seat"] == 0:
            save.require(name == "LOC_CITIZEN_GAUL_MODERN_FEMALE_9", "excavator")
            rows.append([turn, plot, index, kind, origin, *sites[plot]])

    # Sequential collection rows, including all empty slots.
    def collection(reader, building, kind, count):
        save.require(reader.read("Ii") == (save.type_id("BUILDING_" + building), count),
                     building)
        slots = []
        for _ in range(count):
            version, slot_kind, index = reader.read("iii")
            save.require((version, slot_kind) == (10, kind) and -1 <= index < len(works), building)
            slots.append(index)
        return slots

    r = save.Reader(core, 3498208)
    save.require(collection(r, "PALACE", 4, 1) == [-1] and
                 collection(r, "AMPHITHEATER", 6, 2) == [-1, -1], "capital empty slots")
    art = collection(r, "MUSEUM_ART", 0, 3)
    save.require(-1 not in art and len(set(art)) == 3, "full Art Museum")
    save.require(collection(r, "BROADCAST_CENTER", 3, 1) == [-1], "capital music")
    r = save.Reader(core, 3545948)
    save.require(collection(r, "AMPHITHEATER", 6, 2) == [-1, -1] and
                 collection(r, "MUSEUM_ARTIFACT", 1, 3) == [row[2] for row in rows] and
                 collection(r, "BROADCAST_CENTER", 3, 1) == [-1], "Gaul artifact collection")
    for building, site, center in (("MUSEUM_ART", 3173, 3427), ("MUSEUM_ARTIFACT", 3006, 2924)):
        save.require([c["plot"] for c in pair["cities"]
                      if c["live_buildings"].get("BUILDING_" + building) == site] == [center],
                     building)
    artists = {save.type_id("GREATWORK_" + key): (person, int(key[-1]) - 1)
               for key, person in (("TOHAKU_1", "HASEGAWA_TOHAKU"),
                                   ("BEHZAD_2", "KAMAL_UD_DIN_BEHZAD"),
                                   ("YING_3", "QIU_YING"))}
    displays = pair["landscapes"] = []
    for index in art:
        key, origin, turn, name = works[index]
        person, ordinal = artists[key]
        save.require(name == "LOC_GREAT_PERSON_INDIVIDUAL_" + person + "_NAME", "artist")
        displays.append([index, person.lower(), ordinal, origin, turn])

    # Gaul's parallel civic vectors preserve Inspiration flags after completion.
    r = save.Reader(core, 3890976)
    vectors = []
    for fmt in ("IB", "IB", "Ii"):
        save.require(r.count() == 61, "civic count")
        vectors.append([r.read(fmt) for _ in range(61)])
    keys = [k for k, _ in vectors[0]]
    save.require(len(set(keys)) == 61 and keys[0] == save.type_id("CIVIC_CODE_OF_LAWS")
                 and all([k for k, _ in v] == keys for v in vectors), "Gaul civic order")
    heritage = save.type_id("CIVIC_CULTURAL_HERITAGE")
    pair["cultural_heritage"] = [dict(v)[heritage] for v in vectors]


def attractions(core, save, pair):
    """Seat zero's Culture arrays followed by the counted Tourism locations."""
    r = save.Reader(core, 3892115)
    for fmt in ("i", "B", "i"):
        save.require(r.count() == 64, "culture vector size")
        r.read(fmt * 64)
    modifier, *_, visitors = r.read("10i")
    save.require(modifier == 40 and r.count() == 64 and sum(r.read("64i")) == visitors == 87,
                 "closing Tourism modifier and visitor sources")
    save.require(r.read("ii") == (0, -1), "trade and automatic theme")
    sites = pair["attractions"] = {}
    for _ in range(r.count(4536)):
        plot, lifetime = r.read("ii")
        save.require(0 <= plot < 4536 and plot not in sites, "unique Tourism location")
        origin, count = r.read("ii") if r.count(1) else (-1, 0)
        save.require(origin == -1 and count >= 0, "aggregate tourist count")
        sites[plot] = [lifetime, count]
    save.require(len(sites) == 230 and sum(x for x, _ in sites.values()) == 12840
                 and sum(n for _, n in sites.values()) == visitors, "Gaul attraction totals")


def closing_claimants(core, save, pair):
    # City v51, CulturalIdentity v14. PlayerIdentityPresence is a packed
    # 13-byte record. In particular an accession need not clear this list.
    cities = pair["closing_claimants"] = {}
    for start, pos in [(13308472, 13331194), (3666679, 3689431),
                       (6559754, 6582055), (30519521, 30541442)]:
        version, uid, x, y, owner, founder, prior, liberator, again, pop, capital = (
            save.Reader(core, start).read("10iB"))
        plot = y * 84 + x
        save.require((version, again, prior, liberator, capital) == (51, uid, owner, -1, 0)
                     and pair["end"]["plots"][plot]["saved_owner"] == owner,
                     "closing city ownership")
        if owner != 62:
            city, = [c for c in pair["city_entities"]
                     if c["plot"] == plot and c["owner"] == owner and c["id"] == uid]
            save.require(city["Population"]["221"] == pop, "closing population")
        r = save.Reader(core, pos)
        version, loyalty, change = r.read("iii")
        save.require(version == 14, "cultural identity version")
        claims = []
        for _ in range(r.count()):
            version, seat, total, rejected = r.read("iiiB")
            save.require(version == 14 and 0 <= seat < 8 and total > 0 and not rejected,
                         "unrejected major claimant")
            claims.append([seat, total])
        outcome, turns, transfer = r.read("iii")
        save.require(transfer == -1, "unexpected pending transfer")
        cities[plot] = dict(owner=owner, founder=founder, population=pop, claims=claims,
                            loyalty=loyalty, change=change, outcome=outcome, turns=turns)
