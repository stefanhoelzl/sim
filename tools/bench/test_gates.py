"""The gates of `./x bench-reference` (core.Monitor, reference.py's attempts, --check, --against) on fake probes, the
stub simulator, and fake runs: each test guards a run measured on a busy machine and recorded, a good run thrown away,
or a failed combination recorded (tooling-guidelines.md)."""
import contextlib, io, json, os, pathlib, subprocess, sys, threading, time, types, unittest
from contextlib import redirect_stdout
from unittest import mock

from test_wall_time import HERE, MACHINE, SIMS, Work, run_of  # noqa: E402  (test_wall_time puts tools/bench on the path)
import common  # noqa: E402
import core  # noqa: E402
import reference  # noqa: E402

HZ = os.sysconf("SC_CLK_TCK")
CPU = max(os.sched_getaffinity(0))
SIBLINGS = core.thread_siblings(CPU) - {CPU}
OTHERS = sorted(set(core.cpu_ticks()) - {CPU} - SIBLINGS)


class Machine:
    """A fake machine for a Monitor's probe and clock: per second, the busy CPUs of the other threads, of the siblings, and
    of the monitor's own process; a temperature; a clock."""

    def __init__(self):
        self.t, self.others, self.siblings, self.own, self.temperature, self.clock_mhz = 0.0, 0.2, 0.0, 0.0, 80.0, 4800.0
        self.ticks, self.own_ticks = {c: 0.0 for c in [CPU, *SIBLINGS, *OTHERS]}, 0.0
        self.mains, self.profile = True, "performance"

    def advance(self, dt):
        self.t += dt
        for c in OTHERS:
            self.ticks[c] += self.others / len(OTHERS) * HZ * dt
        for c in SIBLINGS:
            self.ticks[c] += self.siblings / len(SIBLINGS) * HZ * dt
        self.ticks[OTHERS[0]] += self.own * HZ * dt  # the monitor runs on another CPU
        self.own_ticks += self.own * HZ * dt

    def probe(self, cpus):
        return dict(self.ticks), self.own_ticks, self.temperature, self.clock_mhz, self.mains, self.profile


def monitor(machine, max_mhz=5000.0):
    m = core.Monitor([CPU], max_mhz, probe=machine.probe, clock=lambda: machine.t)
    m.sleep = lambda dt: (machine.advance(dt), m.sample())
    return m


def run_for(m, machine, seconds):
    for _ in range(round(seconds / core.SAMPLE_S)):
        machine.advance(core.SAMPLE_S)
        m.sample()


class GateTest(unittest.TestCase):
    def watched(self, machine, before=7.0, during=2.0, **change):
        """(the kills, the reason, the extremes) of a run of DURING seconds watched after BEFORE quiet ones, the
        machine changed by CHANGE at the watch's start."""
        m, kills = monitor(machine), []
        run_for(m, machine, before)
        m.watch(lambda: kills.append(machine.t))
        m.timed()  # the window's go
        for k, v in change.items():
            setattr(machine, k, v)
        run_for(m, machine, during)
        return (kills, *m.unwatch())

    def test_a_quiet_run_passes_and_records_what_the_gates_saw(self):
        kills, reason, seen = self.watched(Machine())
        self.assertEqual((kills, reason), ([], None))
        self.assertAlmostEqual(seen["other_threads_percent"], 20 / len(OTHERS), delta=0.2)
        self.assertEqual(seen["clock_mhz"], 4800)
        self.assertEqual(seen["temperature"], 80)

    @unittest.skipUnless(SIBLINGS, "no SMT sibling")
    def test_a_load_over_the_limit_kills_the_run_once(self):
        """Guards: a run on a busy machine recorded, or a run killed again after its first gate."""
        kills, reason, _ = self.watched(Machine(), siblings=core.SIBLINGS_LIMIT / 100 + 0.5)
        self.assertEqual(len(kills), 1)
        self.assertIn("SMT siblings", reason)
        self.assertLess(kills[0], 7.0 + 1.0)  # within the first window

    @unittest.skipUnless(SIBLINGS, "no SMT sibling")
    def test_a_gate_holds_over_the_window_not_over_one_sample(self):
        """Guards: a short spike (one sample at 5 times the limit, half the limit over a 1 s window) killing a good run."""
        machine = Machine()
        m, kills = monitor(machine), []
        run_for(m, machine, 7.0)
        m.watch(lambda: kills.append(machine.t))
        m.timed()  # the window's go
        machine.siblings = 5 * core.SIBLINGS_LIMIT / 100
        run_for(m, machine, core.SAMPLE_S)
        machine.siblings = 0.0
        run_for(m, machine, 2.0)
        self.assertEqual((kills, m.unwatch()[0]), ([], None))

    def test_the_other_threads_load_stops_no_run_and_is_recorded_without_the_monitor(self):
        """Guards: a gate on the other threads (the human's decision: none), or the monitor's own time recorded as
        theirs."""
        kills, reason, seen = self.watched(Machine(), others=len(OTHERS) * 0.9, own=3.0)
        self.assertEqual((kills, reason), ([], None))
        self.assertAlmostEqual(seen["other_threads_percent"], 90, delta=1)

    @unittest.skipUnless(SIBLINGS, "no SMT sibling")
    def test_a_busy_sibling_kills_the_run(self):
        kills, reason, _ = self.watched(Machine(), siblings=core.SIBLINGS_LIMIT / 100 * 2)
        self.assertIn("SMT siblings", reason)

    def test_the_clock_counts_in_the_run_only_against_the_cpus_max(self):
        """Guards: an idle CPU's low clock before a run failing it, a throttled run passing."""
        machine = Machine()
        machine.clock_mhz = 800.0  # idle before the run
        m, kills = monitor(machine, max_mhz=5000.0), []
        run_for(m, machine, 7.0)
        m.watch(lambda: kills.append(machine.t))
        m.timed()  # the window's go
        machine.clock_mhz = 5000.0 * core.CLOCK_SHARE + 50
        run_for(m, machine, 2.0)
        self.assertEqual((kills, m.unwatch()[0]), ([], None))
        m.watch(lambda: kills.append(machine.t))
        m.timed()  # the window's go
        machine.clock_mhz = 5000.0 * core.CLOCK_SHARE - 50
        run_for(m, machine, 2.0)
        self.assertIn("clock", m.unwatch()[0])

    def test_the_clock_counts_from_the_go_not_from_an_idle_start_or_the_pause(self):
        """Guards: an idle start (Renode waiting for its debugger) or the pause at the stop '1' failing the clock gate
        before the window, or a slow window passing."""
        machine = Machine()
        m, kills = monitor(machine), []
        run_for(m, machine, 7.0)
        m.watch(lambda: kills.append(machine.t))
        machine.clock_mhz = 800.0  # the start, then the pause: idle
        run_for(m, machine, 3.0)
        self.assertEqual((kills, m.reason), ([], None))
        m.timed()
        machine.clock_mhz = 4800.0
        run_for(m, machine, 0.3)
        self.assertEqual((kills, m.unwatch()[0]), ([], None))
        self.assertIsNone(m.samples[-4].clock)
        m.watch(lambda: kills.append(machine.t))
        m.timed()
        machine.clock_mhz = 800.0
        run_for(m, machine, 0.3)
        self.assertIn("clock", m.unwatch()[0])

    def test_a_probe_that_began_before_the_go_has_no_clock(self):
        """Guards: a sample probed in the pause but read after the go, with the pause's idle clock."""
        machine = Machine()
        m = monitor(machine)
        m.watch(lambda: None)

        def probe(cpus):  # the go comes while the probe reads
            m.timed()
            return machine.probe(cpus)
        m.probe, machine.clock_mhz = probe, 800.0
        m.sample()
        self.assertIsNone(m.samples[-1].clock)
        m.sample()
        self.assertEqual(m.samples[-1].clock, 800.0)  # in the window: the run's own

    def test_the_cpus_max_is_their_cpuinfo_max_freq(self):
        path = pathlib.Path(f"/sys/devices/system/cpu/cpu{CPU}/cpufreq/cpuinfo_max_freq")
        want = int(path.read_text()) / 1000 if path.exists() else None
        self.assertEqual(core.Monitor([CPU], probe=Machine().probe).max_mhz, want)

    def test_going_off_mains_power_kills_the_run(self):
        """Guards: a run measured on battery, at another EPP and clock policy."""
        kills, reason, _ = self.watched(Machine(), mains=False)
        self.assertEqual((len(kills), reason), (1, "off mains power"))

    def test_a_change_of_the_platform_profile_kills_the_run(self):
        """Guards: a run measured after the profile, and so the EPP and the clock policy, changed under it."""
        kills, reason, _ = self.watched(Machine(), profile="balanced")
        self.assertEqual((len(kills), reason), (1, "the platform profile is 'balanced', not 'performance'"))
        kills, reason, _ = self.watched(Machine(), profile=None)  # no profile file: nothing to check
        self.assertEqual((kills, reason), ([], None))

    def test_the_command_needs_the_performance_profile_before_anything(self):
        """Guards: a whole command built and measured under another profile."""
        root = pathlib.Path(__file__).resolve().parents[2] / "target/test-bench/profile"
        path = root / "sys/firmware/acpi/platform_profile"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("performance\n")
        core.require_performance(root)
        path.write_text("balanced\n")
        with self.assertRaises(common.BenchError) as e:
            core.require_performance(root)
        self.assertIn("'balanced', not 'performance'", str(e.exception))
        path.unlink()
        core.require_performance(root)  # a machine without the file

        class Refused:
            def open(self):
                raise common.BenchError("profile")
        with mock.patch.object(reference.core, "choose_cpus", side_effect=AssertionError("built or measured")):
            with self.assertRaises(common.BenchError):
                reference.Context(hold=Refused)

    def test_mains_power_is_a_mains_supply_online(self):
        root = pathlib.Path(__file__).resolve().parents[2] / "target/test-bench/mains"
        supplies = root / "sys/class/power_supply"
        for name, kind, online in (("ACAD", "Mains", "1"), ("BAT1", "Battery", "1"), ("USB", "USB", "1")):
            (supplies / name).mkdir(parents=True, exist_ok=True)
            (supplies / name / "type").write_text(f"{kind}\n")
            (supplies / name / "online").write_text(f"{online}\n")
        self.assertIs(core.on_mains(root), True)
        (supplies / "ACAD/online").write_text("0\n")
        self.assertIs(core.on_mains(root), False)  # the USB supply and the battery are not mains
        (supplies / "ACAD/type").write_text("Battery\n")
        self.assertIsNone(core.on_mains(root))  # no Mains supply: a machine without a battery

    def test_no_temperature_stops_a_run_but_it_is_recorded(self):
        """Guards: a hot run at full clock thrown away; the pre-check's limit applied during a run."""
        kills, reason, seen = self.watched(Machine(), temperature=100.0)
        self.assertEqual((kills, reason), ([], None))
        self.assertEqual(seen["temperature"], 100.0)

    def test_the_deadline_kills_the_run(self):
        machine = Machine()
        m, kills = monitor(machine), []
        run_for(m, machine, 1.0)
        m.watch(lambda: kills.append(machine.t), deadline=machine.t + 0.5)
        run_for(m, machine, 1.0)
        self.assertEqual(m.unwatch()[0], "the overall timeout")
        self.assertEqual(len(kills), 1)


class PrecheckTest(unittest.TestCase):
    @unittest.skipUnless(SIBLINGS, "no SMT sibling")
    def test_it_waits_for_the_quiet_window_and_the_margin(self):
        """Guards: a run started right after a load, or hot, or with too short a history."""
        machine = Machine()
        m = monitor(machine)
        self.assertGreaterEqual(m.precheck(None), core.QUIET_S + core.WINDOW_S)  # the history first
        machine.siblings = 1.0
        run_for(m, machine, 3.0)
        machine.siblings = 0.0
        waited = m.precheck(None)
        self.assertGreater(waited, core.QUIET_S - 1.5)
        machine.temperature = core.TEMPERATURE_START + 1
        run_for(m, machine, 1.0)
        m.sleep = lambda dt: (machine.advance(dt), m.sample(),
                              setattr(machine, "temperature", 80.0) if machine.t > 30 else None)
        self.assertGreater(m.precheck(None), 1.0)

    def test_a_run_starts_only_on_mains_power(self):
        machine = Machine()
        machine.mains = False
        m = monitor(machine)
        with self.assertRaises(core.GateExceeded) as e:
            m.precheck(60.0)
        self.assertEqual(str(e.exception), "the overall timeout, not quiet: off mains power")
        m.sleep = lambda dt: (machine.advance(dt), m.sample(),
                              setattr(machine, "mains", True) if machine.t > 70 else None)
        self.assertGreater(m.precheck(None), core.QUIET_S)  # the whole window on mains again

    @unittest.skipUnless(SIBLINGS, "no SMT sibling")
    def test_it_waits_without_a_limit_of_its_own_until_the_deadline(self):
        """Guards: a combination given up while it waits for a quiet machine, before the overall timeout."""
        machine = Machine()
        machine.siblings = 1.0
        m = monitor(machine)
        m.sleep = lambda dt: (machine.advance(dt), m.sample(),
                              setattr(machine, "siblings", 0.0) if machine.t > 600 else None)
        self.assertGreater(m.precheck(None), 600)
        m.sleep, machine.siblings = lambda dt: (machine.advance(dt), m.sample()), 1.0
        run_for(m, machine, 2.0)
        with self.assertRaises(core.GateExceeded) as e:
            m.precheck(machine.t + 1)
        self.assertIn("the overall timeout, not quiet: SMT siblings", str(e.exception))


class RunTest(Work):
    def started(self, machine):
        last = [time.monotonic()]

        def probe(cpus):  # the fake machine in real time
            now = time.monotonic()
            machine.advance(now - last[0])
            last[0] = now
            return machine.probe(cpus)
        m = core.Monitor([CPU], 5000.0, probe=probe)
        m.thread = threading.Thread(target=m.loop, daemon=True)  # not start(): the tests' process stays unpinned
        m.thread.start()
        self.addCleanup(m.close)
        return m

    def run_stub(self, m, window, wrapper=None):
        argv = [sys.executable, "-B", *(["-c", wrapper] if wrapper else []), HERE / "testdata/stub_sim.py", "120",
                window]
        return core.measure(argv, self.dir / "run", benchmark="embench-crc32", cpus=[CPU], iterations=10, monitor=m)

    @unittest.skipUnless(len(os.sched_getaffinity(0)) > 1 + len(SIBLINGS), "no CPU outside the run's core")
    def test_the_run_s_cores_are_the_highest_ranked(self):
        """Guards: a run on cores that boost lower than the best, or on core 0 while others are free."""
        root = self.dir / "root"
        cpus = sorted(os.sched_getaffinity(0))
        cores = sorted({min(core.thread_siblings(c)) for c in cpus})
        if len(cores) < 4:
            self.skipTest("fewer than 4 physical cores")

        def fake(ranking):
            for c in cpus:
                d = root / f"sys/devices/system/cpu/cpu{c}"
                (d / "topology").mkdir(parents=True, exist_ok=True)
                (d / "topology/thread_siblings_list").write_text(
                    pathlib.Path(f"/sys/devices/system/cpu/cpu{c}/topology/thread_siblings_list").read_text())
                (d / "cpufreq").mkdir(exist_ok=True)
                f = d / "cpufreq/amd_pstate_prefcore_ranking"
                if ranking is None:
                    f.unlink(missing_ok=True)
                else:
                    f.write_text(f"{ranking.get(min(core.thread_siblings(c)), 100)}\n")
        fake({cores[0]: 250, cores[1]: 240, cores[2]: 240})
        self.assertEqual(core.choose_cpus(2, root), [cores[1], cores[2]] if cores[0] == 0 else [cores[0], cores[2]])
        fake({cores[1]: 240, cores[2]: 230})
        self.assertEqual(core.choose_cpus(2, root), [cores[1], cores[2]])
        fake(None)  # no ranking: the highest-numbered, as before
        self.assertEqual(core.choose_cpus(2, root), cores[-2:])

    def test_the_monitor_runs_outside_the_runs_cores(self):
        """Guards: the monitor's process on a run's core or its sibling, where it slows the run it measures."""
        r, w = os.pipe()
        pid = os.fork()
        if not pid:  # in a child: start() pins its process
            m = core.Monitor([CPU], probe=Machine().probe)
            m.start()
            os.write(w, json.dumps(sorted(os.sched_getaffinity(0))).encode())
            m.close()
            os._exit(0)
        os.waitpid(pid, 0)
        os.close(w)
        cpus = json.loads(os.read(r, 1000))
        os.close(r)
        self.assertEqual(len(cpus), 1)
        self.assertNotIn(cpus[0], {CPU, *SIBLINGS})

    @unittest.skipUnless(SIBLINGS, "no SMT sibling")
    def test_a_gate_exceeded_kills_the_run_by_its_pid(self):
        """Guards: a run on a busy machine measured to its end and recorded."""
        machine = Machine()
        machine.siblings = 1.0
        start = time.monotonic()
        with self.assertRaises(core.GateExceeded) as e:
            self.run_stub(self.started(machine), 20)
        self.assertLess(time.monotonic() - start, 5)
        self.assertIn("embench-crc32: SMT siblings", str(e.exception))

    def test_a_gate_kills_no_reaped_process(self):
        """Guards: a gate's SIGKILL of a pid reaped by the run's poll, which may be another process's by then."""
        done = subprocess.Popen(["true"], start_new_session=True, stdin=subprocess.DEVNULL)
        done.wait()
        live = subprocess.Popen(["sleep", "30"], start_new_session=True, stdin=subprocess.DEVNULL)
        try:
            with mock.patch.object(core.os, "killpg") as killpg:
                core.kill_groups([done, live])
            self.assertEqual([c.args[0] for c in killpg.call_args_list], [live.pid])
        finally:
            core.kill_groups([live])
            live.wait()

    def test_the_watch_ends_before_the_peak_memory_is_read(self):
        """Guards: a gate's kill at the window's end reported as a gone process (not a gate: not tried again)."""
        m = self.started(Machine())
        order = []
        real = core.peak_memory

        def peak(pid, benchmark):
            order.append(("peak", m.kill is None))
            return real(pid, benchmark)
        with mock.patch.object(core, "peak_memory", peak):
            self.run_stub(m, 0.1)
        self.assertEqual(order, [("peak", True)])  # unwatched: no gate kills it any more

    @unittest.skipUnless(SIBLINGS, "no SMT sibling")
    def test_a_gate_at_the_window_s_end_is_a_gate(self):
        machine = Machine()
        m = self.started(machine)
        with mock.patch.object(core, "peak_memory", side_effect=AssertionError("read after a gate")):
            machine.siblings = 1.0
            with self.assertRaises(core.GateExceeded):
                self.run_stub(m, 0.0)

    def test_the_go_of_the_stop_1_waits_the_pause_outside_the_window(self):
        """Guards: no idle before the window (a host predictor state carried in), or the idle timed in the window."""
        start = time.monotonic()
        with mock.patch.object(core, "PAUSE_S", 0.5):
            r = self.run_stub(self.started(Machine()), 0.1)
        self.assertLess(r["window_s"], 0.3)
        self.assertGreater(time.monotonic() - start, 0.3 + 0.5 + 0.1 + 0.3)  # the stub's sleeps, the pause
        self.assertEqual(core.PAUSE_S, 0.05)

    def test_a_run_records_what_the_gates_saw_and_runs_without_address_randomization(self):
        """Guards: a run with randomized addresses, whose layout moves its time, and a run without the gates' record."""
        wrapper = ("import runpy, sys\n"
                   "print('personality', open('/proc/self/personality').read().strip(), flush=True)\n"
                   "sys.argv = sys.argv[1:]\n"
                   "runpy.run_path(sys.argv[0], run_name='__main__')\n")
        r = self.run_stub(self.started(Machine()), 0.3, wrapper)
        flags = int(r["stdout"].split("personality ")[1].split()[0], 16)
        self.assertTrue(flags & 0x0040000, "ADDR_NO_RANDOMIZE")
        self.assertEqual(set(r["gates"]), {"other_threads_percent", "siblings_percent", "temperature", "clock_mhz"})


class Fake:
    """A context of reference.main: every simulator and benchmark; run_one fails the attempts FAILS {entry: count}
    (forever: a large count) and gives the times TIMES {entry: [seconds]}."""

    def __init__(self, fails=None, times=None, clock=None):
        self.fails, self.times, self.clock, self.runs = fails or {}, times or {}, clock, []
        self.keys = {(s, b): {"machine": MACHINE} for b in reference.BENCHMARKS for s in SIMS}

    def run_one(self, s, b):
        self.runs.append((s, b))
        if self.clock:
            self.clock.t += 60
        if self.fails.get((s, b), 0):
            self.fails[s, b] -= 1
            raise core.GateExceeded(f"{b}: SMT siblings 25 % over 1 s (limit 10 %)")
        t = self.times.get((s, b), [2.0 if s == "sim" else 4.0])
        return {**run_of(t[min(len(t) - 1, self.runs.count((s, b)) - 1)]), "gates": {"other_threads_percent": 2.0}}

    def numbers(self):
        return {"benchmarks": {b: {"generated": 1000, "rust": 234} for b in reference.BENCHMARKS}}


class AttemptTest(Work):
    def command(self, fake, *argv, clock=time.monotonic):
        out = io.StringIO()
        with redirect_stdout(out), mock.patch.object(core, "ROOT", self.dir):
            try:
                reference.main(list(argv), lambda: fake, self.dir / "reference.json", clock)
            except common.BenchError as e:
                return out.getvalue(), str(e)
        return out.getvalue(), None

    def stored(self):
        path = self.dir / "reference.json"
        return {(e["simulator"], e["benchmark"]): e for e in json.loads(path.read_text())} if path.exists() else {}

    def test_the_first_accepted_attempt_is_recorded(self):
        """Guards: a failed attempt recorded, or an attempt after the accepted one."""
        fake = Fake({("qemu", "embench-crc32"): 2})
        out, error = self.command(fake, "--benchmark", "embench-crc32")
        self.assertIsNone(error)
        self.assertEqual(fake.runs.count(("qemu", "embench-crc32")), 3)
        self.assertEqual(fake.runs.count(("renode", "embench-crc32")), 1)
        run = self.stored()["qemu", "embench-crc32"]["runs"]
        self.assertEqual([(r["attempt"], r["gates"]) for r in run], [(3, {"other_threads_percent": 2.0})])
        self.assertIn("embench-crc32 qemu: attempt 2 failed: embench-crc32: SMT siblings", out)

    def test_a_combination_is_tried_until_the_timeout_and_the_rest_are_named(self):
        """Guards: a combination given up before the timeout, one recorded from a failed run, the accepted ones lost,
        or a combination not accepted left unnamed, or a silent exit 0."""
        clock = types.SimpleNamespace(t=0.0)
        fake = Fake({("renode", "embench-crc32"): 10 ** 6}, clock=clock)
        out, error = self.command(fake, "--benchmark", "embench-crc32,embench-edn", "--timeout", "10",
                                  clock=lambda: clock.t)
        self.assertEqual(fake.runs.count(("renode", "embench-crc32")), 7)  # from 180 s to 600 s, 60 s each
        self.assertEqual(len(fake.runs), 10)
        self.assertEqual(error, "7 of 10 combinations not accepted, nothing recorded for them")
        self.assertIn("not accepted: embench-crc32 renode: embench-crc32: SMT siblings 25 % over 1 s (limit 10 %) "
                      "(7 attempts)", out)
        self.assertIn("not accepted: embench-edn sim: the overall timeout, not started (0 attempts)", out)
        self.assertEqual(set(self.stored()), {(s, "embench-crc32") for s in ("sim", "qemu", "qemu-icount")})

    def test_only_a_gate_is_tried_again(self):
        """Guards: a broken simulator retried until the timeout, or a gate's refusal given up at once."""
        class Broken(Fake):
            def run_one(self, s, b):
                if (s, b) == ("qemu", "embench-crc32"):
                    self.runs.append((s, b))
                    raise core.RunFailed(f"{b}: stops 12f, not 120")
                if (s, b) == ("sim", "embench-crc32") and not self.runs.count((s, b)):
                    self.runs.append((s, b))
                    raise core.RunFailed(f"{b}: no 'GDB server' within 120 s")
                return super().run_one(s, b)
        fake = Broken({("renode", "embench-crc32"): 2})
        out, error = self.command(fake, "--benchmark", "embench-crc32")
        self.assertEqual(error, "2 of 5 combinations not accepted, nothing recorded for them")
        self.assertEqual([fake.runs.count((s, "embench-crc32")) for s in ("sim", "qemu", "renode")], [1, 1, 3])
        self.assertIn("not accepted: embench-crc32 qemu: embench-crc32: stops 12f, not 120 (1 attempts)", out)
        self.assertIn("not accepted: embench-crc32 sim: embench-crc32: no 'GDB server' within 120 s (1 attempts)", out)
        self.assertIn(("renode", "embench-crc32"), self.stored())

    def test_each_accepted_entry_is_written_at_once(self):
        """Guards: accepted runs held back to the end, so that a stopped command loses them."""
        class Stopped(Fake):
            def run_one(self, s, b):
                if (s, b) == ("qemu", "embench-crc32"):
                    raise common.BenchError("stopped by signal 15")
                return super().run_one(s, b)
        out, error = self.command(Stopped(), "--benchmark", "embench-crc32")
        self.assertEqual(error, "stopped by signal 15")
        self.assertEqual(set(self.stored()), {("sim", "embench-crc32")})
        self.assertEqual(self.stored()["sim", "embench-crc32"]["instructions"], 1234)

    def test_the_overall_timeout_keeps_the_accepted_and_fails_the_rest(self):
        clock = types.SimpleNamespace(t=0.0)
        fake = Fake(clock=clock)
        out, error = self.command(fake, "--benchmark", "embench-crc32,embench-edn", "--timeout", "3",
                                  clock=lambda: clock.t)
        self.assertEqual(len(fake.runs), 3)  # 60 s each
        self.assertEqual(set(self.stored()), set(fake.runs))
        self.assertEqual(error, "7 of 10 combinations not accepted, nothing recorded for them")
        self.assertIn("not accepted: embench-edn unicorn: the overall timeout, not started (0 attempts)", out)

    def test_check_flags_a_second_run_that_differs(self):
        """Guards: --check that compares nothing, or flags a difference within its limit."""
        limit = reference.CHECK_LIMIT
        fake = Fake(times={("sim", "embench-crc32"): [2.0, 2.0 * (1 + limit + 0.01)],
                           ("qemu", "embench-crc32"): [4.0, 4.0 * (1 + limit - 0.01)]})
        out, error = self.command(fake, "--benchmark", "embench-crc32", "--check")
        self.assertIsNone(error)
        self.assertEqual(len(fake.runs), 2 * len(SIMS))
        self.assertIn(f"check: {len(SIMS) - 1} of {len(SIMS)} within {limit:.0%}", out)
        self.assertIn(f"embench-crc32 sim: {limit + 0.01:+.1%}", out)
        self.assertNotIn("embench-crc32 qemu:", out.split("check:")[1])
        self.assertEqual(self.stored()["sim", "embench-crc32"]["runs"][0]["window_s"], 2.0)  # the check isn't recorded

    def test_against_compares_our_entries_and_runs_nothing(self):
        """Guards: --against that measures, or compares the wrong way round."""
        ours = {("sim", "embench-crc32"): {"simulator": "sim", "benchmark": "embench-crc32", "date": "2026-12-07T03",
                                            "runs": [{"window_s": 1.1}]}}
        other = {**ours[("sim", "embench-crc32")], "date": "2026-12-03T13",
                 "runs": [{"window_s": t} for t in (1.0, 0.5, 1.2, 0.5, 1.3, 0.5)]}  # the ratio's: runs 1, 3, 5
        (self.dir / "reference.json").write_text(json.dumps(list(ours.values())))
        (self.dir / "main.json").write_text(json.dumps([other]))

        def no_context():
            raise AssertionError("a context: something runs")
        out = io.StringIO()
        with redirect_stdout(out):
            reference.main(["--against", str(self.dir / "main.json"), "--benchmark", "embench-crc32,embench-edn"],
                           no_context, self.dir / "reference.json")
        lines = out.getvalue().splitlines()
        self.assertEqual(lines[2].split()[:4], ["embench-crc32", "1.100", "1.000", "+10.0%"])
        self.assertIn("not in both", lines[3])
        self.assertIn("median +10.0%", lines[4])

    def test_against_matches_an_embench_kernel_s_name_from_before_its_prefix(self):
        """Guards: --against main comparing only coremark, since main's file names the kernels without "embench-"."""
        def entry(b, t):
            return {"simulator": "sim", "benchmark": b, "date": "2026-12-03T13", "runs": [{"window_s": t}]}
        ours = {("sim", b): entry(b, 1.1) for b in ("coremark", "embench-aha-mont64", "embench-matmult-int")}
        theirs = {("sim", b): entry(b, 1.0) for b in ("coremark", "aha-mont64", "matmult-int")}
        lines = reference.compare(ours, theirs, [b for _, b in ours]).splitlines()
        self.assertEqual([line.split()[3] for line in lines[2:5]], ["+10.0%"] * 3)
        self.assertEqual(reference.current_name("membench-arrays"), "membench-arrays")
        self.assertEqual(reference.current_name("crc32"), "embench-crc32")
        self.assertEqual(reference.current_name("gem5"), "gem5")

    def runner_context(self, seen):
        """A context of another runner's build: sim alone on the cpu-only benchmarks, no instruction count."""
        def context(runner=None):
            seen.append(runner)
            fake = Fake()
            fake.keys = {("sim", b): {"machine": MACHINE, "elf": f"elf-{b}"} for b in reference.CPU_ONLY}
            fake.numbers = lambda: None
            return fake
        return context

    def test_sim_runner_measures_another_build_into_its_own_file(self):
        """Guards: another tree's runner written into the reference file, its entries with our instruction counts, or
        measured on other ELFs than our entries'."""
        ref, out = self.dir / "reference.json", self.dir / "main-sim.json"
        held = [{"simulator": "sim", "benchmark": b, "date": "2026-12-07T03", "key": {"elf": f"elf-{b}"},
                 "runs": [{"window_s": 1.0}]} for b in reference.CPU_ONLY]
        ref.write_text(json.dumps(held))
        before, seen = ref.read_text(), []
        argv = ["--sim-runner", "main/bench", "--out", str(out), "--benchmark", "coremark,embench-crc32"]
        with redirect_stdout(io.StringIO()), mock.patch.object(core, "ROOT", self.dir):
            reference.main(argv, self.runner_context(seen), ref)
        self.assertEqual(seen, ["main/bench"])
        self.assertEqual(ref.read_text(), before)
        stored = {(e["simulator"], e["benchmark"]): e for e in json.loads(out.read_text())}
        self.assertEqual(set(stored), {("sim", "coremark"), ("sim", "embench-crc32")})
        self.assertNotIn("instructions", stored["sim", "coremark"])
        crc32 = next(e for e in held if e["benchmark"] == "embench-crc32")
        crc32["key"]["elf"] = "another"
        ref.write_text(json.dumps(held))
        with self.assertRaises(common.BenchError) as e, redirect_stdout(io.StringIO()):
            reference.main(argv + ["--force"], self.runner_context([]), ref)
        self.assertIn("embench-crc32: its ELF is not that of sim's entry", str(e.exception))

    def test_sim_runner_needs_out_and_sim_alone_and_a_cpu_only_benchmark(self):
        for argv in (["--sim-runner", "x"], ["--sim-runner", "x", "--out", "o", "--simulator", "qemu"]):
            with self.subTest(argv), self.assertRaises(common.BenchError):
                reference.main(argv, self.runner_context([]), self.dir / "reference.json")
        with self.assertRaises(common.BenchError):
            reference.main(["--sim-runner", "x", "--out", "o", "--benchmark", "membench-arrays"],
                           self.runner_context([]), self.dir / "reference.json")

    def test_a_runner_adapter_keys_and_starts_that_runner(self):
        runner = self.dir / "bench"
        runner.write_bytes(pathlib.Path("/usr/bin/true").read_bytes())
        a = reference.runner_adapter(runner)
        self.assertEqual(a.command("x.elf", self.dir, 1), ([runner.resolve(), "x.elf"], None, None))
        before = a.key_parts()
        with open(runner, "ab") as f:
            f.write(b"another build")
        self.assertNotEqual(a.key_parts(), before)
        with self.assertRaises(common.BenchError):
            reference.runner_adapter(self.dir / "none")

    def test_against_a_revision_reads_its_committed_file(self):
        with mock.patch.object(common, "finished", return_value=types.SimpleNamespace(returncode=0, stdout="[]")) as f:
            self.assertEqual(reference.against("main"), {})
        self.assertEqual(f.call_args[0][0], ["git", "show", "main:bench/reference/reference.json"])
        with mock.patch.object(common, "finished", return_value=types.SimpleNamespace(returncode=128, stdout="")), \
                self.assertRaises(common.BenchError):
            reference.against("no-such-ref")


class FakeBus:
    """power-profiles-daemon on a fake system bus: NAMES answer; HoldProfile switches the profile after SWITCH_AFTER
    reads, ReleaseProfile restores it."""

    def __init__(self, names, state, switch_after=2):
        self.names, self.state, self.switch_after, self.calls, self.closed = names, state, switch_after, [], False

    def call(self, name, path, interface, method, signature, args):
        self.calls.append((name, method, args))
        if name not in self.names:
            raise reference.BusError(f"{name}.{method}: The name is not activatable")
        if method == "Get":
            return (("s", self.state["profile"]),)
        if method == "HoldProfile":
            self.state["pending"], self.state["before"] = self.switch_after, self.state["profile"]
            return (7,)
        self.state["profile"], self.state["pending"] = self.state["before"], None
        return ()

    def close(self):
        self.closed = True

    def profile(self):
        if self.state.get("pending") is not None:
            self.state["pending"] -= 1
            if self.state["pending"] <= 0:
                self.state["profile"], self.state["pending"] = "performance", None
        return self.state["profile"]


class ProfileHoldTest(unittest.TestCase):
    def hold(self, names, profile="balanced", switch_after=2):
        state = {"profile": profile}
        bus = FakeBus(names, state, switch_after)

        def check():
            if bus.profile() not in (None, "performance"):
                raise common.BenchError(f"the platform profile is {bus.profile()!r}, not 'performance'")
        return reference.ProfileHold(bus=lambda: bus, profile=bus.profile, check=check, sleep=lambda s: None), bus

    def test_each_attempt_holds_performance_and_releases_it(self):
        """Guards: a run under balanced, a wait at the held profile, or the profile left at performance after a run."""
        hold, bus = self.hold({"org.freedesktop.UPower.PowerProfiles"})
        hold.open()
        self.assertEqual(bus.profile(), "balanced")  # open finds the daemon and holds nothing
        self.assertEqual([m for _, m, _ in bus.calls], ["Get"])
        with hold.attempt():
            self.assertEqual(bus.profile(), "performance")
        self.assertEqual(bus.calls[1], ("org.freedesktop.UPower.PowerProfiles", "HoldProfile",
                                        ("performance", "bench-reference measures wall time", "sim-bench-reference")))
        self.assertEqual(bus.calls[-1], ("org.freedesktop.UPower.PowerProfiles", "ReleaseProfile", (7,)))
        self.assertEqual(bus.profile(), "balanced")
        with self.assertRaises(core.GateExceeded), hold.attempt():
            raise core.GateExceeded("a run refused")
        self.assertEqual((bus.calls[-1][1], bus.profile()), ("ReleaseProfile", "balanced"))  # released whatever the end
        hold.close()
        self.assertTrue(bus.closed)

    def test_the_old_daemon_name_is_the_fallback(self):
        hold, bus = self.hold({"net.hadess.PowerProfiles"})
        with hold.open().attempt():
            pass
        self.assertEqual([(n, m) for n, m, _ in bus.calls],
                         [("org.freedesktop.UPower.PowerProfiles", "Get"), ("net.hadess.PowerProfiles", "Get"),
                          ("net.hadess.PowerProfiles", "HoldProfile"), ("net.hadess.PowerProfiles", "ReleaseProfile")])

    def test_without_the_daemon_the_check_alone_decides_at_once(self):
        """Guards: a command measured under balanced when nothing could switch it."""
        hold, bus = self.hold(set())
        with self.assertRaises(common.BenchError) as e:
            hold.open()
        self.assertIn("no power-profiles-daemon on the system bus can hold it", str(e.exception))
        self.assertTrue(bus.closed)
        hold, bus = self.hold(set(), profile="performance")
        with hold.open().attempt():  # already performance: passes, and an attempt holds nothing
            pass
        self.assertEqual([m for _, m, _ in bus.calls], ["Get", "Get"])
        self.hold(set(), profile=None)[0].open()  # no profile file: passes

        def no_bus():
            raise OSError("no system bus")
        reference.ProfileHold(bus=no_bus, profile=lambda: None, check=lambda: None).open().close()

    def test_a_hold_that_does_not_switch_is_a_gate_and_is_released(self):
        hold, bus = self.hold({"org.freedesktop.UPower.PowerProfiles"}, switch_after=10 ** 6)
        with self.assertRaises(core.GateExceeded) as e, hold.open().attempt():
            pass
        self.assertIn("after power-profiles-daemon's hold", str(e.exception))
        self.assertEqual(bus.calls[-1][1], "ReleaseProfile")

    def test_the_context_closes_the_hold_when_it_fails(self):
        closed = []

        class Hold:
            daemon = None

            def open(self):
                return self

            def close(self):
                closed.append(1)
        with mock.patch.object(reference.core, "choose_cpus", side_effect=common.BenchError("no cores")), \
                self.assertRaises(common.BenchError):
            reference.Context(runner=None, hold=Hold)
        self.assertEqual(closed, [1])


class ProfileGateTest(unittest.TestCase):
    def test_the_pre_check_needs_the_profile_only_without_the_daemon(self):
        """Guards: a wait at the held profile (the chip runs hotter), or no check where nothing holds it."""
        machine = Machine()
        machine.profile = "balanced"
        m = monitor(machine)
        m.profile_quiet = False
        self.assertGreaterEqual(m.precheck(None), core.QUIET_S)  # its history only
        m.profile_quiet = True
        with self.assertRaises(core.GateExceeded) as e:
            m.precheck(machine.t + 10)
        self.assertIn("the platform profile is 'balanced'", str(e.exception))

    def test_the_run_s_profile_gate_reads_its_own_samples(self):
        """Guards: a run killed for the profile before its hold (in its first window), or a run whose profile changes
        passing."""
        machine = Machine()
        machine.profile = "balanced"
        m, kills = monitor(machine), []
        m.profile_quiet = False
        run_for(m, machine, 7.0)
        machine.profile = "performance"  # the hold
        m.watch(lambda: kills.append(machine.t))
        run_for(m, machine, 0.5)
        self.assertEqual((kills, m.reason), ([], None))
        machine.profile = "balanced"
        run_for(m, machine, 0.3)
        self.assertIn("the platform profile is 'balanced'", m.unwatch()[0])


class RunAdapterTest(Work):
    def test_the_hold_is_taken_after_the_pre_check_and_released_after_the_run(self):
        order = []

        class Monitor:
            def precheck(self, stop_at):
                order.append("pre-check")
                return 0.0

        @contextlib.contextmanager
        def hold():
            order.append("hold")
            try:
                yield
            finally:
                order.append("release")
        adapter = types.SimpleNamespace(NAME="stub", command=lambda elf, run_dir, index: (["true"], None, None))
        with mock.patch.object(core, "measure", side_effect=lambda *a, **k: order.append("run") or {"window_s": 1.0}):
            core.run_adapter(adapter, "embench-crc32", self.dir, 1, cpus=[CPU], elf_dir=self.dir, monitor=Monitor(),
                             hold=hold)
        self.assertEqual(order, ["pre-check", "hold", "run", "release"])
        order.clear()
        with mock.patch.object(core, "measure", side_effect=core.GateExceeded("refused")), \
                self.assertRaises(core.GateExceeded):
            core.run_adapter(adapter, "embench-crc32", self.dir, 1, cpus=[CPU], elf_dir=self.dir, monitor=Monitor(),
                             hold=hold)
        self.assertEqual(order, ["pre-check", "hold", "release"])  # a refused run releases it too


if __name__ == "__main__":
    unittest.main()
