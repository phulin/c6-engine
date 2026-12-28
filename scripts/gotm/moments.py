"""Read the XP2 historic moments ledger in serial order, including zero-score events."""

import argparse
import json
from pathlib import Path
import re
import struct
import sys


def timeline(core, save, data):
    """data is the installed DLC/expansion2/data directory. Coordinates can be absent."""
    names = {}
    for file in data.glob("*moments.xml"):
        xml = file.read_text(encoding="utf-8-sig")
        for key in re.findall(r'Type="(MOMENT_[A-Z0-9_]+)" Kind="KIND_MOMENT"', xml):
            names[save.type_id(key)] = key
    save.require(bool(names), "missing XP2 moment definitions")
    # Version 2 history, vector count, version 8 moment. The first serial
    # is zero. Validate the complete vector, including the trailing next ID.
    header = struct.Struct("<iIiiiiiBIi")
    matches = []
    for hit in re.finditer(rb"\x02\x00\x00\x00....\x08\x00\x00\x00", core, re.S):
        cursor = hit.start() + 8
        count, = struct.unpack_from("<I", core, cursor - 4)
        if not 0 < count <= (len(core) - cursor) // (header.size + 16):
            continue
        rows = []
        for i in range(count):
            if cursor + header.size > len(core):
                break
            version, key, turn, x, y, seat, serial, _, era, n = header.unpack_from(core, cursor)
            if (version != 8 or serial != i or not 0 <= n <= 256 or
                    turn < 0 or (rows and rows[-1]["turn"] > turn)):
                break
            cursor += header.size
            if cursor + 8*n > len(core):
                break
            extra = [struct.unpack_from("<Ii", core, cursor + j*8) for j in range(n)]
            cursor += 8*n
            for _ in range(3):
                if cursor + 4 > len(core):
                    break
                size, = struct.unpack_from("<I", core, cursor)
                cursor += 4 + size
            if cursor + 4 > len(core):
                break
            score, = struct.unpack_from("<i", core, cursor)
            cursor += 4
            rows.append(dict(serial=i, turn=turn, seat=seat, kind=names.get(key, key),
                             x=x, y=y, era=era, extra=extra, score=score))
        if len(rows) == count and core[cursor:cursor+4] == struct.pack("<I", count):
            matches.append(rows)
    save.require(len(matches) == 1, f"expected one moment timeline, found {len(matches)}")
    return matches[0]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reader", type=Path, required=True)
    parser.add_argument("--finish", type=Path, required=True)
    parser.add_argument("--data", type=Path, required=True, help="DLC/expansion2/data")
    args = parser.parse_args()
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(args.reader.resolve() / "tools/gotm"))
    import save

    core, _ = save.game_core(args.finish)
    json.dump(timeline(core, save, args.data), sys.stdout, separators=(",", ":"))
    print()


if __name__ == "__main__":
    main()
