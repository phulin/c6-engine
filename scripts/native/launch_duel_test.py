"""Local checks using the pinned Linux fixture, without launching the game."""
import ast
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from identity_replay import compare, participants
from map_replay import OPTIONS

from launch_duel import capital_selection, duel_overlay, packages, select_content, stage

SIBLINGS = Path(__file__).resolve().parents[3]


@unittest.skipUnless(all((SIBLINGS / name).exists() for name in (
    "c6-native-arena", "c6-re", "c6-assets-linux"
)), "requires the private Linux arena and its inputs")
class DuelTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        private = tempfile.TemporaryDirectory()
        cls.addClassCleanup(private.cleanup)
        cls.arena = stage(Path(private.name) / "arena", SIBLINGS, True)
        source = (cls.arena / "tools/benchmark.py").read_text()
        cls.pin = next(node.value.value for node in ast.parse(source).body
                       if isinstance(node, ast.Assign) and
                       getattr(node.targets[0], "id", None) == "PRIVATE_PIN")

    def fixture(self, name):
        return subprocess.check_output(["git", "show", f"{self.pin}:{name}"],
                                       cwd=SIBLINGS / "c6-re", text=True)

    def test_native_and_profile_match(self):
        native, profile = duel_overlay(self.fixture("native/linux/new_game_fixture.c"),
                                       self.fixture("tools/linux/new_game_fixture.py"))
        self.assertIn("initialize_seed(context,1)", native)
        self.assertIn("set_unsigned(values,*seed_key,UINT32_C(1))", native)
        self.assertIn("map_seed(map,UINT32_C(1))", native)
        self.assertIn('hash("CITY_STATE_COUNT"),2', native)
        self.assertIn('"LEADER_TRAJAN","LEADER_QIN"', native)
        self.assertIn("{2,2,2,2,2,2,2,4,0,6}", native)
        self.assertIn("sync_seed=1, map_seed=1,", profile)
        self.assertIn("city_states=2,", profile)
        self.assertIn("start=2,", profile)
        self.assertLess(profile.index("LEADER_TRAJAN"), profile.index("LEADER_QIN"))

    def test_content_selection_and_guards(self):
        ids = packages(SIBLINGS / "c6-assets-linux")
        self.assertEqual(len(ids), 17)
        source = select_content(self.fixture("native/linux/new_game_content.c"), ids)
        self.assertIn("enabled_count(game)!=i+1", source)
        self.assertIn("required_count(game)!=i+1", source)
        self.assertIn("strcmp(enabled,packages[i])", source)
        self.assertIn("strcmp(required,packages[i])", source)
        subprocess.run(["cc", "-x", "c", "-fsyntax-only", "-"], input=source,
                       text=True, check=True)

    def test_opening_trace_is_isolated_and_synchronous(self):
        arena = stage(self.arena.with_name("opening"), SIBLINGS, True, trace_opening=True)
        self.assertEqual(stage(arena, SIBLINGS, True, trace_opening=True), arena)
        with self.assertRaisesRegex(ValueError, "configuration changed"):
            stage(arena, SIBLINGS, True)
        with self.assertRaisesRegex(ValueError, "configuration changed"):
            stage(self.arena, SIBLINGS, True, trace_opening=True)
        source = (arena / "native/arena.c").read_text()
        prepare = source[source.index("int c6_arena_native_prepare("):]
        block = prepare[prepare.index('if(!status&&getenv("C6_ARENA_TRACE_RNG"))'):].split("}", 1)[0]
        self.assertLess(block.index("c6_rng_trace_install(module)"),
                        block.index("if(!status&&c6_rng_trace_start)c6_rng_trace_start();"))
        trace = (arena / "native/rng_trace.c").read_text()
        original = (self.arena / "native/rng_trace.c").read_text()
        self.assertNotEqual(trace, original)
        self.assertEqual(trace.replace("||!state_of(object).sync", ""), original)
        subprocess.run(["cc", "-fsyntax-only", "native/rng_trace.c"], cwd=arena, check=True)

    def test_identity_capture_is_opt_in(self):
        arena = stage(self.arena.with_name("identities"), SIBLINGS, True,
                      trace_opening=True, trace_identities=True)
        source = (arena / "tools/benchmark.py").read_text()
        self.assertEqual(source.count("C6_DUEL_CIV"), 1)
        self.assertNotIn("C6_DUEL_CIV", (self.arena / "tools/benchmark.py").read_text())
        compile(source, "benchmark.py", "exec")
        with self.assertRaisesRegex(ValueError, "configuration changed"):
            stage(arena, SIBLINGS, True, trace_opening=True)

    def test_orders_and_rng_checkpoints(self):
        arena = stage(self.arena.with_name("orders"), SIBLINGS, True,
                      trace_opening=True, trace_identities=True, trace_orders=True)
        with self.assertRaisesRegex(ValueError, "configuration changed"):
            stage(arena, SIBLINGS, True, trace_opening=True, trace_identities=True)
        subprocess.run(["cc", "-fsyntax-only", "native/arena.c", "native/rng_trace.c"],
                       cwd=arena, check=True)
        source = (arena / "native/arena.c").read_text()
        self.assertIn("C6_DUEL_BOUNDARY", source)
        self.assertIn("C6_DUEL_CIV", (arena / "tools/benchmark.py").read_text())
        for hook in ('"unit",options[selected]', '"production",options[chosen]',
                     'kind?"civic":"research",options[selected].name,-1', '"end_turn","end_turn"'):
            self.assertEqual(source.count(hook), 1)
        logger = source[source.index("extern unsigned duel_rng_count"):
                        source.index("static int research(int owner,int kind)")]
        harness = """
unsigned duel_rng_count(void) { return 920; }
int main(void) {
    duel_half=1;
    duel_order(918,62,"research","TECH_MINING",-1,-1,-1,-1,-1,-1,-1);
    duel_order(919,1,"unit","move",4294967295LL,2,3,3,3,2,3);
    duel_order(920,1,"end_turn","end_turn",-1,-1,-1,-1,-1,-1,-1);
}
"""
        binary = arena / "logger"
        subprocess.run(["cc", "-x", "c", "-", "-o", binary], check=True,
                       input="#include <stdio.h>\n" + logger + harness, text=True)
        result = subprocess.run([binary], check=True, text=True, capture_output=True)
        self.assertEqual(result.stderr.splitlines(), [
            "C6_DUEL_ORDER 0 1 1 unit move 4294967295 2 3 3 3 2 3",
            "C6_DUEL_RNG 0 919 920",
            "C6_DUEL_ORDER 1 1 1 end_turn end_turn -1 -1 -1 -1 -1 -1 -1",
            "C6_DUEL_RNG 1 920 920",
        ])

    def test_orders_without_opening_observer(self):
        arena = stage(self.arena.with_name("orders-only"), SIBLINGS, True, trace_orders=True)
        self.assertEqual(stage(arena, SIBLINGS, True, trace_orders=True), arena)
        source = (arena / "native/arena.c").read_text()
        self.assertIn("C6_DUEL_ORDER", source)
        self.assertNotIn("C6_DUEL_RNG", source)
        self.assertNotIn("C6_DUEL_ORDER", (self.arena / "native/arena.c").read_text())
        subprocess.run(["cc", "-fsyntax-only", "native/arena.c"], cwd=arena, check=True)

    def test_capitals_are_opt_in_and_traceable(self):
        for tracing in (False, True):
            arena = self.arena.with_name(f"capitals-{tracing}")
            flags = dict(trace_opening=tracing, trace_orders=tracing)
            stage(arena, SIBLINGS, True, **flags, found_capitals=True)
            with self.assertRaisesRegex(ValueError, "configuration changed"):
                stage(arena, SIBLINGS, True, **flags)
            source = (arena / "native/arena.c").read_text()
            self.assertNotIn("duel_found_pending", (self.arena / "native/arena.c").read_text())
            self.assertLess(source.index('external_policy_choose("unit"'),
                            source.index('if(duel_found_pending)'))
            self.assertLess(source.index('if(duel_found_pending)'),
                            source.index('struct candidate c=all[selected];'))
            subprocess.run(["cc", "-fsyntax-only", "native/arena.c"], cwd=arena, check=True)

    def test_capitals_override_once_per_opening_half(self):
        harness = """
#include <stdbool.h>
#include <stdio.h>
#include <string.h>
#include <assert.h>
#define crash_context(...) ((void)0)
#define policy_end(t) ((void)0)
static void noop(int ops) {}
static struct { void (*release)(int); } api = { noop };
static int ops;
static int research(int owner,int kind) { return owner+kind; }
static void activate(unsigned half) {
    crash_context(half,1,updates);
}
static int pick(int owner, unsigned used) {
    struct { const char *name; } options[]={{"move"},{"found_city"}};
    struct candidate { int id; } all[]={{5},{9}};
    unsigned selected=0;
    struct candidate c=all[selected];
    return c.id;
}
int main(void) {
    for(unsigned half=0;half<4;++half) {
        activate(half);
        assert(pick(half%2,2)==(half<2?9:5));
        assert(pick(half%2,2)==5);
    }
    activate(0);
    assert(pick(0,1)==298);
}
"""
        binary = self.arena / "capital-test"
        subprocess.run(["cc", "-x", "c", "-", "-o", binary], check=True,
                       input=capital_selection(harness), text=True)
        result = subprocess.run([binary], check=True, text=True, capture_output=True)
        self.assertIn("missing legal found_city", result.stderr)

    def test_reuse_checks_selection(self):
        self.assertEqual(stage(self.arena, SIBLINGS, True), self.arena)
        with self.assertRaisesRegex(ValueError, "configuration changed"):
            stage(self.arena, SIBLINGS, False)


class IdentityTest(unittest.TestCase):
    def setUp(self):
        scenario = dict(map_script="Pangaea.lua", map_size="MAPSIZE_DUEL", ruleset="RULESET_EXPANSION_2",
                        speed="GAMESPEED_STANDARD", handicap="DIFFICULTY_PRINCE", era="ERA_ANCIENT",
                        start_turn=0, sync_seed=1, map_seed=1, city_states=2,
                        slots=[dict(owner=0, team=0, leader="LEADER_TRAJAN"),
                               dict(owner=1, team=1, leader="LEADER_QIN")],
                        map_parameters=dict.fromkeys(OPTIONS, 2))
        self.runtime = {"configuration": {"new_game_fixture": {"scenario": scenario}},
                        "stderr": "\n".join(f"C6_DUEL_CIV {i} 0 CIVILIZATION_{name}"
                                            for i, name in enumerate(
                                                ["ROME", "CHINA", "AYUTTHAYA", "ZANZIBAR", "PALENQUE"]))}

    @patch("identity_replay.subprocess.check_output")
    def test_default_draw_and_seat_order(self, run):
        run.return_value = json.dumps({"city_states": ["Ayutthaya", "Zanzibar"]})
        self.assertTrue(compare(self.runtime))
        self.assertEqual(json.loads(run.call_args.kwargs["input"])["seats"], [])
        run.return_value = json.dumps({"city_states": ["Zanzibar", "Ayutthaya"]})
        self.assertFalse(compare(self.runtime))
        run.return_value = json.dumps({"city_states": ["Ayutthaya", "Zanzibar"]})
        self.runtime["stderr"] = self.runtime["stderr"].replace("ROME", "AMERICA")
        self.assertFalse(compare(self.runtime))

    def test_incomplete_or_duplicate(self):
        self.runtime["stderr"] += "\nC6_DUEL_CIV 3 0 CIVILIZATION_ZANZIBAR"
        with self.assertRaisesRegex(ValueError, "duplicate"):
            participants(self.runtime)
        self.runtime["stderr"] = ""
        with self.assertRaisesRegex(ValueError, "incomplete"):
            participants(self.runtime)


if __name__ == "__main__":
    unittest.main()
