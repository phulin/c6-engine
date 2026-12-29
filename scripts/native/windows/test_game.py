"""Check the ordering of native AI inputs relative to simulated draws."""

import struct
import unittest
from pathlib import Path
from unittest.mock import patch

from game import canceled_order, selected_belief, replay


class CanceledOrders(unittest.TestCase):
    def test_roman_fort_order_deactivation(self):
        # Standard 43, 233682. Build Improvement uses the operation hash,
        # independent of the specific improvement named in the request.
        ref = bytes.fromhex("b78b54f0000400000100002108000000")
        payload = bytes(60) + struct.pack("<I", 0x1D60E778) + ref
        row = dict(event_index=233682, step=1316, turn=74)
        row["payload"] = (payload + struct.pack("<HHI", 2, 1, 1114114)).hex()
        cancel = canceled_order(row)
        self.assertEqual(cancel["name"], "cancel_build_improvement")
        self.assertEqual((cancel["owner"], cancel["unit"]), (2, 1114114))

    def test_swap_deactivation_preserves_the_unit_reference(self):
        # Standard 46, 235681. The operation hash precedes the unit reference.
        ref = bytes.fromhex("b78b54f0000400000100002108000000")
        payload = bytes(60) + struct.pack("<I", 0x7FA205D1) + ref
        row = dict(event_index=9, step=4, turn=3)
        row["payload"] = (payload + struct.pack("<HHI", 5, 1, 983041)).hex()
        self.assertEqual(
            canceled_order(row),
            dict(kind="action", name="cancel_swap", owner=5, unit=983041,
                 event_index=9, step=4, turn=3),
        )
        row["payload"] = (payload + struct.pack("<HHI", 5, 2, 983041)).hex()
        with self.assertRaises(ValueError):
            canceled_order(row)


class CivicVotes(unittest.TestCase):
    def test_activation_and_unit_discovery(self):
        rows = [
            dict(event_index=1, kind="frame", random=[0, 0]),
            dict(event_index=2, kind="action", name="activate", step=1),
            dict(event_index=5, kind="action", name="unit_operation", before={}),
            dict(event_index=7, kind="result"),
        ]
        draws = [
            (3, 0, 0, 3, "418a51"),  # Opening civic vote
            (4, 12345, 1, 1, "11c73b"),  # Border growth
            (6, 3554416254, 2, 3, "418a51"),  # Inspiration during movement
        ]
        with patch("game.prepare", return_value=rows), patch("game.random_calls", return_value=draws):
            _, activation, order, result = replay(Path())
        self.assertEqual(activation["choices"], [[3, 0, 0, 3]])
        self.assertNotIn("choices", order)
        self.assertEqual(order["calls"], 2)
        self.assertEqual(result["choices"], [[6, 3554416254, 2, 3]])
        self.assertEqual(result["calls"], 3)


class ReligionChoices(unittest.TestCase):
    def test_religion_choice_during_prophet_operation(self):
        for draws in ([], [(4, 0, 0, 9, "4eead9")]):
            rows = [
                dict(event_index=1, kind="frame", random=[0, 0]),
                dict(event_index=2, kind="action", name="unit_operation", before={}),
                dict(event_index=4, kind="action", name="found_religion", choice=4),
                dict(event_index=5, kind="result"),
            ]
            with patch("game.prepare", return_value=rows), patch("game.random_calls", return_value=draws):
                _, operation, founding, result = replay(Path())
            self.assertEqual(operation["calls"], 0)
            self.assertNotIn("choices", operation)
            self.assertEqual(founding.get("choices", []), [[4, 0, 0, 9]] if draws else [])
            self.assertNotIn("choices", result)
            self.assertEqual(result["calls"], len(draws))

    def test_belief_is_a_collection_index_owned_by_the_founder(self):
        keys = ["BELIEF_CHORAL_MUSIC", "BELIEF_CATHEDRAL"]
        event = {"payload": struct.pack("<I36xi16xi", 3, 1, 4).hex()}
        self.assertEqual(selected_belief(event, 4, keys), keys[1])
        with self.assertRaises(ValueError):
            selected_belief(event, 3, keys)
        with self.assertRaises(ValueError):
            selected_belief(event, 4, keys[:1])
        with self.assertRaises(ValueError):
            selected_belief({"payload": event["payload"][:-2]}, 4, keys)
