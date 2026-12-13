"""The gate's speed check on fake numbers and a repository of its own: each test guards a stale file that passes or a
rise that goes unreported (tooling-guidelines.md)."""
import copy, pathlib, shutil, subprocess, sys, unittest
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / "tools/gate"))
sys.path.insert(0, str(ROOT / "tools/bench"))
import bench  # noqa: E402
import speed  # noqa: E402
from common import BENCHMARKS  # noqa: E402

WORK = ROOT / "target/test-gate"


def numbers(**changed):
    base = {"generated": 1_000_000, "rust": 10_000}
    return {"tools": {t: f"{t} 1.0" for t in bench.TOOLS},
            "elfs": {b: f"{k:064x}" for k, b in enumerate(BENCHMARKS)},
            "benchmarks": {b: {**base, **changed.get(b.replace("-", "_"), {})} for b in BENCHMARKS}}


class CurrentTest(unittest.TestCase):
    def judge(self, measured, tree=None):
        return speed.judge(tree or numbers(), measured, numbers())

    def test_a_current_file_passes(self):
        self.assertTrue(self.judge(numbers())[0])
        self.assertTrue(self.judge(numbers(embench_crc32={"generated": 1_000_900}))[0])  # within 0.1 %

    def test_a_number_more_than_a_thousandth_off_is_stale(self):
        for name, base in numbers()["benchmarks"]["embench-crc32"].items():
            for factor in (0.9985, 1.0015):
                with self.subTest(name, factor=factor):
                    ok, detail = self.judge(numbers(embench_crc32={name: round(base * factor)}))
                    self.assertFalse(ok)
                    self.assertIn("write it anew", detail)
                    self.assertIn("embench-crc32", detail)

    def test_another_tool_or_elf_is_stale(self):
        for part, name in (("tools", "rustc"), ("tools", "libc"), ("tools", "valgrind"), ("elfs", "embench-ud")):
            other = copy.deepcopy(numbers())
            other[part][name] = "another"
            with self.subTest(name):
                ok, detail = self.judge(other)
                self.assertFalse(ok)
                self.assertIn(name, detail)

    def test_main_s_file_with_a_cpu_and_another_valgrind_is_stale(self):
        """Guards: the file with `cpu` (written before it left the tools) taken as current under another valgrind."""
        held = bench.text(numbers()).replace("[tools]\n", '[tools]\ncpu = "CPU A"\n')
        other = copy.deepcopy(numbers())
        other["tools"]["valgrind"] = "valgrind-3.23.0"
        ok, detail = speed.judge(speed.numbers(lambda: held), other, numbers())
        self.assertFalse(ok)
        self.assertIn("valgrind", detail)
        self.assertIn(speed.ANEW, detail)
        self.assertTrue(speed.judge(speed.numbers(lambda: held), numbers(), numbers())[0])

    def test_an_unusable_file_fails(self):
        ok, detail = speed.judge("format 2, not 1", numbers(), numbers())
        self.assertFalse(ok)
        self.assertIn("format 2", detail)


class RiseTest(unittest.TestCase):
    def judge(self, base=None, **changed):
        """The verdict on a tree whose file and numbers are CHANGED against main's, BASE."""
        return speed.judge(numbers(**changed), numbers(**changed), base or numbers())

    def test_a_rise_of_more_than_2_percent_is_reported_and_passes(self):
        for changed, worst in (({"generated": 1_020_300}, "instructions +2.01 %"),
                               ({"rust": 31_000}, "instructions +2.08 %")):
            with self.subTest(changed):
                self.assertEqual(self.judge(embench_crc32=changed),
                                 (True, f"against main: 1 of {len(BENCHMARKS)} rise more than 2 %, the worst embench-crc32 {worst}"))
        _, detail = self.judge(embench_crc32={"generated": 1_030_000}, embench_ud={"generated": 1_050_000}, embench_st={"rust": 40_000})
        self.assertIn(f"3 of {len(BENCHMARKS)} rise more than 2 %, the worst embench-ud instructions +4.95 %", detail)

    def test_a_rise_below_2_percent_and_a_fall_are_not_reported(self):
        for changed in ({"generated": 1_019_000}, {"rust": 29_000}, {"generated": 5_000}):
            with self.subTest(changed):
                self.assertEqual(self.judge(embench_crc32=changed), (True, f"against main: 0 of {len(BENCHMARKS)} rise more than 2 %"))

    def test_nothing_comparable_is_said_with_its_reason(self):
        other = numbers() | {"tools": numbers()["tools"] | {"rustc": "rustc 0.9"}}
        for base, words in (("no local main", "no local main"), (other, "rustc")):
            with self.subTest(words):
                ok, detail = self.judge(base, embench_crc32={"generated": 2_000_000})
                self.assertTrue(ok)
                self.assertIn("not comparable", detail)
                self.assertIn(words, detail)


class RealtimeTest(unittest.TestCase):
    """The approximate realtime factors in the check's line."""

    def check(self, factors, tree):
        log = WORK / self.id().rsplit(".", 1)[-1]
        log.parent.mkdir(parents=True, exist_ok=True)
        log.write_text("")
        with mock.patch.object(bench, "measure", lambda *_: numbers()), \
                mock.patch.object(bench, "realtime", lambda _: factors), \
                mock.patch.object(bench, "tree_text", lambda _: bench.text(tree)), \
                mock.patch.object(speed, "main_text", lambda _: bench.text(numbers())):
            return speed.check(None)(log)

    def test_the_verdict_ignores_the_factors(self):
        """Guards: a factor, however low, or none at all, that fails the gate or passes a stale file."""
        for factors, words in (({}, "realtime -"), ({b: (9.0, "2026-12-01") for b in BENCHMARKS}, "median ~9.00"),
                               ({b: (0.001, "2026-12-01") for b in BENCHMARKS}, "median ~0.00, min ~0.00, max ~0.00")):
            for tree, passes in ((numbers(), True), (numbers(embench_ud={"rust": 1}), False)):
                with self.subTest(words, passes=passes):
                    ok, detail = self.check(factors, tree)
                    self.assertEqual(ok, passes)
                    self.assertIn(words, detail)
                    self.assertIn(f"0 of {len(BENCHMARKS)} rise" if passes else speed.ANEW, detail)


class SummaryTest(unittest.TestCase):
    """The table as Markdown in the job summary: each test guards a change it hides or a stale file it leaves out."""

    def check(self, tree, base):
        log = WORK / self.id().rsplit(".", 1)[-1]
        log.parent.mkdir(parents=True, exist_ok=True)
        log.write_text("")
        summary = log.with_suffix(".md")
        summary.unlink(missing_ok=True)
        with mock.patch.object(bench, "measure", lambda *_: numbers(embench_crc32={"generated": 1_030_000},
                                                                     embench_ud={"generated": 950_000},
                                                                     embench_st={"generated": 1_015_000})), \
                mock.patch.object(bench, "realtime", lambda _: {}), \
                mock.patch.object(bench, "tree_text", lambda _: bench.text(tree)), \
                mock.patch.object(speed, "main_text", lambda _: bench.text(base)):
            ok, _ = speed.check(None, summary=summary)(log)
        return ok, summary.read_text()

    def row(self, md, b):
        return next(line for line in md.splitlines() if line.startswith(f"| {b} |"))

    def test_a_rise_and_a_fall_over_2_percent_are_marked_and_the_rest_not(self):
        measured = numbers(embench_crc32={"generated": 1_030_000}, embench_ud={"generated": 950_000},
                           embench_st={"generated": 1_015_000})
        ok, md = self.check(measured, numbers())
        self.assertTrue(ok)
        self.assertTrue(md.startswith("<details open>"))
        self.assertIn("1 🔺 and 1 🟢", md)
        self.assertIn("over the limit: embench-crc32", md)
        self.assertIn("| 1040000 | 🔺 **+2.97 %** |", self.row(md, "embench-crc32"))
        self.assertIn("| 960000 | 🟢 **-4.95 %** |", self.row(md, "embench-ud"))
        for b in ("embench-st", "coremark", "all"):
            with self.subTest(b):
                self.assertNotIn("**", self.row(md, b))
        self.assertEqual(len(self.row(md, "coremark").split("|")), 2 + 8)  # benchmark, 3 × number and change, realtime

    def test_nothing_over_2_percent_is_closed(self):
        measured = numbers(embench_crc32={"generated": 1_030_000}, embench_ud={"generated": 950_000},
                           embench_st={"generated": 1_015_000})
        _, md = self.check(measured, measured)
        self.assertTrue(md.startswith("<details>"))
        self.assertIn("0 🔺 and 0 🟢", md)

    def test_a_stale_file_still_shows_the_table(self):
        ok, md = self.check(numbers(), numbers())
        self.assertFalse(ok)
        self.assertIn("| embench-crc32 | 1030000 |", md)

    def test_nothing_comparable_shows_no_change_and_says_why(self):
        measured = numbers(embench_crc32={"generated": 1_030_000}, embench_ud={"generated": 950_000},
                           embench_st={"generated": 1_015_000})
        _, md = self.check(measured, numbers() | {"tools": numbers()["tools"] | {"rustc": "rustc 0.9"}})
        self.assertIn("not comparable with main: rustc", md)
        self.assertNotIn("change", md.split("</summary>")[1])
        self.assertNotIn("🔺", md)
        self.assertEqual(len(self.row(md, "embench-crc32").split("|")), 2 + 5)  # benchmark, 3 numbers, realtime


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
