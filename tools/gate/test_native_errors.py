"""The error paths of `./x tools` and `./x cargo` that test_native.py leaves out, and the CPU weight's conversion."""
import importlib.machinery, importlib.util, io, pathlib, subprocess, tarfile, tempfile, unittest
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parents[2]
loader = importlib.machinery.SourceFileLoader("x_script", str(ROOT / "x"))
spec = importlib.util.spec_from_loader("x_script", loader)
x = importlib.util.module_from_spec(spec)
loader.exec_module(x)


class CpuWeightTest(unittest.TestCase):
    def test_the_ends_and_the_default_of_crun(self):
        # crun's convert_shares_to_weight maps the cgroup v1 range [2, 262144] onto the v2 range [1, 10000].
        self.assertEqual([x.cpu_weight(s) for s in (2, 1024, 262144)], [1, 100, 10000])


class ProgramTest(unittest.TestCase):
    def archive(self, *names):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        path = pathlib.Path(tmp.name) / "a.tar.gz"
        with tarfile.open(path, "w:gz") as tar:
            for name in names:
                info = tarfile.TarInfo(name)
                info.size = len(name)
                tar.addfile(info, io.BytesIO(name.encode()))
        return path

    def test_the_program_is_found_in_a_subdirectory(self):
        self.assertEqual(x.program("tool", self.archive("README", "d/tool")), b"d/tool")

    def test_an_archive_without_exactly_one_program_refuses(self):
        for names in ((), ("a/tool", "b/tool")):
            with self.subTest(names=names), self.assertRaises(SystemExit) as cm:
                x.program("tool", self.archive("README", *names))
            self.assertIn(f"holds {len(names)} files named tool", cm.exception.code)


class CargoFailureTest(unittest.TestCase):
    def setUp(self):
        patch = mock.patch.object(x, "cargo_command", return_value=["no-such-systemd-run-here", "cargo"])
        patch.start()
        self.addCleanup(patch.stop)

    def test_a_missing_systemd_run_is_one_line_and_exit_1(self):
        with mock.patch("sys.stderr", new_callable=io.StringIO) as err:
            self.assertEqual(x.cargo_code(["build"]), 1)
        self.assertEqual(err.getvalue().strip().count("\n"), 0)
        self.assertIn("x cargo: no-such-systemd-run-here", err.getvalue())

    def test_a_failed_stop_is_one_line(self):
        for failure in (OSError("no systemctl"), subprocess.TimeoutExpired("systemctl", 60)):
            with self.subTest(failure=type(failure).__name__), \
                    mock.patch.object(x.subprocess, "run", side_effect=failure), \
                    mock.patch("sys.stderr", new_callable=io.StringIO) as err:
                x.stop_scope("u")
            self.assertEqual(err.getvalue().strip().count("\n"), 0)
            self.assertIn("x cargo: stopping u.scope failed", err.getvalue())


if __name__ == "__main__":
    unittest.main()
