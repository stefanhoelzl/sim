"""The checks of the competitor benchmark (core.py, bench-measurement.md), against the fake simulator and perf
(testdata/), fake /proc and /sys files, and fake runs: each test guards a check that never fails, a refused or
partial measurement stored, or a machine key that misses a part (tooling-guidelines.md)."""
import os, shutil, unittest
from unittest import mock

from test_bench import Work  # noqa: E402  (test_bench puts tools/bench on the path)
import core  # noqa: E402
import reference  # noqa: E402

HZ = os.sysconf("SC_CLK_TCK")


def cpu_with_sibling():
    allowed = sorted(os.sched_getaffinity(0))
    return next((c for c in allowed if core.thread_siblings(c) != {c}), allowed[0])


class CheckTest(Work):
    def quiet_run(self, busy):
        """The fake run (0.25 s, 250 ms task-clock) with BUSY {"other", "siblings", "own"} seconds of /proc/stat."""
        cpu = cpu_with_sibling()
        siblings = core.thread_siblings(cpu) - {cpu}
        groups = {"other": set(range(os.cpu_count())) - siblings - {cpu}, "siblings": siblings, "own": {cpu}}
        after = {c: 0 for c in range(os.cpu_count())}
        for group, seconds in busy.items():
            for c in groups[group]:
                after[c] = round(seconds * HZ / len(groups[group]))
        with mock.patch.object(core, "cpu_ticks", side_effect=[{c: 0 for c in after}, after]), \
                mock.patch.object(core, "QUIET_LIMITS", {"siblings": 50.0, "foreign": 50.0}):
            return self.run_fake(cpus=[cpu], others_max=50.0)

    def test_a_busy_machine_fails_the_quiet_checks(self):
        """Guards: a quiet check that never fails (other CPUs, SMT siblings, foreign time on the run's CPUs)."""
        cases = {"other": {"other": 1.0, "own": 0.25}, "foreign": {"own": 1.0}}
        if core.thread_siblings(cpu_with_sibling()) != {cpu_with_sibling()}:
            cases["siblings"] = {"siblings": 1.0, "own": 0.25}
        for name, busy in cases.items():
            with self.subTest(name):
                self.assertIn(name, self.quiet_run(busy)["problem"] or "")
        run = self.quiet_run({"own": 0.25})  # the simulator's own time
        self.assertLess(run["quiet"]["foreign"], 1e-9)
        self.assertIsNone(run["problem"])

    def test_a_hot_cpu_fails_the_clock_check(self):
        """Guards: a clock check that never fails: 10 % below the idle clock at a drop of 5 %."""
        with mock.patch.dict(os.environ, {"FAKE_PERF_GHZ": "3.6"}):
            self.assertIn("hot", self.run_fake(idle_clock_hz=4.0e9, clock_drop=5.0)["problem"] or "")

    def test_every_run_gets_its_checks(self):
        """Guards: a check left out of sim's or a competitor's runs."""
        self.assertEqual(core.checks_for("sim", 50.0, 5.0, 4e9),
                         {"others_max": 50.0, "idle_clock_hz": 4e9, "clock_drop": 5.0})
        for sim in reference.COMPETITORS:
            self.assertEqual(core.checks_for(sim, 50.0, 5.0, 4e9)["others_max"], 50.0)


def fake_machine(root, **override):
    files = {"proc/cpuinfo": "model name\t: Fake CPU 7\nmicrocode\t: 0xa70410a\n",
             "proc/sys/kernel/osrelease": "7.2.11-200.fc44.x86_64\n",
             "proc/cmdline": "BOOT_IMAGE=/vmlinuz root=UUID=1234 rw mitigations=auto\n",
             "sys/devices/system/cpu/amd_pstate/status": "active\n",
             "sys/devices/system/cpu/cpu14/cpufreq/energy_performance_preference": "balance_performance\n",
             "sys/devices/system/cpu/cpufreq/boost": "1\n", "sys/devices/system/cpu/smt/control": "on\n",
             "sys/firmware/acpi/platform_profile": "balanced\n",
             "sys/class/power_supply/ACAD/type": "Mains\n", "sys/class/power_supply/ACAD/online": "1\n", **override}
    shutil.rmtree(root, ignore_errors=True)
    for name, text in files.items():
        (root / name).parent.mkdir(parents=True, exist_ok=True)
        (root / name).write_text(text)
    return core.machine_key([14], root)


def run_of(instructions=10 ** 9, wall_s=1.0):
    return {"instructions": instructions, "emu_instructions": instructions - 10, "wall_s": wall_s, "cpu_s": wall_s,
            "emu_cpu_s": wall_s, "emu_cycles": 8 * 10 ** 9, "quiet": {"other": 1.0}, "problem": None}


class MachineTest(Work):
    def test_each_machine_part_changes_the_key(self):
        """Guards: a reference used on a machine whose state differs in a part the key misses."""
        changes = {"proc/cpuinfo": "model name\t: Fake CPU 8\nmicrocode\t: 0xa70410b\n",
                   "proc/sys/kernel/osrelease": "7.2.12-200.fc44.x86_64\n",
                   "proc/cmdline": "BOOT_IMAGE=/vmlinuz root=UUID=1234 rw mitigations=off\n",
                   "sys/devices/system/cpu/amd_pstate/status": "passive\n",
                   "sys/devices/system/cpu/cpu14/cpufreq/energy_performance_preference": "performance\n",
                   "sys/devices/system/cpu/cpufreq/boost": "0\n", "sys/devices/system/cpu/smt/control": "off\n",
                   "sys/firmware/acpi/platform_profile": "performance\n", "sys/class/power_supply/ACAD/online": "0\n"}
        base = fake_machine(self.dir / "root")
        for name, text in changes.items():
            with self.subTest(name):
                self.assertNotEqual(fake_machine(self.dir / "root", **{name: text}), base)
        self.assertEqual(fake_machine(self.dir / "root", **{"proc/cmdline": "BOOT_IMAGE=/b root=UUID=9 rw "
                                                            "mitigations=auto\n"}), base)  # the disk isn't the machine


class RoundsTest(Work):
    def test_a_refused_or_partial_set_stores_nothing_of_it(self):
        """Guards: a refused run's numbers stored, or an incomplete reference written."""
        refusals = {("round-1", "qemu", "crc32")}

        def run_one(label, sim, b, checks):
            if (label, sim, b) in refusals:
                refusals.remove((label, sim, b))
                return {**run_of(instructions=7), "problem": "not quiet: other 300.0 % of a CPU"}
            return run_of(instructions=10 ** 9 + 1)

        entries = [(s, b) for b in ("crc32", "edn") for s in reference.COMPETITORS]
        with mock.patch.object(core, "calibrate", return_value=(4.0e9, {"clocks_hz": [4.0e9] * 3})), \
                mock.patch.object(core, "cool_down"):
            runs, calibration = core.rounds(run_one, None, [0], 33.0, 2.0, entries)
        self.assertEqual([r["repeats"] for r in runs["qemu", "crc32"]], [1, 0, 0])
        self.assertEqual(runs["qemu", "crc32"][0]["instructions"], 10 ** 9 + 1)  # the repeat's
        keys = {e: {"k": e} for e in entries}
        for name, (cut, cal) in {"a round": (lambda r: r["unicorn", "edn"].pop(), calibration),
                                 "the calibration": (lambda r: None, None)}.items():
            partial = {e: list(r) for e, r in runs.items()}
            cut(partial)
            with self.subTest(name), self.assertRaises(core.BenchError):
                reference.write({"entries": []}, keys, partial, cal, self.dir / "partial.json")
        self.assertFalse((self.dir / "partial.json").exists())


class FakeTime:
    def __init__(self):
        self.t = 0.0

    def now(self):
        return self.t

    def sleep(self, seconds):
        self.t += seconds


class CalibrationTest(unittest.TestCase):
    def calibrate(self, clocks, ticks=None, timeout=900):
        time, it = FakeTime(), iter(clocks)

        def run():
            time.t += 0.1
            return {"clock_hz": next(it), "cpu_s": 0.1}
        idle = {c: 0 for c in range(os.cpu_count())}
        return core.calibrate(run, [0], 75.0, timeout=timeout, pause=5, span=120, now=time.now, sleep=time.sleep,
                              ticks=ticks or (lambda: idle))[0]

    def test_a_recovering_clock_does_not_settle_low(self):
        """Guards: an idle clock taken while the CPU still recovers from heat (0.5 % more per run, steady after 40)."""
        clocks = [4.0e9 * 1.005 ** min(i, 40) for i in range(1000)]
        self.assertAlmostEqual(self.calibrate(clocks) / clocks[40], 1.0, delta=0.005)

    def test_a_busy_machine_does_not_settle(self):
        """Guards: an idle clock taken on a busy machine (every other CPU busy)."""
        busy = iter(range(1, 10 ** 6))

        def ticks():
            n = next(busy) * 10 * HZ
            return {c: n for c in range(os.cpu_count())}
        with self.assertRaises(core.BenchError):
            self.calibrate([4.8e9] * 1000, ticks=ticks, timeout=300)


if __name__ == "__main__":
    unittest.main()
