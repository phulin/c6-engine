"""Join the 218 submission's historical events to its retained storms."""


def audit(save, core, pair):
    check = save.require
    events = save.Reader(core, 18239964)
    types = {save.type_id("RANDOM_EVENT_" + k): k for k in (
        "VOLCANO_MEGACOLOSSAL VOLCANO_CATASTROPHIC VOLCANO_GENTLE VESUVIUS_MEGACOLOSSAL "
        "JUNGLE_FIRE FOREST_FIRE METEOR_SHOWER DROUGHT_MAJOR TORNADO_FAMILY "
        "HURRICANE_CAT_4 HURRICANE_CAT_5").split()}
    weather = save.Reader(core, 18239073)
    check(weather.count() == 2 and events.count() == 24, "climate counts")
    submitted = pair["end"]["turn"]
    storms = []
    fuji = []
    late = []
    for _ in range(24):
        v, key, river, cone, wonder, origin, current, direction, turn, end, tiles, pop, units, gains = (
            events.read("iI12i"))
        name = events.string()
        spread, = events.read("B")
        check(v == 4 and key in types and river == -1, "event v4")
        kind = types[key]
        if turn >= 144:
            late.append((turn, kind))
        if turn == 134:
            check(kind == "VOLCANO_CATASTROPHIC" and origin == 3198, "Crabs eruption")
        if origin == 1104:
            check(current == origin and name == "Mount Fuji" and cone == -658750261
                  and turn == end and not spread, "Fuji site")
            fuji.append((turn, tiles, pop, units, gains))
        if kind.startswith("HURRICANE_"):
            severity = int(kind[-1]) - 3
            check(weather.read("iIiB4i") ==
                  (28, key, severity, int(end > submitted + 1), turn, origin, current, direction)
                  and end == turn + 3, "storm v28")
            path = weather.read("i" * weather.count())
            hits = weather.read("i" * weather.count())
            check(weather.string() == name and path[0] == origin and path[-1] == current
                  and len(set(hits)) == len(hits), "storm endpoints and first hits")
            storms.append(dict(turn=turn, path=path, hits=hits, direction=direction))
    check(late == [(144, "VOLCANO_MEGACOLOSSAL"), (146, "HURRICANE_CAT_4"),
                   (147, "VOLCANO_GENTLE")], "late events")
    check(fuji == [(69, 2, 0, 0, 9), (104, 2, 2, 0, 7),
                   (144, 3, 2, 0, 7), (147, 0, 0, 0, 0)], "Fuji impacts")
    city, = [c for c in pair["city_entities"] if c["plot"] == 1105 and c["owner"] == 0]
    check([city["Population"][str(t)] for t in range(143, 148)] == [10, 8, 9, 9, 9],
          "population around eruption")
    check([(s["turn"], s["path"], len(s["hits"])) for s in storms] ==
          [(101, (967, 972, 891), 60), (146, (2508, 2672), 22)], "hurricane tracks")
    pair["hurricanes"] = storms
