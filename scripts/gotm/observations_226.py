"""Inspect city names, pantheon and surviving route records in 785829."""

import argparse
from pathlib import Path
import re
import struct
import sys


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reader", type=Path, required=True)
    parser.add_argument("--finish", type=Path, required=True)
    args = parser.parse_args()
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(args.reader / "tools/gotm"))
    import save

    core, seat = save.game_core(args.finish)
    save.require(seat["leader"] == "LEADER_MANSA_MUSA", "expected Mali")
    cities = {city["id"]: city["plot"] for city in save.history(core)["cities"]}
    # Offsets are specific to this submission. Join the component IDs
    # to the history instead of inferring city sites from file order.
    plots = []
    for start in (3789591, 3813612, 3837494, 3861101):
        city, = struct.unpack_from("<I", core, start - 1401)
        other, = struct.unpack_from("<I", core, start - 1373)
        length, = struct.unpack_from("<I", core, start - 4)
        save.require(city == other and city in cities, "unexpected city record")
        name = core[start:start + length].decode()
        save.require(name.startswith("LOC_CITY_NAME_"), "unexpected city key")
        print(city, cities[city], name)
        plots.append(cities[city])

    version, _, belief = struct.unpack_from("<iqI", core, 4265441)
    key = "BELIEF_RELIGIOUS_SETTLEMENTS"
    save.require(version == 20 and belief == save.type_id(key), "unexpected religion block")
    print(key)

    # A v3 trade edge stores two six-yield vectors, then the active flag,
    # counters and itinerary. A reused edge only retains its last route.
    marker = struct.pack("<II", 6, save.type_id("YIELD_FOOD"))
    routes = []
    for match in re.finditer(re.escape(marker), core):
        i = match.start()
        if core[i + 52:i + 60] != marker:
            continue
        version, _, route_version, route, turn = struct.unpack_from("<iiiii", core, i - 52)
        if (version, route_version) != (3, 4) or route < 0:
            continue
        active, starts, finishes, n = struct.unpack_from("<Biii", core, i + 104)
        if starts == 0 or n < 2:
            continue
        path = struct.unpack_from(f"<{n}i", core, i + 117)
        if path[0] in plots:
            routes.append((turn, route, path[0], path[-1], n, starts, finishes, active))
    save.require(routes, "no trade records")
    print("last_turn route from to plots starts finishes active")
    for row in sorted(routes):
        print(*row)


if __name__ == "__main__":
    main()
