"""Local checks using the pinned Linux fixture, without launching the game."""
import ast
from pathlib import Path
import subprocess
import tempfile
import unittest

from launch_duel import duel_overlay, packages, select_content, stage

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

    def test_reuse_checks_selection(self):
        self.assertEqual(stage(self.arena, SIBLINGS, True), self.arena)
        with self.assertRaisesRegex(ValueError, "configuration changed"):
            stage(self.arena, SIBLINGS, False)


if __name__ == "__main__":
    unittest.main()
