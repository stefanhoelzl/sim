"""The gates of `./x bench-reference` (core.Monitor, reference.py's attempts, --check, --against, --sim-runner) on fake
probes, the stub simulator, and fake runs: each test guards a busy, throttled, or wrong run recorded silently
(tooling-guidelines.md)."""
import io, json, os, pathlib, subprocess, sys, time, types, unittest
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
    of the monitor's own process; a temperature; a clock; mains power; a platform profile."""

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


def monitor(machine):
    m = core.Monitor([CPU], probe=machine.probe, clock=lambda: machine.t)
    m.sleep = lambda dt: (machine.advance(dt), m.sample())
    return m


def run_for(m, machine, seconds):
    for _ in range(round(seconds / core.SAMPLE_S)):
        machine.advance(core.SAMPLE_S)
        m.sample()


class GateTest(unittest.TestCase):
    def watched(self, machine, before=7.0, during=2.0, **change):
        """(the reason it stopped, the record) of a run of DURING seconds, its window from the go, watched after BEFORE
        quiet seconds, the machine changed by CHANGE at the watch's start."""
        m = monitor(machine)
        run_for(m, machine, before)
        m.watch()
        m.timed()
        for k, v in change.items():
            setattr(machine, k, v)
        run_for(m, machine, during)
        return m.unwatch()

    @unittest.skipUnless(OTHERS, "no other thread")
    def test_a_load_on_the_other_threads_over_the_limit_refuses_the_run_after_its_end(self):
        """Guards: a run beside busy other threads recorded."""
        reason, record = self.watched(Machine(), others=(core.OTHERS_LIMIT / 100 + 0.05) * len(OTHERS))
        self.assertIsNone(reason)  # no gate stops a run
        self.assertEqual(list(core.check(record)), ["others"])

    def test_the_check_refuses_a_value_over_each_limit_and_accepts_one_at_it(self):
        """Guards: a run over a limit accepted, or a gate it exceeded missing from its verdict."""
        at = {"siblings_mean_percent": core.SIBLINGS_LIMIT, "other_threads_percent": core.OTHERS_LIMIT,
              "mains": True, "profiles": [core.PROFILE], "clock_mhz": 1000.0, "clock_mhz_mean": 1000.0}
        self.assertEqual(core.check(at), {})  # no clock gate: a low clock is only recorded
        over = {"mains": False, "profiles": [core.PROFILE, "balanced"],
                "siblings_mean_percent": core.SIBLINGS_LIMIT + 0.1, "other_threads_percent": core.OTHERS_LIMIT + 0.1}
        for gate, (k, v) in zip(("mains", "profile", "siblings", "others"), over.items()):
            self.assertEqual(list(core.check({**at, k: v})), [gate])
        self.assertEqual(list(core.check({**at, **over})), ["mains", "profile", "siblings", "others"])

    def test_going_off_mains_power_refuses_the_run(self):
        """Guards: a run measured on battery, at another EPP and clock policy."""
        self.assertEqual(core.check(self.watched(Machine(), mains=False)[1]), {"mains": "off mains power"})

    def test_a_change_of_the_platform_profile_refuses_the_run(self):
        """Guards: a run measured after the profile, and so the EPP and the clock policy, changed under it."""
        self.assertEqual(core.check(self.watched(Machine(), profile="balanced")[1]),
                         {"profile": "the platform profile is 'balanced', not 'performance'"})
        self.assertEqual(core.check(self.watched(Machine(), profile=None)[1]), {})  # no profile file: nothing to check


class HostTest(Work):
    def test_mains_power_is_a_mains_supply_online(self):
        supplies = self.dir / "sys/class/power_supply"
        for name, kind, online in (("ACAD", "Mains", "1"), ("BAT1", "Battery", "1"), ("USB", "USB", "1")):
            (supplies / name).mkdir(parents=True, exist_ok=True)
            (supplies / name / "type").write_text(f"{kind}\n")
            (supplies / name / "online").write_text(f"{online}\n")
        self.assertIs(core.on_mains(self.dir), True)
        (supplies / "ACAD/online").write_text("0\n")
        self.assertIs(core.on_mains(self.dir), False)  # the USB supply and the battery are not mains
        (supplies / "ACAD/type").write_text("Battery\n")
        self.assertIsNone(core.on_mains(self.dir))  # no Mains supply: a machine without a battery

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

    def test_a_simulator_runs_on_one_core_per_busy_thread(self):
        """Guards: Renode on one core, or on one core's two SMT threads (41 to 58 % slower, 2026-12-11), a simulator
        with one busy thread on two cores, or the gates watching other CPUs than the run's, recorded silently."""
        if len({min(core.thread_siblings(c)) for c in os.sched_getaffinity(0)}) < 2:
            self.skipTest("fewer than 2 physical cores")
        cpus, pinned, used = {n: core.choose_cpus(n) for n in (1, 2)}, [], []

        class Monitor:
            def use(self, run_cpus):
                used.append(run_cpus)

            def precheck(self, deadline):
                return 0.0

        def measure(argv, run_dir, *, cpus, **kw):
            pinned.append(cpus)
            return {}
        with mock.patch.object(core, "measure", measure):
            for a in reference.SIMULATORS.values():
                with mock.patch.object(a, "command", return_value=([], None, None)):
                    core.run_adapter(a, "coremark", self.dir, 1, cpus=cpus, elf_dir=self.dir, monitor=Monitor())
        expected = [cpus[2 if s == "renode" else 1] for s in reference.SIMULATORS]
        self.assertEqual((pinned, used), (expected, expected))
        self.assertEqual(len({min(core.thread_siblings(c)) for c in cpus[2]}), 2)  # two cores, one thread each

    @unittest.skipUnless(SIBLINGS, "no SMT sibling")
    def test_the_sibling_gate_sees_the_siblings_mean_over_the_window(self):
        """Guards: a run beside busy SMT siblings accepted, its record without their share over the window."""
        clock, busy = iter(range(1, 100)), (core.SIBLINGS_LIMIT + 1) / 100 * os.sysconf("SC_CLK_TCK")  # ticks in 1 s
        before = core.cpu_ticks()
        after = {c: t + busy / len(SIBLINGS) * (c in SIBLINGS) for c, t in before.items()}

        class Watch:
            reason = None

            def watch(self, deadline):
                pass

            def timed(self):
                pass

            def sample(self):
                pass

            def unwatch(self):
                return None, {}
        with mock.patch.object(core.time, "perf_counter", lambda: float(next(clock))), \
                mock.patch.object(core, "cpu_ticks", side_effect=[before, after]):  # at the stops '1' and '2'
            r = core.measure([sys.executable, "-B", HERE / "testdata/stub_sim.py", "120", 0], self.dir / "run",
                             benchmark="embench-crc32", cpus=[CPU], iterations=10, monitor=Watch())
        self.assertEqual(r["window_s"], 1.0)
        self.assertEqual(r["gates"]["siblings_mean_percent"], core.SIBLINGS_LIMIT + 1)
        self.assertEqual(list(core.check(r["gates"])), ["siblings"])


    @unittest.skipUnless(len(os.sched_getaffinity(0)) > 1 + len(SIBLINGS), "no CPU outside the run's core")
    def test_the_monitor_runs_outside_the_runs_cores(self):
        """Guards: the monitor's process on a run's core or its sibling, where it slows the run it measures."""
        code = ("import json, os, sys; sys.path.insert(0, sys.argv[1]); import core\n"
                "m = core.Monitor([int(sys.argv[2])]); m.start()\n"
                "print(json.dumps(sorted(os.sched_getaffinity(0)))); m.close()\n")
        r = subprocess.run([sys.executable, "-B", "-c", code, str(HERE), str(CPU)], capture_output=True, text=True,
                           timeout=60, stdin=subprocess.DEVNULL)  # a process of its own: start() pins it
        cpus = json.loads(r.stdout)
        self.assertEqual(len(cpus), 1)
        self.assertNotIn(cpus[0], {CPU, *SIBLINGS})

    def test_the_window_and_the_recorded_clock_start_at_the_go_of_the_stop_1(self):
        """Guards: a window timed from before the stop '1' (the start in it), or a recorded clock counting the idle
        start."""
        events, counter = [], iter(range(1, 100))

        class Watch:
            reason = None

            def watch(self, deadline):
                events.append(("watch", None))

            def timed(self):
                events.append(("timed", None))

            def sample(self):
                pass

            def unwatch(self):
                return None, {}

        def perf_counter():
            events.append(("clock", n := next(counter)))
            return float(n)
        with mock.patch.object(core.time, "perf_counter", perf_counter):
            r = core.measure([sys.executable, "-B", HERE / "testdata/stub_sim.py", "120", 0], self.dir / "run",
                             benchmark="embench-crc32", cpus=[CPU], iterations=10, monitor=Watch())
        self.assertEqual([e for e, _ in events[:5]], ["watch", "clock", "timed", "clock", "clock"])  # '1', the go, '2'
        self.assertEqual(r["window_s"], 1.0)  # from the clock at the go (2) to the stop '2' (3)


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
        fake = Fake({("qemu-icount", "embench-crc32"): 2})
        out, error = self.command(fake, "--benchmark", "embench-crc32")
        self.assertIsNone(error)
        self.assertEqual(fake.runs.count(("qemu-icount", "embench-crc32")), 3)
        self.assertEqual(fake.runs.count(("renode", "embench-crc32")), 1)
        run = self.stored()["qemu-icount", "embench-crc32"]["runs"]
        self.assertEqual([(r["attempt"], r["gates"]) for r in run], [(3, {"other_threads_percent": 2.0})])
        self.assertRegex(out, r"(?m)^# embench-crc32 qemu-icount: .*, attempt 2: embench-crc32: SMT siblings")
        self.assertRegex(out, r"(?m)^embench-crc32 qemu-icount: .*, attempt 3$")

    def test_a_run_over_a_gate_is_refused_after_its_end_and_logged_with_its_time(self):
        """Guards: a run over a gate recorded, or a refused run's time missing from the attempts log."""
        fake, busy = Fake(), ("qemu-icount", "embench-crc32")
        run_one = fake.run_one

        def first_busy(s, b):  # its first run ran to its end over the sibling and other threads' gates
            r = run_one(s, b)
            if (s, b) == busy and fake.runs.count(busy) == 1:
                r["gates"] = {"siblings_mean_percent": core.SIBLINGS_LIMIT + 5,
                              "other_threads_percent": core.OTHERS_LIMIT + 5}
            return r
        fake.run_one = first_busy
        out, error = self.command(fake, "--benchmark", "embench-crc32")
        self.assertIsNone(error)
        self.assertEqual(self.stored()[busy]["runs"][0]["attempt"], 2)
        lines = [json.loads(line) for line in (self.dir / reference.ATTEMPTS).read_text().splitlines()]
        self.assertEqual(len(lines), len(SIMS) + 1)  # every attempt
        self.assertEqual([(e["attempt"], e["accepted"], e["exceeded"], e["window_s"]) for e in lines
                          if (e["simulator"], e["benchmark"]) == busy], [(1, False, ["siblings", "others"], 4.0),
                                                                         (2, True, [], 4.0)])

    def test_a_combination_is_tried_until_the_timeout_and_the_rest_are_named(self):
        """Guards: a combination given up before the timeout, one recorded from a failed run, the accepted ones lost,
        or a combination not accepted left unnamed, or a silent exit 0."""
        clock = types.SimpleNamespace(t=0.0)
        fake = Fake({("renode", "embench-crc32"): 10 ** 6}, clock=clock)
        out, error = self.command(fake, "--benchmark", "embench-crc32,embench-edn", "--timeout", "10",
                                  clock=lambda: clock.t)
        self.assertEqual(fake.runs.count(("renode", "embench-crc32")), 8)  # from 120 s to 600 s, 60 s each
        self.assertEqual(len(fake.runs), 10)
        self.assertEqual(error, "4 of 6 combinations not accepted, nothing recorded for them")
        self.assertIn("not accepted: embench-crc32 renode: embench-crc32: SMT siblings 25 % over 1 s (limit 10 %) "
                      "(8 attempts)", out)
        self.assertIn("not accepted: embench-edn sim: the overall timeout, not started (0 attempts)", out)
        self.assertEqual(set(self.stored()), {(s, "embench-crc32") for s in ("sim", "qemu-icount")})


    def test_check_flags_a_second_run_that_differs(self):
        """Guards: --check that compares nothing, or flags a difference within its limit."""
        limit = reference.CHECK_LIMIT
        fake = Fake(times={("sim", "embench-crc32"): [2.0, 2.0 * (1 + limit + 0.01)],
                           ("qemu-icount", "embench-crc32"): [4.0, 4.0 * (1 + limit - 0.01)]})
        out, error = self.command(fake, "--benchmark", "embench-crc32", "--check")
        self.assertIsNone(error)
        self.assertEqual(len(fake.runs), 2 * len(SIMS))
        self.assertIn(f"check: {len(SIMS) - 1} of {len(SIMS)} within {limit:.0%}", out)
        self.assertIn(f"embench-crc32 sim: {limit + 0.01:+.1%}", out)
        self.assertNotIn("embench-crc32 qemu-icount:", out.split("check:")[1])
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


    def runner_context(self, seen):
        """A context of another runner's build: sim alone on every benchmark, no instruction count."""
        def context(runner=None):
            seen.append(runner)
            fake = Fake()
            fake.keys = {("sim", b): {"machine": MACHINE, "elf": f"elf-{b}"} for b in common.BENCHMARKS}
            fake.numbers = lambda: None
            return fake
        return context

    def test_sim_runner_measures_another_build_into_its_own_file(self):
        """Guards: another tree's runner written into the reference file, its entries with our instruction counts, or
        measured on other ELFs than our entries'."""
        ref, out = self.dir / "reference.json", self.dir / "main-sim.json"
        held = [{"simulator": "sim", "benchmark": b, "date": "2026-12-07T03", "key": {"elf": f"elf-{b}"},
                 "runs": [{"window_s": 1.0}]} for b in common.BENCHMARKS]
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



if __name__ == "__main__":
    unittest.main()
