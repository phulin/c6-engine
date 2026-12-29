"""Check the early Mali appointments and the surviving gossip occurrences."""

import re
import struct


def check_mali(core, save):
    # Allocation serials and slot indices advance together. Join them in
    # order to the seven single hires in the GOVERNORS graph.
    r = save.Reader(core, 4604164)
    save.require(r.read("6i") == (6, 19, 65537, 16, 8, 7), "Mali governor roster")
    roster = [
        ("RESOURCE_MANAGER", 196610, "RESOURCE_MANAGER_GROUNDBREAKER RESOURCE_MANAGER_EXPEDITION"),
        ("EDUCATOR", 65536, "EDUCATOR_LIBRARIAN EDUCATOR_CONNOISSEUR EDUCATOR_RESEARCHER "
         "EDUCATOR_GRANTS MERCHANT_CURATOR EDUCATOR_SPACE_INITIATIVE"),
        ("MERCHANT", 131073, "MERCHANT_LAND_ACQUISITION MERCHANT_HARBORMASTER "
         "MERCHANT_TAX_COLLECTOR MERCHANT_CONTRACTOR"),
        ("CARDINAL", 1114128, "CARDINAL_BISHOP CARDINAL_LAYING_ON_OF_HANDS CARDINAL_CITADEL_OF_GOD "
         "CARDINAL_DIVINE_ARCHITECT"),
        ("AMBASSADOR", 393221, "AMBASSADOR_MESSENGER"),
        ("DEFENDER", 262147, "REDOUBT"),
        ("BUILDER", 327684, "BUILDER_GUILDMASTER"),
    ]
    for n, (name, city, titles) in enumerate(roster):
        key = "GOVERNOR_THE_" + name
        save.require(r.read("iiiI") == (n, 16, (n + 1) * 65536 + n, save.type_id(key))
                     and r.string() == "LOC_" + key + "_NAME", name)
        save.require(r.read("ii70x") == (131072, city) and
                     r.read("4i") == (1, 131072, city, 3 if name == "DEFENDER" else 5), name)
        bits = dict(r.read("IB") for _ in range(r.count()))
        save.require(len(bits) == 48 and set(bits.values()) == {0, 1} and
                     {k for k, b in bits.items() if b} ==
                     {save.type_id("GOVERNOR_PROMOTION_" + k) for k in titles.split()}, name)
        save.require(r.read("Bi") == (int(name == "AMBASSADOR"), 0), name)
        print("Mali governor slot, name, final city, titles", n, name, city, titles)

    def occurrences(key):
        tag = struct.pack("<I", save.type_id("GOSSIP_" + key))
        for match in re.finditer(re.escape(tag * 2), core):
            turn, owner, version, value = struct.unpack_from("<iiiI", core, match.end())
            if owner == 0 and turn <= 94:
                save.require(version == 6, key)
                yield turn, value

    for key, prefix, events in [
        ("CHANGE_GOVERNMENT", "GOVERNMENT_", [(58, "CLASSICAL_REPUBLIC")]),
        ("POLICY_ENACTED", "POLICY_", [(43, "LAND_SURVEYORS"), (43, "DISCIPLINE"),
                                       (58, "DIPLOMATIC_LEAGUE"), (70, "CHARISMATIC_LEADER"),
                                       (93, "SERFDOM"), (94, "SERFDOM")]),
    ]:
        save.require(list(occurrences(key)) == [(t, save.type_id(prefix + k)) for t, k in events],
                     key)
        print("Mali", key, events)
    deals = list(occurrences("TRADE_DEAL"))
    save.require([d for d in deals if d[0] <= 60 or 85 <= d[0] <= 92] ==
                 [(43, 3), (45, 3), (49, 6), (49, 6), (55, 6), (60, 6), (60, 3),
                  (85, 6), (86, 6), (87, 3), (88, 6), (90, 3), (92, 3)], "Mali deals")
    print("Mali trade deal occurrences by turn and partner", deals)
