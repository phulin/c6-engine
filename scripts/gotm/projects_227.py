"""GOTM 227 build queue multipliers, attached laser effects and closing Fair accounts."""


def rates(core, save, offset):
    r = save.Reader(core, offset)
    rows = dict(r.read("Ii") for _ in range(r.count()))
    save.require(len(rows) == 38, "bad project rates")
    space = [rows.pop(save.type_id("PROJECT_" + k)) for k in (
        "LAUNCH_EARTH_SATELLITE", "LAUNCH_MOON_LANDING", "LAUNCH_MARS_BASE",
        "LAUNCH_EXOPLANET_EXPEDITION", "ORBITAL_LASER", "TERRESTRIAL_LASER")]
    normal = rows[save.type_id("PROJECT_ENHANCE_DISTRICT_CAMPUS")]
    save.require(set(rows.values()) == {normal}, "unexpected project bonus")
    return [normal] + space


def attach_projects(core, save, pair, production):
    check = save.require
    cities = {}
    for offset in (33884334, 33889216, 33893476, 33898802, 33965998):
        r = save.Reader(core, offset)
        uid, live, v, version, seat, local, extra = r.read("iBB16x4i")
        check((live, v, version, seat, extra) == (1, 1, 2, 0, 0), "bad project city")
        center, = [c["plot"] for c in pair["cities"] if c["id"] == local]
        cities[uid] = center
    lasers = pair["lasers"] = []
    future = pair["future_tech"] = []
    for serial, name, owner, subjects in sorted(production):
        if name.startswith("INTEGRATEDSPACECELL"):
            check("integrated" not in pair and len(subjects) == 4, "bad Integrated Space Cell")
            pair["integrated"] = subjects
        elif name.startswith("FUTURE_TECH"):
            check(len(subjects) == len(pair["cities"]) and set(cities) <= set(subjects),
                  "bad Future Tech targets")
            future.append(serial)
        else:
            check(subjects == (owner,), "wrong laser subject")
            if name.endswith("REQUIRED_POWER"):
                lasers.append([serial, cities[owner], False])
            elif "TERRESTRIAL" in name:
                check(lasers[-1] == [serial - 1, cities[owner], False], "unpaired ground laser")
            else:
                check("ORBITAL" in name, "unknown laser")
                lasers.append([serial, cities[owner], True])
    pair["integrated"] = [cities[x] for x in pair["integrated"]]

    r = save.Reader(core, 33309204)
    check(r.read("iiIiiBB") == (10, -1, save.type_id("EMERGENCY_WORLDS_FAIR"),
                                210, 240, 0, 0), "bad Fair")
    check(r.read("9i") == (8, *range(8)), "bad Fair membership")
    r = save.Reader(core, 33309293)
    check(r.count() == 64, "bad Fair scores")
    pair["fair"] = r.read("64i")[:8]
    # Past and present timelines are adjacent. Check explicitly for skipped
    # individuals, passes and the acquisition during this Fair.
    r = save.Reader(core, 33301242)
    earned = []
    for _ in range(r.count()):
        v, key, role, era, price, seat, turn = r.read("iIIIiii")
        check(v == 5 and seat >= 0, "unclaimed Great Person")
        if seat == 0 and turn >= 210:
            earned.append((turn, key, price))
    check(earned == [(216, save.type_id("GREAT_PERSON_INDIVIDUAL_ERWIN_SCHRODINGER"), 2455)],
          "unexpected Great Person")
    check(r.count() == 10, "bad current offers")
    for _ in range(10):
        role, v, _, repeated, _, _, claimant, _ = r.read("8i")
        check(v == 5 and role == repeated and claimant == -1, "bad current offer")
    check(r.count() == 0, "unexpected rejection")

    last = pair["fair_gains"] = []
    for seat, start in enumerate((4167998, 6836519, 9178181, 11718245, 13491425,
                                  15474541, 17696555, 20168007)):
        r = save.Reader(core, start)
        points = []
        for _ in range(2):
            check(r.count() == 10, "bad Great Person class count")
            row = []
            for role in ("GENERAL ADMIRAL ENGINEER MERCHANT PROPHET SCIENTIST "
                         "WRITER ARTIST MUSICIAN").split():
                key, value = r.read("Ii")
                check(key == save.type_id("GREAT_PERSON_CLASS_" + role), "bad Great Person class")
                row.append(value)
            r.read("Ii")
            points.append(row)
        if seat == 0:
            pair["gaul_gp"] = points
        last.append(sum(value // 256 for j, value in enumerate(points[1]) if j != 4))
