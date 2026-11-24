"""`./x merge` on a real git repository with a bare local remote as origin; the gate is a stand-in."""
import contextlib, importlib.machinery, importlib.util, io, pathlib, signal, subprocess, sys, tempfile, unittest
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parents[2]
loader = importlib.machinery.SourceFileLoader("x_script", str(ROOT / "x"))
spec = importlib.util.spec_from_loader("x_script", loader)
x = importlib.util.module_from_spec(spec)
loader.exec_module(x)


def git(cwd, *args):
    return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false", *args],
                          cwd=cwd, check=True, capture_output=True, text=True, timeout=60).stdout.strip()


class MergeTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        base = pathlib.Path(tmp.name)
        self.origin, self.work, self.other = base / "origin.git", base / "work", base / "other"
        git(base, "init", "-q", "--bare", "-b", "main", str(self.origin))
        git(base, "clone", "-q", str(self.origin), str(self.work))
        git(self.work, "checkout", "-q", "-b", "main")
        (self.work / ".gitignore").write_text("target/\n")  # as the real repository: the gate links into target/
        self.commit(self.work, "a.txt", "start")
        git(self.work, "push", "-q", "origin", "main")
        git(self.work, "checkout", "-q", "-b", "topic")
        git(base, "clone", "-q", "-b", "main", str(self.origin), str(self.other))
        self.start = self.main()

    def commit(self, repo, name, text):
        (repo / name).write_text(text)
        git(repo, "add", "-A")
        git(repo, "commit", "-q", "-m", name)
        return git(repo, "rev-parse", "HEAD")

    def main(self):
        return git(self.origin, "rev-parse", "main")

    def merge(self, gate=lambda: 0):
        return x.merge(self.work, gate)

    def test_success_pushes_the_recorded_commit(self):
        head = self.commit(self.work, "b.txt", "change")
        self.assertEqual(self.merge(), (0, f"merged {head}"))
        self.assertEqual(self.main(), head)

    def test_the_gate_runs_on_the_tree_that_is_pushed(self):
        head, seen = self.commit(self.work, "b.txt", "change"), []

        def gate():
            seen.append(git(self.work, "rev-parse", "HEAD"))
            return 0

        self.merge(gate)
        self.assertEqual(seen, [head])

    def test_a_dirty_tree_is_refused_before_the_gate(self):
        self.commit(self.work, "b.txt", "change")
        for name, text in (("a.txt", "edited"), ("new.txt", "untracked")):
            (self.work / name).write_text(text)
            code, line = self.merge(lambda: self.fail("the gate ran"))
            self.assertEqual((code, line), (1, "merge refused: uncommitted changes or untracked files"))
            git(self.work, "checkout", "-q", "--", ".")
            (self.work / "new.txt").unlink(missing_ok=True)
        self.assertEqual(self.main(), self.start)

    def test_behind_main_is_refused_before_the_gate(self):
        self.commit(self.work, "b.txt", "change")
        self.commit(self.other, "c.txt", "other")
        git(self.other, "push", "-q", "origin", "main")
        moved = self.main()
        code, line = self.merge(lambda: self.fail("the gate ran"))
        self.assertEqual((code, line), (1, "merge refused: HEAD does not contain origin/main; sync first"))
        self.assertEqual(self.main(), moved)

    def test_a_failed_gate_pushes_nothing(self):
        self.commit(self.work, "b.txt", "change")
        self.assertEqual(self.merge(lambda: 1), (1, "merge refused: gate failed (exit 1); nothing pushed"))
        self.assertEqual(self.main(), self.start)

    def test_a_commit_made_during_the_gate_pushes_nothing(self):
        self.commit(self.work, "b.txt", "change")

        def gate():
            self.commit(self.work, "c.txt", "during")
            return 0

        self.assertEqual(self.merge(gate),
                         (1, "merge refused: HEAD moved or the tree went dirty during the gate; nothing pushed"))
        self.assertEqual(self.main(), self.start)

    def test_a_tree_gone_dirty_during_the_gate_pushes_nothing(self):
        self.commit(self.work, "b.txt", "change")

        def gate():
            (self.work / "a.txt").write_text("edited during the gate")
            return 0

        self.assertEqual(self.merge(gate),
                         (1, "merge refused: HEAD moved or the tree went dirty during the gate; nothing pushed"))
        self.assertEqual(self.main(), self.start)

    def test_a_refused_push_is_reported(self):
        self.commit(self.work, "b.txt", "change")

        def gate():  # main moves while the gate runs
            self.commit(self.other, "c.txt", "other")
            git(self.other, "push", "-q", "origin", "main")
            return 0

        code, line = self.merge(gate)
        self.assertEqual(code, 1)
        self.assertRegex(line, r"^merge refused: push failed: .*; sync, gate, try again$")
        self.assertNotEqual(self.main(), git(self.work, "rev-parse", "HEAD"))

    def test_a_failed_fetch_is_refused(self):
        self.commit(self.work, "b.txt", "change")
        git(self.work, "remote", "set-url", "origin", str(self.origin.parent / "gone.git"))
        code, line = self.merge(lambda: self.fail("the gate ran"))
        self.assertEqual(code, 1)
        self.assertRegex(line, r"^merge refused: fetch failed: ")

    def failing(self, word, nth=1, result=None):
        """subprocess.run in which call NTH of `git WORD` by merge gives RESULT: (exit code, stdout, stderr)."""
        real, seen = subprocess.run, []
        code, out, err = result or (128, "", "fatal: broken")

        def run(argv, **kw):
            if argv[:2] == ["git", word]:
                seen.append(argv)
                if len(seen) == nth:
                    return subprocess.CompletedProcess(argv, code, out, err)
            return real(argv, **kw)

        return mock.patch.object(subprocess, "run", run)

    def refused_before_the_gate(self, word, result, line):
        with self.failing(word, 1, result):
            self.assertEqual(self.merge(lambda: self.fail("the gate ran")), (1, line))
        self.assertEqual(self.main(), self.start, "main is where it was")

    def test_a_failed_rev_parse_is_refused_and_main_stays(self):
        self.commit(self.work, "b.txt", "change")
        self.refused_before_the_gate("rev-parse", None, "merge refused: git rev-parse failed: fatal: broken")

    def test_a_head_that_is_not_40_hex_characters_is_refused(self):
        self.commit(self.work, "b.txt", "change")
        for head in ("", "abc", "g" * 40, "A" * 40, "a" * 41, "a" * 39, "a" * 40 + " b"):
            with self.subTest(head=head):
                self.refused_before_the_gate("rev-parse", (0, head + "\n", ""), f"merge refused: HEAD is not a commit id: {head!r}")

    def test_a_failed_status_is_refused(self):
        self.commit(self.work, "b.txt", "change")
        self.refused_before_the_gate("status", None, "merge refused: git status failed: fatal: broken")

    def test_a_failed_merge_base_is_refused(self):
        self.commit(self.work, "b.txt", "change")
        self.refused_before_the_gate("merge-base", None, "merge refused: git merge-base failed: fatal: broken")

    def test_a_git_failure_after_the_gate_pushes_nothing(self):
        for word, line in (("status", "merge refused: git status failed: fatal: broken"),
                           ("rev-parse", "merge refused: git rev-parse failed: fatal: broken")):
            with self.subTest(word=word):
                self.commit(self.work, f"{word}.txt", "change")
                with self.failing(word, 2):
                    self.assertEqual(self.merge(), (1, line))
                self.assertEqual(self.main(), self.start)

    def test_a_git_timeout_is_refused(self):
        self.commit(self.work, "b.txt", "change")
        hang = subprocess.TimeoutExpired("git", x.GIT_TIMEOUT)
        with mock.patch.object(subprocess, "run", side_effect=hang):
            code, line = self.merge(lambda: self.fail("the gate ran"))
        self.assertEqual((code, line), (1, f"merge refused: fetch failed: timeout after {x.GIT_TIMEOUT} s"))
        self.assertEqual(self.main(), self.start)

    def test_no_git_command_can_wait_on_stdin_or_forever(self):
        real, seen = subprocess.run, []

        def run(argv, **kw):
            if argv[0] == "git":
                seen.append(kw)
            return real(argv, **kw)

        self.commit(self.work, "b.txt", "change")
        with mock.patch.object(subprocess, "run", run):
            self.assertEqual(self.merge()[0], 0)
        self.assertTrue(seen)
        for kw in seen:
            self.assertEqual((kw["stdin"], kw["timeout"]), (subprocess.DEVNULL, x.GIT_TIMEOUT))

    def x_merge(self, gate_exit):
        """`./x merge` through main on the repository of the test: (exit code, line, the argvs of the gate's processes).
        The gate's process is a stand-in exiting with GATE_EXIT; merge's own git commands run."""
        argvs, out, real_popen = [], io.StringIO(), subprocess.Popen

        def popen(argv, *a, **kw):
            if list(argv)[:1] == ["git"]:
                return real_popen(argv, *a, **kw)
            argvs.append(list(map(str, argv)))
            proc = mock.Mock()
            proc.wait.return_value = proc.poll.return_value = gate_exit
            return proc

        for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):  # the gate's run sets its handlers
            self.addCleanup(signal.signal, sig, signal.getsignal(sig))
        with mock.patch.object(x, "ROOT", self.work), mock.patch.object(x.subprocess, "Popen", popen), \
                mock.patch.object(x, "polite_memory_bytes", return_value=1 << 34), \
                mock.patch.object(sys, "argv", ["x", "merge"]), contextlib.redirect_stdout(out), \
                self.assertRaises(SystemExit) as done:
            x.main()
        return done.exception.code, out.getvalue().strip(), argvs

    def test_x_merge_dispatches_the_real_gate_and_a_red_gate_pushes_nothing(self):
        self.commit(self.work, "b.txt", "change")
        code, line, argvs = self.x_merge(1)
        self.assertEqual((code, line), (1, "merge refused: gate failed (exit 1); nothing pushed"))
        self.assertEqual(len(argvs), 1)
        self.assertEqual(argvs[0][-7:], ["uv", "run", "--no-project", "--script",
                                         str(self.work / "tools/gate/gate.py"), "--tier", "milestone"])
        self.assertEqual(self.main(), self.start)

    def test_x_merge_pushes_after_a_green_gate(self):
        head = self.commit(self.work, "b.txt", "change")
        self.assertEqual(self.x_merge(0)[:2], (0, f"merged {head}"))
        self.assertEqual(self.main(), head)


class CommandsTest(unittest.TestCase):
    def test_the_gate_links_the_unicorn_pc_before_it_runs(self):
        """As `./x cargo` does (test_native.py), so the gate's cargo finds Unicorn's .pc."""
        for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
            self.addCleanup(signal.signal, sig, signal.getsignal(sig))
        calls = mock.Mock()
        calls.Popen.return_value.wait.return_value = 0
        calls.Popen.return_value.poll.return_value = 0
        with mock.patch.object(x, "link_unicorn_pc", calls.link_unicorn_pc), \
                mock.patch.object(x.subprocess, "Popen", calls.Popen), \
                mock.patch.object(x, "gate_command", lambda args, unit: ["gate", *args]):
            self.assertEqual(x.gate_code(["--tier", "milestone"]), 0)
        calls.link_unicorn_pc.assert_called_once_with(x.ROOT, x.CACHE)
        names = [c[0] for c in calls.mock_calls]
        self.assertLess(names.index("link_unicorn_pc"), names.index("Popen"))

    def test_the_commands_of_the_design(self):
        words = {line.split()[1] for line in x.__doc__.splitlines() if line.startswith("  ./x ")}
        self.assertEqual(words, {"env", "hw", "tools", "cargo", "gate", "test-tools", "merge", "mutants", "corpus",
                                 "vectors", "bench", "perf", "perf-baseline"})

    def dispatch(self, *argv):
        calls = []

        def in_env(args, env=(), opts=(), share=True, low_priority=True):
            calls.append(args)
            return 0

        with mock.patch.object(x, "run_in_env_code", in_env), mock.patch.object(x, "image", return_value="i"), \
                mock.patch.object(sys, "argv", ["x", *argv]), self.assertRaises(SystemExit) as done:
            x.main()
        self.assertEqual(done.exception.code, 0)
        return calls[0]

    def test_each_command_runs_its_tool_in_the_container(self):
        """`./x mutants` and `./x perf-baseline` run natively (test_speed_firmware.py, NativeCommandsTest), and so do
        `./x gate` and `./x merge`'s gate (test_native_tools.py)."""
        self.assertEqual(self.dispatch("vectors", "check"), ["cargo", "run", "-q", "-p", "oracle-unicorn", "--bin", "l1", "--", "check"])

    def test_a_tool_test_directory_that_times_out_is_killed_with_its_group_and_the_rest_run(self):
        argvs = [["uv", "-s", "/a"], ["uv", "-s", "/b"]]
        procs = {}

        def popen(argv, **kw):
            self.assertTrue(kw["start_new_session"])
            proc = mock.Mock(pid=len(procs) + 100)
            if argv[-1] == "/a":
                proc.wait.side_effect = [subprocess.TimeoutExpired(argv, x.TOOL_TEST_TIMEOUT), -9]
            else:
                proc.wait.return_value = 0
            procs[argv[-1]] = proc
            return proc

        err = io.StringIO()
        with mock.patch.object(x, "tool_test_argvs", return_value=argvs), \
                mock.patch.object(x.subprocess, "Popen", side_effect=popen), \
                mock.patch.object(x.os, "killpg") as killpg, contextlib.redirect_stderr(err):
            self.assertEqual(x.test_tools_code([]), 1)
        self.assertEqual(list(procs), ["/a", "/b"])
        procs["/a"].wait.assert_any_call(timeout=x.TOOL_TEST_TIMEOUT)
        killpg.assert_called_once_with(100, x.signal.SIGKILL)
        self.assertEqual(err.getvalue(), f"test-tools: /a: timeout after {x.TOOL_TEST_TIMEOUT} s\n")

    def test_a_tool_test_path_that_doesnt_exist_is_a_one_line_error(self):
        with tempfile.TemporaryDirectory() as d, \
                self.assertRaisesRegex(SystemExit, r"^test-tools: no such path: .*/gone\.py$"):
            x.tool_test_argvs(x.ROOT, [d, f"{d}/gone.py"])

    def packages_tree(self, listed):
        """A temporary tree: its lock, and tools/a/ with a test module and the test-packages.txt LISTED."""
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = pathlib.Path(tmp.name)
        (root / "env").mkdir()
        (root / "env/python-requirements.lock").write_text("anytree==2.13.0\npyusb==1.3.1\nPyYAML==6.0.3\n")
        (root / "tools/a").mkdir(parents=True)
        (root / "tools/a/test_one.py").write_text("")
        (root / "tools/a/test-packages.txt").write_text(listed)
        return root

    def test_a_test_directory_gets_the_packages_it_lists_at_their_pinned_versions(self):
        root = self.packages_tree("# what the tests import\npyusb\n\npyyaml  # any case\n")
        [argv] = x.tool_test_argvs(root, [])
        self.assertEqual(argv[:8], ["uv", "run", "--no-project", "--with", "pyusb==1.3.1", "--with", "PyYAML==6.0.3",
                                    "python"])

    def test_a_listed_package_the_lock_lacks_is_a_one_line_error(self):
        root = self.packages_tree("pyusb\nnot-pinned\n")
        with self.assertRaisesRegex(SystemExit, r"^test-tools: .*test-packages\.txt: not-pinned is not pinned in "
                                    r"env/python-requirements\.lock$"):
            x.tool_test_argvs(root, [])

    def test_old_commands_are_gone(self):
        for old in ("l1", "status", "full", "warm", "step", "gate-wait"):
            with mock.patch.object(sys, "argv", ["x", old]), self.assertRaisesRegex(SystemExit, "unknown command"):
                x.main()


if __name__ == "__main__":
    unittest.main()
