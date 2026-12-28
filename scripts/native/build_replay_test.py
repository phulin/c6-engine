import contextlib
import io
import json
import struct
import unittest

import build_replay as builds


def numbers(*values):
    return struct.pack(f"<{len(values)}i", *values)


class Production(unittest.TestCase):
    def test_queue_with_suspended_work_and_overflow(self):
        read = builds.city_reader([("UNIT_BUILDER", 11)],
                                 [("BUILDING_MONUMENT", 12), ("BUILDING_PALACE", 13)],
                                 [("PROJECT_TEST", 14)])
        order = numbers(16, 1, 88, 2, 88, 0, 0, 11, 0, 0, -9999, -9999)
        progress = (numbers(2, 12, 640, 13, 0) + struct.pack("<iihih", 2, 12, 516, 13, -1)
                    + numbers(1, 11, 0))
        held = (numbers(640, 0, 0, 1, 11, 0, 1, 14, 256) + bytes(17)
                + struct.pack("<iihih", 2, 12, -1, 13, 516))
        data = order + bytes(848) + progress + held
        self.assertEqual(read(data), {"queue": ["UNIT_BUILDER"],
                                     "progress": {"BUILDING_MONUMENT": 16000},
                                     "overflow": 16000, "buildings": ["BUILDING_PALACE"]})
        self.assertIsNone(read(b""))
        for invalid in [data + data, data[:-1], data.replace(numbers(11), numbers(19), 1)]:
            with self.assertRaises(ValueError):
                read(invalid)

    def test_completion_with_bonus_and_no_overflow(self):
        # A 9-point Builder credit reaches 54 but the city only produced
        # three unmodified points, short of the five remaining.
        row = [8, 3, 9*6400, "UNIT_BUILDER", 54*6400, 5000, 0, True]
        self.assertEqual(builds.credit(row), (8, 3, "9.0", "UNIT_BUILDER", "54.0", 5000, "0.0", True))

    def test_rejects_wrong_timing_partial_and_sub_display_progress(self):
        rows = [[2, seat, 16000, "BUILDING_MONUMENT", 16000, 6000, 0, False] for seat in (2, 3)]
        expected = list(map(builds.credit, rows))
        state = {"queue": [], "progress": {"BUILDING_MONUMENT": 16000},
                 "overflow": 0, "buildings": ["BUILDING_PALACE"]}
        credits = ["C6_CREDIT " + json.dumps(row) for row in rows]
        rounds = ["C6_BUILDS [1,[]]", "C6_BUILDS " + json.dumps([2, [dict(state, owner=2)]])]

        def compare(lines):
            with contextlib.redirect_stdout(io.StringIO()):
                return builds.compare(expected, {2: {2: state}}, lines)

        self.assertTrue(compare(credits + rounds))
        self.assertFalse(compare(credits[::-1] + rounds))
        self.assertFalse(compare(credits + rounds[:1]))
        self.assertFalse(compare(credits + rounds + rounds))
        state["progress"]["BUILDING_MONUMENT"] += 25
        self.assertFalse(compare(credits + rounds))


if __name__ == "__main__":
    unittest.main()
