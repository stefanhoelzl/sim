"""sigbench's bench models on the competitors (specs/planned/connections/sigbench-competitors.md, "Tool tests"): the C
model's test, peripherals/test_sig_peripherals.c, compiled with the host's cc and run; on fake runs, the guard of
`./x bench-reference` that a sigbench call faults on plain QEMU, whose bench-peripherals device answers sigbench's
window with a bus error; and the trees and the library keyed by the sig model too."""
import pathlib, shutil, subprocess, sys

HERE = pathlib.Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))
import build  # noqa: E402,F401  (first: it puts tools/ on the path, for the package tool)
import common  # noqa: E402
import reference  # noqa: E402
from tool import qemu as qemu_tree  # noqa: E402
from test_wall_time import Work  # noqa: E402

MODEL = HERE / "peripherals"
TIMEOUT = 60  # seconds, of the compile and of each run


class SigModelTest(Work):
    def test_the_hand_worked_cases_hold(self):
        """Guards: a wrong rule of the shared behavior, which both competitors would print alike and so agree on."""
        exe = self.dir / "test_sig_peripherals"
        cc = subprocess.run(["cc", "-O2", "-std=c11", "-Wall", "-Wextra", "-Werror", f"-I{MODEL}",
                             MODEL / "test_sig_peripherals.c", MODEL / "sig_peripherals.c", "-o", exe],
                            stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=TIMEOUT)
        self.assertEqual(cc.returncode, 0, cc.stderr)
        r = subprocess.run([exe], stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=TIMEOUT)
        self.assertEqual((r.returncode, r.stdout), (0, ""))


class SigGuardTest(Work):
    def run_of(self, stops, output=""):
        """A fake run of the guard's ELF in self.dir: STOPS, OUTPUT in out.bin, and common.verdict's answer."""
        def run():
            if output:
                (self.dir / "out.bin").write_text(output)
            common.verdict(reference.SIG_GUARD, list(stops), self.dir, 1)
        return run

    def test_only_a_fault_at_the_first_access_to_sigbench_s_window_passes_the_guard(self):
        """Guards: a plain QEMU whose bench-peripherals device answers sigbench's window, giving sigbench the host's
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
                self.assertIn("did not fault at its first access to sigbench's window", str(e.exception))


class SigTreeTest(Work):
    def setUp(self):
        super().setUp()
        self.device = self.dir / "peripherals"
        shutil.copytree(qemu_tree.PERIPHERALS, self.device)

    def keys(self):
        native = self.dir / "native"
        return (qemu_tree.tree(native, "11.1.2", self.device), qemu_tree.stamp("11.1.2", self.device),
                qemu_tree.library_dir(native, self.device), qemu_tree.library_stamp(self.device))

    def test_the_sig_device_and_model_key_the_tree_and_the_library(self):
        """Guards: a QEMU or a library built from another sig model run silently from the shared cache."""
        first = self.keys()
        self.assertEqual(first, self.keys())
        changed = [(self.device / qemu_tree.DEVICE, False), (self.device / qemu_tree.SIG_MODEL[0], True),
                   (self.device / qemu_tree.SIG_MODEL[1], True), (self.device / qemu_tree.MODEL[0], True)]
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
    import unittest
    unittest.main()
