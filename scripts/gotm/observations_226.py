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
    history = save.history(core)
    cities = {city["id"]: city["plot"] for city in history["cities"]}
    techs = [history["stats"]["TechsAcquired"][t] for t in range(92, 109)]
    save.require(techs == [16, 16, 17, 18, 18, 18, 18, 18, 19, 19, 19, 19, 20, 21, 21, 21, 21],
                 "unexpected technology progression")
    save.require(all(history["stats"]["CivicsAcquired"][t] * 100 // 61 <= n * 100 // 77
                     for t, n in enumerate(techs, 92)), "civics lead project price")
    print("T92–108 technologies", *techs)
    # Offsets are specific to this submission. Join the component IDs
    # to the history instead of inferring city sites from file order.
    plots = []
    for start in (3789591, 3813612, 3837494, 3861101, 3884927, 3908647, 4027881):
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

    from great_people import timeline
    people = timeline(core, save)
    save.require(people[:5] == [
        (25, 4, "zoroaster", 60), (33, 1, "confucius", 60), (41, 6, "laozi", 60),
        (46, 2, "simon_peter", 60), (47, 7, "john_the_baptist", 60),
    ], "unexpected Prophet awards")
    for row in people[:5]:
        print(*row)
    awards = [(turn, key, cost) for turn, owner, key, cost in people
              if owner == 0 and turn <= 114]
    save.require(awards == [
        (73, "colaeus", 60), (79, "zhang_qian", 60),
        (82, "marcus_licinius_crassus", 60), (93, "ibn_fadlan", 155),
        (100, "marco_polo", 120), (107, "piero_de_bardi", 120),
        (114, "irene_of_athens", 120),
    ], "unexpected early Mali timeline")
    for row in awards:
        print(*row)

    # These foreign records have a different layout from Mali's.
    def foreign_city(start, expected, districts):
        city, x, y = struct.unpack_from("<iii", core, start - 1123)
        length, = struct.unpack_from("<I", core, start - 4)
        name = core[start:start + length].decode()
        save.require((city, x, y, name) == expected, "unexpected foreign city")
        print(city, y * 84 + x, name)
        for offset, plot, key, completed in districts:
            version, _, x, y, owner, code = struct.unpack_from("<iiiiiI", core, offset - 4)
            save.require((version, owner, y * 84 + x, code, core[offset + 40]) ==
                         (15, city, plot, save.type_id(key), completed),
                         "unexpected foreign district")
            print(plot, key, "complete" if completed else "unfinished")

    foreign_city(23635121, (65536, 28, 26, "LOC_CITY_NAME_VATICAN_CITY"), (
        (23665604, 2212, "DISTRICT_CITY_CENTER", True),
        (23666039, 2296, "DISTRICT_HOLY_SITE", True),
        (23666474, 2297, "DISTRICT_NEIGHBORHOOD", False),
    ))
    foreign_city(25735411, (65536, 44, 34, "LOC_CITY_NAME_CAHOKIA"), (
        (25765870, 2900, "DISTRICT_CITY_CENTER", True),
        (25766305, 2984, "DISTRICT_COMMERCIAL_HUB", True),
    ))

    foreign_city(11720075, (196610, 47, 42, "LOC_CITY_NAME_MEMPHIS"), (
        (11946850, 3575, "DISTRICT_CITY_CENTER", True),
        (11949895, 3577, "DISTRICT_CAMPUS", True),
    ))
    foreign_city(11743148, (262147, 43, 45, "LOC_CITY_NAME_SWENETT"), (
        (11948155, 3823, "DISTRICT_CITY_CENTER", True),
        (11951635, 3992, "DISTRICT_CAMPUS", True),
    ))

    # A v3 trade edge stores two six-yield vectors, then the active flag,
    # counters and itinerary. A reused edge only retains its last route.
    marker = struct.pack("<II", 6, save.type_id("YIELD_FOOD"))
    routes = []
    vatican = []
    cahokia = []
    later = []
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
        if (path[0], path[-1]) in ((3059, 3649), (3476, 2900)):
            later.append((turn, route, starts, finishes, active, path))
        if path[0] == 2888 and path[-1] == 2212:
            vatican.append((route, turn, starts, finishes, active, path))
        if path[0] == 2888 and path[-1] == 2900:
            cahokia.append((route, turn, starts, finishes, active, path))
        if path[0] == 2888 and path[-1] in (3575, 3823):
            print("Tawdenni to Egypt", *path)
        if path[0] in plots:
            routes.append((turn, route, path[0], path[-1], n, starts, finishes, active))
    path = (2888, 2887, 2886, 2885, 2884, 2799, 2716, 2632, 2549, 2465, 2381, 2296, 2212)
    save.require(vatican == [(23, 80, 1, 1, 0, path)], "unexpected Vatican City edge")
    print("Tawdenni to Vatican City", *path)
    path = (2888, 2889, 2890, 2974, 2975, 2976, 2977, 2978, 2979, 2980, 2981, 2982, 2899, 2900)
    save.require(cahokia == [(84, 149, 3, 3, 0, path)], "unexpected Cahokia edge")
    print("Tawdenni to Cahokia", *path)
    save.require(sorted(later) == [
        (99, 38, 2, 2, 0, (3059, 3143, 3144, 3229, 3230, 3314, 3399, 3482, 3566, 3649)),
        (103, 41, 1, 1, 0, (3476, 3477, 3478, 3395, 3396, 3312, 3229, 3230,
                             3231, 3147, 3064, 2980, 2981, 2982, 2899, 2900)),
    ], "unexpected routes from Niani or Tadmekka")
    for row in sorted(later):
        print(*row)
    print("last_turn route from to plots starts finishes active")
    for row in sorted(routes):
        print(*row)


if __name__ == "__main__":
    main()
