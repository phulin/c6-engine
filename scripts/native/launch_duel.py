#!/usr/bin/env python3
"""Stage the README Duel in a private Linux XP2 arena clone and capture its opening.

Usage: python3 scripts/native/launch_duel.py /tmp/duel --tag first
Use --prepare-only for admission without running the game. Reuse the same
directory with a fresh tag for another capture. Keep the directory private,
including the clone's captures/ store which backs links in artifacts/<tag>/.
"""
import argparse
import inspect
import os
from pathlib import Path
import re
import subprocess
import sys

ARENA = "553d05c578db56acc322a557d519c5bb8af6f92c"


def duel_overlay(native, profile):
    """Update startup inputs, native diagnostics and hashed scenario together."""
    # The pinned fixture uses the sync seed in BOTH the config and the
    # InitializeSyncRandomSeed call. Its policy seed is unrelated.
    for old, new, occurrences in (
        ("591941", "1", 4),
        ("917431", "1", 3),
        ("LEADER_T_ROOSEVELT", "LEADER_TRAJAN", 1),
        ("CIVILIZATION_AMERICA", "CIVILIZATION_ROME", 1),
        ("LEADER_HOJO", "LEADER_QIN", 1),
        ("CIVILIZATION_JAPAN", "CIVILIZATION_CHINA", 1),
    ):
        if native.count(old) != occurrences or profile.count(old) != 1:
            raise ValueError(f"unexpected Duel fixture occurrences of {old}")
        native = native.replace(old, new)
        profile = profile.replace(old, new)

    # GameCore's CITY_STATE_COUNT resolver draws the two participants.
    # Map bounds are the Min/MaxPlayers and Min/MaxCityStates of MAPSIZE_DUEL.
    for old, new in (
        ('hash("CITY_STATE_COUNT"),0', 'hash("CITY_STATE_COUNT"),2'),
        ("citystates 0", "citystates 2"),
        ("{2,2,2,2,2,1,2,2,0,0}", "{2,2,2,2,2,1,2,4,0,6}"),
    ):
        if native.count(old) != 1:
            raise ValueError(f"unexpected native Duel fixture for {old}")
        native = native.replace(old, new)
    for old, new in (
        ("city_states=0", "city_states=2"),
        ("MAP_MAX_MAJOR_PLAYERS=2", "MAP_MAX_MAJOR_PLAYERS=4"),
        ("MAP_MAX_MINOR_PLAYERS=0", "MAP_MAX_MINOR_PLAYERS=6"),
    ):
        if profile.count(old) != 1:
            raise ValueError(f"unexpected Duel profile for {old}")
        profile = profile.replace(old, new)
    return native, profile


def stage(work, siblings):
    arena = work / "c6-native-arena"
    if arena.exists():
        if arena.is_symlink() or not (arena / ".git").is_dir():
            raise ValueError("expected private arena checkout")
        parent = subprocess.check_output(
            ["git", "rev-parse", "HEAD^"], cwd=arena, text=True
        ).strip()
        if parent != ARENA:
            raise ValueError("unexpected private arena revision")
    else:
        work.mkdir(parents=True, exist_ok=True)
        for name in ("c6", "c6-re", "c6-ghidra", "c6-assets-linux"):
            (work / name).symlink_to((siblings / name).resolve(strict=True))
        subprocess.run(["git", "clone", "--local", "--no-hardlinks", "--no-checkout",
                        siblings / arena.name, arena], check=True)
        subprocess.run(["git", "checkout", "--detach", ARENA], cwd=arena, check=True)

    # Use the arena's staging step, before fixture compilation and configuration
    # hashing. The arena checks the modified helper against its own HEAD.
    helper = "tools/scenario_configuration.py"
    source = subprocess.check_output(["git", "show", f"{ARENA}:{helper}"],
                                     cwd=arena, text=True)
    anchor = "        return native_text, profile_text"
    if source.count(anchor) != 1:
        raise ValueError("unexpected arena scenario hook")
    source = source.replace(anchor, "        return duel_overlay(native_text, profile_text)")
    source += "\n\n" + inspect.getsource(duel_overlay)
    if subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=arena, text=True).strip() == ARENA:
        (arena / helper).write_text(source)
        subprocess.run(["git", "-c", "user.name=c6-engine fixture",
                        "-c", "user.email=fixture@localhost", "commit", "-m",
                        "Configure the c6-engine README Duel", "--", helper], cwd=arena, check=True)
    elif (arena / helper).read_text() != source:
        raise ValueError("Duel configuration changed, use a fresh directory")
    return arena


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("work", type=Path)
    parser.add_argument("--tag", default="opening")
    parser.add_argument("--rounds", type=int, default=1)
    parser.add_argument("--prepare-only", action="store_true")
    parser.add_argument("--snapshot", action="store_true")
    parser.add_argument("--trace-rng", action="store_true")
    args = parser.parse_args()
    if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_-]*", args.tag):
        parser.error("use letters, digits, underscores and hyphens in the tag")
    arena = stage(args.work.resolve(), Path(__file__).resolve().parents[3])
    output = arena / "artifacts" / args.tag
    command = [sys.executable, "tools/benchmark.py", "--rounds", str(args.rounds),
               "--policy-seed", "1", "--start-era", "ERA_ANCIENT", "--output", output]
    for flag in ("prepare_only", "snapshot", "trace_rng"):
        if getattr(args, flag):
            command.append("--" + flag.replace("_", "-"))
    print(output, flush=True)
    return subprocess.call(command, cwd=arena, env=dict(os.environ, C6_ARENA_NATIVE_NPC_AI="1"))


if __name__ == "__main__":
    sys.exit(main())
