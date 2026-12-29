"""Join the American district placement sequence to city histories."""

import struct


def opening_sites(save, core, pair):
    # District::Instance v15. The serial orders placements (including
    # unfinished sites). Join its saved cost to the first city count step.
    rows = []
    for city in pair["cities"][:5]:
        entity, = (e for e in pair["city_entities"] if e["uid"] == city["uid"])
        counts = entity["DistrictsConstructed"]
        center = dict(plot=city["plot"], type="DISTRICT_CITY_CENTER")
        for n, district in enumerate([center] + city["districts"], 1):
            turn = min(int(t) for t, count in counts.items() if count >= n)
            if turn > 84:
                break
            y, x = divmod(district["plot"], pair["start"]["width"])
            key = struct.pack("<4I", x, y, city["id"], save.type_id(district["type"]))
            save.require(core.count(key) == 1, "ambiguous district site")
            start = core.index(key) - 8
            version, uid = save.Reader(core, start).read("II")
            cost, complete = save.Reader(core, start + 40).read("ii")
            save.require(version == 15 and complete == 1 and (cost > 0) == (n > 1),
                         "unexpected opening district")
            rows.append((uid >> 16, turn, district["plot"], cost))
    rows.sort()
    save.require([row[0] for row in rows] == list(range(1, 16)) and
                 [row[1] for row in rows] == sorted(row[1] for row in rows),
                 "district serials disagree with opening counts")
    pair["opening_sites"] = [row[1:] for row in rows]
