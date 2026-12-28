"""Validate Gaul's early domestic route, eruption and founding records."""

import json
from pathlib import Path
import re
import struct
import sys

from fertility import read
from moments import timeline


def main(reader, finish, data):
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(reader.resolve() / "tools/gotm"))
    import save

    pair = json.load(sys.stdin)
    core, seat = save.game_core(finish)
    save.require(seat["leader"] == "LEADER_AMBIORIX", "expected Gaul")
    board = pair["end"]
    extra = read(save, core, board["plots"])
    ring = [3085, 3169, 3252, 3253]
    gains = [extra[p] for p in ring]
    # HistoricalEvent v4 records totals rather than individual yield rolls.
    eruptions = []
    for severity in ("GENTLE", "CATASTROPHIC", "MEGACOLOSSAL"):
        code = save.type_id("RANDOM_EVENT_VOLCANO_" + severity)
        marker = struct.pack("<II", 4, code)
        for m in re.finditer(re.escape(marker), core):
            event = struct.unpack_from("<12i", core, m.end())
            if event[3:5] == (3168, 3168):
                eruptions.append((event[6], severity, *event[8:]))
    save.require(sorted(eruptions) == [(29, "GENTLE", 0, 0, 0, 2),
                                       (186, "MEGACOLOSSAL", 2, 3, 0, 6),
                                       (218, "MEGACOLOSSAL", 4, 1, 0, 6)], "unexpected eruptions")
    save.require(sum(map(sum, gains)) == sum(e[-1] for e in eruptions), "fertility total")
    pair["volcano_3168"] = gains
    # Check the v3 edge and embedded v4 route. Its path may have been
    # refreshed by an idle Trader after its one completed trip.
    marker = struct.pack("<II", 6, save.type_id("YIELD_FOOD"))
    paths = []
    for m in re.finditer(re.escape(marker), core):
        i = m.start()
        if core[i+52:i+60] != marker:
            continue
        version, _, route_version, route, turn = struct.unpack_from("<5i", core, i-52)
        if (version, route_version, route, turn) == (3, 4, 19, 68):
            active, starts, finishes, count = struct.unpack_from("<Biii", core, i+104)
            save.require((active, starts, finishes, count) == (0, 1, 1, 6), "route 19")
            paths.append(struct.unpack_from("<6i", core, i+117))
    save.require(paths == [(3338, 3339, 3340, 3425, 3426, 3427)], "route 19 path")
    moments = timeline(core, save, data)
    pair["gaul_moments"] = [row for row in moments if row["seat"] == 0]
    # Check the founded religion containing Divine Inspiration against
    # the independent founding moment for the same player and turn.
    belief = struct.pack("<II", save.type_id("BELIEF_DIVINE_INSPIRATION"),
                         save.type_id("BELIEF_GURDWARA"))
    record, = re.finditer(re.escape(belief), core)
    version, _, founder, turn, x, y, _, count = struct.unpack_from("<8i", core, record.start()-32)
    save.require((version, founder, turn, x, y, count) == (7, 7, 131, 3, 32, 2),
                 "unexpected Divine Inspiration religion")
    save.require(any(m["kind"] == "MOMENT_RELIGION_FOUNDED" and
                     (m["seat"], m["turn"]) == (founder, turn) for m in moments),
                 "missing Divine Inspiration founding moment")
    json.dump(pair, sys.stdout, separators=(",", ":"))
    print()


if __name__ == "__main__":
    main(*map(Path, sys.argv[1:]))
