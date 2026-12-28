"""Compare local-player military summaries in a prepared pair and its finish save."""

import argparse
from collections import Counter
import json
from pathlib import Path
import sys


def ownership_graphs(core, save):
    """Keep signed city events for every seat, including non-major recipients."""
    r = save.Reader(core, core.index(save.SUMMARY) + len(save.SUMMARY))
    save.require(r.read("I") == (3,), "unsupported graph format")
    graphs = {}
    for _ in range(r.count(256)):
        key = r.string().removeprefix("REPLAYDATASET_")
        r.string()
        r.read("iBi")
        n = r.count()
        if key not in ("TOTALCITIESCAPTURED", "TOTALCITIESLOST", "TOTALCITIESDESTROYED",
                       "TOTALDISTRICTSBUILT"):
            r.read(f"{12 * n}s")
            continue
        events = []
        for _ in range(n):
            pid, turn, raw = r.read("iii")
            save.require(raw % 256 == 0, "fractional city event")
            events.append(dict(turn=turn, seat=pid, count=raw // 256))
        graphs[key] = sorted(events, key=lambda e: (e["turn"], e["seat"]))
    save.require(r.read("40s")[0] == bytes(8) + save.SUMMARY * 2, "graph boundary")

    return graphs


def ownership(core, save, pair):
    graphs = ownership_graphs(core, save)
    # The graphs contain no plot IDs. Show all same-seat intervals ending
    # on each positive loss turn. A liberation is a negative loss and may
    # have no corresponding major-player city object.
    sites = {}
    ends = {}
    for c in pair.get("city_entities", []):
        pop = {int(t): n for t, n in c.get("Population", {}).items()}
        if not pop:
            continue
        first, last = min(pop), max(pop)
        sites.setdefault(c["plot"], []).append(dict(
            seat=c["owner"], uid=c["uid"], first=first, last=last,
            first_pop=pop[first], last_pop=pop[last],
        ))
        ends.setdefault((c["owner"], last), []).append(c["plot"])
    if sites:
        for e in graphs["TOTALCITIESLOST"]:
            if e["count"] > 0:
                e["ending_plots"] = sorted(ends.get((e["seat"], e["turn"]), []))
        graphs["shared_sites"] = {
            plot: dict(intervals=sorted(rows, key=lambda x: x["first"]),
                       final_owner=pair["end"]["plots"][plot].get("saved_owner"))
            for plot, rows in sites.items() if len(rows) > 1
        }
    return graphs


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
        "ownership": ownership(core, save, pair),
        "units_by_type": {
            k: hist["totals"].get(k, {})
            for k in ("UnitsTrainedByType", "UnitsKilledByType", "UnitsLostByType")
        },
        "conquests_without_matching_center_count": conquests - centers,
        "centers_without_matching_conquest_count": centers - conquests,
    }, indent=2))


if __name__ == "__main__":
    main()
