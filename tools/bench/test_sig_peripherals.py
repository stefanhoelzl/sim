"""sigbench's bench models on the competitors (specs/planned/connections/sigbench-competitors.md, "Tool tests"): the C
model's test, peripherals/test_sig_peripherals.c, compiled with the host's cc and run; QEMU's bench-peripherals device,
whose sigbench window is a bus error without -icount; and the trees and the library keyed by the sig model too."""
import os, pathlib, shutil, subprocess, sys

HERE = pathlib.Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))
import build  # noqa: E402  (first: it puts tools/ on the path, for the package tool)
import common  # noqa: E402
import core  # noqa: E402
from sims import qemu, qemu_icount  # noqa: E402
from tool import qemu as qemu_tree  # noqa: E402
from test_wall_time import Work  # noqa: E402

MODEL = HERE / "peripherals"
TIMEOUT = 60  # seconds, of the compile and of each run


class SigModelTest(Work):
    def test_the_hand_worked_cases_hold(self):
        """Guards: a wrong rule of the shared behavior, which both competitors would print alike and so agree on."""
        exe = self.dir / "test_sig_peripherals"
        cc = subprocess.run(["cc", "-O2", "-std=c11", "-Wall", "-Wextra", "-Werror", f"-I{MODEL}",
                             f"-I{qemu_tree.FIRMWARE}", MODEL / "test_sig_peripherals.c", MODEL / "sig_peripherals.c",
                             "-o", exe], stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=TIMEOUT)
        self.assertEqual(cc.returncode, 0, cc.stderr)
        r = subprocess.run([exe], stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=TIMEOUT)
        self.assertEqual((r.returncode, r.stdout), (0, ""))


class SigDeviceTest(Work):
    def test_a_sigbench_access_on_plain_qemu_is_a_bus_error(self):
        """Guards: a plain QEMU run, whose time is the host's, taking sigbench's instants. One call of K1 for the
        an505, built here: plain QEMU faults at its first access to sigbench's window, QEMU -icount passes its verdict.
        QEMU is the one of this checkout's tree (sims/qemu.py), which its tool module builds on first use
        (tools/tool/qemu.py)."""
        fw, target = build.FW, qemu.TARGET
        elf = self.dir / "sigbench-periodic.elf"
        build.link(elf, target, [fw / "common/startup.c", fw / "common/bench.c", fw / "targets" / target / "trigger.c",
                                 fw / "membench/main_kernel.c", fw / "sigbench/periodic.c",
                                 fw / "membench/membench_common.c"],
                   [], [fw / "sigbench", fw / "membench", fw / "common"],
                   ["-DMEMBENCH_SCALE=1", "-DMEMBENCH_ELF=sigbench_periodic", "-DMEMBENCH_CALLS=1"])
        cpus = [os.sched_getaffinity(0).pop()]

        def run(adapter):
            argv, gdb, env = adapter.command(elf, self.dir / adapter.NAME, 1)
            return core.measure(argv, self.dir / adapter.NAME, benchmark="sigbench-periodic", cpus=cpus,
                                iterations=build.BENCH_COREMARK_ITERATIONS, gdb=gdb, env=env)
        run(qemu_icount)
        with self.assertRaises(common.RunFailed) as e:
            run(qemu)
        self.assertIn("stops 1f, not 120", str(e.exception))


class SigTreeTest(Work):
    def setUp(self):
        super().setUp()
        self.device, self.firmware = self.dir / "peripherals", self.dir / "firmware"
        shutil.copytree(qemu_tree.PERIPHERALS, self.device)
        self.firmware.mkdir()
        shutil.copy2(qemu_tree.FIRMWARE / qemu_tree.SIG_EDGES, self.firmware)

    def keys(self):
        native = self.dir / "native"
        return (qemu_tree.tree(native, "11.1.2", self.device, self.firmware),
                qemu_tree.stamp("11.1.2", self.device, self.firmware),
                qemu_tree.library_dir(native, self.device, self.firmware),
                qemu_tree.library_stamp(self.device, self.firmware))

    def test_the_sig_device_model_and_edge_list_key_the_tree_and_the_library(self):
        """Guards: a QEMU or a library built from another sig model, or from another edge list than chain.c's, run
        silently from the shared cache."""
        first = self.keys()
        self.assertEqual(first, self.keys())
        changed = [(self.device / qemu_tree.DEVICE, False), (self.device / qemu_tree.SIG_MODEL[0], True),
                   (self.device / qemu_tree.SIG_MODEL[1], True), (self.firmware / qemu_tree.SIG_EDGES, True),
                   (self.device / qemu_tree.MODEL[0], True)]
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
