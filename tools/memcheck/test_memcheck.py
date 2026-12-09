"""`./x memcheck`: a package that runs generated code left out, valgrind's options letting an error pass, a failed run
exiting 0, or the watchdog's limits lifted outside its runs would each pass something wrong silently
(tooling-guidelines.md)."""
import contextlib, importlib.machinery, importlib.util, io, json, os, pathlib, shutil, subprocess, sys, unittest
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))
import memcheck  # noqa: E402

WORK = ROOT / "target/test-memcheck"


def package(name, *deps):
    """A package of `cargo metadata`, its DEPS (name, kind)."""
    return {"name": name, "dependencies": [{"name": d, "kind": k} for d, k in deps]}


class DependentsTest(unittest.TestCase):
    def test_the_engine_and_its_dependents_are_in_and_no_other(self):
        metadata = {"packages": [package("sim-engine", ("sim", None)), package("sim"),
                                 package("isa", ("sim-engine", "dev")), package("model", ("isa", None)),
                                 package("tool", ("sim-engine", "build")), package("macros")]}
        self.assertEqual(memcheck.dependents(metadata), ["isa", "model", "sim-engine"])


@unittest.skipUnless(shutil.which("valgrind") and shutil.which("cc"), "needs valgrind and cc")
class ValgrindTest(unittest.TestCase):
    """The runner on a real valgrind: a read of freed memory exits nonzero, a clean program 0."""

    def setUp(self):
        shutil.rmtree(WORK, ignore_errors=True)
        WORK.mkdir(parents=True)
        self.addCleanup(shutil.rmtree, WORK, True)

    def exit_code(self, name, body):
        """The exit code of the C program NAME of the BODY of its `main` under the runner."""
        source, binary = WORK / f"{name}.c", WORK / name
        source.write_text("#include <stdlib.h>\nint main(void) { " + body + " }\n")
        subprocess.run(["cc", "-O0", "-g", "-o", binary, source], check=True, timeout=60)
        return subprocess.run([*memcheck.runner().split(), binary], stdin=subprocess.DEVNULL, capture_output=True,
                              timeout=120).returncode

    def test_an_invalid_read_exits_nonzero_and_a_clean_program_zero(self):
        self.assertEqual(self.exit_code("freed", "int *p = malloc(sizeof *p); p[0] = 0; free(p); return p[0];"), 99)
        self.assertEqual(self.exit_code("clean", "return 0;"), 0)


class SwitchTest(unittest.TestCase):
    def test_x_clears_the_switch_for_every_command(self):
        loader = importlib.machinery.SourceFileLoader("x_tool", str(ROOT / "x"))
        x = importlib.util.module_from_spec(importlib.util.spec_from_loader("x_tool", loader))
        loader.exec_module(x)
        with mock.patch.dict(os.environ, {memcheck.SWITCH: "1"}), mock.patch.object(sys, "argv", ["x", "--help"]), \
                contextlib.redirect_stdout(io.StringIO()):
            x.main()
            self.assertNotIn(memcheck.SWITCH, os.environ)


class ExitTest(unittest.TestCase):
    def test_a_failed_run_exits_with_nextests_code(self):
        metadata = json.dumps({"packages": [package("sim-engine")]})

        def run(argv, **kwargs):
            if argv[:2] == ["cargo", "metadata"]:
                return mock.Mock(stdout=metadata)
            self.assertEqual(kwargs["env"][memcheck.RUNNER], memcheck.runner())
            return mock.Mock(returncode=100)

        with mock.patch.object(memcheck.subprocess, "run", run):
            self.assertEqual(memcheck.main([]), 100)


if __name__ == "__main__":
    unittest.main()
