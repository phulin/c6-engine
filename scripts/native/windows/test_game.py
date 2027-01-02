"""Check the ordering of native AI inputs relative to simulated draws."""

import json
import struct
import unittest
from pathlib import Path
from unittest.mock import patch

from boundaries import labels
from congress import ballots
from promises import decisions, warning
from timeline import draw_source, request_details, records, transitions
from game import canceled_order, selected_belief, replay, rivers, work_created


class Rivers(unittest.TestCase):
    def test_name_after_unused_river_id(self):
        # Two River v4 records with IDs 0 and 2, as in the gap on seed 59.
        fields = [4, 3, 2,
                  4, -1, 0, 2, 300, 301, 0, -1, 0, 0, 0, 0, 0,
                  4, 55, 2, 2, 400, 401, 0, 0, 0, 0, 0, 0, 0]
        data = struct.pack(f"<I5sI{len(fields)}i", 5, b"River", 4 * len(fields), *fields)
        opening = rivers(data)
        self.assertEqual(opening[2][1], (400, 401))
        with patch("boundaries.territories", return_value=[]):
            names = labels(data, {"seats": []}, {}, (), opening)
        self.assertEqual(names["named_rivers"], [2])


class Congress(unittest.TestCase):
    def test_votes_keep_the_losing_option_and_individual_targets(self):
        header = [11, 1, 121, -1, 122, 1, 7]
        counts = [1, 3] + [0] * 62
        options = [1, 2] + [-1] * 62
        candidates = [2, 0, 1] * 2 + [0] * 62
        targets = [0, 1] + [0] * 62
        fields = (header + counts + [42, 99, 1] + options
                  + [1, 2, 1] + candidates + targets + [0])
        data = struct.pack(f"<{len(fields)}i", *fields)
        issue = "WC_RES_BORDER_CONTROL"
        self.assertEqual(ballots(data, 121, {42: issue}), [
            dict(owner=0, issue=issue, support=True, target=0, votes=1),
            dict(owner=1, issue=issue, support=False, target=1, votes=3),
        ])

        # A special session leaves the previous resolutions in the save.
        fields[3] = 122
        fields[-1] = 1
        fields += [6, 1, -2, 3] + [0] * 62 + [1, 51, 1, 51, 0, 122]
        data = struct.pack(f"<{len(fields)}i", *fields)
        aid = "WC_EMERGENCY_REQUEST_AID"
        self.assertEqual(ballots(data, 122, {42: issue, 51: aid}, special=True), [
            dict(owner=0, issue=aid, support=False, target=1, votes=2),
            dict(owner=1, issue=aid, support=True, target=1, votes=3),
        ])


class Promises(unittest.TestCase):
    def test_same_turn_refunds_consume_distinct_topics(self):
        # Windows 68, 1862258 and 1862261
        choices = [(4, "excavation", False), (4, "settlement", False)]
        refund = dict(owner=5, reason=9)
        for event, topic in [(1862258, "excavation"), (1862261, "settlement")]:
            request = dict(owner=5, event_index=event)
            ask, reply = warning(choices, request, refund)
            self.assertEqual((ask["target"], ask["topic"]), (4, topic))
            self.assertEqual((reply["owner"], reply["topic"], reply["accept"]), (4, topic, False))
        self.assertEqual(choices, [])
        with self.assertRaises(ValueError):
            list(warning(choices, request, refund))

    def test_refund_grievance_selects_the_refusing_player(self):
        # Windows 74, 1638035 and 1638038
        choices = [(5, "settlement", False), (2, "settlement", False)]
        request = dict(owner=0, event_index=1638035)
        refund = dict(owner=0, reason=9)
        with self.assertRaises(ValueError):
            list(warning(choices, request, refund))
        ask, reply = warning(choices, request, refund, refused_by=2)
        self.assertEqual((ask["target"], reply["owner"]), (2, 2))
        self.assertEqual(choices, [(5, "settlement", False)])

    def test_current_reply_is_distinct_from_history(self):
        topic = -279009087
        fields = [
            1, 2, 1, 1, topic, 50, 115, 1, -1,
            1, 2, 1, 1, topic, 2, 102, 115,
            1, 2, 1, 1, topic, 50, 115, 0, -1,
        ]
        data = struct.pack(f"<{len(fields)}i", *fields)
        self.assertEqual(decisions(data, 0, len(data), 115), [(2, "conversion", False)])
        self.assertIsNone(decisions(data, 0, len(data), 114))


class GreatWorks(unittest.TestCase):
    def test_native_identity_is_distinct_from_building_and_unit(self):
        row = dict(event_index=413082, turn=108, payload=(
            "050000003c8e468c0000000001000021080000003d0000001200000049a1e5a10300000000000000"
            "000000000000000072c3fba102000000000000000000000002000000e4f3fcd60200000000000000"
            "0000000001000000b78b54f00004000001000021080000000000010009001c00"
        ))
        self.assertEqual(
            work_created(row),
            dict(kind="work_created", turn=108, event_index=413082, x=61, y=18,
                 owner=0, creator=1835017, work=2, building=1),
        )


class CanceledOrders(unittest.TestCase):
    def test_roman_fort_order_deactivation(self):
        # Standard 43, 233682. Build Improvement uses the operation hash,
        # independent of the specific improvement named in the request.
        ref = bytes.fromhex("b78b54f0000400000100002108000000")
        payload = bytes(60) + struct.pack("<I", 0x1D60E778) + ref
        row = dict(event_index=233682, step=1316, turn=74)
        row["payload"] = (payload + struct.pack("<HHI", 2, 1, 1114114)).hex()
        cancel = canceled_order(row)
        self.assertEqual(cancel["name"], "cancel_build_improvement")
        self.assertEqual((cancel["owner"], cancel["unit"]), (2, 1114114))

    def test_swap_deactivation_preserves_the_unit_reference(self):
        # Standard 46, 235681. The operation hash precedes the unit reference.
        ref = bytes.fromhex("b78b54f0000400000100002108000000")
        payload = bytes(60) + struct.pack("<I", 0x7FA205D1) + ref
        row = dict(event_index=9, step=4, turn=3)
        row["payload"] = (payload + struct.pack("<HHI", 5, 1, 983041)).hex()
        self.assertEqual(
            canceled_order(row),
            dict(kind="action", name="cancel_swap", owner=5, unit=983041,
                 event_index=9, step=4, turn=3),
        )
        row["payload"] = (payload + struct.pack("<HHI", 5, 2, 983041)).hex()
        with self.assertRaises(ValueError):
            canceled_order(row)


class Timeline(unittest.TestCase):
    @patch("timeline.draw_sources", return_value={b"NameManager::GetUnitNamePart": {"gameplay"}})
    def test_veteran_names_belong_to_the_calling_ai(self, _):
        purpose = "NameManager::GetUnitNamePart"
        for caller in ("4ce8d7", "4c2064"):
            self.assertEqual(draw_source(purpose, ["231f16", "231385", "2312a9", caller]), "controller")
        self.assertEqual(draw_source(purpose, ["231f16"]), "gameplay")

    def test_nested_slot_review_returns_before_outer_policy(self):
        trace = [b'{"event_index":1,"step":8,"turn":4,"kind":"action","name":"government"}',
                 b'{"event_index":2,"step":8,"turn":4,"kind":"action","name":"slot_policy"}',
                 b'{"event_index":3,"step":8,"turn":4,"kind":"event"}']
        calls = [
            dict(event_index=1, name="policy_review", owner=2, civic=0, scope=1, parent=0),
            dict(event_index=1, name="government", scope=1, callers=[]),
            dict(event_index=2, name="policy_review", owner=2, civic=-1, scope=2, parent=1),
            dict(event_index=2, name="reaction_end", owner=2, scope=2),
            dict(event_index=2, name="slot_policy", scope=1, callers=[]),
            dict(event_index=3, name="reaction_end", owner=2, scope=1),
        ]
        def project(items):
            return [a for _, _, a in records(trace, map(json.dumps, items), iter(()), ["A"]) if a]

        self.assertEqual([r["scope"] for r in project(calls)], [1, 1, 2, 2, 1, 1])
        for bad in (calls[:-1], calls[:3] + calls[4:], calls[:2] + [dict(calls[2], parent=0)] + calls[3:]):
            with self.assertRaises(ValueError):
                project(bad)

    def test_belief_input_belongs_to_the_call_that_selected_it(self):
        trace = [b'{"event_index":1,"step":8,"turn":4,"kind":"event","hash":"486d648e"}',
                 b'{"event_index":2,"step":8,"turn":4,"kind":"event"}']
        calls = [dict(event_index=1, name="belief_earned", owner=2, scope=1, parent=0),
                 dict(event_index=2, name="reaction_end", owner=2, scope=1)]
        rows = [r for _, _, r in records(trace, map(json.dumps, calls), iter(()), []) if r]
        self.assertEqual([r["name"] for r in rows], ["belief_earned", "add_belief", "reaction_end"])
        self.assertEqual((rows[1]["owner"], rows[1]["scope"]), (2, 1))

    def test_checkpoint_after_selection_before_income(self):
        def phase(name, player=0):
            return dict(kind="phase", name=name, owner=player, event_index=1)

        rows = [phase(k) for k in ("selected", "activate", "controller", "ready", "deactivate")]
        rows += [dict(kind="action", name="finish_moves"), phase("closed"),
                 phase("selected", 1), dict(kind="frame"), phase("activate", 1)]
        result = list(transitions(rows))
        self.assertEqual(result[5]["kind"], "effect")
        self.assertEqual(result[8]["selected"], 1)
        self.assertEqual(result[9]["phase"], "opening")
        with self.assertRaises(ValueError):
            list(transitions(rows[:5] + [phase("closed", 1)]))
        with self.assertRaises(ValueError):
            list(transitions(rows[:4] + [dict(kind="frame")]))

    def test_only_independent_cancellations_are_controller_inputs(self):
        def phase(name):
            return dict(kind="phase", owner=7, name=name)

        empty = dict(kind="queue_empty", owner=7, city=65536)
        rows = [
            phase("selected"), phase("activate"), empty.copy(), phase("controller"),
            dict(empty, owner=6), empty.copy(),
            dict(kind="action", owner=7, city=65537, name="city_operation"),
            dict(empty, city=65537), phase("ready"), empty.copy(),
        ]
        self.assertEqual([(r["name"], r["city"]) for r in transitions(rows)
                          if r["kind"] == "action"],
                         [("production_clear", 65536), ("city_operation", 65537)])

    def test_appointment_includes_its_base_promotion(self):
        rows = [
            dict(kind="action", event_index=9, name="player_operation", processed_at=15),
            dict(kind="action", event_index=10, name="appoint_governor"),
            dict(kind="action", event_index=12, name="promote_governor"),
            dict(kind="action", event_index=16, name="research"),
        ]
        result = list(transitions(rows))
        self.assertEqual([r["kind"] for r in result], ["action", "effect", "effect", "action"])
        self.assertEqual([r["parent_action"] for r in result[1:3]], [9, 9])

    def test_foreign_research_choice_inside_patronage_is_an_input(self):
        rows = [
            dict(kind="action", event_index=9, name="player_operation", processed_at=15, owner=0),
            dict(kind="action", event_index=12, name="research", scope=613, owner=1),
        ]
        self.assertEqual(list(transitions(rows))[-1]["kind"], "action")

    def test_player_request_is_distinct_from_execution(self):
        rejected = dict(name="player_operation", hash="5229c613", event_index=11, owner=5, step=7)
        accepted = dict(rejected, hash="f97c278b", event_index=14)
        payload = struct.pack("<20xI16xi", int(accepted["hash"], 16), 5)
        receipt = dict(hash="059d6cc2", event_index=17, step=7, payload=payload.hex())

        def records(*rows):
            return [json.dumps(row, separators=(",", ":")).encode() for row in rows]

        self.assertEqual(request_details(records(rejected, accepted, receipt)), ({11: None, 14: 17}, {}))
        with self.assertRaises(ValueError):
            request_details(records(rejected, receipt))
        with self.assertRaises(ValueError):
            request_details(records(dict(accepted, owner=4), receipt))

    def test_mission_records_both_controllers_even_on_rejection(self):
        trace = [b'{"event_index":1,"step":12,"turn":2,"kind":"event"}']
        offer = dict(event_index=1, owner=3, target=4, name="offer_delegation")
        reply = dict(event_index=1, owner=4, target=3, name="mission_reply", answer=2)

        def inputs(*calls):
            return [a for _, _, a in records(trace, map(json.dumps, calls), iter([]), []) if a]

        decisions = inputs(offer, reply)
        self.assertEqual([a["owner"] for a in decisions], [3, 4])
        self.assertEqual(decisions[1]["answer"], 2)
        with self.assertRaises(ValueError):
            inputs(offer, dict(reply, owner=1))
        with self.assertRaises(ValueError):
            inputs(offer)

    def test_set_mission_is_an_observation(self):
        rows = [dict(kind="action", name=name, flag=1) for name in ("embassy", "delegation")]
        self.assertEqual([r["kind"] for r in transitions(rows)], ["effect", "effect"])

    def test_opening_movement_is_an_effect(self):
        rows = [dict(kind="phase", owner=1, name=name) for name in ("selected", "activate")]
        rows.append(dict(kind="action", name="finish_moves"))
        self.assertEqual(list(transitions(rows))[-1]["kind"], "effect")

    @patch("timeline.draw_sources", return_value={b"Random Civic Choice": {"controller"}})
    def test_inline_civic_choices_keep_execution_order_at_same_event(self, _):
        trace = [b'{"event_index":1,"step":5,"turn":3,"kind":"event"}']
        calls = [dict(event_index=1, name="policy_review", owner=2, civic=0, scope=1, parent=0),
                 dict(event_index=1, name="draw", scope=1, draw=0, callers=["418a51"]),
                 dict(event_index=1, name="next_civic", scope=1, owner=2, civic=0, choice=1),
                 dict(event_index=1, name="reaction_end", scope=1, owner=2)]
        draws = iter(["1 0 0 3 418a51 Random Civic Choice"])
        rows = [a for _, _, a in records(trace, map(json.dumps, calls), draws, ["A","B"])]
        self.assertEqual([a["kind"] for a in rows[:-1]], ["review", "draw", "input", "reaction_end"])
        self.assertEqual((rows[2]["civic"], rows[2]["key"]), ("A", "B"))
        with self.assertRaises(ValueError):
            list(records(trace, map(json.dumps, calls), iter(["1 0 0 3 11c73b"]), ["A","B"]))

    def test_draw_order_and_count(self):
        first = dict(kind="frame", random=[0,0])
        draw = dict(kind="draw", seed=0, draw=0, event_index=2)
        last = dict(kind="frame", random=[12345,1], file="end")
        with patch("game.prepare", return_value=[first,draw,last]):
            self.assertEqual(list(replay(Path()))[1], draw)
            last["random"][1] += 1
            with self.assertRaises(ValueError):
                list(replay(Path()))


class ReligionChoices(unittest.TestCase):
    def test_belief_is_a_collection_index_owned_by_the_founder(self):
        keys = ["BELIEF_CHORAL_MUSIC", "BELIEF_CATHEDRAL"]
        event = {"payload": struct.pack("<I36xi16xi", 3, 1, 4).hex()}
        self.assertEqual(selected_belief(event, 4, keys), keys[1])
        with self.assertRaises(ValueError):
            selected_belief(event, 3, keys)
        with self.assertRaises(ValueError):
            selected_belief(event, 4, keys[:1])
        with self.assertRaises(ValueError):
            selected_belief({"payload": event["payload"][:-2]}, 4, keys)
