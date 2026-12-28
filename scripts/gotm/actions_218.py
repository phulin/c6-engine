"""Read Indonesia's saved policy and combat occurrences, independent of report delivery."""

from collections import Counter
import json
from pathlib import Path
import re
import struct
import sys


def actions(save, core, assets, pair):
    start, end = 18591736, 18635232
    save.require(struct.unpack_from("<ii", core, start - 8) == (3, 1675), "gossip ledger")
    names = {}
    directories = [assets / "Base/assets/gameplay/data"]
    directories.extend(assets / "DLC" / pack / "data" for pack in
                       ("expansion1", "expansion2", "indonesia_khmer", "kublaikhan_vietnam", "babylon"))
    pattern = r'\b(?:POLICY|GOVERNMENT|DISTRICT|UNIT|BUILDING|IMPROVEMENT)_[A-Z0-9_]+\b'
    for directory in directories:
        for path in directory.glob("*.xml"):
            for key in set(re.findall(pattern, path.read_text(errors="ignore"))):
                names[save.type_id(key)] = key
    cities = {(c["owner"], c["id"]): c["plot"] for c in pair["city_entities"]}
    records = []
    counts = {"CHANGE_GOVERNMENT": 3, "POLICY_ENACTED": 17, "PILLAGE": 53,
              "CONQUER_CITY": 37, "CITY_LIBERATED": 3, "CITY_RAZED": 2, "TRADE_DEAL": 67}
    for kind, count in counts.items():
        marker = struct.pack("<I", save.type_id("GOSSIP_" + kind)) * 2
        for hit in re.compile(re.escape(marker)).finditer(core, start, end):
            turn, owner, version, value = struct.unpack_from("<iiiI", core, hit.end())
            if owner != 0:
                continue
            save.require(version == 6 and 1 <= turn <= 147, "occurrence header")
            row = dict(turn=turn, kind=kind)
            if kind == "PILLAGE":
                targets = struct.unpack_from("<III", core, hit.end() + 16)
                target, = [names[k] for k in targets if k != 0xffffffff]
                row.update(unit=names[value], target=target)
            elif kind in ("CHANGE_GOVERNMENT", "POLICY_ENACTED"):
                row.update(name=names[value])
            else:
                row.update(other=value)
                if kind in ("CONQUER_CITY", "CITY_LIBERATED"):
                    city, = struct.unpack_from("<I", core, hit.end() + 16)
                    seat = 0 if kind == "CONQUER_CITY" else value
                    row.update(city=city, plot=cities.get((seat, city)))
            records.append((hit.start(), row))
        save.require(sum(r["kind"] == kind for _, r in records) == count, kind)
    rows = [r for _, r in sorted(records)]
    save.require(all(a["turn"] <= b["turn"] for a, b in zip(rows, rows[1:])), "chronology")
    captures = [r for r in rows if r["kind"] == "CONQUER_CITY"]
    save.require(Counter(str(r["turn"]) for r in captures) == pair["conquests"], "conquest totals")
    save.require(len(set(r["city"] for r in captures)) == 37, "capture IDs")
    return rows


if __name__ == "__main__":
    reader, finish, assets, pair = map(Path, sys.argv[1:])
    sys.path.insert(0, str(reader / "tools/gotm"))
    import save

    json.dump(actions(save, save.game_core(finish)[0], assets, json.loads(pair.read_text())), sys.stdout)
