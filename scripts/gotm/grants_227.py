"""Keep the 227 submission's Great People and building counter order for Rust."""

import json
from pathlib import Path
import sys

from great_people import timeline


def main(reader, finish):
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(reader.resolve() / "tools/gotm"))
    import save

    pair = json.load(sys.stdin)
    save.require(pair["seat"]["leader"] == "LEADER_AMBIORIX", "expected Gaul")
    core, _ = save.game_core(finish)
    pair["awards"] = [row for row in timeline(core, save) if row[1] == 0]
    # The archive reader emits the original keyed counter order. Rust's Value
    # sorts object fields, so preserve it explicitly before deserializing.
    for city in pair["cities"]:
        city["building_keys"] = list(city["built"].get("BuildingsBuiltByType", {}))
    json.dump(pair, sys.stdout, separators=(",", ":"))
    print()


if __name__ == "__main__":
    main(*map(Path, sys.argv[1:]))
