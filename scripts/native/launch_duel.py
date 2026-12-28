#!/usr/bin/env python3
"""Stage the README Duel in a private Linux XP2 arena clone and capture its opening.

Usage: python3 scripts/native/launch_duel.py --work ../c6-replay --all-dlc --tag first
Add --trace-identities for identity_replay.py. This can be combined with --trace-opening.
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


def opening_trace(arena):
    # Native preparation installs the optional observer before LinuxPre.
    # Enable it at installation and select synchronous GameCore draws so
    # map generation cannot exhaust the arena's bounded observation buffer.
    result = {}
    for name, anchor, replacement in (
        ("native/arena.c", "status=c6_rng_trace_install?c6_rng_trace_install(module):197;",
         "status=c6_rng_trace_install?c6_rng_trace_install(module):197;\n"
         "        if(!status&&c6_rng_trace_start)c6_rng_trace_start();"),
        ("native/rng_trace.c", "if(!atomic_load(&enabled))return body(object,bound,log);",
         "if(!atomic_load(&enabled)||!state_of(object).sync)return body(object,bound,log);"),
    ):
        source = subprocess.check_output(["git", "show", f"{ARENA}:{name}"],
                                         cwd=arena, text=True)
        if source.count(anchor) != 1:
            raise ValueError(f"unexpected arena RNG observer in {name}")
        result[name] = source.replace(anchor, replacement)
    return result


def identity_readback(benchmark):
    # Read the resolved configuration after LinuxPost under the startup lock.
    # Keep the tested capture format, including nonparticipating hidden slots.
    declarations = """    void *(*ctx_lookup)(void), *(*get_config)(void*), *(*get_slot)(void*,unsigned);
    unsigned (*get_civ)(void*);
    const char *(*get_civ_name)(void*,bool);
    CORE(ctx_lookup,"_ZN8GameCore7Context7Globals10GetContextEv");
    CORE(get_config,"_ZN8GameCore7Context8Instance16GetConfigurationEv");
    CORE(get_slot,"_ZNK8GameCore13Configuration4Game8Instance22GetPlayerConfigurationEj");
    CORE(get_civ,"_ZNK8GameCore13Configuration6Player8Instance21GetCivilizationTypeIDEv");
    CORE(get_civ_name,"_ZNK8GameCore13Configuration6Player8Instance23GetCivilizationTypeNameEb");
"""
    readback = r"""
        if(success){ lock(control); void *ctx=ctx_lookup();
        void *configuration=ctx?get_config(ctx):NULL;
        for(unsigned slot=0;configuration&&slot<64;++slot){
            void *pc=get_slot(configuration,slot);
            if(pc){
                const char *name=get_civ_name(pc,false);
                fprintf(stderr,"C6_DUEL_CIV %u %u %s\n",slot,get_civ(pc),name?name:"none");
            }
        }
unlock(control); } """
    hook = "def native_startup_overlay(text):\n"
    if benchmark.count(hook) != 1:
        raise ValueError("unexpected arena startup hook")
    shutdown = '    CORE(shutdown,"_ZN8GameCore7Exports7Context12ShutdownGameEv");'
    output = 'FILE *out=success?fopen(path,"wx"):NULL;'
    for anchor, replacement in ((shutdown, shutdown + "\n" + declarations),
                                (output, readback + output)):
        hook += f"    text = replace_once(text, {anchor!r}, {replacement!r})\n"
    return benchmark.replace("def native_startup_overlay(text):\n", hook)


def capital_selection(source):
    """Override only the first unit pick in each opening half, after policy RNG."""
    hooks = (
        ("static int research(int owner,int kind) {", "static bool duel_found_pending;\n"),
        ("crash_context(half,1,updates);", "duel_found_pending=half<2;\n        "),
        ("struct candidate c=all[selected];", """
    if(duel_found_pending){
        duel_found_pending=false;
        unsigned i=0;
        while(i<used && strcmp(options[i].name,"found_city")!=0)++i;
        if(i==used){
            fprintf(stderr,"C6_DUEL missing legal found_city for owner %d\\n",owner);
            api.release(ops);policy_end(t);return 298;
        }
        selected=i;
    }
    """),
    )
    for anchor, before in hooks:
        if source.count(anchor) != 1:
            raise ValueError(f"unexpected arena capital hook for {anchor}")
        source = source.replace(anchor, before + anchor)
    return source


def order_trace(source, opening):
    """Log bounded submissions after the arena's existing success checks.

    C6_DUEL_ORDER seq half owner kind name actor ox oy x y actual_x actual_y
    Policy orders use actor for the zero-based native slot.
    Coordinates are native, with -1 for absent fields. A move's physical
    endpoint may differ from the target. With opening tracing, C6_DUEL_RNG
    gives [before, after) row offsets per sequence. C6_DUEL_BOUNDARY gives
    the offset after controller updates for the indicated half.
    """
    logger = ("""extern unsigned duel_rng_count(void);
""" if opening else """unsigned duel_rng_count(void) { return 0; }
""") + r"""
static unsigned duel_seq, duel_half;
void duel_order(unsigned before, int owner, const char *kind, const char *name,
                       long long actor, int ox, int oy, int x, int y, int ax, int ay) {
    if(owner != 0 && owner != 1) return;
    fprintf(stderr,"C6_DUEL_ORDER %u %u %d %s %s %lld %d %d %d %d %d %d\n",
            duel_seq,duel_half,owner,kind,name,actor,ox,oy,x,y,ax,ay);
"""
    if opening:
        logger += r'    fprintf(stderr,"C6_DUEL_RNG %u %u %u\n",duel_seq,before,duel_rng_count());'
    else:
        logger += "    (void)before;"
    logger += "\n    ++duel_seq;\n}\n"
    marker = "unsigned duel_before=duel_rng_count();\n    "
    hooks = [
        ("static int research(int owner,int kind) {", logger, ""),
        ("crash_context(half,1,updates);", "duel_half=half;\n        ", ""),
        ("int previous=perf_select(1),token=function_enter(C6_P_NATIVE);struct clock_pair start=now();select[kind]",
         marker, ""),
        ("return current[kind](component)==chosen?0:298;",
         """if(current[kind](component)!=chosen)return 298;
    duel_order(duel_before,owner,kind?"civic":"research",options[selected].name,-1,-1,-1,-1,-1,-1,-1);
    return 0;""", None),
        ("int kind=legal[chosen],index=indices[chosen];", marker, ""),
        ("if(!selected){return 298;}++choices;", "", """
        duel_order(duel_before,owner,"production",options[chosen].name,-1,-1,-1,
                   options[chosen].x,options[chosen].y,-1,-1);"""),
        ("struct candidate c=all[selected];", "", "\n    " + marker.rstrip()),
        ("    last->c=c;last->ordinal=actions;", """
    if(!c.extended){
        bool moving=c.hash==UINT32_C(0x580f2f68);
        int ox=c.origin_known?c.origin[0]:-1, oy=c.origin_known?c.origin[1]:-1;
        bool target=moving||c.hash==UINT32_C(0x5733ac6c);
        duel_order(duel_before,owner,"unit",options[selected].name,c.id,ox,oy,
                   target?c.xy[0]:ox,target?c.xy[1]:oy,
                   moving?movement.current[0]:-1,moving?movement.current[1]:-1);
    }
""", ""),
        ("status=finish(current,true);", marker, """
        if(!status)duel_order(duel_before,current,"end_turn","end_turn",-1,-1,-1,-1,-1,-1,-1);
        """),
    ]
    if opening:
        hooks.append(('fprintf(stderr,"C6_ARENA half %u owner',
                      r'fprintf(stderr,"C6_DUEL_BOUNDARY %u %u\n",half,duel_rng_count());' + "\n        ", ""))
    for anchor, before, after in hooks:
        if source.count(anchor) != 1:
            raise ValueError(f"unexpected arena decision hook for {anchor}")
        source = source.replace(anchor, before if after is None else before + anchor + after)
    return source


def government_order_trace(source):
    """Log executed commands only, including choices made during finish()."""
    declarations = """extern unsigned duel_rng_count(void);
extern void duel_order(unsigned, int, const char *, const char *, long long,
                       int, int, int, int, int, int);
"""
    for command, check, kind, slot in (
        ("command(owner,1,g,-1);", "if(gp.current(culture)!=g)return 298;",
         "government", "-1"),
        ("command(owner,0,q,slots[s]);", "if(gp.policy(culture,slots[s])!=q){free(a);return 298;}",
         "policy", "slots[s]"),
    ):
        anchor = command + check
        if source.count(anchor) != 1:
            raise ValueError(f"unexpected {kind} command hook")
        source = source.replace(anchor, "unsigned duel_before=duel_rng_count();" + anchor
                                + f'duel_order(duel_before,owner,"{kind}",options[selected].name,'
                                + f'{slot},-1,-1,-1,-1,-1,-1);')
    return declarations + source


def stage(work, siblings, all_dlc, trace_opening=False, trace_identities=False,
          trace_orders=False, found_capitals=False):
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
    if trace_identities:
        benchmark = identity_readback(benchmark)
    files = {helper: source, runner: benchmark}
    if trace_opening:
        files.update(opening_trace(arena))
    if found_capitals or trace_orders:
        name = "native/arena.c"
        if not trace_opening:
            files[name] = subprocess.check_output(["git", "show", f"{ARENA}:{name}"],
                                                  cwd=arena, text=True)
        if found_capitals:
            files[name] = capital_selection(files[name])
        if trace_orders:
            if trace_opening:
                files["native/rng_trace.c"] += "\nunsigned duel_rng_count(void) { return atomic_load(&used); }\n"
            files[name] = order_trace(files[name], trace_opening)
            name = "native/government_policy.c"
            files[name] = government_order_trace(subprocess.check_output(
                ["git", "show", f"{ARENA}:{name}"], cwd=arena, text=True))
    if not reuse:
        for name, data in files.items():
            (arena / name).write_text(data)
        subprocess.run(["git", "-c", "user.name=c6-engine fixture",
                        "-c", "user.email=fixture@localhost", "commit", "-m",
                        "Configure the c6-engine README Duel", "--", *files],
                       cwd=arena, check=True)
    elif (any((arena / name).read_text() != data for name, data in files.items())
          or set(subprocess.check_output(["git", "diff", "--name-only", ARENA, "HEAD"],
                                        cwd=arena, text=True).splitlines()) != set(files)):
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
    parser.add_argument("--trace-opening", action="store_true",
                        help="trace synchronous RNG from native preparation through play in a fresh clone")
    parser.add_argument("--trace-identities", action="store_true",
                        help="record resolved civilization names after LinuxPost in a fresh clone")
    parser.add_argument("--trace-orders", action="store_true",
                        help="record bounded major orders and turn boundaries in a fresh clone")
    parser.add_argument("--found-capitals", action="store_true",
                        help="choose legal found_city first for both majors on turn one in a fresh clone")
    args = parser.parse_args()
    if args.trace_opening:
        args.trace_rng = True
    if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_-]*", args.tag):
        parser.error("use letters, digits, underscores and hyphens in the tag")
    siblings = Path(__file__).resolve().parents[3]
    if args.work.is_symlink() or args.work.resolve().parent != siblings:
        parser.error("choose a new sibling directory beside c6-native-arena for native host discovery")
    arena = stage(args.work.resolve(), siblings, args.all_dlc, args.trace_opening,
                  args.trace_identities, args.trace_orders, args.found_capitals)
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
