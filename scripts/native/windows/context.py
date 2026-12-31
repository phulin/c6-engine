"""Movement inputs independent of the native unit's reported allowance."""

import re
import struct
from collections import defaultdict

from parameters import integers
from territory import alliances, suzerains

MOVEMENT_PROMOTIONS = (
    "PROMOTION_COMMANDO",
    "PROMOTION_HELMSMAN",
    "PROMOTION_ROADIES",
    "PROMOTION_PURSUIT",
    "PROMOTION_REDEPLOY",
    "PROMOTION_SWIFT_KEEL",
    "PROMOTION_ADVANCED_ENGINES",
)


def policy_tables(data, n, first, players):
    # Culture writes five parallel hash/bool tables before GovernmentSlots.
    # Also check the repeated slot count and resolve each hash from XP2.
    tag = struct.pack("<II", n, first)
    stride = 4 + 5 * n
    result = []
    for match in re.finditer(re.escape(tag), data):
        start = match.start()
        if not all(data.startswith(tag, start + i * stride) for i in range(1, 5)):
            continue
        offset = start + 5 * stride
        count, size = struct.unpack_from("<II", data, offset)
        if size != count or count > 64:
            raise ValueError("invalid policy slots")
        result.append((start, list(struct.iter_unpack(
            "<II", data[offset + 8:offset + 8 + 8 * count]
        ))))
    if len(result) != players:
        raise ValueError(f"expected {players} policy sets, found {len(result)}")
    return result


def policy_slots(data, policies, players):
    return [
        {i: policies[key] for i, (key, _) in enumerate(slots) if key != 0xFFFFFFFF}
        for _, slots in policy_tables(data, len(policies), next(iter(policies)), players)
    ]


def era_table(data):
    # Eras v30 stores two age flag arrays then one PlayerChoices per seat.
    starts = [
        m.start()
        for m in re.finditer(b"\x1e\x00\x00\x00", data)
        if data.startswith(b"\x40\0\0\0", m.start() + 18)
        and data.startswith(b"\x40\0\0\0", m.start() + 86)
        and data.startswith(b"\x40\0\0\0", m.start() + 154)
    ]
    if len(starts) != 1:
        raise ValueError(f"unexpected Eras v30 count {len(starts)}")
    return starts[0]


def golden_dedications(data, types):
    start = era_table(data)
    golden = data[start + 22 : start + 28]
    offset = start + 158

    def take():
        nonlocal offset
        (value,) = struct.unpack_from("<I", data, offset)
        offset += 4
        return value

    def vector():
        length = take()
        if length > 64:
            raise ValueError("invalid era choices")
        return [take() for _ in range(length)]

    choices = {}
    for owner, flag in enumerate(golden):
        if take() != 30 or flag > 1:
            raise ValueError("invalid age")
        vector()
        vector()
        active = vector()
        take()
        if flag:
            choices[owner] = {types[f"{h:08x}"] for h in active}
    return choices


def nearby(a, b, radius=2):
    # Convert odd-row offset to axial. The Small map wraps horizontally.
    if min(a["y"], b["y"]) < 0:
        return False
    dy = a["y"] - b["y"]
    dx = a["x"] - a["y"] // 2 - b["x"] + b["y"] // 2
    return any(
        max(abs(q), abs(dy), abs(q + dy)) <= radius for q in (dx, dx - 74, dx + 74)
    )


class MovementContext:
    def __init__(self, policies, commemorations):
        self.policies = policies
        self.policies_list = list(policies.values())
        self.commemorations = commemorations
        self.inactive = defaultdict(set)
        self.promotions = defaultdict(set)
        self.cybernetics = set()
        self.pending = None
        self.ships = set()
        self.support = {}
        self.allies = set()
        self.patrons = {}
        self.completed = {}
        self.tiles = {}

    def frame(self, data, types, tiles, seats, units):
        self.patrons = suzerains(data)
        self.allies = alliances(data, types)
        self.support = {
            (u["owner"], u["id"]): (u["unit_key"], u)
            for u in units
            if u["unit_key"] in ("UNIT_GURU", "UNIT_SUPPLY_CONVOY")
        }
        self.tiles = tiles
        self.government(data, types, tiles, seats)

    def government(self, data, types, tiles, seats):
        self.slots = policy_slots(data, self.policies, len(seats))
        self.golden = golden_dedications(data, types)

    def has_wonder(self, owner, building):
        return any(
            k == building and self.tiles[plot].get("owner") == owner
            for plot, k in self.completed.items()
        )

    def policy_event(self, row):
        # PolicyChanged also fires on retraction. BuildSlots can put
        # the old card back into the slot table without enacting it.
        fields = integers(bytes.fromhex(row["payload"]))
        owner, choice = fields["d6fcf3e4"], fields["a1fbc372"]
        if owner not in range(6) or choice not in range(len(self.policies_list)):
            return
        policy = self.policies_list[choice]
        if self.pending == (owner, choice):
            self.pending = None
            self.inactive[owner].discard(policy)
        else:
            self.inactive[owner].add(policy)

    def result(self, action):
        self.track(action, action["after"])
        if action.get("type_key") != "UNITCOMMAND_PROMOTE":
            return
        after = action["after"]
        if not after or after["moves"] or not action["before"]["moves"]:
            return
        promotion = action["parameters"].get("item")
        if promotion in MOVEMENT_PROMOTIONS:
            self.promotions[action["owner"], action["unit"]].add(promotion.lower())

    def track(self, action, state):
        unit = action["owner"], action["unit"]
        if action["unit_key"] in ("UNIT_GURU", "UNIT_SUPPLY_CONVOY") and state:
            self.support[unit] = action["unit_key"], state
        else:
            self.support.pop(unit, None)

    def action(self, row, parent=None):
        owner = row.get("owner")
        if owner is None:
            return
        if "before" in row and "unit" in row:
            self.track(row, row["before"])
        if owner not in range(15):
            return
        if row["name"] == "slot_policy":
            choice = row["choice"]
            self.pending = owner, choice
            self.slots[owner][row["arg"]] = (
                self.policies_list[choice] if choice >= 0 else None
            )
        if row.get("type_key") == "COMMEMORATE" and owner in self.golden:
            self.golden[owner].add(self.commemorations[row["fields"]["6a475e64"]])
        if "before" not in row or not row["tile"]:
            return
        key = row["unit_key"]
        if (
            parent
            and parent.get("type_key") == "UNITCOMMAND_UPGRADE"
            and parent["owner"] == owner
            and row["name"] == "finish_moves"
            and row["unit"] != parent["unit"]
        ):
            # Upgrade creates a fresh ID. Its on-map FinishMoves follows the
            # transfer of permanent promotions from the predecessor.
            self.promotions[owner, row["unit"]].update(
                self.promotions.get((owner, parent["unit"]), ())
            )
        bonuses = sorted(self.promotions.get((owner, row["before"].get("id")), ()))
        if (
            parent
            and parent.get("type_key") == "UNITCOMMAND_PROMOTE"
            and row["name"] == "finish_moves"
            and (parent["owner"], parent["unit"]) == (owner, row["unit"])
        ):
            # The promotion takes effect before its nested FinishMoves call.
            promotion = parent["parameters"].get("item")
            if promotion and promotion in MOVEMENT_PROMOTIONS:
                bonuses.append(promotion.lower())
        for (player, uid), (kind, source) in self.support.items():
            if (
                owner != player
                or uid == row["before"].get("id")
                or not nearby(row["before"], source, 1)
            ):
                continue
            if (
                kind == "UNIT_GURU"
                and self.has_wonder(owner, "BUILDING_MEENAKSHI_TEMPLE")
                and key in ("UNIT_APOSTLE", "UNIT_INQUISITOR", "UNIT_MISSIONARY")
            ):
                bonuses.append("near_guru")
            if (
                kind == "UNIT_SUPPLY_CONVOY"
                and key not in self.ships
                and key != "UNIT_SUPPLY_CONVOY"
            ):
                bonuses.append("near_convoy")
        if key in self.ships and self.has_wonder(owner, "BUILDING_GREAT_LIGHTHOUSE"):
            bonuses.append("great_lighthouse")
        if owner in self.cybernetics and key == "UNIT_GIANT_DEATH_ROBOT":
            bonuses.append("cybernetics")
        cards = set(self.slots[owner].values()) - self.inactive[owner]
        land = row["tile"].get("owner")
        if (
            land is not None
            and land >= 0
            and cards.intersection(
                {"POLICY_LOGISTICS", "POLICY_FUTURE_VICTORY_DOMINATION"}
            )
        ):
            if "POLICY_LOGISTICS" in cards:
                bonuses.append("logistics")
            if "POLICY_FUTURE_VICTORY_DOMINATION" in cards:
                bonuses.append("future_victory_domination")
            if land != owner:
                if self.patrons.get(land) == owner:
                    bonuses.append("subject_land")
                elif (owner, land) in self.allies:
                    bonuses.append("allied_land")
                else:
                    bonuses.append("other_land")
        if key == "UNIT_GREAT_GENERAL" and "POLICY_MILITARY_ORGANIZATION" in cards:
            bonuses.append("military_organization")
        active = self.golden.get(owner, ())
        if key == "UNIT_BUILDER" and "COMMEMORATION_INFRASTRUCTURE" in active:
            bonuses.append("monumentality")
        if (
            key in ("UNIT_APOSTLE", "UNIT_INQUISITOR", "UNIT_MISSIONARY")
            and "COMMEMORATION_RELIGIOUS" in active
        ):
            bonuses.append("exodus")
        if key == "UNIT_GURU" and self.has_wonder(owner, "BUILDING_MEENAKSHI_TEMPLE"):
            bonuses.append("guru_guidance")
        if bonuses:
            row["bonuses"] = sorted(set(bonuses))
