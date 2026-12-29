"""Join GOTM 218's first two village moments to surviving modifier instances."""

import json
from pathlib import Path
import struct
import sys

import moments
import research_218


def events(save, core, assets, pair):
    check = save.require
    ledger = moments.timeline(core, save, assets / "DLC/expansion2/data")
    research = [(t, name) for t, seat, name, _ in research_218.research(save, core, assets)
                if seat == 0 and t <= 31]
    check(research == [(19, "TECH_IRRIGATION"), (25, "TECH_ANIMAL_HUSBANDRY"),
                       (31, "CIVIC_FOREIGN_TRADE")], "opening research")
    early = [(e["turn"], e["seat"], e["kind"], e["score"], e["x"] + 84 * e["y"] if e["x"] >= 0 else None)
             for e in ledger if e["turn"] <= 31 and e["score"] and
             (e["seat"] == 0 or (e["turn"] <= 15 and "PANTHEON" in str(e["kind"])))]
    check(early == [(12, 0, "MOMENT_GOODY_HUT_TRIGGERED", 1, 3400),
                    (14, 7, "MOMENT_PANTHEON_FOUNDED_FIRST_IN_WORLD", 2, None),
                    (15, 0, "MOMENT_GOODY_HUT_TRIGGERED", 1, 4074),
                    (15, 0, "MOMENT_PANTHEON_FOUNDED", 1, None),
                    (18, 0, "MOMENT_BARBARIAN_CAMP_DESTROYED", 2, 3907),
                    (26, 0, "MOMENT_FIND_NATURAL_WONDER_FIRST_IN_WORLD", 3, None)], "early moments")
    check([e["extra"][0][1] for e in ledger if e["turn"] <= 15
           and "PANTHEON" in str(e["kind"])] == [0, 6], "pantheon sequence")
    r = save.Reader(core, 2414218)
    check(r.read("ii") == (1, 8), "Goody Hut v1")
    counts = dict(r.read("Ii") for _ in range(8))
    check([counts[save.type_id("GOODYHUT_" + k)] for k in
           "CULTURE GOLD FAITH MILITARY SCIENCE SURVIVORS DIPLOMACY".split()]
          == [1, 1, 1, 1, 2, 1, 0] and sum(counts.values()) == 7, "village categories")
    check([t["turn"] for t in pair["turns"] if t["stats"].get("GoodyHutsPopped")]
          == [12, 15, 72, 77, 80, 112, 117], "village dates")

    # Modifier object pool v4. Unit and city references carry the
    # owner's local ID including its generation.
    def reference(offset, uid, local):
        ident, live, version, tag, v, seat, packed, extra = save.Reader(core, offset).read("iBB16s4i")
        check((ident, live, version, v, seat, packed, extra) == (uid, 1, 1, 2, 0, local, 0),
              "object reference")
        return tag

    scout = reference(18718469, 774, 196608)
    check(scout == reference(18718645, 823, 262146), "Scout references")
    capital = reference(18717121, 611, pair["cities"][0]["id"])
    check(capital != scout and capital == reference(18725863, 1656, pair["cities"][3]["id"])
          and pair["cities"][3]["plot"] == 3319, "city references")
    for offset, local in ((3167826, 196608), (3179428, 262146)):
        check(struct.unpack_from("<iiI", core, offset) == (28, local, save.type_id("UNIT_SCOUT")),
              "Scout instance")
    check(pair["totals"]["UnitsTrainedByType"]["UNIT_SCOUT"] == 2, "Scout total")

    r = save.Reader(core, 18978482)
    check(r.read("Bii") == (5, 5978, 1162), "modifier system")
    names = []
    for _ in range(1162):
        check(r.read("B") == (3,), "definition version")
        names.append(r.string())
        r.read("I2B")
        r.string()
        r.string()
        for _ in range(6 * r.count()):
            r.string()
        r.read("BHHB")
    rows = []
    for _ in range(r.count()):
        owner, key = r.read("ii")
        subjects = r.read("i" * r.count())
        active, was, serial = r.read("BBi")
        tracked = r.read("i" * r.count())
        ignored = r.read("i" * r.count())
        if owner in (774, 823) and names[key].startswith("GOODY_"):
            check(active == was == 1 and subjects == tracked and not ignored, "village modifier")
            rows.append((serial, owner, names[key], subjects))
        if names[key] == "LADY_OF_THE_REEDS_PRODUCTION2":
            check(serial == 1252 and subjects[0] == 611 and len(subjects) == 27, "pantheon cities")
            rows.append((serial, owner, names[key], (subjects[0],)))
    check(r.string() == "GAME_EFFECTS" and rows == [
        (1206, 774, "GOODY_MILITARY_GRANT_SCOUT", (611,)),
        (1251, 823, "GOODY_GOLD_SMALL_MODIFIER", (823,)),
        (1252, 880, "LADY_OF_THE_REEDS_PRODUCTION2", (611,)),
        (2254, 823, "GOODY_SURVIVORS_GRANT_BUILDER", (1656,)),
        (2363, 823, "GOODY_SCIENCE_GRANT_ONE_TECH_BOOST", (823,))], "reward order")
    # The first two serials precede the pantheon. They exhaust the
    # two village moments before that event, in the same order.
    pair["opening_events"] = [[moment[0], moment[4], modifier[2]]
                              for moment, modifier in zip((early[0], early[2]), rows[:2], strict=True)]
    pair["opening_research"] = research


if __name__ == "__main__":
    reader, finish, assets, path = map(Path, sys.argv[1:])
    sys.path.insert(0, str(reader / "tools/gotm"))
    import save

    pair = json.loads(path.read_text())
    events(save, save.game_core(finish)[0], assets, pair)
    json.dump(pair, sys.stdout)
