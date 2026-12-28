"""Check XP2 archaeological records against GOTM 222's map and extractions."""

import argparse
import json
from pathlib import Path
import re
import struct
import sys


def records(core, save, board):
    # Version 2 vector of version 2 records. The two trailing flags indicate
    # that both land and naval sites have been generated in this submission.
    eras = ("ANCIENT", "CLASSICAL", "MEDIEVAL", "RENAISSANCE", "INDUSTRIAL")
    names = {save.type_id("ERA_" + era): era for era in eras}
    row = struct.Struct("<5iIiI")
    candidates = []
    for hit in re.finditer(rb"\x02\0\0\0....\x02\0\0\0", core, re.S):
        start = hit.start() + 8
        count, = struct.unpack_from("<I", core, start - 4)
        if not 0 < count <= len(board["plots"]):
            continue
        if not core.startswith(b"\x01\x01", start + count * row.size):
            continue
        sites = {}
        for i in range(count):
            v, kind, x, y, a, era, b, other = row.unpack_from(core, start + i * row.size)
            if (v != 2 or not 1 <= kind <= 4 or not 0 <= a < 64 or era not in names
                    or not 0 <= x < board["width"] or not 0 <= y < board["height"]
                    or (x, y) in sites):
                break
            if b == -1 and other == 0xFFFFFFFF:
                opponent = None
            elif 0 <= b < 64 and other in names:
                opponent = (b, names[other])
            else:
                break
            sites[x, y] = (kind, a, names[era], opponent)
        if len(sites) == count:
            candidates.append(sites)
    save.require(len(candidates) == 1, f"found {len(candidates)} archaeological vectors")
    return candidates[0]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("reader", "pair", "moments", "finish"):
        parser.add_argument("--" + key, type=Path, required=True)
    args = parser.parse_args()
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(args.reader.resolve() / "tools/gotm"))
    import save

    core, _ = save.game_core(args.finish)
    board = json.loads(args.pair.read_text())["end"]
    sites = records(core, save, board)
    land = {p for p, site in sites.items() if site[0] != 4}
    sea = sites.keys() - land
    print(f"{len(land)} land sites and {len(sea)} shipwrecks")
    for p in board["plots"]:
        if p.get("r") in ("RESOURCE_ANTIQUITY_SITE", "RESOURCE_SHIPWRECK"):
            pool = land if p["r"] == "RESOURCE_ANTIQUITY_SITE" else sea
            pool.remove((p["x"], p["y"]))
    moments = json.loads(args.moments.read_text())
    for m in moments:
        if m["kind"].startswith("MOMENT_ARTIFACT_EXTRACTED"):
            xy = m["x"], m["y"]
            (sea if sites[xy][0] == 4 else land).remove(xy)
            print("extracted", m["turn"], m["seat"], xy, sites[xy])
    for xy in sorted(land | sea):
        history = [(m["turn"], m["seat"], m["kind"]) for m in moments
                   if (m["x"], m["y"]) == xy]
        print("absent without extraction", xy, sites[xy], history)


if __name__ == "__main__":
    main()
