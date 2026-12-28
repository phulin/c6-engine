#!/usr/bin/env python3
"""Stage the README Duel in a private Linux XP2 arena clone and capture its opening.

Usage: python3 scripts/native/launch_duel.py --work ../c6-replay --all-dlc --tag first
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
from uuid import UUID
from xml.etree import ElementTree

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
        ("{2,2,2,2,2,1,2,2,0,0}", "{2,2,2,2,2,2,2,4,0,6}"),
    ):
        if native.count(old) != 1:
            raise ValueError(f"unexpected native Duel fixture for {old}")
        native = native.replace(old, new)
    for old, new in (
        ("start=1,", "start=2,"),
        ("city_states=0", "city_states=2"),
        ("MAP_MAX_MAJOR_PLAYERS=2", "MAP_MAX_MAJOR_PLAYERS=4"),
        ("MAP_MAX_MINOR_PLAYERS=0", "MAP_MAX_MINOR_PLAYERS=6"),
    ):
        if profile.count(old) != 1:
            raise ValueError(f"unexpected Duel profile for {old}")
        profile = profile.replace(old, new)
    return native, profile


# No scenario, game-mode or cosmetic packages.
PACKS = (
    "australia", "aztec_montezuma", "babylon", "byzantium_gaul", "catherinedemedici",
    "ethiopia", "expansion1", "expansion2", "grancolombia_maya", "indonesia_khmer",
    "kublaikhan_vietnam", "macedonia_persia", "nubia_amanitore", "poland_jadwiga",
    "portugal", "teddyroosevelt", "vikingslandmarks",
)


def packages(assets):
    ids = {}
    for pack in PACKS:
        descriptor, = (assets / "DLC" / pack).glob("*.modinfo")
        root = ElementTree.parse(descriptor).getroot()
        guid = root.attrib["id"]
        if (str(UUID(guid)) != guid.lower() or root.get("version") != "1"
                or guid.lower() in ids):
            raise ValueError(f"invalid package descriptor {descriptor}")
        ids[guid.lower()] = guid
    return sorted(ids.values())


def select_content(source, ids):
    # Preserve the fixture's empty-selection check and original handle lookup,
    # AddEnabledMod, AddRequiredMod and ID readback for each selected package.
    start = source.index("    _Alignas(16) unsigned char id")
    end = source.index("    return 0;", start)
    block = source[start:end]
    for old, new, count in (
        ("GUID", "packages[i]", 4),
        ("_id(game,0)", "_id(game,i)", 2),
        ("_count(game)!=1", "_count(game)!=i+1", 2),
        ("enabled 1 required 1", "enabled %u required %u", 1),
        (",packages[i],handle);", ",i+1,i+1,packages[i],handle);", 1),
    ):
        if block.count(old) != count:
            raise ValueError(f"unexpected content fixture for {old}")
        block = block.replace(old, new)
    values = ",".join(f'"{guid}"' for guid in ids)
    return (source[:start] + "    const char *packages[]={" + values + "};\n"
            + "    for(unsigned i=0;i<sizeof packages/sizeof packages[0];++i){\n"
            + block + "    }\n" + source[end:])


def stage(work, siblings, all_dlc):
    arena = work
    reuse = arena.exists()
    if reuse:
        if arena.is_symlink() or not (arena / ".git").is_dir():
            raise ValueError("expected private arena checkout")
        parent = subprocess.check_output(
            ["git", "rev-parse", "HEAD^"], cwd=arena, text=True
        ).strip()
        if parent != ARENA:
            raise ValueError("unexpected private arena revision")
    else:
        arena.mkdir(mode=0o700)
        subprocess.run(["git", "clone", "--local", "--no-hardlinks", "--no-checkout",
                        siblings / "c6-native-arena", arena], check=True)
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
    runner = "tools/benchmark.py"
    benchmark = subprocess.check_output(["git", "show", f"{ARENA}:{runner}"],
                                        cwd=arena, text=True)
    if all_dlc:
        ids = packages(siblings / "c6-assets-linux")
        source += "\n\n" + inspect.getsource(select_content)
        anchor = "    fixture_c.write_text(native_text)"
        if benchmark.count(anchor) != 1:
            raise ValueError("unexpected arena configuration hook")
        benchmark = benchmark.replace(anchor, anchor + """
    from scenario_configuration import select_content
    content = private / 'native/linux/new_game_content.c'
    content.write_text(select_content(content.read_text(), """ + repr(ids) + """))
""")
    if not reuse:
        (arena / helper).write_text(source)
        (arena / runner).write_text(benchmark)
        subprocess.run(["git", "-c", "user.name=c6-engine fixture",
                        "-c", "user.email=fixture@localhost", "commit", "-m",
                        "Configure the c6-engine README Duel", "--", helper, runner],
                       cwd=arena, check=True)
    elif (arena / helper).read_text() != source or (arena / runner).read_text() != benchmark:
        raise ValueError("Duel configuration changed, use a fresh directory")
    subprocess.run(["git", "diff", "--exit-code", "--quiet", "HEAD"], cwd=arena, check=True)
    return arena


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work", type=Path, required=True, help="private clone beside c6-native-arena")
    parser.add_argument("--tag", default="opening")
    parser.add_argument("--rounds", type=int, default=1)
    parser.add_argument("--prepare-only", action="store_true")
    parser.add_argument("--all-dlc", action="store_true",
                        help="request the installed standard XP2 civilization and city-state packs")
    parser.add_argument("--build-cache", choices=("off", "ccache"), default="off")
    parser.add_argument("--snapshot", action="store_true")
    parser.add_argument("--trace-rng", action="store_true")
    args = parser.parse_args()
    if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_-]*", args.tag):
        parser.error("use letters, digits, underscores and hyphens in the tag")
    siblings = Path(__file__).resolve().parents[3]
    if args.work.is_symlink() or args.work.resolve().parent != siblings:
        parser.error("choose a new sibling directory beside c6-native-arena for native host discovery")
    arena = stage(args.work.resolve(), siblings, args.all_dlc)
    tools = arena / "target/build-tools"
    local = siblings / "c6-native-arena/target/build-tools"
    if args.build_cache == "ccache" and not tools.exists() and local.is_dir():
        tools.parent.mkdir(exist_ok=True)
        tools.symlink_to(local)
    output = arena / "artifacts" / args.tag
    command = [sys.executable, "tools/benchmark.py", "--rounds", str(args.rounds),
               "--build-cache", args.build_cache, "--policy-seed", "1", "--start-era", "ERA_ANCIENT", "--output", output]
    for flag in ("prepare_only", "snapshot", "trace_rng"):
        if getattr(args, flag):
            command.append("--" + flag.replace("_", "-"))
    print(output, flush=True)
    return subprocess.call(command, cwd=arena, env=dict(os.environ, C6_ARENA_NATIVE_NPC_AI="1"))


if __name__ == "__main__":
    sys.exit(main())
