"""Find the XP2 PlayerStats weapon peaks in GOTM 222's submission."""

import argparse
import json
from pathlib import Path
import re
import struct
import sys


def ratings(core, pair, save):
    # The v27 prefix serializes the gold contribution immediately after
    # total strength. Use the independent turn history to identify the seat.
    stats = pair["turns"][-1]["stats"]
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
        if min(melee, ranged, bombard, air, land, naval) < 0:
            continue
        if 0 <= total - gold - air - land - naval <= 3:
            candidates.append(dict(melee=melee, ranged=ranged, bombard=bombard,
                                   total=total, gold=gold, air=air, land=land, naval=naval))
    save.require(len(candidates) == 1, "no unique military stats record")
    return candidates[0]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reader", type=Path, required=True)
    parser.add_argument("--finish", type=Path, required=True)
    parser.add_argument("--pair", type=Path, required=True)
    args = parser.parse_args()
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(args.reader.resolve() / "tools/gotm"))
    import save

    raw, seat = save.game_core(args.finish)
    pair = json.loads(args.pair.read_text())
    save.require(all(pair["seat"][k] == v for k, v in seat.items()), "seat mismatch")
    print(json.dumps(ratings(raw, pair, save), indent=2))
