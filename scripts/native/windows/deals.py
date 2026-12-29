"""Match working deals from a Windows probe to their native confirmations."""

import json
import struct


def same_event(left, right):
    if not left:
        return False
    if left == right:
        return True
    a, b = json.loads(left), json.loads(right)
    if a["kind"] == b["kind"] == "frame":
        # C6_ROUTES_ONLY still serializes the frame but omits its filename.
        a.pop("file")
        b.pop("file")
    elif a["kind"] == b["kind"] == "event" and a["hash"] != "01c9372d":
        # Opaque notifications can contain uninitialized variant padding.
        # Compare event identity and timing, and all action/result fields.
        a.pop("payload", None)
        b.pop("payload", None)
    return a == b


def verify_prefix(run, other):
    with (
        (run / "native.jsonl").open("rb") as base,
        (other / "native.jsonl").open("rb") as probe,
    ):
        last = None
        for i, line in enumerate(probe):
            if not same_event(next(base, b""), line):
                raise ValueError(f"deal recording differs at event {i}")
            last = line
        if not last or json.loads(last)["kind"] not in ("frame", "footer"):
            raise ValueError("incomplete deal recording")
        end = json.loads(last)["event_index"]
    with (
        (run / "draws.txt").open("rb") as base,
        (other / "draws.txt").open("rb") as probe,
    ):
        for i, line in enumerate(probe):
            if next(base, None) != line:
                raise ValueError(f"deal recording differs at draw {i}")
        extra = next(base, None)
        if extra and int(extra.split()[0]) <= end:
            raise ValueError("deal recording missing draws")
    return end


def read_deals(run, source, resources):
    source = source or run
    end = None if source == run else verify_prefix(run, source)
    path = source / "deals.jsonl"
    if end is None and not path.exists():
        return {}
    deals = {}
    for line in path.read_bytes().splitlines():
        deal = json.loads(line)
        event = deal["event_index"]
        if event in deals or (end is not None and event > end):
            raise ValueError(f"invalid deal event {event}")
        for item in deal["items"]:
            if "resource" in item:
                index = item["resource"]
                if not 0 <= index < len(resources):
                    raise ValueError(f"unknown resource index {index}")
                item["resource"] = resources[index].removeprefix("RESOURCE_").lower()
        deals[event] = deal
    return deals


def deal_effect(pending, row):
    # EnactWorkingDeal can call into diplomacy and displace units before
    # reporting its confirmation. These calls belong to the settlement.
    if row["kind"] in ("event", "notification"):
        return
    if row["kind"] == "action" and row["name"] in (
        "declare_war",
        "make_peace",
        "damage",
        "finish_moves",
        "slot_policy",
    ):
        pending.setdefault("effects", []).append(row)
        return
    if row["kind"] == "result" and any(
        a["event_index"] == row["action"] and a["kind"] == "action"
        for a in pending.get("effects", ())
    ):
        pending["effects"].append(row)
        return
    raise ValueError(f"unexpected record within deal at {row['event_index']}")


def confirmed_deal(row, pending):
    data = bytes.fromhex(row["payload"])
    owner = struct.unpack_from("<i", data, 40)[0]
    target = struct.unpack_from("<i", data, 60)[0]
    # The working instance can list the players in the opposite order
    # (Standard 45, 322927). The confirmation names the enacting player
    # first. Each item independently specifies the direction of payment.
    if owner == target or (
        pending and {owner, target} != {pending["owner"], pending["target"]}
    ):
        raise ValueError("working deal partners disagree with native confirmation")
    return {
        "kind": "action",
        "name": "deal",
        "owner": owner,
        "target": target,
        "turn": row["turn"],
        "step": row["step"],
        "event_index": row["event_index"],
        "items": pending["items"] if pending else None,
        "effects": pending.get("effects", []) if pending else [],
    }
