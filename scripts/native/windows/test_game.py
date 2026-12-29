"""Check the ordering of native AI inputs relative to simulated draws."""

import struct
import unittest
from pathlib import Path
from unittest.mock import patch

from game import founding_belief, replay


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
    def test_belief_is_a_collection_index_owned_by_the_founder(self):
        keys = ["BELIEF_CHORAL_MUSIC", "BELIEF_CATHEDRAL"]
        event = {"payload": struct.pack("<I36xi16xi", 3, 1, 4).hex()}
        self.assertEqual(founding_belief(event, 4, keys), keys[1])
        with self.assertRaises(ValueError):
            founding_belief(event, 3, keys)
        with self.assertRaises(ValueError):
            founding_belief(event, 4, keys[:1])
        with self.assertRaises(ValueError):
            founding_belief({"payload": event["payload"][:-2]}, 4, keys)
