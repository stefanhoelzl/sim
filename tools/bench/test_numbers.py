"""The file of `./x bench` (bench.py): each test guards numbers compared that aren't comparable, or a file that is read
wrong silently (tooling-guidelines.md)."""
import copy, io, pathlib, shutil, subprocess, sys, unittest
from contextlib import redirect_stdout
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))
import bench  # noqa: E402
import common  # noqa: E402
import counts  # noqa: E402
from common import BENCHMARKS  # noqa: E402

WORK = HERE.parents[1] / "target/test-bench"


def numbers(**changed):
    """Numbers of every benchmark; CHANGED {benchmark: {name: number}} over them."""
    base = {"generated": 1_000_000, "rust": 5_000, "forwardings": 2_000, "loads": 100_000, "stores": 90_000,
            "estimate": 281_000}
    return {"tools": {t: f"{t} 1.0" for t in bench.TOOLS}, "weights": dict(bench.WEIGHTS),
            "elfs": {b: f"{k:064x}" for k, b in enumerate(BENCHMARKS)},
            "benchmarks": {b: {**base, **changed.get(b, {})} for b in BENCHMARKS}}


class FileTest(unittest.TestCase):
    def test_what_is_written_reads_back(self):
        self.assertEqual(bench.parse(bench.text(numbers())), numbers())

    def test_an_unknown_format_or_a_missing_key_is_unusable(self):
        good = bench.text(numbers())
        for bad in (good.replace("format = 1", "format = 2"), good.replace("format = 1\n", ""), "not toml [",
                    good.replace("valgrind = ", "other = "), good.replace("cycles_per_forwarding", "other"),
                    good.replace('"crc32" = ', '"other" = '), good.replace('[benchmarks."crc32"]', '[benchmarks."x"]'),
                    good.replace("stores = 90000", "other = 1", 1)):
            with self.subTest(bad[:30]), self.assertRaises(bench.NotUsable):
                bench.parse(bad)

    def test_a_count_of_zero_is_unusable(self):
        for name in ("generated", "loads", "stores", "estimate"):
            with self.subTest(name), self.assertRaises(bench.NotUsable):
                bench.parse(bench.text(numbers(crc32={name: 0})))
        bench.parse(bench.text(numbers(crc32={"forwardings": 0, "rust": 0})))

    def test_another_tool_cpu_weight_or_elf_is_not_comparable(self):
        for part, name in (*(("tools", t) for t in bench.TOOLS), *(("weights", w) for w in bench.WEIGHTS),
                           ("elfs", "ud")):
            other = copy.deepcopy(numbers())
            other[part][name] = "another"
            with self.subTest(name):
                self.assertIn(name, bench.differs(numbers(), other))
                with self.assertRaises(bench.NotUsable):
                    bench.comparable(lambda: bench.text(numbers()), other)
        self.assertIsNone(bench.differs(numbers(), numbers()))


class CountingTest(unittest.TestCase):
    """The counting code's hash (counts.py) in the numbers (bench-prediction feature 1)."""

    def test_the_numbers_hold_the_counting_code_s_hash(self):
        """Guards: numbers of other counting code compared as if of the same."""
        self.assertIn("counting", bench.TOOLS)
        with mock.patch.object(counts.common, "run", return_value="x 1\n"), \
                mock.patch.object(counts.common, "cpuinfo", return_value={}):
            self.assertEqual(counts.tools()["counting"], common.sha256(counts.__file__))

    def test_the_tree_s_file_holds_the_counting_hash(self):
        held = bench.parse((common.ROOT / bench.PATH).read_text())
        self.assertEqual(held["tools"]["counting"], common.sha256(counts.__file__))

    def test_a_tool_on_one_side_only_is_not_comparable(self):
        """Guards: a stored slice of other tools (reference.py) taken as comparable, or a KeyError."""
        without = copy.deepcopy(numbers())
        del without["tools"]["counting"]
        self.assertIn("counting", bench.differs(numbers(), without))
        self.assertIn("counting", bench.differs(without, numbers()))


class RefTest(unittest.TestCase):
    """`./x bench REF` on a repository of its own."""

    def setUp(self):
        self.root = WORK / self.id().rsplit(".", 1)[-1]
        shutil.rmtree(self.root, ignore_errors=True)
        (self.root / "bench").mkdir(parents=True)
        self.git("init", "-q", "-b", "main")
        self.git("commit", "-q", "--allow-empty", "-m", "no file")
        self.commit("old", bench.text(numbers(crc32={"generated": 900_000})))
        self.commit("format", bench.text(numbers()).replace("format = 1", "format = 7"))
        self.commit("key", bench.text(numbers()).replace("libc = ", "other = "))
        self.commit("head", bench.text(numbers()))

    def git(self, *args):
        return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", *args], cwd=self.root, check=True,
                              capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=60).stdout.strip()

    def commit(self, tag, text):
        (self.root / bench.PATH).write_text(text)
        self.git("add", "-A")
        self.git("commit", "-q", "-m", tag)
        self.git("tag", tag)

    def bench(self, *argv, measured=None):
        out, ws = io.StringIO(), mock.Mock(speed={"package": "p"})
        with mock.patch.object(bench, "ROOT", self.root), \
                mock.patch.object(bench.workspace, "discover", return_value=[""]), \
                mock.patch.object(bench.workspace, "load", return_value=ws), \
                mock.patch.object(bench, "measure", lambda ws, log: measured or numbers()), redirect_stdout(out):
            bench.main(list(argv))
        return out.getvalue()

    def row(self, out, b="crc32"):
        return next(line for line in out.splitlines() if line.startswith(b))

    def test_a_ref_is_compared_with_its_committed_file(self):
        self.assertIn("+11.11 %", self.row(self.bench("old")))
        self.assertIn("+0.00 %", self.row(self.bench()))
        (self.root / bench.PATH).write_text(bench.text(numbers(crc32={"generated": 800_000})))
        self.assertIn("+25.00 %", self.row(self.bench()))  # the tree's, with no REF
        self.assertIn("+0.00 %", self.row(self.bench("head")))  # REF's committed file, never the tree's

    def test_a_file_that_is_not_comparable_gives_one_line_and_no_number(self):
        other = numbers() | {"tools": numbers()["tools"] | {"valgrind": "valgrind-9"}}
        for ref, words, measured in (("old~1", "no bench/numbers.toml", None), ("format", "format 7", None),
                                     ("key", "libc", None), ("head", "valgrind-9", other)):
            with self.subTest(ref):
                out = self.bench(ref, measured=measured)
                lines = [line for line in out.splitlines() if line.startswith("not comparable")]
                self.assertEqual(len(lines), 1)
                self.assertIn(words, lines[0])
                self.assertNotIn("%", self.row(out))

    def test_another_counting_hash_is_not_comparable(self):
        """Guards: `./x bench` comparing numbers of other counting code."""
        other = numbers() | {"tools": numbers()["tools"] | {"counting": "another"}}
        out = self.bench("head", measured=other)
        lines = [line for line in out.splitlines() if line.startswith("not comparable")]
        self.assertEqual(len(lines), 1)
        self.assertIn("counting", lines[0])
        self.assertNotIn("%", self.row(out))

    def test_the_file_is_written_only_when_asked(self):
        path = self.root / bench.PATH
        self.bench(measured=numbers(ud={"rust": 7}))
        self.assertEqual(path.read_text(), bench.text(numbers()))
        self.bench("--write", measured=numbers(ud={"rust": 7}))
        self.assertEqual(bench.parse(path.read_text()), numbers(ud={"rust": 7}))


if __name__ == "__main__":
    unittest.main()
