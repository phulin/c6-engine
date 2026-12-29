"""Join GOTM 218's village, civic and governor histories to surviving modifiers."""

import json
from pathlib import Path
import struct
import sys

import actions_218
import moments
import research_218


def governor_titles(save, core, pair, research, modifiers):
    check = save.require
    check(pair["graphs"]["GOVERNORS"][0] == [39, 1], "first appointment")
    r = save.Reader(core, 3628444)
    check(r.read("6i") == (6, 12, 65537, 16, 8, 7), "governor roster")
    check(r.read("iiiI") == (0, 16, 65536, save.type_id("GOVERNOR_THE_EDUCATOR"))
          and r.string() == "LOC_GOVERNOR_THE_EDUCATOR_NAME", "first governor")
    host = (131072, pair["cities"][0]["id"])
    check(r.read("ii70x") == host and r.read("4i") == (1, *host, 5), "final posting")
    bits = dict(r.read("IB") for _ in range(r.count()))
    learned = "EDUCATOR_LIBRARIAN EDUCATOR_CONNOISSEUR EDUCATOR_RESEARCHER EDUCATOR_GRANTS MERCHANT_CURATOR"
    check(len(bits) == 48 and {k for k, v in bits.items() if v} ==
          {save.type_id("GOVERNOR_PROMOTION_" + name) for name in learned.split()}, "Pingala titles")

    # Each civic's permanent grant is attached to its own player reference.
    # The Plaza and its buildings use pre-existing game modifiers instead.
    def ref(offset, owner, fields):
        ident, live, version, tag, *rest = save.Reader(core, offset).read("iBB16s3iI")
        check((ident, live, version, *rest) == (owner, 1, 1, *fields), "title reference")
        return tag

    player = ref(18716235, 334, (2, 0, 0, 0))
    check(ref(18724011, 1391, (1, 0, 65536, 0)) != player, "governor object")
    dates = {name: t for t, name in research}
    check(dates["CIVIC_CRAFTSMANSHIP"] == 43 and dates["TECH_SAILING"] == 34,
          "opening research dates")
    grants = {}
    for offset, owner, serial, civic in [
            (18723465, 1306, 1611, "EARLY_EMPIRE"), (18724955, 1520, 1871, "STATE_WORKFORCE"),
            (18729191, 2103, 2302, "DEFENSIVE_TACTICS"), (18734055, 2806, 2982, "MEDIEVAL_FAIRES"),
            (18734879, 2853, 3059, "RECORDED_HISTORY"), (18740551, 3523, 3610, "GUILDS"),
            (18752123, 5464, 4744, "NATIONALISM"), (18761525, 6753, 5506, "CIVIL_ENGINEERING"),
            (18768373, 7406, 5863, "MASS_MEDIA")]:
        name = "CIVIC_" + civic
        check(ref(offset, owner, (2, 0, 1, save.type_id(name))) == player, "title civic")
        check(modifiers[serial] == (owner, "CIVIC_GRANT_PLAYER_GOVERNOR_POINTS", (owner,)),
              "civic grant")
        grants[dates[name]] = name
    capital = pair["cities"][0]
    check(any(d["type"] == "DISTRICT_GOVERNMENT" and d["plot"] == 3734 and d["complete"]
              for d in capital["districts"]) and
          {"BUILDING_GOV_TALL", "BUILDING_GOV_FAITH"} <= set(capital["buildings"]), "Plaza chain")
    for turn, serial, source, modifier in [
            (56, 1044, "DISTRICT_GOVERNMENT", "DISTRICT_GRANT_PLAYER_GOVERNOR_POINTS"),
            (88, 1061, "BUILDING_GOV_TALL", "GOV_BUILDING_TALL_GRANT_GOVERNOR_POINTS"),
            (128, 1057, "BUILDING_GOV_FAITH", "GOV_BUILDING_FAITH_GRANT_GOVERNOR_POINTS")]:
        check(modifiers[serial] == (561, modifier, (334,)), "Plaza grant")
        stats = pair["turns"][turn - 1]["stats"]
        check(stats["DistrictsConstructed" if turn == 56 else "BuildingsConstructed"] > 0,
              "construction interval")
        grants[turn] = source
    check([[t, 1] for t in sorted(grants)] == pair["graphs"]["GOVERNORTITLES"], "title intervals")
    for serial, name in [(1694, "LIBRARIAN_SCIENCE_YIELD_BONUS"),
                         (1695, "LIBRARIAN_CULTURE_YIELD_BONUS"),
                         (1872, "CONNOISSEUR_CULTURE_CITIZEN"),
                         (1944, "RESEARCHER_SCIENCE_CITIZEN")]:
        check(modifiers[serial] == (1391, name, (1391,)), "governor modifier")
    pair["title_sources"] = sorted(grants.items())


def events(save, core, assets, pair):
    check = save.require
    ledger = moments.timeline(core, save, assets / "DLC/expansion2/data")
    research = [(t, name) for t, seat, name, _ in research_218.research(save, core, assets)
                if seat == 0]
    opening = [(t, name) for t, name in research if t <= 31]
    check(opening == [(19, "TECH_IRRIGATION"), (25, "TECH_ANIMAL_HUSBANDRY"),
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
    modifiers = {}
    for _ in range(r.count()):
        owner, key = r.read("ii")
        subjects = r.read("i" * r.count())
        active, was, serial = r.read("BBi")
        tracked = r.read("i" * r.count())
        ignored = r.read("i" * r.count())
        if active and was:
            modifiers[serial] = owner, names[key], subjects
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
    pair["opening_research"] = opening
    governor_titles(save, core, pair, research, modifiers)
    pair["opening_policies"] = [[e["turn"], e["name"]]
                                for e in actions_218.actions(save, core, assets, pair)
                                if e["kind"] == "POLICY_ENACTED" and e["turn"] < 57]


if __name__ == "__main__":
    reader, finish, assets, path = map(Path, sys.argv[1:])
    sys.path.insert(0, str(reader / "tools/gotm"))
    import save

    pair = json.loads(path.read_text())
    events(save, save.game_core(finish)[0], assets, pair)
    json.dump(pair, sys.stdout)
