"""Join the T221 governor roster, posting timers and promotion bits to the two graphs."""


def postings(core, save, pair, centers):
    check = save.require
    # Player Governors v6, Governor v16. Slot and allocation serial both
    # increase without gaps. The governor graph has no simultaneous hires.
    r = save.Reader(core, 4171661)
    check(r.read("6i") == (6, 18, 65537, 16, 8, 7), "governor roster")
    names = "DEFENDER AMBASSADOR CARDINAL RESOURCE_MANAGER BUILDER EDUCATOR MERCHANT".split()
    types = {save.type_id("GOVERNOR_THE_" + name): name for name in names}
    expected = {
        "EDUCATOR": "EDUCATOR_LIBRARIAN EDUCATOR_CONNOISSEUR EDUCATOR_RESEARCHER "
                    "EDUCATOR_GRANTS EDUCATOR_SPACE_INITIATIVE",
        "BUILDER": "BUILDER_GUILDMASTER ZONING_COMMISSIONER",
        "CARDINAL": "CARDINAL_BISHOP",
        "RESOURCE_MANAGER": "RESOURCE_MANAGER_GROUNDBREAKER RESOURCE_MANAGER_SURPLUS_LOGISTICS",
        "MERCHANT": "MERCHANT_LAND_ACQUISITION MERCHANT_HARBORMASTER MERCHANT_TAX_COLLECTOR "
                    "MERCHANT_CONTRACTOR MERCHANT_RENEWABLE_ENERGY",
        "AMBASSADOR": "AMBASSADOR_MESSENGER AMBASSADOR_AFFLUENCE",
        "DEFENDER": "REDOUBT",
    }
    hires = pair["graphs"]["GOVERNORS"]
    titles = pair["graphs"]["GOVERNORTITLES"]
    check(len(hires) == 7 and len(titles) == 18 and all(v == 1 for _, v in titles)
          and all(row in titles for row in hires), "title history")
    roster = pair["governors"] = []
    for n, (turn, _) in enumerate(hires):
        index, v, uid, kind = r.read("iiiI")
        name = types[kind]
        check((index, v, uid) == (n, 16, ((n + 1) << 16) + n)
              and r.string() == f"LOC_GOVERNOR_THE_{name}_NAME", "appointment")
        player, local = r.read("ii70x")
        count, host, city, turns = r.read("4i")
        check((count, host, city) == (1, player, local) and player >> 16 == 2, "posting")
        seat = player & 65535
        bits = dict(r.read("IB") for _ in range(r.count()))
        check(len(bits) == 48 and set(bits.values()) == {0, 1}, "promotion flags")
        learned = expected.pop(name).split()
        check({k for k, b in bits.items() if b} ==
              {save.type_id("GOVERNOR_PROMOTION_" + key) for key in learned}, "earned titles")
        check(r.read("Bi") == (int(name == "AMBASSADOR"), 0), "posting flags")
        roster.append(dict(name=name, id=uid, turn=turn, owner=seat, plot=centers[seat, local],
                           turns=turns, titles=learned))
    check(sum(len(g["titles"]) for g in roster) == len(titles), "governor title total")
