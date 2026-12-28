"""Read submission 771432's rate records separately from the opening graph."""

import json
from pathlib import Path
import re
import struct
import sys


def city_activation(save, core, width, city, rates):
    # City::Instance v51. Match both packed IDs and the actual center.
    plot, uid = city["plot"], city["id"]
    x, y = plot % width, plot // width
    record = struct.pack("<IIII", 51, uid, x, y)
    save.require(core.count(record) == 1, f"city header at {plot}")
    start = core.index(record) + 8
    save.require(struct.unpack_from("<I", core, start + 24)[0] == uid, "city AI ID")
    population = struct.unpack_from("<i", core, start + 28)[0]

    # Citizens stores the free worker and normal assignments, then locks.
    # The city name and district list ahead of these vectors vary in size.
    jobs = struct.Struct("<37i")
    count = struct.pack("<I", 37)
    candidates = [pos for pos in range(start + 2500, start + 2700)
                  if core.startswith(count, pos) and core.startswith(count, pos + 152)]
    save.require(len(candidates) == 1, "citizen vectors")
    pos = candidates[0]
    workers = jobs.unpack_from(core, pos + 4)
    locks = jobs.unpack_from(core, pos + 156)
    save.require(workers[0] == 1 and sum(workers) == population + 1 and not any(locks),
                 f"citizen count at {plot}")

    history = [city[k]["147"] for k in "Food Production Gold Science Culture Faith".split()]
    if history != [v // 256 for v in rates] or population != city["Population"]["147"]:
        # In 771432 the capital has a longer intervening building component.
        growth = pos + (5577 if plot == 3733 else 5445)
        version, stored, other = struct.unpack_from("<iii", core, growth)
        save.require(version == 23, f"growth component at {plot}")
        starvation = struct.unpack_from("<i", core, growth + 77)[0]
        print(plot, "population", city["Population"]["147"], "->", population,
              "stored Food", stored / 256, "other growth Q8", other,
              "starvation notice", starvation == 147,
              "workers", [i for i, n in enumerate(workers) for _ in range(n)],
              "yields", history, "->", [v / 256 for v in rates])
    return population


def audit(save, core, pair):
    check = save.require
    check(pair["seat"]["leader"] == "LEADER_GITARJA", "wrong seat")
    # The local culture component stores policy hashes paired with slot kinds.
    cards = "RAID NAVAL_INFRASTRUCTURE SKYSCRAPERS WISSELBANKEN RAJ GOV_CLASSICAL_REPUBLIC"
    policies = {save.type_id("POLICY_" + key): key for key in cards.split()}
    r = save.Reader(core, 3150291)
    check(r.read("ii") == (6, 6), "policy vector")
    active = []
    for _ in range(6):
        code, slot = r.read("Ii")
        check(slot in (0, 1, 2, 4) and code in policies, "policy or slot")
        active.append(policies.pop(code))

    def vector(prefix, names):
        return re.compile(struct.pack("<I", len(names)) + b"".join(
            re.escape(struct.pack("<I", save.type_id(prefix + name))) + b"(.{4})"
            for name in names
        ), re.DOTALL)

    def ticks(hit):
        return [int.from_bytes(n, "little", signed=True) for n in hit.groups()]

    yields = vector("YIELD_", "FOOD PRODUCTION GOLD SCIENCE CULTURE FAITH".split())
    # Influence stores a yield vector, four integers (suzerain, changes,
    # disable count and levy timer), then two more yield vectors.
    influence = [m for m in yields.finditer(core)
                 if yields.match(core, m.end() + 16) and yields.match(core, m.end() + 68)]
    check(len(influence) == 18, "unexpected player records")
    player = influence[0]
    rates = ticks(yields.match(core, player.end() + 68))
    patrons = [struct.unpack_from("<i", core, m.end())[0] for m in influence[8:]]
    check(all(-1 <= n < 8 for n in patrons), "suzerain")
    local = sorted((c for c in pair["city_entities"]
                    if c["owner"] == 0 and "147" in c.get("Population", {})),
                   key=lambda c: c["id"] & 65535)
    # The two consecutive city vectors are modified and base yields.
    rows = [m for m in yields.finditer(core, 3651388, 6063749 + 52)
            if yields.match(core, m.end())]
    population = 0
    for c, hit in zip(local, rows, strict=True):
        check(struct.unpack_from("<I", core, hit.start() - 4)[0] == c["id"], "rate ID")
        row = ticks(hit)
        population += city_activation(save, core, pair["end"]["width"], c, row)
        check(c["Faith"]["147"] == row[-1] // 256, f"Faith at {c['plot']}")

    print("Submission population", population)
    rows = [ticks(hit) for hit in rows]

    # The two captured cities have one non-wonder district apiece.
    # District::Instance v15 ends in siege and pillage flags.
    width = pair["end"]["width"]
    for center, plot, kind in [(2880, 2796, "HARBOR"), (2214, 2130, "THEATER")]:
        uid = next(c["id"] for c in local if c["plot"] == center)
        key = struct.pack("<IIII", plot % width, plot // width, uid,
                          save.type_id("DISTRICT_" + kind))
        pos = core.index(key)
        check(core.count(key) == 1 and struct.unpack_from("<i", core, pos - 8)[0] == 15,
              f"district header at {plot}")
        print(plot, kind, "pillaged", bool(core[pos + 422]))
    print("Hanging Gardens", [i for i, p in enumerate(pair["end"]["plots"])
                              if p.get("o") == 0 and p.get("wonder_type") ==
                              "BUILDING_HANGING_GARDENS"])

    # GreatPeoplePoints has consecutive balance, earned and flat-bonus
    # vectors. Only the first nine of the ten classes matter here.
    classes = "GENERAL ADMIRAL ENGINEER MERCHANT PROPHET SCIENTIST WRITER ARTIST MUSICIAN"
    first = 3624959
    points = []
    for start in range(first, first + 3 * 84, 84):
        check(struct.unpack_from("<I", core, start)[0] == 10, "class count")
        reader = save.Reader(core, start + 4)
        values = {}
        for name in classes.split():
            code, amount = reader.read("Ii")
            check(code == save.type_id("GREAT_PERSON_CLASS_" + name), "class hash")
            values[name] = amount
        points.append(values)
    city = sum(row[-1] for row in rows)
    raj = rates[-1] * patrons.count(0)
    unused = points[1]["PROPHET"]
    print("Cards", active)
    print("Suzerains", patrons, "per tributary Q8", rates)
    print("City Faith", city / 256, "whole", sum(row[-1] // 256 for row in rows))
    print("Prophet balance, earned, bonus", [p["PROPHET"] / 256 for p in points])
    print("With Raj and unused Prophets", (city + raj + unused) / 256)
    print("Opening graph", pair["graphs"]["FAITHPERTURN"][-1])


if __name__ == "__main__":
    reader, finish, pair = map(Path, sys.argv[1:])
    sys.path.insert(0, str(reader / "tools/gotm"))
    import save

    audit(save, save.game_core(finish)[0], json.loads(pair.read_text()))
