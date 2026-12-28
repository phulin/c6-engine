"""Compare local-player military summaries in a prepared pair and its finish save."""

import argparse
from collections import Counter
import json
from pathlib import Path
import sys


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reader", type=Path, required=True)
    parser.add_argument("--archive", type=Path, required=True)
    parser.add_argument("--finish", type=Path, required=True)
    parser.add_argument("--pair", type=Path, required=True)
    args = parser.parse_args()
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(args.reader.resolve() / "tools/gotm"))
    sys.path.insert(0, str(args.archive.resolve() / "tools/gotm_archive"))
    import save
    from series import crosscheck, history

    pair = json.loads(args.pair.read_text())
    core, seat = save.game_core(args.finish)
    hist = history(core, save)
    stats = hist["stats"]
    conquests = Counter(stats.get("CitiesConquered", {}))
    if (
        any(pair["seat"][k] != v for k, v in seat.items())
        or pair["totals"] != hist["totals"]
        or pair["conquests"] != {str(t): n for t, n in conquests.items()}
        or pair["turns"][-1]["turn"] != max(stats["Score"])
    ):
        parser.error("pair and finish summaries differ")

    checks = crosscheck(hist)
    rows = {}
    for key in ("Combats", "CitiesConquered", "UnitsKilled", "UnitsLost"):
        rows[key] = {
            "counts_by_turn": stats.get(key, {}),
            "total": sum(stats.get(key, {}).values()),
            "graph_comparison": checks.get(key),
        }

    centers = Counter(c["appeared"] for c in pair["cities"] if c["founded"] is None)
    print(json.dumps({
        "observations": rows,
        "units_by_type": {
            k: hist["totals"].get(k, {})
            for k in ("UnitsTrainedByType", "UnitsKilledByType", "UnitsLostByType")
        },
        "conquests_without_matching_center_count": conquests - centers,
        "centers_without_matching_conquest_count": centers - conquests,
    }, indent=2))


if __name__ == "__main__":
    main()
