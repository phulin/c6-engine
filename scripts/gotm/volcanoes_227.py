"""Validate Gaul's early domestic route, eruption and founding records."""

import json
from pathlib import Path
import re
import struct
import sys

from fertility import read
from fuel_227 import attach_fuel
from imports_227 import growth
from moments import timeline
from projects_227 import city_power, rates
from ratings_222 import ratings
from wonder_losses_222 import foreign_wonders


def placement(core, save, pair, moments, reader):
    # District v15 uses the owner's serial in the high half and the
    # recycled slot in the low half. Match by plot, packed city and type.
    # A keyed construction history retains removed plants and internal
    # rockets. Check the independent live plot array by Monument location.
    marker = struct.pack("<II", 138, save.type_id("BUILDING_MONUMENT"))
    locations = {}
    neighbors = {}
    for m in re.finditer(re.escape(marker), core):
        start = m.start() + 4
        rows = dict(struct.iter_unpack("<Ih", core[start:start + 138 * 6]))
        center = rows[save.type_id("BUILDING_MONUMENT")]
        if center in (2634, 3479):
            # Foreign Buddhist neighbors with a Monument at the center.
            save.require(center not in pair.get("religion", {}), "duplicate neighbor")
            growth(core, save, start, center, pair, foreign=True)
        source = center
        if center == 2992:
            # A separate, earlier construction vector lists the Monument.
            continue
        if center == -1:
            # Four foreign cities have no Monument. The Market is on the
            # Commercial Hub of city 524293, the other buildings on centers.
            for name, plot, home in (("GRANARY", 2288, 2288), ("GRANARY", 1921, 1921),
                                     ("WALLS", 2514, 2514), ("MARKET", 3077, 2992)):
                if rows.get(save.type_id("BUILDING_" + name)) == plot:
                    source = home
        if source in (2288, 2546, 2791, 3583, 2329, 1992, 2417, 2337, 1921,
                      2514, 2851, 2992, 2656, 1675, 2763):
            entity = [c for c in pair["city_entities"] if c["plot"] == source and "221" in c["Population"]]
            owner, city = (entity[0]["owner"], entity[0]["id"]) if entity else (None, 65536)
            if source == 2992:
                hub = struct.pack("<4I", 3077 % 84, 3077 // 84, city, save.type_id("DISTRICT_COMMERCIAL_HUB"))
                save.require(core.count(hub) == 1, "foreign Market")
            save.require(source not in neighbors.get("religion", {}) and len(rows) == 138, "pressure source")
            growth(core, save, start, source, neighbors, foreign=True)
            neighbors["religion"][source]["owner"] = owner
            site = rows[save.type_id("BUILDING_SHRINE")]
            if site >= 0:
                marker_site = struct.pack("<4I", site % 84, site // 84, city,
                                          save.type_id("DISTRICT_HOLY_SITE"))
                pos, = [hit.start() for hit in re.finditer(re.escape(marker_site), core)]
                save.require(struct.unpack_from("<i", core, pos-8)[0] == 15
                             and struct.unpack_from("<i", core, pos+36)[0] == 1, "Holy Site")
                neighbors["religion"][source]["holy_site"] = site
        if center in {c["plot"] for c in pair["cities"]}:
            save.require(len(rows) == 138 and center not in locations, "building locations")
            locations[center] = rows
            city_power(core, save, start, center, pair)
            growth(core, save, start, center, pair)
            # Building, non-wonder, unit and district factors precede
            # the river entries and the keyed district table.
            queue = save.Reader(core, start - 10211)
            building, ordinary, unit, district, river_b, river_d, count = queue.read("7i")
            save.require((ordinary, river_b, river_d, count) == (256, 256, 256, 50),
                         "production-kind factors")
            pair.setdefault("kilwa_rates", {})[center] = [building, unit, district]
            # The BuildQueue multiplier vector precedes the location vector.
            pair.setdefault("project_rates", {})[center] = rates(core, save, start - 329)
    pair["pressure_neighbors"] = neighbors["religion"]
    save.require(len(pair["pressure_neighbors"]) == 15, "foreign pressure neighbors")
    founded = struct.pack("<4I", 7, save.type_id("RELIGION_CATHOLICISM"), 3, 55)
    record, = re.finditer(re.escape(founded), core)
    x, y = struct.unpack_from("<2i", core, record.end())
    pair["catholic_holy_city"] = x + 84*y
    for city in pair["cities"]:
        rows = locations[city["plot"]]
        city["live_buildings"] = {k: rows[save.type_id(k)] for k in city["building_keys"]
                                  if rows[save.type_id(k)] >= 0}

    sites = {}
    pair["district_prices"] = {}
    for city in pair["cities"]:
        center = dict(plot=city["plot"], type="DISTRICT_CITY_CENTER")
        for row in [center] + city["districts"] + city["wonders"]:
            plot = row["plot"]
            kind = row["type"] if row["type"].startswith("DISTRICT_") else "DISTRICT_WONDER"
            key = struct.pack("<4I", plot % 84, plot // 84, city["id"], save.type_id(kind))
            save.require(core.count(key) == 1, f"district at {plot}")
            version, uid = struct.unpack_from("<II", core, core.index(key)-8)
            save.require(version == 15 and uid >> 16 not in sites, "district serial")
            if kind == "DISTRICT_HARBOR":
                cost, complete = struct.unpack_from("<ii", core, core.index(key) + 32)
                save.require(cost > 0 and complete == 1, "Harbor construction account")
                pair["district_prices"][plot] = cost
            sites[uid >> 16] = [plot, uid & 65535]
    save.require(len({s[1] for s in sites.values()}) == len(sites), "district slots")
    pair["district_slots"] = [sites.get(n) for n in range(1, 21)]

    # The first Stats block belongs to seat zero. Anchor its lost-site
    # vector between the project counts and cached yield keys.
    marker = struct.pack("<II", 38, save.type_id("PROJECT_REPAIR_OUTER_DEFENSES"))
    yields = "FOOD PRODUCTION GOLD SCIENCE CULTURE FAITH".split()
    keys = tuple(save.type_id("YIELD_" + k) for k in yields)
    for match in re.finditer(re.escape(marker), core):
        start = match.start() + 4 + 38 * 8
        count, = struct.unpack_from("<I", core, start)
        if count > 38:
            continue
        cached = struct.unpack_from("<13I", core, start + 4 + 4 * count)
        if cached[0] == 6 and cached[1::2] == keys:
            lost, = struct.unpack_from(f"<{count}I", core, start + 4)
            save.require(lost == 3341, "lost wonder")
            # The two live Science VP attributes follow the Favor fields
            # and precede the save's 144 keyed unit counters.
            units = match.start() - 4 - 144 * 8
            favor, _, distance, speed, size, first = struct.unpack_from("<6I", core, units - 16)
            save.require((size, first) == (144, save.type_id("UNIT_SETTLER")), "unit counters")
            save.require(favor == pair["turns"][-1]["stats"]["Favor"], "last Favor")
            pair["expedition_q8"] = [distance, speed]
            stats = pair["turns"][-1]["stats"]
            peaks = ratings(core, stats, save)
            prefix = struct.pack("<11I", 27, peaks["melee"], peaks["ranged"],
                                 peaks["bombard"], peaks["total"], peaks["gold"],
                                 peaks["air"], peaks["land"], peaks["naval"],
                                 stats["BarbariansKilled"], stats["BarbarianCampsCleared"])
            # v27 stores eight counters between camps cleared and levy spending.
            # Between spending and the unit vector are variable length records.
            begin, = re.finditer(re.escape(prefix), core)
            levy, = struct.unpack_from("<i", core, begin.end() + 8 * 4)
            save.require(begin.start() < units and levy >= 0, "levy account")
            pair["gold_spent_levying"] = levy
            pair["training_peaks"] = [peaks[k] for k in ("melee", "ranged", "bombard")]
            built = dict(struct.iter_unpack("<II", core[units+4:match.start()]))
            save.require(len(built) == size, "duplicate unit counter")
            pair["unit_counts"] = {
                k: built[save.type_id("UNIT_" + k)] for k in (
                    "QUADRIREME", "IRONCLAD", "TREBUCHET", "MODERN_ARMOR",
                    "FIELD_CANNON", "GREAT_ADMIRAL", "KNIGHT", "TANK", "CUIRASSIER",
                )
            }
            # Player Units stores current costs immediately before the Q8
            # multipliers. Both tables use the Stats collection order.
            marker_unit = struct.pack("<II", size, first)
            price = core.index(marker_unit, start)
            scale = price + 4 + size * 8
            save.require(core.startswith(marker_unit, scale), "unit production multipliers")
            prices = dict(struct.iter_unpack("<Ii", core[price+4:scale]))
            scales = dict(struct.iter_unpack("<Ii", core[scale+4:scale+4+size*8]))
            save.require(list(built) == list(prices) == list(scales), "unit vector order")
            pair["civilian_costs"] = {
                name: [built[key], prices[key], scales[key]]
                for name in ("SETTLER", "BUILDER", "TRADER")
                for key in [save.type_id("UNIT_" + name)]
            }
            counts = dict(struct.iter_unpack("<II", core[match.start()+4:start]))
            save.require(len(counts) == 38, "duplicate project counter")
            pair["project_counts"] = {
                key: counts[save.type_id("PROJECT_" + key)] for key in (
                    "CONVERT_REACTOR_TO_COAL", "CONVERT_REACTOR_TO_URANIUM",
                    "CONVERT_REACTOR_TO_OIL", "ENHANCE_DISTRICT_CAMPUS", "LAUNCH_EARTH_SATELLITE",
                    "LAUNCH_MOON_LANDING", "LAUNCH_MARS_BASE",
                    "LAUNCH_EXOPLANET_EXPEDITION", "ORBITAL_LASER", "TERRESTRIAL_LASER",
                )
            }
            break
    else:
        raise ValueError("missing Stats block")
    win, = [m for m in moments if m["kind"].endswith("_ERA_WONDER") and m["turn"] == 98]
    host, = [c for c in pair["city_entities"]
             if c["owner"] == win["seat"] and c["plot"] == win["x"] + win["y"] * 84]
    wonders = foreign_wonders(core, save.vocabulary(reader), pair["end"], host["owner"], host["id"])
    save.require(win["kind"].endswith("PAST_ERA_WONDER") and
                 set(wonders.values()) == {"BUILDING_JEBEL_BARKAL", "BUILDING_UNIVERSITY_SANKORE"},
                 "rival wonders")
    site, = [plot for plot, name in wonders.items() if name == "BUILDING_JEBEL_BARKAL"]
    pair["wonder_race"] = [win["turn"], win["seat"], host["plot"], site]
    pair["lost_wonder_plot"] = lost


def main(reader, finish, data):
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(reader.resolve() / "tools/gotm"))
    import save

    pair = json.load(sys.stdin)
    core, seat = save.game_core(finish)
    save.require(seat["leader"] == "LEADER_AMBIORIX", "expected Gaul")
    board = pair["end"]
    extra = read(save, core, board["plots"])
    ring = [3085, 3169, 3252, 3253]
    gains = [extra[p] for p in ring]
    # HistoricalEvent v4 records totals rather than individual yield rolls.
    eruptions = []
    for severity in ("GENTLE", "CATASTROPHIC", "MEGACOLOSSAL"):
        code = save.type_id("RANDOM_EVENT_VOLCANO_" + severity)
        marker = struct.pack("<II", 4, code)
        for m in re.finditer(re.escape(marker), core):
            event = struct.unpack_from("<12i", core, m.end())
            if event[3:5] == (3168, 3168):
                eruptions.append((event[6], severity, *event[8:]))
    save.require(sorted(eruptions) == [(29, "GENTLE", 0, 0, 0, 2),
                                       (186, "MEGACOLOSSAL", 2, 3, 0, 6),
                                       (218, "MEGACOLOSSAL", 4, 1, 0, 6)], "unexpected eruptions")
    save.require(sum(map(sum, gains)) == sum(e[-1] for e in eruptions), "fertility total")
    pair["volcano_3168"] = gains
    # Check the v3 edge and embedded v4 route. Its path may have been
    # refreshed by an idle Trader after its one completed trip.
    marker = struct.pack("<II", 6, save.type_id("YIELD_FOOD"))
    paths = []
    routes = pair["pressure_routes"] = []
    for m in re.finditer(re.escape(marker), core):
        i = m.start()
        if core[i+52:i+60] != marker:
            continue
        version, _, route_version, route, turn = struct.unpack_from("<5i", core, i-52)
        if (version, route_version) == (3, 4) and route >= 0:
            active, starts, finishes, count = struct.unpack_from("<Biii", core, i+104)
            if active and starts and count >= 2:
                path = struct.unpack_from(f"<{count}i", core, i+117)
                if {path[0], path[-1]} & {2924, 2675, 3670, 3471, 3131, 4335}:
                    save.require(starts == finishes + 1, "active pressure route")
                    routes.append(dict(id=route, turn=turn, path=path))
        if (version, route_version, route, turn) == (3, 4, 19, 68):
            active, starts, finishes, count = struct.unpack_from("<Biii", core, i+104)
            save.require((active, starts, finishes, count) == (0, 1, 1, 6), "route 19")
            paths.append(struct.unpack_from("<6i", core, i+117))
    save.require(paths == [(3338, 3339, 3340, 3425, 3426, 3427)], "route 19 path")
    moments = timeline(core, save, data)
    ship, = [m for m in moments if m["kind"] == "MOMENT_UNIT_CREATED_FIRST_DOMAIN_SEA_IN_WORLD"]
    industry, = [m for m in moments
                 if m["kind"] == "MOMENT_TECH_RESEARCHED_IN_ERA_FIRST_IN_WORLD"
                 and m["extra"][0][1] == -1526488880]
    pair["ship_first"] = ship
    pair["industry_first"] = industry
    pair["wonder_firsts"] = [
        [m["seat"], m["extra"][0][1]] for m in moments
        if m["kind"] == "MOMENT_FIND_NATURAL_WONDER_FIRST_IN_WORLD" and m["turn"] < 192
    ]
    placement(core, save, pair, moments, reader)
    attach_fuel(core, save, pair)
    from actions_227 import actions, attractions, excavations
    actions(core, save, data, pair, moments)
    attractions(core, save, pair)
    excavations(core, save, moments, pair)
    pair["gaul_moments"] = [row for row in moments if row["seat"] == 0]
    # Check the founded religion containing Divine Inspiration against
    # the independent founding moment for the same player and turn.
    belief = struct.pack("<II", save.type_id("BELIEF_DIVINE_INSPIRATION"),
                         save.type_id("BELIEF_GURDWARA"))
    record, = re.finditer(re.escape(belief), core)
    version, _, founder, turn, x, y, _, count = struct.unpack_from("<8i", core, record.start()-32)
    save.require((version, founder, turn, x, y, count) == (7, 7, 131, 3, 32, 2),
                 "unexpected Divine Inspiration religion")
    save.require(any(m["kind"] == "MOMENT_RELIGION_FOUNDED" and
                     (m["seat"], m["turn"]) == (founder, turn) for m in moments),
                 "missing Divine Inspiration founding moment")
    json.dump(pair, sys.stdout, separators=(",", ":"))
    print()


if __name__ == "__main__":
    main(*map(Path, sys.argv[1:]))
