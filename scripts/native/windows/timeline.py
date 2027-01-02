"""Join controller calls and native reports in execution order."""

import json
import re
import struct
from functools import cache

from capture import RE

from parameters import integers

# Player::Processor reports SetTurnActive(true) before DoTurnActivate,
# then reports completion of DoTurnActivate and DoTurnDeactivate.
REPORTS = {
    "d7b3572b": "selected",
    "8953f126": "ready",
    "6c4dc5c4": "closed",
}


@cache
def draw_sources():
    """Resolve XP2's draw descriptions against the local gameplay sources."""
    root = RE.parent / "c6-decomp/src/GameCore"
    if not (root / "AI").is_dir():
        raise FileNotFoundError(f"missing XP2 sources at {root}")
    sources = {}
    quoted = re.compile(rb'"([^"\r\n]{2,128})"')
    for path in root.rglob("*"):
        if path.suffix not in (".cpp", ".inl", ".hpp", ".h"):
            continue
        source = "controller" if path.relative_to(root).parts[0] == "AI" else "gameplay"
        for label in set(quoted.findall(path.read_bytes())):
            sources.setdefault(label, set()).add(source)
    return sources


def draw_source(purpose, callers):
    # The major AI's active victory strategies contribute to both pools.
    if purpose == "Choose random agenda":
        return "controller"
    # NameManager is shared. Windows Military and Homeland generate veteran
    # names using the gameplay stream during their own decision passes.
    if purpose == "NameManager::GetUnitNamePart" and callers[3:4] in (["4ce8d7"], ["4c2064"]):
        return "controller"
    # Techs and Culture append a player ID to their format string.
    text = re.sub(r"(?<=, Player: )[0-9]+$", "", purpose)
    owners = draw_sources().get(text.encode(), ())
    if len(owners) != 1:
        raise ValueError(f"unresolved draw source for {purpose!r}")
    return next(iter(owners))


def boundary(row):
    fields = integers(bytes.fromhex(row["payload"]))
    return dict(
        kind="phase", name=REPORTS[row["hash"]], owner=fields["d6fcf3e4"],
        event_index=row["event_index"], turn=row["turn"], step=row["step"],
    )


def transitions(rows):
    """Validate the sequential six-AI fixture. A host step can span phases."""
    phase, player = "world", None
    ordered_cities = set()
    operation = None
    transitions = {
        "selected": ("world", "selected"),
        "activate": ("selected", "opening"),
        "controller": ("opening", "controller"),
        "ready": ("controller", "orders"),
        "deactivate": ("orders", "closing"),
        "closed": ("closing", "world"),
    }
    for row in rows:
        if row["kind"] == "header":
            yield dict(row, replay_version=2)
            continue
        if row["kind"] == "phase":
            name = row["name"]
            before, after = transitions[name]
            if phase != before or (player is not None and row["owner"] != player):
                raise ValueError(
                    f"event {row['event_index']} {name} for {row['owner']} during {phase} for {player}"
                )
            phase = after
            if phase == "controller":
                ordered_cities.clear()
            player = None if name == "closed" else row["owner"]
        elif row["kind"] == "frame":
            if phase not in ("world", "selected"):
                raise ValueError(f"save during {phase} for {player}")
            row["selected"] = player
        elif row["kind"] == "queue_empty":
            # AI::CityBuild can cancel a build directly during its review,
            # even without selecting a replacement. Exclude completion and
            # the implicit clears inside already recorded city orders.
            if (phase != "controller" or row["owner"] != player
                    or row["city"] in ordered_cities):
                continue
            row.update(kind="action", name="production_clear")
        elif row["kind"] == "action":
            if phase == "controller" and row["name"] in ("city_operation", "production_clear"):
                ordered_cities.add(row["city"])
            if row["name"] == "player_operation":
                operation = row if row["processed_at"] is not None else None
            elif operation and row["event_index"] < operation["processed_at"]:
                # Start may grant a foreign Eureka during patronage. The
                # technology callback still asks that player what to research.
                if not row.get("scope"):
                    row["kind"] = "effect"
                row["parent_action"] = operation["event_index"]
            elif row["name"] == "recruit_person":
                # Recruitment can trigger a foreign Great Library boost
                # and its research decision inside the same activation.
                row["kind"] = "effect"
            elif row["name"] in ("delegation", "embassy"):
                # SetHasDelegationAt and SetHasEmbassyAt write the relationship
                # after the host answers. They also run on removal.
                row["kind"] = "effect"
            elif row["name"] == "finish_moves" and phase in ("opening", "closing", "world"):
                row["kind"] = "effect"
        row["phase"] = phase
        yield row


def request_details(trace, limit=None):
    """Join request metadata recorded separately by the manager and combat engine."""
    completed, origins = {}, {}
    request = strike = None
    for line in trace:
        if limit and b'"kind":"frame"' in line and json.loads(line)["turn"] > limit:
            break
        if b'"type_key":"CITYCOMMAND_RANGE_ATTACK"' in line:
            strike = json.loads(line)
        elif strike and b'"hash":"8256dbe1"' in line:
            # City::Commands::RangeAttack receives the district outside the
            # order packet. Read only the combat participants' locations.
            event = json.loads(line)
            payload = bytes.fromhex(event["payload"])
            params = strike["parameters"]
            if (len(payload) != 1524 or event["event_index"] != strike["event_index"] + 2
                    or struct.unpack_from("<HH", payload, 876) != (strike["owner"], 3)
                    or struct.unpack_from("<ii", payload, 1104) != (params["x"], params["y"])):
                raise ValueError(f"unmatched city strike at {event['event_index']}")
            origins[strike["event_index"]] = struct.unpack_from("<ii", payload, 940)
            strike = None
        elif b'"name":"player_operation"' in line:
            request = json.loads(line)
            completed[request["event_index"]] = None
        elif b'"hash":"059d6cc2"' in line:
            event = json.loads(line)
            payload = bytes.fromhex(event["payload"])
            operation, owner = struct.unpack_from("<I16xi", payload, 20)
            if (request is None or request["step"] != event["step"]
                    or request["owner"] != owner or int(request["hash"], 16) != operation):
                raise ValueError(f"unmatched player operation at {event['event_index']}")
            completed[request["event_index"]] = event["event_index"]
            request = None
    return completed, origins


def records(trace, origins, draws, civics, limit=None):
    """The host writes side records before the next event, including ties."""
    stack = []
    source = map(json.loads, origins)
    call = next(source, None)
    mission = None
    for i, line in enumerate(trace, 1):
        if limit and b'"kind":"frame"' in line and json.loads(line)["turn"] > limit:
            if mission is not None or stack:
                raise ValueError("outstanding controller call at checkpoint")
            return
        if call is not None and call["event_index"] < i:
            raise ValueError(f"out of order origin {call}")
        action = None
        while call is not None and call["event_index"] == i:
            name = call["name"]
            parent = stack[-1][0] if stack else 0
            if name in ("policy_review", "tech_added", "religion_created", "belief_earned"):
                if call.get("parent") != parent or not call.get("scope"):
                    raise ValueError(f"invalid reaction parent at {i}")
                stack.append((call["scope"], call["owner"], name))
            elif name == "reaction_end":
                if not stack or stack.pop()[:2] != (call["scope"], call["owner"]):
                    raise ValueError(f"unmatched reaction at {i}")
            elif call.get("scope", 0) != parent:
                raise ValueError(f"incorrect enclosing reaction at {i}")
            if name == "draw":
                raw = next(draws, None)
                if not raw or not call.get("callers"):
                    raise ValueError(f"incomplete draw origin at {i}")
                event, seed, count, bound, site, *label = raw.split(maxsplit=5)
                if (int(event), int(count), site) != (i, call["draw"], call["callers"][0]):
                    raise ValueError(f"draw origin mismatch at {i}")
                purpose = label[0].strip() if label else ""
                call.update(kind="draw", seed=int(seed), bound=int(bound),
                            purpose=purpose, source=draw_source(purpose, call["callers"]))
            elif name in ("offer_delegation", "offer_embassy"):
                if mission is not None or call["owner"] == call["target"]:
                    raise ValueError(f"invalid mission offer at {i}")
                mission = call["owner"], call["target"]
                call["kind"] = "input"
            elif name == "mission_reply":
                if mission != (call["target"], call["owner"]) or call["answer"] not in (1, 2):
                    raise ValueError(f"invalid mission reply at {i}")
                mission = None
                call["kind"] = "input"
            elif name == "controller":
                call["kind"] = "phase"
            elif name in ("tech_added", "religion_created", "belief_earned"):
                call["kind"] = "reaction"
            elif name == "reaction_end":
                call["kind"] = "reaction_end"
            elif name in ("next_civic", "policy_review"):
                call["kind"] = "input" if name == "next_civic" else "review"
                trigger = call["civic"]
                if trigger < -1 or trigger >= len(civics):
                    raise ValueError(f"invalid civic trigger at {i}")
                call["civic"] = None if trigger == -1 else civics[trigger]
                if name == "next_civic":
                    if not 0 <= call["choice"] < len(civics):
                        raise ValueError(f"invalid civic choice at {i}")
                    call["key"] = civics[call["choice"]]
            elif name != "deal":
                action = json.loads(line)
                if action.get("name") != name or action["kind"] != "action":
                    raise ValueError(f"wrong origin {name} at {i}")
                action["callers"] = call["callers"]
                if parent:
                    action["scope"] = parent
                if "parent_action" in call:
                    action["parent_action"] = call["parent_action"]
            if "kind" in call:
                anchor = json.loads(line)
                call.update(turn=anchor["turn"], step=anchor["step"])
                yield i, None, call
            call = next(source, None)
        if stack and stack[-1][2] == "belief_earned" and b'"hash":"486d648e"' in line:
            scope, owner, _ = stack[-1]
            action = dict(kind="input", name="add_belief", owner=owner, scope=scope, event_index=i)
        if action is not None:
            yield i, line, action
        elif b'"kind":"action"' in line:
            action = json.loads(line)
            if action["name"] not in ("damage", "restore_moves", "restore_attacks"):
                raise ValueError(f"missing origin at {i}")
            yield i, line, action
        elif b'"hash":"3b75bad7"' in line and b'"kind":"event"' in line:
            row = json.loads(line)
            yield i, None, dict(kind="special_session", name="special_session",
                                event_index=i, turn=row["turn"], step=row["step"])
        elif b'"hash":"92492f56"' in line and b'0c1c476f"' in line:
            row = json.loads(line)
            payload = bytes.fromhex(row["payload"])
            if len(payload) != 68 or payload[4:8] != bytes.fromhex("429f7323"):
                raise ValueError(f"invalid build queue reference at {i}")
            owner, component, city = struct.unpack_from("<HHI", payload, 20)
            if component != 2:
                raise ValueError(f"expected city reference at {i}")
            yield i, None, dict(kind="queue_empty", owner=owner, city=city,
                                name="production_clear", event_index=i,
                                turn=row["turn"], step=row["step"])
        elif b'"kind":"event"' in line and any(h in line for h in REPORT_BYTES):
            row = json.loads(line)
            if row["hash"] in REPORTS:
                yield i, None, boundary(row)
            else:
                yield i, line, None
        else:
            yield i, line, None
    if stack or mission is not None or call is not None or next(draws, None) is not None:
        raise ValueError("unconsumed native calls")


REPORT_BYTES = tuple(f'"hash":"{h}"'.encode() for h in REPORTS)
