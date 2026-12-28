"""Cross-check GOTM 218's final garrisons, commander credits and era score."""

import json
from pathlib import Path
import re
import struct
import sys

import era_scores
import great_people
import moments


def audit(save, core, data, pair):
    check = save.require
    claims = [r for r in great_people.timeline(core, save) if r[1] == 0]
    events = [r for r in moments.timeline(core, save, data) if r["seat"] == 0]
    created = [r for r in events if str(r["kind"]).startswith("MOMENT_GREAT_PERSON_CREATED")]
    names = {}
    for moment, (turn, _, person, _) in zip(created, claims, strict=True):
        check(turn == moment["turn"] and len(moment["extra"]) == 1, "recruitment order")
        names[moment["extra"][0][1]] = person
    check(len(names) == 23, "local claims")
    people = {save.type_id("GREAT_PERSON_INDIVIDUAL_" + k.upper()): k for k in names.values()}
    kinds = {save.type_id(k): k for k in pair["totals"]["UnitsTrainedByType"]}

    # Submission-specific bounds of the local v28 units. The packed
    # instance ID contains the owner's slot in its low 16 bits.
    header = struct.Struct("<iiIIiiiiii")
    units = {}
    for hit in re.finditer(re.escape(struct.pack("<i", 28)), core[3167800:3598000]):
        start = 3167800 + hit.start() - 4
        slot, _, packed, kind, _, _, _, _, x, y = header.unpack_from(core, start)
        if slot != packed & 65535 or kind not in kinds:
            continue
        check(slot not in units and 0 <= x < 84 and 0 <= y < 54, "unit slot or location")
        person = None
        if kinds[kind] == "UNIT_GREAT_ADMIRAL":
            # The variable-size prefix differs across these eight admirals.
            hits = [people[h] for offset in (3514, 3522, 3530)
                    if (h := struct.unpack_from("<I", core, start + 12 + offset)[0]) in people]
            check(len(hits) == 1, "admiral identity")
            person = hits[0]
        units[slot] = (kinds[kind], x + 84*y, person)
    check(list(units) == [i for i in range(75) if i != 17], "local roster")
    for slot, (kind, plot, person) in units.items():
        if person or plot in (2214, 2880, 2629):
            print(slot, kind, plot, person or "")

    mode = {save.type_id(k): k for k in (
        "MOMENT_FIRST_LUXURY_RESOURCE_MONOPOLY_IN_WORLD", "MOMENT_FIRST_INDUSTRY"
    )}
    for event in events:
        if event["kind"] in mode:
            print(event["turn"], mode[event["kind"]], event["x"], event["y"], event["score"])
        if event["kind"] == "MOMENT_UNIT_KILLED_ASSISTED_BY_ADMIRAL":
            individual = dict(event["extra"])[save.type_id("MOMENT_DATA_GREAT_PERSON_INDIVIDUAL")]
            print(event["turn"], names[individual], event["x"] + 84*event["y"], event["score"])
    # The hostile emergency resolves before the opening graph is sampled.
    # Remaining T131 points follow it, including Magellan's assisted kill.
    ledgers = era_scores.scores(core, save)
    for span, expected in zip(("previous_previous", "previous", "current"),
                              (38, 122, 177), strict=True):
        score = ledgers[span][0]
        check(score["historic_moment"] == expected and score["eureka"] == 10
              and sum(score.values()) == expected + 10, f"{span} era breakdown")
    days = []
    for turn, graph in pair["graphs"]["ERASCORE"]:
        before = sum(e["score"] for e in events if e["turn"] < turn or
                     (e["turn"] == turn and e["kind"] == "MOMENT_EMERGENCY_WON_AS_TARGET"))
        extra = graph - before - len(days)
        check(extra in (0, 1), f"era score on {turn}")
        if extra:
            days.append(turn - 1)
    check(days == [51, 62, 64, 65, 71, 72, 77, 78, 79, 86], "Eureka intervals")
    print("Eureka points by preceding turn", days)
    for row in pair["turns"][-2:]:
        turn = row["turn"]
        prior = sum(e["score"] for e in events if e["turn"] < turn)
        print(turn, "prior moment awards", prior, "graph", row["era"],
              "population", sum(row["population"]), "score", row["score"])
    check(any(e["turn"] == 66 and e["kind"] == "MOMENT_PLAYER_GAVE_ENVOY_BECAME_SUZERAIN_FIRST_IN_WORLD"
              and list(dict(e["extra"]).values()) == [14] for e in events), "Bologna on turn 66")
    discovery, = [e for e in events if e["turn"] == 147 and e["score"]]
    check(discovery["kind"] == "MOMENT_TECH_RESEARCHED_IN_ERA_FIRST_IN_WORLD"
          and dict(discovery["extra"])[save.type_id("MOMENT_DATA_TECHNOLOGY")] == 55
          and (save.type_id("MOMENT_DATA_PLAYER_ERA"), save.type_id("ERA_ATOMIC")) in discovery["extra"],
          "first Atomic technology")
    for event in events:
        if event["turn"] >= 146 and event["score"]:
            print(event["turn"], event["kind"], event["score"])


if __name__ == "__main__":
    reader, finish, data, pair = map(Path, sys.argv[1:])
    sys.path.insert(0, str(reader / "tools/gotm"))
    import save

    audit(save, save.game_core(finish)[0], data, json.loads(pair.read_text()))
