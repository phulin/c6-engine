"""Check the American military roster, Alert and Heal operations in 791528."""
import re
import struct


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

    # The remaining stationary combat operation is Heal, on allied ground.
    at = 3841591
    check(read(at - 8, "iiI") == (28, 9633798, code("UNIT_LINE_INFANTRY")), "corps")
    x, y, _, owner = read(at + 20, "4i")
    form, rank, _, activity, damage, defense, _, moves, attacks = read(at + 41, "iiiI5i")
    check(owner == 0 and activity == code("ACTIVITY_OPERATION") and rank == 1, "corps rank")
    check(read(3380374, "7i") == (form & 65535, 1, form, x, y, owner, moves)
          and read(3380426, "ii") == (1, 9633798), "corps formation")
    count, op, version, directive, flags, turn, before, auto, empty = read(3846996, "iI4iIii")
    check((count, op, version, directive, flags, before, auto, empty) ==
          (1, code("UNITOPERATION_HEAL"), 2, -1, 0, code("ACTIVITY_AWAKE"), -1, 0), "heal")
    version, _, dx, dy, city, kind = read(14326681, "5iI")
    check((version, dx, dy, kind) == (15, x, y, code("DISTRICT_AQUEDUCT")), "allied aqueduct")
    v, uid, cx, cy, host = read(14190874, "5i")
    check((v, uid, host) == (51, city, 5), "allied city")
    key, count, niter, imports, exports = read(3799011, "I4i")
    check((key, count, imports, exports) == (code("RESOURCE_NITER"), 3, 0, 0), "niter")
    pair["heal"] = dict(turn=turn, plot=x + 84*y, host=host, center=cx + 84*cy,
                        rank=rank, damage=damage, defense=defense, moves=moves,
                        attacks=attacks, niter=niter)

    # Compare the activation cache with the separate closing unit inventory.
    # Do not backsolve the corps wound or manufacture an activation roster.
    check(read(3812775, "2i") == (48, 39), "local unit table")
    names = {code(k): k[5:].lower() for k in pair["totals"]["UnitsTrainedByType"]}
    slots = []
    closing = []
    for marker in re.finditer(b"\x1c\0\0\0", core[3812783:4038880]):
        at = 3812783 + marker.start() + 8
        slot, _, uid, kind = read(at - 12, "iiII")
        if slot != uid & 65535 or kind not in names:
            continue
        slots.append(slot)
        if names[kind] in ("trader", "builder", "military_engineer", "rock_band",
                           "great_artist", "great_engineer"):
            continue
        x, y, _, owner = read(at + 20, "4i")
        form, rank, _, _, damage = read(at + 41, "5i")
        check(owner == 0 and 0 <= damage < 100 and rank in range(3), "military unit")
        start = core.index(struct.pack("<3i", form & 65535, 1, form), 3380074, 3382750)
        check(read(start + 12, "3i") == (x, y, owner) and read(start + 32, "B") == (0,)
              and read(start + 52, "2i") == (1, uid), "military unit placement")
        closing.append([names[kind], x + 84*y, rank, damage])
    check(len(set(slots)) == len(slots) == 39 and len(closing) == 7, "closing roster")
    melee, ranged, bombard, total, gold, air, land, sea = read(3804495, "8i")
    pair["military"] = dict(closing=closing, peak=[melee, ranged, bombard],
                            total=total, gold=gold, air=air, land=land, sea=sea)
