"""Extract the version 15 tribe and player statistics vectors in GOTM 222."""

import argparse
import json
from pathlib import Path
import re
import struct
import sys


def survey(core, save, opening):
    # Seat 63 Visibility v6. The discovery mask precedes the five explicit
    # layers. Check the signed resource indices against the 54-entry collection.
    n = 74 * 46
    header = struct.pack("<iiiBi", 6, 63, 0 if opening else 2091, 0, n)
    hit, = re.finditer(re.escape(header), core)
    mask = core[hit.end():hit.end()+n]
    save.require(set(mask) <= {0, 1} and sum(mask) == (0 if opening else 2091), "tribe survey")

    def layer(index, tag):
        pos = hit.end() + n + 4 + index * (20 + 2*n)
        save.require(struct.unpack_from("<5I", core, pos) == (tag, index, n, 74, n),
                     "tribe visibility layer")
        return struct.unpack_from(f"<{n}h", core, pos + 20)

    sight = layer(0, 0x11351026)
    reports = layer(2, 0xd180288f)
    names = "ALUMINUM COAL HORSES IRON NITER OIL URANIUM ANTIQUITY_SITE SHIPWRECK".split()
    save.require(struct.unpack_from("<I", core, 1922) == (54,) and all(
        struct.unpack_from("<I", core, 1926 + 8*i)[0] == save.type_id("RESOURCE_" + name)
        for i, name in enumerate(names, 40)), "resource collection")
    save.require(all(v == -1 or (mask[i] and 0 <= v < 54)
                     for i, v in enumerate(reports)), "unexplored resource")
    return dict(explored=[i for i, v in enumerate(mask) if v],
                visible=[i for i, v in enumerate(sight) if v > 0],
                resources={name.lower(): [i for i, v in enumerate(reports) if v == j]
                           for j, name in enumerate(names, 40)})


def check_early_boosts(core, save, techs, zulu):
    for name in ("MASONRY", "CURRENCY", "BRONZE_WORKING"):
        index = techs[save.type_id("TECH_" + name)]
        save.require(index in zulu["boosted"], "opening boost flags")

    # Trade::Edge v3 retains the latest route v4 even on inactive edges.
    # Start counts may therefore exceed the number of surviving dates.
    turns = []
    yields = struct.pack("<iI", 6, save.type_id("YIELD_FOOD"))
    for hit in re.finditer(re.escape(yields), core):
        at = hit.start() - 52
        edge, _, version, _, turn = struct.unpack_from("<5i", core, at)
        if (edge, version) != (3, 4):
            continue
        active, starts, ends = struct.unpack_from("<Bii", core, at + 156)
        owner, = struct.unpack_from("<h", core, at + 36)
        if starts and owner == 0:
            save.require(core.startswith(yields, at + 104) and active in (0, 1)
                         and starts == ends + active and 0 < turn <= 211, "Zulu trade edge")
            turns.append(turn)
    save.require(len(turns) == 21 and min(turns) == 125, "surviving dispatch dates")


def ledger(save, file, names):
    core, _ = save.game_core(file)
    # Tribe records carry both the barbarian seat and their chronological
    # index. Anchor each variable length record at the pair of 64-seat arrays.
    from ratings_222 import research
    # Tech vectors map each stable hash to its collection index.
    header = struct.pack("<II", 77, save.type_id("TECH_POTTERY"))
    pos = next(m.start() for m in re.finditer(re.escape(header), core)
               if core.startswith(header, m.start() + 389))
    technologies = {key: n for n, (key, _) in enumerate(
        struct.iter_unpack("<IB", core[pos+4:pos+389]))}
    save.require(len(technologies) == 77, "technology collection")
    rows = []
    end = None
    for match in re.finditer(re.escape(struct.pack("<ii", 15, 63)), core):
        pos = match.start()
        key, index, x, y, alive = struct.unpack_from("<IiiiB", core, pos + 8)
        if key not in names:
            continue
        if end is None:
            count, = struct.unpack_from("<I", core, pos - 4)
        else:
            save.require(end == pos, "unexpected gap between tribes")
        save.require(index == len(rows) and alive <= 1, "unexpected tribe header")
        start = core.index(struct.pack("<ii", 64, 15), pos)
        # Work backwards from the timers past conversion and theft cooldown.
        end_techs = start - 260 - 8
        stolen = []
        cursor = end_techs - 4
        while (tech := struct.unpack_from("<I", core, cursor)[0]) in technologies:
            stolen.append(technologies[tech])
            cursor -= 4
        save.require(cursor >= pos and tech == len(stolen) == len(set(stolen)), "stolen techs")
        stolen.reverse()
        cooldown, conversion = struct.unpack_from("<ii", core, end_techs)
        save.require(-1 <= cooldown <= 24 and -1 <= conversion, "clan balances")
        timers = struct.unpack_from("<65i", core, start - 260)
        save.require(timers[0] == 64, "missing bribe timers")
        cursor = start + 4
        bribes = []
        for seat in range(64):
            stats = struct.unpack_from("<12i", core, cursor)
            # Both saves have zero hires, hence the empty hired types array.
            save.require(stats[:3] == (15, 0, 0) and stats[4:9] == (0, 0, 0, -1, -1)
                         and stats[10:] == (-1, -1), "unexpected clan operation")
            if stats[3]:
                bribes.append(dict(seat=seat, count=stats[3], last=stats[9], left=timers[seat+1]))
            else:
                save.require(stats[9] == -1 and timers[seat+1] == 0, "unexpected bribe")
            cursor += 48
        size, = struct.unpack_from("<I", core, cursor)
        targets = [struct.unpack_from("<ii", core, cursor + 4 + i*8) for i in range(size)]
        end = cursor + 4 + size * 8
        rows.append(dict(index=index, name=names[key], x=x, y=y, alive=alive,
                         bribes=bribes, targets=targets, stolen=stolen,
                         cooldown=cooldown, conversion=conversion))
    if rows:
        save.require(len(rows) == count, "incomplete tribe list")
        # Preserve graph ticks. Per-turn statistics only give whole Gold.
        reader = save.Reader(core, core.index(save.SUMMARY) + len(save.SUMMARY))
        save.require(reader.read("I") == (3,), "unsupported summary")
        gold = {}
        founded = {}
        for _ in range(reader.count(256)):
            key = reader.string().removeprefix("REPLAYDATASET_")
            reader.string()
            reader.read("iBi")
            n = reader.count()
            if key not in ("TOTALGOLD", "TOTALCITIESBUILT"):
                reader.read(f"{12 * n}s")
                continue
            for _ in range(n):
                seat, turn, value = reader.read("iii")
                if key == "TOTALGOLD":
                    gold[seat, turn] = value
                elif value:
                    founded.setdefault(seat, []).append(turn)
        save.require(reader.read("40s")[0] == bytes(8) + save.SUMMARY * 2, "graph boundary")
        for row in rows:
            for payment in row["bribes"]:
                seat, turn = payment["seat"], payment["last"]
                payment["gold_ticks"] = [gold[seat, turn], gold[seat, turn + 1]]
    # Match the two 144-entry collection keys before using their offsets.
    marker = struct.pack("<II", 144, save.type_id("UNIT_SETTLER"))
    pos = next(m.end() - 4 for m in re.finditer(re.escape(marker), core)
               if core.startswith(struct.pack("<I", save.type_id("UNIT_BUILDER")), m.end()+4))
    keys = [k for k, _ in struct.iter_unpack("<Ii", core[pos:pos+144*8])]
    save.require(len(set(keys)) == 144, "unit collection order")
    for index, name in [(23, "BARBARIAN_HORSEMAN"), (24, "BARBARIAN_HORSE_ARCHER"),
                        (135, "COMANDANTE_GENERAL"), (136, "COLOMBIAN_LLANERO"),
                        (137, "BYZANTINE_DROMON"), (138, "BYZANTINE_TAGMA"),
                        (141, "ETHIOPIAN_OROMO_CAVALRY")]:
        save.require(keys[index] == save.type_id("UNIT_" + name), "unit collection")
    # ClansManager persists claims even when the claimant is no longer alive.
    marker = struct.pack("<iiI", 47, 3, keys[23])
    hit, = re.finditer(re.escape(marker), core)
    r = save.Reader(core, hit.start()+4)
    claims = []
    for _ in range(47):
        version, key, tribe, turn = r.read("iIii")
        save.require(version == 3 and key in keys and
                     ((tribe == turn == -1) or (0 <= tribe < len(rows) and 0 < turn <= 211)),
                     "unique claim")
        claims.append([keys.index(key), tribe, turn])
    techs = research(core, save, not rows, science=True)
    if rows:
        check_early_boosts(core, save, technologies, techs[0])
    shared = techs[13]["known"]
    observations = survey(core, save, not rows)
    observations["civics"] = research(core, save, not rows)[13]["known"]
    return rows, founded if rows else {}, claims, shared, observations


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("reader", "start", "finish", "data"):
        parser.add_argument("--" + key, type=Path, required=True)
    args = parser.parse_args()
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(args.reader.resolve() / "tools/gotm"))
    import save

    xml = (args.data / "barbarianclansmode_gameplaydata.xml").read_text(encoding="utf-8-sig")
    names = {save.type_id(name) & 0xffffffff: name
             for name in re.findall(r'TribeNameType="([^"]+)"', xml)}
    save.require(bool(names), "missing clan definitions")
    opening, _, initial, _, _ = ledger(save, args.start, names)
    finish, founded, claims, shared, observations = ledger(save, args.finish, names)
    save.require(initial == [[k, -1, -1] for k, _, _ in claims], "opening claim table")
    json.dump([opening, finish, founded, claims, shared, observations], sys.stdout)
    print()


if __name__ == "__main__":
    main()
