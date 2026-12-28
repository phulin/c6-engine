"""Join the final collections, policies, workers and suzerains of 791528."""

import argparse
from collections import Counter
import json
from pathlib import Path
import sys
import zlib


def code(key):
    return zlib.crc32(key.encode()) ^ 0xFFFFFFFF


# Start of the GreatWorkBuildings vectors, including their counts.
OFFSETS = {
    2912: 3404801, 2741: 3428053, 2905: 3451279, 2578: 3497679,
    3329: 3520926, 3662: 3544106, 3586: 3567403, 3657: 3590643,
    3151: 3613797, 3750: 3636993, 4090: 3683182, 4009: 3706317,
}


def attach_culture(save, core, pair):
    require = save.require
    require(pair["totals"]["CurrentGovernment"] == {"GOVERNMENT_DIGITAL_DEMOCRACY": 0},
            "unexpected government")
    keys = (
        "levee_en_masse ecommerce collective_activism online_communities "
        "satellite_broadcasts market_economy colonial_taxes heritage_tourism "
        "international_space_agency gov_democracy sports_media"
    ).split()
    names = {code("POLICY_" + key.upper()): key for key in keys}
    r = save.Reader(core, 3793328)
    require(r.read("ii") == (11, 11), "unexpected policy count")
    cards = pair["policies"] = []
    for _ in range(11):
        key, slot = r.read("Ii")
        require(key in names and slot in (0, 1, 4), "unexpected card or slot")
        cards.append(dict(key=names.pop(key), slot=slot))

    # Each local city has two radius-three vectors, ordinary and locked jobs.
    offsets = [
        3384406, 3407773, 3431016, 3454252, 3477399, 3500680, 3523860,
        3547140, 3570397, 3593534, 3616747, 3639903, 3662941, 3686071, 3709195,
    ]
    for c, offset in zip(pair["cities"], offsets, strict=True):
        r = save.Reader(core, offset)
        counts = []
        for _ in range(2):
            require(r.count() == 37, "unexpected worker vector")
            counts.append(r.read("i" * 37))
        jobs = [a + b for a, b in zip(*counts)]
        require(jobs[0] == 1 and min(jobs) >= 0 and sum(jobs) == c["pop"] + 1,
                "worker count disagrees with population")
        c["jobs"] = jobs

    # Influence stores the suzerain, change count, disable count and levy
    # timer just before the six yield modifiers per tributary.
    def rates(offset):
        r = save.Reader(core, offset)
        require(r.count() == 6, "bad influence yield count")
        values = {}
        for key in "food production gold science culture faith".split():
            h, value = r.read("Ii")
            require(h == code("YIELD_" + key.upper()), "bad yield hash")
            values[key] = value
        return values

    modifiers = rates(4066287)
    require(modifiers["science"] == modifiers["culture"] == 5 * 256,
            "unexpected suzerainty bonus")
    minors = [
        20910714, 21549023, 22205802, 22881367, 23516843, 24062578,
        24708690, 25345038, 26022737, 26684096, 27347462, 27993930,
    ]
    pair["suzerains"] = []
    for offset in minors:
        rates(offset)
        suzerain, = save.Reader(core, offset - 16).read("i")
        require(-1 <= suzerain < 8, "bad suzerain")
        pair["suzerains"].append(suzerain)


def attach(save, core, pair):
    attach_culture(save, core, pair)
    require = save.require
    r = save.Reader(core, 31928930)
    require(r.count() == 109, "unexpected work count")
    artifacts = {code(f"GREATWORK_ARTIFACT_{i+1}"): i for i in range(25)}
    relics = {code(f"GREATWORK_RELIC_{i+1}"): i for i in range(24)}
    works = []
    ordinals = Counter()
    for index in range(109):
        version, key, origin, turn = r.read("iIii")
        name = r.string()
        require(version == 6 and 0 <= origin < 64 and 0 < turn <= 203, "bad work")
        work = dict(index=index, origin=origin, turn=turn)
        if key in artifacts:
            work["artifact"] = artifacts[key]
        elif key in relics:
            work["relic"] = relics[key]
        else:
            require(name.startswith("LOC_GREAT_PERSON_INDIVIDUAL_"), "bad creator")
            # In this save, creation order matches work order. In particular
            # all mixed-form artists created their works in definition order.
            person = name.removeprefix("LOC_GREAT_PERSON_INDIVIDUAL_").removesuffix("_NAME").lower()
            work.update(person=person, ordinal=ordinals[person])
            ordinals[person] += 1
        works.append(work)
    occupied = set()
    for city in pair["cities"]:
        if city["plot"] not in OFFSETS:
            continue
        buildings = city["buildings"] + [w["type"] for w in city["wonders"]]
        keys = {code(k): k[9:].lower() for k in buildings}
        r = save.Reader(core, OFFSETS[city["plot"]])
        rows = city["collections"] = {}
        for _ in range(r.count(5)):
            key, = r.read("I")
            require(key in keys and keys[key] not in rows, "bad venue")
            row = rows[keys[key]] = []
            for _ in range(r.count(4)):
                version, kind, index = r.read("iii")
                require(version == 10 and 0 <= kind <= 6, "bad slot")
                if index == -1:
                    row.append(None)
                else:
                    require(0 <= index < len(works) and index not in occupied, "bad index")
                    occupied.add(index)
                    row.append(works[index])
    require(len(occupied) == 73, "unexpected collection size")
    r = save.Reader(core, 3795487)
    locations = {}
    for _ in range(r.count(97)):
        plot, lifetime, visitors = r.read("iii")
        require(plot not in locations and 0 <= visitors <= 1, "bad location")
        locations[plot] = lifetime
        r.read("ii" * visitors)
    require(len(locations) == 97, "unexpected location count")
    pair["tourism_lifetime"] = locations


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reader", type=Path, required=True)
    parser.add_argument("--finish", type=Path, required=True)
    args = parser.parse_args()
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(args.reader.resolve() / "tools/gotm"))
    import save

    pair = json.load(sys.stdin)
    attach(save, save.game_core(args.finish)[0], pair)
    json.dump(pair, sys.stdout, separators=(",", ":"))
