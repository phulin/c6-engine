"""Read the MoveTo path and the first railroad connection in 791528."""


def attach(save, core, pair, code):
    check = save.require

    def read(at, fmt):
        return save.Reader(core, at).read(fmt)

    # The engineer formation retains its full remaining path.
    at = 4027328
    v, uid, kind = read(at - 8, "iiI")
    x, y, _, owner = read(at + 20, "4i")
    activity, _, _, _, moves = read(at + 53, "I4i")
    check((v, kind, owner, activity) == (28, code("UNIT_MILITARY_ENGINEER"), 0,
          code("ACTIVITY_OPERATION")), "moving engineer")
    count, op, version, directive, flags, turn, before, auto, params, tx, ty, mods = read(
        4032709, "iI4iI5i")
    check((count, op, version, directive, flags, turn, before, auto, params, mods) ==
          (1, code("UNITOPERATION_MOVE_TO"), 2, -1, 0, 203, code("ACTIVITY_AWAKE"),
           -1, 1, 0x4010), "engineer MoveTo")
    form, = read(at + 41, "i")
    check(read(3382354, "8i") == (form & 65535, 1, form, x, y, owner, moves, 2)
          and read(3382394, "i") == (10,)
          and read(3382598, "4i") == (tx, ty, 1, uid), "engineer formation")
    path = pair["engineer_path"] = []
    for i in reversed(range(10)):
        version, balance, arrival, flags, px, py = read(3382398 + 20*i, "4i2h")
        check((version, flags) == (1, 0), "engineer path node")
        path.append([px + 84*py, arrival, balance])
    check(path[0] == [x + 84*y, 1, moves] and path[-1][0] == tx + 84*ty,
          "engineer path endpoints")

    # Names in the v51 city records, independent of the v8 moment.
    centers = {}
    for at in (3522668, 3638723):
        v, uid, x, y, owner = read(at - 8, "5i")
        plot = x + 84*y
        city = next(c for c in pair["cities"] if c["id"] == uid)
        check((v, owner, plot) == (51, 0, city["plot"]), "rail endpoint city")
        centers[plot] = save.Reader(core, at + 1115).string()
    r = save.Reader(core, 31514588)
    v, kind, turn, x, y, owner, serial, _, _, extra = r.read("iIiiiiiBII")
    first = code("MOMENT_ROUTE_CREATED_RAILROAD_CONNECTS_TWO_CITIES_FIRST_IN_WORLD")
    check((v, kind, turn, owner, serial, extra) == (8, first, 187, 0, 1643, 0),
          "rail moment")
    names = [r.string(), r.string(), r.string()]
    points, = r.read("i")
    check(names[1] == "" and sorted(names[::2]) == sorted(centers.values()), "rail cities")
    scores = {row["turn"]: row["era"] for row in pair["turns"]}
    check(scores[turn + 1] - scores[turn] == points, "rail era score")
    pair["first_railroad"] = dict(turn=turn, plot=x + 84*y, names=names[::2],
                                  centers=centers, points=points)
