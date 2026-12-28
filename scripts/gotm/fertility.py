"""Read the sparse XP2 Feature::Manager extra yields in plot order."""

import re
import struct
import zlib


def read(save, core, plots):
    return dict(sorted(read_ordered(save, core, plots).items()))


def read_ordered(save, core, plots):
    """Map plot indices to whole Food, Production, Gold, Science, Culture and Faith."""
    keys = [zlib.crc32(("YIELD_" + name).encode()) ^ 0xFFFFFFFF
            for name in "FOOD PRODUCTION GOLD SCIENCE CULTURE FAITH".split()]
    default = struct.pack("<i", len(keys)) + b"".join(struct.pack("<Ii", k, 0) for k in keys)
    marker = default + struct.pack("<i", len(plots))
    hits = list(re.finditer(re.escape(marker), core))
    save.require(len(hits) == 1, "expected one feature yield vector")
    r = save.Reader(core, hits[0].end())
    indices = r.read("i" * len(plots))
    count = r.count(len(plots))
    save.require(sorted(i for i in indices if i != -1) == list(range(count)),
                 "bad extra yield indices")
    rows = []
    for _ in range(count):
        save.require(r.count() == len(keys), "bad yield count")
        row = []
        for key in keys:
            h, amount = r.read("Ii")
            save.require(h == key, "bad extra yield key")
            row.append(amount)
        rows.append(row)
    order = [None] * count
    for q, i in enumerate(indices):
        if i >= 0:
            order[i] = q
    return dict(zip(order, rows))
