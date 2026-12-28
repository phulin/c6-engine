"""Extract the major players' research occurrences and personal eras from 771432."""

import json
from pathlib import Path
import re
import struct
import sys


def research(save, core, assets):
    # XP2 records the type twice, then turn, subject, data version and
    # typed payload. Other occurrence payloads have variable lengths.
    start, end = 18591736, 18635232
    save.require(struct.unpack_from("<ii", core, start - 8) == (3, 1675), "gossip ledger")
    names = {}
    for directory in (assets / "Base/assets/gameplay/data", assets / "DLC/expansion2/data"):
        for row in ("technologies", "civics", "eras"):
            for path in directory.glob(f"*{row}.xml"):
                for key in re.findall(r'\b(?:TECH|CIVIC|ERA)_[A-Z0-9_]+\b', path.read_text()):
                    names[save.type_id(key)] = key

    records = []
    for kind, prefix, count in (("RESEARCH_TECH", "TECH_", 205),
                                ("CULTUREVATE_CIVIC", "CIVIC_", 145),
                                ("ERA_CHANGED", "ERA_", 57)):
        marker = struct.pack("<I", save.type_id("GOSSIP_" + kind)) * 2
        hits = list(re.compile(re.escape(marker)).finditer(core, start, end))
        save.require(len(hits) == count, kind)
        for hit in hits:
            turn, seat, version, value = struct.unpack_from("<iiiI", core, hit.end())
            save.require(version == 6 and 1 <= turn <= 147 and 0 <= seat <= 63
                         and names[value].startswith(prefix), "occurrence payload")
            if seat < 8:
                new = None
                if prefix == "ERA_":
                    new = names[struct.unpack_from("<I", core, hit.end() + 16)[0]]
                    save.require(new.startswith(prefix), "new era")
                records.append((hit.start(), turn, seat, names[value], new))
    rows = [row[1:] for row in sorted(records)]
    save.require(len(rows) == 378 and all(a[0] <= b[0] for a, b in zip(rows, rows[1:])),
                 "ordered major occurrences")
    return rows


if __name__ == "__main__":
    reader, finish, assets = map(Path, sys.argv[1:])
    sys.path.insert(0, str(reader / "tools/gotm"))
    import save

    json.dump(research(save, save.game_core(finish)[0], assets), sys.stdout)
