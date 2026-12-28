"""Read Gaul's T221 upkeep, resource counters and independent climate records."""


def attach_fuel(core, save, pair):
    def fields(pos, fmt):
        return save.Reader(core, pos).read(fmt)

    units = pair["fuel_units"] = []
    for pos, name in [(3944393, "ironclad"), (4048515, "tank"),
                      (4101168, "modern_armor"), (4106861, "tank")]:
        version, uid, key = fields(pos - 8, "iiI")
        x, y, _, owner, original = fields(pos + 20, "5i")
        rank, = fields(pos + 45, "i")
        exempt, n = fields(pos + 133, "Bi")
        save.require(version == 28 and uid > 0 and key == save.type_id("UNIT_" + name.upper())
                     and owner == original == 0 and 0 <= rank <= 2
                     and exempt in (0, 1) and n == 2, "unexpected fuel unit")
        units.append([name, y * pair["end"]["width"] + x, rank, bool(exempt)])

    resources = pair["fuel_resources"] = {}
    keys = {}
    for index, name in [(0, "coal"), (4, "oil"), (5, "uranium")]:
        key, count, stock, imports, exports = fields(3898139 + 20 * index, "I4i")
        save.require(key == save.type_id("RESOURCE_" + name.upper())
                     and (count, imports, exports) == (3, 0, 0), "unexpected fuel stock")
        keys[key] = name

        def counter(start):
            kind, value = fields(start + 8 * index, "Ii")
            save.require(kind == key, "unexpected resource counter")
            return value

        resources[name] = dict(stock=stock, extracted_q8=counter(3898731),
                               free=counter(3901767), power_q8=counter(3903511),
                               units=counter(4149434))

    climate = save.Reader(core, 33309557)
    save.require(climate.read("ii") == (28, 13), "unexpected climate record")
    for _ in range(13):
        version, seat, key, total, turn, raw, raw_turn = climate.read("iiI4i")
        save.require(version == 28 and key in keys, "unexpected climate fuel")
        if seat == 0:
            row = resources[keys[key]]
            save.require("total" not in row, "duplicate climate fuel")
            row.update(total=total, turn=turn, raw=raw, raw_turn=raw_turn)
    save.require(climate.count() == 4 and all("total" in row for row in resources.values()),
                 "incomplete climate record")
    climate.read("4i")
    save.require(climate.count() == 0, "unexpected carbon capture")
