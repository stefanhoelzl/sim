"""One run of the competitor benchmark (core.measure) against a fake simulator and a fake perf (testdata/): each
test guards a run that would store a wrong count silently (tooling-guidelines.md)."""
import os, pathlib, shutil, sys, unittest
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import core  # noqa: E402

WORK = pathlib.Path(__file__).resolve().parents[2] / "target/test-bench"
FAKE_PERF = [sys.executable, "-B", str(HERE / "testdata/fake_perf.py")]
RECORDED = HERE / "testdata/perf-per-thread.csv"  # real perf 6.8.12, attached to a process with 3 named threads
EMBENCH_OUT = "verify_benchmark: 1\n"


def coremark_out(crcfinal):
    lines = [line.replace("0xc64e", crcfinal) for line in core.coremark_lines(10)]
    return "".join(f"{line}\n" for line in ["CoreMark 1.0 : 0", *lines])


class Work(unittest.TestCase):
    def setUp(self):
        self.dir = WORK / self.id().rsplit(".", 1)[-1]
        shutil.rmtree(self.dir, ignore_errors=True)
        self.dir.mkdir(parents=True)

    def run_fake(self, stops="120", r0=1, output=EMBENCH_OUT, benchmark="crc32", thread="sim-main", **checks):
        argv = [sys.executable, "-B", str(HERE / "testdata/fake_sim.py"), stops, str(r0), output]
        return core.measure(argv, self.dir / "run", benchmark=benchmark, perf=FAKE_PERF,
                                 cpus=checks.pop("cpus", [os.sched_getaffinity(0).pop()]), iterations=10,
                                 thread=thread, **checks)


class RunTest(Work):
    def test_the_window_is_counted_and_the_emulation_thread_apart(self):
        """Guards: counts from outside the window, or another thread's count taken as the emulation thread's."""
        run = self.run_fake(thread="sim-emu")
        self.assertEqual(run["instructions"], 1000)  # the launching perf: one enable, then its disable
        self.assertEqual(run["emu_instructions"], 400)  # sim-emu's row, not sim-main's 600
        self.assertEqual(self.run_fake()["emu_instructions"], 600)
        rows = RECORDED.read_text()  # the parser on real perf output: `comm-tid` rows with spaces and slashes
        tid = next(int(l.split(",")[0].rpartition("-")[2]) for l in rows.splitlines() if l.startswith("CPU 0/TCG-"))
        self.assertEqual(core.thread_counts(rows, tid, "crc32")[:2], (9100860237, 3110721900))

    def test_a_harness_that_counts_outside_the_window_is_seen(self):
        """Guards: a swapped enable and disable, or a go before perf's ack, counting outside the window silently."""
        real = core.perf_command
        swap = {"enable": "disable", "disable": "enable"}
        with mock.patch.object(core, "perf_command", lambda c, a, what: real(c, a, swap[what])):
            self.assertNotEqual(self.run_fake()["instructions"], 1000)
        with mock.patch.object(core, "perf_command", lambda c, a, what: os.write(c, f"{what}\n".encode())), \
                self.assertRaises(core.RunFailed):
            self.run_fake()

    def test_a_run_that_failed_is_refused(self):
        """Guards: a failed self-check, wrong stops, or uncounted instructions stored as a result."""
        bad = {"r0 = 0": {"r0": 0}, "crcfinal": {"output": coremark_out("0xc64f"), "benchmark": "coremark"},
               "ERROR": {"output": coremark_out("0xc64e") + "ERROR! extra\n", "benchmark": "coremark"},
               "stops 210": {"stops": "210"}, "stops 1120": {"stops": "1120"}, "stops 10": {"stops": "10"},
               "stops 1f": {"stops": "1f"}}
        for words, kw in bad.items():
            with self.subTest(words), self.assertRaises(core.RunFailed) as cm:
                self.run_fake(**kw)
            self.assertIn(words, str(cm.exception))
        with mock.patch.dict(os.environ, {"FAKE_PERF_IGNORE_ENABLE": "1"}), self.assertRaises(core.RunFailed):
            self.run_fake()
        with mock.patch.dict(os.environ, {"FAKE_PERF_ATTACHED_IGNORE_ENABLE": "1"}), \
                self.assertRaises(core.RunFailed):
            self.run_fake(thread="sim-emu")
        self.run_fake(output=coremark_out("0xc64e"), benchmark="coremark")  # the good CoreMark run passes


if __name__ == "__main__":
    unittest.main()
