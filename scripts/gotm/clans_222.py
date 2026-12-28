"""Extract the version 15 tribe and player statistics vectors in GOTM 222."""

import argparse
import json
from pathlib import Path
import re
import struct
import sys


def ledger(save, file, names):
    core, _ = save.game_core(file)
    # Tribe records carry both the barbarian seat and their chronological
    # index. Anchor each variable length record at the pair of 64-seat arrays.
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
                         bribes=bribes, targets=targets))
    if rows:
        save.require(len(rows) == count, "incomplete tribe list")
    return rows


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
    json.dump([ledger(save, file, names) for file in (args.start, args.finish)], sys.stdout)
    print()


if __name__ == "__main__":
    main()
