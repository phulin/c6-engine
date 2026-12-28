"""Join the submission's climate observations to its rivers and volcanoes."""


def attach_hazards(core, save, pair, climate):
    check = save.require
    check(climate.count() == 64, "missing previous footprints")
    pair["previous_footprints"] = climate.read("64i")[:8]
    pair["changes"] = climate.read("ii")
    series = []
    for seat in range(8):
        r = save.Reader(core, 35520094 + 7160 * seat)
        check(r.read("3siii") == (b"CO2", seat + 1, 0, 221), "unexpected CO2 series")
        samples = [r.read("ii") for _ in range(221)]
        check([t for t, _ in samples] == list(range(1, 222)), "missing CO2 reading")
        series.append([v for _, v in samples])
    check(series[0] == [row["stats"]["CO2"] for row in pair["turns"]], "seat zero CO2")
    check([a[-2] for a in series] == list(pair["previous_footprints"]) and
          [a[-1] for a in series] == list(pair["current_footprints"]), "boundary mismatch")
    pair["world_co2"] = list(map(sum, zip(*series)))

    r = save.Reader(core, 33316111)
    check(r.read("i") == (8,), "unexpected random event record")
    odds = r.read("8i")
    history = {}
    meteors = pair["meteor_sites"] = []
    for _ in range(r.count()):
        v, key, river, cone, wonder, q, current, direction, turn, end, *damage = r.read("iI12i")
        r.string()
        spread, = r.read("B")
        check(v == 4, "unexpected historical event")
        if key == save.type_id("RANDOM_EVENT_METEOR_SHOWER"):
            check(q == current and turn == end and damage == [0, 0, 0, 1], "bad meteor")
            meteors.append([turn, q])
        if (river, cone, wonder) != (-1, -1, -1):
            check((q, -1, turn, 0) == (current, direction, end, spread) and
                  turn not in history, "bad site history")
            history[turn] = (q, key, (river, cone, wonder), damage)
    pair["hazard_odds"] = odds + r.read("4i")

    def join(events, plot, name, slot, types):
        rows = []
        for version, turn, duration, severity, *_ in events:
            q, key, features, damage = history.pop(turn)
            check(version == (5 if slot == 0 else 7) and features[slot] == name and q == plot
                  and duration == (1 if slot == 0 else severity + 1)
                  and key == save.type_id("RANDOM_EVENT_" + types[severity]), "bad site event")
            rows.append((turn, severity, *damage))
        return rows

    sites = pair["hazard_sites"] = []
    r = save.Reader(core, 3153661)
    for river in range(r.count()):
        version, name, index = r.read("iii")
        r.read("i" * r.count())
        banks = r.read("i" * r.count())
        r.read("I")
        r.string()
        floods = [r.read("4iB") for _ in range(r.count())]
        r.read("ii" * r.count())
        r.read("8i")
        check(version == 4 and index == river, "bad river")
        if banks:
            rows = join(floods, banks[0], name, 0, ["FLOOD_MODERATE", "FLOOD_MAJOR", "FLOOD_1000_YEAR"])
            sites.append(dict(plots=banks, river=river, named=name != -1, events=rows))
    check(r.offset == 3162944 and len(sites) == 7, "bad river vector")

    r = save.Reader(core, 3131036)
    for _ in range(r.count()):
        v, name, plot, _, active = r.read("iiiIi")
        r.string()
        eruptions = [r.read("4i") for _ in range(r.count())]
        plots = r.read("i" * r.count())
        r.read("8i")
        check(v == 5 and plots[0] == plot, "bad volcano")
        rows = join(eruptions, plot, name, 1,
                    ["VOLCANO_GENTLE", "VOLCANO_CATASTROPHIC", "VOLCANO_MEGACOLOSSAL"])
        sites.append(dict(plots=plots, named=name != -1, active=active, events=rows))
    check(r.read("iiI") == (1, 5, save.type_id("FEATURE_EYJAFJALLAJOKULL")), "bad wonder")
    rims = r.read("i" * r.count())
    events = [r.read("4i") for _ in range(r.count())]
    check(rims == (4504, 4505), "bad rims")
    rows = join(events, rims[0], save.type_id("FEATURE_EYJAFJALLAJOKULL"), 2,
                ["", "EYJAFJALLAJOKULL_CATASTROPHIC", "EYJAFJALLAJOKULL_MEGACOLOSSAL"])
    sites.append(dict(plots=rims, events=rows))
    check(not history, "unmatched site event")
