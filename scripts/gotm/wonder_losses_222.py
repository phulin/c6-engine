"""Inspect the two XP2 wonder races in Zulu submission 777255."""

import argparse
import json
from pathlib import Path
import re
import struct
import sys
import zlib


def code(name):
    return zlib.crc32(name.encode()) ^ 0xFFFFFFFF


def losses(core, science, size):
    # Player::Stats serializes project counts, lost sites, then cached yields.
    # Anchor both neighboring vectors and match the final Q8 Science sample.
    projects = struct.pack("<II", 38, code("PROJECT_REPAIR_OUTER_DEFENSES"))
    yields = ["FOOD", "PRODUCTION", "GOLD", "SCIENCE", "CULTURE", "FAITH"]
    matches = []
    for marker in re.finditer(re.escape(projects), core):
        start = marker.start() + 4 + 38 * 8
        n, = struct.unpack_from("<I", core, start)
        if n > 38:
            continue
        sites = struct.unpack_from(f"<{n}I", core, start + 4)
        cached = struct.unpack_from("<13I", core, start + 4 + n * 4)
        if (cached[0] == len(yields)
                and list(cached[1::2]) == [code("YIELD_" + k) for k in yields]
                and cached[8] == science * 256 and all(p < size for p in sites)):
            matches.append(sites)
    result, = matches
    return result


def foreign_wonders(core, names, board, player, city):
    # CIVVIS exposes the owner for every plot but only joins local wonders.
    # Walk the already validated map in order using each terrain hash.
    width, height = board["width"], board["height"]
    size = width * height
    token = struct.pack("<II", 6, size)
    terrain = re.compile(b"|".join(re.escape(struct.pack("<I", k))
                                   for k, v in names.items() if v.startswith("TERRAIN_")))
    for marker in re.finditer(re.escape(token), core):
        start = marker.end()
        if not terrain.match(core, start + 12):
            continue
        end = core.find(struct.pack("<III", 1, width, height), start)
        offsets = [m.start() - 12 for m in terrain.finditer(core, start, end)]
        if len(offsets) == size and end > start:
            break
    else:
        raise ValueError("missing complete map")
    result = {}
    for plot, stop in enumerate(offsets[1:] + [end]):
        if board["plots"][plot].get("saved_owner") != player:
            continue
        _, host, district, seat, wonder = struct.unpack_from("<iiibI", core, stop - 17)
        if seat != player:
            raise ValueError("foreign plot owner mismatch")
        if host == city and district != -1 and wonder != 0xFFFFFFFF:
            result[plot] = names[wonder]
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

    data = json.loads(args.pair.read_text())
    raw, _ = save.game_core(args.finish)
    host, = [c for c in data["city_entities"] if c["plot"] == 1051 and c["owner"] == 2]
    print("Zulu losses", losses(raw, data["graphs"]["SCIENCEPERTURN"][-1][1],
                                len(data["end"]["plots"])))
    print("Final wonders at city 1051", foreign_wonders(
        raw, save.vocabulary(args.reader), data["end"], host["owner"], host["id"]))
