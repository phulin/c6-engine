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


def check_power_chronology(core, save, pair):
    """Join Cardiff, research and the solar attachments at Liang’s posting."""
    check = save.require
    offsets = (33884334, 33889216, 33893476, 33898802, 33912382, 33919322,
               33920994, 33922354, 33930452, 33939740, 33954386, 33962832,
               33965998, 33966124, 33968036)
    sources = {}
    sites = {}
    for c, offset in zip(pair["cities"], offsets, strict=True):
        obj = save.Reader(core, offset)
        uid, live, version, tag, v, seat, local, extra = obj.read("iBB16s4i")
        check((live, version, v, seat, local, extra) == (1, 1, 2, 0, c["id"], 0),
              "power host")
        if sites:
            check(tag == city_tag, "power host type")
        city_tag = tag
        sites[uid] = c["live_buildings"]
    for n, key in enumerate(("LIGHTHOUSE", "SEAPORT", "SHIPYARD")):
        name = "MINOR_CIV_CARDIFF_POWER_" + key
        sources[8876+n] = (334, name, tuple(uid for uid, buildings in sites.items()
                                          if "BUILDING_" + key in buildings))
    for serial, offset, uid, kind, key, name in [
            (9346, 33984084, 11514, 4, "TECH_SEASTEADS", "TECH_SEASTEADS_DIPLOVP"),
            (9347, 33984122, 11515, 1, "CIVIC_ENVIRONMENTALISM", "ENVIRONMENTALISM_BOOST_ALL_TOURISM")]:
        check(save.Reader(core, offset).read("iBB16xiiiI") ==
              (uid, 1, 1, 2, 0, kind, save.type_id(key)), "research preceding postings")
        sources[serial] = (uid, name, (uid,))
    # ImprovementReference v3. The final attachment at 3094 follows
    # Reyna, but a subsequent repair could also replace old modifiers.
    host = pair["cities"][2]
    check(host["plot"] == 2924, "solar host")
    for offset, uid, plot, serial in [
            (33982474, 11421, 3010, 9266), (33985736, 11608, 2920, 9464),
            (33985782, 11610, 3094, 9468), (33991490, 12058, 2669, 9783)]:
        obj = save.Reader(core, offset)
        check(obj.read("iBB16xiiIiii") == (
            uid, 1, 1, 3, plot, save.type_id("IMPROVEMENT_SOLAR_FARM"),
            131072, host["id"], 0), "solar modifier owner")
        sources[serial] = (uid, "MERCHANT_RENEWABLE_ENERGY_SOLAR_FARM_GENERATE_POWER", ())
        sources[serial+1] = (uid, "SOLAR_FARM_GENERATE_POWER", (uid,))
    return sources
