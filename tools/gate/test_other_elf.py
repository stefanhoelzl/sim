"""The comparison with another commit's file where ELFs differ (specs/architecture/benchmarks.md, "The gate's speed
check"): each test guards a rise hidden beside a skipped benchmark, a skipped one judged as if its work were the same,
or one that is skipped without being named (tooling-guidelines.md)."""
import pathlib, sys, unittest
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / "tools/gate"))
sys.path.insert(0, str(ROOT / "tools/bench"))
import bench  # noqa: E402
import speed  # noqa: E402
from common import BENCHMARKS  # noqa: E402

WORK = ROOT / "target/test-gate"
CRC, UD, ST = "embench-crc32", "embench-ud", "embench-st"


def numbers(names=BENCHMARKS, other=(), generated=None):
    """Numbers of NAMES, the ELF of each of OTHER another, GENERATED {benchmark: count} over the usual."""
    return {"tools": {t: f"{t} 1.0" for t in bench.TOOLS},
            "elfs": {b: "another" if b in other else f"{BENCHMARKS.index(b):064x}" for b in names},
            "benchmarks": {b: {"generated": (generated or {}).get(b, 1_000_000), "rust": 10_000} for b in names}}


def judge(measured, base):
    ok, detail = speed.judge(measured, measured, base)
    assert ok, detail
    return detail


class OtherElfTest(unittest.TestCase):
    def test_a_rise_beside_a_skipped_benchmark_is_counted_and_the_skipped_one_s_is_not(self):
        measured = numbers(other=(UD,), generated={CRC: 1_030_000, UD: 3_000_000})
        self.assertEqual(judge(measured, numbers()),
                         f"against main: 1 of {len(BENCHMARKS) - 1} rise more than 2 %, the worst {CRC} instructions "
                         f"+2.97 %; 1 with another ELF: {UD}")
        self.assertEqual(set(speed.rises(measured, numbers())), {CRC})

    def test_a_new_benchmark_and_a_skipped_one_are_counted_apart(self):
        held = [b for b in BENCHMARKS if b != ST]
        self.assertEqual(judge(numbers(other=(UD,)), numbers(held)),
                         f"against main: 0 of {len(BENCHMARKS) - 2} rise more than 2 %; 1 with another ELF: {UD}; 1 new")

    def test_the_names_are_cut_after_five_with_the_count_of_the_rest(self):
        for n, tail in ((5, ""), (6, ", and 1 more"), (len(BENCHMARKS), f", and {len(BENCHMARKS) - 5} more")):
            with self.subTest(n):
                detail = judge(numbers(other=BENCHMARKS[:n]), numbers())
                self.assertEqual(detail, f"against main: 0 of {len(BENCHMARKS) - n} rise more than 2 %; {n} with another "
                                         f"ELF: {', '.join(BENCHMARKS[:5])}{tail}")

    def test_the_sum_is_over_the_compared_and_a_skipped_row_has_no_change(self):
        measured = numbers(other=(UD,), generated={CRC: 1_100_000, UD: 3_000_000})
        out = bench.table(measured, numbers(), {}).splitlines()
        rows = {line.split()[0]: line.split() for line in out[2:]}
        self.assertEqual(rows[UD][1:], ["3000000", "-", "10000", "-", "3010000", "-", "-"])
        self.assertNotIn("all", rows)
        compared = len(BENCHMARKS) - 1
        self.assertEqual(rows["common"][1], str(compared * 1_000_000 + 100_000))
        self.assertEqual(rows["common"][2], f"{100 * 100_000 / (compared * 1_000_000):+.2f}")
        line = f"{UD}: ELF changed: generated 1000000 -> 3000000, rust 10000 -> 10000, window 1010000 -> 3010000"
        self.assertEqual(out.count(line), 1)
        self.assertGreater(out.index(line), next(k for k, row in enumerate(out) if row.startswith("common")))

    def test_every_benchmark_skipped_leaves_an_empty_sum_and_names_each(self):
        out = bench.table(numbers(other=BENCHMARKS), numbers(), {})
        self.assertEqual(out.count(": ELF changed: "), len(BENCHMARKS))
        self.assertNotIn("%", out)

    def test_the_log_and_the_summary_name_every_skipped_benchmark_without_a_mark(self):
        skipped = BENCHMARKS[:7]  # more than the line names
        measured = numbers(other=skipped, generated={b: 3_000_000 for b in skipped})
        log = WORK / self.id().rsplit(".", 1)[-1]
        log.parent.mkdir(parents=True, exist_ok=True)
        log.write_text("")
        summary = log.with_suffix(".md")
        summary.unlink(missing_ok=True)
        with mock.patch.object(bench, "measure", lambda *_: measured), \
                mock.patch.object(bench, "realtime", lambda _: {}), \
                mock.patch.object(bench, "tree_text", lambda _: bench.text(measured)), \
                mock.patch.object(speed, "main_text", lambda _: bench.text(numbers())):
            ok, detail = speed.check(None, summary=summary)(log)
        self.assertTrue(ok, detail)
        md = summary.read_text()
        self.assertTrue(md.startswith("<details>"))
        self.assertIn("0 🔺 and 0 🟢", md)
        self.assertNotIn("**", md)
        self.assertNotIn("over the limit", md)
        for text in (md, log.read_text()):
            self.assertIn(f"another ELF than main's: {', '.join(skipped)}", text)
            for b in skipped:
                self.assertIn(f"{b}: ELF changed: generated 1000000 -> 3000000, ", text)


if __name__ == "__main__":
    unittest.main()
