"""The machine of sim each benchmark runs on (specs/planned/memory-access/bench-peripherals.md, "The runners"): the test
guards a benchmark measured on the other machine's runner, which would still pass (tooling-guidelines.md)."""
import pathlib, sys, unittest

HERE = pathlib.Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))
import build  # noqa: E402
import common  # noqa: E402


class MachineTest(unittest.TestCase):
    def test_only_membench_registers_runs_on_the_bench_machine(self):
        """Guards: a CPU-only benchmark on the bench machine's wider route, or a part of the bench machine moved without
        its kernels outside the mix."""
        on_bench = [b for b in common.BENCHMARKS if build.machine(b) == "bench"]
        self.assertEqual(on_bench, build.MEMBENCH_REGISTERS)
        self.assertIn("membench-registers-poll-long", on_bench)


if __name__ == "__main__":
    unittest.main()
