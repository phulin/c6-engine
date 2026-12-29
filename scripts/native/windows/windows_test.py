"""Synthetic XP2 records. No game binaries required."""

import json
import struct
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

import deals
import game
from audit import Commanders
from context import MovementContext, nearby, policy_slots
from formations import read_formation
from parameters import annotate, integers, plot_event
from roster import read_roster, read_tiles
from turns import pairs


def slot(slot_id, owner):
    data = bytearray(128)
    struct.pack_into("<IIII", data, 0, slot_id, 28, 65536 + slot_id, 123)
    struct.pack_into("<ii", data, 32, 55, 10)
    struct.pack_into("<i", data, 44, owner)
    struct.pack_into("<Iii", data, 65, 0x6B25012E, 20, 1)
    struct.pack_into("<ii", data, 81, 768, 1)
    return data


class ContinuousReplay(unittest.TestCase):
    def test_volcano_registry_keeps_registration_order(self):
        plots = [["", "VOLCANO"], ["", "VESUVIUS"], ["", "VOLCANO"]]

        def registry(first, second):
            data = struct.pack("<9i", 7, 4, 0, 3, -1, -1, -1, 0, 2)
            for plot in (first, second):
                data += struct.pack("<10i", 5, -1, plot, 0, -1, 0, 0, 2, plot, 1)
                data += struct.pack("<8i", 3, 204, 128, 76, 3, 32000, 51200, 85333)
            return struct.pack("<I7sI", 7, b"Feature", len(data)) + data

        self.assertEqual(
            game.volcanoes(registry(2, 0), plots), [[2, False, -1], [0, False, -1]]
        )
        for invalid in (registry(2, 2), registry(2, 1)):
            with self.assertRaisesRegex(ValueError, "invalid opening volcano"):
                game.volcanoes(invalid, plots)

    def test_working_deal_requires_the_same_native_partners(self):
        payload = struct.pack("<40xi16xi", 3, 1)
        event = {"payload": payload.hex(), "turn": 4, "step": 9, "event_index": 12}
        proposal = {"owner": 3, "target": 1, "items": [{"from": 1, "to": 3}]}
        order = deals.confirmed_deal(event, proposal)
        self.assertEqual(order["items"], proposal["items"])
        self.assertIsNone(deals.confirmed_deal(event, None)["items"])
        reversed_order = deals.confirmed_deal(event, dict(proposal, owner=1, target=3))
        self.assertEqual(reversed_order, order)
        with self.assertRaises(ValueError):
            deals.confirmed_deal(event, dict(proposal, owner=2))

    def test_deal_effects_preserve_calls_and_returns(self):
        proposal = {"owner": 0, "target": 2, "items": []}
        peace = {"kind": "action", "name": "make_peace", "event_index": 4}
        damage = {"kind": "action", "name": "damage", "event_index": 5}
        result = {"kind": "result", "action": 5, "event_index": 6}
        policy = {"kind": "action", "name": "slot_policy", "event_index": 7}
        for row in [peace, {"kind": "notification"}, damage, result, policy]:
            deals.deal_effect(proposal, row)
        event = {
            "turn": 7,
            "step": 8,
            "event_index": 9,
            "payload": struct.pack("<40xi16xi", 2, 0).hex(),
        }
        order = deals.confirmed_deal(event, proposal)
        self.assertEqual(order["effects"], [peace, damage, result, policy])
        for row in [dict(result, action=3), dict(peace, name="activate")]:
            with self.assertRaises(ValueError):
                deals.deal_effect(proposal, row)

    def test_deal_prefix_checks_orders_and_random_draws(self):
        with TemporaryDirectory() as tmp:
            run, probe = Path(tmp), Path(tmp) / "probe"
            probe.mkdir()
            for folder in (run, probe):
                (folder / "draws.txt").write_text("0 42 0 5 123 test\n")
                rows = [
                    dict(kind="action", event_index=0, owner=3),
                    dict(kind="frame", event_index=1, file="save" if folder == run else ""),
                ]
                (folder / "native.jsonl").write_text(
                    "".join(json.dumps(row) + "\n" for row in rows)
                )
            self.assertEqual(deals.verify_prefix(run, probe), 1)
            (probe / "draws.txt").write_text("")
            with self.assertRaisesRegex(ValueError, "missing draws"):
                deals.verify_prefix(run, probe)
            (probe / "native.jsonl").write_text('{"kind":"action","event_index":0,"owner":2}\n')
            with self.assertRaisesRegex(ValueError, "event 0"):
                deals.verify_prefix(run, probe)

    def test_cancel_move_decodes_the_full_unit_id(self):
        unit = bytes.fromhex("b78b54f00004000001000021080000000300010001000200")
        row = {
            "event_index": 22964,
            "step": 219,
            "turn": 13,
            "payload": (bytes(60) + bytes.fromhex("682f0f58") + unit).hex(),
        }
        cancel = game.canceled_order(row)
        self.assertEqual((cancel["owner"], cancel["unit"]), (3, 131073))
        row["payload"] = (bytes(60) + bytes.fromhex("e8f7a6d3") + unit).hex()
        self.assertEqual(game.canceled_order(row)["name"], "cancel_fortify")
        row["payload"] = bytes(88).hex()
        self.assertIsNone(game.canceled_order(row))

    def test_opening_seed_must_agree_with_draw_count(self):
        record = struct.pack("<III", 1, 2020680725, 2303) + bytes.fromhex(
            "0000000001000100000001000000"
        )
        self.assertEqual(game.random_state(record), [2020680725, 2303])
        other = record[:4] + struct.pack("<I", 3092800378) + record[8:]
        self.assertEqual(game.random_state(other, 43), [3092800378, 2303])
        with self.assertRaises(ValueError):
            game.random_state(other)
        with self.assertRaises(ValueError):
            game.random_state(record + record)
        with self.assertRaises(ValueError):
            game.random_state(record[:4] + bytes(4) + record[8:])

    def test_city_population_needs_a_city_center(self):
        city = struct.pack("<10iBB", 51, 65536, 28, 18, 0, 0, 0, -1, 65536, 3, 1, 1)
        center = struct.pack("<7I", 0, 15, 65536, 28, 18, 0, 0x8A32007D)
        self.assertEqual(game.cities(center + city), [[28, 18, 0, 3, 65536]])
        with self.assertRaises(ValueError):
            game.cities(center)

    def test_camp_can_start_a_raid_before_requesting_units(self):
        camp = struct.pack(
            "<6iB14i",
            15,
            63,
            12,
            7,
            48,
            10,
            1,
            -1,
            22,
            1,
            1,
            0,
            5,
            0,
            0,
            25,
            2,
            0,
            0,
            0,
            0,
        )
        tree = struct.pack("<iii", -1, 589824, -1)
        self.assertEqual(game.camp_orders(camp + bytes(4) + tree), [])
        data = camp + struct.pack("<II", 1, 11) + b"CLASS_MELEE" + tree
        order = game.camp_orders(data)
        self.assertEqual(order, [{"x": 48, "y": 10, "requests": ["CLASS_MELEE"]}])
        end = {"kind": "action", "name": "deactivate", "owner": 63}
        middle = {"kind": "action", "name": "activate", "owner": 0}
        save = {"kind": "frame", "camps": order}
        rows = list(game.with_camp_orders([end, middle, save]))
        self.assertEqual(
            rows,
            [
                {"kind": "action", "name": "deactivate", "owner": 63, "camps": order},
                middle,
                {"kind": "frame"},
            ],
        )
        with self.assertRaises(ValueError):
            game.camp_orders(data + data)

    def test_civic_order_precedes_the_next_turn(self):
        # A pending choice can finish immediately on the next activation.
        tag = struct.pack("<II", 61, 996177632)
        key = struct.pack("<I", 0xCD2F9BC5)
        tables = (tag + bytes(301)) * 2 + tag + bytes(484)
        data = (
            (tables + bytes(4)) * 7
            + tables
            + struct.pack("<I", 1)
            + key
            + (tables + bytes(4)) * 9
        )
        queues = game.civic_queues(data, {key: "CIVIC_FOREIGN_TRADE"})
        end = {"kind": "action", "name": "deactivate", "owner": 7}
        frame = {"kind": "frame", "civic_queues": queues}
        rows = list(game.with_camp_orders([end, frame]))
        self.assertEqual(rows[0]["civic_queue"], ["CIVIC_FOREIGN_TRADE"])
        self.assertEqual(queues[6], [])
        with self.assertRaises(ValueError):
            game.civic_queues(data[: -len(tables) - 4], {key: "CIVIC_FOREIGN_TRADE"})

    def test_first_seat_keeps_each_turn_end_civic_choice(self):
        # Standard seed 44. Military Tradition completes at activation
        # without an intermediate CivicProgressChanged callback.
        choices = ["CIVIC_MILITARY_TRADITION", "CIVIC_MILITARY_TRAINING"]
        records = []
        for civic in choices:
            records.append({"kind": "action", "name": "deactivate", "owner": 0})
            queues = [[civic], ["CIVIC_MYSTICISM"]]
            records.append({"kind": "frame", "civic_queues": queues})
        rows = list(game.with_camp_orders(records))
        self.assertEqual(
            [order["civic_queue"] for order in rows[::2]], [[c] for c in choices]
        )

    def test_free_cities_keep_their_civic_before_the_barbarian_turn(self):
        # Standard 42. Four successive choices complete with no progress
        # callback before Games and Recreation is reported at 205401.
        free = {"kind": "action", "name": "deactivate", "owner": 62}
        barbarians = {"kind": "action", "name": "deactivate", "owner": 63}
        queues = [[] for _ in range(17)]
        queues[14] = ["CIVIC_DRAMA_POETRY"]
        queues[15] = ["CIVIC_GAMES_RECREATION"]
        save = {"kind": "frame", "civic_queues": queues, "camps": []}
        rows = list(game.with_camp_orders([free, barbarians, save]))
        self.assertEqual(rows[0]["civic_queue"], ["CIVIC_GAMES_RECREATION"])
        self.assertNotIn("civic_queue", rows[1])
        self.assertEqual(rows[1]["camps"], [])

    def test_only_ai_choices_are_supplied(self):
        first = {"kind": "frame", "event_index": 1, "random": [2020680725, 2303]}
        last = {
            "kind": "frame",
            "file": "test.bin",
            "event_index": 5,
            "random": [155354395, 2305],
        }
        unit = {"kind": "action", "event_index": 4, "before": {}}
        draws = [(3, 2020680725, 2303, 3, "20e31c"), (4, 4268290858, 2304, 5, "4fab8f")]
        with (
            patch.object(game, "prepare", return_value=[first, unit, last]),
            patch.object(game, "random_calls", return_value=draws),
        ):
            result = list(game.replay(Path(".")))
            self.assertEqual(result[1]["choices"], [[4, 4268290858, 2304, 5]])
            self.assertEqual(result[1]["calls"], 2305)
            last["random"][1] += 1
            with self.assertRaises(ValueError):
                list(game.replay(Path(".")))


class WindowsTrace(unittest.TestCase):
    def test_trade_destination_precedes_origin(self):
        # Online 46485. The trader leaves (26, 33) for (29, 26).
        p = {"vtable": 10658016, "wire": struct.pack("<7i", 1, 0, 29, 26, 26, 33, -1).hex()}
        annotate({"name": "unit_operation", "hash": "8374d954", "parameters": p},
                 {"8374d954": "UNITOPERATION_MAKE_TRADE_ROUTE"})
        self.assertEqual((p["origin_x"], p["origin_y"]), (26, 33))
        self.assertEqual((p["destination_x"], p["destination_y"]), (29, 26))


    def test_governor_table_after_count_22_is_not_a_unit_table(self):
        governor = struct.pack("<7I", 22, 65537, 16, 8, 7, 0, 16)
        unit = struct.pack("<5I", 22, 65537, 16, 8, 1) + slot(0, 0)
        inactive = struct.pack("<5I", 22, 65537, 16, 0, 0)
        types = {123: (38, "UNIT_CATAPULT")}
        units = read_roster(unit + governor + inactive, [0, 1], types, [])
        self.assertEqual([(u["owner"], u["id"]) for u in units], [(0, 65536)])
        with self.assertRaisesRegex(ValueError, "found 1"):
            read_roster(governor + inactive, [0, 1], types, [])
        with self.assertRaisesRegex(ValueError, "found 3"):
            read_roster(unit + unit + inactive, [0, 1], types, [])

    def test_sparse_blocks_and_inactive_player(self):
        empty = struct.pack("<5I", 22, 65537, 16, 0, 0)
        two = struct.pack("<5I", 22, 65537, 16, 16, 2)
        data = empty + two + slot(1, 1) + slot(15, 1)
        types = {123: (38, "UNIT_CATAPULT")}
        units = read_roster(
            data, [0, 1], types, [{"owner": 1, "id": 65537, "moves": 768}]
        )
        self.assertEqual([u["id"] for u in units], [65537, 65551])
        self.assertEqual(units[1]["damage"], 20)
        self.assertEqual(units[1]["activity"], "6b25012e")
        with self.assertRaisesRegex(ValueError, "expected 2"):
            read_roster(data[:-100], [0, 1], types, [])
        with self.assertRaisesRegex(ValueError, "differs"):
            read_roster(data, [0, 1], types, [{"owner": 1, "id": 65537, "moves": 512}])

    def test_formation_path_and_membership(self):
        unit = {"id": 196610, "owner": 6, "x": 40, "y": 5}
        data = (
            struct.pack("<7I8BI", 1, 123, 40, 5, 6, 0, 2, 0, 0, 1, 0, 1, 1, 0, 0, 1)
            + bytes(20 + 8)
            + struct.pack("<II", 1, unit["id"])
        )
        self.assertEqual(read_formation(data, unit), (1, True))
        with self.assertRaises(ValueError):
            read_formation(data, dict(unit, id=131074))
        with self.assertRaises(ValueError):
            read_formation(data[:-1], unit)

    def test_parameters_keep_wire(self):
        wire = struct.pack("<IiiI", 1, 18, 10, 4097).hex()
        action = {
            "name": "unit_operation",
            "hash": "580f2f68",
            "parameters": {"vtable": 0xA1A3A8, "wire": wire},
        }
        annotate(action, {"580f2f68": "UNITOPERATION_MOVE_TO"})
        self.assertEqual(
            action["parameters"],
            {"vtable": 0xA1A3A8, "wire": wire, "x": 18, "y": 10, "flags": 4097},
        )
        raw = struct.pack("<IIH2xI4xi", 1, 0xD6FCF3E4, 2, 0, -1)
        self.assertEqual(integers(raw), {"d6fcf3e4": -1})
        self.assertIsNone(integers(raw + b"opaque"))

    def test_plot_suffixes(self):
        header = struct.pack("<4I", 4, 74, 46, 74 * 46) + bytes(12)
        plain = b"land" + b"none" + bytes(47)
        woods = b"land" + b"wood" + bytes(47)
        types = {b"land": "TERRAIN_PLAINS", b"none": "", b"wood": "FEATURE_FOREST"}
        owned = bytearray(plain)
        owned[37] = 0x40
        attrs = struct.pack("<IIIbI", 65536, 65536, 65536, 4, 0xFFFFFFFF)
        data = (
            header
            + owned[:43]
            + attrs
            + bytes(12)
            + owned[:43]
            + bytes(20)
            + attrs
            + bytes(12)
            + woods
            + plain * (74 * 46 - 3)
        )
        # District v15 for the first plot. A district on another tile
        # with the same local ID must not count as a city there.
        data += struct.pack("<7I", 0, 15, 65536, 0, 0, 65536, 0x8A32007D)
        tiles = read_tiles(data, types)
        self.assertTrue(tiles[0, 0]["city"])
        self.assertNotIn("city", tiles[1, 0])
        self.assertEqual(tiles[0, 0]["owner"], 4)
        self.assertEqual(tiles[1, 0]["owner"], 4)
        self.assertEqual(tiles[2, 0]["feature"], "FEATURE_FOREST")
        self.assertEqual(tiles[0, 1]["feature"], "")
        with self.assertRaises(ValueError):
            read_tiles(header + plain + bytes(15) + plain, types)

    def test_frames_use_full_id_and_preserve_order(self):
        def frame(i, uid):
            return {
                "kind": "frame",
                "event_index": i,
                "turn": i,
                "units": [{"id": uid, "owner": 0, "activity": "x"}],
            }

        records = [
            frame(1, 65536),
            {
                "kind": "action",
                "event_index": 2,
                "owner": 0,
                "unit": 65536,
                "before": {},
            },
            frame(3, 131072),
            frame(4, 131072),
        ]
        first, second, third = pairs(
            json.dumps(r, separators=(",", ":")).encode() for r in records
        )
        self.assertEqual(first["actions"], [2])
        self.assertIsNone(first["after"])
        self.assertIsNone(second["before"])
        self.assertEqual(
            (third["event_index"], third["next_frame"], third["actions"]), (3, 4, [])
        )

    def test_movement_sources(self):
        policies = {1: "POLICY_LOGISTICS", 2: "POLICY_MILITARY_ORGANIZATION"}
        table = struct.pack("<IIBIB", 2, 1, 0, 2, 1)
        slots = struct.pack("<IIII", 1, 1, 1, 0)
        data = table * 5 + slots
        with self.assertRaises(ValueError):
            policy_slots(data, policies, 2)
        # Heroic/GOLDEN slot zero has Monumentality. A normal player
        # making the same choice does not receive the bonus.
        era = struct.pack("<I14xIB63xI64xI", 30, 64, 1, 64, 64)
        data += table * 5 + slots + era + struct.pack("<6I", 30, 0, 0, 1, 3, 0) * 6
        movement = MovementContext(policies, [])
        movement.government(
            data, {"00000003": "COMMEMORATION_INFRASTRUCTURE"}, {}, [0, 1]
        )
        for owner, land, expected in [
            (0, 0, ["logistics", "monumentality"]),
            (1, 0, ["logistics", "other_land"]),
            (1, 1, ["logistics"]),
        ]:
            action = {
                "name": "restore_moves",
                "before": {},
                "owner": owner,
                "tile": {"owner": land},
                "unit_key": "UNIT_BUILDER",
            }
            movement.action(action)
            self.assertEqual(action.get("bonuses", []), expected)

    def test_policy_retraction_and_reactivation(self):
        ctx = MovementContext({1: "POLICY_FUTURE_VICTORY_DOMINATION"}, [])
        ctx.slots = [{0: "POLICY_FUTURE_VICTORY_DOMINATION"}]
        ctx.golden = {}
        payload = struct.pack("<I", 2) + b"".join(
            struct.pack("<IH2xI4xi", key, 2, 0, 0) for key in (0xD6FCF3E4, 0xA1FBC372)
        )
        spy = {
            "name": "restore_moves",
            "owner": 0,
            "before": {},
            "unit_key": "UNIT_SPY",
        }

        def movement(land):
            row = dict(spy, tile={"owner": land})
            ctx.action(row)
            return row.get("bonuses", [])

        self.assertEqual(movement(0), ["future_victory_domination"])
        self.assertEqual(movement(4), ["future_victory_domination", "other_land"])
        ctx.policy_event({"payload": payload.hex()})
        self.assertEqual(movement(4), [])
        ctx.action({"name": "slot_policy", "owner": 0, "choice": 0, "arg": 0})
        ctx.policy_event({"payload": payload.hex()})
        self.assertEqual(movement(4), ["future_victory_domination", "other_land"])

        ctx.allies = {(0, 4)}
        ctx.patrons = {8: 0}
        self.assertEqual(movement(4), ["allied_land", "future_victory_domination"])
        self.assertEqual(movement(8), ["future_victory_domination", "subject_land"])

    def test_placement_fields(self):
        # Standard 244182. Sun Tzu appears before the catapult restores.
        raw = struct.pack("<I", 3)
        raw += struct.pack("<6I", 0x8C468E3C, 0, 0x21000001, 8, 40, 22)
        raw += struct.pack("<5I", 0xA1E5A149, 3, 0, 0, 0)
        raw += struct.pack("<4IhhI", 0xF0548BB7, 1024, 0x21000001, 8, 2, 1, 983043)
        fields = plot_event(raw.hex())
        self.assertEqual(fields[0x8C468E3C], (40, 22))
        self.assertEqual(fields[0xF0548BB7], (2, 1, 983043))
        with self.assertRaises(ValueError):
            plot_event(raw.hex() + "00")

    def test_new_unit_keeps_movement_promotion(self):
        ctx = MovementContext({}, [])
        ctx.golden = {}
        ctx.slots = [{}]
        parent = {"owner": 0, "unit": 458757, "type_key": "UNITCOMMAND_UPGRADE"}
        ctx.promotions[0, 458757].add("promotion_commando")
        action = {
            "owner": 0,
            "unit": 4194311,
            "before": {"id": 4194311},
            "tile": {"owner": 0},
            "unit_key": "UNIT_LINE_INFANTRY",
            "name": "finish_moves",
        }
        ctx.action(action, parent)
        self.assertEqual(action.pop("bonuses"), ["promotion_commando"])
        action["name"] = "restore_moves"
        ctx.action(action)
        self.assertEqual(action["bonuses"], ["promotion_commando"])

    def test_patronage(self):
        commanders = Commanders(
            [("GREAT_PERSON_INDIVIDUAL_HANNIBAL_BARCA", "GREAT_PERSON_CLASS_GENERAL")]
        )
        action = {
            "name": "player_operation",
            "type_key": "PATRONIZE_GREAT_PERSON",
            "owner": 5,
            "step": 1649,
            "fields": {"385fc342": 0},
        }
        commanders.action(action)
        commanders.action(
            {
                "name": "finish_moves",
                "owner": 5,
                "step": 1649,
                "unit": 1048583,
                "before": {"type": 9, "x": -9999},
            }
        )
        self.assertEqual(commanders.recruits[5, 1048583], "hannibal_barca")

    def test_recruitment_in_same_update(self):
        commanders = Commanders(
            [("GREAT_PERSON_INDIVIDUAL_HANNIBAL_BARCA", "GREAT_PERSON_CLASS_GENERAL")]
        )
        commanders.action(
            {"owner": 1, "name": "recruit_person", "choice": 0, "step": 937}
        )
        for x, y in [(-9999, -9999), (55, 10)]:
            commanders.action(
                {
                    "owner": 1,
                    "name": "finish_moves",
                    "step": 937,
                    "unit": 2,
                    "before": {"type": 9, "x": x, "y": y},
                }
            )
        catapult = {
            "owner": 1,
            "name": "restore_moves",
            "unit": 9,
            "before": {"type": 38, "x": 55, "y": 12},
        }
        commanders.action(catapult)
        self.assertEqual(catapult["nearby_commanders"], ["hannibal_barca"])
        self.assertTrue(nearby({"x": 73, "y": 0}, {"x": 1, "y": 0}))
        self.assertFalse(nearby({"x": 0, "y": 2}, {"x": 0, "y": 5}))


if __name__ == "__main__":
    unittest.main()
