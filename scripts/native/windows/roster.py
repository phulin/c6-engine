"""Cross-check Windows XP2 Unit v28 prefixes against each serialized slot table."""

import re
import struct

from territory import city_centers

TABLE = re.compile(re.escape(struct.pack("<III", 22, 65537, 16)))
VERSION = re.compile(re.escape(struct.pack("<I", 28)))
PREFIX = struct.Struct("<II16xii4xi9xi4xIii4xii4xi29xB")


def read_roster(data, owners, unit_types, live, *, shores=None):
    # In Standard seed 46 frame 405 a count of 22 followed by a governor
    # table also matches TABLE. A nonempty unit table has Unit v28
    # immediately after the capacity, count and first slot index.
    tables = []
    for table in TABLE.finditer(data):
        (expected,) = struct.unpack_from("<I", data, table.end() + 4)
        if expected and not VERSION.match(data, table.end() + 12):
            continue
        tables.append(table)
    if len(tables) != len(owners):
        raise ValueError(
            f"expected {len(owners)} player unit tables, found {len(tables)}"
        )
    units = []
    for index, table in enumerate(tables):
        limit = tables[index + 1].start() if index + 1 < len(tables) else len(data)
        capacity, expected = struct.unpack_from("<II", data, table.end())
        if capacity % 8 or expected > capacity:
            raise ValueError("invalid unit block count")
        last_slot = -1
        count = 0
        for match in VERSION.finditer(data, table.end() + 12, limit - PREFIX.size):
            # Check the preceding slot, version, identity, type and owner.
            (slot,) = struct.unpack_from("<I", data, match.start() - 4)
            if slot >= capacity:
                continue
            (
                uid,
                code,
                x,
                y,
                owner,
                rank,
                activity,
                damage,
                fortify,
                moves,
                attacks,
                builds,
                embarked,
            ) = PREFIX.unpack_from(data, match.end())
            if uid & 65535 != slot or code not in unit_types or owner != owners[index]:
                continue
            if slot <= last_slot or embarked > 1 or not -1 <= rank <= 2 or not 0 <= builds <= 255:
                raise ValueError(f"invalid Unit v28 slot {owner}/{slot}")
            if shores is not None:
                # Unit v28 embeds MovementModifiers v8. IgnoreShores is a
                # stored boolean even for a grant with multiple sources.
                version, ignore = struct.unpack_from("<I11xB", data, match.end() + 308)
                if version != 8 or ignore > 1:
                    raise ValueError(f"invalid movement modifiers for {owner}/{uid}")
                shores[owner, uid] = bool(ignore)
            last_slot = slot
            count += 1
            kind, name = unit_types[code]
            units.append(
                {
                    "owner": owner,
                    "id": uid,
                    "type": kind,
                    "unit_key": name,
                    "rank": rank,
                    "builds": builds,
                    "x": x,
                    "y": y,
                    "activity": f"{activity:08x}",
                    "damage": damage,
                    "fortify": fortify,
                    "moves": moves,
                    "attacks": attacks,
                    "embarked": embarked,
                }
            )
        if count != expected:
            raise ValueError(
                f"player {owners[index]} has {count} units, expected {expected}"
            )
    by_id = {(u["owner"], u["id"]): u for u in units}
    for sample in live:
        parsed = by_id[sample["owner"], sample["id"]]
        if any(parsed[key] != sample[key] for key in sample.keys() & parsed.keys()):
            raise ValueError(
                f"serialized unit {parsed} differs from live unit {sample}"
            )
    return units


def read_tiles(data, types, *, details=False):
    """Locate the 74x46 Map v4 plot array as in scripts/native/map_replay.py.

    Each record has a terrain hash after 12 bytes and an adjacent feature
    hash. Properties and city data give plots different lengths mid-game.
    """
    width, height = 74, 46
    size = width * height
    start = data.index(struct.pack("<III", 4, width, height))
    pattern = struct.pack("<I", size)
    while True:
        start = data.index(pattern, start + 1)
        if types.get(data[start + 16 : start + 20], "").startswith("TERRAIN_"):
            break
    i = start + 16
    centers = city_centers(data)
    tiles = {}
    for p in range(size):
        terrain = types[data[i : i + 4]]
        feature = types[data[i + 4 : i + 8]]
        if (
            not terrain.startswith("TERRAIN_")
            or feature
            and not feature.startswith("FEATURE_")
        ):
            raise ValueError(f"invalid map record {p}")
        tile = {"terrain": terrain, "feature": feature}
        tiles[p % width, p // width] = tile
        if details:
            for field, offset in (("resource", 15), ("improvement", 21)):
                tile[field] = types.get(data[i + offset : i + offset + 4])
            tile["route"] = data[i + 26]
            tile["route_pillaged"] = bool(data[i + 36] & 2)
            tile["pillaged"] = bool(data[i + 36] & 1)
        has_city = data[i + 37] & 0x40
        (count,) = struct.unpack_from("<I", data, i + 39)
        # Twelve bytes of area/landmass/region precede the next terrain.
        # Plot properties can carry an additional typed value.
        i += 55 + (4 + 20 * count if count else 0) + (17 if has_city else 0)
        if p + 1 < size and not types.get(data[i : i + 4], "").startswith("TERRAIN_"):
            i += 20
            if not types.get(data[i : i + 4], "").startswith("TERRAIN_"):
                raise ValueError(f"lost map alignment after plot {p}")
        if has_city:
            district, owner, wonder = struct.unpack_from("<IbI", data, i - 21)
            if details:
                tile["city_id"] = struct.unpack_from("<I", data, i - 25)[0]
                if district != 0xFFFFFFFF:
                    tile["district"] = district
            if (district, p % width, p // width) in centers:
                tile["city"] = True
            tile["owner"] = owner
            if wonder != 0xFFFFFFFF:
                tile["wonder"] = types.get(struct.pack("<I", wonder))
    return tiles
