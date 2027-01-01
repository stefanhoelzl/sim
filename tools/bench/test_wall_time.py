"""`./x bench-reference` (reference.py) on fake machines, and its measuring script (core.py) on the stub simulator: each
test guards a wrong time or ratio, a failed run recorded, an entry lost, a stale one that passes for current, or a run
on another CPU, silently (tooling-guidelines.md)."""
import contextlib, io, itertools, json, os, pathlib, re, shutil, signal, socket, subprocess, sys, unittest
from contextlib import redirect_stdout
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))
import bundle  # noqa: E402
import common  # noqa: E402
import core  # noqa: E402
import reference  # noqa: E402
import tool.arm_gcc, tool.bench_peripherals, tool.qemu, tool.renode  # noqa: E401,E402
from sims import qemu, renode, sim  # noqa: E402

WORK = HERE.parents[1] / "target/test-bench"
SIMS = ("sim", "qemu-icount", "renode")
CRC32, EDN = "embench-crc32", "embench-edn"


class Work(unittest.TestCase):
    def setUp(self):
        self.dir = WORK / self.id().rsplit(".", 1)[-1]
        shutil.rmtree(self.dir, ignore_errors=True)
        self.dir.mkdir(parents=True)


def entries_of(times, date="2026-12-01T10:00:00Z"):
    """{entry: entry} of TIMES {(simulator, benchmark): [window seconds]}."""
    return {(s, b): {"simulator": s, "benchmark": b, "date": date, "key": {},
                     "runs": [{"window_s": t, "memory": 10 ** 7} for t in ts],
                     **({"cycles": 1_600_000_000} if s == "sim" else {})} for (s, b), ts in times.items()}


class RatioTest(Work):
    def rows(self, times):
        lines = reference.table(entries_of(times), {}).splitlines()
        start = next(k for k, line in enumerate(lines) if line.startswith(CRC32))
        return {line[16:27].strip(): line for line in lines[start:start + len(SIMS)]}

    def test_the_ratio_is_a_rival_s_run_over_ours(self):
        """Guards: the ratio upside down, or the realtime factor of another time."""
        row = self.rows({("sim", CRC32): [2.0], ("qemu-icount", CRC32): [5.0]})["qemu-icount"]
        self.assertEqual(row.split()[1:4], ["2.50", "5.000", "2.00"])  # 10 s of guest time in 5 s

    def test_the_faster_run_counts_for_every_simulator(self):
        """Guards: the slower or the first run in the ratio, ours or a rival's."""
        row = self.rows({("sim", CRC32): [2.4, 2.0], ("qemu-icount", CRC32): [4.5, 4.0]})["qemu-icount"]
        self.assertEqual(row.split()[1:4], ["2.00", "4.000", "2.50"])

    def test_entries_with_any_number_of_runs_are_read(self):
        """Guards: a reader that takes two runs for granted."""
        times = {("sim", CRC32): [2.1, 2.0], ("qemu-icount", CRC32): [9.0, 8.0, 7.0, 6.0, 5.0, 4.0, 4.1]}
        self.assertEqual(self.rows(times)["qemu-icount"].split()[1:3], ["2.00", "4.000"])
        ours = [entries_of({("sim", CRC32): runs}) for runs in times.values()]
        self.assertIn("-50.0%", reference.compare(*ours, [CRC32]))

    def test_renode_shows_no_memory_and_the_others_do(self):
        """Guards: a reader that needs Renode's memory, or an old entry's shown as if it were the benchmark's."""
        entries = entries_of({(s, CRC32): [2.0] for s in SIMS})
        for old in (True, False):
            with self.subTest(old=old):
                if not old:
                    del entries["renode", CRC32]["runs"][0]["memory"]
                lines = [line for line in reference.table(entries, {}).splitlines() if "2026-12-01" in line]
                self.assertEqual([line.split()[-2] for line in lines], ["10.0", "10.0", "-"])

    def test_against_compares_our_entries_and_runs_nothing(self):
        """Guards: --against that measures, or compares the wrong way round."""
        for name, times in (("reference", [1.1]), ("main", [1.3, 1.0])):
            (self.dir / f"{name}.json").write_text(json.dumps([*entries_of({("sim", CRC32): times}).values()]))
        out = io.StringIO()
        with redirect_stdout(out):
            reference.main(["--against", str(self.dir / "main.json"), "--benchmark", f"{CRC32},{EDN}"],
                           mock.Mock(side_effect=AssertionError("a machine")), self.dir / "reference.json")
        lines = out.getvalue().splitlines()
        self.assertEqual(lines[2].split()[:4], [CRC32, "1.100", "1.000", "+10.0%"])
        self.assertIn("not in both", lines[3])
        self.assertIn("median +10.0%", lines[4])


class Machines:
    """Fake machines: keys from `part`, the kept parts `parts`, those each command built in `built`, and the lines of a
    cloud machine that runs every job of jobs.json, each with its simulator's `times`, changed by `change`(line, the
    run's number) (None: no line), up to `end` lines, where the machine is taken back. `during` is called as parts are
    built."""

    def __init__(self, directory):
        self.dir, self.part, self.parts = directory / "bundle", dict.fromkeys(SIMS, "1"), set()
        self.change, self.end, self.built, self.jobs = lambda line, k: line, 10 ** 6, [], None
        self.during, self.times = lambda: None, {"sim": [2.05, 2.0], "qemu-icount": [4.0, 4.0], "renode": [4.0, 4.0]}

    def rival_keys(self, simulators):
        return {(s, b): {"simulator": {"part": self.part[s]}, "elf": "e"}
                for b in common.BENCHMARKS for s in simulators}

    def sim_keys(self):
        return self.rival_keys(["sim"])

    def kept(self, kind):
        return kind in self.parts

    def provide(self, kinds):
        if missing := [k for k in bundle.PARTS if k in kinds and k not in self.parts]:
            self.built.append(missing)
            self.parts |= {*missing}
            self.during()

    @contextlib.contextmanager
    def bundle(self, entries):
        self.dir.mkdir(exist_ok=True)
        (self.dir / "jobs.json").write_text(json.dumps([{"benchmark": b, "simulator": s} for s, b in entries]))
        (self.dir / "numbers.json").write_text(json.dumps(
            {"benchmarks": {b: {"generated": 1000, "rust": 234} for b in common.BENCHMARKS}}))
        yield self.dir

    def prune(self):
        pass

    def measure(self, bundle, on_line):
        self.jobs = json.loads((bundle / "jobs.json").read_text())
        on_line("a line of apt")
        on_line(json.dumps({"machine": {"cpu": "C", "kernel": "6", "microcode": "0x1"}}))
        lines = [(j, k) for j in self.jobs for k in range(len(self.times[j["simulator"]]))]
        for job, k in lines[:self.end]:
            b, s = job["benchmark"], job["simulator"]
            if line := self.change({"benchmark": b, "simulator": s, "stops": "120", "error": None,
                                    **({} if s == "renode" else {"memory": 10 ** 7}),
                                    "window_s": self.times[s][k], "r0": "01000000",
                                    "bench_out": "".join(f"{x}\n" for x in common.membench_lines(b)),
                                    "stdout": "cycles 1600000000\n" if s == "sim" else "", "log": ""}, k):
                on_line(json.dumps(line))
        if len(lines) > self.end:
            raise reference.StepFailed("cloudlift: exit 125")


class CommandTest(Work):
    def setUp(self):
        super().setUp()
        self.path, self.machines = self.dir / "reference.json", Machines(self.dir)
        self.enterContext(mock.patch.object(reference, "OUT", self.dir / "out"))

    def command(self, *argv):
        """(the output, the error or None) of the command with ARGV on two benchmarks."""
        out, self.machines.built, self.machines.jobs = io.StringIO(), [], None
        with redirect_stdout(out):
            try:
                reference.main(["--benchmark", f"{CRC32},{EDN}", *argv], lambda: self.machines, self.path)
            except common.BenchError as e:
                return out.getvalue(), str(e)
        return out.getvalue(), None

    def stored(self):
        return {(e["simulator"], e["benchmark"]): e for e in json.loads(self.path.read_text())}

    def spoil(self, entry, run=0, **change):
        """ENTRY's run number RUN changed by CHANGE."""
        self.machines.change = lambda line, k: (line | change if (line["simulator"], line["benchmark"]) == entry
                                                and k == run else line)

    def test_every_entry_is_written_with_its_runs(self):
        """Guards: a field lost that the gate's speed line, `./x bench`, or the table reads."""
        self.assertIsNone(self.command()[1])
        self.assertEqual(set(self.stored()), {(s, b) for s in SIMS for b in (CRC32, EDN)})
        ours, rival = self.stored()["sim", CRC32], self.stored()["renode", CRC32]
        self.assertEqual([r["window_s"] for r in ours["runs"]], [2.05, 2.0])
        self.assertEqual((ours["cycles"], ours["instructions"]), (1_600_000_000, 1234))
        self.assertEqual(rival["runs"], [{"window_s": 4.0}] * 2)
        self.assertEqual(ours["runs"][0]["memory"], 10 ** 7)
        self.assertEqual(ours["machine"]["kernel"], "6")

    def test_a_failed_run_keeps_the_other_entries_and_its_old_one(self):
        """Guards: a failed run recorded, its old entry or another's new one lost, or a silent exit 0."""
        self.command()
        old = self.stored()["renode", CRC32]
        for change in ({"stops": "12"}, {"r0": "00000000"}, {"bench_out": "verify_benchmark: 0\n"}, {"window_s": None}):
            with self.subTest(change):
                self.spoil(("renode", CRC32), **change)
                self.machines.part["renode"] += "x"  # its entries are stale
                out, error = self.command()
                self.assertIn("1 of 2", error)
                self.assertIn(f"not measured: {CRC32} renode: ", out)
                self.assertEqual(self.stored()["renode", CRC32], old)
                self.assertEqual(self.stored()["renode", EDN]["key"]["simulator"]["part"], self.machines.part["renode"])

    def test_one_good_run_of_two_writes_none(self):
        """Guards: an entry of one run, or of sim's runs that disagree on the guest's cycles."""
        for s, k, change in (("sim", 1, {"stops": "1"}), ("sim", 0, {"stops": "1"}), ("sim", 1, {"stdout": "cycles 7\n"}),
                             ("sim", 1, {"stdout": ""}), ("renode", 0, {"stops": "12"}), ("renode", 1, {"stops": "12"}),
                             ("qemu-icount", 1, {"r0": None}), ("qemu-icount", 1, {"memory": None})):
            with self.subTest(s, run=k, **change):
                self.path.unlink(missing_ok=True)
                self.spoil((s, CRC32), run=k, **change)
                out, error = self.command("--simulator", s)
                self.assertIsNotNone(error)
                self.assertIn(f"not measured: {CRC32} {s}: ", out)
                self.assertEqual(set(self.stored()), {(s, EDN)})

    def test_a_benchmark_that_has_not_settled_is_written_and_named(self):
        """Guards: an entry lost or written early, a run left out of it, or a silent or failing limit."""
        self.machines.times |= {"renode": [4.0, 5.0] * 5, "sim": [3.0, 2.0, 2.1]}
        out, error = self.command()
        self.assertIsNone(error)
        self.assertEqual([r["window_s"] for r in self.stored()["renode", CRC32]["runs"]], [4.0, 5.0] * 5)
        self.assertEqual([r["window_s"] for r in self.stored()["sim", CRC32]["runs"]], [3.0, 2.0, 2.1])
        self.assertEqual(re.findall(r"^not settled after 10 runs: (.*)$", out, re.M),
                         [f"{CRC32} renode", f"{EDN} renode"])
        self.spoil(("sim", CRC32), run=0, stdout="cycles 7\n")
        out, error = self.command("--force", "--simulator", "sim")
        self.assertIn(f"not measured: {CRC32} sim: ", out)

    def test_a_machine_taken_back_loses_only_what_had_not_run(self):
        """Guards: entries written only at the end, sim's after one of its two runs, or the rest left unnamed."""
        self.machines.end = 7  # crc32's 2 runs each, then 1 of edn's sim
        out, error = self.command()
        self.assertEqual(set(self.stored()), {(s, CRC32) for s in SIMS})
        self.assertIn("3 of 6", error)
        self.assertRegex(out, rf"not measured: {EDN} sim: .*cloudlift: exit 125")
        self.assertRegex(out, rf"not measured: {EDN} renode: .*cloudlift: exit 125")

    def test_only_what_is_stale_runs(self):
        """Guards: a machine started for nothing, or a stale entry that doesn't run."""
        self.command()
        self.assertEqual(self.machines.built, [[*bundle.PARTS]])
        for argv in (["--simulator", "qemu-icount,renode"], []):
            self.command(*argv)
            self.assertEqual((self.machines.built, self.machines.jobs), ([], None))
        self.machines.parts -= {"sim", "numbers"}  # changed sources
        self.machines.part |= {"sim": "2", "renode": "2"}
        self.command()
        self.assertEqual(self.machines.built, [["sim", "numbers"]])
        self.assertEqual([(j["simulator"], j["benchmark"]) for j in self.machines.jobs],
                         [(s, b) for b in (CRC32, EDN) for s in ("sim", "renode")])
        self.machines.parts -= {"sim", "numbers"}  # changed sources that give the same runner
        self.command()
        self.assertEqual((self.machines.built, self.machines.jobs), ([["sim", "numbers"]], None))
        self.command("--force", "--simulator", "qemu-icount")
        self.assertEqual({j["simulator"] for j in self.machines.jobs}, {"qemu-icount"})

    def test_a_benchmark_named_twice_runs_once(self):
        """Guards: an entry of four runs."""
        self.command("--benchmark", f"{CRC32},{CRC32}", "--simulator", "renode,renode")
        self.assertEqual(self.machines.built, [["library"]])
        self.assertEqual(len(self.stored()["renode", CRC32]["runs"]), 2)

    def test_an_input_changed_during_the_build_stops_the_command(self):
        """Guards: an entry whose key names other inputs than the ones that ran."""
        for simulators in ("renode", "sim,renode"):
            with self.subTest(simulators):
                self.machines.parts, self.machines.part["renode"] = set(), "1"
                self.machines.during = lambda: self.machines.part.update(renode="2")
                _, error = self.command("--simulator", simulators)
                self.assertIn("changed", error or "")
                self.assertIsNone(self.machines.jobs)


class SignalTest(Work):
    """A signal while the command starts or ends what it must not leave running."""

    def setUp(self):
        super().setUp()
        for sig in reference.SIGNALS:
            self.addCleanup(signal.signal, sig, signal.signal(sig, reference.on_signal))

    def test_a_signal_during_the_session_s_stop_ends_the_command_after_it(self):
        """Guards: a signal ignored for good, after which the cloud machine starts, or a stop cut off."""
        calls = []

        def client(command, *_, on_line=None, **__):
            calls.append(command)
            if command == "start":
                on_line("profile ubuntu, session 0123abcd")
            else:
                signal.raise_signal(signal.SIGTERM)
                calls.append("stopped")
        with mock.patch.object(reference, "client", client), redirect_stdout(io.StringIO()), \
                self.assertRaisesRegex(common.BenchError, "stopped by signal 15"):
            with reference.ssh_runner():
                pass
            calls.append("the cloud machine")
        self.assertEqual(calls, ["start", "stop", "stopped"])

    def test_a_signal_during_a_command_s_start_ends_the_command(self):
        """Guards: cloudlift orphaned with its machine."""
        started, real = [], subprocess.Popen

        def popen(*args, **kwargs):
            started.append(real(*args, **kwargs))
            self.addCleanup(started[0].stdout.close)
            self.addCleanup(started[0].wait)
            self.addCleanup(started[0].kill)
            signal.raise_signal(signal.SIGTERM)
            return started[0]
        with mock.patch.object(subprocess, "Popen", popen), \
                self.assertRaisesRegex(common.BenchError, "stopped by signal 15"):
            reference.follow(["sleep", "60"], "sleep", 50)
        self.assertIsNotNone(started[0].poll())

    def test_a_session_s_stop_ends_before_x_kills_the_command(self):
        """Guards: the fallback cut off by `x`, 90 s after the signal, where every call hangs."""
        now = [0.0]

        def hang(*_, timeout, **__):
            now[0] += timeout
            raise reference.StepFailed("no end")
        clock = mock.Mock(monotonic=lambda: now[0], sleep=lambda s: now.__setitem__(0, now[0] + s))
        with mock.patch.object(reference, "client", hang), mock.patch.object(common, "run", side_effect=hang) as gh, \
                mock.patch.object(reference, "time", clock), contextlib.redirect_stderr(io.StringIO()):
            reference.stop("0123abcd")
        self.assertLess(now[0], 80)
        gh.assert_called()


class KeyTest(Work):
    """A competitor's key, without any of its programs built or installed here."""

    def keys(self, elf_hash=lambda path: "e"):
        elfs = self.dir / "elfs"
        elfs.mkdir(exist_ok=True)
        absent = mock.Mock(side_effect=AssertionError("the key needs a program"))
        with contextlib.ExitStack() as stack:
            for module in (tool.qemu, tool.renode, tool.arm_gcc, tool.bench_peripherals):
                stack.enter_context(mock.patch.object(module, "path", absent))
            stack.enter_context(mock.patch.object(common, "run", absent))
            stack.enter_context(mock.patch.object(common, "elf_hash", elf_hash))
            stack.enter_context(mock.patch.object(reference.build, "elf_dir", return_value=elfs))
            return reference.Machines().rival_keys(["qemu-icount", "renode"])

    def test_the_keys_do_not_depend_on_the_builder(self):
        """Guards: a key that holds a built binary, a library of the builder, or a path of this machine."""
        text = json.dumps([*self.keys().values()])
        for path in (common.ROOT, pathlib.Path.home()):
            self.assertNotIn(str(path), text)
        self.assertNotIn("/lib", text)

    def test_a_changed_input_makes_its_entries_stale(self):
        """Guards: a changed device, adapter, measuring script, or machine whose entries pass for current."""
        held = {e: {"key": k} for e, k in self.keys().items()}
        self.assertEqual(reference.stale(held, self.keys()), {})
        peripherals, adapter, script = self.dir / "peripherals", self.dir / "adapter.py", self.dir / "core.py"
        shutil.copytree(tool.qemu.PERIPHERALS, peripherals)
        for name in (tool.qemu.DEVICE, tool.qemu.MODEL[0]):
            (peripherals / name).write_text("changed")
            with mock.patch.object(tool.qemu, "files_hash",
                                   lambda names, d=None, real=tool.qemu.files_hash: real(names, peripherals)):
                why = reference.stale(held, self.keys())
            self.assertEqual({s for s, _ in why}, {"qemu-icount"} if name == tool.qemu.DEVICE
                             else {"qemu-icount", "renode"})
        with mock.patch.object(common, "elf_hash", lambda p: "new" if p.name == "coremark.elf" else "e"):
            why = reference.stale(held, self.keys(elf_hash=common.elf_hash))
        self.assertEqual(set(why), {("qemu-icount", "coremark"), ("renode", "coremark")})
        adapter.write_text("changed")
        with mock.patch.object(renode, "__file__", str(adapter)):
            self.assertEqual({s for s, _ in reference.stale(held, self.keys())}, {"renode"})
        script.write_text("changed")
        for change in (mock.patch.object(core, "__file__", str(script)), mock.patch.dict(core.RUNS, most=11),
                       mock.patch.dict(reference.MACHINE, cpu="B"),
                       mock.patch.dict(reference.MACHINE, image="B"), mock.patch.dict(reference.MACHINE, instance="B")):
            with change:
                self.assertEqual(len(reference.stale(held, self.keys())), len(held))


class JobTest(Work):
    def test_a_job_names_no_path_of_the_builder(self):
        """Guards: a job that runs, on the cloud machine, a path only the builder has, or with its environment."""
        with mock.patch.object(common, "symbol", return_value=0x1001), \
                mock.patch.dict("os.environ", {"SIM_BENCH_LEAK": "leak"}):
            for adapter in (sim, qemu, renode):
                with self.subTest(adapter.NAME):
                    text = json.dumps(adapter.job(pathlib.Path("/none/coremark.elf"), "AT.elf", 1))
                    for part in ("/none", str(common.ROOT), str(pathlib.Path.home()), "leak"):
                        self.assertNotIn(part, text)
                    self.assertIn("AT.elf", text)

    def test_renode_s_ports_lie_below_those_of_outgoing_connections(self):
        """Guards: a port that an outgoing connection, one in TIME_WAIT too, can hold: Renode's start then hangs."""
        with mock.patch.object(common, "symbol", return_value=0x1001):
            for index in range(1100):
                job = renode.job(pathlib.Path("coremark.elf"), "AT.elf", index)
                gdb = int(re.search(r"StartGdbServer (\d+)", job["files"]["run.resc"])[1])
                for port in (gdb, job["again"]["port"]):
                    self.assertTrue(1024 <= port < 32768, port)  # Linux's ip_local_port_range begins at 32768


class PartsTest(Work):
    """The kept parts, with a fake client of the ssh-runner, on a small tree."""

    def setUp(self):
        super().setUp()
        self.root, self.asked, self.fails, self.packages = self.dir / "tree", [], None, ""
        for name in (*bundle.SOURCES, *bundle.COUNTING):
            path = self.root / name if "." in name.rsplit("/", 1)[-1][1:] else self.root / name / "file"
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(name)
        for patch in (mock.patch.object(common, "ROOT", self.root), mock.patch.object(reference, "client", self.client),
                      mock.patch.object(bundle.build, "CACHE", self.dir / "cache"),
                      mock.patch.object(bundle.build, "elf_dir", return_value=self.dir),
                      mock.patch.object(common, "elf_hash", return_value="e"),
                      mock.patch.object(reference.shutil, "which", return_value="here"),
                      mock.patch.object(reference, "CLIENT", HERE / "core.py"), redirect_stdout(io.StringIO())):
            self.enterContext(patch)

    def client(self, command, *args, timeout, on_line=None):
        if command == "start":
            on_line("profile ubuntu, session 0123abcd")
        elif command == "exec":
            self.asked.append([part.split("=")[0] for part in args[1].split()[-1].split(",")])
            self.packages = args[1]
        elif command == "sync" and args[1] != "./":
            for kind in self.asked[-1]:
                (pathlib.Path(args[2]) / kind).mkdir()
                if self.fails == command:
                    break
        if self.fails == command and (command != "sync" or args[1] != "./"):
            raise reference.StepFailed(command)

    def provided(self, kinds=bundle.PARTS):
        """The parts that a new command, which needs KINDS, has the ssh-runner build; None: no ssh-runner."""
        self.asked = []
        reference.Machines().provide(kinds)
        self.assertLessEqual(len(self.asked), 1)
        return self.asked[0] if self.asked else None

    def test_an_ssh_runner_builds_only_what_is_missing(self):
        """Guards: a needless build, and a part that is asked for but not built."""
        self.assertEqual(self.provided(["qemu"]), ["qemu"])
        self.assertNotIn("valgrind", self.packages)
        self.assertEqual(self.provided(), ["sim", "numbers", "library"])
        self.assertNotIn("ninja", self.packages)
        self.assertIsNone(self.provided())

    def test_a_changed_source_rebuilds_sim_alone(self):
        """Guards: a stale runner measured, after a change that git doesn't know too."""
        self.provided()
        crate = self.root / "crates/file"
        for change in (lambda: crate.write_text("changed"), lambda: (self.root / "crates/new.rs").write_text(""),
                       lambda: crate.rename(crate.with_name("moved")), (self.root / "crates/new.rs").unlink,
                       lambda: (self.root / "Cargo.lock").write_text("changed")):
            change()
            self.assertEqual(self.provided(), ["sim", "numbers"])
        (self.root / "tools/bench/bench.py").write_text("changed")
        self.assertEqual(self.provided(), ["numbers"])
        (self.root / "crates/target").mkdir()
        (self.root / "crates/target/x").write_text("")  # which the ssh-runner doesn't get
        self.assertIsNone(self.provided())

    def test_a_changed_device_or_model_rebuilds_no_sim(self):
        """Guards: a stale QEMU or library measured, or sim built for it."""
        self.provided()
        peripherals = self.dir / "peripherals"
        shutil.copytree(tool.qemu.PERIPHERALS, peripherals)
        with mock.patch.object(tool.qemu, "files_hash",
                               lambda names, d=None, real=tool.qemu.files_hash: real(names, peripherals)):
            for name, built in ((tool.qemu.DEVICE, ["qemu"]), (tool.qemu.MODEL[0], ["library", "qemu"])):
                (peripherals / name).write_text("changed")
                self.assertEqual(self.provided(), built)

    def test_an_interrupted_build_leaves_no_part(self):
        """Guards: a part in place that isn't complete."""
        for self.fails in ("start", "exec", "sync"):
            with self.subTest(self.fails), self.assertRaises(common.BenchError):
                self.provided()
            self.assertEqual([*(self.dir / "cache/bench-reference/parts").iterdir()], [])
        self.fails = None
        self.assertEqual(self.provided(), [*bundle.PARTS])

    def test_the_last_used_parts_of_a_kind_stay(self):
        """Guards: a part in use deleted, or a directory of someone else."""
        parts = bundle.Parts()
        names = [f"{kind}-{k:064x}" for kind in ("sim", "qemu") for k in range(5)]
        for k, name in enumerate([*names, "sim-mine", "other"]):
            (parts.root / name).mkdir(parents=True)
            os.utime(parts.root / name, (k, k))
        parts.hashes["sim"] = f"{0:064x}"
        self.assertTrue(parts.kept("sim"))  # the oldest, now the last used
        parts.prune()
        self.assertEqual({p.name for p in parts.root.iterdir()},
                         {names[0], names[3], names[4], *names[7:], "sim-mine", "other"})

    def test_the_ssh_runner_refuses_other_inputs(self):
        """Guards: a part kept under the hash of inputs it wasn't built from."""
        with mock.patch.object(bundle.mold, "env", return_value=[]), mock.patch.dict(os.environ), \
                mock.patch.object(bundle, "build_part") as built:
            with self.assertRaisesRegex(common.BenchError, "sim: its inputs"):
                bundle.main([str(self.dir / "out"), f"sim={0:064x}"])
            built.assert_not_called()
            bundle.main([str(self.dir / "out"), f"sim={bundle.Parts().hash('sim')}"])
            built.assert_called_once()

    def test_a_build_that_reads_an_unknown_file_fails(self):
        """Guards: a source outside bundle.SOURCES, whose change would reuse a stale runner."""
        listing = self.dir / "bench.d"
        listing.write_text(f"/x/bench: {self.root}/crates/file /home/x/.cargo/a\\ b.rs\n")
        bundle.check_read(listing, self.root)
        listing.write_text(f"/x/bench: {self.root}/crates/file {self.root}/bench/a.txt\n")
        with self.assertRaisesRegex(common.BenchError, "bench/a.txt"):
            bundle.check_read(listing, self.root)
        listing.write_text("/x/bench: crates/file\n")  # relative: nothing to check
        with self.assertRaisesRegex(common.BenchError, "no file"):
            bundle.check_read(listing, self.root)


class BundleTest(Work):
    def test_each_simulator_s_jobs_stay_together(self):
        """Guards: a job of another simulator between two of Renode's, which would end its process."""
        elfs = self.dir / "elfs"
        elfs.mkdir()
        for b in (CRC32, EDN):
            (elfs / f"{b}.elf").write_bytes(b"")
        (elfs / "coremark.elf").write_bytes(b"")  # not selected
        for kind in bundle.PARTS:
            (self.dir / kind / "bin").mkdir(parents=True)
            (self.dir / kind / "bin" / kind).write_text("built")
        with mock.patch.object(bundle.build, "elf_dir", return_value=elfs), \
                mock.patch.object(common, "symbol", return_value=0x1001), \
                mock.patch.object(renode, "files", return_value={}):
            bundle.make(self.dir / "out", [(s, b) for b in (CRC32, EDN) for s in SIMS],
                        mock.Mock(path=lambda kind: self.dir / kind))
        self.assertEqual({p.name for p in (self.dir / "out/bin").iterdir()}, {*bundle.PARTS})
        jobs = json.loads((self.dir / "out/jobs.json").read_text())
        self.assertEqual([(s, [j["benchmark"] for j in js]) for s, js in itertools.groupby(jobs, lambda j: j["simulator"])],
                         [(s, [CRC32, EDN]) for s in SIMS])
        for target in (a.TARGET for a in bundle.SIMULATORS.values()):
            self.assertEqual({p.name for p in (self.dir / "out/elf" / target).iterdir()}, {f"{CRC32}.elf", f"{EDN}.elf"})


class MeasureTest(Work):
    """core.py on the stub simulator."""

    def measure(self, *argv, **job):
        return core.measure({"argv": [sys.executable, "-B", str(HERE / "testdata/stub_sim.py"), *map(str, argv)],
                             "cores": 1, "gdb": None, "ready": None, "files": {}, "env": {}, "again": None, **job},
                            self.dir, self.dir / "run", core.Simulator())

    def test_the_window_starts_at_the_go_of_the_stop_1_and_ends_at_the_stop_2(self):
        """Guards: a window that holds the start, the simulator's wait, or the time after it."""
        clock = iter(range(1, 100))
        with mock.patch.object(core.time, "perf_counter", lambda: float(next(clock))):
            run = self.measure("120", 0)
        self.assertEqual(run["window_s"], 1.0)  # the go (2) to the stop '2' (3)
        self.assertEqual((run["stops"], run["r0"], run["bench_out"], run["error"]),
                         ("120", "01000000", "verify_benchmark: 1\n", None))
        self.assertGreater(run["memory"], 10 ** 6)
        self.assertIn("cycles 1600000", run["stdout"])

    def test_a_simulator_that_ends_early_has_no_end_stop(self):
        run = self.measure("12", 0)
        self.assertEqual(run["stops"], "12")
        self.assertIsNotNone(run["error"])

    def test_one_process_serves_jobs_until_one_fails(self):
        """Guards: a run judged by the output of the one before it in its process, a failed process used again, or a
        shared process's memory as a run's."""
        with socket.create_server(("127.0.0.1", 0)) as s:
            port = s.getsockname()[1]
        script, simulator = self.dir / "monitor.py", core.Simulator()
        script.write_text("import socket, sys\n"
                          "s = socket.create_server(('127.0.0.1', int(sys.argv[1])))\n"
                          "print('ready', flush=True)\n"
                          "for line in s.accept()[0].makefile(): print(line.strip(), 'ready', flush=True)\n")
        self.addCleanup(simulator.end)

        def run(command, *gdb):
            gdb = gdb or [sys.executable, "-B", str(HERE / "testdata/stub_sim.py"), "120", "0"]
            job = {"argv": [sys.executable, "-B", str(script), str(port)], "ready": "ready", "cores": 1, "files": {},
                   "gdb": [*gdb], "env": {},
                   "again": {"port": port, "command": command}}
            return core.measure(job, self.dir, self.dir / "run", simulator)
        first = run("a")
        process, second = simulator.proc, run("b")
        self.assertEqual(first["stdout"], "ready\n")
        self.assertNotIn("memory", first)
        self.assertEqual((second["stops"], second["stdout"]), ("120", "b ready\n"))
        self.assertIs(simulator.proc, process)
        failed = run("c", "false")
        self.assertEqual((failed["stops"], failed["r0"], failed["bench_out"]), ("", None, None))
        self.assertIsNone(simulator.proc)
        self.assertIsNotNone(process.poll())
        self.assertEqual(run("d")["stdout"], "ready\n")  # a new process

    def ran(self, *jobs):
        """(the lines of core.main, what the processes were told) for JOBS (name, its debugger, () for a good one), each
        good run's window 1 s."""
        with socket.create_server(("127.0.0.1", 0)) as s:
            port = s.getsockname()[1]
        script, told = self.dir / "monitor.py", self.dir / "told"
        told.unlink(missing_ok=True)
        script.write_text("import socket, sys\n"
                          "s, told = socket.create_server(('127.0.0.1', int(sys.argv[1]))), open(sys.argv[2], 'a', 1)\n"
                          "print('start', file=told)\n"
                          "print('ready', flush=True)\n"
                          "for line in s.accept()[0].makefile():\n"
                          "    print(line.strip(), file=told)\n"
                          "    print('ready', flush=True)\n")
        (self.dir / "jobs.json").write_text(json.dumps([
            {"benchmark": name, "simulator": "renode", "ready": "ready", "cores": 1, "files": {}, "env": {},
             "argv": [sys.executable, "-B", str(script), str(port), str(told)],
             "gdb": [*gdb] or [sys.executable, "-B", str(HERE / "testdata/stub_sim.py"), "120", "0"],
             "again": {"port": port, "command": name}} for name, gdb in jobs]))
        clock = itertools.count()
        with mock.patch.object(core.time, "perf_counter", lambda: float(next(clock))):
            return self.lines(), told.read_text().split()

    def lines(self):
        """The runs that core.main prints for the jobs.json of the test's directory."""
        out = io.StringIO()
        with mock.patch.object(core, "__file__", str(self.dir / "core.py")), redirect_stdout(out), \
                mock.patch.object(core, "host", return_value={}):
            core.main("CPU")
        return [json.loads(line) for line in out.getvalue().splitlines()][1:]

    def test_one_process_serves_every_benchmark(self):
        """Guards: a process per benchmark, whose code .NET compiles anew, or a failed one used again."""
        lines, told = self.ran(("a", ()), ("b", ()))
        self.assertEqual([(x["benchmark"], x["stops"]) for x in lines], [(b, "120") for b in "aabb"])
        self.assertEqual(told, ["start", *"abb"])
        lines, told = self.ran(("a", ["false"]), ("b", ()))
        self.assertEqual([(x["benchmark"], x["stops"]) for x in lines], [("a", ""), ("b", "120"), ("b", "120")])
        self.assertEqual(told, ["start", "start", "b"])

    def test_a_benchmark_runs_until_its_last_two_times_are_close(self):
        """Guards: an end at a distant pair, by another pair than the last one, or never; a run after a failed one."""
        failed = {"stops": "12"}, {"r0": "00000000"}, {"window_s": None}
        (self.dir / "jobs.json").write_text(json.dumps([{"benchmark": b, "simulator": "s"} for b in "ab"]))
        for times, count in (((1.0, 1.05), 2), ((1.05, 1.0), 2), ((1.0, 1.06, 1.06), 3), ((1.06, 1.0, 1.0), 3),
                             ((1.0, 2.0, 1.0, 1.5, 1.45), 5), ((1.0, 2.0) * 9, 10), ((1.0, 2.0) * 4 + (1.0, 1.0), 10),
                             *(((change,), 1) for change in failed), *(((1.0, 2.0, change), 3) for change in failed)):
            with self.subTest(times):
                runs = [{"stops": "120", "r0": core.PASSED, "window_s": 1.0, "memory": 1,
                         **(t if isinstance(t, dict) else {"window_s": t})} for t in times]
                with mock.patch.object(core, "measure", side_effect=[*runs[:count], *runs[:count]]):
                    self.assertEqual([x["benchmark"] for x in self.lines()], ["a"] * count + ["b"] * count)

    def test_placeholders_become_the_bundle_and_the_run_s_directory(self):
        run = self.measure("120", 0, 1, f"{core.BUNDLE} {core.RUN}", files={"script": f"include @{core.BUNDLE}/x"})
        self.assertEqual(run["bench_out"], f"{self.dir} {self.dir / 'run'}")
        self.assertEqual((self.dir / "run/script").read_text(), f"include @{self.dir}/x")

    def test_another_cpu_is_refused(self):
        """Guards: a run on another CPU recorded under the expected one's key."""
        (self.dir / "proc").mkdir()
        (self.dir / "proc/cpuinfo").write_text("model name\t: CPU A\nmicrocode\t: 0x1\n\nmodel name\t: CPU B\n")
        self.assertEqual(core.host("CPU A", self.dir)["microcode"], "0x1")
        with self.assertRaises(SystemExit) as e:
            core.host("CPU B", self.dir)
        self.assertIn("CPU A", str(e.exception))


if __name__ == "__main__":
    unittest.main()
