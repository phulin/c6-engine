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
    plots = pair["end"]["plots"]
    n = len(plots)

    def counts(offset, tag, layer):
        check(read(offset, "5I") == (tag, layer, n, 84, n), "visibility layer")
        return read(offset + 20, f"{n}h")

    visible = counts(7363, 0x11351026, 0)
    hidden = counts(43731, 0xc1f3bebd, 4)
    sight = [0] * n
    detection = [0] * n
    slots = []
    closing = []
    for marker in re.finditer(b"\x1c\0\0\0", core[3812783:4038880]):
        at = 3812783 + marker.start() + 8
        slot, _, uid, kind = read(at - 12, "iiII")
        if slot != uid & 65535 or kind not in names:
            continue
        slots.append(slot)
        radius, detector, version, _, size = read(at + 338, "5i")
        check(version == 1 and radius == (4 if names[kind] == "biplane" else 2)
              and detector == (0 if names[kind] == "scout" else -1), "sight source")
        x, y = read(at + 20, "ii")
        seen = [read(at + 358 + 8*i, "ii") for i in range(size)]
        check(seen[0] == (0, x + 84*y) and len({p for _, p in seen}) == size, "sight center")
        for distance, tile in seen:
            sight[tile] += 1
            detection[tile] += distance < 2 or (detector == 0 and not plots[tile]["w"])
        if names[kind] in ("trader", "builder", "military_engineer", "rock_band",
                           "great_artist", "great_engineer"):
            continue
        owner, = read(at + 32, "i")
        form, rank, _, _, damage = read(at + 41, "5i")
        check(owner == 0 and 0 <= damage < 100 and rank in range(3), "military unit")
        start = core.index(struct.pack("<3i", form & 65535, 1, form), 3380074, 3382750)
        check(read(start + 12, "3i") == (x, y, owner) and read(start + 32, "B") == (0,)
              and read(start + 52, "2i") == (1, uid), "military unit placement")
        closing.append([names[kind], x + 84*y, rank, damage])
    check(len(set(slots)) == len(slots) == 39 and len(closing) == 7, "closing roster")
    # DoUpdateMap contributes once per unit, even on shared Trader tiles.
    # Compare only the 427 unit-covered plots. Ownership adds direct sight.
    covered = [p for p, value in enumerate(sight) if value]
    check(len(covered) == 427 and sum(sight) == 631 and sum(detection) == 277
          and all(visible[p] >= sight[p] and hidden[p] == detection[p] for p in covered),
          "unit sight and detection")
    def beyond_border(p):
        y, x = divmod(p, 84)
        left = x - 1 + y % 2
        coords = [(y, x-1), (y, x), (y, x+1)]
        coords.extend((row, col) for row in (y-1, y+1) for col in (left, left+1))
        return all(plots[row*84 + col%84].get("o") != 0 for row, col in coords if 0 <= row < 54)

    distant = [p for p in covered if beyond_border(p)]
    check(len(distant) == 220 and all(visible[p] == sight[p] for p in distant),
          "distant unit coverage")
    residual = [p for p, value in enumerate(hidden) if value and not sight[p]]
    check(residual == [720, 723, 803, 807, 888, 891] and
          all(hidden[p] == 1 and not visible[p] for p in residual), "unattributed detection")
    melee, ranged, bombard, total, gold, air, land, sea = read(3804495, "8i")
    pair["military"] = dict(closing=closing, peak=[melee, ranged, bombard],
                            total=total, gold=gold, air=air, land=land, sea=sea)

    # UnitCreated and the two formation dispatchers use collection indices
    # for unit/resource and the player's era. The header uses a world-era hash.
    eras = {code("ERA_" + name): i for i, name in enumerate(
        "ANCIENT CLASSICAL MEDIEVAL RENAISSANCE INDUSTRIAL MODERN ATOMIC INFORMATION FUTURE".split())}
    keys = {code("MOMENT_" + name + suffix): (label, bool(suffix))
            for label, name in [("strategic", "UNIT_CREATED_FIRST_REQUIRING_STRATEGIC"),
                                ("sea", "UNIT_CREATED_FIRST_DOMAIN_SEA"),
                                ("air", "UNIT_CREATED_FIRST_DOMAIN_AIR"),
                                ("corps", "FORMATION_CORPS_FIRST"),
                                ("army", "FORMATION_ARMY_FIRST")]
            for suffix in ("", "_IN_WORLD")}
    history = pair["unit_moments"] = []
    for offset in [31395912, 31411653, 31417007, 31422502, 31424266, 31470620, 31474809,
                   31480801, 31486163, 31495491, 31509495, 31517611, 31522250, 31522319]:
        r = save.Reader(core, offset)
        version, key, turn, x, y, seat, _, _, era = r.read("iIiiiiiBI")
        check(version == 8 and x == y == -9999 and key in keys, "unit moment")
        label, first = keys[key]
        fields = dict(r.read("II") for _ in range(r.count()))
        unit = fields.pop(code("MOMENT_DATA_UNIT"))
        resource = fields.pop(code("MOMENT_DATA_RESOURCE")) if label == "strategic" else None
        personal = fields.pop(code("MOMENT_DATA_PLAYER_ERA")) if label in ("air", "sea") else None
        check(not fields and not r.string() and (seat == 0 or first), "unit moment payload")
        _, _, score = r.read("3i")
        history.append(dict(turn=turn, seat=seat, label=label, first=first, unit=unit,
                            resource=resource, personal=personal, era=eras[era], score=score))
