"""`./x gate` (tools/gate/gate.py): the summary and the exit code, the frame's edge cases, what each statement runs. The stages run on
temporary git repositories with their commands recorded; the checks with a real side (a broken link) run for real."""
import contextlib, io, json, os, pathlib, subprocess, sys, tempfile, textwrap, types, unittest
from unittest import mock

import cgprofile, docs, gate

GB_BLOCK = 10**9  # a block size of one GB, for os.statvfs stand-ins
NEXTEST_FIXTURES = pathlib.Path(__file__).resolve().parent / "testdata/nextest"  # copies of the two nextest configs


def git(cwd, *args):
    return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false", *args],
                          cwd=cwd, check=True, capture_output=True, text=True, timeout=60).stdout.strip()


class RepoCase(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = pathlib.Path(tmp.name) / "repo"
        self.root.mkdir()
        git(self.root, "init", "-q", "-b", "main")
        (self.root / ".gitignore").write_text("target/\n")
        (self.root / "a.md").write_text("a\n")
        git(self.root, "add", "-A")
        git(self.root, "commit", "-q", "-m", "start")
        git(self.root, "update-ref", "refs/remotes/origin/main", "HEAD")
        self.logs = self.root / "target/gate-logs"
        self.logs.mkdir(parents=True)
        self.log = self.logs / "stage.log"
        self.log.touch()
        for name, value in (("ROOT", self.root), ("LOGS", self.logs), ("SUMMARY", self.root / "target/gate-summary.txt"),
                            ("TARGET", self.root / "target")):
            patcher = mock.patch.object(gate, name, value)
            patcher.start()
            self.addCleanup(patcher.stop)

    def change(self, path, text="changed\n", commit=True):
        (self.root / path).parent.mkdir(parents=True, exist_ok=True)
        (self.root / path).write_text(text)
        if commit:
            git(self.root, "add", "-A")
            git(self.root, "commit", "-q", "--allow-empty", "-m", path)

    def nextest_configs(self):
        """The fixture copies of both workspaces' nextest configs, uncommitted."""
        for workspace, fixture in (("", "root.toml"), (gate.FW, "fw.toml")):
            self.change(gate.crate_groups.nextest_config(workspace), (NEXTEST_FIXTURES / fixture).read_text(), commit=False)

    def fw_workspace(self, *members, binaries=("fw", "fw-target-test"), host_binaries=()):
        """The firmware workspace hardware/fw/ with MEMBERS (crate names, each in a directory of its name), and a
        crate-groups.toml whose group fw-binaries names BINARIES and fw-host-binaries HOST_BINARIES, uncommitted."""
        self.change("hardware/fw/Cargo.toml", f"[workspace]\nmembers = {list(members)!r}\n".replace("'", '"'), commit=False)
        for member in members:
            self.change(f"hardware/fw/{member}/Cargo.toml", f'[package]\nname = "{member}"\n', commit=False)
        groups = "".join(f'[groups.{name}]\nworkspace = "hardware/fw"\ncrates = {list(crates)!r}\n'.replace("'", '"')
                         for name, crates in (("fw-binaries", binaries), ("fw-host-binaries", host_binaries)))
        self.change(gate.crate_groups.GROUPS_FILE, groups, commit=False)

    def run_gate(self, checks=None):
        """(exit code, stdout, summary lines) of gate.main at the milestone tier with CHECKS as the registry, on a disk
        with room."""
        out = io.StringIO()
        room = types.SimpleNamespace(f_bavail=10**12 // 4096, f_frsize=4096)
        with mock.patch.object(gate, "checks", return_value=checks or self.passing()), \
                mock.patch("os.statvfs", return_value=room), contextlib.redirect_stdout(out):
            code = gate.main(["--tier", "milestone"])
        return code, out.getvalue(), gate.SUMMARY.read_text().splitlines() if gate.SUMMARY.exists() else None

    @staticmethod
    def check(statement, name, run):
        """A check of statement STATEMENT named NAME that covers every change with RUN, called with its log file."""
        return types.SimpleNamespace(statement=statement, name=name, covers=lambda _tier, _change: run)

    @classmethod
    def passing(cls, fail=(), raises=(), ran=None):
        def run(number):
            def fn(_log):
                if ran is not None:
                    ran.append(number)
                if number in raises:
                    raise ValueError("no such thing")
                return number not in fail, f"detail of {number}" if number in fail else ""
            return fn
        return [cls.check(number, name, run(number)) for number, name in ((1, "one"), (6, "six"), (9, "nine"))]


class SummaryTest(RepoCase):
    def test_all_pass(self):
        self.change("tools/x.py")
        code, out, summary = self.run_gate()
        self.assertEqual(code, 0)
        self.assertEqual(summary[0], f"commit {git(self.root, 'rev-parse', 'HEAD')}")
        self.assertEqual(summary[1], "tree clean")
        self.assertRegex(summary[2], r"^ 1 one +pass +\d+ s$")
        self.assertRegex(summary[-1], r"^gate pass \d+ s$")
        self.assertTrue(out.endswith(gate.SUMMARY.read_text()), "the summary is printed last")

    def test_a_failing_check_shows_in_the_summary_and_the_exit_code(self):
        self.change("tools/x.py")
        ran = []
        code, _, summary = self.run_gate(self.passing(fail=[6], ran=ran))
        self.assertEqual(code, 1)
        self.assertRegex(summary[3], r"^ 6 six +fail +\d+ s  detail of 6$")
        self.assertRegex(summary[-1], r"^gate fail ")
        self.assertEqual(ran, [1, 6, 9], "every check runs, whatever failed before it")

    def test_a_skipped_check_shows_its_reason(self):
        skipped = types.SimpleNamespace(statement=3, name="three", covers=lambda _t, _c: gate.change.Skip("no workspace"))
        _, _, summary = self.run_gate([skipped])
        self.assertEqual(summary[2], " 3 three        skipped: no workspace")

    def test_an_exception_in_a_check_fails_it_and_the_rest_run(self):
        self.change("tools/x.py")
        ran = []
        code, _, summary = self.run_gate(self.passing(raises=[1], ran=ran))
        self.assertEqual((code, ran), (1, [1, 6, 9]))
        self.assertRegex(summary[2], r"^ 1 one +fail +\d+ s  ValueError: no such thing$")
        self.assertIn("Traceback", (self.logs / "01-one.log").read_text())

    def test_a_dirty_tree_is_named_and_the_commit_recorded(self):
        self.change("tools/x.py")
        head = git(self.root, "rev-parse", "HEAD")
        self.change("tools/x.py", "uncommitted\n", commit=False)
        _, _, summary = self.run_gate()
        self.assertEqual(summary[:2], [f"commit {head}", "tree dirty"])
        self.change("tools/x.py")
        (self.root / "untracked.txt").write_text("")
        self.assertEqual(self.run_gate()[2][1], "tree dirty")

    def test_a_tree_gone_dirty_during_the_run_is_dirty(self):
        def dirties(_log):
            (self.root / "made-by-a-check.txt").write_text("")
            return True, ""

        self.change("tools/x.py")
        self.assertEqual(self.run_gate([self.check(1, "one", dirties)])[2][1], "tree dirty")

    def test_a_commit_during_the_run_is_dirty(self):
        def commits(_log):
            self.change("tools/y.py")
            return True, ""

        self.change("tools/x.py")
        head = git(self.root, "rev-parse", "HEAD")
        self.assertEqual(self.run_gate([self.check(1, "one", commits)])[2][:2], [f"commit {head}", "tree dirty"])

    def test_a_run_that_dies_leaves_no_old_summary(self):
        self.run_gate()
        self.assertTrue(gate.SUMMARY.exists())
        with mock.patch.object(gate.change.Change, "compute", side_effect=KeyboardInterrupt), \
                self.assertRaises(KeyboardInterrupt):
            gate.main(["--tier", "milestone"])
        self.assertFalse(gate.SUMMARY.exists())


class FrameEdgeTest(RepoCase):
    """What the frame does where test_frame.py's repository has no case: no origin/main, a target directory not made yet,
    and a git command that fails."""

    def test_no_origin_main_is_a_one_line_error(self):
        git(self.root, "update-ref", "-d", "refs/remotes/origin/main")
        with self.assertRaisesRegex(SystemExit, r"^gate: no merge base of HEAD with origin/main$"), \
                mock.patch.object(gate, "checks") as checks:
            gate.main(["--tier", "milestone"])
        checks.assert_not_called()

    def test_the_free_space_is_read_where_the_target_will_be(self):
        room = types.SimpleNamespace(f_bavail=7, f_frsize=GB_BLOCK)
        with mock.patch("os.statvfs", return_value=room) as statvfs:
            self.assertEqual(gate.free_gb(self.root / "target/not/yet"), 7)
        statvfs.assert_called_once_with(self.root / "target")

    def test_a_file_only_touched_is_no_change(self):
        start = git(self.root, "rev-parse", "HEAD")
        stat = (self.root / "a.md").stat()
        os.utime(self.root / "a.md", ns=(stat.st_atime_ns + 10**10, stat.st_mtime_ns + 10**10))
        self.assertEqual(gate.change.Change.compute(self.root, start).paths, ())

    def test_a_failing_git_command_fails_the_gate_in_one_line_before_any_check(self):
        with mock.patch.object(gate.change, "changed_paths", side_effect=gate.change.GitError("git diff-tree failed: exit 128")), \
                mock.patch.object(gate, "checks") as checks, \
                self.assertRaisesRegex(SystemExit, r"^gate: git diff-tree failed: exit 128$"):
            gate.main(["--tier", "milestone"])
        checks.assert_not_called()

    def test_a_git_timeout_is_a_git_error(self):
        with mock.patch.object(gate.change.subprocess, "run", side_effect=subprocess.TimeoutExpired("git", 1)), \
                self.assertRaisesRegex(gate.change.GitError, r"^git merge-base: timeout after \d+ s$"):
            gate.change.default_base(self.root)

    def main_on_room(self, *argv):
        """gate.main(ARGV) on a disk with room."""
        room = types.SimpleNamespace(f_bavail=10**12 // 4096, f_frsize=4096)
        with mock.patch("os.statvfs", return_value=room), contextlib.redirect_stdout(io.StringIO()):
            return gate.main(list(argv))

    def test_the_gates_own_git_commands_fail_in_one_line(self):
        real = gate.change.git
        for failing in ("rev-parse", "status"):
            def fake(root, *args, failing=failing):
                return (128, "") if args[0] == failing and args[1:2] != ("--verify",) else real(root, *args)

            with self.subTest(failing=failing), mock.patch.object(gate.change, "git", side_effect=fake), \
                    mock.patch.object(gate, "checks", return_value=[]), \
                    self.assertRaisesRegex(SystemExit, rf"^gate: git {failing} failed: exit 128$"):
                self.main_on_room("--tier", "milestone")
            self.assertFalse(gate.SUMMARY.exists())

    def test_a_git_command_failing_after_the_checks_fails_in_one_line(self):
        real, calls = gate.change.git, []

        def fake(root, *args):
            calls.append(args[0])
            return (128, "") if calls.count("status") == 2 and args[0] == "status" else real(root, *args)

        ran = []
        with mock.patch.object(gate.change, "git", side_effect=fake), \
                mock.patch.object(gate, "checks", return_value=self.passing(ran=ran)), \
                self.assertRaisesRegex(SystemExit, r"^gate: git status failed: exit 128$"):
            self.main_on_room("--tier", "milestone")
        self.assertEqual(ran, [1, 6, 9])
        self.assertFalse(gate.SUMMARY.exists())

    def test_a_missing_git_binary_is_a_one_line_error(self):
        with mock.patch.object(gate.change.subprocess, "run", side_effect=FileNotFoundError(2, "No such file or directory")), \
                mock.patch.object(gate, "checks") as checks, \
                self.assertRaisesRegex(SystemExit, r"^gate: git merge-base: No such file or directory$"):
            self.main_on_room("--tier", "milestone")
        checks.assert_not_called()

    def test_a_logs_directory_that_cant_be_made_is_a_one_line_error(self):
        logs = self.root / "a.md" / "logs"
        with mock.patch.object(gate, "LOGS", logs), mock.patch.object(gate, "checks") as checks, \
                self.assertRaisesRegex(SystemExit, rf"^gate: {logs}: Not a directory$"):
            self.main_on_room("--tier", "milestone")
        checks.assert_not_called()

    def test_an_exception_in_covers_fails_that_check_and_the_rest_run(self):
        def covers(_tier, _change):
            raise KeyError("no such crate")

        ran = []
        broken = types.SimpleNamespace(statement=2, name="two", covers=covers)
        code, _, summary = self.run_gate([broken, *self.passing(ran=ran)])
        self.assertEqual((code, ran), (1, [1, 6, 9]))
        self.assertRegex(summary[2], r"^ 2 two +fail +\d+ s  KeyError: 'no such crate'$")
        self.assertIn("Traceback", (self.logs / "02-two.log").read_text())

    def test_a_check_module_that_fails_to_load_is_a_failing_check(self):
        checks_dir = self.root.parent / "checks"
        checks_dir.mkdir()
        (checks_dir / "a_broken.py").write_text("1 / 0\n")
        (checks_dir / "b_empty.py").write_text("")
        (checks_dir / "c_good.py").write_text(
            "import types\nCHECKS = [types.SimpleNamespace(statement=1, name='one', covers=lambda t, c: lambda log: (True, ''))]\n")
        with mock.patch.object(gate, "CHECKS_DIR", checks_dir):
            self.assertEqual(self.main_on_room("--tier", "milestone"), 1)
        summary = gate.SUMMARY.read_text().splitlines()
        self.assertRegex(summary[2], r"^ 0 a_broken +fail +\d+ s  ZeroDivisionError: division by zero$")
        self.assertRegex(summary[3], r"^ 0 b_empty +fail +\d+ s  AttributeError: .*CHECKS")
        self.assertRegex(summary[4], r"^ 1 one +pass\b")

    def test_a_check_item_without_what_the_frame_reads_fails_its_module(self):
        checks_dir = self.root.parent / "checks"
        checks_dir.mkdir()
        (checks_dir / "bad.py").write_text(
            "import types\nCHECKS = [types.SimpleNamespace(statement=1, name='one', covers=lambda t, c: None), object()]\n")
        with mock.patch.object(gate, "CHECKS_DIR", checks_dir):
            self.assertEqual([(c.statement, c.name) for c in gate.checks()], [(0, "bad")])
            self.assertEqual(self.main_on_room("--tier", "milestone"), 1)
        self.assertRegex(gate.SUMMARY.read_text().splitlines()[2],
                         r"^ 0 bad +fail +\d+ s  TypeError: CHECKS\[1\] needs an int statement, a str name, and a callable covers$")
        for missing in ("statement", "name", "covers"):
            item = types.SimpleNamespace(statement=1, name="one", covers=lambda t, c: None)
            delattr(item, missing)
            with self.subTest(missing=missing), self.assertRaises(TypeError):
                gate.valid(0, item)

    def test_a_log_that_cant_be_written_fails_its_check_and_the_rest_run(self):
        (self.logs / "01-one.log").mkdir()
        ran = []
        code, _, summary = self.run_gate(self.passing(ran=ran))
        self.assertEqual((code, ran), (1, [6, 9]))
        self.assertRegex(summary[2], r"^ 1 one +fail +\d+ s  IsADirectoryError: .*\(log not written: Is a directory\)$")
        self.assertRegex(summary[3], r"^ 6 six +pass\b")

    def test_the_summary_is_written_through_a_rename(self):
        replaced = []
        real = os.replace

        def replace(src, dst):
            replaced.append((pathlib.Path(src), pathlib.Path(dst), pathlib.Path(src).read_text()))
            real(src, dst)

        with mock.patch.object(gate.os, "replace", side_effect=replace):
            self.run_gate()
        self.assertEqual([(s.name, d) for s, d, _ in replaced], [("gate-summary.txt.tmp", gate.SUMMARY)])
        self.assertEqual(replaced[0][2], gate.SUMMARY.read_text())
        self.assertFalse((self.logs.parent / "gate-summary.txt.tmp").exists())

    def test_a_summary_that_cant_be_written_is_a_one_line_error(self):
        full = OSError(28, "No space left on device", str(gate.SUMMARY))
        with mock.patch.object(gate.os, "replace", side_effect=full), \
                self.assertRaisesRegex(SystemExit, rf"^gate: {gate.SUMMARY}: No space left on device$"):
            self.run_gate()
        self.assertFalse(gate.SUMMARY.exists())

    def test_a_closed_stdout_pipe_ends_the_output_quietly_and_the_run_goes_on(self):
        checks_dir = self.root.parent / "checks"
        checks_dir.mkdir()
        (checks_dir / "one.py").write_text(
            "import types\nCHECKS = [types.SimpleNamespace(statement=1, name='one', covers=lambda t, c: lambda log: (True, ''))]\n")
        script = textwrap.dedent(f"""
            import pathlib, sys, types
            from unittest import mock
            sys.path.insert(0, {str(pathlib.Path(gate.__file__).parent)!r})
            import gate
            root = pathlib.Path({str(self.root)!r})
            room = types.SimpleNamespace(f_bavail=10**12 // 4096, f_frsize=4096)
            with mock.patch.object(gate, "ROOT", root), mock.patch.object(gate, "LOGS", root / "target/gate-logs"), \\
                    mock.patch.object(gate, "SUMMARY", root / "target/gate-summary.txt"), \\
                    mock.patch.object(gate, "TARGET", root / "target"), \\
                    mock.patch.object(gate, "CHECKS_DIR", pathlib.Path({str(checks_dir)!r})), \\
                    mock.patch("os.statvfs", return_value=room):
                code = gate.main(["--tier", "milestone"])
            sys.exit(code)
            """)
        read, write = os.pipe()
        os.close(read)  # no reader: every write to stdout is a broken pipe
        try:
            r = subprocess.run([sys.executable, "-I", "-c", script], stdin=subprocess.DEVNULL, stdout=write,
                               stderr=subprocess.PIPE, text=True, timeout=120)
        finally:
            os.close(write)
        self.assertEqual((r.returncode, r.stderr), (0, ""))
        self.assertRegex(gate.SUMMARY.read_text().splitlines()[2], r"^ 1 one +pass\b")

    def test_a_wrong_argument_leaves_the_old_summary(self):
        gate.SUMMARY.write_text("old\n")
        with self.assertRaisesRegex(SystemExit, r"^gate: .*--tier"):
            gate.main([])
        self.assertEqual(gate.SUMMARY.read_text(), "old\n")

    def test_a_failing_git_command_is_a_one_line_error(self):
        with self.assertRaisesRegex(gate.change.GitError, r"^git diff-tree failed: exit \d+$"):
            gate.change.checked_git(self.root, "diff-tree", "no-such-tree")


class RootStatement2Case(RepoCase):
    """Statement 2 in the root workspace only: the firmware workspace's part passes (FwTest checks it)."""

    def setUp(self):
        super().setUp()
        self.nextest_configs()
        patch = mock.patch.object(gate, "fw_tests", return_value=(True, ""))
        patch.start()
        self.addCleanup(patch.stop)


class ToolTestsTest(RootStatement2Case):
    def stage_calls(self, paths):
        calls = []

        def run(_log, argv, env=None):
            calls.append([str(a) for a in argv])
            return 0

        self.change("tools/a/test_one.py", "")
        self.change("tools/b/test_two.py", "")
        self.change("tools/b/testdata/test_fixture.py", "")
        with mock.patch.object(gate, "run", run):
            ok, detail = gate.tests(self.log, paths)
        self.assertTrue(ok)
        return calls, detail

    def test_every_path_runs_them(self):
        """A tool test reads live files outside tools/ too (`crates/*/clippy.toml`, sim-periph sources, board files)."""
        for paths in (["tools/gate/gate.py"], ["x"], ["corpus/build.py"], [".vale.ini"], ["styles/Sim/Rule.yml"],
                      ["styles/config/vocabularies/a/accept.txt"], ["deny.toml"], ["clippy.toml"], [".config/nextest.toml"],
                      ["crates/x/src/a.rs"], ["crates/x/src/a.rs", "docs/a.md"], ["crates/sim-periph/clippy.toml"], None):
            calls, detail = self.stage_calls(paths)
            self.assertEqual(detail, "", paths)
            discover = [c for c in calls if "discover" in c]
            self.assertEqual([c[c.index("-s") + 1] for c in discover], [str(self.root / "tools/a"), str(self.root / "tools/b")],
                             paths)

    def test_an_emptied_filter_fails_the_statement(self):
        calls, _ = self.stage_calls(["crates/x/src/a.rs"])
        calls = [c for c in calls if "nextest" in c]
        self.assertEqual(len(calls), 2)
        for call in calls:
            self.assertIn("--no-tests=fail", call)
            self.assertNotIn("--no-tests=pass", call)

    def test_rust_tests_of_the_statement_run_each_profile(self):
        calls, _ = self.stage_calls(["crates/x/src/a.rs"])
        self.assertEqual([c[c.index("-P") + 1] for c in calls if "nextest" in c], ["props", "compile"])


def write_junit(path, **cases):
    """A nextest JUnit report at PATH: test name -> (seconds, the `type` of its <failure>, or None when it passed)."""
    body = "".join(f'<testcase name="{name}" classname="crate::bin" time="{seconds}">'
                   + (f'<failure type="{failure}"/>' if failure else "") + "</testcase>"
                   for name, (seconds, failure) in cases.items())
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(f'<testsuites><testsuite name="crate::bin">{body}</testsuite></testsuites>')


class RetryTest(RootStatement2Case):
    """A test nextest terminated for its time limit gets one retry, by itself."""

    ARGV = ["cargo", "nextest", "run", "-P", "p"]

    def retry(self, *reports):
        """(ok, detail) and the argvs of nextest_with_retry; REPORTS: per run (exit code, junit cases, or None for no report)."""
        junit, calls, left = self.root / "target/junit.xml", [], list(reports)

        def run(_log, argv, env=None):
            calls.append([str(a) for a in argv])
            self.assertFalse(junit.exists(), "no report of an earlier run is left to read")
            code, cases = left.pop(0)
            if cases is not None:
                write_junit(junit, **cases)
            return code

        with mock.patch.object(gate, "run", run):
            result = gate.nextest_with_retry(self.log, self.ARGV, junit)
        self.assertEqual(left, [])
        return result, calls

    TIMED_OUT = {"slow": (10.0, "test timeout"), "fine": (1.0, None)}

    def test_a_pass_runs_once(self):
        result, calls = self.retry((0, {"fine": (1.0, None)}))
        self.assertEqual((result, calls), ((True, ""), [self.ARGV]))

    def test_a_timeout_that_passes_alone_passes_and_names_the_test_and_both_times(self):
        result, calls = self.retry((100, self.TIMED_OUT), (0, {"slow": (2.5, None)}))
        self.assertEqual(result, (True, "retried after timeout: slow (10.0 s, retry 2.5 s)"))
        self.assertEqual(calls[1], [*self.ARGV, "--test-threads", "1", "slow", "--", "--exact"])

    def test_a_second_timeout_fails(self):
        result, calls = self.retry((100, self.TIMED_OUT), (100, {"slow": (10.0, "test timeout")}))
        self.assertFalse(result[0])
        self.assertEqual(len(calls), 2)

    def test_a_wrong_result_never_retries(self):
        result, calls = self.retry((100, {"bad": (1.0, "test failure")}))
        self.assertFalse(result[0])
        self.assertEqual(calls, [self.ARGV])

    def test_a_wrong_result_beside_a_timeout_never_retries(self):
        result, calls = self.retry((100, {**self.TIMED_OUT, "bad": (1.0, "test failure")}))
        self.assertFalse(result[0])
        self.assertEqual(calls, [self.ARGV])

    def test_a_failure_without_a_report_never_retries(self):
        result, calls = self.retry((101, None))
        self.assertFalse(result[0])
        self.assertEqual(calls, [self.ARGV])

    def test_a_retry_that_ran_no_such_test_fails(self):
        result, _ = self.retry((100, self.TIMED_OUT), (0, {}))
        self.assertEqual(result, (False, "the retry did not run: slow"))
        result, _ = self.retry((100, self.TIMED_OUT), (0, None))
        self.assertEqual(result, (False, "the retry did not run: slow"))

    def test_the_property_run_retries_and_keeps_the_note(self):
        junit = self.root / "target/nextest/props/junit.xml"
        calls = []

        def run(_log, argv, env=None):
            argv = [str(a) for a in argv]
            calls.append(argv)
            if "props" not in argv:
                return 0
            if "--exact" in argv:
                write_junit(junit, slow=(2.0, None))
                return 0
            write_junit(junit, slow=(180.0, "test timeout"))
            return 100

        with mock.patch.object(gate, "run", run):
            ok, detail = gate.tests(self.log, ["crates/x/src/a.rs"])
        self.assertTrue(ok)
        self.assertEqual(detail, "retried after timeout: slow (180.0 s, retry 2.0 s)")
        self.assertIn("--no-fail-fast", calls[0], "a timeout must not cancel the rest of the class")
        self.assertIn("--exact", calls[1])

    def test_a_property_failure_fails_the_statement_and_the_rest_still_run(self):
        calls = []

        def run(_log, argv, env=None):
            calls.append([str(a) for a in argv])
            return 1 if "props" in calls[-1] else 0

        with mock.patch.object(gate, "run", run):
            ok, _ = gate.tests(self.log, ["crates/x/src/a.rs"])
        self.assertFalse(ok)
        self.assertEqual([c[c.index("-P") + 1] for c in calls], ["props", "compile"])

    def test_a_compile_failure_fails_the_statement_and_gets_no_retry(self):
        calls = []

        def run(_log, argv, env=None):
            calls.append([str(a) for a in argv])
            return 1 if "compile" in calls[-1] else 0

        with mock.patch.object(gate, "run", run):
            self.assertEqual(gate.tests(self.log, ["crates/x/src/a.rs"]), (False, "exit 1"))
        self.assertEqual(len(calls), 2)

    def test_the_compile_run_retries_a_timeout_and_keeps_both_notes(self):
        reports = {"props": self.root / "target/nextest/props/junit.xml", "compile": self.root / "target/nextest/compile/junit.xml"}
        calls = []

        def run(_log, argv, env=None):
            argv = [str(a) for a in argv]
            calls.append(argv)
            profile = argv[argv.index("-P") + 1]
            if "--exact" in argv:
                write_junit(reports[profile], **{f"slow_{profile}": (2.0, None)})
                return 0
            write_junit(reports[profile], **{f"slow_{profile}": (180.0, "test timeout")})
            return 100

        with mock.patch.object(gate, "run", run):
            ok, detail = gate.tests(self.log, ["crates/x/src/a.rs"])
        self.assertTrue(ok)
        self.assertEqual(detail, "retried after timeout: slow_props (180.0 s, retry 2.0 s); "
                                 "retried after timeout: slow_compile (180.0 s, retry 2.0 s)")
        self.assertIn("--no-fail-fast", calls[2], "a timeout must not cancel the rest of the class")
        self.assertIn("--exact", calls[3])

    def test_a_compile_timeout_that_times_out_again_fails_and_the_tools_still_run(self):
        junit, calls = self.root / "target/nextest/compile/junit.xml", []

        def run(_log, argv, env=None):
            calls.append([str(a) for a in argv])
            if "compile" not in calls[-1]:
                return 0
            write_junit(junit, slow=(180.0, "test timeout"))
            return 100

        self.change("tools/a/test_one.py", "")
        with mock.patch.object(gate, "run", run):
            ok, _ = gate.tests(self.log, ["tools/a/test_one.py"])
        self.assertFalse(ok)
        self.assertTrue(any("discover" in c for c in calls))

    def test_junit_outcomes(self):
        path = self.root / "target/r.xml"
        self.assertEqual(gate.junit_outcomes(path), ({}, set(), []))
        write_junit(path, a=(1.5, None), b=(2.0, "test timeout"), c=(3.0, "test failure"))
        key = lambda name: ("crate::bin", name)  # noqa: E731
        self.assertEqual(gate.junit_outcomes(path), ({key("a"): 1.5, key("b"): 2.0, key("c"): 3.0}, {key("b")}, [key("c")]))


class CommandsTest(RepoCase):
    def test_a_failure_does_not_stop_the_next_command_and_the_first_error_is_kept(self):
        marker = self.root / "second"
        ok, detail = gate.commands(self.log, ["sh", "-c", "echo 'error: first'; exit 3"], ["sh", "-c", f"touch {marker}; echo 'error: two'; exit 1"])
        self.assertEqual((ok, detail), (False, "error: first"))
        self.assertTrue(marker.exists())
        self.assertIn("$ sh -c", self.log.read_text())

    def test_a_timeout_fails(self):
        with mock.patch.object(gate, "COMMAND_TIMEOUT", 0.2):
            self.assertEqual(gate.run(self.log, ["sleep", "5"]), 124)
        self.assertIn("timeout after", self.log.read_text())

    def test_no_output_names_the_exit_code(self):
        self.assertEqual(gate.commands(self.log, ["sh", "-c", "exit 7"]), (False, "exit 7"))

    def test_the_last_output_line_of_a_failure_is_its_detail_not_the_echo(self):
        self.assertEqual(gate.commands(self.log, ["sh", "-c", "echo first\necho last\nexit 1"]), (False, "last"))

    def test_a_multi_line_command_that_prints_nothing_names_the_exit_code(self):
        self.assertEqual(gate.commands(self.log, ["sh", "-c", ": café\nexit 4"]), (False, "exit 4"))

    def test_combine(self):
        self.assertEqual(gate.combine((True, ""), (True, "note")), (True, "note"))
        self.assertEqual(gate.combine((False, "a"), (False, "b"), (True, "")), (False, "a"))


class FirmwareTest(RepoCase):
    """Statement 3: the corpus is built when missing, and a failed build fails the gate."""

    def stage(self, missing, build_code=0):
        calls = []

        def run(_log, argv, env=None):
            calls.append([str(a) for a in argv])
            return build_code

        ok_check = (True, "", "")
        with mock.patch.object(gate, "corpus_missing", side_effect=missing), mock.patch.object(gate, "run", run), \
                mock.patch.object(gate, "corpus_rejected", return_value=ok_check), \
                mock.patch.object(gate, "corpus_load", return_value=ok_check) as load, \
                mock.patch.object(gate, "embench_verify", return_value=ok_check), \
                mock.patch.object(gate, "l4_run", return_value=(False, "l4 failed", "")):
            result = gate.firmware(self.log, [])
        return result, [c for c in calls if any("corpus/build.py" in a for a in c)], load.called

    def test_corpus_present_runs_without_a_build(self):
        result, builds, loaded = self.stage([[]])
        self.assertEqual((result, builds, loaded), ((False, "l4 failed"), [], True))

    def test_corpus_missing_triggers_a_build(self):
        result, builds, loaded = self.stage([["zephyr"], []])
        self.assertEqual(len(builds), 1)
        self.assertTrue(loaded)
        self.assertEqual(result, (False, "l4 failed"), "the firmware then runs")

    def test_a_failed_build_fails_the_statement(self):
        result, builds, loaded = self.stage([["zephyr"], ["zephyr"]], build_code=1)
        self.assertFalse(result[0])
        self.assertRegex(result[1], r"^corpus build failed: ")
        self.assertEqual((len(builds), loaded), (1, False))

    def test_a_build_that_leaves_a_suite_out_fails_the_statement(self):
        result, _, _ = self.stage([["zephyr"], ["zephyr"]])
        self.assertEqual(result, (False, "corpus build failed: zephyr"))

    def suite_toml(self, expected=""):
        self.change("corpus/suites.toml", f'[[suite]]\nname = "s"\n{expected}')

    def manifest(self, tests, failures):
        d = self.root / "corpus-s"
        d.mkdir(exist_ok=True)
        (d / "manifest.json").write_text(json.dumps({"tests": tests, "build_failures": failures}))
        return mock.patch.object(gate, "corpus_dirs", return_value={"s": str(d)})

    FAILED = {"name": "t", "reason": "crate download failed"}

    def test_a_listed_build_failure_fails_the_statement(self):
        self.suite_toml()
        with self.manifest([{"elf": "a.elf"}], [self.FAILED]):
            ok, detail, text = gate.corpus_rejected()
        line = f"s: t: crate download failed (cached in {self.root / 'corpus-s'}: remove it to build again)"
        self.assertEqual((ok, detail), (False, line))
        self.assertIn(line, text)

    def test_a_suite_with_no_elf_fails_the_statement(self):
        self.suite_toml()
        with self.manifest([], []):
            self.assertEqual(gate.corpus_rejected()[:2],
                             (False, f"s: no ELF built (cached in {self.root / 'corpus-s'}: remove it to build again)"))

    def test_an_expected_failure_with_a_reason_passes(self):
        self.suite_toml('expected_failures = [{ name = "t", reason = "needs a board we do not model" }]\n')
        with self.manifest([{"elf": "a.elf"}], [self.FAILED]):
            self.assertEqual(gate.corpus_rejected(), (True, "", "no unexpected build failure"))

    def test_an_expected_failure_without_a_reason_does_not_count(self):
        self.suite_toml('expected_failures = [{ name = "t" }]\n')
        with self.manifest([{"elf": "a.elf"}], [self.FAILED]):
            self.assertFalse(gate.corpus_rejected()[0])

    def test_the_stage_fails_on_a_rejected_corpus_and_still_runs_the_rest(self):
        with mock.patch.object(gate, "corpus_missing", return_value=[]), \
                mock.patch.object(gate, "corpus_rejected", return_value=(False, "s: no ELF built", "s: no ELF built")), \
                mock.patch.object(gate, "corpus_load", return_value=(True, "", "")) as load, \
                mock.patch.object(gate, "embench_verify", return_value=(True, "", "")), \
                mock.patch.object(gate, "l4_run", return_value=(True, "", "")):
            self.assertEqual(gate.firmware(self.log, []), (False, "s: no ELF built"))
        self.assertTrue(load.called)

    def test_corpus_missing_reads_the_manifests(self):
        built = self.root / "built"
        built.mkdir()
        (built / "manifest.json").write_text("{}")
        with mock.patch.object(gate, "corpus_dirs", return_value={"a": str(built), "b": str(self.root / "none")}):
            self.assertEqual(gate.corpus_missing(), ["b"])

    def test_expected_image_and_mismatches(self):
        test = {"entry": "0x10", "load_segments": [
            {"paddr": "0x20", "vaddr": "0x20", "filesz": 4, "memsz": 8}, {"paddr": "0x08", "vaddr": "0x30", "filesz": 2, "memsz": 9},
            {"paddr": "0x40", "vaddr": "0x50", "filesz": 0, "memsz": 9}]}
        image = gate.expected_image(test)
        self.assertEqual(image, {"entry": 16, "segments": [{"paddr": 8, "filesz": 2, "size": 2}, {"paddr": 32, "filesz": 4, "size": 8}]})
        lines = [{"path": "a", "image": image}, {"path": "b", "error": "bad"}, {"path": "c", "image": {}}]
        self.assertEqual(gate.corpus_mismatches({"a": image, "b": image, "c": image, "d": image}, lines),
                         ["b: bad", f"c: loaded {{}}, manifest describes {image}", "d: no result from load-elf"])
        self.assertEqual(gate.first_failure(["x", "y"]), "x (+1 more)")
        self.assertEqual(gate.first_failure([]), "")


class FirmwareRunsTest(RepoCase):
    """The three firmware runs of statement 3, with their commands stood in."""

    def completed(self, code=0, out="", err=""):
        return subprocess.CompletedProcess([], code, out, err)

    def test_corpus_dirs_reads_the_keys(self):
        with mock.patch.object(subprocess, "run", return_value=self.completed(out="a\t/x\nb\t/y\n")):
            self.assertEqual(gate.corpus_dirs(), {"a": "/x", "b": "/y"})

    def corpus(self):
        d = self.root / "corpus-a"
        d.mkdir()
        test = {"elf": "a.elf", "entry": "0x10", "load_segments": []}
        (d / "manifest.json").write_text(json.dumps({"tests": [test]}))
        return str(d / "a.elf"), {"a": str(d)}, gate.expected_image(test)

    def test_corpus_load_compares_with_the_manifest(self):
        elf, dirs, image = self.corpus()
        good = self.completed(out=json.dumps({"path": elf, "image": image}) + "\n")
        bad = self.completed(1, out=json.dumps({"path": elf, "error": "bad elf"}) + "\n")
        with mock.patch.object(gate, "corpus_dirs", return_value=dirs):
            with mock.patch.object(subprocess, "run", return_value=good):
                self.assertEqual(gate.corpus_load(), (True, "", "1 corpus ELFs load"))
            with mock.patch.object(subprocess, "run", return_value=bad):
                self.assertEqual(gate.corpus_load()[:2], (False, f"{elf}: bad elf"))
            with mock.patch.object(subprocess, "run", return_value=self.completed(101, err="error: no such binary\n")):
                self.assertEqual(gate.corpus_load()[:2], (False, "error: no such binary"))

    def test_no_elf_to_load_fails_and_runs_nothing(self):
        d = self.root / "corpus-a"
        d.mkdir()
        (d / "manifest.json").write_text(json.dumps({"tests": []}))
        with mock.patch.object(gate, "corpus_dirs", return_value={"a": str(d)}), \
                mock.patch.object(subprocess, "run", side_effect=AssertionError("load-elf ran")):
            self.assertEqual(gate.corpus_load(), (False, "0 ELFs load", "0 ELFs load"))

    def test_embench_passes_and_fails_by_verify_benchmark(self):
        built = self.completed(out="note\n/cache/bench/k\n")
        with mock.patch.object(subprocess, "run", return_value=built), mock.patch.object(gate, "run", return_value=0), \
                mock.patch.dict(gate.matrix.GROUPS, {"S5-embench": ["crc"]}):
            with mock.patch.object(gate.bench, "verify_ours", return_value={}) as verify:
                self.assertEqual(gate.embench_verify(self.log), (True, "", "1 Embench kernels pass"))
            self.assertEqual(verify.call_args.args[0], "/cache/bench/k")
            with mock.patch.object(gate.bench, "verify_ours", return_value={"crc": "wrong result"}):
                self.assertEqual(gate.embench_verify(self.log)[:2], (False, "crc: wrong result"))

    def test_embench_fails_when_its_firmware_or_its_board_does_not_build(self):
        with mock.patch.object(subprocess, "run", return_value=self.completed(1, err="error: fetch failed\n")):
            self.assertEqual(gate.embench_verify(self.log)[:2], (False, "error: fetch failed"))
        with mock.patch.object(subprocess, "run", return_value=self.completed(out="/k\n")), mock.patch.object(gate, "run", return_value=1):
            self.assertFalse(gate.embench_verify(self.log)[0])

    def test_l4_runs_every_case(self):
        with mock.patch.object(gate, "run", return_value=0), mock.patch.object(gate, "corpus_dirs", return_value={"s": "/s"}), \
                mock.patch.object(gate.l4, "run_cases", return_value=(["c: no end"], ["d: 5 cycles"])) as cases:
            self.assertEqual(gate.l4_run(self.log), (False, "c: no end", "c: no end\nd: 5 cycles"))
        self.assertIs(cases.call_args.args[2], gate.l4.CASES)
        with mock.patch.object(gate, "run", return_value=1):
            self.assertFalse(gate.l4_run(self.log)[0])


class CoverageTest(RepoCase):
    """Statement 4 in the root workspace: any listed file below 100 % fails and its uncovered lines are printed. The
    firmware workspace's part passes here (FwCoverageTest)."""

    def setUp(self):
        super().setUp()
        self.nextest_configs()
        patcher = mock.patch.object(gate, "fw_coverage", return_value=(True, ""))
        patcher.start()
        self.addCleanup(patcher.stop)

    def summary(self, covered):
        path = str(self.root / "crates/a/src/lib.rs")
        return {"data": [{"files": [{"filename": path, "summary": {"regions": {"count": 100, "covered": covered}}},
                                    {"filename": "/elsewhere/x.rs", "summary": {"regions": {"count": 1, "covered": 0}}}]}]}

    def export(self):
        path = str(self.root / "crates/a/src/lib.rs")
        region = lambda line, count: [line, 1, line, 9, count, 0, 0, 0]  # noqa: E731
        return {"data": [{"functions": [{"filenames": [path], "regions": [region(7, 1), region(8, 0)]}]}]}

    @staticmethod
    def build(argv):
        """As cargo does: `cargo llvm-cov nextest` creates its target directory (with CACHEDIR.TAG) when it builds."""
        if "nextest" in argv:
            (gate.TARGET / "llvm-cov-target").mkdir(parents=True, exist_ok=True)

    def stage(self, covered, summary=None, writes=True):
        calls = []

        def run(_log, argv, env=None):
            argv = [str(a) for a in argv]
            calls.append(argv)
            self.build(argv)
            if "--output-path" in argv and writes:
                data = self.export() if "report" in argv else summary or self.summary(covered)
                pathlib.Path(argv[argv.index("--output-path") + 1]).write_text(json.dumps(data))
            return 0

        out = io.StringIO()
        metadata = {"packages": []}
        with mock.patch.object(gate, "run", run), mock.patch.object(gate, "workspace_metadata", return_value=metadata), \
                mock.patch.object(gate.crate_groups, "unit_filter", return_value="not (P)"), contextlib.redirect_stdout(out):
            result = gate.coverage(self.log, [])
        return result, out.getvalue(), calls

    def test_a_file_at_99_percent_fails_and_prints_its_lines(self):
        result, out, _ = self.stage(99)
        self.assertEqual(result, (False, "1 files below 100 % regions: crates/a/src/lib.rs"))
        self.assertEqual(out.splitlines(), ["crates/a/src/lib.rs: 99 of 100 regions", "crates/a/src/lib.rs:8:1-8:9"])
        self.assertIn("crates/a/src/lib.rs:8:1-8:9", self.log.read_text())

    def test_every_file_at_100_percent_passes(self):
        result, out, calls = self.stage(100)
        self.assertEqual((result, out), ((True, ""), ""))
        self.assertFalse(any("report" in c for c in calls), "the report only runs on a failure")

    def test_a_report_with_no_file_under_the_root_fails(self):
        outside = {"data": [{"files": [{"filename": "/elsewhere/x.rs", "summary": {"regions": {"count": 1, "covered": 1}}}]}]}
        result, _, _ = self.stage(100, summary=outside)
        self.assertEqual(result, (False, f"coverage report has no file under {self.root}"))
        self.assertEqual(self.stage(100, summary={"data": [{"files": []}]})[0], result)

    def test_a_stale_report_cannot_pass(self):
        (self.logs / "coverage.json").write_text(json.dumps(self.summary(100)))
        result, _, _ = self.stage(100, writes=False)
        self.assertEqual(result, (False, "cargo llvm-cov wrote no coverage report"))
        self.assertFalse((self.logs / "coverage.json").exists())

    def test_the_unit_tests_run_with_the_class_filter(self):
        _, _, calls = self.stage(100)
        run = next(c for c in calls if "nextest" in c)
        self.assertEqual(run[run.index("-E") + 1], "not (P)")
        self.assertIn("--workspace", run)
        self.assertIn("--no-fail-fast", run, "a timeout must not cancel the tests the report counts")
        self.assertIn("--no-tests=fail", run, "an emptied filter must not pass with no test")
        self.assertNotIn("--no-tests=pass", run)

    def test_a_timed_out_test_that_passes_alone_keeps_the_report_of_its_retry(self):
        """The retry is the same command, with --no-clean, so its report adds to the counters of the first run."""
        junit = self.root / "target/nextest/default/junit.xml"
        runs, out = [], io.StringIO()

        def run(_log, argv, env=None):
            argv = [str(a) for a in argv]
            if "nextest" not in argv:
                return 0
            self.build(argv)
            runs.append(argv)
            if len(runs) == 1:
                write_junit(junit, slow_a=(10.0, "test timeout"), other=(1.0, None))
                return 100
            write_junit(junit, slow_a=(3.5, None))
            pathlib.Path(argv[argv.index("--output-path") + 1]).write_text(json.dumps(self.summary(100)))
            return 0

        with mock.patch.object(gate, "run", run), mock.patch.object(gate, "workspace_metadata", return_value={"packages": []}), \
                mock.patch.object(gate.crate_groups, "unit_filter", return_value="not (P)"), contextlib.redirect_stdout(out):
            result = gate.coverage(self.log, [])
        self.assertEqual(result, (True, "retried after timeout: slow_a (10.0 s, retry 3.5 s)"))
        self.assertEqual(runs[1], [*runs[0], "--test-threads", "1", "slow_a", "--", "--exact"])
        self.assertIn("--no-clean", runs[1], "the retry keeps the profile data of the first run")

    def test_an_unknown_tree_cleans_everything_and_a_known_one_only_profile_data(self):
        self.assertEqual(self.stage(100)[2][0], ["cargo", "llvm-cov", "clean", "--workspace"])
        self.assertEqual(self.stage(100)[2][0], ["sh", "-c", "cargo llvm-cov clean --profraw-only"])

    def test_the_built_tree_is_recorded_only_after_a_good_run(self):
        built = gate.TARGET / "llvm-cov-target" / gate.BUILT_TREE_FILE
        self.stage(100)
        self.assertTrue(built.exists())
        with mock.patch.object(gate, "run", return_value=1), mock.patch.object(gate, "workspace_metadata", return_value={"packages": []}), \
                mock.patch.object(gate.crate_groups, "unit_filter", return_value="not (P)"):
            self.assertFalse(gate.coverage(self.log, [])[0])
        self.assertFalse(built.exists())

    def test_the_gate_never_creates_the_target_directory_of_cargo(self):
        """cargo writes CACHEDIR.TAG only into a target directory it creates; the partial clean refuses one without it."""
        with mock.patch.object(gate, "run", return_value=1), mock.patch.object(gate, "workspace_metadata", return_value={"packages": []}), \
                mock.patch.object(gate.crate_groups, "unit_filter", return_value="not (P)"):
            self.assertFalse(gate.coverage(self.log, [])[0])
        self.assertFalse((gate.TARGET / "llvm-cov-target").exists())

    def test_files_outside_the_root_do_not_count(self):
        self.assertEqual(gate.below_full_coverage(self.summary(100), self.root), {})

    def test_uncovered_counts_the_best_copy_of_a_function_and_limits_its_list(self):
        region = lambda line, count: [line, 1, line, 9, count, 0, 0, 0]  # noqa: E731
        copies = {"data": [{"functions": [{"filenames": ["f.rs"], "regions": [region(1, 0), region(2, 0)]},
                                          {"filenames": ["f.rs"], "regions": [region(1, 1), region(2, 0)]},
                                          {"filenames": ["f.rs"], "regions": [region(5, 0), region(6, 0), region(7, 0)]}]}]}
        self.assertEqual(gate.uncovered(copies, "f.rs"), ["f.rs:2:1-2:9", "f.rs:5:1-5:9", "f.rs:6:1-6:9", "f.rs:7:1-7:9"])
        self.assertEqual(gate.uncovered(copies, "f.rs", limit=1), ["f.rs:2:1-2:9", "... 3 more"])
        self.assertEqual(gate.uncovered(copies, "other.rs"), [])

    def test_unit_filter_reads_the_classes(self):
        self.change(".config/nextest.toml", "[profile.props]\ndefault-filter = 'test(a)'\n[profile.compile]\ndefault-filter = '''\n test(b)\n'''\n")
        self.assertEqual(gate.crate_groups.unit_filter(self.root), "not (test(a)) and not (test(b))")


class NextestConfigsTest(RepoCase):
    """The gate checks the nextest configs it uses (gate.nextest_configs), here on the fixture copies of both: each profile
    it runs writes its JUnit report where the retry reads it (junit_report), and each test class names its filter."""

    def setUp(self):
        super().setUp()
        self.nextest_configs()

    def edit(self, workspace, old, new):
        path = self.root / gate.crate_groups.nextest_config(workspace)
        text = path.read_text()
        self.assertIn(old, text)
        path.write_text(text.replace(old, new, 1))

    def test_both_configs_pass_the_check(self):
        self.assertEqual(gate.nextest_configs(), (True, ""))

    def test_a_profile_without_its_junit_report_fails_in_one_line(self):
        """No report, a report elsewhere, a `junit` that is no table: each in the profile it names."""
        cases = (("", 'junit.path = "junit.xml"  #', "#", ".config/nextest.toml: [profile.default]"),
                 (gate.FW, 'junit.path = "junit.xml"\ndefault-filter = "binary(props)"', 'junit.path = "report.xml"\n'
                  'default-filter = "binary(props)"', "hardware/fw/.config/nextest.toml: [profile.props]"),
                 (gate.FW, 'junit.path = "junit.xml"\ndefault-filter = "binary(compile)"', 'junit = "junit.xml"\n'
                  'default-filter = "binary(compile)"', "hardware/fw/.config/nextest.toml: [profile.compile]"))
        for workspace, old, new, where in cases:
            self.nextest_configs()
            self.edit(workspace, old, new)
            self.assertEqual(gate.nextest_configs(), (False, f'{where} needs junit.path = "junit.xml"'))

    def test_a_class_without_its_filter_fails_in_one_line(self):
        self.edit(gate.FW, 'default-filter = "binary(compile)"', "")
        self.assertEqual(gate.nextest_configs(), (False, "hardware/fw/.config/nextest.toml: [profile.compile] has no default-filter"))

    def test_a_missing_or_unreadable_config_fails_in_one_line(self):
        (self.root / ".config/nextest.toml").write_text("[profile\n")
        ok, detail = gate.nextest_configs()
        self.assertEqual((ok, detail.split(": ")[0], "\n" in detail), (False, ".config/nextest.toml", False))
        (self.root / ".config/nextest.toml").unlink()
        self.assertEqual(gate.nextest_configs(), (False, ".config/nextest.toml: No such file or directory"))

    def test_a_profile_that_is_no_table_counts_as_missing(self):
        for text in ("profile = 1\n", "[profile]\ndefault = 1\n"):
            (self.root / ".config/nextest.toml").write_text(text)
            self.assertEqual(gate.nextest_configs(), (False, '.config/nextest.toml: [profile.default] needs junit.path = "junit.xml"'))

    def test_a_config_that_fails_the_check_fails_statements_2_and_4(self):
        self.fw_workspace("fw-core", "fw")  # statement 2 runs the firmware's classes too
        self.edit("", 'default-filter = "binary(compile)"', "")
        expected = (False, ".config/nextest.toml: [profile.compile] has no default-filter")
        with mock.patch.object(gate, "run", return_value=0) as run:
            self.assertEqual(gate.coverage(self.log, []), expected)
            run.assert_not_called()
            self.assertEqual(gate.tests(self.log, []), expected)
        self.assertTrue(run.called, "statement 2 still runs every part")


class StaleCratesTest(unittest.TestCase):
    DIRS = {"a": "crates/a", "b": "crates/b", "c": "crates/c"}
    DEPS = {"a": set(), "b": {"a"}, "c": set()}  # b depends on a

    def stale(self, built, tree, changed):
        return gate.stale_crates(built, tree, self.DIRS, self.DEPS, diff=lambda old, new: changed)

    def test_an_unchanged_tree_keeps_everything(self):
        self.assertEqual(self.stale("T", "T", ["crates/a/src/lib.rs"]), (False, []))

    def test_only_the_crates_whose_sources_changed_are_removed(self):
        self.assertEqual(self.stale("T0", "T1", ["crates/b/src/x.rs", "crates/b/Cargo.toml", "specs/a.md"]), (False, ["b"]))
        self.assertEqual(self.stale("T0", "T1", ["specs/a.md"]), (False, []))

    def test_a_global_file_removes_every_crate(self):
        self.assertEqual(self.stale("T0", "T1", ["Cargo.lock"]), (False, ["a", "b", "c"]))

    def test_a_manifest_change_also_removes_the_dependents_but_a_source_change_does_not(self):
        self.assertEqual(self.stale("T0", "T1", ["crates/a/Cargo.toml"]), (False, ["a", "b"]))
        self.assertEqual(self.stale("T0", "T1", ["crates/a/src/lib.rs"]), (False, ["a"]))

    def test_an_unknown_state_removes_everything(self):
        self.assertEqual(self.stale(None, "T1", []), (True, []))  # interrupted run: no record
        self.assertEqual(self.stale("T0", None, []), (True, []))  # the tree cannot be determined
        self.assertEqual(self.stale("T0", "T1", None), (True, []))  # the old tree is gone from the repository

    def test_clean_commands(self):
        self.assertEqual(gate.clean_argv(True, ["a"]), ["cargo", "llvm-cov", "clean", "--workspace"])
        self.assertEqual(gate.clean_argv(False, []), ["sh", "-c", "cargo llvm-cov clean --profraw-only"])
        self.assertIn(" -p a -p b", gate.clean_argv(False, ["a", "b"])[2])

    def test_proc_macro_users(self):
        md = {"packages": [{"name": "m", "targets": [{"kind": ["proc-macro"]}], "dependencies": []},
                           {"name": "u", "targets": [{"kind": ["lib"]}], "dependencies": [{"name": "m"}]},
                           {"name": "o", "targets": [{"kind": ["lib"]}], "dependencies": []}]}
        self.assertEqual(gate.proc_macro_users(md), ["u"])


class WorktreeTreeTest(RepoCase):
    def test_a_clean_tree_is_heads_and_a_change_is_seen(self):
        self.assertEqual(gate.worktree_tree(), git(self.root, "rev-parse", "HEAD^{tree}"))
        (self.root / "new.txt").write_text("")
        changed = gate.worktree_tree()
        self.assertNotEqual(changed, git(self.root, "rev-parse", "HEAD^{tree}"))
        self.assertEqual(gate.tree_diff_paths(git(self.root, "rev-parse", "HEAD^{tree}"), changed), ["new.txt"])
        self.assertIsNone(gate.tree_diff_paths("0" * 40, changed))

    def test_a_git_step_that_fails_leaves_the_worktree_tree_unknown(self):
        for failing in ("read-tree", "add", "write-tree"):
            real = gate.change.git

            def fake(root, *args, failing=failing, **kw):
                return (128, "") if args[0] == failing else real(root, *args, **kw)

            with self.subTest(failing=failing), mock.patch.object(gate.change, "git", side_effect=fake):
                self.assertIsNone(gate.worktree_tree())


class SpeedTest(RepoCase):
    """Statement 5: over the limit fails, and an updated baseline passes."""

    def stage(self, costs):
        with mock.patch.object(cgprofile, "measure_costs", return_value=costs):
            return gate.speed(self.log, [])

    def baseline(self, values):
        self.change(cgprofile.BASELINE, json.dumps(values))

    def test_over_the_limit_fails_and_an_updated_baseline_passes(self):
        self.baseline({"w": 1000.0})
        self.assertEqual(self.stage({"w": 1020.0}), (True, ""))
        ok, detail = self.stage({"w": 1021.0})
        self.assertFalse(ok)
        self.assertEqual(detail, "w: 1021 Ir/iteration, baseline 1000: +2.10 % (limit 2 %)")
        self.assertIn("w\t1000\t1021\t+2.10 %", self.log.read_text())
        self.baseline({"w": 1021.0})
        self.assertEqual(self.stage({"w": 1021.0}), (True, ""))

    def test_no_baseline_file_fails(self):
        self.assertEqual(self.stage({"w": 1.0}), (False, f"{cgprofile.BASELINE} missing (./x perf-baseline)"))

    def test_no_figures_at_all_fails(self):
        self.baseline({})
        self.assertEqual(self.stage({}), (False, "no figures: nothing measured, nothing in the baseline"))

    def test_a_baseline_workload_with_no_measurement_fails(self):
        self.baseline({"w": 1000.0})
        self.assertEqual(self.stage({}), (False, "w: in the baseline, not measured (./x perf-baseline updates the file)"))

    def test_a_runner_that_does_not_build_fails(self):
        self.baseline({"w": 1000.0})
        with mock.patch.object(cgprofile, "measure_costs", side_effect=RuntimeError("runner r does not build")):
            self.assertEqual(gate.speed(self.log, []), (False, "runner r does not build"))


class GeneratedTest(RepoCase):
    def regs(self, script):
        (self.root / "gen.rs").write_text("generated\n")
        git(self.root, "add", "-A")
        git(self.root, "commit", "-q", "-m", "generated")
        with mock.patch.object(gate.regsgen, "regen_script", return_value=(script, ["gen.rs"])):
            return gate.regs_drift(self.log)

    def test_the_generator_writes_what_is_committed(self):
        self.assertEqual(self.regs("printf 'generated\\n' > gen.rs"), (True, ""))

    def test_a_difference_fails_and_names_the_file(self):
        ok, detail = self.regs("echo other > gen.rs")
        self.assertFalse(ok)
        self.assertEqual(detail, "1 generated files differ (./x regs): M gen.rs")

    def test_a_generator_that_fails_fails(self):
        self.assertEqual(self.regs("echo 'error: no svd'; exit 2"), (False, "error: no svd"))

    def firmware(self, body):
        """firmware_drift with the generator gen/firmware.py, whose body is BODY, on the directories a and b. Its
        arguments are logged to gen/calls."""
        (self.root / "gen").mkdir()
        (self.root / "gen/firmware.py").write_text(
            "import pathlib, sys\nHERE = pathlib.Path(__file__).parent\n"
            "with open(HERE / 'calls', 'a') as f:\n    print(*sys.argv[1:], file=f)\n"
            f"{body}\n")
        with mock.patch.object(gate, "FIRMWARE_GENERATOR", "gen/firmware.py"), \
                mock.patch.object(gate, "FIRMWARE_DIRS", ["a", "b"]):
            return gate.firmware_drift(self.log)

    def test_the_firmware_generator_checks_each_directory(self):
        self.assertEqual(self.firmware("pass"), (True, ""))
        calls = (self.root / "gen/calls").read_text().splitlines()
        self.assertEqual(calls, [f"--check {self.root / 'a'}", f"--check {self.root / 'b'}"])

    def test_a_firmware_difference_fails_with_the_generators_line(self):
        body = ("if sys.argv[2].endswith('b'):\n"
                "    print('firmware.py: b/firmware.rs differs', file=sys.stderr); sys.exit(1)")
        self.assertEqual(self.firmware(body), (False, "firmware.py: b/firmware.rs differs"))

    def test_a_firmware_generator_that_fails_fails(self):
        self.assertEqual(self.firmware("print('error: no assembler'); sys.exit(1)"), (False, "error: no assembler"))

    def test_generated_runs_the_registers_the_firmware_and_the_docs_generators(self):
        with mock.patch.object(gate, "regs_drift", return_value=(True, "")) as regs, \
                mock.patch.object(gate, "firmware_drift", return_value=(False, "1 generated files differ")) as fw, \
                mock.patch.object(gate, "commands", return_value=(True, "")) as docs_gen:
            self.assertEqual(gate.generated(self.log, []), (False, "1 generated files differ"))
        regs.assert_called_once_with(self.log)
        fw.assert_called_once_with(self.log)
        self.assertIn("tools/docs/gen.py", " ".join(str(a) for a in docs_gen.call_args.args[1]))

    def test_the_stubs_take_their_list_and_write_the_models_and_the_board_file(self):
        regs = self.root / gate.regsgen.REGS / "regs"
        regs.mkdir(parents=True)
        (regs / "tim.overrides.toml").write_text("")
        script, outs = gate.regsgen.regen_script(self.root)
        models, board = f"{gate.regsgen.REGS}/src/u585_stubs.rs", "crates/sim-board-stm32u585/src/stubs_generated.rs"
        self.assertEqual(outs, [f"{gate.regsgen.REGS}/src/regs/tim.rs", f"{gate.regsgen.REGS}/src/u585.rs", models,
                                board])
        self.assertIn(f"target/debug/svd2regs --stubs {gate.regsgen.SVD} {gate.regsgen.REGS}/regs/stubs.toml "
                      f"{models} {board}", script.splitlines())
        self.assertIn(f"target/debug/svd2regs {gate.regsgen.SVD} {gate.regsgen.REGS}/regs/tim.overrides.toml "
                      f"{gate.regsgen.REGS}/src/regs/tim.rs", script.splitlines())
        self.assertEqual(script.splitlines()[-1], "rustfmt --edition 2024 " + " ".join(outs))


class StatementsTest(RepoCase):
    """What the short statements run."""

    def argvs(self, fn, paths=()):
        calls = []

        def run(_log, argv, env=None):
            calls.append([str(a) for a in argv])
            return 0

        with mock.patch.object(gate, "run", run):
            result = fn(self.log, paths)
        return result, calls

    def test_build_runs_the_host_build_and_clippy_on_five_other_platforms(self):
        self.fw_workspace("fw-core", "fw")  # its part: FwTest
        with mock.patch.object(gate, "product_crates", return_value=["sim-a"]):
            result, calls = self.argvs(gate.build)
        self.assertEqual(result, (True, ""))
        self.assertEqual(calls[0], ["cargo", "build", "--workspace", "--all-targets"])
        self.assertEqual([c[c.index("--target") + 1] for c in calls[1:1 + len(gate.PLATFORM_TRIPLES)]], gate.PLATFORM_TRIPLES)
        self.assertEqual(len(gate.PLATFORM_TRIPLES), 5)
        self.assertEqual(calls[1][-2:], ["-D", "warnings"])

    def test_product_crates_leave_the_harness_out(self):
        self.change(docs.LAYERS, '[allowed]\n"a" = []\n"h" = []\n[rules]\nharness_only = ["h"]\n')
        self.assertEqual(gate.product_crates(), ["a"])

    def test_lints_run_fmt_clippy_and_the_scanner(self):
        self.fw_workspace("fw-core", "fw")  # its part: FwTest
        with mock.patch.object(gate.invariants, "check", return_value=(False, "1 findings: x", "x")):
            result, calls = self.argvs(gate.lints)
        self.assertEqual(result, (False, "1 findings: x"))
        self.assertEqual([c[:2] for c in calls if c[0] != "env"], [["cargo", "fmt"], ["cargo", "clippy"]],
                         "the root workspace's commands; the firmware's (run by env -C): FwTest")

    def test_lints_run_the_seams_check(self):
        self.fw_workspace("fw-core", "fw")  # its part: FwTest
        with mock.patch.object(gate.invariants, "check", return_value=(True, "0 findings", "")), \
                mock.patch.object(gate.seams, "check", return_value=(False, "1 hidden-seam findings: x", "x")) as check:
            result, _ = self.argvs(gate.lints)
        self.assertEqual(result, (False, "1 hidden-seam findings: x"))
        check.assert_called_once_with(self.root)

    def test_the_rest_run_their_tool(self):
        for fn, words in ((gate.layers, "tools/layers/check.py"), (gate.licenses, "cargo deny check licenses bans"),
                          (gate.unused_deps, "machete --skip-target-dir")):
            result, calls = self.argvs(fn)
            self.assertEqual(result, (True, ""))
            self.assertIn(words, " ".join(calls[0]))

    def test_doc_examples_build_the_docs_run_doctests_once_and_check_links(self):
        self.fw_workspace("fw-core", "fw")  # its part: FwTest
        with mock.patch.object(gate.docs, "doc_build_check", return_value=(True, "", "built")), \
                mock.patch.object(gate.docs, "docs_check", return_value=(True, "", "")) as check:
            result, calls = self.argvs(gate.doc_examples)
        self.assertEqual(result, (True, ""))
        self.assertEqual(calls[0], ["cargo", "test", "--workspace", "--doc"])
        self.assertEqual(len(calls), 2, "the root's doctests once, then the firmware workspace's (FwTest)")
        check.assert_called_once_with(str(self.root), gate.MAIN)

    def test_a_broken_link_fails_statement_9(self):
        self.change(".vale.ini", "[docs/**/*.md]\nBasedOnStyles =\n[specs/**/*.md]\nBasedOnStyles =\n"
                                 "[hardware/fw/**/README.md]\nBasedOnStyles =\n")
        self.change("docs/README.md", "[a](a.md)\n")
        self.change("docs/a.md", "ok\n")
        self.change("specs/a.md", "ok\n")
        self.change("hardware/fw/README.md", "ok\n")
        self.change("hardware/fw/fw-lib/README.md", "ok\n")
        self.change("Cargo.lock", "")
        self.change(docs.LAYERS, "[allowed]\n")
        self.fw_workspace("fw-core", "fw")  # its doctests: FwTest
        with mock.patch.object(gate.docs, "doc_build_check", return_value=(True, "", "")):
            self.assertEqual(self.argvs(gate.doc_examples)[0], (True, ""))
            for broken in ("docs/a.md", "specs/a.md", "hardware/fw/README.md", "hardware/fw/fw-lib/README.md"):
                self.change(broken, "[x](gone.md)\n")
                ok, detail = self.argvs(gate.doc_examples)[0]
                self.assertFalse(ok)
                self.assertIn(f"{broken}:1: link gone.md: no such file", detail)
                self.change(broken, "ok\n")

    def test_style_does_not_pass_while_checking_nothing(self):
        with mock.patch.object(gate.docs, "vale_files", return_value=[]):
            self.assertEqual(gate.style(self.log, []), (False, "vale: no file to check; .vale.ini switches none on"))

    def test_style_runs_vale_over_the_switched_on_files(self):
        with mock.patch.object(gate.docs, "vale_files", return_value=["docs/a.md"]) as files, \
                mock.patch.object(gate.docs, "vale_check", return_value=(False, "1 alert", "a")) as check:
            self.assertEqual(gate.style(self.log, []), (False, "1 alert"))
        files.assert_called_once_with(str(self.root))
        check.assert_called_once_with(str(self.root), ["docs/a.md"])
        self.assertEqual(self.log.read_text(), "a\n")


FW_UNIT_FILTER = "not (binary(props)) and not (binary(compile))"  # the unit tests of FwTest's firmware workspace
HOST = ["-p", "fw-core", "-p", "fw-lib"]  # the cargo arguments of FwTest's host crates
HOST_BUILT = ["-p", "fw-cli", "-p", "fw-core", "-p", "fw-lib"]  # ... and of its host crates with its host binary


class FwTest(RepoCase):
    """The firmware workspace hardware/fw/ in statements 1, 2, 4, 7, 10, and 11: its commands run in its directory and build
    into TARGET/fw; its target crates are the group fw-binaries, its host binaries the group fw-host-binaries, and every
    other member is a host crate."""

    def setUp(self):
        super().setUp()
        self.fw_workspace("fw-lib", "fw-core", "fw-cli", "fw", "fw-target-test", host_binaries=("fw-cli",))
        self.nextest_configs()
        self.prefix = ["env", "-C", str(self.root / "hardware/fw"), f"CARGO_TARGET_DIR={self.root / 'target/fw'}"]

    def calls_of(self, fn, code=lambda argv: 0):
        """(result of FN, every argv it ran); CODE(argv) is each command's exit code."""
        calls = []

        def run(_log, argv, env=None):
            argv = [str(a) for a in argv]
            calls.append(argv)
            return code(argv)

        with mock.patch.object(gate, "run", run):
            result = fn(self.log, [])
        return result, calls

    def fw_calls(self, calls):
        """The argvs of CALLS that run in the firmware workspace, without the prefix that puts them there."""
        return [c[len(self.prefix):] for c in calls if c[:len(self.prefix)] == self.prefix]

    def is_fw(self, argv):
        return argv[:len(self.prefix)] == self.prefix

    def test_a_firmware_command_runs_in_the_workspace_directory_with_its_target_directory(self):
        self.assertEqual([str(a) for a in gate.fw_argv("cargo", "build")], [*self.prefix, "cargo", "build"])
        self.assertEqual(gate.run(self.log, gate.fw_argv("sh", "-c", 'echo "at $PWD into $CARGO_TARGET_DIR"')), 0)
        self.assertIn(f"at {self.root / 'hardware/fw'} into {self.root / 'target/fw'}", self.log.read_text())

    def test_the_host_crates_are_the_members_but_the_groups_of_binaries(self):
        self.assertEqual(gate.fw_crates(), (["fw-core", "fw-lib"], ["fw-cli"], ["fw", "fw-target-test"]))
        self.fw_workspace("fw-lib", "fw-core", "fw-new", "fw-cli", "fw", "fw-target-test", host_binaries=("fw-cli",))
        self.assertEqual(gate.fw_crates(), (["fw-core", "fw-lib", "fw-new"], ["fw-cli"], ["fw", "fw-target-test"]),
                         "a new member is a host crate")
        self.fw_workspace("fw-lib", "fw-core", "fw-new", "fw-cli", "fw", "fw-target-test",
                          binaries=("fw", "fw-new", "fw-target-test"), host_binaries=("fw-cli",))
        self.assertEqual(gate.fw_crates(), (["fw-core", "fw-lib"], ["fw-cli"], ["fw", "fw-new", "fw-target-test"]),
                         "unless the group fw-binaries names it")
        self.fw_workspace("fw-lib", "fw-core", "fw-new", "fw-cli", "fw", "fw-target-test",
                          host_binaries=("fw-cli", "fw-new"))
        self.assertEqual(gate.fw_crates(), (["fw-core", "fw-lib"], ["fw-cli", "fw-new"], ["fw", "fw-target-test"]),
                         "or the group fw-host-binaries")

    def test_a_crate_groups_file_without_a_group_of_binaries_fails_each_firmware_statement(self):
        groups = '[groups.fw-core]\nworkspace = "hardware/fw"\ncrates = ["fw-core"]\n'
        self.change(gate.crate_groups.GROUPS_FILE,
                    groups + '[groups.fw-binaries]\nworkspace = "hardware/fw"\ncrates = ["fw"]\n', commit=False)
        with self.assertRaisesRegex(gate.crate_groups.GroupsError,
                                    r"^tools/gate/crate-groups.toml: no \[groups.fw-host-binaries\]$"):
            gate.fw_crates()
        self.change(gate.crate_groups.GROUPS_FILE, groups, commit=False)
        with self.assertRaisesRegex(gate.crate_groups.GroupsError,
                                    r"^tools/gate/crate-groups.toml: no \[groups.fw-binaries\]$"):
            gate.fw_crates()
        for stage in (gate.build, gate.tests, gate.lints, gate.doc_examples, lambda log, _paths: gate.fw_coverage(log)):
            with mock.patch.object(gate, "run", return_value=0), \
                    mock.patch.object(gate.docs, "doc_build_check", return_value=(True, "", "")), \
                    mock.patch.object(gate.docs, "docs_check", return_value=(True, "", "")), \
                    mock.patch.object(gate.invariants, "check", return_value=(True, "", "")), \
                    mock.patch.object(gate, "product_crates", return_value=["sim-a"]):
                _, _, verdict, _, detail = gate.run_check(1, "stage", lambda log, stage=stage: stage(log, []))
            self.assertEqual((verdict, detail), ("fail", "GroupsError: tools/gate/crate-groups.toml: no [groups.fw-binaries]"))

    def test_statement_1_builds_the_host_crates_and_binaries_on_the_host_and_the_firmware_for_the_target(self):
        with mock.patch.object(gate, "product_crates", return_value=["sim-a"]):
            result, calls = self.calls_of(gate.build)
        self.assertEqual(result, (True, ""))
        self.assertEqual(self.fw_calls(calls), [
            ["cargo", "build", *HOST_BUILT, "--all-targets"],
            ["cargo", "build", "--target", "thumbv8m.main-none-eabihf", "-p", "fw", "-p", "fw-target-test"]])
        self.assertEqual(len(calls), 1 + len(gate.PLATFORM_TRIPLES) + 2, "no other-platform type-check of the firmware")

    def test_a_firmware_build_failure_fails_statement_1(self):
        with mock.patch.object(gate, "product_crates", return_value=["sim-a"]):
            result, _ = self.calls_of(gate.build, lambda argv: 1 if "thumbv8m.main-none-eabihf" in argv else 0)
        self.assertEqual(result, (False, "exit 1"))

    def test_statement_2_runs_each_class_once_over_every_host_crate_like_the_roots(self):
        result, calls = self.calls_of(gate.tests)
        self.assertEqual(result, (True, ""))
        self.assertEqual(self.fw_calls(calls), [
            ["cargo", "nextest", "run", *HOST, "--cargo-profile", "props", "-P", "props", "--no-tests=fail",
             "--no-fail-fast"],
            ["cargo", "nextest", "run", *HOST, "-P", "compile", "--no-tests=fail", "--no-fail-fast"]],
            "one run per class over both host crates: a class only one of them has passes, and one that none has fails")

    def test_a_firmware_compile_failure_fails_statement_2(self):
        result, _ = self.calls_of(gate.tests, lambda argv: 1 if self.is_fw(argv) and "compile" in argv else 0)
        self.assertEqual(result, (False, "exit 1"))

    def test_a_firmware_property_timeout_retries_against_the_report_of_its_workspace(self):
        junit = self.root / "hardware/fw/target/nextest/props/junit.xml"

        def code(argv):
            if not (self.is_fw(argv) and "props" in argv):
                return 0
            if "--exact" in argv:
                write_junit(junit, slow=(2.0, None))
                return 0
            write_junit(junit, slow=(180.0, "test timeout"))
            return 100

        result, _ = self.calls_of(gate.tests, code)
        self.assertEqual(result, (True, "retried after timeout: slow (180.0 s, retry 2.0 s)"))

    def test_a_firmware_property_failure_fails_statement_2(self):
        result, _ = self.calls_of(gate.tests, lambda argv: 1 if self.is_fw(argv) else 0)
        self.assertEqual(result, (False, "exit 1"))

    def test_junit_report_and_unit_filter_of_a_second_workspace(self):
        fw = self.root / "hardware/fw"
        self.assertEqual(gate.junit_report("props", fw), fw / "target/nextest/props/junit.xml")
        self.assertEqual(gate.junit_report("props"), self.root / "target/nextest/props/junit.xml")
        self.change(".config/nextest.toml", "[profile.props]\ndefault-filter = 'test(p)'\n[profile.compile]\ndefault-filter = 'test(c)'\n",
                    commit=False)
        self.assertEqual(gate.crate_groups.unit_filter(self.root, gate.FW), FW_UNIT_FILTER)
        self.assertEqual(gate.crate_groups.unit_filter(self.root), "not (test(p)) and not (test(c))", "the root's config")

    def coverage(self, covered, path="hardware/fw/fw-core/src/lib.rs", failing=None):
        """(result, firmware argvs, stdout) of the firmware's coverage, its report showing COVERED of 10 regions of PATH;
        the `cargo llvm-cov` step FAILING exits 1."""
        file = str(self.root / path)
        summary = {"data": [{"files": [{"filename": file, "summary": {"regions": {"count": 10, "covered": covered}}}]}]}
        export = {"data": [{"functions": [{"filenames": [file], "regions": [[3, 1, 3, 9, 0, 0, 0, 0]]}]}]}

        def code(argv):
            if self.fw_calls([argv])[0][2] == failing:
                return 1
            if "--output-path" in argv:
                pathlib.Path(argv[argv.index("--output-path") + 1]).write_text(json.dumps(export if "report" in argv else summary))
            return 0

        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            result, calls = self.calls_of(lambda log, _paths: gate.fw_coverage(log), code)
        return result, self.fw_calls(calls), out.getvalue()

    def test_a_coverage_gap_in_a_host_crate_fails_statement_4_and_prints_its_lines(self):
        result, calls, out = self.coverage(9)
        self.assertEqual(result, (False, "1 files below 100 % regions: hardware/fw/fw-core/src/lib.rs"))
        self.assertEqual(out.splitlines(), ["hardware/fw/fw-core/src/lib.rs: 9 of 10 regions",
                                            "hardware/fw/fw-core/src/lib.rs:3:1-3:9"])
        self.assertEqual(calls[0], ["cargo", "llvm-cov", "clean", "--workspace"])
        run = calls[1]
        self.assertEqual(run[:8], ["cargo", "llvm-cov", "nextest", *HOST, "--no-tests=fail"], "both host crates in one run")
        self.assertEqual(run[run.index("-E") + 1], FW_UNIT_FILTER)
        self.assertEqual(calls[2][:3], ["cargo", "llvm-cov", "report"])

    def test_host_crates_at_100_percent_pass_statement_4(self):
        result, calls, out = self.coverage(10)
        self.assertEqual((result, out), ((True, ""), ""))
        self.assertFalse(any("report" in c for c in calls), "the report only runs on a failure")

    def test_a_failing_clean_or_test_run_fails_statement_4_without_a_report(self):
        for failing in ("clean", "nextest"):
            result, calls, out = self.coverage(10, failing=failing)
            self.assertEqual((result, out), ((False, "exit 1"), ""), failing)
            self.assertEqual([c[2] for c in calls], ["clean", "nextest"], failing)

    def test_a_coverage_report_without_a_firmware_file_fails(self):
        result, _, _ = self.coverage(10, path="crates/a/src/lib.rs")
        self.assertEqual(result, (False, f"coverage report has no file under {self.root / 'hardware/fw'}"))

    def test_statement_4_holds_for_both_workspaces(self):
        for root, fw, expected in (((True, "a"), (True, "b"), (True, "a; b")), ((False, "root gap"), (True, ""), (False, "root gap")),
                                   ((True, "a"), (False, "fw gap"), (False, "fw gap"))):
            with mock.patch.object(gate, "root_coverage", return_value=root), mock.patch.object(gate, "fw_coverage", return_value=fw):
                self.assertEqual(gate.coverage(self.log, []), expected)

    def test_statement_7_runs_fmt_and_clippy_in_the_firmware_workspace_on_the_host_binaries_too(self):
        with mock.patch.object(gate.invariants, "check", return_value=(True, "", "")), \
                mock.patch.object(gate.seams, "check", return_value=(True, "", "")):
            result, calls = self.calls_of(gate.lints)
        self.assertEqual(result, (True, ""))
        self.assertEqual(self.fw_calls(calls), [
            ["cargo", "fmt", "--all", "--check"],
            ["cargo", "clippy", *HOST_BUILT, "--all-targets", "--", "-D", "warnings"],
            ["cargo", "clippy", "--target", "thumbv8m.main-none-eabihf", "-p", "fw", "-p", "fw-target-test", "--all-targets",
             "--", "-D", "warnings"]])

    def test_a_firmware_lint_failure_fails_statement_7(self):
        with mock.patch.object(gate.invariants, "check", return_value=(True, "", "")):
            result, _ = self.calls_of(gate.lints, lambda argv: 1 if self.is_fw(argv) and "clippy" in argv else 0)
        self.assertEqual(result, (False, "exit 1"))

    def test_statement_9_runs_the_doctests_of_the_host_crates(self):
        with mock.patch.object(gate.docs, "doc_build_check", return_value=(True, "", "")), \
                mock.patch.object(gate.docs, "docs_check", return_value=(True, "", "")):
            result, calls = self.calls_of(gate.doc_examples)
            self.assertEqual((result, self.fw_calls(calls)), ((True, ""), [["cargo", "test", *HOST, "--doc"]]))
            result, _ = self.calls_of(gate.doc_examples, lambda argv: 1 if self.is_fw(argv) else 0)
        self.assertEqual(result, (False, "exit 1"), "a failing doctest of a host crate fails statement 9")

    def test_statements_10_and_11_reach_the_firmware_workspace(self):
        result, calls = self.calls_of(gate.licenses, lambda argv: 1 if self.is_fw(argv) else 0)
        self.assertEqual((result, self.fw_calls(calls)), ((False, "exit 1"), [["cargo", "deny", "check", "licenses", "bans"]]))
        _, calls = self.calls_of(gate.unused_deps)
        self.assertEqual(calls, [["cargo", "machete", "--skip-target-dir"]], "machete reads every manifest below the root")


if __name__ == "__main__":
    unittest.main()
