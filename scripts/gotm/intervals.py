"""Join CIVVIS archive observations to the entities and the final map."""

from collections import Counter

import archive
import replay
import save
from save import require


def city_entities(core):
    # series.history exposes local stats keyed by packed city ID, but drops
    # summary UIDs and foreign owners. Retain those cross-references too.
    marker = bytes(8) + save.SUMMARY * 2
    require(core.count(marker) == 1, "ambiguous summary boundary")
    reader = save.Reader(core, core.index(marker) + len(marker))
    version, n = reader.read("II")
    require(version == 0 and n < 4096, "unsupported object table")
    for _ in range(reader.count(4096)):
        for _ in range(3):
            reader.string()
        reader.read("I")
    require(reader.count() == n, "object count mismatch")
    entities = []
    for _ in range(n):
        uid, owner = reader.read("ii")
        kind = reader.string()
        reader.string()
        pid, _, slot, generation, plot, _, _ = reader.read("hhHHiii")
        if kind == "City":
            require(owner == pid, "city seat mismatch")
            entities.append(dict(uid=uid, owner=owner, id=generation << 16 | slot, plot=plot))
    by_uid = {e["uid"]: e for e in entities}
    require(len(by_uid) == len(entities), "duplicate city uid")
    for _ in range(reader.count()):
        key = reader.string()
        uid, _, _, value, _ = reader.read("iiBii")
        item = reader.string()
        if uid in by_uid and key == "BuildingsBuiltByType":
            by_uid[uid].setdefault(key, {})[item] = value
    for _ in range(reader.count()):
        key = reader.string()
        uid, _ = reader.read("ii")
        n = reader.count(10000)
        if uid not in by_uid or key not in (
            "Food", "Gold", "Production", "Culture", "Science", "Faith", "Tourism",
            "Population", "BuildingsConstructed", "WondersConstructed", "DistrictsConstructed",
        ):
            reader.read(f"{8 * n}s")
            continue
        points = dict(reader.read("ii") for _ in range(n))
        require(len(points) == n and key not in by_uid[uid], "duplicate city observation")
        by_uid[uid][key] = points
    require(reader.read("16s")[0] == save.SUMMARY, "invalid summary boundary")
    return entities


def prepare(start, end):
    archive.matching(start, end)
    archive.replay = replay  # archive.setup normally also initializes the native probe.
    _, hist, board = end
    stats = hist["stats"]
    last = max(stats["Score"])
    require(dict(hist["graphs"]["SCOREPERTURN"]) == stats["Score"], "score mismatch")
    final = archive.snapshot(end)
    current = {(c["id"], c["plot"]): c for c in final["state"]["cities"]}
    local = [e for e in hist["entities"] if e["owner"] == 0]
    cities = []
    for entity, c in zip(local, hist["cities"], strict=True):
        key = c["id"], c["plot"]
        require(key == (entity["id"], entity["plot"]), "city identity mismatch")
        require(0 <= c["plot"] < len(board["plots"]), "invalid city plot")
        pop = c["population"]
        require(pop == entity.get("Population", {}), "population join mismatch")
        t = c["founded"]
        if pop:
            require(max(pop) - min(pop) + 1 == len(pop), "gap in observed population")
            require(t in (None, min(pop) - 1), "founding timeline mismatch")
            t = min(pop) - 1
        site = current.pop(key, {})
        require(bool(site) == (last in pop), "city-center join mismatch")
        plot = board["plots"][c["plot"]]
        cities.append(dict(
            c, uid=entity["uid"], appeared=t, last_observed=max(pop, default=None),
            x=plot["x"], y=plot["y"], pop=pop.get(last),
            capital=site.get("capital"), districts=site.get("districts", []),
            wonders=site.get("wonders", []),
            buildings=sorted(c["built"].get("BuildingsBuiltByType", {})),
        ))
    require(not current, "unmatched city centers")
    require(
        Counter(c["founded"] for c in cities if c["founded"])
        == Counter(stats.get("CitiesFounded", {})), "founding counts disagree",
    )
    by_id = {c["id"]: c for c in cities}
    require(len(by_id) == len(cities), "duplicate city id")
    turns = archive.observations(hist)
    for row in turns:
        t = row["turn"]
        # observations sorts the roster but emits populations in object order.
        row["population"] = [by_id[i]["population"][t] for i in row["roster"]]
        for key in ("BuildingsConstructed", "WondersConstructed"):
            row[key] = sum(e[key][t] for e in local if t in e.get("Population", {}))
        row["stats"] = {k: s[t] for k, s in stats.items() if t in s}
    return dict(
        seat=final["state"]["seat"],
        start=dict(start[2], turn=min(start[1]["stats"]["Score"])),
        end=final["board"], turns=turns, items=final["labels"],
        religion_turn=next((t for t, _ in hist["graphs"]["TOTALRELIGIONSFOUNDED"]), None),
        cities=sorted(cities, key=lambda c: c["appeared"] or last + 1),
        city_entities=hist["entities"], graphs=hist["graphs"],
    )
