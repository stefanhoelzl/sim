"""What `./x bench` measures (specs/planned/cortex-m-core/bench-measurement.md), against the fake simulator and the
fake perf (testdata/), a recorded real `perf stat --per-thread -x,` output, and fake /proc and /sys files: each of
the three quiet checks fails its run, and the simulator's own CPU time doesn't; an attached perf that never enabled,
a missing thread name, and the all-threads count taken as the emulation thread's are seen; a reference matches only
its key, is written only from a complete set of passed runs, and a canary that differs from it fails and never
changes it. Each would otherwise put a wrong number into the table silently (tooling-guidelines.md)."""
import json, os, pathlib, shutil, sys, unittest
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import bench  # noqa: E402

ROOT = HERE.parents[1]
WORK = ROOT / "target/test-bench-measurement"
FAKE_PERF = [sys.executable, "-B", str(HERE / "testdata/fake_perf.py")]
RECORDED = HERE / "testdata/perf-per-thread.csv"  # real perf 6.8.12, attached to a process with 3 named threads
TIMEOUT = 30  # seconds, of one fake run
EMBENCH_OUT = "verify_benchmark: 1\n"
HZ = os.sysconf("SC_CLK_TCK")


def cpu_with_sibling():
    """A CPU this process may use that has an SMT sibling, else any."""
    allowed = sorted(os.sched_getaffinity(0))
    return next((c for c in allowed if bench.thread_siblings(c) != {c}), allowed[0])


class Work(unittest.TestCase):
    def setUp(self):
        self.dir = WORK / self.id().rsplit(".", 1)[-1]
        shutil.rmtree(self.dir, ignore_errors=True)
        self.dir.mkdir(parents=True)


class RunTest(Work):
    def run_fake(self, cpus=None, thread=None, **checks):
        argv = [sys.executable, "-B", str(HERE / "testdata/fake_sim.py"), "120", "1", EMBENCH_OUT]
        return bench.measure(argv, self.dir / "run", benchmark="crc32", perf=FAKE_PERF,
                             cpus=cpus or [cpu_with_sibling()], timeout=TIMEOUT, iterations=10, thread=thread, **checks)

    def test_the_emulation_thread_is_counted_apart_from_all_threads(self):
        run = self.run_fake(thread="sim-emu")
        self.assertEqual(run["instructions"], 1000)  # the launching perf: all threads
        self.assertEqual(run["emu_instructions"], 400)  # the attached perf's row of sim-emu, not sim-main's 600
        self.assertEqual(run["cpu_s"], 0.25)
        self.assertEqual(run["emu_cpu_s"], 0.1)
        self.assertGreaterEqual(run["run_delay_s"], 0)

    def test_without_a_name_the_main_thread_is_the_emulation_thread(self):
        self.assertEqual(self.run_fake()["emu_instructions"], 600)

    def test_a_missing_thread_name_fails(self):
        with self.assertRaises(bench.RunFailed) as cm:
            self.run_fake(thread="CPU 0/TCG")
        self.assertIn("no thread named 'CPU 0/TCG'", str(cm.exception))

    def test_an_attached_perf_that_never_enabled_fails(self):
        with mock.patch.dict(os.environ, {"FAKE_PERF_ATTACHED_IGNORE_ENABLE": "1"}):
            with self.assertRaises(bench.RunFailed) as cm:
                self.run_fake(thread="sim-emu")
        self.assertIn("not counted", str(cm.exception))

    def quiet_run(self, busy, others_max=50.0):
        """The fake run with /proc/stat's busy ticks in the window as BUSY {"other", "siblings", "own"} seconds."""
        cpu = cpu_with_sibling()
        siblings = bench.thread_siblings(cpu) - {cpu}
        others = set(range(os.cpu_count())) - siblings - {cpu}
        after = {c: 0 for c in range(os.cpu_count())}
        for group, seconds in busy.items():
            cpus = {"other": others, "siblings": siblings, "own": {cpu}}[group]
            for c in cpus:
                after[c] = round(seconds * HZ / len(cpus))
        limits = {"siblings": 50.0, "foreign": 50.0}  # percent of one CPU; the other CPUs: OTHERS_MAX
        with mock.patch.object(bench, "cpu_ticks", side_effect=[{c: 0 for c in after}, after]), \
                mock.patch.object(bench, "QUIET_LIMITS", limits):
            return self.run_fake(cpus=[cpu], others_max=others_max)

    def assert_not_quiet(self, words, busy, others_max=50.0):
        with self.assertRaises(bench.RunFailed) as cm:
            self.quiet_run(busy, others_max)
        self.assertIn(words, str(cm.exception))

    def test_busy_other_cpus_fail_the_run(self):
        self.assert_not_quiet("other CPUs", {"other": 1.0, "own": 0.25})

    def test_the_other_cpus_limit_is_the_option_not_its_default(self):
        # The fake window lasts 0.25 to 0.31 s. 0.125 s busy is 40 to 50 %: over a given 30, under the default.
        self.assertGreater(bench.OTHERS_MAX, 50)
        self.assert_not_quiet("other CPUs", {"other": 0.125, "own": 0.25}, others_max=30.0)
        # OTHERS_MAX % of 0.4 s busy is 1.29 to 1.6 times the default: over it, under a given twice the default.
        run = self.quiet_run({"other": bench.OTHERS_MAX / 100 * 0.4, "own": 0.25}, others_max=2 * bench.OTHERS_MAX)
        self.assertGreater(run["quiet"]["other"], bench.OTHERS_MAX)

    def test_busy_smt_siblings_fail_the_run(self):
        if bench.thread_siblings(cpu_with_sibling()) == {cpu_with_sibling()}:
            self.skipTest("no SMT sibling here")
        self.assert_not_quiet("SMT siblings", {"siblings": 1.0, "own": 0.25})

    def test_foreign_time_on_the_run_cpus_fails_the_run(self):
        self.assert_not_quiet("foreign", {"own": 1.0})  # 0.75 s more than the simulator's 0.25 s of task-clock

    def test_run_cpus_busy_with_the_simulator_itself_pass(self):
        run = self.quiet_run({"own": 0.25})  # the fake perf's task-clock: 250 ms
        self.assertAlmostEqual(run["quiet"]["foreign"], 0.0, delta=1e-9)

    def test_a_short_window_is_not_checked(self):
        with mock.patch.object(bench, "cpu_ticks", side_effect=[{0: 0}, {0: 10 ** 6}]), \
                mock.patch.object(bench, "QUIET_WINDOW", 1.0):
            self.assertIsNone(self.run_fake(others_max=50.0)["quiet"])  # the fake's window, 0.25 s, is shorter

    def test_the_empty_window_and_the_competitors_get_their_checks(self):
        self.assertEqual(bench.checks_for("ours", "crc32", 50.0, 5.0, 4e9),
                         {"others_max": 50.0, "idle_clock_hz": 4e9, "clock_drop": 5.0})
        self.assertEqual(bench.checks_for("ours", bench.EMPTY, 50.0, 5.0, 4e9),
                         {"others_max": None, "idle_clock_hz": None, "clock_drop": 5.0})
        for sim in bench.COMPETITORS:
            self.assertEqual(bench.checks_for(sim, "crc32", 50.0, 5.0, 4e9),
                             {"others_max": 50.0, "idle_clock_hz": None, "clock_drop": 5.0})

    def clock_run(self, ghz, clock_drop=5.0):
        """The fake run with the fake perf's cycles at GHZ, checked against an idle clock of 4 GHz."""
        with mock.patch.dict(os.environ, {"FAKE_PERF_GHZ": str(ghz)}):
            return self.run_fake(idle_clock_hz=4.0e9, clock_drop=clock_drop)

    def test_a_hot_run_fails(self):
        with self.assertRaises(bench.RunFailed) as cm:
            self.clock_run(3.6)  # 10 % below the idle clock
        self.assertIn("the CPU is hot", str(cm.exception))

    def test_a_short_hot_window_fails_too(self):
        with mock.patch.object(bench, "QUIET_WINDOW", 10.0), self.assertRaises(bench.RunFailed) as cm:
            self.clock_run(3.6)
        self.assertIn("the CPU is hot", str(cm.exception))

    def test_a_run_at_the_idle_clock_passes(self):
        run = self.clock_run(3.9)  # 2.5 % below
        self.assertAlmostEqual(run["clock_hz"], 3.9e9, delta=1e6)
        self.assertEqual(run["emu_cycles"], round(150 * 1e6 * 3.9))  # sim-main's 150 ms, the main thread

    def test_the_clock_drop_is_the_option_not_its_default(self):
        with self.assertRaises(bench.RunFailed):
            self.clock_run(3.88, clock_drop=2.0)  # 3 % below: over a given 2, under the default 5
        self.clock_run(3.72, clock_drop=10.0)  # 7 % below: over the default 5, under a given 10


class PerThreadTest(unittest.TestCase):
    """The parser on the recorded real output: its header, `comm-tid` rows with spaces and slashes, `<not counted>`."""

    def test_the_recorded_output_parses(self):
        rows = bench.parse_per_thread(RECORDED.read_text())
        self.assertEqual(sorted(r["comm"] for r in rows.values()), ["CPU 0/TCG", "idle-thread", "rec-main"])
        tid = next(t for t, r in rows.items() if r["comm"] == "CPU 0/TCG")
        instructions, cycles, cpu_s = bench.thread_counts(rows, tid, "crc32")
        self.assertEqual((instructions, cycles), (9100860237, 3110721900))
        self.assertAlmostEqual(cpu_s, 0.97118)

    def test_a_thread_not_counted_fails(self):
        rows = bench.parse_per_thread(RECORDED.read_text())
        tid = next(t for t, r in rows.items() if r["comm"] == "idle-thread")
        with self.assertRaises(bench.RunFailed) as cm:
            bench.thread_counts(rows, tid, "crc32")
        self.assertIn("not counted", str(cm.exception))

    def test_a_thread_without_a_row_fails(self):
        with self.assertRaises(bench.RunFailed):
            bench.thread_counts(bench.parse_per_thread(RECORDED.read_text()), 1, "crc32")


def fake_machine(root, **override):
    files = {"proc/cpuinfo": "model name\t: Fake CPU 7\nmicrocode\t: 0xa70410a\n",
             "proc/sys/kernel/osrelease": "7.2.11-200.fc44.x86_64\n",
             "proc/cmdline": "BOOT_IMAGE=/vmlinuz root=UUID=1234 rw mitigations=auto\n",
             "sys/devices/system/cpu/amd_pstate/status": "active\n",
             "sys/devices/system/cpu/cpu12/cpufreq/energy_performance_preference": "balance_performance\n",
             "sys/devices/system/cpu/cpu14/cpufreq/energy_performance_preference": "balance_performance\n",
             "sys/devices/system/cpu/cpufreq/boost": "1\n",
             "sys/devices/system/cpu/smt/control": "on\n",
             "sys/class/power_supply/ACAD/type": "Mains\n",
             "sys/class/power_supply/ACAD/online": "1\n",
             **override}
    shutil.rmtree(root, ignore_errors=True)
    for name, text in files.items():
        (root / name).parent.mkdir(parents=True, exist_ok=True)
        (root / name).write_text(text)
    return bench.machine_key([12, 14], root)


class ProcStatTest(Work):
    def test_busy_ticks_leave_out_idle_and_iowait(self):
        stat = self.dir / "stat"
        # user nice system idle iowait irq softirq steal guest guest_nice
        stat.write_text("cpu  10 20 30 4000 500 6 7 8 0 0\n"
                        "cpu0 1 2 3 1000 100 4 5 6 0 0\n"
                        "cpu1 10 0 0 3000 400 0 0 1 0 0\n"
                        "intr 12345\nctxt 678\n")
        self.assertEqual(bench.cpu_ticks(stat), {0: 1 + 2 + 3 + 4 + 5 + 6, 1: 10 + 1})


def run_of(instructions=10 ** 9, wall_s=1.0):
    return {"instructions": instructions, "emu_instructions": instructions - 10, "wall_s": wall_s, "cpu_s": wall_s,
            "emu_cpu_s": wall_s, "cycles": 8 * 10 ** 9, "emu_cycles": 8 * 10 ** 9, "run_delay_s": 0.0,
            "quiet": {"other": 1.0, "siblings": 0.0, "foreign": 0.0}}


CALIBRATION = {"idle_clock_hz": 4.0e9, "clocks_hz": [4.0e9] * 3, "others_max": 75.0, "clock_drop": 5.0}


def measured_of(run_one, benchmarks=None):
    return {**bench.measure_reference(run_one, benchmarks or bench.BENCHMARKS), "calibration": CALIBRATION}


class ReferenceTest(Work):
    def key(self, **parts):
        files = self.dir / "files"
        binaries = {"qemu-system-arm": files / "qemu-system-arm", "libc.so.6": files / "libc.so.6"}
        if not files.exists():
            (files / "renode").mkdir(parents=True)
            (files / "qemu-system-arm").write_bytes(b"qemu")
            (files / "libc.so.6").write_bytes(b"libc")
            (files / "renode/Renode.dll").write_bytes(b"renode")
            (files / "elfs").mkdir()
            (files / "elfs/crc32.elf").write_bytes(b"elf")
        key = {"machine": fake_machine(self.dir / "root"),
               "tools": bench.tools_key({"perf": "perf version 6.8.12", "gdb": "GNU gdb 16.3"}, binaries,
                                        {"renode": files / "renode"}),
               "workload": bench.workload_key({"qemu-an505": files / "elfs"}),
               "method": bench.method_key()}
        return {**key, **parts}

    def write(self, key):
        return bench.write_reference(self.dir / "reference", key, measured_of(lambda rnd, sim, b: run_of()))

    def assert_no_match(self, key):
        with self.assertRaises(bench.BenchError) as cm:
            bench.find_reference(key, self.dir / "reference")
        self.assertIn("./x bench-reference", str(cm.exception))

    def assert_nothing_written(self):
        self.assertFalse((self.dir / "reference").exists() and any((self.dir / "reference").iterdir()))

    def test_the_same_key_matches(self):
        path = self.write(self.key())
        found, ref = bench.find_reference(self.key(), self.dir / "reference")
        self.assertEqual(found, path)
        self.assertEqual(path.name, f"{bench.key_digest(self.key())}.json")
        self.assertEqual(len(ref["runs"]["crc32"]["qemu"]), bench.REFERENCE_ROUNDS)
        self.assertEqual(ref["calibration"], CALIBRATION)

    def test_each_machine_part_changes_the_key(self):
        self.write(self.key())
        changes = {"proc/cpuinfo": "model name\t: Fake CPU 8\nmicrocode\t: 0xa70410a\n",
                   "proc/sys/kernel/osrelease": "7.2.12-200.fc44.x86_64\n",
                   "proc/cmdline": "BOOT_IMAGE=/vmlinuz root=UUID=1234 rw mitigations=off\n",
                   "sys/devices/system/cpu/amd_pstate/status": "passive\n",
                   "sys/devices/system/cpu/cpu14/cpufreq/energy_performance_preference": "performance\n",
                   "sys/devices/system/cpu/cpufreq/boost": "0\n",
                   "sys/devices/system/cpu/smt/control": "off\n",
                   "sys/class/power_supply/ACAD/online": "0\n"}
        for name, text in changes.items():
            with self.subTest(name):
                self.assert_no_match(self.key(machine=fake_machine(self.dir / "root2", **{name: text})))
        with self.subTest("microcode"):
            self.assert_no_match(self.key(machine=fake_machine(
                self.dir / "root2", **{"proc/cpuinfo": "model name\t: Fake CPU 7\nmicrocode\t: 0xa70410b\n"})))
        with self.subTest("the pinned CPUs"):
            fake_machine(self.dir / "root2")
            self.assert_no_match(self.key(machine=bench.machine_key([12], self.dir / "root2")))

    def test_the_key_holds_no_disk_or_boot_image(self):
        machine = fake_machine(self.dir / "root")
        self.assertEqual(machine["cmdline"], "rw mitigations=auto")
        self.assertEqual(machine, fake_machine(self.dir / "root", **{"proc/cmdline": "BOOT_IMAGE=/b root=UUID=9 rw "
                                                                                     "mitigations=auto\n"}))

    def test_each_tool_part_changes_the_key(self):
        self.write(self.key())
        files = self.dir / "files"
        for name in ("qemu-system-arm", "libc.so.6", "renode/Renode.dll"):
            with self.subTest(name):
                old = (files / name).read_bytes()
                (files / name).write_bytes(old + b"!")
                self.assert_no_match(self.key())
                (files / name).write_bytes(old)
        for name in ("perf", "gdb"):
            with self.subTest(name):
                versions = {"perf": "perf version 6.8.12", "gdb": "GNU gdb 16.3", name: "other"}
                self.assert_no_match(self.key(tools=bench.tools_key(
                    versions, {"qemu-system-arm": files / "qemu-system-arm", "libc.so.6": files / "libc.so.6"},
                    {"renode": files / "renode"})))
        self.key()  # unchanged again: it matches
        bench.find_reference(self.key(), self.dir / "reference")

    def test_a_workload_change_changes_the_key(self):
        self.write(self.key())
        (self.dir / "files/elfs/crc32.elf").write_bytes(b"elf2")
        self.assert_no_match(self.key())

    def test_a_method_change_changes_the_key(self):
        self.write(self.key())
        source = bench.SOURCE.read_text()
        head, tail = source.split(bench.MEASUREMENT_END, 1)
        with self.subTest("the measurement code"):
            self.assert_no_match(self.key(method=bench.method_key(head.replace("RUN_TIMEOUT = 600", "RUN_TIMEOUT = 601")
                                                                  + bench.MEASUREMENT_END + tail)))
        with self.subTest("the Renode platform"):
            repl = self.dir / "other.repl"
            repl.write_text(bench.RENODE_REPL.read_text() + "\n")
            self.assert_no_match(self.key(method=bench.method_key(repl=repl)))
        with self.subTest("not the presentation after the measurement"):
            self.assertEqual(bench.method_key(head + bench.MEASUREMENT_END + tail + "\n# a comment\n"),
                             bench.method_key())

    def test_a_failed_run_writes_nothing(self):
        calls = []

        def run_one(label, sim, b, checks):
            calls.append((label, sim, b, checks))
            if len(calls) == 50:
                raise bench.RunFailed(f"{b}: the machine is not quiet")
            return run_of()

        with mock.patch.object(bench, "calibrate", return_value=(4.0e9, {"clocks_hz": [4.0e9] * 3})), \
                mock.patch.object(bench, "cool_down", return_value=[4.0e9]), self.assertRaises(bench.RunFailed):
            bench.write_reference(self.dir / "reference", self.key(), bench.reference_sequence(
                run_one, lambda: None, [0], 33.0, 2.0, bench.BENCHMARKS))
        self.assert_nothing_written()
        # The competitors get the quiet checks (the given limit) but no clock check.
        self.assertEqual(calls[3][3], {"others_max": 33.0, "idle_clock_hz": None, "clock_drop": 2.0})

    def test_a_run_refused_once_is_stored_from_its_repeat(self):
        refusals = {("round-1", "qemu", "crc32")}

        def run_one(label, sim, b, checks):
            if (label, sim, b) in refusals:
                refusals.remove((label, sim, b))
                raise bench.Refused(f"{b}: the machine is not quiet: SMT siblings busy 28.5 % of a CPU")
            return run_of(instructions=10 ** 9 + 1)

        cools = []
        with mock.patch.object(bench, "calibrate", return_value=(4.0e9, {"clocks_hz": [4.0e9] * 3})), \
                mock.patch.object(bench, "cool_down", side_effect=lambda *a, **k: cools.append(1) or [4.0e9]):
            measured = bench.reference_sequence(run_one, lambda: None, [0], 33.0, 2.0, bench.BENCHMARKS)
        crc32 = measured["runs"]["crc32"]["qemu"]
        self.assertEqual([r["repeats"] for r in crc32], [1, 0, 0])
        self.assertEqual(crc32[0]["instructions"], 10 ** 9 + 1)  # the repeat's measurement
        self.assertEqual(len(cools), len(bench.BENCHMARKS) * bench.REFERENCE_ROUNDS + 1)  # one more, after the refusal
        path = bench.write_reference(self.dir / "reference", self.key(), measured)
        self.assertEqual(json.loads(path.read_text())["runs"]["crc32"]["qemu"][0]["repeats"], 1)

    def test_the_reference_sequence_calibrates_then_cools_down_before_each_benchmark(self):
        events = []
        with mock.patch.object(bench, "calibrate", side_effect=lambda *a, **k: events.append("calibrate") or
                               (4.0e9, {"clocks_hz": [4.0e9] * 3})), \
                mock.patch.object(bench, "cool_down", side_effect=lambda *a, **k: events.append("cool") or [4.0e9]):
            measured = bench.reference_sequence(lambda label, s, b, checks: events.append(b) or run_of(),
                                                lambda: None, [0], 33.0, 2.0, ["crc32", "edn"])
        round_1 = ["calibrate", *[bench.EMPTY] * 3, "cool", *["crc32"] * 3, "cool", *["edn"] * 3]
        self.assertEqual(events[:len(round_1)], round_1)
        self.assertEqual(measured["calibration"], {"idle_clock_hz": 4.0e9, "clocks_hz": [4.0e9] * 3,
                                                   "others_max": 33.0, "clock_drop": 2.0})

    def test_a_partial_set_writes_nothing(self):
        measured = measured_of(lambda rnd, sim, b: run_of())
        cases = {"a benchmark": lambda m: m["runs"].pop("crc32"),
                 "a simulator": lambda m: m["runs"]["crc32"].pop("renode"),
                 "a round": lambda m: m["runs"]["crc32"]["unicorn"].pop(),
                 "the empty window": lambda m: m["empty"].pop("qemu"),
                 "the calibration": lambda m: m.pop("calibration")}
        for name, cut in cases.items():
            with self.subTest(name):
                partial = json.loads(json.dumps(measured))
                cut(partial)
                with self.assertRaises(bench.BenchError):
                    bench.write_reference(self.dir / "reference", self.key(), partial)
                self.assert_nothing_written()
        with self.subTest("a subset of the benchmarks"):
            with self.assertRaises(bench.BenchError):
                bench.write_reference(self.dir / "reference", self.key(),
                                      measured_of(lambda rnd, sim, b: run_of(), ["crc32"]))

    def reference(self, walls=(1.0, 1.05, 1.1)):
        rounds = iter(walls * 1000)
        path = bench.write_reference(self.dir / "reference", self.key(),
                                     measured_of(lambda rnd, sim, b: run_of(wall_s=next(rounds))))
        return path, json.loads(path.read_text())

    def test_a_canary_like_the_reference_passes_and_changes_nothing(self):
        path, ref = self.reference()
        before = path.read_bytes()
        bench.canary(ref, lambda sim, b: run_of(wall_s=1.08))
        self.assertEqual(path.read_bytes(), before)

    def test_a_canary_within_one_in_ten_to_the_fifth_passes(self):
        _, ref = self.reference()
        bench.canary(ref, lambda sim, b: run_of(instructions=10 ** 9 + 5000, wall_s=1.05))  # 5 per million
        bench.canary(ref, lambda sim, b: run_of(instructions=10 ** 9 - 9000, wall_s=1.05))

    def test_a_canary_with_other_instructions_fails(self):
        _, ref = self.reference()
        for instructions in (10 ** 9 + 20000, 10 ** 9 - 11000):  # 20 and 11 per million
            with self.subTest(instructions=instructions), self.assertRaises(bench.BenchError) as cm:
                bench.canary(ref, lambda sim, b: run_of(instructions=instructions, wall_s=1.05))
            self.assertIn("./x bench-reference", str(cm.exception))

    def test_a_canary_with_another_wall_time_fails(self):
        _, ref = self.reference()
        for wall in (1.0 * (1 - bench.CANARY_MARGIN) - 0.01, 1.1 * (1 + bench.CANARY_MARGIN) + 0.01):
            with self.subTest(wall=wall), self.assertRaises(bench.BenchError) as cm:
                bench.canary(ref, lambda sim, b: run_of(wall_s=wall))
            self.assertIn("./x bench-reference", str(cm.exception))

    def test_the_canary_runs_qemu_on_the_shortest_benchmark(self):
        _, ref = self.reference()
        ref["runs"]["edn"]["qemu"] = [run_of(wall_s=0.5)] * 3
        seen = []
        bench.canary(ref, lambda sim, b: seen.append((sim, b)) or run_of(wall_s=0.5))
        self.assertEqual(seen, [("qemu", "edn")] * bench.CANARY_RUNS)

    def test_the_canary_skips_a_window_too_short_for_the_checks(self):
        _, ref = self.reference()
        ref["runs"]["edn"]["qemu"] = [run_of(wall_s=bench.QUIET_WINDOW * 0.9)] * 3
        ref["runs"]["st"]["qemu"] = [run_of(wall_s=0.6)] * 3
        seen = []
        bench.canary(ref, lambda sim, b: seen.append(b) or run_of(wall_s=0.6))
        self.assertEqual(set(seen), {"st"})

    def test_a_reference_without_a_long_enough_window_is_one_line(self):
        _, ref = self.reference()
        for b in bench.BENCHMARKS:
            ref["runs"][b]["qemu"] = [run_of(wall_s=0.1)] * 3
        with self.assertRaises(bench.BenchError):
            bench.canary(ref, lambda sim, b: run_of(wall_s=0.1))

    def bench_run(self, events, label, sim, b, checks):
        events.append((label, sim, b, checks))
        return {**run_of(wall_s=1.05), "stdout": "cycles 1600000000\n"}

    def test_the_bench_sequence(self):
        _, ref = self.reference()
        events = []
        done = bench.bench_sequence(ref, ["crc32", "edn"], lambda *a: self.bench_run(events, *a),
                                    lambda: events.append("cool") or {"clock_hz": 4.0e9, "cpu_s": 0.1}, 33.0, 2.0)
        canary_checks = {"others_max": 33.0, "idle_clock_hz": None, "clock_drop": 2.0}
        ours = {"others_max": 33.0, "idle_clock_hz": 4.0e9, "clock_drop": 2.0}  # the reference's idle clock
        self.assertEqual(events, ["cool", *[("canary", "qemu", done["canary"]["benchmark"], canary_checks)] * 5,
                                  ("round-1", "ours", bench.EMPTY,
                                   {"others_max": None, "idle_clock_hz": None, "clock_drop": 2.0}),
                                  "cool", ("round-1", "ours", "crc32", ours), "cool", ("round-1", "ours", "edn", ours)])
        # 1.6e9 guest cycles are 10 s; the emulation thread's 8e9 cycles at the idle 4 GHz are 2 s.
        self.assertAlmostEqual(done["runs"]["crc32"]["rt_nominal"], 5.0)
        self.assertAlmostEqual(done["runs"]["crc32"]["rt"], 10 / 1.05)
        self.assertNotIn("stdout", done["runs"]["crc32"])
        table = bench.table(done["runs"], done["cycles"], ref, "2026-11-25", ["crc32"]).splitlines()
        self.assertEqual(len(table), 2 + len(bench.SIMS))
        self.assertEqual(table[2].split()[-1], "5.00")  # ours: rt nom
        self.assertEqual(table[2].split()[-3], "9.52")  # ours: rt
        self.assertEqual([line.split()[-1] for line in table[3:]], ["-"] * len(bench.COMPETITORS))

    def test_a_reference_without_its_calibration_is_one_line(self):
        _, ref = self.reference()
        del ref["calibration"]
        with self.assertRaises(bench.BenchError) as cm:
            bench.bench_sequence(ref, ["crc32"], lambda *a: run_of(), lambda: None, 33.0, 2.0)
        self.assertIn("./x bench-reference", str(cm.exception))

    def test_the_options(self):
        a = bench.options(["--others-max", "33", "--clock-drop", "2"])
        self.assertEqual((a.others_max, a.clock_drop), (33.0, 2.0))
        a = bench.options([])
        self.assertEqual((a.others_max, a.clock_drop), (bench.OTHERS_MAX, bench.CLOCK_DROP))


class RepeatTest(unittest.TestCase):
    """A run refused by a quiet or the clock check is repeated after a cool-down, up to REFUSAL_ATTEMPTS runs."""

    def runs(self, outcomes):
        """A fake run giving OUTCOMES in turn (an exception is raised); (it, the cool-downs seen)."""
        it, cools = iter(outcomes), []

        def run():
            outcome = next(it)
            if isinstance(outcome, Exception):
                raise outcome
            return outcome

        return run, cools

    def test_a_run_refused_once_then_passing_keeps_its_repeat_count(self):
        run, cools = self.runs([bench.Refused("crc32: the CPU is hot"), {"wall_s": 2.0}])
        self.assertEqual(bench.repeated(run, lambda: cools.append(1)), {"wall_s": 2.0, "repeats": 1})
        self.assertEqual(cools, [1])

    def test_a_run_refused_three_times_aborts(self):
        refusal = bench.Refused("crc32: the machine is not quiet: SMT siblings busy 24.6 % of a CPU")
        run, cools = self.runs([refusal] * bench.REFUSAL_ATTEMPTS + [{"wall_s": 2.0}])
        with self.assertRaises(bench.BenchError) as cm:
            bench.repeated(run, lambda: cools.append(1))
        self.assertNotIsInstance(cm.exception, bench.Refused)
        self.assertIn("SMT siblings busy 24.6 %", str(cm.exception))
        self.assertIn(f"{bench.REFUSAL_ATTEMPTS} runs in a row refused", str(cm.exception))
        self.assertEqual(len(cools), bench.REFUSAL_ATTEMPTS - 1)

    def test_a_failed_self_check_is_not_repeated(self):
        run, cools = self.runs([bench.RunFailed("crc32: r0 = 0"), {"wall_s": 2.0}])
        with self.assertRaises(bench.RunFailed):
            bench.repeated(run, lambda: cools.append(1))
        self.assertEqual(cools, [])

    def test_the_checks_refuse(self):
        with self.assertRaises(bench.Refused):
            bench.check_clock(3.0e9, 4.0e9, 12.0, "crc32")
        with self.assertRaises(bench.Refused):
            bench.check_quiet({"other": 300.0, "siblings": 0.0, "foreign": 0.0}, "crc32", 1.0, 250.0)


class FakeTime:
    def __init__(self):
        self.t = 0.0

    def now(self):
        return self.t

    def sleep(self, seconds):
        self.t += seconds


class ClockTest(unittest.TestCase):
    """The idle clock's calibration, the cool-down, and the real-time factor at the nominal clock, with fake runs and
    a fake time: each run takes 0.1 s, the pause 5 s."""
    IDLE = {c: 0 for c in range(os.cpu_count())}

    def calibrate(self, clocks, ticks=None, timeout=900):
        time, it = FakeTime(), iter(clocks)

        def run():
            time.t += 0.1
            return {"clock_hz": next(it), "cpu_s": 0.1}

        result = bench.calibrate(run, [0], 75.0, timeout=timeout, pause=5, span=120, now=time.now, sleep=time.sleep,
                                 ticks=ticks or (lambda: self.IDLE))
        return result, time.t

    def test_a_steady_clock_settles_after_the_span(self):
        (idle, info), t = self.calibrate([4.8e9] * 1000)
        self.assertAlmostEqual(idle, 4.8e9)
        self.assertGreaterEqual(t, 120)
        self.assertLess(t, 130)

    def test_a_slowly_rising_clock_does_not_settle_early(self):
        # Recovering from heat: 0.5 % more per run (5 s), 40 runs, then steady. Two runs in a row always agree within
        # 1 %, so only the span keeps it from settling on a low clock.
        clocks = [4.0e9 * 1.005 ** min(i, 40) for i in range(1000)]
        (idle, _), t = self.calibrate(clocks)
        self.assertGreater(t, 40 * 5.1 + 60)  # well past the rise's end (run 40 at 204 s)
        self.assertAlmostEqual(idle / clocks[40], 1.0, delta=0.005)

    def test_a_calibration_that_never_settles_fails_after_its_timeout(self):
        with self.assertRaises(bench.BenchError) as cm:
            self.calibrate([4.0e9 * 1.005 ** i for i in range(1000)], timeout=300)  # rising all the time
        self.assertIn("didn't settle within 300 s", str(cm.exception))

    def test_a_steady_clock_with_the_idle_scatter_settles(self):
        # Single runs on the idle machine scattered from 4.67 to 4.89 GHz (2026-11-25).
        scatter = [4.739, 4.855, 4.672, 4.791, 4.819, 4.860, 4.820, 4.757, 4.853, 4.782, 4.788, 4.865, 4.822]
        (idle, _), t = self.calibrate([c * 1e9 for c in scatter * 100])
        self.assertAlmostEqual(idle / 4.8e9, 1.0, delta=0.01)
        self.assertLess(t, 130)

    def test_a_busy_machine_does_not_settle(self):
        busy = iter(range(1, 10 ** 6))

        def ticks():  # every other CPU busy all the time
            n = next(busy) * 10 * os.sysconf("SC_CLK_TCK")
            return {c: n for c in range(os.cpu_count())}

        with self.assertRaises(bench.BenchError) as cm:
            self.calibrate([4.8e9] * 1000, ticks=ticks, timeout=300)
        self.assertIn("other CPUs busy", str(cm.exception))

    def cool_down(self, clocks, timeout=600):
        time, it = FakeTime(), iter(clocks)
        return bench.cool_down(lambda: {"clock_hz": next(it)}, 4.8e9, 5.0, timeout=timeout, pause=5, now=time.now,
                               sleep=time.sleep)

    def test_the_cool_down_waits_and_then_proceeds(self):
        self.assertEqual(self.cool_down([3.7e9, 4.2e9, 4.6e9, 1.0]), [3.7e9, 4.2e9, 4.6e9])  # 4.56 GHz passes

    def test_a_cool_down_that_never_cools_fails_after_its_timeout(self):
        with self.assertRaises(bench.BenchError) as cm:
            self.cool_down([3.7e9] * 1000, timeout=60)
        self.assertIn("didn't cool down within 60 s", str(cm.exception))

    def test_the_nominal_real_time_factor_counts_cycles_at_the_idle_clock(self):
        # 1.6e9 guest cycles are 10 s at 160 MHz; 8e9 host cycles are 2 s at an idle clock of 4 GHz: 5.0, whatever the
        # wall time a hot CPU took.
        self.assertAlmostEqual(bench.rt_nominal(1_600_000_000, 8_000_000_000, 4.0e9), 5.0)
        self.assertAlmostEqual(bench.rt_nominal(1_600_000_000, 8_000_000_000, 4.0e9),
                               1_600_000_000 / bench.CLOCK_HZ / (8_000_000_000 / 4.0e9))


if __name__ == "__main__":
    unittest.main()
