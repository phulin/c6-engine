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
    mods = {}
    for _ in range(r.count()):
        owner, key = r.read("ii")
        subjects = r.read("i" * r.count())
        active, was, serial = r.read("BBi")
        tracked = r.read("i" * r.count())
        ignored = r.read("i" * r.count())
        if names[key].startswith("GOODY_METEOR_"):
            check(active == was == 1 and len(subjects) == 1 and subjects == tracked
                  and not ignored and names[key] not in mods, "unexpected meteor modifier")
            mods[names[key]] = (owner, subjects[0], serial)
    check(r.string() == "GAME_EFFECTS", "bad modifier tail")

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
