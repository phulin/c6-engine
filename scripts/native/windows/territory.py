"""Identify cities and diplomatic relationships in the Windows XP2 saves."""

import re
import struct


def city_centers(data):
    # District v15. A non-empty district on a plot need not be a city.
    centers = set()
    for match in re.finditer(struct.pack("<I", 0x8A32007D), data):
        pos = match.start() - 20
        if pos < 4:
            continue
        slot, version, district, x, y, _ = struct.unpack_from("<IIIIII", data, pos - 4)
        if version == 15 and slot == district & 65535:
            centers.add((district, x, y))
    return centers


def suzerains(data):
    # Influence v22 includes three parallel arrays of 64 player entries.
    length = struct.pack("<I", 64)
    result = {}
    for m in re.finditer(struct.pack("<I", 22), data):
        p = m.start()
        if not all(data.startswith(length, p + offset) for offset in (41, 301, 561)):
            continue
        owner = struct.unpack_from("<i", data, p + 4)[0]
        yields = struct.unpack_from("<I", data, p + 629)[0]
        if yields != 6 or owner in result:
            raise ValueError("unexpected Influence v22 table")
        result[owner] = struct.unpack_from("<i", data, p + 633 + 8 * yields)[0]
    if set(result) != {*range(15), 62, 63}:
        raise ValueError("missing Influence v22 player")
    return result


def relationships(data):
    # DiplomaticRelations v16 stores the upper triangle in reverse column
    # order. An entry contains the value and the turn it last changed.
    count = 64 * 63 // 2
    pos = data.index(struct.pack("<III", 16, 64, count)) + 8
    for width in (5, 5, 5, 5, 8, 8, 8, 8):
        if struct.unpack_from("<I", data, pos)[0] != count:
            raise ValueError("unexpected diplomatic table")
        yield pos + 4
        pos += 4 + count * width


def contacts(data, players):
    met, _, _, _, _, wars, _, _ = relationships(data)
    result = []
    for b in players:
        for a in players:
            if a >= b:
                continue
            slot = 64 * 63 // 2 + a - b * (b + 1) // 2
            known = data[met + slot * 5]
            war = struct.unpack_from("<i", data, wars + slot * 8)[0] != -1
            if known > 1:
                raise ValueError("invalid diplomatic contact")
            if known or war:
                result.append([a, b, bool(known), war])
    return result


def alliances(data, types):
    count = 64 * 63 // 2
    pos = list(relationships(data))[-1] + count * 8
    pos += 1
    if struct.unpack_from("<I", data, pos)[0] != count:
        raise ValueError("missing alliance table")
    result = set()
    for b in range(1, 6):
        for a in range(b):
            slot = count + a - b * (b + 1) // 2
            key = struct.unpack_from("<I", data, pos + 4 + 8 * slot)[0]
            if key != 0xFFFFFFFF:
                if not types[f"{key:08x}"].startswith("ALLIANCE_"):
                    raise ValueError("invalid alliance type")
                result.update(((a, b), (b, a)))
    return result
