"""QEMU's tree per device (qemu.py), which qemu.build() installs into and the QEMU adapters run from. Guards: a
worktree with another device, or none, rebuilding the shared cache's QEMU of another (one tree for all), and an adapter
that runs a QEMU other than the one built for its checkout."""
import contextlib, pathlib, shutil, sys, unittest
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE.parent / "bench"))  # the adapters and the test helper Work
sys.path.insert(0, str(HERE.parent))  # tools/, for the package tool
from tool import fetch, install, qemu  # noqa: E402
from sims import qemu as qemu_adapter, qemu_icount  # noqa: E402
from test_wall_time import Work  # noqa: E402


class TreeTest(Work):
    def setUp(self):
        super().setUp()
        self.device = self.dir / "peripherals"
        shutil.copytree(qemu.PERIPHERALS, self.device)

    def test_another_device_or_model_has_another_tree(self):
        native = self.dir / "native"
        first = qemu.tree(native, "11.1.2", self.device)
        self.assertEqual(first.parent, native)
        self.assertNotEqual(first.name, "qemu-11.1.2")  # the archive's plain tree stays its own
        self.assertTrue(first.name.startswith("qemu-11.1.2-bench-"))
        for name in (qemu.DEVICE, qemu.MODEL[0], qemu.MODEL[1]):
            with self.subTest(name):
                path = self.device / name
                kept = path.read_bytes()
                path.write_bytes(kept + b"\n")
                self.assertNotEqual(qemu.tree(native, "11.1.2", self.device), first)
                self.assertNotEqual(qemu.stamp("11.1.2", self.device), qemu.stamp("11.1.2"))
                path.write_bytes(kept)
        self.assertEqual(qemu.tree(native, "11.1.2", self.device), first)

    def test_build_installs_into_the_device_s_tree_and_the_adapters_run_it(self):
        """qemu.build with its build steps stubbed: a tree already stamped builds nothing, and the program it links is
        the one path() returns and the adapters run."""
        native, bin_dir = self.dir / "native", self.dir / "bin"
        version = qemu.version()
        dest = qemu.tree(native, version)
        (dest / "bin").mkdir(parents=True)
        (dest / qemu.PROGRAM).write_text("")
        (dest / "VERSION").write_text(f"{qemu.stamp(version)}\n")
        linked = []
        with mock.patch.object(fetch, "fetch", return_value=None), \
                mock.patch.object(install, "dir_lock", lambda d, what: contextlib.nullcontext()), \
                mock.patch.object(install, "run_step", side_effect=AssertionError("built again")), \
                mock.patch.object(install, "link_programs", lambda b, programs: linked.extend(programs)):
            qemu.build(native, bin_dir)
        self.assertEqual(linked, [dest / qemu.PROGRAM])
        elf, run = self.dir / "x.elf", self.dir / "run"
        with mock.patch.object(qemu, "NATIVE", native), mock.patch.object(qemu, "BIN", bin_dir), \
                mock.patch.object(install, "run_step", side_effect=AssertionError("built again")):
            self.assertEqual(qemu.path().relative_to(qemu.NATIVE), dest.relative_to(native) / qemu.PROGRAM)
            self.assertEqual(qemu_adapter.command(elf, run, 0)[0][0], qemu.path())
            self.assertEqual(qemu_icount.command(elf, run, 0)[0][0], qemu.path())


if __name__ == "__main__":
    unittest.main()
