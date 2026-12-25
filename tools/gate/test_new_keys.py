"""The speed check and `./x bench` against a file that lacks benchmarks the tree has (main's file before membench
merges): each test guards a new benchmark that makes every number "not comparable", one that counts as a rise, or a
tree's file that lacks a benchmark and passes (tooling-guidelines.md)."""
import pathlib, sys, unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / "tools/gate"))
sys.path.insert(0, str(ROOT / "tools/bench"))
import bench  # noqa: E402
import build  # noqa: E402
import speed  # noqa: E402
from common import BENCHMARKS  # noqa: E402

OLD = [b for b in BENCHMARKS if b not in build.MEMBENCH and b not in build.MEMBENCH_CODE]  # main's file's benchmarks
NEW = len(BENCHMARKS) - len(OLD)


def numbers(names=BENCHMARKS, **changed):
    base = {"generated": 1_000_000, "rust": 10_000}
    return {"tools": {t: f"{t} 1.0" for t in bench.TOOLS},
            "elfs": {b: f"{BENCHMARKS.index(b):064x}" for b in names},
            "benchmarks": {b: {**base, **changed.get(b, {})} for b in names}}


def changed(**kw):
    """CHANGED with the benchmarks' names as keys: membench's have hyphens."""
    return {k.replace("_", "-"): v for k, v in kw.items()}


class NewKeysTest(unittest.TestCase):
    def test_there_are_new_keys(self):
        self.assertEqual(NEW, 27)

    def test_a_file_without_the_new_keys_reads_and_is_comparable(self):
        old = bench.parse(bench.text(numbers(OLD)))
        self.assertEqual(old, numbers(OLD))
        self.assertIsNone(bench.differs(old, numbers()))
        self.assertEqual(bench.comparable(lambda: bench.text(numbers(OLD)), numbers()), numbers(OLD))

    def test_a_benchmark_with_numbers_and_no_elf_hash_or_the_reverse_is_unusable(self):
        """Guards: numbers compared whose ELF no hash vouches for, once the file may lack benchmarks."""
        b = build.MEMBENCH[0]
        good = bench.text(numbers())
        no_elf = good.replace(f'"{b}" = "{BENCHMARKS.index(b):064x}"\n', "")
        no_numbers = good.replace(f'[benchmarks."{b}"]', "[other]")
        for text in (no_elf, no_numbers):
            self.assertNotEqual(text, good)
            with self.subTest(text == no_elf), self.assertRaises(bench.NotUsable) as e:
                bench.parse(text)
            self.assertIn(b, str(e.exception))
            self.assertIn("only one of [elfs] and [benchmarks]", str(e.exception))

    def test_a_common_benchmark_with_another_elf_is_skipped_and_named_and_the_others_compared(self):
        measured = numbers(**changed(embench_crc32={"generated": 1_030_000}, embench_ud={"generated": 3_000_000}))
        measured["elfs"]["embench-ud"] = "another"
        ok, detail = speed.judge(measured, measured, numbers(OLD))
        self.assertTrue(ok)
        self.assertEqual(detail, f"against main: 1 of {len(OLD) - 1} rise more than 2 %, the worst embench-crc32 instructions "
                                 f"+2.97 %; 1 with another ELF: embench-ud; {NEW} new")

    def test_main_s_file_is_compared_over_the_common_benchmarks_and_the_others_are_new(self):
        measured = numbers(**changed(embench_crc32={"generated": 1_030_000}, membench_system={"generated": 3_000_000}))
        ok, detail = speed.judge(measured, measured, numbers(OLD))
        self.assertTrue(ok)
        self.assertEqual(detail, f"against main: 1 of {len(OLD)} rise more than 2 %, the worst embench-crc32 instructions +2.97 %; "
                                 f"{NEW} new")
        self.assertEqual(set(speed.rises(measured, numbers(OLD))), {"embench-crc32"})

    def test_with_every_key_on_both_sides_nothing_is_new(self):
        _, detail = speed.judge(numbers(), numbers(), numbers())
        self.assertNotIn("new", detail)

    def test_the_tree_s_file_without_a_benchmark_or_with_one_not_measured_is_stale(self):
        for tree, measured, name in ((numbers(OLD), numbers(), build.MEMBENCH[0]),
                                     (numbers(), numbers(OLD), build.MEMBENCH[0])):
            with self.subTest(len(tree["benchmarks"])):
                ok, detail = speed.judge(tree, measured, numbers())
                self.assertFalse(ok)
                self.assertIn(name, detail)
                self.assertIn("write it anew", detail)

    def test_the_table_shows_the_new_benchmarks_as_new(self):
        out = bench.table(numbers(**changed(embench_crc32={"generated": 1_100_000})), numbers(OLD), {}).splitlines()
        rows = {line.split()[0]: line for line in out[2:]}
        self.assertIn("+10.00 %", rows["embench-crc32"])
        for b in build.MEMBENCH:
            with self.subTest(b):
                self.assertIn("new", rows[b])
                self.assertNotIn("%", rows[b])
        self.assertNotIn("all", rows)  # the sum over the common benchmarks has its own name
        self.assertIn(f"{100 * 100_000 / (len(OLD) * 1_000_000):+.2f} %", rows["common"])  # embench-crc32's 100 000 more
        self.assertNotIn("common", bench.table(numbers(), numbers(), {}))


if __name__ == "__main__":
    unittest.main()
