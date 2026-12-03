"""`./x bench-reference` (core.py, reference.py) against a stub simulator, fake files, and fake runs: each test guards a
wrong time, a stale entry reused, or a partial set stored silently (tooling-guidelines.md)."""
import io, itertools, json, os, pathlib, shutil, sys, types, unittest
from contextlib import redirect_stderr, redirect_stdout
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))
import bench  # noqa: E402
import common  # noqa: E402
import core  # noqa: E402
import reference  # noqa: E402

WORK = HERE.parents[1] / "target/test-bench"
SIMS = ("sim", "qemu", "qemu-icount", "renode", "unicorn")
MACHINE = {"cpu": "CPU 7", "kernel": "7.2", "cmdline": "rw", "amd_pstate": "active", "epp": {"14": "performance"},
           "platform_profile": "balanced", "smt": "on"}


class Work(unittest.TestCase):
    def setUp(self):
        self.dir = WORK / self.id().rsplit(".", 1)[-1]
        shutil.rmtree(self.dir, ignore_errors=True)
        self.dir.mkdir(parents=True)


class RunTest(Work):
    def run_stub(self, stops="120", window=0.4, *more, benchmark="crc32", **kw):
        argv = [sys.executable, "-B", HERE / "testdata/stub_sim.py", stops, window, *more]
        return core.measure(argv, self.dir / "run", benchmark=benchmark, cpus=[os.sched_getaffinity(0).pop()],
                            iterations=10, **kw)

    def test_the_window_is_timed_between_the_triggers(self):
        """Guards: a window timed from the wrong stop: the stub sleeps 0.3 s before the first and after the second."""
        r = self.run_stub()
        self.assertGreater(r["window_s"], 0.39)
        self.assertLess(r["window_s"], 0.69)

    def test_a_run_is_pinned_to_its_cpus(self):
        cpu = os.sched_getaffinity(0).pop()
        self.assertIn(f"cpus [{cpu}]\n", self.run_stub(window=0)["stdout"])

    def test_a_run_that_failed_is_refused(self):
        for words, args in {"stops 210": ("210", 0), "stops 1120": ("1120", 0), "stops 10": ("10", 0),
                            "stops 1f": ("1f", 0), "stops none": ("", 0), "r0 = 0": ("120", 0, "0")}.items():
            with self.subTest(words), self.assertRaises(core.RunFailed) as e:
                self.run_stub(*args)
            self.assertIn(words, str(e.exception))

    def test_coremark_needs_its_lines(self):
        good = "".join(f"{line}\n" for line in common.coremark_lines(10))
        self.run_stub("120", 0, "1", good, benchmark="coremark")
        for bad in (good.replace("0xc64e", "0xc64f"), good + "ERROR! extra\n"):
            with self.subTest(bad[-20:]), self.assertRaises(core.RunFailed):
                self.run_stub("120", 0, "1", bad, benchmark="coremark")

    def test_peak_memory_is_the_process_s_own(self):
        self.assertGreater(self.run_stub(window=0)["memory"], 1 << 20)
        self.assertGreater(core.peak_memory(os.getpid(), "crc32"), 1 << 20)

    def test_peak_memory_of_a_process_that_is_gone_or_has_none_fails(self):
        gone = os.fork()
        if not gone:
            os._exit(0)
        with self.assertRaises(core.RunFailed):  # a zombie has no memory
            while "VmHWM" in pathlib.Path(f"/proc/{gone}/status").read_text():
                pass
            core.peak_memory(gone, "crc32")
        os.waitpid(gone, 0)
        with self.assertRaises(core.RunFailed):
            core.peak_memory(gone, "crc32")
        for text in ("VmHWM:\t0 kB\n", "Name:\tx\n"):
            with self.subTest(text), mock.patch.object(pathlib.Path, "read_text", return_value=text), \
                    self.assertRaises(core.RunFailed):
                core.peak_memory(1, "crc32")


def run_of(window_s, memory=10 ** 7):
    return {"window_s": window_s, "memory": memory, "load1": 1.0, "stdout": "cycles 1600000000\n"}


def entries_of(times, date="2026-12-01T10:00:00Z", key=None):
    """{entry: entry} of TIMES {(simulator, benchmark): [window seconds]}."""
    return {(s, b): {"simulator": s, "benchmark": b, "date": date, "key": key or {}, "runs": [run_of(t) for t in ts],
                     **({"cycles": 1_600_000_000} if s == "sim" else {})} for (s, b), ts in times.items()}


class KeyTest(Work):
    def keys(self, runs=3, machine=MACHINE, benchmarks=("crc32", "edn"), **changed):
        """The keys of fake files, each holding its own name, with CHANGED {name: text} over them."""
        files = self.dir / "files"
        files.mkdir(exist_ok=True)
        names = ("core.py", *(f"{s}.py" for s in SIMS), *(f"{s}-bin" for s in SIMS), *(f"{b}.elf" for b in benchmarks))
        for name in names:
            (files / name).write_text(changed.get(name, name))
        with mock.patch.object(common, "elf_hash", common.sha256):
            return {(s, b): reference.entry_key(machine, types.SimpleNamespace(__file__=files / f"{s}.py"),
                                                {"files": {"bin": common.sha256(files / f"{s}-bin")}},
                                                files / f"{b}.elf", runs, files / "core.py")
                    for b in benchmarks for s in SIMS}

    def held(self):
        return {e: {"simulator": e[0], "benchmark": e[1], "key": k} for e, k in self.keys().items()}

    def test_each_part_of_the_key_makes_its_entries_stale(self):
        held = self.held()
        self.assertEqual(reference.stale(held, self.keys()), {})
        both = lambda s: {(s, "crc32"), (s, "edn")}  # noqa: E731
        every = set(held)
        cases = {"measuring": ({"core.py": "!"}, every), "adapter": ({"qemu.py": "!"}, both("qemu")),
                 "simulator": ({"renode-bin": "!"}, both("renode")), "elf": ({"edn.elf": "!"}, {(s, "edn") for s in SIMS}),
                 "runs": ({"runs": 4}, every)}
        cases |= {f"machine ({m})": ({"machine": {**MACHINE, m: "other"}}, every) for m in MACHINE}
        for part, (changed, expected) in cases.items():
            with self.subTest(part):
                why = reference.stale(held, self.keys(**changed))
                self.assertEqual(set(why), expected)
                self.assertEqual(set(why.values()), {part})

    def test_our_key_holds_the_runner(self):
        """Guards: a time of another build of ours taken as current."""
        shutil.copy(shutil.which("true"), self.dir / "runner")
        with mock.patch.object(reference.sim, "RUNNER", self.dir / "runner"):
            before = reference.sim.key_parts()
            with open(self.dir / "runner", "ab") as f:
                f.write(b"another build")
            self.assertNotEqual(reference.sim.key_parts(), before)
        self.assertEqual(reference.entry_key.__defaults__, (core.__file__,))  # the key hashes the measuring module

    def test_a_new_benchmark_is_missing_and_changes_no_other(self):
        why = reference.stale(self.held(), self.keys(benchmarks=("crc32", "edn", "st")))
        self.assertEqual(why, {(s, "st"): "missing" for s in SIMS})

    def test_the_options_restrict_the_stale_set_and_all_forces(self):
        keys = self.keys()
        why = reference.stale(self.held(), self.keys(**{"qemu-bin": "!"}))
        run = lambda every, s=SIMS, b=("crc32", "edn"): set(reference.to_run(why, keys, every, s, b))  # noqa: E731
        self.assertEqual(run(False), {("qemu", "crc32"), ("qemu", "edn")})
        self.assertEqual(run(False, b=("edn",)), {("qemu", "edn")})
        self.assertEqual(run(False, s=("renode",)), set())
        self.assertEqual(run(True), set(keys))
        self.assertEqual(run(True, s=("renode",), b=("edn",)), {("renode", "edn")})

    def test_names_are_checked(self):
        for value, known in (("gem5", SIMS), ("sim,", SIMS), ("crc33", reference.BENCHMARKS)):
            with self.subTest(value), self.assertRaises(common.BenchError):
                reference.named(value, known, "name")
        self.assertEqual(reference.named(None, SIMS, "simulator"), list(SIMS))


class IcountTest(Work):
    def test_the_command_is_plain_qemus_with_the_arguments_and_the_key_holds_them(self):
        """Guards: plain QEMU measured under the other name, and a time of other arguments taken as current."""
        qemu, icount = reference.qemu, reference.qemu_icount
        arguments = ["-icount", "shift=0,align=off,sleep=off"]
        plain = qemu.command("x.elf", self.dir, 1)
        self.assertEqual(icount.command("x.elf", self.dir, 1), ([*plain[0], *arguments], *plain[1:]))
        self.assertNotIn("-icount", plain[0])

        shared = self.dir / "qemu.py"
        shutil.copy(qemu.__file__, shared)
        entry = ("qemu-icount", "crc32")

        def key():
            return {entry: reference.entry_key(MACHINE, icount, icount.key_parts(), "x.elf", 3)}
        with mock.patch.object(common, "elf_hash", str), mock.patch.object(qemu, "__file__", shared), \
                mock.patch.object(qemu, "key_parts", lambda: {"files": {"qemu": "1"}}):
            held = {entry: {"key": key()[entry]}}
            self.assertEqual(held[entry]["key"]["simulator"]["files"], {"qemu": "1"})
            self.assertEqual(reference.stale(held, key()), {})
            with mock.patch.object(icount, "ARGUMENTS", [arguments[0], "shift=1"]):
                self.assertEqual(reference.stale(held, key()), {entry: "simulator"})
            shared.write_text("another adapter")
            self.assertEqual(reference.stale(held, key()), {entry: "simulator"})


class ScheduleTest(unittest.TestCase):
    def test_ours_runs_six_times_interleaved_and_the_rivals_three_times_rotating(self):
        order = [s for s, _ in reference.schedule([(s, "crc32") for s in SIMS])]
        rivals = [s for s in SIMS if s != "sim"]
        turns = [rivals[k:] + rivals[:k] for k in range(3)]
        self.assertEqual(order, [s for t in turns for s in ("sim", t[0], "sim", *t[1:])])

    def test_a_part_of_them_keeps_its_counts(self):
        for entries in ([("sim", "crc32")], [("qemu", "crc32")], [("qemu", "crc32"), ("unicorn", "edn")],
                        [("sim", "crc32"), ("renode", "crc32")]):
            order = reference.schedule(entries)
            self.assertEqual({e: order.count(e) for e in entries}, {e: reference.RUNS[e[0]] for e in entries})
            self.assertEqual(len(order), sum(reference.RUNS[s] for s, _ in entries))


class RatioTest(unittest.TestCase):
    def rows(self, times, why=None, **kw):
        lines = reference.table(entries_of(times, **kw), why or {}).splitlines()
        start = next(k for k, line in enumerate(lines) if line.startswith("crc32"))
        return {line[16:27].strip(): line for line in lines[start:start + len(SIMS)]}

    def test_the_ratio_is_best_over_our_runs_1_3_and_5(self):
        """Guards: our check runs 2, 4, and 6 (here faster, as none may be) in the ratio, or not the best of three."""
        times = {("sim", "crc32"): [2.0, 1.95, 2.1, 1.96, 2.2, 1.97], ("qemu", "crc32"): [5.0, 4.0, 4.5]}
        row = self.rows(times)["qemu"]
        self.assertEqual(row.split()[1], "2.00")
        self.assertEqual(row.split()[2:4], ["4.000", "2.50"])  # 10 s of guest time in 4 s
        self.assertIn("A/A -2.5%", self.rows(times)["sim"])

    def test_a_broken_a_a_shows_a_question_mark(self):
        for second, doubt in ((2.15, False), (1.85, False), (2.17, True), (1.83, True)):
            times = {("sim", "crc32"): [2.0, second, 2.0, second, 2.0, second], ("qemu", "crc32"): [4.0] * 3}
            with self.subTest(second):
                self.assertEqual(self.rows(times)["qemu"].split()[1], "2.00?" if doubt else "2.00")

    def test_a_stale_entry_shows_its_ratio_and_the_part(self):
        times = {("sim", "crc32"): [2.0] * 6, ("qemu", "crc32"): [4.0] * 3}
        row = self.rows(times, {("qemu", "crc32"): "elf"})["qemu"]
        self.assertIn("2.00", row)
        self.assertIn("stale: elf", row)

    def test_a_missing_entry_shows_no_number(self):
        self.assertIn("not measured", self.rows({("sim", "crc32"): [2.0] * 6})["renode"])
        self.assertEqual(self.rows({("qemu", "crc32"): [4.0] * 3})["qemu"].split()[1], "-")

    def test_rivals_older_than_ours_are_said(self):
        held = entries_of({("qemu", "crc32"): [4.0] * 3}, "2026-11-01T10:00:00Z")
        held |= entries_of({("sim", "crc32"): [2.0] * 6})
        self.assertIn("older date than ours: crc32", reference.table(held, {}))
        same = entries_of({("qemu", "crc32"): [4.0] * 3, ("sim", "crc32"): [2.0] * 6})
        self.assertNotIn("older", reference.table(same, {}))


class CommandTest(Work):
    """The command on a fake context: every simulator and benchmark, and runs that are counted."""

    def setUp(self):
        super().setUp()
        self.path = self.dir / "reference.json"
        self.part = {s: "1" for s in SIMS}
        self.runs = []
        self.fail = None

    def context(self):
        def run_one(s, b):
            self.runs.append((s, b))
            if (s, b) == self.fail:
                raise core.RunFailed(f"{b}: stops 12f, not 120")
            return run_of(2.0 if s == "sim" else 4.0)
        keys = {(s, b): {"machine": MACHINE, "simulator": self.part[s]} for b in reference.BENCHMARKS for s in SIMS}
        return types.SimpleNamespace(keys=keys, run_one=run_one, numbers=tree_numbers)

    def command(self, *argv):
        self.runs = []
        out = io.StringIO()
        with redirect_stdout(out), mock.patch.object(core, "ROOT", self.dir):
            reference.main(list(argv), self.context, self.path)
        return out.getvalue()

    def stored(self):
        return {(e["simulator"], e["benchmark"]): e for e in json.loads(self.path.read_text())}

    def test_a_second_run_runs_nothing_and_shows_the_table(self):
        self.command()
        self.assertEqual(len(self.runs), 20 * (6 + 3 * (len(SIMS) - 1)))
        out = self.command()
        self.assertEqual(self.runs, [])
        self.assertIn("2.00", out)
        self.assertIn("Precision", out)

    def test_a_restricted_run_keeps_the_other_entries(self):
        self.command()
        before = self.stored()
        self.part |= {"qemu": "2", "renode": "2"}
        out = self.command("--simulator", "qemu", "--benchmark", "crc32,edn")
        self.assertEqual(set(self.runs), {("qemu", "crc32"), ("qemu", "edn")})
        self.assertIn("crc32 qemu: simulator", out)  # what runs and why, first
        after = self.stored()
        self.assertEqual({e for e in after if after[e] != before[e]}, {("qemu", "crc32"), ("qemu", "edn")})
        self.assertIn("stale: simulator", out)  # the ones that did not run

    def test_force_forces_the_named(self):
        self.command()
        self.command("--force", "--simulator", "unicorn", "--benchmark", "st")
        self.assertEqual(self.runs, [("unicorn", "st")] * 3)

    def test_a_failed_run_stores_nothing(self):
        self.fail = ("renode", "wikisort")
        with self.assertRaises(core.RunFailed):
            self.command()
        self.assertFalse(self.path.exists())
        self.fail = None
        self.command()
        before = self.path.read_bytes()
        self.part["renode"], self.fail = "2", ("renode", "wikisort")
        with self.assertRaises(core.RunFailed):
            self.command()
        self.assertEqual(self.path.read_bytes(), before)

    def test_a_partial_set_is_not_written(self):
        keys = self.context().keys
        for s, n in (("qemu", 2), ("sim", 3), ("sim", 5), ("qemu", 0), ("qemu", 4)):
            with self.subTest(s, n=n), self.assertRaises(common.BenchError):
                reference.write({}, keys, {(s, "crc32"): {"runs": [run_of(1.0)] * n}}, self.path)
        self.assertFalse(self.path.exists())

    def test_our_guest_cycles_are_stored_and_must_agree(self):
        self.command("--simulator", "sim", "--benchmark", "crc32")
        self.assertEqual(self.stored()["sim", "crc32"]["cycles"], 1_600_000_000)
        cycles = iter(range(1, 100))
        with self.assertRaises(core.RunFailed):
            reference.measured([("sim", "st")], lambda s, b: {**run_of(1.0), "stdout": f"cycles {next(cycles)}\n"})
        with self.assertRaises(core.RunFailed):
            reference.measured([("sim", "st")], lambda s, b: {**run_of(1.0), "stdout": ""})


def tree_numbers(estimate=1000, **changed):
    """Fake numbers of the tree (bench.tree_numbers): ESTIMATE for every benchmark, CHANGED {part: {name: value}} over
    them."""
    numbers = {"tools": {t: f"{t} 1" for t in bench.TOOLS}, "weights": dict(bench.WEIGHTS),
               "elfs": {b: f"elf {b}" for b in reference.BENCHMARKS},
               "benchmarks": {b: {"estimate": estimate} for b in reference.BENCHMARKS}}
    return {part: {**value, **changed.get(part, {})} for part, value in numbers.items()}


class PredictTest(Work):
    """sim's time predicted from the estimate (bench-prediction feature 1), on a fake context whose keys have every
    part and whose tree's numbers are counted."""

    def setUp(self):
        super().setUp()
        self.path = self.dir / "reference.json"
        self.part = {s: "1" for s in SIMS}
        self.sim_key = {}  # sim's key parts over the others
        self.tree = tree_numbers()
        self.sim_times = itertools.repeat(2.0)
        self.runs, self.counted = [], 0

    def context(self):
        def run_one(s, b):
            self.runs.append((s, b))
            return run_of(next(self.sim_times) if s == "sim" else 4.0)

        def numbers():
            self.counted += 1
            return self.tree
        keys = {(s, b): {"machine": MACHINE, "measuring": "core", "adapter": s, "simulator": self.part[s],
                         "elf": f"elf {b}", "runs": reference.RUNS[s], **(self.sim_key if s == "sim" else {})}
                for b in reference.BENCHMARKS for s in SIMS}
        return types.SimpleNamespace(keys=keys, run_one=run_one, numbers=numbers)

    def command(self, *argv):
        self.runs, self.counted = [], 0
        out = io.StringIO()
        with redirect_stdout(out), mock.patch.object(core, "ROOT", self.dir):
            reference.main(list(argv), self.context, self.path)
        return out.getvalue()

    def stored(self):
        return {(e["simulator"], e["benchmark"]): e for e in json.loads(self.path.read_text())}

    def row(self, out, s, b="crc32"):
        """The fields of S's row of B after the simulator's name: ratio, time, rt, memory, date, and the note."""
        lines = out.splitlines()
        start = next(k for k, line in enumerate(lines) if line.startswith(f"{b} "))
        line = next(line for line in lines[start:start + len(SIMS)] if line[16:27].strip() == s)
        return line[27:].split(None, 5)

    def sim_changed(self, estimate=800, *more):
        """A first call that measures everything, then sim's build and the tree's estimate changed."""
        self.command()
        self.part["sim"] = "2"
        self.tree = tree_numbers(estimate)
        for s in more:
            self.part[s] = "2"

    def ours(self):
        return {("sim", b) for b in reference.BENCHMARKS}

    def test_only_sim_changed_predicts_its_time_exactly_and_runs_nothing(self):
        self.sim_changed()
        before = self.path.read_bytes()
        date = self.stored()["sim", "crc32"]["date"][:10]
        out = self.command()
        self.assertEqual(self.runs, [])
        self.assertEqual(self.counted, 1)
        ratio, time_s, rt, _, measured, note = self.row(out, "sim")
        self.assertEqual((ratio, time_s, rt, measured), ("~1.00", "~1.600", "6.25", date))  # 2.0 s times 800 / 1000
        self.assertEqual(note, f"predicted: estimate -20.0 % since {date}; A/A +0.0%")
        self.assertEqual(self.row(out, "qemu")[:2], ["~2.50", "4.000"])
        self.assertNotIn("stale", out)
        self.assertNotIn("wrote", out)  # a call that only predicts writes nothing
        self.assertEqual(self.path.read_bytes(), before)

    def test_a_doubtful_basis_marks_the_predicted_ratios(self):
        self.sim_times = itertools.cycle([2.0, 2.4])  # runs 2, 4, and 6 20 % slower
        self.sim_changed()
        self.assertEqual(self.row(self.command(), "qemu")[0], "~2.50?")

    def test_the_prediction_scales_the_best_of_runs_1_3_and_5(self):
        """Guards: the basis's check runs 2, 4, and 6 (here faster, as none may be) in the predicted time."""
        self.sim_times = itertools.cycle([2.0, 1.8])
        self.sim_changed()
        out = self.command()
        self.assertEqual(self.row(out, "sim")[1], "~1.600")  # 2.0 s times 800 / 1000, not 1.8 s
        self.assertEqual(self.row(out, "qemu")[:2], ["~2.50?", "4.000"])

    def test_each_other_part_of_sims_key_measures(self):
        for part in ("machine", "measuring", "adapter", "elf", "runs"):
            for with_simulator in (False, True):
                with self.subTest(part, with_simulator=with_simulator):
                    self.path.unlink(missing_ok=True)
                    self.part["sim"], self.sim_key = "1", {}
                    self.sim_changed() if with_simulator else self.command()
                    self.sim_key = {part: {**MACHINE, "cpu": "other"} if part == "machine" else "other"}
                    self.command()
                    self.assertEqual(set(self.runs), self.ours())
                    self.assertEqual(len(self.runs), 20 * 6)

    def test_no_stored_estimate_measures(self):
        self.sim_changed()
        held = json.loads(self.path.read_text())
        for e in held:
            e.pop("basis", None)
        self.path.write_text(json.dumps(held))
        self.command()
        self.assertEqual(set(self.runs), self.ours())

    def test_another_tool_weight_or_elf_hash_measures(self):
        self.assertIn("counting", bench.TOOLS)
        cases = [*(("tools", t) for t in bench.TOOLS), *(("weights", w) for w in bench.WEIGHTS), ("elfs", "crc32")]
        for part, name in cases:
            with self.subTest(name):
                self.path.unlink(missing_ok=True)
                self.part["sim"], self.tree = "1", tree_numbers()
                self.sim_changed()
                self.tree = tree_numbers(800, **{part: {name: "other"}})
                out = self.command()
                self.assertEqual(set(self.runs), {("sim", "crc32")} if part == "elfs" else self.ours())
                if part == "elfs":
                    self.assertEqual(self.row(out, "sim", "edn")[1], "~1.600")

    def test_names_never_measure_a_predicted_entry(self):
        self.sim_changed()
        for argv in (("--simulator", "sim"), ("--simulator", "sim", "--benchmark", "crc32,edn"),
                     ("--benchmark", "edn")):
            with self.subTest(argv):
                out = self.command(*argv)
                self.assertEqual(self.runs, [])
                self.assertEqual(self.row(out, "sim", "edn")[1], "~1.600")

    def test_force_measures_every_entry_and_with_names_only_the_named(self):
        self.sim_changed()
        self.command("--force", "--simulator", "sim", "--benchmark", "st")
        self.assertEqual(self.runs, [("sim", "st")] * 6)
        out = self.command("--force", "--simulator", "unicorn,sim", "--benchmark", "edn")
        self.assertEqual(sorted(set(self.runs)), [("sim", "edn"), ("unicorn", "edn")])
        self.assertIn("stale: simulator", self.row(out, "sim", "crc32")[5])  # not selected: shown as before
        self.command("--force")
        self.assertEqual(len(self.runs), 20 * (6 + 3 * (len(SIMS) - 1)))

    def test_all_is_gone(self):
        with self.assertRaises(SystemExit), redirect_stderr(io.StringIO()):
            self.command("--all")

    def test_a_measured_sim_entry_stores_its_slice(self):
        self.tree = tree_numbers(1234)
        self.command("--simulator", "sim,qemu", "--benchmark", "crc32")
        stored = self.stored()
        self.assertEqual(stored["sim", "crc32"]["basis"],
                         {"tools": self.tree["tools"], "weights": self.tree["weights"], "elfs": {"crc32": "elf crc32"},
                          "estimate": 1234})
        self.assertNotIn("basis", stored["qemu", "crc32"])

    def test_no_sim_entry_selected_stale_or_forced_measures_no_estimate(self):
        self.command()
        self.assertEqual(self.counted, 1)
        self.command()
        self.assertEqual(self.counted, 0)  # nothing stale
        self.part |= {"sim": "2", "qemu": "2"}
        self.command("--simulator", "qemu")
        self.assertEqual((self.counted, {s for s, _ in self.runs}), (0, {"qemu"}))
        self.command("--force", "--simulator", "renode,unicorn")
        self.assertEqual(self.counted, 0)
        self.command("--force", "--simulator", "sim", "--benchmark", "st")
        self.assertEqual(self.counted, 1)

    def test_a_rival_run_while_sim_is_predicted_gets_the_predicted_ratio(self):
        self.sim_changed(800, "qemu")
        out = self.command()
        self.assertEqual(set(self.runs), {("qemu", b) for b in reference.BENCHMARKS})
        self.assertEqual(self.row(out, "qemu")[0], "~2.50")
        self.assertEqual(self.stored()["sim", "crc32"]["key"]["simulator"], "1")  # sim's entry keeps its measured key


if __name__ == "__main__":
    unittest.main()
