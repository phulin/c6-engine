"""Read XP2 district damage, attack counters and locked prices for the human seat."""

import argparse
import json
from pathlib import Path
import re
import struct
import sys


def records(core, board, save):
    sites = {site["plot"]: site for site in board["sites"]}
    width = board["width"]
    result = {}
    # v15 District::Instance through m_bIsComplete. Match the map join
    # from the pair by coordinates, city, district type and completion.
    row = struct.Struct("<IiiIIiiiiiB")
    for marker in re.finditer(b"\x0f\0\0\0", core):
        start = marker.end()
        if start + row.size > len(core):
            break
        uid, x, y, city, kind, inner, outer, last, attacks, cost, done = row.unpack_from(core, start)
        plot = y * width + x
        site = sites.get(plot)
        if not (0 <= x < width and site and city == site["city"]
                and kind == save.type_id(site["type"]) and done == site["complete"]):
            continue
        save.require(plot not in result, f"ambiguous district at {plot}")
        result[plot] = dict(uid=uid, garrison_damage=inner, outer_damage=outer,
                            last_hit=last, strikes=attacks, cost=cost)
    save.require(result.keys() == sites.keys(), "incomplete district records")
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reader", type=Path, required=True)
    parser.add_argument("--finish", type=Path, required=True)
    parser.add_argument("--pair", type=Path, required=True)
    args = parser.parse_args()
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(args.reader.resolve() / "tools/gotm"))
    import save

    raw, _ = save.game_core(args.finish)
    print(json.dumps(records(raw, json.loads(args.pair.read_text())["end"], save), indent=2))
