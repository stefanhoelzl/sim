"""The bench board on the competitors (specs/architecture/bench-board.md, "Tests"): the C model's tests,
peripherals/test_*.c, each compiled with the host's cc and run; on fake runs, the guard of `./x bench-reference` that a
sigbench call faults on plain QEMU, whose bench-peripherals device answers the bench window with a bus error; and the
trees and the library keyed by every file of the model."""
import pathlib, shutil, subprocess, sys, unittest

HERE = pathlib.Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))
import build  # noqa: E402,F401  (first: it puts tools/ on the path, for the package tool)
import common  # noqa: E402
import reference  # noqa: E402
from tool import qemu as qemu_tree  # noqa: E402
from test_wall_time import Work  # noqa: E402

MODEL = HERE / "peripherals"
TIMEOUT = 60  # seconds, of each compile and of each run


class ModelTest(Work):
    def test_the_hand_worked_cases_hold(self):
        """Guards: a wrong rule of the shared behavior, which both competitors would print alike and so agree on; and,
        by BENCH_BOARD_CHECK, an access that moves an event which the board doesn't ask for again."""
        tests = sorted(MODEL.glob("test_*.c"))
        self.assertTrue(tests)
        for test in tests:
            with self.subTest(test.name):
                exe = self.dir / test.stem
                cc = subprocess.run(["cc", "-O2", "-std=c11", "-Wall", "-Wextra", "-Werror",
                                     "-DBENCH_BOARD_CHECK", f"-I{MODEL}", test,
                                     *qemu_tree.sources(), "-o", exe],
                                    stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=TIMEOUT)
                self.assertEqual(cc.returncode, 0, cc.stderr)
                r = subprocess.run([exe], stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=TIMEOUT)
                self.assertEqual((r.returncode, r.stdout), (0, ""))


class GuardTest(Work):
    def run_of(self, stops, output=""):
        """A fake run of the guard's ELF in self.dir: STOPS, OUTPUT in out.bin, and common.verdict's answer."""
        def run():
            if output:
                (self.dir / "out.bin").write_text(output)
            common.verdict(reference.SIG_GUARD, list(stops), self.dir, 1)
        return run

    def test_only_a_fault_at_the_first_access_to_the_bench_window_passes_the_guard(self):
        """Guards: a plain QEMU whose bench-peripherals device answers the bench window, giving the bench board the host's
        time, measured by `./x bench-reference` (sig_guard). The guard's run itself needs QEMU, so here it is fake:
        its stops and output as common.verdict sees them."""
        reference.faults_on_plain_qemu(self.run_of("1f"), self.dir)
        (self.dir / "r0.bin").write_bytes((1).to_bytes(4, "little"))
        for name, run in [("a run to its end", self.run_of("120", "periodic: host time\n")),
                          ("output before the fault", self.run_of("1f", "periodic: host time\n")),
                          ("a fault before the start", self.run_of("f")), ("no stop", lambda: None)]:
            with self.subTest(name):
                (self.dir / "out.bin").unlink(missing_ok=True)
                with self.assertRaises(common.BenchError) as e:
                    reference.faults_on_plain_qemu(run, self.dir)
                self.assertIn("did not fault at its first access to the bench window", str(e.exception))


class TreeTest(Work):
    def setUp(self):
        super().setUp()
        self.device = self.dir / "peripherals"
        shutil.copytree(qemu_tree.PERIPHERALS, self.device)

    def keys(self):
        native = self.dir / "native"
        return (qemu_tree.tree(native, "11.1.2", self.device), qemu_tree.stamp("11.1.2", self.device),
                qemu_tree.library_dir(native, self.device), qemu_tree.library_stamp(self.device))

    def test_the_device_and_the_model_key_the_tree_and_the_library(self):
        """Guards: a QEMU or a library built from another model run silently from the shared cache."""
        first = self.keys()
        self.assertEqual(first, self.keys())
        changed = [(self.device / qemu_tree.DEVICE, False), *((self.device / name, True) for name in qemu_tree.MODEL)]
        for path, model in changed:
            with self.subTest(path.name):
                kept = path.read_bytes()
                path.write_bytes(kept + b"\n")
                now = self.keys()
                self.assertNotEqual(now[0], first[0])
                self.assertNotEqual(now[1], first[1])
                self.assertEqual(now[2] != first[2], model)
                self.assertEqual(now[3] != first[3], model)
                path.write_bytes(kept)
        self.assertEqual(self.keys(), first)


if __name__ == "__main__":
    unittest.main()
