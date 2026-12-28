"""Run with python3 -B scripts/native/civvis_queue_test.py beside CIVVIS."""

import sys
import unittest

from civvis_queue import ROOT, read_controls

sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT.parent / "CIVVIS" / "tools"))
from native_city_route_replay import FrameBoundary


class QueueInput(unittest.TestCase):
    def setUp(self):
        self.steps = [[(2, 0, "seed"), (2, 1, "switch")]]
        capital = dict(id=4, capital=True, pop=3, producing="UNIT_SETTLER",
                       production_progress=11, production_cost=40, production=5)
        self.events = [
            dict(kind="state", turn=2, frame=0, cities=[dict(capital=False), capital]),
            dict(kind="await", turn=2),
            dict(kind="state", turn=2, frame=1, cities=[
                dict(capital, producing="UNIT_WARRIOR", production_progress=0)
            ]),
            dict(kind="orders_peek_wake", turn=2, frame=1)
        ]
        for event in self.events:
            event["run"] = "example"

    def read(self):
        return read_controls(self.events, FrameBoundary(), "example", self.steps)

    def test_both_polls(self):
        first, second = self.read()[0]
        self.assertEqual((first["production_progress"], second["production_progress"]), (11, 0))

    def test_truncated_poll(self):
        self.events.pop()
        with self.assertRaisesRegex(ValueError, "incomplete state frame"):
            self.read()

    def test_changed_capital(self):
        self.events[2]["cities"][0]["id"] += 1
        with self.assertRaisesRegex(ValueError, "capital changed"):
            self.read()


if __name__ == "__main__":
    unittest.main()
