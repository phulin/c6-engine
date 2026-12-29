"""Check the ordering of native AI inputs relative to simulated draws."""

import unittest
from pathlib import Path
from unittest.mock import patch

from game import replay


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
