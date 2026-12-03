"""QEMU's tree per device (qemu_tree.py), which x's build_qemu installs into and the QEMU adapters run from. Guards: a
worktree with another device, or none, rebuilding the shared cache's QEMU of another (one tree for all), and an adapter
that runs a QEMU other than the one `./x tools` built for its checkout."""
import contextlib, importlib.machinery, importlib.util, pathlib, shutil, sys, unittest
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))
from peripherals import qemu_tree  # noqa: E402
from sims import qemu, qemu_icount  # noqa: E402
from test_wall_time import Work  # noqa: E402


def load_x():
    loader = importlib.machinery.SourceFileLoader("x_tool", str(HERE.parents[1] / "x"))
    x = importlib.util.module_from_spec(importlib.util.spec_from_loader("x_tool", loader))
    loader.exec_module(x)
    return x


class TreeTest(Work):
    def setUp(self):
        super().setUp()
        self.device = self.dir / "peripherals"
        shutil.copytree(qemu_tree.PERIPHERALS, self.device)

    def test_another_device_or_model_has_another_tree(self):
        native = self.dir / "native"
        first = qemu_tree.tree(native, "11.1.2", self.device)
        self.assertEqual(first.parent, native)
        self.assertNotEqual(first.name, "qemu-11.1.2")  # the archive's plain tree stays its own
        self.assertTrue(first.name.startswith("qemu-11.1.2-bench-"))
        for name in (qemu_tree.DEVICE, qemu_tree.MODEL[0], qemu_tree.MODEL[1]):
            with self.subTest(name):
                path = self.device / name
                kept = path.read_bytes()
                path.write_bytes(kept + b"\n")
                self.assertNotEqual(qemu_tree.tree(native, "11.1.2", self.device), first)
                self.assertNotEqual(qemu_tree.stamp("11.1.2", self.device), qemu_tree.stamp("11.1.2"))
                path.write_bytes(kept)
        self.assertEqual(qemu_tree.tree(native, "11.1.2", self.device), first)

    def test_build_qemu_installs_into_the_device_s_tree_and_the_adapters_run_it(self):
        """build_qemu with its build steps stubbed: a tree already stamped builds nothing, and the program it links is
        the one the adapters run."""
        x = load_x()
        native, bin_dir = self.dir / "native", self.dir / "bin"
        version = qemu_tree.version()
        dest = qemu_tree.tree(native, version)
        (dest / "bin").mkdir(parents=True)
        (dest / qemu_tree.PROGRAM).write_text("")
        (dest / "VERSION").write_text(f"{qemu_tree.stamp(version)}\n")
        linked = []
        with mock.patch.object(x, "checked_downloads", return_value=([None], [{"version": version}])), \
                mock.patch.object(x, "dir_lock", lambda d, what: contextlib.nullcontext()), \
                mock.patch.object(x, "run_step", side_effect=AssertionError("built again")), \
                mock.patch.object(x, "link_programs", lambda b, programs: linked.extend(programs)):
            x.build_qemu(None, native, bin_dir)
        self.assertEqual(linked, [dest / qemu_tree.PROGRAM])
        self.assertEqual(qemu.BINARY.relative_to(qemu_tree.NATIVE), dest.relative_to(native) / qemu_tree.PROGRAM)
        self.assertEqual(qemu_icount.BINARY, qemu.BINARY)


if __name__ == "__main__":
    unittest.main()
