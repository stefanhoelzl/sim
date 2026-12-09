"""`./x memcheck`: a memcheck error, a failed test, or a hang counted as a pass, an ignored test run, or the watchdog's
limits lifted outside its runs would each pass something wrong silently (tooling-guidelines.md)."""
import contextlib, importlib.machinery, importlib.util, io, json, os, pathlib, shutil, subprocess, sys, time, unittest
from unittest import mock

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))
import memcheck  # noqa: E402

WORK = ROOT / "target/test-memcheck"
# valgrind's output with -q: a warning, then an error of two lines.
ERROR_LOG = """running 1 test
==4242== Warning: client switching stacks?  To suppress, use: --max-stackframe=137438953472 or greater
==4242== Invalid read of size 8
==4242==    at 0x4A2B3C: sim_engine::native::read (native.rs:120)
==4242==
==4242== Conditional jump or move depends on uninitialised value(s)
test stops::a ... ok
"""


def running(pid):
    """Whether the process PID exists and isn't a zombie."""
    try:
        return pathlib.Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()[0] != "Z"
    except FileNotFoundError:
        return False


def load_x():
    loader = importlib.machinery.SourceFileLoader("x_tool", str(ROOT / "x"))
    x = importlib.util.module_from_spec(importlib.util.spec_from_loader("x_tool", loader))
    loader.exec_module(x)
    return x


class SelectTest(unittest.TestCase):
    def test_ignored_tests_are_left_out(self):
        listing = "a::one: test\na::two: test\nbench: benchmark\n"
        self.assertEqual(memcheck.tests(listing, "a::two: test\n"), ["a::one"])

    def test_a_filter_selects_the_names_that_contain_it(self):
        names = ["stops::a", "kept::stops::b", "cuts::c"]
        self.assertEqual(memcheck.selected(names, ["stops::"]), ["stops::a", "kept::stops::b"])
        self.assertEqual(memcheck.selected(names, []), names)

    def test_the_arguments_are_packages_and_filters(self):
        self.assertEqual(memcheck.parse_args([]), ([], []))
        self.assertEqual(memcheck.parse_args(["-p", "sim", "stops::"]), (["sim"], ["stops::"]))
        self.assertIsNone(memcheck.parse_args(["-p"]))
        self.assertIsNone(memcheck.parse_args(["--jobs"]))


class UnsafeCratesTest(unittest.TestCase):
    """unsafe_crates on a workspace of its own below target/."""

    def setUp(self):
        shutil.rmtree(WORK, ignore_errors=True)
        self.addCleanup(shutil.rmtree, WORK, True)

    def workspace(self, level, crates):
        """A workspace whose `[workspace.lints.rust]` has `unsafe_code = LEVEL`, with CRATES {name: (its manifest's
        extra text, its src/lib.rs or {path: text} of its source files)}."""
        (WORK / "crates").mkdir(parents=True)
        (WORK / "Cargo.toml").write_text(f'[workspace]\nmembers = ["crates/*"]\nresolver = "2"\n\n'
                                         f'[workspace.lints.rust]\nunsafe_code = "{level}"\n')
        for name, (extra, files) in crates.items():
            (WORK / "crates" / name).mkdir(parents=True)
            (WORK / "crates" / name / "Cargo.toml").write_text(
                f'[package]\nname = "{name}"\nversion = "0.0.0"\nedition = "2024"\n{extra}')
            for path, text in ({"src/lib.rs": files} if isinstance(files, str) else files).items():
                (WORK / "crates" / name / path).parent.mkdir(parents=True, exist_ok=True)
                (WORK / "crates" / name / path).write_text(text)
        return memcheck.unsafe_crates(WORK)

    def test_a_crate_that_forbids_unsafe_is_left_out_and_any_other_is_in(self):
        inherits = "[lints]\nworkspace = true\n"
        crates = {"denies": (inherits, "#![deny(unsafe_code)]\n"),
                  "expects": (inherits, "//! a crate\n#[expect(unsafe_code)]\nfn f() {}\n"),
                  "root-forbids": (inherits, {"src/lib.rs": "//! a crate\n#![forbid(unsafe_code)]\n",
                                              "tests/t.rs": "// a test target's root doesn't count\n"}),
                  "lints-forbid": ('[lints.rust]\nunsafe_code = { level = "forbid" }\n', ""),
                  "says-forbid": (inherits, "// not #![forbid(unsafe_code)] here\n")}
        self.assertEqual(self.workspace("deny", crates), ["denies", "expects", "says-forbid"])

    def test_a_crate_is_left_out_only_where_each_of_its_roots_forbids_unsafe(self):
        forbids, allows = "#![forbid(unsafe_code)]\n", "fn main() {}\n"
        crates = {"main-allows": ("", {"src/lib.rs": forbids, "src/main.rs": allows}),
                  "both-forbid": ("", {"src/lib.rs": forbids, "src/main.rs": forbids + allows}),
                  "bin-allows": ("", {"src/lib.rs": forbids, "src/bin/tool.rs": allows})}
        self.assertEqual(self.workspace("deny", crates), ["bin-allows", "main-allows"])

    def test_a_workspace_that_forbids_unsafe_leaves_out_its_inheriting_crates(self):
        crates = {"inherits": ("[lints]\nworkspace = true\n", ""), "own": ("", "")}
        self.assertEqual(self.workspace("forbid", crates), ["own"])

    def test_this_repository_s_crates_with_unsafe_are_in(self):
        crates = memcheck.unsafe_crates(ROOT)
        self.assertIn("sim-engine", crates)
        self.assertNotIn("sim-model-cortex-m", crates)


class FirstErrorTest(unittest.TestCase):
    def test_the_first_error_is_valgrinds_first_block_past_its_warnings(self):
        self.assertEqual(memcheck.first_error(ERROR_LOG),
                         ["Invalid read of size 8", "   at 0x4A2B3C: sim_engine::native::read (native.rs:120)"])

    def test_without_a_valgrind_error_it_is_the_panic(self):
        log = "running 1 test\n\nthread 'a' panicked at src/a.rs:1:2:\nleft != right\nnote: run with\n"
        self.assertEqual(memcheck.first_error(log), ["thread 'a' panicked at src/a.rs:1:2:", "left != right"])


class RunTest(unittest.TestCase):
    """run_one on `sh -c SCRIPT` in place of valgrind."""

    def setUp(self):
        shutil.rmtree(WORK, ignore_errors=True)
        WORK.mkdir(parents=True)
        self.addCleanup(shutil.rmtree, WORK, True)

    def run_script(self, script, timeout=30):
        return memcheck.run_one(["sh", "-c", script], WORK, dict(os.environ), WORK / "t.log", timeout)

    def test_each_exit_has_its_outcome(self):
        self.assertEqual(self.run_script("echo ok"), ("pass", []))
        error = self.run_script(f"printf '%s' '{ERROR_LOG}' >&2; exit {memcheck.ERROR_EXIT}")
        self.assertEqual(error[0], "error")
        self.assertEqual(error[1][0], "Invalid read of size 8")
        self.assertEqual(self.run_script("echo \"thread 'a' panicked at x\"; exit 101")[0], "fail")
        self.assertEqual(self.run_script("echo 'test a ...'; kill -SEGV $$"),
                         ("signal", ["killed by SIGSEGV", "test a ..."]))
        self.assertEqual(self.run_script("kill -KILL $$"), ("signal", ["killed by SIGKILL"]))

    def test_a_hang_is_killed_with_its_children_at_the_timeout(self):
        pid_file = WORK / "child"
        kind, lines = self.run_script(f"sleep 60 & echo $! > {pid_file}; wait", timeout=1)
        self.assertEqual((kind, lines), ("timeout", ["timeout after 1 s"]))
        child, deadline = int(pid_file.read_text()), time.monotonic() + 5
        while running(child) and time.monotonic() < deadline:
            time.sleep(0.01)
        self.assertFalse(running(child), "the group's kill left the child running")


class BuildTest(unittest.TestCase):
    """run_build on `sh -c SCRIPT` in place of cargo."""

    def setUp(self):
        shutil.rmtree(WORK, ignore_errors=True)
        WORK.mkdir(parents=True)
        self.addCleanup(shutil.rmtree, WORK, True)

    def test_a_build_gives_its_exit_and_its_output(self):
        self.assertEqual(memcheck.run_build(["sh", "-c", "echo '{}'; exit 3"], dict(os.environ)), (3, "{}\n"))

    def test_a_hung_build_is_killed_with_its_children_at_the_timeout(self):
        pid_file = WORK / "child"
        with self.assertRaises(subprocess.TimeoutExpired):
            memcheck.run_build(["sh", "-c", f"sleep 60 & echo $! > {pid_file}; wait"], dict(os.environ), timeout=1)
        child, deadline = int(pid_file.read_text()), time.monotonic() + 5
        while running(child) and time.monotonic() < deadline:
            time.sleep(0.01)
        self.assertFalse(running(child), "the group's kill left the child running")


@unittest.skipUnless(shutil.which("valgrind") and shutil.which("cc"), "needs valgrind and cc")
class ValgrindTest(unittest.TestCase):
    """The command's options on a real valgrind: a read of freed memory is an error, and the program's own exit isn't."""

    def setUp(self):
        shutil.rmtree(WORK, ignore_errors=True)
        WORK.mkdir(parents=True)
        self.addCleanup(shutil.rmtree, WORK, True)

    def program(self, name, body):
        """The C program NAME of the BODY of its `main`, built in WORK."""
        source, binary = WORK / f"{name}.c", WORK / name
        source.write_text("#include <stdlib.h>\nint main(void) { " + body + " }\n")
        subprocess.run(["cc", "-O0", "-g", "-o", binary, source], check=True, timeout=60)
        return binary

    def run_program(self, binary):
        return memcheck.run_one(["valgrind", *memcheck.VALGRIND_OPTS, str(binary)], WORK, dict(os.environ),
                                WORK / f"{binary.name}.log", 120)

    def test_an_invalid_read_is_an_error(self):
        binary = self.program("freed", "int *p = malloc(sizeof *p); p[0] = 1; free(p); return p[0] == 1;")
        kind, lines = self.run_program(binary)
        self.assertEqual(kind, "error")
        self.assertEqual(lines[0], "Invalid read of size 4")

    def test_a_clean_program_passes_and_its_own_failure_fails(self):
        self.assertEqual(self.run_program(self.program("clean", "return 0;")), ("pass", []))
        self.assertEqual(self.run_program(self.program("fails", "return 101;"))[0], "fail")


class SwitchTest(unittest.TestCase):
    def test_x_clears_the_switch_for_every_command(self):
        x = load_x()
        with mock.patch.dict(os.environ, {memcheck.SWITCH: "1"}), mock.patch.object(sys, "argv", ["x", "--help"]), \
                contextlib.redirect_stdout(io.StringIO()):
            x.main()
            self.assertNotIn(memcheck.SWITCH, os.environ)

    def test_the_runs_set_the_switch_and_the_build_does_not(self):
        """main over two packages' `unit` targets, the build faked, run_one faked: the second's test has an error."""
        shutil.rmtree(WORK, ignore_errors=True)
        self.addCleanup(shutil.rmtree, WORK, True)
        builds, runs = [], {}

        def fake_build(argv, env):
            builds.append(env)
            return 0, artifacts({"sim-engine": "/t/unit-1", "sim": "/t/unit-2"})

        def fake_run_one(argv, cwd, env, log, timeout):
            runs[log.name] = env
            package = pathlib.Path(cwd).name
            self.assertEqual(argv, ["/usr/bin/valgrind", "-q", "--tool=memcheck", "--smc-check=all",
                                    "--error-exitcode=99", "--leak-check=no",
                                    {"sim-engine": "/t/unit-1", "sim": "/t/unit-2"}[package], "--exact", "stops::a",
                                    "--test-threads=1"])
            self.assertEqual(timeout, 300)
            return ("error", ["Invalid read of size 4"]) if package == "sim" else ("pass", [])

        out = io.StringIO()
        with mock.patch.dict(os.environ, {memcheck.SWITCH: "1", "CARGO_BUILD_JOBS": "2"}), \
                mock.patch.object(memcheck, "LOGS", WORK / "logs"), \
                mock.patch.object(memcheck, "run_build", fake_build), \
                mock.patch.object(memcheck, "listed", lambda exe: ["stops::a", "cuts::b"]), \
                mock.patch.object(memcheck, "run_one", fake_run_one), \
                mock.patch.object(memcheck.shutil, "which", lambda name: "/usr/bin/valgrind"), \
                mock.patch.object(memcheck, "ROOT", WORK.parent), \
                contextlib.redirect_stdout(out):
            self.assertEqual(memcheck.main(["-p", "sim-engine", "-p", "sim", "stops::"]), 1)
        self.assertEqual(len(builds), 1)
        self.assertNotIn(memcheck.SWITCH, builds[0])
        self.assertEqual(sorted(runs), ["sim-engine.unit.stops.a.log", "sim.unit.stops.a.log"])
        self.assertTrue(all(env[memcheck.SWITCH] == "1" for env in runs.values()))
        self.assertIn("ERROR sim unit stops::a\n  Invalid read of size 4\n", out.getvalue())


def artifacts(executables):
    """cargo's messages of the test binaries {package: executable}, each a target `unit` of a package in WORK."""
    lines = []
    for package, executable in executables.items():
        manifest = WORK / package / "Cargo.toml"
        manifest.parent.mkdir(parents=True, exist_ok=True)
        manifest.write_text(f'[package]\nname = "{package}"\n')
        lines.append(json.dumps({"reason": "compiler-artifact", "profile": {"test": True}, "executable": executable,
                                 "target": {"name": "unit"}, "manifest_path": str(manifest)}))
    return "\n".join([*lines, '{"reason":"build-finished","success":true}']) + "\n"


if __name__ == "__main__":
    unittest.main()
