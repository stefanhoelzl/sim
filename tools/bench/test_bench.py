"""The competitor benchmark's run verdict (specs/planned/cortex-m-core/competitor-benchmark.md), against a fake
simulator and a fake perf (testdata/): a run passes only with the triggers in order, each once, the counters enabled
between them, and the benchmark's own check passed. A failed self-check, counters never enabled, the triggers out of
order or repeated, and BKPT #0 before BKPT #2 each fail the run; each would otherwise put a wrong number into the
table silently (tooling-guidelines.md)."""
import os, pathlib, shutil, sys, unittest
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import bench  # noqa: E402

ROOT = HERE.parents[1]
WORK = ROOT / "target/test-bench"
FAKE_PERF = [sys.executable, "-B", str(HERE / "testdata/fake_perf.py")]
CPUS = [os.sched_getaffinity(0).pop()]
TIMEOUT = 30  # seconds, of one fake run
EMBENCH_OUT = "verify_benchmark: 1\n"


def coremark_out(crcfinal):
    lines = [line.replace("0xc64e", crcfinal) for line in bench.coremark_lines(10)]
    return "".join(f"{line}\n" for line in ["CoreMark 1.0 : 0", *lines])


class RunTest(unittest.TestCase):
    def setUp(self):
        self.dir = WORK / self.id().rsplit(".", 1)[-1]
        shutil.rmtree(self.dir, ignore_errors=True)
        self.dir.mkdir(parents=True)

    def run_fake(self, stops, r0=1, output=EMBENCH_OUT, benchmark="crc32", iterations=10):
        argv = [sys.executable, "-B", str(HERE / "testdata/fake_sim.py"), stops, str(r0), output]
        return bench.measure(argv, self.dir, benchmark=benchmark, perf=FAKE_PERF, cpus=CPUS, timeout=TIMEOUT,
                             iterations=iterations)

    def assert_fails(self, words, **kw):
        with self.assertRaises(bench.RunFailed) as cm:
            self.run_fake(**kw)
        self.assertIn(words, str(cm.exception))

    def test_a_good_run_passes_with_its_counts(self):
        run = self.run_fake("120")
        self.assertEqual(run["instructions"], 1000)  # one enable, then its disable
        # From the enable's ack to the disable's: the window (0.2 s) and the disable's ack delay (0.05 s); from
        # stop to stop it would be 0.45 s (the enable's ack delay 0.2 s, the window, and the disable's).
        self.assertGreater(run["wall_s"], 0.24)
        self.assertLess(run["wall_s"], 0.4)
        self.assertEqual(run["stdout"].split(), ["cycles", "1600000"])

    def harness_with(self, command):
        """The good run with the harness's perf control replaced by COMMAND(perf_command, ctl, ack, what)."""
        real = bench.perf_command
        with mock.patch.object(bench, "perf_command", lambda ctl, ack, what: command(real, ctl, ack, what)):
            return self.run_fake("120")

    def test_a_harness_that_never_disables_is_seen(self):
        # No disable, so no second ack: the fake simulator's go at '2' came without one.
        with self.assertRaises(bench.RunFailed) as cm:
            self.harness_with(lambda real, ctl, ack, what: what == "enable" and real(ctl, ack, what))
        self.assertIn("r0 = 2", str(cm.exception))

    def test_a_harness_that_swaps_enable_and_disable_is_seen(self):
        swap = {"enable": "disable", "disable": "enable"}
        run = self.harness_with(lambda real, ctl, ack, what: real(ctl, ack, swap[what]))
        self.assertNotEqual(run["instructions"], 1000)

    def test_a_harness_that_goes_on_before_the_ack_is_seen(self):
        with self.assertRaises(bench.RunFailed) as cm:
            self.harness_with(lambda real, ctl, ack, what: os.write(ctl, f"{what}\n".encode()))
        self.assertIn("r0 = 2", str(cm.exception))

    def test_a_good_coremark_run_passes(self):
        self.run_fake("120", output=coremark_out("0xc64e"), benchmark="coremark")

    def test_a_failed_verdict_fails(self):
        self.assert_fails("r0 = 0", stops="120", r0=0)

    def test_a_wrong_coremark_crc_fails(self):
        self.assert_fails("crcfinal", stops="120", output=coremark_out("0xc64f"), benchmark="coremark")

    def test_another_error_line_in_coremark_fails(self):
        self.assert_fails("ERROR", stops="120", output=coremark_out("0xc64e") + "ERROR! extra\n",
                          benchmark="coremark")

    def test_counters_never_enabled_fail(self):
        with mock.patch.dict(os.environ, {"FAKE_PERF_IGNORE_ENABLE": "1"}):
            self.assert_fails("not counted", stops="120")

    def test_triggers_out_of_order_fail(self):
        self.assert_fails("stops", stops="210")

    def test_a_repeated_trigger_fails(self):
        self.assert_fails("stops", stops="1120")

    def test_the_end_before_the_stop_trigger_fails(self):
        self.assert_fails("stops", stops="10")

    def test_a_fault_fails(self):
        self.assert_fails("stops", stops="1f")


class CrcfinalTest(unittest.TestCase):
    def test_the_bench_build_has_its_crcfinal(self):
        lines = bench.coremark_lines(bench.COREMARK_ITERATIONS)
        self.assertIn(f"[0]crcfinal      : {bench.crcfinal(bench.COREMARK_ITERATIONS)}", lines)

    def test_an_iteration_count_without_a_recorded_crcfinal_is_an_error(self):
        with self.assertRaises(bench.BenchError):
            bench.coremark_lines(7)


if __name__ == "__main__":
    unittest.main()
