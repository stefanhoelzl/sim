"""Tests of the error path of the test firmware generator (crates/sim-machine/tests/firmware.py, which the gate runs
with --check in statement 6): every failure of a tool is one line, never a traceback. The tools are stood in by the
Python interpreter; none reads the live repository state."""
import contextlib, importlib.util, io, pathlib, sys, tempfile, unittest
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("firmware", ROOT / "crates/sim-machine/tests/firmware.py")
firmware = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(firmware)

TOOL = pathlib.Path(sys.executable).name


class RunTest(unittest.TestCase):
    def failure(self, script):
        """The message of the `Failure` that `run` raises for a tool that runs SCRIPT."""
        with self.assertRaises(firmware.Failure) as raised:
            firmware.run(sys.executable, "-c", "import sys\n" + script)
        return str(raised.exception)

    def test_a_failing_tool_reports_the_last_line_of_its_error_output(self):
        self.assertEqual(self.failure("print('a\\nlast line\\n', file=sys.stderr); sys.exit(1)"),
                         f"{TOOL} failed: last line")

    def test_a_tool_with_blank_error_output_reports_its_exit_status(self):
        message = self.failure("print('  \\n\\t', file=sys.stderr); sys.exit(3)")
        self.assertTrue(message.startswith(f"{TOOL} failed: Command "), message)
        self.assertTrue(message.endswith("returned non-zero exit status 3."), message)
        self.assertNotIn("\n", message)

    def test_a_missing_tool_reports_the_os_error(self):
        with tempfile.TemporaryDirectory() as tmp:
            missing = str(pathlib.Path(tmp) / "arm-none-eabi-as")
            with self.assertRaises(firmware.Failure) as raised:
                firmware.run(missing)
        message = str(raised.exception)
        self.assertTrue(message.startswith("arm-none-eabi-as failed: [Errno 2]"), message)

    def test_a_working_tool_gives_its_output(self):
        self.assertEqual(firmware.run(sys.executable, "-c", "print('out')"), "out\n")


class MainTest(unittest.TestCase):
    def test_a_tool_failure_is_one_line_on_stderr_and_exit_code_1(self):
        with tempfile.TemporaryDirectory() as tmp:
            (pathlib.Path(tmp) / "firmware.s").write_text("")
            blank = pathlib.Path(tmp) / "as"
            blank.write_text(f"#!{sys.executable}\nimport sys\nprint(' ', file=sys.stderr)\nsys.exit(1)\n")
            blank.chmod(0o755)
            err = io.StringIO()
            with mock.patch.object(firmware, "BIN", str(pathlib.Path(tmp)) + "/"), \
                    mock.patch.object(sys, "argv", ["firmware.py", tmp]), contextlib.redirect_stderr(err):
                code = firmware.main()
        self.assertEqual(code, 1)
        lines = err.getvalue().splitlines()
        self.assertEqual(len(lines), 1, err.getvalue())
        self.assertTrue(lines[0].startswith("firmware.py: as failed: Command "), lines[0])


if __name__ == "__main__":
    unittest.main()
