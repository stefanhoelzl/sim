"""The sig C model's seeded traces (specs/planned/connections/bench-models.md, "Tests that decide done"): the driver,
peripherals/sig_traces.c, compiled with the host's cc and run, prints exactly the committed file
crates/sim-model-bench/tests/data/sig-traces.txt, which sim's Rust models replay in their unit test."""
import pathlib, subprocess, sys

HERE = pathlib.Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))
from test_wall_time import Work  # noqa: E402

MODEL = HERE / "peripherals"
TRACES = HERE.parents[1] / "crates/sim-model-bench/tests/data/sig-traces.txt"
TIMEOUT = 60  # seconds, of the compile and of the run


class SigTracesTest(Work):
    def test_the_committed_traces_are_the_c_model_s(self):
        """Guards: a trace file that no longer matches the C model, which the Rust replay would then check against stale
        values; on a difference the first differing line is named, and the file is the driver's stdout."""
        exe = self.dir / "sig_traces"
        cc = subprocess.run(["cc", "-O2", "-std=c11", "-Wall", "-Wextra", "-Werror", f"-I{MODEL}",
                             MODEL / "sig_traces.c", "-o", exe],
                            stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=TIMEOUT)
        self.assertEqual(cc.returncode, 0, cc.stderr)
        r = subprocess.run([exe], stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=TIMEOUT)
        self.assertEqual((r.returncode, r.stderr), (0, ""))
        got, want = r.stdout.splitlines(), TRACES.read_text().splitlines()
        first = next((k for k, (a, b) in enumerate(zip(got, want)) if a != b), min(len(got), len(want)))
        self.assertEqual(len(got), len(want), f"line {first + 1}: the driver's output and {TRACES.name} differ")
        self.assertEqual(got[first:first + 1], want[first:first + 1], f"line {first + 1} of {TRACES.name}")
