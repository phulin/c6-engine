#!/usr/bin/env python3
"""Check opening Settler + Warrior sight in the three recorded XP2 controls."""

import argparse
import gzip
import json
import os
from pathlib import Path
import subprocess
import sys

sys.dont_write_bytecode = True
from civvis_queue import ROOT, CONTROLS

FEATURE = {
    None: "None",
    "FEATURE_FOREST": "Woods",
    "FEATURE_JUNGLE": "Rainforest",
    "FEATURE_MARSH": "Marsh",
    "FEATURE_REEF": "Reef",
    "FEATURE_FLOODPLAINS_PLAINS": "Floodplains",
    "FEATURE_FLOODPLAINS_GRASSLAND": "Floodplains",
}
TERRAIN = {
    "TERRAIN_GRASS": "Grassland",
    "TERRAIN_PLAINS": "Plains",
    "TERRAIN_DESERT": "Desert",
    "TERRAIN_COAST": "Coast",
    "TERRAIN_GRASS_MOUNTAIN": "Mountain",
}


def opening(events, boundary, run):
    seat = state = tiles = None
    complete = False
    for event in events:
        if event.get("run") != run:
            raise ValueError(f"{run}: mixed histories")
        kind = event["kind"]
        if kind == "seat":
            seat = event
        if kind == "state":
            state = event
        if kind == "tiles":
            if (tiles or not state or event["turn"] != 1 or event.get("frame", 0)
                    or event.get("delta") or event["chunk"] != 1):
                raise ValueError(f"{run}: expected one full opening chunk")
            tiles = event
        if kind == "tiles_done":
            if (complete or not tiles or event["chunks"] != 1 or event["turn"] != 1
                    or event.get("frame", 0) or event["width"] != tiles["width"]
                    or event["height"] != tiles["height"]):
                raise ValueError(f"{run}: invalid opening footer")
            complete = True
        key = boundary.observe(event)
        if key is not None:
            break
    else:
        raise ValueError(f"{run}: missing first poll")
    boundary.finish()
    if (key != (1, 0) or not complete or not seat
            or seat["leader"] != "LEADER_SIMON_BOLIVAR"
            or seat["modes"] or state["cities"] or state["policies"]):
        raise ValueError(f"{run}: unexpected opening")
    units = sorted(state["units"], key=lambda u: u["kind"])
    if ([u["kind"] for u in units] != ["UNIT_SETTLER", "UNIT_WARRIOR"]
            or any(u["promotions"] or u["embarked"] for u in units)):
        raise ValueError(f"{run}: unexpected sight sources")
    plots = []
    for p in tiles["plots"]:
        if p["vis"] is not True or p["o"] != -1:
            raise ValueError(f"{run}: expected visible unowned plots")
        terrain = p["t"]
        plots.append(dict(x=p["x"], y=p["y"], hills=terrain.endswith("_HILLS"),
                          terrain=TERRAIN[terrain.removesuffix("_HILLS")],
                          feature=FEATURE[p.get("f")]))
    return dict(run=run, width=tiles["width"], height=tiles["height"],
                units=[[u["x"], u["y"]] for u in units], plots=plots)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--civvis", type=Path, default=ROOT.parent / "CIVVIS")
    repo = parser.parse_args().civvis.resolve()
    sys.path.insert(0, str(repo / "tools"))
    from native_city_route_replay import FrameBoundary

    cases = []
    for filename, (run, _) in CONTROLS.items():
        with gzip.open(repo / "docs" / filename, "rt", encoding="utf-8") as stream:
            cases.append(opening(map(json.loads, stream), FrameBoundary(), run))
    subprocess.run(
        ["cargo", "nextest", "run", "--locked", "-p", "c6-sim", "--lib",
         "--run-ignored", "only", "--no-capture", "civvis_sight::recorded"],
        cwd=ROOT, check=True, env=dict(os.environ, CIVVIS_SIGHT=json.dumps(cases)),
    )


if __name__ == "__main__":
    main()
