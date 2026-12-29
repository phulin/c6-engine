"""Check T243 inner Maya yields in the native submission records."""

import struct


def check_inner(core, save, citizens):
    for site, offset in zip([3199, 3534, 2779], citizens[:3], strict=True):
        save.require(struct.pack("<Ih", save.type_id("BUILDING_WAT"), site)
                     in core[offset:offset + 19000], "missing Maya Wat")
    for city, site, h in [(393221, 2769, 21734958), (131073, 3773, 21733653)]:
        version, _, x, y, target, kind = struct.unpack_from("<iiiiiI", core, h - 20)
        save.require((version, target, y * 84 + x, kind, core[h + 24]) ==
                     (15, city, site, save.type_id("DISTRICT_CAMPUS"), 1), "unexpected Campus")
    workers = struct.unpack_from("<37i", core, citizens[2] + 4)
    save.require([(n, v) for n, v in enumerate(workers) if v] == [
        (0, 1), (3, 3), (5, 3), (6, 3), (8, 1), (9, 1), (11, 1),
        (13, 1), (15, 1), (20, 1), (22, 1)], "unexpected workers in 2780")
    save.require(struct.unpack_from("<I", core, 18478526) == (1,) and
                 struct.unpack_from("<Ii", core, 18479070) == (save.type_id("YIELD_GOLD"), 768),
                 "unexpected foreign traffic through 2780")
    for offset, key, known in [(18839903, "TECH_SCIENTIFIC_THEORY", 1),
                               (18839943, "TECH_REPLACEABLE_PARTS", 1),
                               (18840008, "TECH_SYNTHETIC_MATERIALS", 0),
                               (18825796, "CIVIC_FEUDALISM", 1), (18825846, "CIVIC_MERCANTILISM", 1),
                               (18825961, "CIVIC_GLOBALIZATION", 0), (18825891, "CIVIC_CONSERVATION", 0),
                               (18839998, "TECH_COMPUTERS", 1), (18839873, "TECH_PRINTING", 1),
                               (18839938, "TECH_FLIGHT", 1), (18825976, "CIVIC_ENVIRONMENTALISM", 0)]:
        save.require(struct.unpack_from("<IB", core, offset) == (save.type_id(key), known), key)
    # Industrial Zone at 2187, including its saved regional range and Production.
    h = 18794937
    version, _, x, y, city, kind = struct.unpack_from("<iiiiiI", core, h - 20)
    save.require((version, city, y * 84 + x, kind, core[h + 24]) ==
                 (15, 589832, 2187, save.type_id("DISTRICT_INDUSTRIAL_ZONE"), 1), "unexpected IZ")
    production = save.type_id("YIELD_PRODUCTION")
    save.require(struct.unpack_from("<i", core, h + 185) == (3,) and
                 struct.unpack_from("<Ii", core, h + 209) == (production, 2), "regional bonuses")
    for offset, name in [(18615109, "FACTORY"), (18615655, "FOSSIL_FUEL_POWER_PLANT")]:
        save.require(struct.unpack_from("<Ih", core, offset) ==
                     (save.type_id("BUILDING_" + name), 2187), name)

    r = save.Reader(core, 18477741)
    _, regular, envoys = [[r.read("IIi") for _ in range(r.count())] for _ in range(3)]
    save.require((save.type_id("BUILDING_FACTORY"), production, 2) in regular, "Factory grant")
    for name, key, value in [("SHRINE", "FAITH", 3), ("TEMPLE", "FAITH", 2), ("WAT", "FAITH", 3),
                             ("AMPHITHEATER", "CULTURE", 1), ("MUSEUM_ART", "CULTURE", 2),
                             ("BROADCAST_CENTER", "CULTURE", 3)]:
        save.require((save.type_id("BUILDING_" + name), save.type_id("YIELD_" + key), value)
                     in envoys, name)
    save.require(r.read("i") == (0,), "unexpected yield table")
    venues = {}
    for _ in range(r.count(12)):
        key, = r.read("I")
        venues[key] = [r.read("iii")[2] for _ in range(r.count(10))]
    save.require(venues == {save.type_id("BUILDING_" + name): slots for name, slots in
                            [("TEMPLE", [-1]), ("AMPHITHEATER", [105, -1]),
                             ("MUSEUM_ART", [-1, -1, 116]), ("BROADCAST_CENTER", [-1])]},
                 "unexpected Great Works in 2780")
    r = save.Reader(core, 35340898)
    works = [(r.read("iIii"), r.string()) for _ in range(r.count())]
    for index, name, key, turn in [(105, "BEATRIX_POTTER", "BABYLON_BEATRIX_POTTER_1", 216),
                                   (116, "JANG_SEUNG_EOP", "EOP_2", 218)]:
        save.require(works[index] == ((6, save.type_id("GREATWORK_" + key), 6, turn),
                                     "LOC_GREAT_PERSON_INDIVIDUAL_" + name + "_NAME"), key)
        print("Maya 2780 Great Work", index, key, turn)
