#!/usr/bin/env python3
"""Replay same-turn XP2 upgrade replacements from the CIVVIS October audits."""

import argparse
from collections import Counter, defaultdict
import gzip
import json
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]


def read(path):
    with gzip.open(path, "rt", encoding="utf-8") as stream:
        return json.load(stream)


def transitions(directory):
    pilot = read(directory / "2026-10-24-upgrade-material-reserve.native-upgrade-audit.json.gz")
    for run in pilot["runs"]:
        for row in run["rows"]:
            if row["classification"] == "unique_exact_successor_with_veteran_match":
                before, after = [
                    json.loads(run["native_states"][str((p["turn"], p["frame"]))]["text"])
                    for p in (row, row["checked_on"])
                ]
                yield before, after, row["order"], row["replacement_candidates"]

    for path in sorted(directory.glob("2026-10-25-capital-watch-slinger-native-trial.game-*-upgrades.json.gz")):
        for row in read(path)["upgrades"]:
            if row["classification"] == "unique_exact_successor":
                yield row["before_state"], row["after_state"], row["order"], row["candidates"]


def cases(directory):
    groups = defaultdict(list)
    for a, b, order, candidates in transitions(directory):
        if a["turn"] != b["turn"]:
            continue
        assert a["run"] == b["run"] and a["frame"] < b["frame"]
        assert order["verb"] == "UPGRADE"
        old = {unit["id"]: unit for unit in a["units"]}
        new = {unit["id"]: unit for unit in b["units"]}
        src = old[order["subject"]]
        assert src["id"] not in new
        dst, = [new[i] for i in new.keys() - old.keys()
                if new[i]["kind"] == src["upgrade_to"]
                and (src["x"], src["y"]) == (new[i]["x"], new[i]["y"])]
        assert candidates == [dst]
        if dst["kind"] == "UNIT_COLOMBIAN_LLANERO":
            continue
        key = f'{a["run"]}/{a["turn"]}/{a["frame"]}/{b["frame"]}'
        groups[key].append((a, b, src, dst))

    # A poll can contain several orders and unrelated transactions. Report
    # balance agreement independently of quote and replacement agreement.
    totals = Counter()
    for key, batch in groups.items():
        a, b, _, _ = batch[0]
        gold = sum(src["upgrade_cost"] for _, _, src, _ in batch)
        totals["gold polls"] += 1
        totals["gold matched"] += a["gold"] - b["gold"] == gold
        materials = Counter()
        for _, _, src, dst in batch:
            if src["upgrade_resource_cost"]:
                materials[src["upgrade_resource"]] += src["upgrade_resource_cost"]
            totals["veterans"] += bool(src["promotions"])
            totals["wounded"] += src["hp"] < 100
            yield dict(key=key, src=src, dst=dst, techs=a["techs"], civics=a["civics"],
                       policies=sorted(set(a["policies"]) & {
                           "POLICY_PROFESSIONAL_ARMY", "POLICY_RETINUES",
                           "POLICY_FORCE_MODERNIZATION"}))
        for kind, charge in materials.items():
            if "strategic_resources" in a and "strategic_resources" in b:
                totals["material polls"] += 1
                delta = a["strategic_resources"].get(kind, 0) - b["strategic_resources"].get(kind, 0)
                totals["material matched"] += delta == charge
    print(dict(totals), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--civvis", type=Path, default=ROOT.parent / "CIVVIS")
    rows = list(cases(parser.parse_args().civvis.resolve() / "docs/eval"))
    print(len(rows), "same-turn common replacements", flush=True)
    with tempfile.NamedTemporaryFile("w", encoding="utf-8") as stream:
        json.dump(rows, stream)
        stream.flush()
        subprocess.run(
            ["cargo", "nextest", "run", "--locked", "-p", "c6-sim", "--lib",
             "--run-ignored", "only", "--no-capture", "civvis_upgrade::recorded"],
            cwd=ROOT, check=True, env=dict(os.environ, CIVVIS_UPGRADE=stream.name),
        )


if __name__ == "__main__":
    main()
