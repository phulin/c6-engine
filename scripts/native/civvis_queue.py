#!/usr/bin/env python3
"""Replay recorded XP2 queue edits against c6-sim, without starting a game.

Run python3 scripts/native/civvis_queue.py [--civvis ../CIVVIS].
Only the selected, polled opening frames are read. The longer performance
prefixes end on unpolled states. No history is exported to the repository.
"""

import argparse
import gzip
import json
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]

# The middle edit of each resume control interrupts a paid build. The final
# poll sees it again before the next yield. Other turns (including completion
# of the intervening build) are outside the retention comparison.
CONTROLS = {
    "eval/2026-10-26-released-queue-keeps-paid-work/native-events.jsonl.gz": (
        "civvis-20261026T021028Z",
        [
            [(6, 0, "seed"), (6, 1, "switch"), (10, 1, "resume")],
            [(18, 0, "seed"), (19, 0, "yield"), (20, 0, "yield"),
             (20, 1, "switch"), (21, 0, "yield")],
        ],
    ),
    "performance/2026-10-15-native-base-world-cost.input.events.jsonl.gz": (
        "civvis-20261015T120650Z",
        [[(6, 0, "seed"), (7, 0, "switch_yield"), (9, 1, "resume")]],
    ),
    # A verified REMOVE_FEATURE accompanies this switch. Compare only
    # retained Monument work, excluding the new Settler's harvest credit.
    "performance/2026-10-16-religious-safety.input.jsonl.gz": (
        "civvis-20261016T153719Z",
        [[(8, 0, "seed"), (8, 1, "interrupt"), (13, 1, "resume")]],
    ),
}


def read_controls(events, boundary, run, controls):
    wanted = {(t, f) for steps in controls for t, f, _ in steps}
    frames = {}
    city_id = None
    state = None
    for event in events:
        if event.get("run") != run:
            raise ValueError(f"{run}: unexpected run {event.get('run')}")
        if event["kind"] == "state":
            state = event
        key = boundary.observe(event)
        if key is None:
            continue
        if key in frames:
            raise ValueError(f"{run}: duplicate frame {key}")
        if key not in wanted:
            continue
        city, = (c for c in state["cities"] if c["capital"])
        if city_id is None:
            city_id = city["id"]
        if city["id"] != city_id:
            raise ValueError(f"{run}: capital changed at {key}")
        frames[key] = {field: city[field] for field in (
            "producing", "production_progress", "production_cost", "production", "pop"
        )}
        if len(frames) == len(wanted):
            break
    boundary.finish()
    if missing := wanted - frames.keys():
        raise ValueError(f"{run}: missing polls {sorted(missing)}")
    return [
        [dict(run=run, turn=t, frame=f, action=action, **frames[t, f])
         for t, f, action in steps]
        for steps in controls
    ]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--civvis", type=Path, default=ROOT.parent / "CIVVIS")
    repo = parser.parse_args().civvis.resolve()
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(repo / "tools"))
    from native_city_route_replay import FrameBoundary

    cases = []
    for filename, (run, controls) in CONTROLS.items():
        with gzip.open(repo / "docs" / filename, "rt", encoding="utf-8") as stream:
            cases.extend(read_controls(map(json.loads, stream), FrameBoundary(), run, controls))
    subprocess.run(
        ["cargo", "nextest", "run", "--locked", "-p", "c6-sim", "--lib",
         "--run-ignored", "only", "--no-capture", "civvis_queue::recorded"],
        cwd=ROOT, check=True, env=dict(os.environ, CIVVIS_QUEUE=json.dumps(cases)),
    )


if __name__ == "__main__":
    main()
