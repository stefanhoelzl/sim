"""`./x bench-reference` (reference.py) on fake runs and fake contexts: each test guards a wrong ratio, a failed run
recorded, or guest cycles that disagree, stored silently (tooling-guidelines.md)."""
import io, json, pathlib, shutil, sys, types, unittest
from contextlib import redirect_stdout
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))
import common  # noqa: E402
import core  # noqa: E402
import reference  # noqa: E402

WORK = HERE.parents[1] / "target/test-bench"
SIMS = ("sim", "qemu-icount", "renode")
MACHINE = {"cpu": "CPU 7", "kernel": "7.2", "cmdline": "rw", "amd_pstate": "active", "epp": {"14": "performance"},
           "platform_profile": "balanced", "smt": "on"}


class Work(unittest.TestCase):
    def setUp(self):
        self.dir = WORK / self.id().rsplit(".", 1)[-1]
        shutil.rmtree(self.dir, ignore_errors=True)
        self.dir.mkdir(parents=True)


def run_of(window_s, memory=10 ** 7):
    return {"window_s": window_s, "memory": memory, "load1": 1.0, "stdout": "cycles 1600000000\n"}


def entries_of(times, date="2026-12-01T10:00:00Z", key=None):
    """{entry: entry} of TIMES {(simulator, benchmark): [window seconds]}."""
    return {(s, b): {"simulator": s, "benchmark": b, "date": date, "key": key or {}, "runs": [run_of(t) for t in ts],
                     **({"cycles": 1_600_000_000} if s == "sim" else {})} for (s, b), ts in times.items()}


class RatioTest(unittest.TestCase):
    def rows(self, times, why=None, **kw):
        lines = reference.table(entries_of(times, **kw), why or {}).splitlines()
        start = next(k for k, line in enumerate(lines) if line.startswith("embench-crc32"))
        return {line[16:27].strip(): line for line in lines[start:start + len(SIMS)]}

    def test_the_ratio_is_a_rival_s_run_over_ours(self):
        """Guards: the ratio upside down, or the realtime factor of another time."""
        row = self.rows({("sim", "embench-crc32"): [2.0], ("qemu-icount", "embench-crc32"): [5.0]})["qemu-icount"]
        self.assertEqual(row.split()[1:4], ["2.50", "5.000", "2.00"])  # 10 s of guest time in 5 s

    def test_an_entry_of_six_runs_keeps_its_best_of_runs_1_3_and_5(self):
        """Guards: an entry from before the gates read with its check runs 2, 4, and 6 (here faster) in the ratio."""
        times = {("sim", "embench-crc32"): [2.0, 1.95, 2.1, 1.96, 2.2, 1.97],
                 ("qemu-icount", "embench-crc32"): [5.0, 4.0, 4.5]}
        row = self.rows(times)["qemu-icount"]
        self.assertEqual(row.split()[1], "2.00")
        self.assertEqual(row.split()[2:4], ["4.000", "2.50"])  # 10 s of guest time in 4 s


class CommandTest(Work):
    """The command on a fake context: every simulator and benchmark, and runs that are counted."""

    def setUp(self):
        super().setUp()
        self.path = self.dir / "reference.json"
        self.part = {s: "1" for s in SIMS}
        self.runs, self.counted, self.t = [], 0, 0.0
        self.failing = None

    def context(self):
        def run_one(s, b):
            self.runs.append((s, b))
            if (s, b) == self.failing:
                self.t += 10  # a failed attempt: 10 s of the timeout
                raise core.RunFailed(f"{b}: stops 12f, not 120")
            return run_of(2.0 if s == "sim" else 4.0)
        keys = {(s, b): {"machine": MACHINE, "simulator": self.part[s]} for b in reference.BENCHMARKS for s in SIMS}

        def numbers():
            self.counted += 1
            return tree_numbers()
        return types.SimpleNamespace(keys=keys, run_one=run_one, numbers=numbers)

    def command(self, *argv):
        self.runs, self.counted = [], 0
        out = io.StringIO()
        with redirect_stdout(out), mock.patch.object(core, "ROOT", self.dir):
            reference.main(list(argv), self.context, self.path, lambda: self.t)
        return out.getvalue()

    def stored(self):
        return {(e["simulator"], e["benchmark"]): e for e in json.loads(self.path.read_text())}

    def test_a_failed_combination_stores_nothing(self):
        """Guards: a failed run recorded, its old entry lost, or a silent exit 0."""
        failing = ("renode", "embench-wikisort")
        self.failing = failing
        with self.assertRaises(common.BenchError):
            self.command("--timeout", "1")
        self.assertEqual(self.runs.count(failing), 1)  # a wrong verdict (stops 12f): not a gate, not tried again
        self.assertNotIn(failing, self.stored())
        self.failing = None
        self.command()
        before = self.stored()[failing]
        self.part["renode"], self.failing = "2", failing
        with self.assertRaises(common.BenchError):
            self.command("--timeout", "1")
        self.assertEqual(self.stored()[failing], before)

    def test_our_guest_cycles_are_stored_and_must_agree(self):
        self.command("--simulator", "sim", "--benchmark", "embench-crc32")
        self.assertEqual(self.stored()["sim", "embench-crc32"]["cycles"], 1_600_000_000)
        entry = ("sim", "embench-st")
        with redirect_stdout(io.StringIO()):
            ticks = iter(range(100))
            results, failed = reference.measured([entry], lambda s, b: {**run_of(1.0), "stdout": ""}, 3,
                                                 lambda: next(ticks))
            self.assertEqual((results, set(failed)), ({}, {entry}))  # no cycles: a failed attempt
            found = reference.checked({entry: {"runs": [run_of(1.0)], "cycles": 1}},
                                      lambda s, b: {**run_of(1.0), "stdout": "cycles 2\n"}, float("inf"))
        self.assertEqual(found[entry], "guest cycles 2, not 1")  # --check's second run


def tree_numbers():
    """Fake numbers of the tree (bench.tree_numbers), the same for every benchmark."""
    return {"benchmarks": {b: {"generated": 1000, "rust": 234} for b in reference.BENCHMARKS}}


if __name__ == "__main__":
    unittest.main()
