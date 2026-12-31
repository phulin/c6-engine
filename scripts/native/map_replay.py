"""Compare pre-action Linux XP2 arena snapshots with fresh Duel Pangaea maps.

Run python3 scripts/native/map_replay.py /path/to/arena/artifacts/RUN [...]
Default to the captured gameplay database's map pools and order. --installed
measures the effect of the full simulator pools. Both modes send only setup
metadata to the simulator. Mountain climate, lake features and floodplain
variants are normalized to the engine's representation.
"""
import argparse
import hashlib
import json
import sqlite3
import struct
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OPTIONS = ("world_age", "temperature", "rainfall", "sea_level", "resources", "start")
LAYERS = ("terrain", "feature", "resource", "river", "cliff", "village")
# Stable Landmark.order, independent of the enabled subset's database IDs.
WONDERS = """BARRIER_REEF CLIFFS_DOVER CRATER_LAKE DEAD_SEA EVEREST GALAPAGOS
KILIMANJARO PANTANAL PIOPIOTAHI TORRES_DEL_PAINE TSINGY YOSEMITE HA_LONG_BAY
EYJAFJALLAJOKULL LYSEFJORDEN GIANTS_CAUSEWAY ULURU DELICATE_ARCH EYE_OF_THE_SAHARA
LAKE_RETBA MATTERHORN RORAIMA UBSUNUR_HOLLOW ZHANGYE_DANXIA CHOCOLATEHILLS
DEVILSTOWER GOBUSTAN IKKIL PAMUKKALE VESUVIUS WHITEDESERT BERMUDA_TRIANGLE
FOUNTAIN_OF_YOUTH PAITITI""".split()
FEATURES = {"FOREST": "Woods", "JUNGLE": "Rainforest", "GEOTHERMAL_FISSURE": "GeothermalFissure",
            "FLOODPLAINS_PLAINS": "Floodplains", "FLOODPLAINS_GRASSLAND": "Floodplains"}
LEADERS = {"TRAJAN": "Trajan", "QIN": "QinShiHuang", "T_ROOSEVELT_ROUGHRIDER": "RoughRider",
           "BASIL": "BasilII", "MENELIK": "MenelikII", "SIMON_BOLIVAR": "SimonBolivar",
           "KUBLAI_KHAN_CHINA": "KublaiChina", "KUBLAI_KHAN_MONGOLIA": "KublaiMongolia",
           "CATHERINE_DE_MEDICI_ALT": "Magnificence",
           "HOJO": "Hojo", "TOMYRIS": "Tomyris"}


def setup(run, db, args):
    cfg = json.loads((run / "prepared.json").read_text())["configuration"]["new_game_fixture"]["scenario"]
    expected = dict(map_script="Pangaea.lua", map_size="MAPSIZE_DUEL", ruleset="RULESET_EXPANSION_2",
                    speed="GAMESPEED_STANDARD", handicap="DIFFICULTY_PRINCE", era="ERA_ANCIENT", start_turn=0)
    for k, v in expected.items():
        if cfg[k] != v:
            raise ValueError(f"unsupported {k}={cfg[k]}")
    slots = sorted(cfg["slots"], key=lambda x: x["owner"])
    if [(s["owner"], s["team"]) for s in slots[:2]] != [(0, 0), (1, 1)]:
        raise ValueError("expected unteamed major slots 0 and 1")
    personas = db.execute("SELECT 1 FROM Leaders WHERE LeaderType='LEADER_T_ROOSEVELT_ROUGHRIDER'").fetchone() is not None
    mapping = dict(LEADERS, T_ROOSEVELT="BullMoose" if personas else "TeddyRoosevelt")
    leaders = [mapping[s["leader"].removeprefix("LEADER_")] for s in slots[:2]]
    if len(slots) > 2 and len(args.seats) != cfg["city_states"]:
        raise ValueError("additional fixed slots require --seats in minor player order")
    wonders = [WONDERS.index(x[8:]) for x, in db.execute(
        "SELECT FeatureType FROM Features WHERE NaturalWonder ORDER BY rowid")]
    resources = [x[9:].lower() for x, in db.execute(
        "SELECT ResourceType FROM Resources WHERE Frequency>0 OR SeaFrequency>0 ORDER BY rowid")]
    minors = {x[13:] for x, in db.execute(
        "SELECT CivilizationType FROM Civilizations WHERE StartingCivilizationLevelType='CIVILIZATION_LEVEL_CITY_STATE'")}
    pool = [c in minors for c in ("AUCKLAND", "CAGUANA", "NALANDA")]
    if len(minors) != 30 + 6 * sum(pool):
        raise ValueError(f"unrecognized minor roster of {len(minors)}")
    return dict(seed=cfg["sync_seed"] & 0xffffffff, map_seed=cfg["map_seed"] & 0xffffffff,
                leaders=leaders, city_states=cfg["city_states"], seats=args.seats, pool=pool, teddy_personas=personas,
                wonders=wonders, resources=resources, installed=args.installed,
                options=[cfg["map_parameters"][k] for k in OPTIONS])


def decode(data, types):
    # XP2 Map::Instance v4 serializes the plot count before a variable-length
    # array. Each plot starts with area, landmass and region before terrain.
    version, width, height = struct.unpack_from("<III", data)
    if (version, width, height) != (4, 44, 26):
        raise ValueError("expected a v4 Duel map")
    n = width * height

    def name(i):
        return types[data[i:i+4]]

    start = data.find(struct.pack("<I", n))
    while start >= 0:
        if types.get(data[start+16:start+20], "").startswith("TERRAIN_"):
            break
        start = data.find(struct.pack("<I", n), start+1)
    else:
        raise ValueError("no Duel plot array")
    i = start + 16
    plots, starts = [], []
    for p in range(n):
        t = name(i)
        if not t.startswith("TERRAIN_"):
            raise ValueError(f"lost plot alignment at {p}")
        terrain = t[8:].replace("GRASS", "GRASSLAND")
        if terrain.endswith("_MOUNTAIN"):
            terrain = "MOUNTAIN"
        f = name(i+4)[8:]
        feature = WONDERS.index(f) if f in WONDERS else FEATURES.get(f, f.title() or None)
        resource = name(i+15)[9:].lower() or None
        village = name(i+21) == "IMPROVEMENT_GOODY_HUT"
        plots.append([terrain, feature, resource, data[i+34], data[i+35], village])
        if data[i+36] & 8:
            starts.append(p)
        # Opening plots have no city attributes. Nonempty scalar property
        # tables include a collection header and fixed-size entries.
        count, = struct.unpack_from("<I", data, i+39)
        i += 55 + (4 + 20 * count if count else 0)
    return plots, starts


def snapshot_players(read, data, types, owners, max_hp, phase):
    players = {owner: {"units": []} for owner in owners}
    # Map v4 contains player-keyed v6 visibility records. The revealed byte
    # array precedes five visibility layers. Layer 0 counts ordinary sight
    # sources, including overlaps between the warrior and settler.
    n = 44 * 26
    for owner, player in players.items():
        header = struct.pack("<IIIIBI", owner, 6, owner, 0, owner != 63, n)
        if data.count(header) != 1:
            raise ValueError(f"expected one visibility record for {owner}")
        i = data.index(header) + len(header)
        if struct.unpack_from("<6I", data, i+n) != (5, 0x11351026, 0, n, 44, n):
            raise ValueError("unknown sight layout")
        player["discovered"] = [p for p, v in enumerate(data[i:i+n]) if v]
        sight = struct.unpack_from(f"<{n}h", data, i+n+24)
        player["visible"] = [p for p, v in enumerate(sight) if v > 0]
    complete = set()
    for line in read(f"{phase}-components.jsonl").splitlines():
        row = json.loads(line)
        owner = row.get("owner")
        if owner not in players:
            continue
        if row["kind"] == "roster_end" and row["component"] == "unit":
            if owner in complete or not row["complete"] or row["records"] != len(players[owner]["units"]):
                raise ValueError(f"invalid unit roster for {owner}")
            complete.add(owner)
        if row["kind"] != "unit":
            continue
        if owner in complete or row["file"] != f"{phase}-unit-{owner}-{row['id']}.bin":
            raise ValueError(f"unexpected unit record for {owner}")
        unit = read(row["file"])
        if (struct.unpack_from("<II", unit) != (28, row["id"])
                or struct.unpack_from("<I", unit, 40)[0] != owner):
            raise ValueError(f"unexpected unit header in {row['file']}")
        kind = types[unit[8:12]].removeprefix("UNIT_").lower()
        x, y = struct.unpack_from("<ii", unit, 28)
        # XP2 Unit::Instance v28. Moves are stored in Q8.
        damage, fortify, _, moves, attacks, _, charges = struct.unpack_from("<7i", unit, 65)
        players[owner]["units"].append([kind, x+y*44, max_hp-damage, fortify, moves, attacks, charges])
    if complete != set(players):
        raise ValueError("incomplete unit rosters")
    return list(players.values())


def snapshot_reader(run):
    files = json.loads((run / "snapshots/index.json").read_text())["entries"]
    blobs = {f["native_file"]: f["sha256"] for f in files}

    def read(key):
        digest = blobs[key]
        if len(digest) != 64 or any(x not in "0123456789abcdef" for x in digest):
            raise ValueError(f"invalid digest for {key}")
        data = (run.parents[1] / "captures/sha256" / digest).read_bytes()
        if hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(f"capture digest mismatch for {key}")
        return data

    return read


def unit_parameters(db):
    types = {struct.pack("<I", h & 0xffffffff): k for k, h in db.execute("SELECT Type, Hash FROM Types")}
    max_hp = int(db.execute("SELECT Value FROM GlobalParameters WHERE Name='COMBAT_MAX_HIT_POINTS'").fetchone()[0])
    types[b"\xff"*4] = ""
    return types, max_hp


def compare(run, args):
    run = run.resolve()
    read = snapshot_reader(run)
    with sqlite3.connect((run / "rules/gameplay.sqlite").as_uri() + "?mode=ro", uri=True) as db:
        inputs = setup(run, db, args)
        types, max_hp = unit_parameters(db)
    data = read("before-map--1-0.bin")
    native, starts = decode(data, types)
    # Barbarians follow the minors. Native Free Cities (62) are absent.
    owners = [*range(2+inputs["city_states"]), 63]
    players = snapshot_players(read, data, types, owners, max_hp, "before")
    settlers = {owner: unit[1] for owner, p in enumerate(players)
                for unit in p["units"] if unit[0] == "settler"}
    if not {0, 1}.issubset(settlers) or not set(settlers.values()).issubset(starts):
        raise ValueError("expected unmoved opening settlers")
    command = ["cargo", "run", "--quiet", "-p", "c6-sim", "--example", "map_replay"]
    sim = json.loads(subprocess.check_output(command, input=json.dumps(inputs), text=True, cwd=ROOT))
    print(run.name, "installed" if args.installed else "capture pools", inputs["leaders"], "game/map seeds", inputs["seed"], inputs["map_seed"],
          dict(zip(OPTIONS, inputs["options"])), "minor slots", inputs["city_states"])
    print("native/sim wonders, resources, minor pool",
          (len(inputs["wonders"]), len(inputs["resources"]), 30 + 6 * sum(inputs["pool"])),
          (sim["wonder_count"], sim["resource_count"], sim["pool_size"]), "sim minors", sim["city_states"])
    disabled = [x for j, x in enumerate(WONDERS) if j not in inputs["wonders"]]
    if disabled:
        print("wonders absent from capture", *disabled)
    missing = sorted({"maize", "honey"} - set(inputs["resources"]))
    if missing:
        print("resources absent from capture", *missing)
    print("settlers by owner native/sim", settlers, sim["starts"], "native start flags", starts)
    ok = starts == sorted(sim["starts"]) and all(sim["starts"][p] == x for p, x in settlers.items())
    for field in ("units", "visible", "discovered"):
        diff = [(i, x[field], y[field]) for i, (x, y) in enumerate(zip(players, sim["players"], strict=True))
                if x[field] != y[field]]
        print(field, "native counts by seat", [len(p[field]) for p in players],
              "mismatched seats", len(diff), *diff[:args.limit])
        ok &= not diff
    for rows in (native, sim["plots"]):
        for row in rows:
            if isinstance(row[1], int):
                row[1] = WONDERS[row[1]]
    for j, field in enumerate(LAYERS):
        diff = [(p, x[j], y[j]) for p, (x, y) in enumerate(zip(native, sim["plots"], strict=True))
                if x[j] != y[j]]
        print(field, f"{len(native)-len(diff)}/{len(native)}", *diff[:args.limit])
        ok &= not diff
    return ok


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runs", type=Path, nargs="+")
    parser.add_argument("--installed", action="store_true", help="retain installed map pools")
    parser.add_argument("--limit", type=int, default=4, help="mismatches shown per layer (plot, native, sim)")
    parser.add_argument("--seats", type=json.loads, default=[], help='fixed minor IDs, e.g. ["MohenjoDaro",null]')
    args = parser.parse_args()
    results = [compare(run, args) for run in args.runs]
    raise SystemExit(0 if all(results) else 1)
