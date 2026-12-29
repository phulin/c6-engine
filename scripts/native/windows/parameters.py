"""Additional views of native requests. Always retain the original wire data."""

import struct

# The parameters' virtual Write methods identify the variant of each request.
CITY = {
    0x9C17F8: "CITYOPERATION_BUILD",
    0xA2D688: "CITYCOMMAND_SET_FOCUS",
    0xA401F0: "CITYCOMMAND_PURCHASE",
    0xA2DE08: "CITYCOMMAND_RANGE_ATTACK",
    0xA2D7C0: "CITYCOMMAND_DESTROY",
}


def integers(raw):
    """Decode an entire scalar TypedVariantMap, or leave other forms opaque."""
    (count,) = struct.unpack_from("<I", raw)
    if len(raw) != 4 + 20 * count:
        return None
    values = {}
    for key, kind, flags, value in struct.iter_unpack("<IH2xI4xi", raw[4:]):
        if kind not in (2, 3) or flags & 0x20000000:
            return None
        values[f"{key:08x}"] = value if kind == 2 else value & 0xFFFFFFFF
    return values


def annotate(action, types):
    family = action["name"]
    if family in ("city_command", "unit_command"):
        action.pop("secondary", None)  # Early captures included alignment padding.
    if "hash" in action:
        action["type_key"] = types.get(action["hash"])
    if family == "player_operation":
        fields = integers(bytes.fromhex(action["payload"]))
        if fields is not None:
            action["fields"] = fields
    p = action.get("parameters")
    if not p:
        return
    wire = bytes.fromhex(p["wire"])
    if p["vtable"] in CITY:
        action["type_key"] = CITY[p["vtable"]]
    if len(wire) < 4 or wire[:4] != b"\x01\0\0\0":
        return
    key = action.get("type_key")
    if p["vtable"] == 0xA1A3A8 and len(wire) == 16:
        x, y, flags = struct.unpack_from("<iiI", wire, 4)
        p.update(x=x, y=y, flags=flags)
    elif key == "CITYOPERATION_BUILD" and len(wire) == 36:
        building, unit, formation, district, project, flags, x, y = struct.unpack_from(
            "<IIiIIIii", wire, 4
        )
        options = [
            code for code in (building, unit, district, project) if code != 0xFFFFFFFF
        ]
        if len(options) == 1:
            p.update(
                item=types.get(f"{options[0]:08x}"),
                formation=formation,
                x=x,
                y=y,
                flags=flags,
            )
    elif key == "CITYCOMMAND_PURCHASE" and len(wire) >= 24:
        mode, item = struct.unpack_from("<ii", wire, 8)
        x, y = struct.unpack_from("<ii", wire, len(wire) - 8)
        p.update(purchase_mode=mode, item_index=item, x=x, y=y)
        if mode in (0, 1, 2) and len(wire) >= 28:
            p["yield_index"] = struct.unpack_from("<i", wire, len(wire) - 12)[0]
        if mode == 0 and len(wire) == 32:
            p["formation"] = struct.unpack_from("<i", wire, 16)[0]
    elif key == "CITYCOMMAND_RANGE_ATTACK" and len(wire) == 16:
        p["x"], p["y"] = struct.unpack_from("<ii", wire, 8)
    elif key == "UNITOPERATION_MAKE_TRADE_ROUTE" and len(wire) == 28:
        (
            p["destination_x"],
            p["destination_y"],
            p["origin_x"],
            p["origin_y"],
            p["route"],
        ) = struct.unpack_from("<iiiii", wire, 8)
    elif (
        key
        in (
            "UNITCOMMAND_ENTER_FORMATION",
            "UNITCOMMAND_FORM_CORPS",
            "UNITCOMMAND_FORM_ARMY",
        )
        and len(wire) == 16
    ):
        p["target_owner"], p["component"], p["target_id"] = struct.unpack_from(
            "<hhI", wire, 4
        )
    elif (
        key
        in (
            "UNITOPERATION_BUILD_IMPROVEMENT",
            "UNITOPERATION_BUILD_IMPROVEMENT_ADJACENT",
            "UNITOPERATION_BUILD_ROUTE",
            "UNITOPERATION_REPAIR",
            "UNITCOMMAND_PROMOTE",
        )
        and len(wire) >= 12
    ):
        (item,) = struct.unpack_from("<I", wire, 8)
        p["item"] = types.get(f"{item:08x}")
        if len(wire) == 20:
            p["x"], p["y"] = struct.unpack_from("<ii", wire, 12)


def plot_event(payload):
    """Read the plot and component from a placement or production event."""
    raw = bytes.fromhex(payload)
    (count,) = struct.unpack_from("<I", raw)
    pos = 4
    fields = {}
    for _ in range(count):
        key, kind, flags, size = struct.unpack_from("<4I", raw, pos)
        pos += 16
        if flags == 0x21000001 and size == 8:
            fields[key] = struct.unpack_from(
                "<ii" if key == 0x8C468E3C else "<hhI", raw, pos
            )
            pos += size
        elif flags == 0 and kind in (2, 3):
            (fields[key],) = struct.unpack_from("<i" if kind == 2 else "<I", raw, pos)
            pos += 4
        else:
            raise ValueError("unknown plot event field")
    if pos != len(raw) or 0x8C468E3C not in fields:
        raise ValueError("invalid plot event")
    return fields
