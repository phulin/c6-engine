"""Join the closing influence, resource ownership and allocation vectors."""

import re
import struct


def imports(core, save, pair, centers):
    check = save.require
    yields = re.compile(struct.pack("<I", 6) + b"".join(
        re.escape(struct.pack("<I", save.type_id("YIELD_" + k))) + b".{4}"
        for k in "FOOD PRODUCTION GOLD SCIENCE CULTURE FAITH".split()), re.DOTALL)
    influence = [m.end() + 16 for m in yields.finditer(core)
                 if yields.match(core, m.end() + 16) and yields.match(core, m.end() + 68)]
    keys = {save.type_id(k): k for k in {p["r"] for p in pair["end"]["plots"] if "r" in p}}
    marker = struct.pack("<III", 54, save.type_id("RESOURCE_BANANAS"), 3)
    accounts = [m.start() for m in re.finditer(re.escape(marker), core)
                if struct.unpack_from("<I", core, m.start()+1044)[0] == save.type_id("RESOURCE_MAIZE")]
    check(len(influence) == len(accounts) == 22, "player components")
    minors = pair["minor_imports"] = []
    for seat in [0, *range(8, 20)]:
        offset = influence[seat]
        check(accounts[seat] < offset < accounts[seat+1], "seat order")
        r = save.Reader(core, accounts[seat])
        balances = {}
        for _ in range(r.count()):
            key, count, owned, received, sent = r.read("I4i")
            check(count == 3, "resource ownership")
            if key in keys and (owned or received or sent):
                balances[keys[key]] = [owned, received, sent]
        if not seat:
            pair["resource_accounts"] = balances
            continue
        patron, = save.Reader(core, offset - 16).read("i")
        vectors = []
        for start in (offset - 656, offset - 396):
            r = save.Reader(core, start)
            check(r.count() == 64, "token count")
            vectors.append(r.read("8i"))
        tokens = [a+b for a, b in zip(*vectors)]
        center, = [q for (owner, _), q in centers.items() if owner == seat]
        minors.append(dict(center=center, patron=patron, tokens=tokens, balances=balances))

    r = save.Reader(core, 3898835)
    grants = pair["luxury_grants"] = []
    for _ in range(r.count()):
        city, key = r.read("iI")
        grants.append([centers[0, city], keys[key]])
    check(len(grants) == 52 and r.count() == 54, "luxury allocations")
