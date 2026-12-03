"""The bench peripherals' C model (tools/bench/peripherals/), which QEMU's device, Renode's peripheral, and Unicorn's
runner all call: its test, peripherals/test_bench_peripherals.c, compiled with the host's cc and run. Guards: a wrong
rule of the shared behavior, which every competitor would print alike and so agree on
(specs/planned/memory-access/bench-peripherals-competitors.md, "Tool tests")."""
import pathlib, subprocess, sys, unittest

HERE = pathlib.Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))
from test_wall_time import Work  # noqa: E402

MODEL = HERE / "peripherals"
TIMEOUT = 60  # seconds, of the compile and of the run


class ModelTest(Work):
    def test_the_hand_worked_cases_hold(self):
        exe = self.dir / "test_bench_peripherals"
        cc = subprocess.run(["cc", "-O2", "-std=c11", "-Wall", "-Wextra", "-Werror", f"-I{MODEL}",
                             MODEL / "test_bench_peripherals.c", MODEL / "bench_peripherals.c", "-o", exe],
                            stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=TIMEOUT)
        self.assertEqual(cc.returncode, 0, cc.stderr)
        r = subprocess.run([exe], stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=TIMEOUT)
        self.assertEqual((r.returncode, r.stdout), (0, ""))


if __name__ == "__main__":
    unittest.main()
