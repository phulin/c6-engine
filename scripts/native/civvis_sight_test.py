"""Run with python3 -B scripts/native/civvis_sight_test.py beside CIVVIS."""

import sys
import unittest

from civvis_sight import ROOT, opening

sys.path.insert(0, str(ROOT.parent / "CIVVIS" / "tools"))
from native_city_route_replay import FrameBoundary


class SightInput(unittest.TestCase):
    def setUp(self):
        self.events = [
            dict(kind="seat", leader="LEADER_SIMON_BOLIVAR", modes=[]),
            dict(kind="state", turn=1, frame=0, cities=[], policies=[], units=[
                dict(kind="UNIT_WARRIOR", x=1, y=0, promotions=[], embarked=False),
                dict(kind="UNIT_SETTLER", x=2, y=0, promotions=[], embarked=False),
            ]),
            dict(kind="tiles", turn=1, width=60, height=38, chunk=1, plots=[
                dict(x=2, y=0, t="TERRAIN_GRASS_HILLS", f="FEATURE_FOREST", vis=True, o=-1)
            ]),
            dict(kind="tiles_done", turn=1, chunks=1, width=60, height=38),
            dict(kind="await", turn=1),
        ]

    def read(self):
        return opening((dict(e, run="test") for e in self.events), FrameBoundary(), "test")

    def test_observer_order_and_terrain(self):
        frame = self.read()
        self.assertEqual(frame["units"], [[2, 0], [1, 0]])
        self.assertEqual(frame["plots"], [
            dict(x=2, y=0, terrain="Grassland", hills=True, feature="Woods")
        ])

    def test_incomplete_chunk(self):
        self.events.pop(3)
        with self.assertRaisesRegex(ValueError, "unexpected opening"):
            self.read()

    def test_delta(self):
        self.events[2]["delta"] = True
        with self.assertRaisesRegex(ValueError, "full opening chunk"):
            self.read()

    def test_stale_visibility(self):
        self.events[2]["plots"][0]["vis"] = False
        with self.assertRaisesRegex(ValueError, "visible unowned"):
            self.read()


if __name__ == "__main__":
    unittest.main()
