"""Check the four README Duel participants in seat order.

Capture with launch_duel.py --all-dlc --trace-identities, then run
python3 scripts/native/identity_replay.py /path/to/artifacts/TAG/runtime.json
Only the simulator's default count-based city-state draw is accepted.
"""
import argparse
import json
from pathlib import Path
import subprocess

from map_replay import OPTIONS, ROOT


def participants(runtime):
    scenario = runtime["configuration"]["new_game_fixture"]["scenario"]
    expected = dict(map_script="Pangaea.lua", map_size="MAPSIZE_DUEL", ruleset="RULESET_EXPANSION_2",
                    speed="GAMESPEED_STANDARD", handicap="DIFFICULTY_PRINCE", era="ERA_ANCIENT",
                    start_turn=0, sync_seed=1, map_seed=1, city_states=2)
    slots = [(s["owner"], s["team"], s["leader"]) for s in scenario["slots"]]
    if (any(scenario[k] != v for k, v in expected.items())
            or slots != [(0, 0, "LEADER_TRAJAN"), (1, 1, "LEADER_QIN")]
            or any(scenario["map_parameters"][k] != 2 for k in OPTIONS)):
        raise ValueError("expected the seed-one README Duel with two automatic city-states")

    names = [None] * 4
    for line in runtime["stderr"].splitlines():
        if not line.startswith("C6_DUEL_CIV "):
            continue
        _, index, _, name = line.split()
        seat = int(index)
        if seat in range(4):
            if names[seat] is not None:
                raise ValueError(f"duplicate civilization for slot {seat}")
            names[seat] = name
    if None in names:
        raise ValueError("incomplete civilization readback, capture with --trace-identities")
    return names


def compare(runtime):
    native = participants(runtime)
    # The map adapter returns only minor identities. Major civilizations are
    # fixed by the two leader inputs. Never feed observed seats into generation.
    setup = dict(seed=1, map_seed=1, leaders=["Trajan", "QinShiHuang"], city_states=2,
                 seats=[], installed=True, pool=[True]*3, wonders=[], resources=[],
                 options=[2]*len(OPTIONS))
    command = ["cargo", "run", "--quiet", "-p", "c6-sim", "--example", "map_replay"]
    sim = json.loads(subprocess.check_output(command, input=json.dumps(setup), text=True, cwd=ROOT))
    expected = ["CIVILIZATION_ROME", "CIVILIZATION_CHINA"]
    expected.extend("CIVILIZATION_" + city.upper() for city in sim["city_states"])
    print("native", *native)
    print("sim   ", *expected)
    return native == expected


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runtime", type=Path)
    args = parser.parse_args()
    try:
        ok = compare(json.loads(args.runtime.read_text()))
    except ValueError as error:
        parser.error(str(error))
    raise SystemExit(0 if ok else 1)
