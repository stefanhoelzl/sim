"""The file of `./x bench` (bench.py): each test guards numbers compared that aren't comparable, or a file that is read
wrong silently (tooling-guidelines.md)."""
import copy, io, json, pathlib, shutil, subprocess, sys, unittest
from contextlib import redirect_stdout
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))
import bench  # noqa: E402
from common import BENCHMARKS  # noqa: E402

WORK = HERE.parents[1] / "target/test-bench"


def numbers(**changed):
    """Numbers of every benchmark; CHANGED {benchmark: {name: number}} over them."""
    base = {"generated": 1_000_000, "rust": 5_000}
    return {"tools": {t: f"{t} 1.0" for t in bench.TOOLS},
            "elfs": {b: f"{k:064x}" for k, b in enumerate(BENCHMARKS)},
            "benchmarks": {b: {**base, **changed.get(b.replace("-", "_"), {})} for b in BENCHMARKS}}


class FileTest(unittest.TestCase):
    def test_what_is_written_reads_back(self):
        self.assertEqual(bench.parse(bench.text(numbers())), numbers())

    def test_an_unknown_format_or_a_missing_key_is_unusable(self):
        good = bench.text(numbers())
        for bad in (good.replace("format = 2", "format = 1"), good.replace("format = 2\n", ""), "not toml [",
                    good.replace("valgrind = ", "other = "),
                    good.replace('"embench-crc32" = ', '"other" = '), good.replace('[benchmarks."embench-crc32"]', '[benchmarks."x"]'),
                    good.replace("rust = 5000", "other = 1", 1)):
            with self.subTest(bad[:30]), self.assertRaises(bench.NotUsable):
                bench.parse(bad)

    def test_a_count_of_zero_is_unusable(self):
        with self.assertRaises(bench.NotUsable):
            bench.parse(bench.text(numbers(embench_crc32={"generated": 0})))
        bench.parse(bench.text(numbers(embench_crc32={"rust": 0})))

    def test_another_tool_or_elf_is_not_comparable(self):
        for part, name in (*(("tools", t) for t in bench.TOOLS), ("elfs", "embench-ud")):
            other = copy.deepcopy(numbers())
            other[part][name] = "another"
            with self.subTest(name):
                self.assertIn(name, bench.differs(numbers(), other))
                if part == "elfs":  # skipped by the comparison, not refused
                    self.assertEqual(bench.comparable(lambda: bench.text(numbers()), other), numbers())
                else:
                    with self.assertRaises(bench.NotUsable):
                        bench.comparable(lambda: bench.text(numbers()), other)
        self.assertIsNone(bench.differs(numbers(), numbers()))

    def test_main_s_file_with_a_cpu_parses_and_is_comparable(self):
        """Guards: main's file, written before `cpu` left the tools, read as unusable or as another tool."""
        held = bench.text(numbers()).replace("[tools]\n", '[tools]\ncpu = "AMD Ryzen 7 7840U"\n')
        self.assertIn("cpu = ", held)
        self.assertEqual(bench.parse(held), numbers())
        self.assertEqual(bench.comparable(lambda: held, numbers()), numbers())


class HostTest(unittest.TestCase):
    """The tools of the numbers and the host flags they require, on a /proc/cpuinfo of a root of its own."""

    VERSIONS = {"rustc": "rustc 1.0", "valgrind": "valgrind-3.22.0"}

    def setUp(self):
        self.root = WORK / self.id().rsplit(".", 1)[-1]
        shutil.rmtree(self.root, ignore_errors=True)
        (self.root / "proc").mkdir(parents=True)

    def tools(self, flags):
        (self.root / "proc/cpuinfo").write_text(f"processor\t: 0\nmodel name\t: CPU A\nflags\t\t: {' '.join(flags)}\n\n"
                                                 "processor\t: 1\nflags\t\t: \n")
        with mock.patch.object(bench.common, "run", lambda argv, **_: self.VERSIONS[argv[0]] + "\n"):
            return bench.tools(self.root)

    def test_the_tools_are_rustc_libc_and_valgrind_without_the_cpu(self):
        found = self.tools(["fpu", *bench.HOST_FLAGS, "sse4_2"])
        self.assertEqual(tuple(found), bench.TOOLS)
        self.assertEqual(set(found), {"rustc", "libc", "valgrind"})
        self.assertEqual((found["rustc"], found["valgrind"]), ("rustc 1.0", "valgrind-3.22.0"))
        self.assertNotIn("CPU A", found.values())

    def test_a_host_without_a_required_flag_fails_in_one_line(self):
        """Guards: a host whose valgrind offers another synthetic CPU measured as if its numbers were comparable."""
        for flag in bench.HOST_FLAGS:
            with self.subTest(flag), self.assertRaises(bench.BenchError) as e:
                self.tools([f for f in bench.HOST_FLAGS if f != flag] + [f"{flag}x"])
            self.assertNotIn("\n", str(e.exception))
            self.assertIn(f" {flag}", str(e.exception))
        with self.assertRaises(bench.BenchError):
            self.tools([])

    def test_the_flags_are_those_that_choose_valgrind_s_synthetic_cpu_or_reach_it(self):
        self.assertEqual(set(bench.HOST_FLAGS), {"ssse3", "cx16", "avx", "avx2", "f16c", "rdrand", "rdseed", "abm",
                                                 "bmi1", "rdtscp"})

    def test_the_flags_are_checked_before_the_build(self):
        with mock.patch.object(bench, "tools", side_effect=bench.BenchError("no avx2")), \
                mock.patch.object(bench.common, "run", side_effect=AssertionError("built")), \
                self.assertRaises(bench.BenchError):
            bench.measure(mock.Mock(speed={"package": "p", "example": "e", "features": []}))


class RealtimeTest(unittest.TestCase):
    """The approximate realtime factor, from reference entries in a file of their own."""

    def setUp(self):
        self.path = WORK / self.id().rsplit(".", 1)[-1] / "reference.json"
        shutil.rmtree(self.path.parent, ignore_errors=True)
        self.path.parent.mkdir(parents=True)

    def factors(self, *entries):
        self.path.write_text(json.dumps(entries))
        return bench.realtime(numbers(), self.path)

    def entry(self, b="embench-crc32", **changed):
        """sim's entry of B, 10 s of guest time in 2 s, the faster run's (5.0), at 2 010 000 instructions; a None in CHANGED: no
        such key."""
        e = {"simulator": "sim", "benchmark": b, "date": "2026-12-01T10:00:00Z", "cycles": 1_600_000_000,
             "instructions": 2_010_000, "runs": [{"window_s": t} for t in (2.1, 2.0)], **changed}
        return {k: v for k, v in e.items() if v is not None}

    def test_the_measured_factor_is_scaled_by_the_window_s_instructions(self):
        """Guards: the slower or the first of our runs, the generated code alone, or the ratio upside down."""
        found = self.factors(self.entry(), self.entry("embench-ud", instructions=502_500))
        self.assertEqual(found, {"embench-crc32": (10.0, "2026-12-01"), "embench-ud": (2.5, "2026-12-01")})

    def test_what_is_missing_is_left_out_and_shown_as_a_dash(self):
        found = self.factors(self.entry(), self.entry("embench-ud", instructions=None), self.entry("embench-st", simulator="qemu"),
                             self.entry("no such benchmark"))
        self.assertEqual(set(found), {"embench-crc32"})
        rows = {line.split()[0]: line.split()[-1] for line in bench.table(numbers(), None, found).splitlines()[2:22]}
        self.assertEqual((rows["embench-crc32"], rows["embench-ud"], rows["embench-st"]), ("~10.00", "-", "-"))
        self.assertIn("realtime -\n", bench.table(numbers(), None, {}))

    def test_an_unusable_file_or_entry_gives_no_factor_and_no_error(self):
        self.assertEqual(bench.realtime(numbers(), self.path), {})  # no file
        for text in ("not json", "{}", "7", '["x"]', "[]"):
            self.path.write_text(text)
            with self.subTest(text):
                self.assertEqual(bench.realtime(numbers(), self.path), {})
        for changed in ({"runs": None}, {"cycles": None}, {"date": None}, {"runs": []}, {"runs": [{"window_s": 0}]}):
            with self.subTest(changed):
                self.assertEqual(set(self.factors(self.entry("embench-ud", **changed), self.entry())), {"embench-crc32"})

    def test_the_summary_and_the_source(self):
        found = self.factors(*(self.entry(b, instructions=n) for b, n in (("embench-crc32", 402_000), ("embench-ud", 2_010_000),
                                                                         ("embench-st", 804_000))))
        self.assertEqual(bench.realtime_summary(found), "realtime median ~4.00, min ~2.00, max ~10.00 of 3 benchmarks")
        self.assertIn("measured 2026-12-01 (", bench.realtime_source(found))
        self.assertIn("time proportional to instructions", bench.realtime_source(found))
        self.assertEqual(bench.realtime_summary({}), "realtime -")


class RefTest(unittest.TestCase):
    """`./x bench REF` on a repository of its own."""

    def setUp(self):
        self.root = WORK / self.id().rsplit(".", 1)[-1]
        shutil.rmtree(self.root, ignore_errors=True)
        (self.root / "bench").mkdir(parents=True)
        self.git("init", "-q", "-b", "main")
        self.git("commit", "-q", "--allow-empty", "-m", "no file")
        self.commit("old", bench.text(numbers(embench_crc32={"generated": 900_000})))
        self.commit("format", bench.text(numbers()).replace("format = 2", "format = 7"))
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

    def row(self, out, b="embench-crc32"):
        return next(line for line in out.splitlines() if line.startswith(b))

    def test_a_ref_is_compared_with_its_committed_file(self):
        self.assertIn("+11.11 %", self.row(self.bench("old")))
        self.assertIn("+0.00 %", self.row(self.bench()))
        (self.root / bench.PATH).write_text(bench.text(numbers(embench_crc32={"generated": 800_000})))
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

    def test_the_file_is_written_only_when_asked(self):
        path = self.root / bench.PATH
        self.bench(measured=numbers(embench_ud={"rust": 7}))
        self.assertEqual(path.read_text(), bench.text(numbers()))
        self.bench("--write", measured=numbers(embench_ud={"rust": 7}))
        self.assertEqual(bench.parse(path.read_text()), numbers(embench_ud={"rust": 7}))


if __name__ == "__main__":
    unittest.main()
