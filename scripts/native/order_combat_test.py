"""CombatLog uses two paired columns despite its 15-column header."""
from contextlib import redirect_stdout
import io
import struct
import unittest
from unittest.mock import patch

from order_combat import HEADER, compare, native


class Combat(unittest.TestCase):
    def test_later_defender_uses_previous_round(self):
        row = "14, 3, 63, 1:1, 196610:655369, UNIT_WARRIOR, UNIT_SCOUT, 20, 10, 0, 5, 20, 32"
        unit = struct.pack("<II20xii4xI", 28, 655369, 17, 13, 63)
        with patch("order_combat.snapshot_reader", return_value={"after-unit-63-655369.bin": unit}.__getitem__) as read:
            result, = native(iter([HEADER, row.split(", ")]), range(1, 21), [])
            read.assert_called_once_with(13)
        self.assertEqual(result, dict(turn=14, plot=589, damage=[20, 32],
                                      actors=[[3, 2, "UNIT_WARRIOR", 20, 0],
                                              [63, 9, "UNIT_SCOUT", 10, 5]]))

    def test_actual_destination_and_damage_direction(self):
        row = "20, 63, 1, 1:1, 917517:262146, UNIT_BARBARIAN_HORSEMAN, UNIT_WARRIOR, 20, 20, 0, 8, 46, 25"
        orders = ["C6_DUEL_ORDER 97 39 1 unit move 262146 10 13 12 15 11 14"]
        result, = native(iter([HEADER, row.split(", ")]), range(20), orders)
        self.assertEqual(result, dict(turn=20, plot=627, damage=[46, 25],
                                      actors=[[63, 13, "UNIT_BARBARIAN_HORSEMAN", 20, 0],
                                              [1, 2, "UNIT_WARRIOR", 20, 8]]))
        with redirect_stdout(io.StringIO()):
            self.assertTrue(compare([result], [result]))
            for rows in ([], [result, result], [dict(result, plot=626)],
                         [dict(result, damage=[25, 46])], [dict(result, actors=None)]):
                self.assertFalse(compare([result], rows))

    def test_reject_unknown_layout(self):
        with self.assertRaisesRegex(ValueError, "header"):
            list(native(iter([HEADER[:-1]]), [], []))
        with self.assertRaisesRegex(ValueError, "unit vs unit"):
            list(native(iter([HEADER, ["0"] * 15]), [], []))


if __name__ == "__main__":
    unittest.main()
