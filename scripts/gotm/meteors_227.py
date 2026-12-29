"""Join the surviving meteor modifiers to their owners and subjects in attachment 789666."""


def attach_meteors(core, save, pair):
    check = save.require
    r = save.Reader(core, 3475800)
    check(r.read("ii") == (1, 8), "unexpected goody table")
    categories = ["GOODYHUT_" + k for k in (
        "CULTURE", "GOLD", "FAITH", "MILITARY", "SCIENCE", "SURVIVORS", "DIPLOMACY"
    )] + ["METEOR_GOODIES"]
    draws = pair["goody_draws"] = []
    for category in categories:
        key, count = r.read("Ii")
        check(key == save.type_id(category) and count >= 0, "unexpected goody counter")
        draws.append(count)
    check(sum(draws) == sum(t["stats"].get("GoodyHutsPopped", 0) for t in pair["turns"]),
          "goody reports disagree with player counters")

    # ModifierSystem v5 stores definition indices, then owner and subject
    # instance IDs. Resolve them against the v4 instance pool below.
    r = save.Reader(core, 34297527)
    check(r.read("Bii") == (5, 9907, 1458), "bad modifier header")
    names = []
    for _ in range(1458):
        check(r.read("B") == (3,), "bad definition version")
        names.append(r.string())
        r.read("I2B")
        r.string()
        r.string()
        for _ in range(6 * r.count()):
            r.string()
        r.read("BHHB")
    # Each active governor object belongs to the corresponding roster entry.
    governors = {}
    for offset in (33893686, 33907318, 33912298, 33950210, 33971610, 33984160, 33984202):
        obj = save.Reader(core, offset)
        instance, live, v, tag, kind, seat, uid, extra = obj.read("iBB16s4i")
        check((live, v, kind, seat, extra) == (1, 1, 1, 0, 0), "governor object")
        if governors:
            check(tag == governor_tag, "wrong governor object type")
        governor_tag = tag
        row, = [g for g in pair["governors"] if g["id"] == uid]
        check("effects" not in row, "duplicate governor object")
        governors[instance] = row["effects"] = {}
    production = []
    kilwa = {}
    from imports_227 import check_sources
    sources = check_sources(core, save)
    from governors_227 import check_power_chronology
    power = check_power_chronology(core, save, pair)
    mods = {}
    aid = {}
    rinks = {}
    for _ in range(r.count()):
        owner, key = r.read("ii")
        subjects = r.read("i" * r.count())
        active, was, serial = r.read("BBi")
        tracked = r.read("i" * r.count())
        ignored = r.read("i" * r.count())
        if names[key].startswith("KILWA_") and "ADDPRODUCTION" in names[key]:
            check(owner == 6367 and active == was == 1, "Kilwa production")
            kilwa[names[key]] = subjects
        if names[key] == "MINOR_CIV_GRANADA_UNIQUE_INFLUENCE_BONUS":
            check(owner == 342 and subjects == (334,) and active == was == 1,
                  "Granada patron")
            pair["granada"] = owner - 334
        if (owner, names[key]) in sources:
            check(active == was == 1 and subjects == sources.pop((owner, names[key])),
                  "unexpected amenity source")
        if serial in power:
            check(active == was == 1 and power.pop(serial) == (owner, names[key], subjects),
                  "power and posting chronology")
        if owner in governors:
            check(active == was == 1 and names[key] not in governors[owner], "governor effect")
            governors[owner][names[key]] = serial
        if names[key] in ("TRAIT_EMERGENCY_FAVOR_MODIFIER", "TRAIT_TOURISM_INTO_FAVOR") or (
                names[key].startswith("AID_REQUEST_") and names[key].endswith("_FAVOR")):
            check(active == was == 1 and subjects == tracked, "inactive Favor modifier")
            aid[owner, names[key]] = list(subjects)
        if names[key] in ("INTEGRATEDSPACECELL_SPACE_RACE_PROJECTS_PRODUCTION",
                          "FUTURE_TECH_PROJECT_PRODUCTION") or names[key].startswith(
                            "PROJECT_COMPLETION_") and "LASER" in names[key]:
            check(active == was == 1, "inactive production modifier")
            production.append((serial, names[key], owner, subjects))
        if names[key].startswith("ICEHOCKEYRINK_"):
            check(active == was == 1 and subjects == tracked, "inactive rink effect")
            rinks[owner, names[key]] = subjects
        if names[key].startswith("GOODY_METEOR_"):
            check(active == was == 1 and len(subjects) == 1 and subjects == tracked
                  and not ignored and names[key] not in mods, "unexpected meteor modifier")
            mods[names[key]] = (owner, subjects[0], serial)
    for category in ("BUILDINGS", "DISTRICTS", "UNITS"):
        check(kilwa["KILWA_SINGLE_ADDPRODUCTION" + category] == (6367,)
              and len(kilwa["KILWA_PLAYERCITIES_ADDPRODUCTION" + category])
              == (0 if category == "UNITS" else len(pair["cities"])), "Kilwa layers")
    check(not power, "missing power and posting evidence")
    for index, start, end in [(3, 9348, 9351), (4, 9351, 9359)]:
        check(sorted(pair["governors"][index]["effects"].values()) == list(range(start, end)),
              "posting after Environmentalism")
    check(not sources, "missing amenity source")
    check(r.string() == "GAME_EFFECTS", "bad modifier tail")

    from projects_227 import attach_projects
    attach_projects(core, save, pair, production)
    attach_aid(core, save, pair, aid)
    attach_rinks(core, save, pair, rinks)

    def component(offset, instance):
        obj = save.Reader(core, offset)
        uid, live, version, tag, v, player, local, ability = obj.read("iBB16s4i")
        check((uid, live, version, v, player, ability) == (instance, 1, 1, 2, 0, 0),
              "unexpected modifier object")
        return local, tag

    owner, subject, grant = mods["GOODY_METEOR_FREE_UNIT"]
    target, same, refund = mods["GOODY_METEOR_UNIT_REFUND_COST"]
    check(target == same and grant < refund, "unexpected refund")
    trigger, unit_type = component(33931524, owner)
    city, city_type = component(33939740, subject)
    recipient, target_type = component(33951240, target)
    check(unit_type == target_type != city_type, "unexpected object types")
    for pos, uid, kind in [(4008080, trigger, "GAUL_GAESATAE"), (4048515, recipient, "TANK")]:
        check(save.Reader(core, pos - 8).read("iiI") == (28, uid, save.type_id("UNIT_" + kind)),
              "unexpected meteor unit")
    center, = [c["plot"] for c in pair["cities"] if c["id"] == city]
    pair["meteor_grant"] = [grant, refund, trigger, center, recipient]


def attach_aid(core, save, pair, awards):
    """Emergency references carry the target, type and start turn."""
    check = save.require
    for seat in (0, 6, 7):
        p = save.Reader(core, 33881696 + 38 * seat)
        check(p.read("iBB16x4i") == (334 + seat, 1, 1, 2, seat, 0, 0), "bad player reference")
    for trait in ("TRAIT_EMERGENCY_FAVOR_MODIFIER", "TRAIT_TOURISM_INTO_FAVOR"):
        check(awards.pop((340, trait)) == [340], "unexpected Canadian trait")
    records = pair["aid"] = []
    for index in range(2):
        event = save.Reader(core, 33987936 + 38 * index)
        uid, live, version, v, target, kind, start = event.read("iBB16xiiIi")
        check((uid, live, version, v, kind) ==
              (11840 + index, 1, 1, 1, save.type_id("EMERGENCY_SEND_AID")), "bad aid object")
        top, bottom = [[subject - 334 for subject in awards.pop((uid, name))]
                       for name in ("AID_REQUEST_TOP_TIER_FAVOR", "AID_REQUEST_BOTTOM_TIER_FAVOR")]
        records.append([target, start, top, bottom])
    check(not awards, "extra Favor awards")
    from congress_227 import attach_congress
    attach_congress(core, save, pair)


def attach_rinks(core, save, pair, effects):
    """Resolve active improvement objects to the owning Canadian city."""
    cities = {c["id"]: c["plot"] for c in pair["city_entities"] if c["owner"] == 6}
    pair["rinks"] = []
    for offset in (33962656, 33965418, 33985076):
        obj = save.Reader(core, offset)
        uid, live, version, v, plot, kind, owner, ref, city, builder = obj.read("iBB16xiiIHHii")
        save.require((live, version, v, owner, ref, builder) == (1, 1, 3, 6, 2, 6)
                     and kind == save.type_id("IMPROVEMENT_ICE_HOCKEY_RINK"), "bad rink")
        save.require(effects.pop((uid, "ICEHOCKEYRINK_AMENITY")) == (uid,)
                     and not effects.pop((uid, "ICEHOCKEYRINK_CULTURE_STADIUM")), "rink effects")
        site = pair["end"]["plots"][plot]
        save.require(site["im"] == "IMPROVEMENT_ICE_HOCKEY_RINK"
                     and not site["p"] and site["saved_owner"] == owner, "rink plot")
        pair["rinks"].append([plot, cities[city]])
    save.require(not effects, "unexpected rink effects")
