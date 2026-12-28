"""Read submission 771432's rate records separately from the opening graph."""

import json
from pathlib import Path
import re
import struct
import sys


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
    rows = [ticks(m) for m in yields.finditer(core, 3651388, 6063749 + 52)
            if yields.match(core, m.end())]
    for c, row in zip(local, rows, strict=True):
        check(c["Faith"]["147"] == row[-1] // 256, f"Faith at {c['plot']}")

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
