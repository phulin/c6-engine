"""Validate a complete Windows recording and index native unit transitions."""

import argparse
import hashlib
import json
import re
import sqlite3
import struct
import zlib
from collections import Counter
from pathlib import Path

from capture import ASSETS, RE, XP2
from context import MovementContext, nearby
from parameters import annotate, integers, plot_event
from roster import read_roster, read_tiles
from saves import read_save
from turns import write_turns

RULES = "b92d4ce5baf71a03349ec278f0804cc67faaf3559ed9579e62533757b846a7e6"
VICTORIES = (
    "score",
    "default",
    "conquest",
    "culture",
    "religious",
    "technology",
    "diplomatic",
)


def check(condition, message):
    if not condition:
        raise ValueError(message)


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def gameplay_database(run):
    if (run / "packs.json").exists():
        return (run / "gameplay.sqlite").resolve(strict=True)
    db = RE / "artifacts/rules/run-1/gameplay.sqlite"
    check(digest(db) == RULES, "unexpected Windows rules snapshot")
    return db


class Commanders:
    """Link observed recruits to new units, keeping their last known positions."""

    def __init__(self, people):
        self.people = people
        self.pending = {}
        self.recruits = {}
        self.locations = {}

    def action(self, row):
        owner = row.get("owner")
        if row["name"] == "recruit_person":
            self.pending[owner] = row["step"], self.people[row["choice"]]
        elif row.get("type_key") == "PATRONIZE_GREAT_PERSON":
            choice = row["fields"]["385fc342"]
            self.pending[owner] = row["step"], self.people[choice]
            row["person"] = self.people[choice][0]
        if "before" not in row:
            return
        state = row["before"]
        key = owner, row["unit"]
        if state["type"] in (9, 10):
            self.locations[key] = state
            if state["x"] < 0 and owner in self.pending:
                step, (name, category) = self.pending.pop(owner)
                if (
                    step == row["step"]
                    and category
                    == {
                        9: "GREAT_PERSON_CLASS_GENERAL",
                        10: "GREAT_PERSON_CLASS_ADMIRAL",
                    }[state["type"]]
                ):
                    self.recruits[key] = name.removeprefix(
                        "GREAT_PERSON_INDIVIDUAL_"
                    ).lower()
        elif row["name"] in (
            "unit_command",
            "restore_moves",
            "restore_attacks",
            "unit_operation",
            "finish_moves",
        ):
            row["nearby_commanders"] = [
                name
                for k, name in self.recruits.items()
                if k[0] == owner
                and k in self.locations
                and nearby(state, self.locations[k])
            ]


def index(run, decisions, transitions, trace, *, prefix=False):
    meta = json.loads((run / "inputs.json").read_text())["configuration"]
    check(meta["target_sha256"] == XP2, "wrong GameCore")
    db = gameplay_database(run)
    with sqlite3.connect(f"{db.as_uri()}?mode=ro", uri=True) as conn:
        types = {
            f"{h & 0xFFFFFFFF:08x}": name
            for h, name in conn.execute("SELECT Hash,Type FROM Types")
        }
        movement = MovementContext(
            {
                h & 0xFFFFFFFF: k
                for k, h in conn.execute(
                    "SELECT PolicyType, Hash FROM Policies JOIN Types ON PolicyType=Type ORDER BY Policies.rowid"
                )
            },
            [
                r[0]
                for r in conn.execute(
                    "SELECT CommemorationType FROM CommemorationTypes ORDER BY rowid"
                )
            ],
        )
        buildings = [
            k
            for (k,) in conn.execute(
                "SELECT BuildingType FROM Buildings ORDER BY rowid"
            )
        ]
        movement.ships = {
            k
            for (k,) in conn.execute(
                "SELECT UnitType FROM Units WHERE Domain='DOMAIN_SEA'"
            )
        }
        unit_keys = [
            u[0] for u in conn.execute("SELECT UnitType FROM Units ORDER BY rowid")
        ]
        unit_types = {
            h & 0xFFFFFFFF: (i, k)
            for i, (k, h) in enumerate(
                conn.execute(
                    "SELECT UnitType,Hash FROM Units JOIN Types ON UnitType=Type ORDER BY Units.rowid"
                )
            )
        }
        people = list(
            conn.execute(
                "SELECT GreatPersonIndividualType, GreatPersonClassType "
                "FROM GreatPersonIndividuals ORDER BY rowid"
            )
        )
        techs = [
            t[0]
            for t in conn.execute(
                "SELECT TechnologyType FROM Technologies ORDER BY rowid"
            )
        ]
        civics = [
            t[0] for t in conn.execute("SELECT CivicType FROM Civics ORDER BY rowid")
        ]
    plot_types = {
        struct.pack("<I", int(h, 16)): name
        for h, name in types.items()
        if name.startswith(("TERRAIN_", "FEATURE_", "BUILDING_"))
    }
    plot_types[b"\xff" * 4] = ""
    mathematics = set()
    commanders = Commanders(people)
    # Player operation names live in the module outside the SQLite Types table.
    dll = ASSETS / meta["dependencies"][0]["path"]
    check(digest(dll) == XP2, "unexpected Windows DLL")
    for key in re.findall(rb"[A-Z][A-Z_0-9]{4,}", dll.read_bytes()):
        types.setdefault(f"{zlib.crc32(key) ^ 0xFFFFFFFF:08x}", key.decode("ascii"))
    counts, orders, pairs = Counter(), Counter(), Counter()
    frames, stack = [], []
    step, turn = 0, 1
    footer = None
    sha = hashlib.sha256()
    with (run / "native.jsonl").open("rb") as src:
        for i, line in enumerate(src):
            sha.update(line)
            row = json.loads(line)
            check(row["event_index"] == i and footer is None, f"bad sequence at {i}")
            check(
                row["step"] >= step and turn <= row["turn"] <= turn + 1,
                f"bad clock at {i}",
            )
            step, turn = row["step"], row["turn"]
            kind = row["kind"]
            if i == 1:
                check(kind == "frame" and step == 0 and turn == 1, "no starting frame")
            if frames and frames[-1]["terminal"]:
                check(kind == "footer", "event after victory")
            if i == 0:
                check(
                    kind == "header" and row["schema"] == "windows-xp2-six-v1",
                    "wrong header",
                )
                check(
                    [s["owner"] for s in row["seats"] if s["major"]] == list(range(6))
                    and all(
                        not s["human"] and s["team"] == (i if (run / "packs.json").exists() else s["owner"])
                        for i, s in enumerate(row["seats"])
                    ),
                    "unexpected seats",
                )
                check(
                    [s["owner"] for s in row["seats"]] == [*range(15), 62, 63]
                    and row["victory_mask"] == 127
                    and row["end_turn"]
                    == {"online": 251, "standard": 501}[row["speed"]],
                    "unexpected game settings",
                )
                row["installed"] = (run / "packs.json").exists()
                header = row
                manifest = run / "opening.json"
                if manifest.exists():
                    opening = json.loads(manifest.read_text())
                    check(opening["speed"] == row["speed"], "wrong opening speed")
                    expected = "".join(
                        f'{s["owner"]}\t{s["civ"]}\t{s["leader"]}\n' for s in row["seats"]
                    )
                    check(expected == (run / "seats.tsv").read_text(), "wrong roster")
                    seed = opening["seed"]
                    row["map_seed"] = opening["map_seed"]
                    opening_sha256 = opening["sha256"]
                else:
                    check(row["speed"] == "online", "missing opening manifest")
                    seed = row["map_seed"] = 42
                    opening_sha256 = "73d9a1e44fe2bf77bf28ecff6cebfc236f48db2ddf42389225ac36ff6c61250b"
                row["seed"] = seed
                check(
                    hashlib.sha256(read_save(run / ("state-000000.bin" if row["installed"] else "six.bin"))).hexdigest() == opening_sha256,
                    "wrong opening",
                )
            elif kind == "frame":
                name = f"state-{len(frames):06}.bin"
                check(row["file"] in (name, name + ".gz"), f"bad filename at {i}")
                data = read_save(run / row["file"])
                check(
                    not stack and row["size"] > 0 and len(data) == row["size"],
                    f"bad frame at {i}",
                )
                check(
                    not frames or not frames[-1]["terminal"],
                    "extra frame after terminal",
                )
                check(
                    turn == len(frames) + 1 or row["terminal"] and turn == len(frames),
                    f"missing turn before {turn}",
                )
                tiles = read_tiles(data, plot_types)

                units = read_roster(
                    data,
                    [seat["owner"] for seat in header["seats"]],
                    unit_types,
                    row.pop("units"),
                )
                check(
                    len({(u["owner"], u["id"]) for u in units}) == len(units),
                    "duplicate unit",
                )
                movement.frame(data, types, tiles, header["seats"], units)
                commanders.locations = {
                    (u["owner"], u["id"]): u for u in units if u["type"] in (9, 10)
                }
                row.update(
                    sha256=hashlib.sha256(data).hexdigest(), unit_count=len(units)
                )
                frames.append(row.copy())
                row["units"] = units
            elif kind == "action":
                name = row["name"]
                counts[name] += 1
                if name in (
                    "unit_command",
                    "unit_operation",
                    "city_command",
                    "city_operation",
                    "player_operation",
                ):
                    orders[row["owner"]] += 1
                annotate(row, types)
                commanders.action(row)
                if "before" in row:
                    before = row["before"]
                    row["tile"] = tiles.get((before["x"], before["y"]))
                    row["mathematics"] = row["owner"] in mathematics
                    row["unit_key"] = unit_keys[row["before"]["type"]]
                    if stack:
                        row["parent_action"] = stack[-1]["event_index"]
                    stack.append(row)
                movement.action(row, stack[-2] if len(stack) > 1 else None)
                if name not in (
                    "restore_moves",
                    "restore_attacks",
                    "unit_start",
                    "finish_moves",
                    "damage",
                    "activate",
                    "deactivate",
                ):
                    decisions.write(json.dumps(row, separators=(",", ":")) + "\n")
            elif kind == "result":
                check(
                    stack and stack[-1]["event_index"] == row["action"],
                    f"unpaired result at {i}",
                )
                action = stack.pop()
                after = row["after"]
                check(
                    after is None
                    or (action["unit"], action["owner"])
                    == (after["id"], after["owner"]),
                    f"result changed unit identity at {i}",
                )
                if action["before"]["type"] in (9, 10):
                    key = action["owner"], action["unit"]
                    if after is None:
                        commanders.locations.pop(key, None)
                    else:
                        commanders.locations[key] = after
                pairs[action["name"]] += 1
                action.update(after=after, result_index=i)
                movement.result(action)
                transitions.write(json.dumps(action, separators=(",", ":")) + "\n")
            elif kind == "event" and row["hash"] in (
                "9deb82e7",
                "fb5f1edb",
                "fa5b1159",
                "e66012a7",
            ):
                fields = plot_event(row["payload"])
                plot = fields[0x8C468E3C]
                if row["hash"] == "9deb82e7":
                    # Unit placement precedes the first restore after recruitment.
                    owner, component, uid = fields[0xF0548BB7]
                    check(component == 1, "expected a unit")
                    key = owner, uid
                    where = {"x": plot[0], "y": plot[1]}
                    if key in commanders.recruits:
                        commanders.locations[key] = where
                    if key in movement.support:
                        movement.support[key] = movement.support[key][0], where
                else:
                    owner, component, _ = fields[0x23739F42]
                    check(component == 2, "expected a city")
                    if row["hash"] == "e66012a7":
                        # A plot can reserve a wonder long before its completion.
                        if (
                            fields[0xA1E5A149] == 0xCCB6D5BE
                            and fields[0xA1FBC372] == 100
                        ):
                            movement.completed[plot] = buildings[fields[0xD6FCF3E4]]
                    else:
                        # Keep earlier actions' snapshots immutable.
                        tiles[plot] = dict(tiles[plot], owner=owner)
                        if row["hash"] == "fa5b1159":
                            tiles[plot]["city"] = True
            elif kind == "event" and row["hash"] == "44855c91":
                movement.policy_event(row)
            elif kind == "event" and row["hash"] in (
                "c5613042",
                "48062f97",
                "f621c5ac",
                "87667464",
            ):
                # SetProgressingCivic and SetResearchingTech can be inlined.
                # These are reported selections, separate from entry probes.
                raw = bytes.fromhex(row["payload"])
                check(
                    len(raw) == 64 and raw[:4] == struct.pack("<I", 3),
                    "bad selection map",
                )
                values = integers(raw)
                name, catalog = {
                    "c5613042": ("civic_selected", civics),
                    "48062f97": ("research_selected", techs),
                    "f621c5ac": ("research_completed", techs),
                    "87667464": ("civic_completed", civics),
                }[row["hash"]]
                choice = values["a1fbc372"]
                row.update(
                    name=name,
                    owner=values["d6fcf3e4"],
                    choice=choice,
                    type_key=catalog[choice] if 0 <= choice < len(catalog) else None,
                )
                if (
                    name == "research_completed"
                    and row["type_key"] == "TECH_MATHEMATICS"
                ):
                    mathematics.add(row["owner"])
                if (
                    name == "research_completed"
                    and row["type_key"] == "TECH_CYBERNETICS"
                ):
                    movement.cybernetics.add(row["owner"])
                counts[name] += 1
                decisions.write(json.dumps(row, separators=(",", ":")) + "\n")
            elif kind == "footer":
                check(
                    frames
                    and frames[-1]["terminal"]
                    and frames[-1]["turn"] == turn
                    and row["frames"] == len(frames)
                    and 0 <= row["winner"] < 6
                    and 0 <= row["victory"] < len(VICTORIES),
                    "invalid victory",
                )
                footer = row
            else:
                check(
                    kind in ("event", "notification", "message"),
                    f"unknown record at {i}",
                )
            if kind in ("action", "frame", "header") or "name" in row:
                line = (json.dumps(row, separators=(",", ":")) + "\n").encode()
            trace.write(line)
    if prefix:
        check(
            frames
            and not stack
            and not footer
            and kind == "frame"
            and not frames[-1]["terminal"],
            "expected complete nonterminal prefix",
        )
        return
    check(footer and not stack and all(orders[j] for j in range(6)), "incomplete game")
    return {
        "header": header,
        "seed": seed,
        "opening_sha256": opening_sha256,
        "major_requests": sum(orders[j] for j in range(6)),
        "winner_team": footer["winner"],
        "victory_index": footer["victory"],
        "dll": XP2,
        "gameplay_sha256": digest(db),
        "winner": header["seats"][footer["winner"]]["civ"],
        "victory": VICTORIES[footer["victory"]],
        "turn": turn,
        "records": i + 1,
        "native_sha256": sha.hexdigest(),
        "calls": counts,
        "requests_by_player": orders,
        "unit_transitions": pairs,
        "states": frames,
    }


def audit(run):
    with (
        (run / "actions.tmp").open("w") as decisions,
        (run / "units.tmp").open("w") as transitions,
        (run / "trace.tmp").open("wb") as trace,
    ):
        result = index(run, decisions, transitions, trace)
    (run / "trace.tmp").replace(run / "trace.jsonl")
    result["trace_sha256"] = digest(run / "trace.jsonl")
    (run / "actions.tmp").replace(run / "actions.jsonl")
    (run / "units.tmp").replace(run / "units.jsonl")
    result["turn_units"] = write_turns(run)
    for name in ["units", "turns", "actions"]:
        result[name + "_sha256"] = digest(run / (name + ".jsonl"))
    (run / "summary.json").write_text(json.dumps(result, indent=2) + "\n")
    print(
        run,
        result["winner"],
        result["victory"],
        result["turn"],
        len(result["states"]),
        "states",
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    parser.add_argument(
        "--prefix", action="store_true", help="index a diagnostic run ending at a save"
    )
    args = parser.parse_args()
    if args.prefix:
        import os

        with (
            open(os.devnull, "w") as sink,
            (args.run / "trace.tmp").open("wb") as trace,
            (args.run / "units.tmp").open("w") as units,
        ):
            index(args.run, sink, units, trace, prefix=True)
        (args.run / "units.tmp").replace(args.run / "units.jsonl")
        (args.run / "trace.tmp").replace(args.run / "trace.jsonl")
    else:
        audit(args.run)
