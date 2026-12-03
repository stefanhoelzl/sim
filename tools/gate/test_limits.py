"""The gate's speed check on fake numbers and a repository of its own: each test guards a stale file that passes or a
rise that goes unreported (tooling-guidelines.md)."""
import copy, pathlib, shutil, subprocess, sys, unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / "tools/gate"))
sys.path.insert(0, str(ROOT / "tools/bench"))
import bench  # noqa: E402
import speed  # noqa: E402
from common import BENCHMARKS  # noqa: E402

WORK = ROOT / "target/test-gate"


def numbers(**changed):
    base = {"generated": 1_000_000, "rust": 10_000, "forwardings": 2_000, "loads": 100_000, "stores": 90_000,
            "estimate": 281_000}
    return {"tools": {t: f"{t} 1.0" for t in bench.TOOLS}, "weights": dict(bench.WEIGHTS),
            "elfs": {b: f"{k:064x}" for k, b in enumerate(BENCHMARKS)},
            "benchmarks": {b: {**base, **changed.get(b, {})} for b in BENCHMARKS}}


class CurrentTest(unittest.TestCase):
    def judge(self, measured, tree=None):
        return speed.judge(tree or numbers(), measured, numbers())

    def test_a_current_file_passes(self):
        self.assertTrue(self.judge(numbers())[0])
        self.assertTrue(self.judge(numbers(crc32={"generated": 1_000_900, "estimate": 281_200}))[0])  # within 0.1 %

    def test_a_number_more_than_a_thousandth_off_is_stale(self):
        for name, base in numbers()["benchmarks"]["crc32"].items():
            for factor in (0.9985, 1.0015):
                if name == "forwardings":
                    factor = 1 + (factor - 1) * 2
                with self.subTest(name, factor=factor):
                    ok, detail = self.judge(numbers(crc32={name: round(base * factor)}))
                    self.assertFalse(ok)
                    self.assertIn("write it anew", detail)
                    self.assertIn("crc32", detail)

    def test_few_forwardings_must_be_equal(self):
        tree = numbers(crc32={"forwardings": 999})
        self.assertTrue(self.judge(numbers(crc32={"forwardings": 999}), tree)[0])
        self.assertFalse(self.judge(numbers(crc32={"forwardings": 1000}), tree)[0])
        self.assertFalse(self.judge(numbers(crc32={"forwardings": 1}), numbers(crc32={"forwardings": 0}))[0])

    def test_another_tool_cpu_or_elf_is_stale(self):
        for part, name in (("tools", "rustc"), ("tools", "cpu"), ("tools", "valgrind"), ("elfs", "ud")):
            other = copy.deepcopy(numbers())
            other[part][name] = "another"
            with self.subTest(name):
                ok, detail = self.judge(other)
                self.assertFalse(ok)
                self.assertIn(name, detail)

    def test_an_unusable_file_fails(self):
        ok, detail = speed.judge("format 2, not 1", numbers(), numbers())
        self.assertFalse(ok)
        self.assertIn("format 2", detail)


class CountingTest(unittest.TestCase):
    """The counting code's hash (counts.py) in the numbers (bench-prediction feature 1)."""

    def test_a_file_of_other_counting_code_fails(self):
        """Guards: numbers of other counting code taken as current."""
        self.assertIn("counting", bench.TOOLS)
        tree = numbers() | {"tools": numbers()["tools"] | {"counting": "other"}}
        ok, detail = speed.judge(tree, numbers(), numbers())
        self.assertFalse(ok)
        self.assertIn("counting", detail)
        self.assertIn(speed.ANEW, detail)

    def test_main_s_file_without_the_hash_is_not_comparable(self):
        """Guards: rises over numbers of other counting code reported as rises."""
        without = bench.text(numbers()).replace("counting = ", "other = ")
        ok, detail = speed.judge(numbers(), numbers(), speed.numbers(lambda: without))
        self.assertTrue(ok)
        self.assertIn("not comparable", detail)
        self.assertIn("counting", detail)


class RiseTest(unittest.TestCase):
    def judge(self, base=None, **changed):
        """The verdict on a tree whose file and numbers are CHANGED against main's, BASE."""
        return speed.judge(numbers(**changed), numbers(**changed), base or numbers())

    def test_a_rise_of_more_than_2_percent_is_reported_and_passes(self):
        for changed, worst in (({"estimate": 290_000}, "estimate +3.20 %"), ({"generated": 1_020_300}, "instructions +2.01 %"),
                               ({"rust": 31_000}, "instructions +2.08 %")):
            with self.subTest(changed):
                self.assertEqual(self.judge(crc32=changed),
                                 (True, f"against main: 1 of 20 rise more than 2 %, the worst crc32 {worst}"))
        _, detail = self.judge(crc32={"estimate": 290_000}, ud={"generated": 1_050_000}, st={"estimate": 288_000})
        self.assertIn("3 of 20 rise more than 2 %, the worst ud instructions +4.95 %", detail)

    def test_a_rise_below_2_percent_and_a_fall_are_not_reported(self):
        for changed in ({"estimate": 286_000}, {"generated": 1_019_000}, {"estimate": 1_000, "generated": 5_000}):
            with self.subTest(changed):
                self.assertEqual(self.judge(crc32=changed), (True, "against main: 0 of 20 rise more than 2 %"))

    def test_nothing_comparable_is_said_with_its_reason(self):
        other = numbers() | {"tools": numbers()["tools"] | {"rustc": "rustc 0.9"}}
        for base, words in (("no local main", "no local main"), (other, "rustc")):
            with self.subTest(words):
                ok, detail = self.judge(base, crc32={"estimate": 900_000})
                self.assertTrue(ok)
                self.assertIn("not comparable", detail)
                self.assertIn(words, detail)


class MainTest(unittest.TestCase):
    """main's file, in a repository whose commits hold a file of their own name each."""

    def setUp(self):
        self.root = WORK / self.id().rsplit(".", 1)[-1]
        shutil.rmtree(self.root, ignore_errors=True)
        (self.root / "bench").mkdir(parents=True)
        self.git("init", "-q", "-b", "main")
        self.git("commit", "-q", "--allow-empty", "-m", "no file")

    def git(self, *args):
        subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", *args], cwd=self.root, check=True,
                       capture_output=True, stdin=subprocess.DEVNULL, timeout=60)

    def commit(self, name):
        (self.root / bench.PATH).write_text(name)
        self.git("add", "-A")
        self.git("commit", "-q", "-m", name)

    def test_main_s_own_commit_compares_with_its_parent_and_another_with_main(self):
        self.commit("m1")
        self.commit("m2")
        self.assertEqual(speed.main_text(self.root), "m1")
        self.git("checkout", "-q", "--detach")
        self.assertEqual(speed.main_text(self.root), "m1")
        self.git("checkout", "-q", "-b", "feature")
        self.commit("f1")
        self.commit("f2")
        self.assertEqual(speed.main_text(self.root), "m2")

    def test_no_file_on_main_or_no_main_is_said(self):
        self.git("checkout", "-q", "-b", "feature")
        self.commit("f1")
        self.assertIn("no bench/numbers.toml", speed.numbers(lambda: speed.main_text(self.root)))
        self.git("branch", "-D", "main")
        self.assertEqual(speed.numbers(lambda: speed.main_text(self.root)), "no local main")


if __name__ == "__main__":
    unittest.main()
