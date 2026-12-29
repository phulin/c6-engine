"""Check the remaining American Alert operations and their aircraft parent in 791528."""


def attach(save, core, pair, code):
    check = save.require

    def read(at, fmt):
        return save.Reader(core, at).read(fmt)

    rows = pair["alerts"] = []
    for name, at, node in [
        ("spearman", 3974961, 3980346),
        ("cuirassier", 3963373, 3968750),
        ("field_cannon", 3986501, 3991902),
        ("biplane", 4021174, 4026919),
    ]:
        version, uid, kind = read(at - 8, "iiI")
        x, y, _, owner = read(at + 20, "4i")
        activity, damage, defense, _, moves, attacks = read(at + 53, "I5i")
        check((version, kind, owner, damage) == (28, code("UNIT_" + name.upper()), 0, 0),
              "wrong alert unit")
        # BaseHandler::Read v2, including the previous activity and empty parameters.
        count, op, version, directive, flags, turn, before, auto, empty = read(node - 4, "iI4iIii")
        check((count, op, version, directive, flags, before, auto, empty) ==
              (1, code("UNITOPERATION_ALERT"), 2, -1, 0, code("ACTIVITY_AWAKE"), -1, 0),
              "unexpected alert queue")
        check(activity in (code("ACTIVITY_OPERATION"), code("ACTIVITY_SENTRY")), "alert activity")
        rows.append(dict(name=name, turn=turn, plot=x + 84*y, moves=moves, attacks=attacks,
                         defense=defense, sentry=activity == code("ACTIVITY_SENTRY")))

    # Last row is the Biplane. Match both directions of ObjectPairing to
    # the v15 district, then the v1 formation and its single member.
    parent, dx, dy, city, district = read(3777422, "4iI")
    check((dx, dy, city, district) == (x, y, 262147, code("DISTRICT_AERODROME")), "airfield")
    check(read(31572183, "6i") == (3 << 16, parent, 1, 1 << 16, uid, 1)
          and read(31572207, "4i") == (1 << 16, uid, 3 << 16, parent), "aircraft pairing")
    form, = read(at + 41, "i")
    check(read(3382294, "7i") == (form & 65535, 1, form, x, y, 0, moves)
          and read(3382346, "ii") == (1, uid) and read(3382331, "B") == (0,), "flight movement")
    sight, _, version, reach, n = read(at + 338, "5i")
    check(version == 1 and n == 61, "flight sight")
    seen = [read(at + 358 + 8*i, "ii") for i in range(n)]
    check(len(set(p for _, p in seen)) == n and max(d for d, _ in seen) == sight, "sight rings")
    version, ready, _, xp, level, _, _, multiplier, count = read(4024272, "iBB6i")
    check((version, ready, level, count) == (7, 0, 1, 145), "flight experience")
    version, _, _, _, _, _, power, _, _, kills, camps = read(3804491, "11i")
    check((version, kills, camps) == (27, 44, 5), "American military snapshot")
    pair["flight"] = dict(seen=seen, reach=reach, xp=xp, multiplier=multiplier, power=power)
