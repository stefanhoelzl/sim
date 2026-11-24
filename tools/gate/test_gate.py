"""`./x gate` (tools/gate/gate.py): the summary and the exit code, the frame's edge cases, what each statement runs. The stages run on
temporary git repositories with their commands recorded; the checks with a real side (a broken link) run for real."""
import contextlib, importlib.util, io, json, os, pathlib, shutil, subprocess, sys, tempfile, textwrap, types, unittest
from unittest import mock

import cgprofile, gate


GB_BLOCK = 10**9  # a block size of one GB, for os.statvfs stand-ins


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

    def fw_workspace(self, *members, target_only=("fw", "fw-target-test"), host_binaries=(), base=True):
        """The firmware workspace hardware/fw/ with MEMBERS (crate names, each in a directory of its name), its data's
        `target-only` the members of TARGET_ONLY and its `coverage-exempt` those and HOST_BINARIES. With BASE it is
        committed and becomes origin/main, the default base of a run; else it stays uncommitted."""
        target = [c for c in target_only if c in members]
        exempt = target + [c for c in host_binaries if c in members]
        data = f"[workspace.metadata.gate]\ntarget-only = {target!r}\ncoverage-exempt = {exempt!r}\n"
        self.change("hardware/fw/Cargo.toml", f"[workspace]\nmembers = {list(members)!r}\n{data}".replace("'", '"'),
                    commit=False)
        for member in members:
            self.change(f"hardware/fw/{member}/Cargo.toml", f'[package]\nname = "{member}"\n', commit=False)
        if base:
            git(self.root, "add", "-A", "hardware/fw")
            git(self.root, "commit", "-q", "-m", "the firmware workspace")
            git(self.root, "update-ref", "refs/remotes/origin/main", "HEAD")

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


def write_junit(path, **cases):
    """A nextest JUnit report at PATH: test name -> (seconds, the `type` of its <failure>, or None when it passed)."""
    body = "".join(f'<testcase name="{name}" classname="crate::bin" time="{seconds}">'
                   + (f'<failure type="{failure}"/>' if failure else "") + "</testcase>"
                   for name, (seconds, failure) in cases.items())
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(f'<testsuites><testsuite name="crate::bin">{body}</testsuite></testsuites>')


class RetryTest(RepoCase):
    """A test nextest terminated for its time limit gets one retry, by itself, in the directory and environment of the
    first run."""

    ARGV = ["cargo", "nextest", "run", "-P", "p"]
    ENV = {"CARGO_TARGET_DIR": "/elsewhere"}

    def retry(self, *reports):
        """(ok, detail) and the argvs of nextest_with_retry; REPORTS: per run (exit code, junit cases, or None for no report)."""
        junit, calls, left = self.root / "target/junit.xml", [], list(reports)
        cwd = self.root / "ws"

        def run(_log, argv, env=None, cwd=None):
            calls.append([str(a) for a in argv])
            self.assertEqual((env, cwd), (self.ENV, self.root / "ws"), "every run in the workspace's directory")
            self.assertFalse(junit.exists(), "no report of an earlier run is left to read")
            code, cases = left.pop(0)
            if cases is not None:
                write_junit(junit, **cases)
            return code

        with mock.patch.object(gate, "run", run):
            result = gate.nextest_with_retry(self.log, self.ARGV, junit, env=self.ENV, cwd=cwd)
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

    def test_a_command_runs_in_its_directory_with_its_environment_and_by_default_in_the_root(self):
        (self.root / "ws").mkdir()
        env = {**os.environ, "WHERE_TO": "into-x"}
        self.assertEqual(gate.commands(self.log, ["sh", "-c", 'echo "at $PWD $WHERE_TO"'], env=env, cwd=self.root / "ws"),
                         (True, ""))
        self.assertEqual(gate.run(self.log, ["sh", "-c", 'echo "at $PWD"']), 0)
        self.assertEqual(self.log.read_text().splitlines()[1::2], [f"at {self.root / 'ws'} into-x", f"at {self.root}"])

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

        def run(_log, argv, env=None, cwd=None):
            calls.append([str(a) for a in argv])
            return build_code

        ok_check = (True, "", "")
        with mock.patch.object(gate, "corpus_missing", side_effect=missing), mock.patch.object(gate, "run", run), \
                mock.patch.object(gate, "corpus_rejected", return_value=ok_check), \
                mock.patch.object(gate, "corpus_load", return_value=(False, "load failed", "")) as load:
            result = gate.firmware(self.log, [])
        return result, [c for c in calls if any("corpus/build.py" in a for a in c)], load.called

    def test_corpus_present_runs_without_a_build(self):
        result, builds, loaded = self.stage([[]])
        self.assertEqual((result, builds, loaded), ((False, "load failed"), [], True))

    def test_corpus_missing_triggers_a_build(self):
        result, builds, loaded = self.stage([["zephyr"], []])
        self.assertEqual(len(builds), 1)
        self.assertTrue(loaded)
        self.assertEqual(result, (False, "load failed"), "the corpus is then loaded")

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
                mock.patch.object(gate, "corpus_load", return_value=(True, "", "")) as load:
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


class CoverageVerdictTest(RepoCase):
    """The coverage verdict on a `cargo llvm-cov --json --summary-only` report (gate.coverage_verdict): the files the
    caller counts, each at 100 % regions, or the files below and their uncovered regions printed. The Rust check that
    runs it per workspace is checks/rust.py (test_rust_checks.py, test_rust_parts.py)."""

    REPORT_ARGV = ["cargo", "llvm-cov", "report", "--json", "--output-path"]

    def summary(self, covered, other=(0, 1)):
        """A report with crates/a/src/lib.rs at COVERED of 100 regions, crates/b/src/lib.rs at OTHER, and a file outside
        the root at none."""
        files = [(str(self.root / "crates/a/src/lib.rs"), (covered, 100)), (str(self.root / "crates/b/src/lib.rs"), other),
                 ("/elsewhere/x.rs", (0, 1))]
        return {"data": [{"files": [{"filename": name, "summary": {"regions": {"count": n, "covered": c}}}
                                    for name, (c, n) in files]}]}

    def export(self):
        path = str(self.root / "crates/a/src/lib.rs")
        region = lambda line, count: [line, 1, line, 9, count, 0, 0, 0]  # noqa: E731
        return {"data": [{"functions": [{"filenames": [path], "regions": [region(7, 1), region(8, 0)]}]}]}

    def verdict(self, summary, counted=lambda path: path.startswith("crates/a/"), report=0):
        """(result, stdout, the report command's calls) of the verdict on SUMMARY (None: no report written); the
        report command exits with REPORT and writes the export."""
        out, full, calls = self.logs / "coverage.json", self.logs / "coverage-full.json", []
        if summary is not None:
            out.write_text(json.dumps(summary))

        def run(_log, argv, env=None, cwd=None):
            calls.append(([str(a) for a in argv], env, cwd))
            full.write_text(json.dumps(self.export()))
            return report

        stdout = io.StringIO()
        with mock.patch.object(gate, "run", run), contextlib.redirect_stdout(stdout):
            result = gate.coverage_verdict(self.log, out, self.root, counted, [*self.REPORT_ARGV, full], "note",
                                           env={"E": "1"}, cwd=self.root / "ws")
        return result, stdout.getvalue(), calls

    def test_a_counted_file_at_99_percent_fails_and_prints_its_lines(self):
        result, out, calls = self.verdict(self.summary(99))
        self.assertEqual(result, (False, "1 files below 100 % regions: crates/a/src/lib.rs"))
        self.assertEqual(out.splitlines(), ["crates/a/src/lib.rs: 99 of 100 regions", "crates/a/src/lib.rs:8:1-8:9"])
        self.assertIn("crates/a/src/lib.rs:8:1-8:9", self.log.read_text())
        self.assertEqual([(env, cwd) for _, env, cwd in calls], [({"E": "1"}, self.root / "ws")])

    def test_every_counted_file_at_100_percent_passes_with_the_note(self):
        result, out, calls = self.verdict(self.summary(100))
        self.assertEqual((result, out, calls), ((True, "note"), "", []), "the report only runs on a failure")

    def test_a_file_the_caller_doesnt_count_is_outside_the_verdict(self):
        self.assertEqual(self.verdict(self.summary(100, other=(0, 4)))[0], (True, "note"))
        result, _, _ = self.verdict(self.summary(100, other=(0, 4)), counted=lambda path: True)
        self.assertEqual(result, (False, "1 files below 100 % regions: crates/b/src/lib.rs"))

    def test_a_report_with_no_counted_file_fails(self):
        expected = (False, "coverage report has no file of the crates it measures")
        self.assertEqual(self.verdict(self.summary(100), counted=lambda path: False)[0], expected)
        self.assertEqual(self.verdict({"data": [{"files": []}]})[0], expected)

    def test_no_report_fails(self):
        self.assertEqual(self.verdict(None)[0], (False, "cargo llvm-cov wrote no coverage report"))

    def test_a_failing_report_command_still_fails_and_prints_the_files(self):
        result, out, _ = self.verdict(self.summary(99), report=1)
        self.assertEqual(result, (False, "1 files below 100 % regions: crates/a/src/lib.rs"))
        self.assertEqual(out.splitlines(), ["crates/a/src/lib.rs: 99 of 100 regions"])

    def test_files_outside_the_root_do_not_count(self):
        self.assertEqual(gate.below_full_coverage(self.summary(100, other=(1, 1)), self.root), {})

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
        self.assertEqual(gate.workspace.unit_filter(self.root), "not (test(a)) and not (test(b))")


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


class StatementsTest(RepoCase):
    """What the short statements run."""

    def test_statement_6_has_no_generator_and_says_why(self):
        path = pathlib.Path(__file__).resolve().parent / "checks/legacy_wrapped.py"
        spec = importlib.util.spec_from_file_location("legacy_wrapped_statement_6", path)
        wrapped = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(wrapped)
        [check] = [c for c in wrapped.CHECKS if c.statement == 6]
        with mock.patch.object(gate, "run", side_effect=AssertionError("a generator ran")):
            self.assertEqual(check.covers("task", types.SimpleNamespace(paths=["a.rs"]))(self.log),
                             (True, "no generator to compare: ./x regs, the test firmware generator, and ./x docs-gen "
                                    "moved to legacy/tools/"))

    def test_no_statement_runs_vale(self):
        """Vale is the check `vale` of checks/docs.py (test_docs_checks.py)."""
        self.assertFalse(hasattr(gate, "style"))


class AllowListFlagsTest(RepoCase):
    """The allow-lists of a workspace's data (here the firmware workspace hardware/fw/) come from the working tree; each
    entry a change adds or removes since the run's base is flagged in the summary, and malformed data stops the run."""

    def setUp(self):
        super().setUp()
        self.fw_workspace("fw-lib", "fw-core", "fw-cli", "fw", "fw-target-test", host_binaries=("fw-cli",))

    def test_a_branch_that_exempts_a_crate_gets_it_and_the_summary_flags_it(self):
        code, _, summary = self.run_gate()
        self.assertEqual((code, "allow-list changes" in summary), (0, False), "the base holds the data of setUp")
        self.fw_workspace("fw-lib", "fw-core", "fw-cli", "fw", "fw-target-test", target_only=("fw-target-test",),
                          host_binaries=("fw-cli", "fw-lib"), base=False)
        code, out, summary = self.run_gate()
        at = summary.index("allow-list changes")
        self.assertEqual(summary[at:-1], ["allow-list changes", "   hardware/fw: added coverage_exempt: fw-lib",
                                          "   hardware/fw: removed coverage_exempt: fw"])
        self.assertRegex(summary[-1], r"^gate pass ", "a flag, not a failure")
        self.assertEqual(code, 0)
        self.assertIn("   hardware/fw: added coverage_exempt: fw-lib\n", out)

    def test_allow_list_changes_are_measured_from_the_runs_base(self):
        start = git(self.root, "rev-list", "--max-parents=0", "HEAD")
        out = io.StringIO()
        room = types.SimpleNamespace(f_bavail=10**12 // 4096, f_frsize=4096)
        with mock.patch.object(gate, "checks", return_value=self.passing()), \
                mock.patch("os.statvfs", return_value=room), contextlib.redirect_stdout(out):
            self.assertEqual(gate.main(["--tier", "milestone", "--base", start]), 0)
        summary = gate.SUMMARY.read_text().splitlines()
        self.assertEqual(summary[summary.index("allow-list changes") + 1:-1], [
            "   hardware/fw: added coverage_exempt: fw", "   hardware/fw: added coverage_exempt: fw-cli",
            "   hardware/fw: added coverage_exempt: fw-target-test"], "a base without the data: every entry is added")

    def test_a_deleted_workspace_shows_its_entries_as_removed(self):
        shutil.rmtree(self.root / "hardware/fw")
        code, _, summary = self.run_gate()
        self.assertEqual(summary[summary.index("allow-list changes") + 1:-1], [
            "   hardware/fw: removed coverage_exempt: fw", "   hardware/fw: removed coverage_exempt: fw-cli",
            "   hardware/fw: removed coverage_exempt: fw-target-test"])
        self.assertEqual(code, 0)

    def test_malformed_workspace_data_stops_the_run_before_any_check(self):
        manifest = self.root / "hardware/fw/Cargo.toml"
        manifest.write_text(manifest.read_text() + 'binaries = ["fw"]\n')
        with mock.patch.object(gate, "checks") as checks, contextlib.redirect_stdout(io.StringIO()), \
                self.assertRaises(SystemExit) as stop:
            gate.main(["--tier", "milestone"])
        self.assertEqual(str(stop.exception), "gate: hardware/fw/Cargo.toml: workspace.metadata.gate: unknown key binaries")
        checks.assert_not_called()
        self.assertFalse(gate.SUMMARY.exists())


if __name__ == "__main__":
    unittest.main()
