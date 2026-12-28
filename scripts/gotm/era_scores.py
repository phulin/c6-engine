"""Extract cumulative XP2 Era Score by source at the last three boundaries."""

import argparse
import json
from pathlib import Path
import re
import struct
import sys


# XP2 Eras::ChangeEraScore diagnostic order. These are points, not event counts.
SOURCES = (
    "historic_moment", "eureka", "inspiration", "conversion", "specialty_district",
    "corps_killed", "army_killed", "non_barbarian_kill", "trade_route", "map_discovery",
    "naval_kill", "science_building", "culture_building", "aerodrome_building",
    "industrial_building", "spy_mission", "artifact", "great_person", "current_tech",
    "current_civic", "robot_kill", "promotion",
)


def scores(core, save):
    """Read all player slots. Reject incomplete, ambiguous or unsupported layouts."""
    row = struct.Struct("<ii22i22i")
    slots = 64
    stride = 4 + slots * row.size
    header = struct.pack("<iii", slots, 30, len(SOURCES))
    spans = ("current", "previous", "previous_previous")
    candidates = []
    for hit in re.finditer(re.escape(header), core):
        start = hit.start()
        if start + len(spans) * stride > len(core):
            continue
        tables = {}
        for i, span in enumerate(spans):
            offset = start + i * stride
            if not core.startswith(header, offset):
                break
            players = []
            for slot in range(slots):
                version, n, *values = row.unpack_from(core, offset + 4 + slot * row.size)
                if version != 30 or n != len(SOURCES) or min(values[:n]) < 0:
                    break
                # The trailing modifier rates use a different field order.
                players.append(dict(zip(SOURCES, values[:n], strict=True)))
            if len(players) != slots:
                break
            tables[span] = players
        if len(tables) == len(spans):
            candidates.append(tables)
    save.require(len(candidates) == 1, f"expected one XP2 score history, found {len(candidates)}")
    return candidates[0]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reader", type=Path, required=True)
    parser.add_argument("--finish", type=Path, required=True)
    args = parser.parse_args()
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(args.reader.resolve() / "tools/gotm"))
    import save

    core, _ = save.game_core(args.finish)
    json.dump(scores(core, save), sys.stdout, separators=(",", ":"))
    print()


if __name__ == "__main__":
    main()
