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
    # Influence v22. Tokens to give precede the three duplication and
    # first contact counters. The last two components belong to 62 and 63.
    tokens = pair["unused_envoys"] = []
    for offset, seat in zip(influence, [*range(20), 62, 63], strict=True):
        version, owner = struct.unpack_from("<ii", core, offset - 697)
        check((version, owner) == (22, seat), "influence seat")
        tokens.append(struct.unpack_from("<i", core, offset - 672)[0])
    minors = pair["minor_imports"] = []
    strategic = pair["strategic_accounts"] = {}
    kinds = {"RESOURCE_" + k for k in "ALUMINUM COAL HORSES IRON NITER OIL URANIUM".split()}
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
        # The full Q8 extraction vector follows ownership. Skip the
        # variable-length luxury awards to reach the reservation vector.
        rates = dict(r.read("Ii") for _ in range(r.count()))
        for _ in range(r.count()):
            r.read("iI")
        held = dict(r.read("Ii") for _ in range(r.count()))
        check(len(rates) == 54 and rates.keys() == held.keys(), "resource keys")
        rows = strategic[seat] = {}
        for name in sorted(kinds):
            key = save.type_id(name)
            stock, received, sent = balances.get(name, (0, 0, 0))
            check(not received and not sent, "unexpected strategic trade")
            rows[name] = [stock, rates[key], held[key]]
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


def growth(core, save, start, center, pair, *, foreign=False):
    """Resolve Growth v23 before each city's live building locations."""
    records = []
    for pos in range(start - 11500, start - 10800):
        v = struct.unpack_from("<11iB22i", core, pos)
        if v[0] == 23 and all(x == -(1 << 31) or 0 < x <= 221 for x in v[20:24]):
            records.append((pos, v))
    save.require(len(records) == 1, f"ambiguous Growth component {start} {center}")
    (pos, v), = records
    faith(core, save, pos, center, pair)
    if foreign:
        return
    save.require(not any(v[i] for i in (8, 10, *range(12, 19), 24, *range(26, 33))),
                 "unexpected additional amenity modifiers")
    pair.setdefault("growth", {})[center] = dict(
        food_q8=v[1], other_q8=v[2], housing_buildings=v[4], housing_civics=v[7],
        civics=v[9], improvements=v[19], governors=v[25],
        notices=[None if x < 0 else x for x in v[20:24]])


def check_sources(core, save):
    """Check the player and wildcard/economic policy objects used by the control."""
    for seat in (8, 9, 12):
        row = save.Reader(core, 33881696 + 38 * seat)
        save.require(row.read("iBB16x4i") == (334 + seat, 1, 1, 2, seat, 0, 0),
                     "city-state player reference")
    for i, name in enumerate(("POLICY_GOV_CLASSICAL_REPUBLIC", "POLICY_SPORTS_MEDIA")):
        row = save.Reader(core, 33989320 + 38 * i)
        save.require(row.read("iBB16xiiiI") == (11940 + i, 1, 1, 2, 0, 3, save.type_id(name)),
                     "amenity policy reference")
    return {
        (343, "MINOR_CIV_CARDIFF_UNIQUE_INFLUENCE_POWER_LIGHTHOUSE"): (334,),
        (346, "MINOR_CIV_MEXICO_CITY_UNIQUE_INFLUENCE_BONUS"): (334,),
        (11940, "CLASSICAL_REPUBLIC_AMENITY"): (726, 1170, 1414, 1924, 3458, 4641, 4776, 4940,
                                               5987, 7118, 9030, 10025, 10235, 10238, 10326),
        (11941, "SPORTSMEDIA_STADIUMENTERTAINMENT"): (1414, 4776),
    }


def faith(core, save, pos, center, pair):
    """City Religion v5 is immediately after Growth and its keyed entries."""
    keys = {save.type_id("RELIGION_" + key): key for key in
            "CATHOLICISM PROTESTANTISM JUDAISM ZOROASTRIANISM BUDDHISM".split()}
    keys[0xffffffff] = None
    r = save.Reader(core, pos+129)
    for _ in range(r.count(2)):
        r.read("Ii")
    version, majority, n = r.read("iII")
    save.require(version == 5 and 1 <= n <= 6, "religion component")
    rows = []
    for _ in range(n):
        v, key, followers, pressure, initiated = r.read("iIiiB")
        save.require(v == 5 and followers >= 0 and pressure >= 0 and initiated <= 1,
                     "follower record")
        rows.append([keys[key], followers, pressure, bool(initiated)])
    upcoming, turns = r.read("Ii")
    save.require((keys[upcoming] is None) == (turns == 0), "next religion")
    pair.setdefault("religion", {})[center] = dict(
        majority=keys[majority], rows=rows, upcoming=keys[upcoming], turns=turns,
        pressure_modifier=r.read("i")[0])
