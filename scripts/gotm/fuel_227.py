"""Read Gaul's T221 upkeep, resource counters and independent climate records."""


def attach_fuel(core, save, pair):
    def fields(pos, fmt):
        return save.Reader(core, pos).read(fmt)

    units = pair["fuel_units"] = []
    for pos, name in [(3944393, "ironclad"), (4048515, "tank"),
                      (4101168, "modern_armor"), (4106861, "tank")]:
        version, uid, key = fields(pos - 8, "iiI")
        x, y, _, owner, original = fields(pos + 20, "5i")
        rank, = fields(pos + 45, "i")
        exempt, n = fields(pos + 133, "Bi")
        save.require(version == 28 and uid > 0 and key == save.type_id("UNIT_" + name.upper())
                     and owner == original == 0 and 0 <= rank <= 2
                     and exempt in (0, 1) and n == 2, "unexpected fuel unit")
        units.append([name, y * pair["end"]["width"] + x, rank, bool(exempt)])

    resources = pair["fuel_resources"] = {}
    keys = {}
    for index, name in [(0, "coal"), (4, "oil"), (5, "uranium")]:
        key, count, stock, imports, exports = fields(3898139 + 20 * index, "I4i")
        save.require(key == save.type_id("RESOURCE_" + name.upper())
                     and (count, imports, exports) == (3, 0, 0), "unexpected fuel stock")
        keys[key] = name

        def counter(start):
            kind, value = fields(start + 8 * index, "Ii")
            save.require(kind == key, "unexpected resource counter")
            return value

        resources[name] = dict(stock=stock, extracted_q8=counter(3898731),
                               free=counter(3901767), power_q8=counter(3903511),
                               units=counter(4149434))

    climate = save.Reader(core, 33309557)
    save.require(climate.read("ii") == (28, 13), "unexpected climate record")
    pair["global_fuel"] = []
    for _ in range(13):
        version, seat, key, total, turn, raw, raw_turn = climate.read("iiI4i")
        save.require(version == 28 and key in keys, "unexpected climate fuel")
        # Only Gaul has activated since the round boundary. Other seats
        # still show their preceding activation in the per-turn fields.
        pair["global_fuel"].append([seat, keys[key], total - turn if seat == 0 else total,
                                    raw - raw_turn if seat == 0 else raw])
        if seat == 0:
            row = resources[keys[key]]
            save.require("total" not in row, "duplicate climate fuel")
            row.update(total=total, turn=turn, raw=raw, raw_turn=raw_turn)
    save.require(climate.count() == 4 and all("total" in row for row in resources.values()),
                 "incomplete climate record")
    climate.read("4i")
    save.require(climate.count() == 0, "unexpected carbon capture")
    level, phase, flooded, submerged = climate.read("4i")
    save.require((level, phase, flooded, submerged) == (4, 3, 37, 0), "unexpected sea level")
    pair["flooded"] = flooded
    pair["climate_tail"] = climate.read("4i")
    category, ice, sea = climate.read("Iii")
    save.require(category == save.type_id("DEFORESTATION_EXTREME"), "bad deforestation category")
    pair["forecast"] = [ice, sea]
    climate.read("BBi")
    save.require(climate.count() == 64, "missing current footprints")
    pair["current_footprints"] = climate.read("64i")[:pair["seat"]["players"]]
    from hazards_227 import attach_hazards
    attach_hazards(core, save, pair, climate)
    attach_coast(core, save, pair, phase)
    from meteors_227 import attach_meteors
    attach_meteors(core, save, pair)


def attach_coast(core, save, pair, phase):
    import re
    import struct

    board = pair["end"]
    plots = board["plots"]
    # Match the v6 plot vector against all terrain hashes before reading
    # the trailing city IDs. Local IDs can coincide across owners.
    terrain = {save.type_id(p["t"]) for p in plots}
    marker = re.compile(b"|".join(re.escape(struct.pack("<I", t)) for t in terrain))
    starts = [m.start() - 12 for m in marker.finditer(core, 2765768, 3096668)] + [3096668]
    save.require(len(starts) == len(plots) + 1 and all(
        struct.unpack_from("<I", core, a + 12)[0] == save.type_id(plot["t"])
        for a, plot in zip(starts, plots)), "unexpected plot vector")
    for a, plot in zip(starts, plots):
        key, amount = struct.unpack_from("<IH", core, a + 27)
        save.require(amount == int(key != 0xffffffff), "unexpected plot quantity")
    for q in (2187, 3290):
        _, city, district, owner = struct.unpack_from("<iiib", core, starts[q+1] - 17)
        marker = struct.pack("<5iI", 15, district, q % board["width"], q // board["width"],
                             city, save.type_id("DISTRICT_CAMPUS"))
        campus, = re.finditer(re.escape(marker), core)
        save.require(owner == plots[q]["saved_owner"] and core[campus.start()+44] == 1,
                     "completed strategic Campus")
        plots[q]["strategic_campus"] = True
    # Plot v6 stores improvement control separately just before the route.
    # In these five seats no builder owns a site outside their territory.
    seats = {0, 9, 11, 14, 16}
    for plot, start in zip(plots, starts):
        builder, = struct.unpack_from("<b", core, start + 37)
        owner = plot.get("saved_owner", -1)
        if builder in seats or owner in seats:
            save.require(builder == (owner if "im" in plot else -1), "domestic sight source")
    # Plot v6 stores a signed route type and era, independently of the
    # observer's explicit route layer. Verify the tunnel and the full join.
    routes = [struct.unpack_from("<b", core, a + 38)[0] for a in starts[:-1]]
    reported = struct.unpack_from("<4536h", core, 34659)
    visible = struct.unpack_from("<4536h", core, 7383)
    save.require(routes[2382] == 4 and sum(t >= 0 for t in routes) == 679
                 and sum(t >= 0 for t in reported) == 266
                 and sum(bool(v) and t != r for t, r, v in zip(routes, reported, visible)) == 26,
                 "closing routes and seat zero reports")
    # City completion installs a road. Population dates bound its
    # existence, but not the era or timing of later upgrades.
    missing = {i for i, (t, r, v) in enumerate(zip(routes, reported, visible))
               if t >= 0 and r == -1 and not v}
    pair["survey_centers"] = [c["plot"] for c in pair["city_entities"]
                              if "221" in c["Population"] and c["plot"] in missing
                              and min(map(int, c["Population"])) <= 192]
    corridor = range(2025, 2029)
    save.require(missing.issuperset(corridor) and routes[2025:2029] == [4, 3, 3, 3],
                 "unreported rail and road corridor")
    centers = {}
    key = struct.pack("<I", save.type_id("DISTRICT_CITY_CENTER"))
    for m in re.finditer(re.escape(key), core):
        v, uid, x, y, city = struct.unpack_from("<5i", core, m.start() - 20)
        if v != 15 or not (0 <= x < board["width"] and 0 <= y < board["height"]):
            continue
        q = x + y * board["width"]
        if not plots[q].get("placed"):
            continue
        _, assigned, district, owner = struct.unpack_from("<iiib", core, starts[q + 1] - 17)
        save.require((city, uid) == (assigned, district) and core[m.start() + 24] == 1,
                     "unexpected center")
        centers[owner, city] = q

    for center, record in pair["growth"].items():
        record["continent"], = struct.unpack_from("<I", core, starts[center] + 22)
    from governors_227 import postings
    postings(core, save, pair, centers)
    from imports_227 import imports
    imports(core, save, pair, centers)

    rows = pair["lowlands"] = []
    r = save.Reader(core, 3203987)
    save.require(r.count() == 59, "unexpected lowland count")
    for _ in range(59):
        v, k, q, flooded, submerged, protected = r.read("iIi18xBBB")
        meters, = [n for n in range(1, 4) if k == save.type_id(f"COASTAL_LOWLAND_{n}M")]
        owner = plots[q].get("saved_owner", -1)
        center = None
        if owner >= 0:
            assigned, city = struct.unpack_from("<ii", core, starts[q + 1] - 17)
            save.require(assigned == city, "unexpected working city")
            center = centers[owner, city]
        save.require(v == 9 and not submerged and flooded + protected <= 1, "bad lowland")
        save.require(not plots[q].get("placed") or center == q, "unexpected lowland district")
        rows.append([q, meters, bool(flooded), bool(protected), owner, center])
    save.require(len(set(row[0] for row in rows)) == len(rows), "duplicate lowland")
    turns = pair["sea_events"] = []
    for n in range(1, phase + 1):
        marker = struct.pack("<iI", 4, save.type_id(f"RANDOM_EVENT_SEA_LEVEL_RISE{n}"))
        match, = re.finditer(re.escape(marker), core)
        args = struct.unpack_from("<12i", core, match.end())
        save.require(args[:6] == (-1,) * 6 and args[6] == args[7]
                     and args[8:] == (0,) * 4, "bad historical sea event")
        turns.append(args[6])
