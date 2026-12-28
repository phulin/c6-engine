"""Audit consecutive seat changes in the 776661 to 777255 pair."""

from collections import Counter
import json
from pathlib import Path
import sys


YIELDS = ("Food", "Production", "Science", "Culture", "Faith", "Gold")
REMOVED = {"BUILDING_" + k for k in ("PALACE", "WALLS", "CASTLE", "STAR_FORT", "GOV_TALL")}
CENTER = {"BUILDING_MONUMENT", "BUILDING_GRANARY", "BUILDING_WATER_MILL"}


def audit(pair):
    cities = [c for c in pair["city_entities"] if c.get("Population")]
    matched = {}
    totals = Counter()
    for new in cities:
        if new["owner"] != 0:
            continue
        first = min(map(int, new["Population"]))
        t, u = str(first - 1), str(first)
        prior = [
            c for c in cities if c["owner"] != 0 and c["plot"] == new["plot"]
            and max(map(int, c["Population"])) == first - 1
        ]
        if not prior:
            continue
        old, = prior
        plot = old["plot"]
        assert t in pair["conquests"] and plot not in matched
        assert old["Population"][t] * 3 // 4 == new["Population"][u]
        assert old["WondersConstructed"][t] == new["WondersConstructed"][u]
        built = Counter(old["BuildingsBuiltByType"])
        assert built.total() == old["BuildingsConstructed"][t]
        removed = sum(built[k] for k in REMOVED)
        retained = built.total() - removed
        added = sum(new.get("BuildingsBuiltByType", {}).values())
        assert retained + added == new["BuildingsConstructed"]["211"]
        first_delta = new["BuildingsConstructed"][u] - retained
        assert first_delta == int(plot == 1680)
        exposed = sorted(CENTER.intersection(built))
        totals.update(old=built.total(), removed=removed, retained=retained,
                      new=added, exposed=len(exposed))
        matched[plot] = dict(
            turn=int(t), retained=retained, first_delta=first_delta, exposed=exposed,
            yields={k: [old[k][t], new[k][u]] for k in YIELDS},
        )
    assert len(matched) == 20
    return dict(totals=totals, captures=sorted(matched.items(), key=lambda row: row[1]["turn"]))


if __name__ == "__main__":
    print(json.dumps(audit(json.loads(Path(sys.argv[1]).read_text())), indent=2))
