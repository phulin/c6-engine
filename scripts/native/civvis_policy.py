#!/usr/bin/env python3
"""Replay Standard Chiefdom policy polls with python3 scripts/native/civvis_policy.py."""

import argparse
import gzip
import json
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]


def polls(stream, boundary, run):
    frames = []
    for event in map(json.loads, stream):
        if event["run"] != run:
            raise ValueError(f"mixed run in {run}")
        if event["kind"] == "state":
            state = event
        if boundary.observe(event) is None:
            continue
        if (state["government"] != "GOVERNMENT_CHIEFDOM"
                or state["policy_change"]["currency"] != "gold"
                or state["golden_age"] or state["heroic_golden_age"]):
            raise ValueError(f"unexpected rules at {run} turn {state['turn']}")
        frames.append({key: state[key] for key in (
            "turn", "frame", "policy_change", "policy_slots", "available_policies",
            "policies", "techs", "civics", "world_era", "dark_age",
        )})
    boundary.finish()
    return frames


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--civvis", type=Path, default=ROOT.parent / "CIVVIS")
    repo = parser.parse_args().civvis.resolve()
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(repo / "tools"))
    from native_city_route_replay import FrameBoundary

    cases = []
    for name, run in [
        ("native-policy-window", "civvis-20261104T183134Z"),
        ("policy-change-lock", "civvis-20261104T174321Z"),
    ]:
        path = repo / "docs/eval" / f"2026-11-04-{name}.native-before.jsonl.gz"
        with gzip.open(path, "rt", encoding="utf-8") as stream:
            cases.append(polls(stream, FrameBoundary(), run))
    subprocess.run(
        ["cargo", "nextest", "run", "--locked", "-p", "c6-sim", "--lib",
         "--run-ignored", "only", "--no-capture", "civvis_policy::recorded"],
        cwd=ROOT, check=True, env=dict(os.environ, CIVVIS_POLICY=json.dumps(cases)),
    )


if __name__ == "__main__":
    main()
