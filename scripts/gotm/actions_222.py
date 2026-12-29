"""Dated occurrences and appointment order in Shaka's T211 submission."""

from collections import Counter
import re
import struct


def actions(core, save, pair, policies):
    check = save.require
    # The next section repeats T211 items. Restrict searches to the
    # original occurrences and cross-check against the conquest graph.
    start, end = 19948703, 20013308
    check(struct.unpack_from("<ii", core, start) == (3, 2486), "gossip header")
    check(struct.unpack_from("<ii", core, end) == (3, 9), "visibility header")

    def occurrences(kind):
        marker = struct.pack("<I", save.type_id("GOSSIP_" + kind)) * 2
        for hit in re.compile(re.escape(marker)).finditer(core, start + 8, end):
            turn, owner, v, value = struct.unpack_from("<iiiI", core, hit.end())
            if owner == 0:
                check(v == 6 and 1 <= turn <= 211, "occurrence")
                yield turn, value, hit.end() + 16

    check(Counter(str(t) for t, _, _ in occurrences("CONQUER_CITY")) == pair["conquests"],
          "Zulu captures")
    names = {save.type_id("POLICY_" + k.upper()): k for k in policies["enacted"]}
    cards = {}
    for turn, key, _ in occurrences("POLICY_ENACTED"):
        cards.setdefault(turn, []).append(names[key])
    check(sum(map(len, cards.values())) == 25, "policy occurrences")
    governments = {save.type_id("GOVERNMENT_" + k.upper()): k for k in policies["used"]}
    changes = [[turn, governments[key]] for turn, key, _ in occurrences("CHANGE_GOVERNMENT")]
    check(len(changes) == 3 and changes[-1][0] == policies["adopted"], "government changes")
    units = {save.type_id("UNIT_" + k): k.lower() for k in
             "PERSIAN_IMMORTAL CAVALRY FIELD_CANNON ARTILLERY".split()}
    targets = {save.type_id("IMPROVEMENT_" + k): k.lower() for k in
               "FARM PLANTATION PASTURE ROCK_HEWN_CHURCH MINE".split()}
    raids = []
    for turn, key, pos in occurrences("PILLAGE"):
        imp, building, district = struct.unpack_from("<3i", core, pos)
        check(building == -1 and (imp == -1) != (district == -1), "pillage target")
        if imp == -1:
            check(district & 0xffffffff == save.type_id("DISTRICT_CAMPUS"), "Campus")
            target = dict(district="campus")
        else:
            target = dict(improvement=targets[imp & 0xffffffff])
        raids.append(dict(turn=turn, unit=units[key], **target))
    check(len(raids) == 10, "pillage occurrences")
    return dict(cards=cards, changes=changes, pillages=raids, hires=hires(core, save, pair))


def hires(core, save, pair):
    check = save.require
    r = save.Reader(core, 2647548)
    check(r.read("6i") == (6, 14, 65537, 16, 8, 7), "governor roster")
    names = {save.type_id("GOVERNOR_THE_" + k): k for k in
             "EDUCATOR BUILDER RESOURCE_MANAGER CARDINAL MERCHANT AMBASSADOR DEFENDER".split()}
    titles = pair["graphs"]["GOVERNORTITLES"]
    results = []
    for n, (turn, count) in enumerate(pair["graphs"]["GOVERNORS"]):
        index, version, uid, kind = r.read("iiiI")
        name = names.pop(kind)
        check(count == 1 and [turn, count] in titles and (index, version, uid) ==
              (n, 16, ((n + 1) << 16) + n), "appointment order")
        check(r.string() == f"LOC_GOVERNOR_THE_{name}_NAME", "governor type")
        owner, city = r.read("ii70x")
        postings = [r.read("3i") for _ in range(r.count())]
        check(postings[0][:2] == (owner, city) and owner == 131072, "final assignment")
        flags = dict(r.read("IB") for _ in range(r.count()))
        check(len(flags) == 48 and set(flags.values()) == {0, 1}, "promotion table")
        if not n:
            check({h for h, v in flags.items() if v} == {
                save.type_id("GOVERNOR_PROMOTION_EDUCATOR_" + k)
                for k in ("LIBRARIAN", "CONNOISSEUR", "RESEARCHER", "GRANTS")}, "Pingala")
        check(r.read("Bi") == (int(name == "AMBASSADOR"), 0), "posting suffix")
        results.append(dict(turn=turn, name=name, titles=sum(flags.values())))
    check(not names and sum(g["titles"] for g in results) == len(titles) == 14, "titles")
    return results
