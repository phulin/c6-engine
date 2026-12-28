"""Recover XP2 PlayerStats and unit records for GOTM 222."""

import argparse
import json
from pathlib import Path
import re
import struct
import sys


def ratings(core, stats, save, *, activated=False):
    # The v27 prefix serializes the gold contribution immediately after
    # total strength. Use the independent turn history to identify the seat.
    row = struct.Struct("<10i")
    candidates = []
    for marker in re.finditer(b"\x1b\0\0\0", core):
        if marker.end() + row.size > len(core):
            break
        melee, ranged, bombard, total, gold, air, land, naval, kills, camps = row.unpack_from(
            core, marker.end()
        )
        if (gold, kills, camps) != (stats["Gold"] // 12, stats["BarbariansKilled"],
                                    stats["BarbarianCampsCleared"]):
            continue
        # Total truncates once, while each domain and gold truncate separately.
        # The opening's other major players have not activated yet.
        if activated and land == 0:
            continue
        if min(melee, ranged, bombard, air, land, naval) < 0:
            continue
        if 0 <= total - gold - air - land - naval <= 3:
            candidates.append(dict(melee=melee, ranged=ranged, bombard=bombard,
                                   total=total, gold=gold, air=air, land=land, naval=naval))
    save.require(len(candidates) == 1, "no unique military stats record")
    return candidates[0]


def opening(core, pair, save):
    # The opening has its own v28 unit table bounds.
    stats = ratings(core, pair["turns"][0]["stats"], save, activated=True)
    kinds = {save.type_id("UNIT_" + k): k for k in ("SETTLER", "WARRIOR")}
    rows = []
    start = 1264319
    save.require(struct.unpack_from("<ii", core, start - 8) == (8, 2), "opening unit table")
    for marker in re.finditer(b"\x1c\0\0\0", core[start:1276000]):
        i = start + marker.start() - 4
        slot, _, packed, kind = struct.unpack_from("<iiII", core, i)
        if slot != packed & 65535 or slot not in (0, 1):
            continue
        if kind not in kinds:
            continue
        x, y, _, owner = struct.unpack_from("<4i", core, i + 32)
        rank, _, _, damage = struct.unpack_from("<iIIi", core, i + 57)
        save.require(owner == damage == 0 and rank == slot - 1, "opening unit")
        rows.append(dict(kind=kinds[kind].lower(), plot=x + 74*y))
    save.require(len(rows) == 2, "opening roster")
    stats["units"] = rows
    return stats


def roster(core, pair, save, names):
    # The local v28 unit table follows its capacity and active count.
    # Keep the complete slot check, including civilians in transit.
    start = 2334231
    check = save.require
    check(struct.unpack_from("<ii", core, start - 8) == (56, 49), "unit table size")
    kinds = {save.type_id(k): k for k in pair["totals"]["UnitsTrainedByType"]}
    slots = []
    combat = []
    for marker in re.finditer(b"\x1c\0\0\0", core[start:2618000]):
        i = start + marker.start() - 4
        slot, _, packed, kind = struct.unpack_from("<iiII", core, i)
        if kind not in kinds or slot != packed & 65535:
            continue
        slots.append(slot)
        x, y, _, owner = struct.unpack_from("<4i", core, i + 32)
        check(owner == 0, "foreign unit")
        key = kinds[kind][5:]
        if key in {"SETTLER", "BUILDER", "TRADER", "GREAT_GENERAL",
                   "OBSERVATION_BALLOON", "SUPPLY_CONVOY"}:
            continue
        rank, _, _, damage = struct.unpack_from("<iIIi", core, i + 57)
        check(rank in range(3) and 0 <= damage < 100 and 0 <= x < 74 and 0 <= y < 46,
              "combat header")
        # Variable-length records precede Experience. Locate the v7
        # promotion array by count and first key, then read its prefix.
        first = struct.pack("<II", 145, save.type_id("PROMOTION_RANGER"))
        j = core.index(first, i + 2700, i + 2900) + 4
        version, ready, _, xp, level = struct.unpack_from("<iBBii", core, j - 30)
        promotions = []
        for code, earned in struct.iter_unpack("<IB", core[j:j + 145 * 5]):
            check(earned in (0, 1), "promotion flag")
            if earned:
                check(names[code].startswith("PROMOTION_"), "unknown promotion")
                promotions.append(names[code][10:].lower())
        check(version == 7 and level == len(promotions) + 1, "experience prefix")
        check(ready == (xp == 15 * level * (level + 1) // 2), "promotion threshold")
        combat.append(dict(slot=slot, kind=key.lower(), plot=x + 74*y, rank=rank,
                           damage=damage, xp=xp, level=level, promotions=promotions))
    check(slots == [n for n in range(50) if n != 7], "unexpected unit slots")
    check(len(combat) == 23, "combat roster size")
    return combat


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reader", type=Path, required=True)
    parser.add_argument("--start", type=Path)
    parser.add_argument("--finish", type=Path, required=True)
    parser.add_argument("--pair", type=Path, required=True)
    args = parser.parse_args()
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(args.reader.resolve() / "tools/gotm"))
    import save

    raw, seat = save.game_core(args.finish)
    pair = json.loads(args.pair.read_text())
    save.require(all(pair["seat"][k] == v for k, v in seat.items()), "seat mismatch")
    result = ratings(raw, pair["turns"][-1]["stats"], save)
    if args.start:
        first, first_seat = save.game_core(args.start)
        save.require(first_seat == seat, "opening seat mismatch")
        result["opening"] = opening(first, pair, save)
    result["combat"] = roster(raw, pair, save, save.vocabulary(args.reader))
    print(json.dumps(result, indent=2))
