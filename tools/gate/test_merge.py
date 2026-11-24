"""`./x merge`'s merge step (x's `merge`) on a real git repository with a bare local remote as origin, the gate a stand-in;
and the lock around it (x's `merge_code`) beyond the oracle tests of test_native_tools.py, with stand-ins of `ch`."""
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

    def test_main_that_moved_comes_in_before_the_gate(self):
        topic = self.commit(self.work, "b.txt", "change")
        moved = self.commit(self.other, "c.txt", "other")
        git(self.other, "push", "-q", "origin", "main")
        seen = []

        def gate():
            seen.append(git(self.work, "rev-parse", "HEAD"))
            return 0

        code, line = self.merge(gate)
        self.assertEqual((code, line), (0, f"merged {seen[0]}"))
        self.assertEqual(self.main(), seen[0])
        for commit in (topic, moved):
            git(self.work, "merge-base", "--is-ancestor", commit, seen[0])

    def test_a_conflict_with_main_refuses_before_the_gate_and_leaves_the_branch_as_it_was(self):
        topic = self.commit(self.work, "a.txt", "mine")
        self.commit(self.other, "a.txt", "theirs")
        git(self.other, "push", "-q", "origin", "main")
        moved = self.main()
        code, line = self.merge(lambda: self.fail("the gate ran"))
        self.assertEqual(code, 1)
        self.assertRegex(line, r"^merge refused: origin/main does not merge cleanly \(.*\); the branch is as it was$")
        self.assertEqual((git(self.work, "rev-parse", "HEAD"), git(self.work, "status", "--porcelain")), (topic, ""))
        self.assertFalse((self.work / ".git/MERGE_HEAD").exists())
        self.assertEqual(self.main(), moved)

    def test_a_conflict_whose_abort_fails_says_so(self):
        topic = self.commit(self.work, "a.txt", "mine")
        self.commit(self.other, "a.txt", "theirs")
        git(self.other, "push", "-q", "origin", "main")
        with self.failing("merge", 2):
            code, line = self.merge(lambda: self.fail("the gate ran"))
        self.assertEqual((code, line), (1, "merge refused: origin/main does not merge cleanly, and git merge --abort "
                                           "failed: fatal: broken"))
        self.assertEqual(git(self.work, "rev-parse", "HEAD"), topic, "the step's restore aborted the merge")
        self.assertFalse((self.work / ".git/MERGE_HEAD").exists())

    def moved_main(self):
        """A commit of another workspace on origin/main, so bringing it in makes a merge commit; the branch's HEAD."""
        topic = self.commit(self.work, "b.txt", "change")
        self.commit(self.other, "c.txt", "other")
        git(self.other, "push", "-q", "origin", "main")
        return topic

    def assert_back_at(self, topic):
        """The branch is back where it was before origin/main came in: no merge commit, no merge in progress, clean."""
        self.assertEqual(git(self.work, "rev-parse", "HEAD"), topic)
        self.assertFalse((self.work / ".git/MERGE_HEAD").exists())
        self.assertEqual(git(self.work, "status", "--porcelain"), "")

    def test_a_failed_gate_pushes_nothing_and_puts_the_branch_back(self):
        topic, moved = self.moved_main(), self.main()
        self.assertEqual(self.merge(lambda: 1), (1, "merge refused: gate failed (exit 1); nothing pushed"))
        self.assertEqual(self.main(), moved)
        self.assert_back_at(topic)

    def test_a_commit_made_during_a_red_gate_stays(self):
        self.moved_main()
        made = []

        def gate():
            made.append(self.commit(self.work, "d.txt", "during"))
            return 1

        with contextlib.redirect_stderr(io.StringIO()) as err:
            self.assertEqual(self.merge(gate), (1, "merge refused: gate failed (exit 1); nothing pushed"))
        self.assertEqual(git(self.work, "rev-parse", "HEAD"), made[0])
        self.assertEqual(err.getvalue().count("\n"), 1, err.getvalue())
        self.assertIn(f"HEAD moved to {made[0]} during the merge, and the branch keeps it", err.getvalue())

    def test_an_interrupt_during_the_gate_pushes_nothing_and_puts_the_branch_back(self):
        topic, moved = self.moved_main(), self.main()

        def gate():
            self.assertNotEqual(git(self.work, "rev-parse", "HEAD"), topic, "main came in before the gate")
            raise SystemExit(143)

        with self.assertRaises(SystemExit):
            self.merge(gate)
        self.assertEqual(self.main(), moved)
        self.assert_back_at(topic)

    def test_a_second_signal_during_the_restore_doesnt_cut_it_short(self):
        topic = self.moved_main()
        for sig in x.STOP_SIGNALS:
            self.addCleanup(signal.signal, sig, signal.getsignal(sig))
            signal.signal(sig, lambda signum, frame: sys.exit(128 + signum))  # as the step's and the gate's handlers
        real = subprocess.run

        def run(argv, **kw):
            if argv[:2] == ["git", "reset"]:
                x.os.kill(x.os.getpid(), signal.SIGTERM)  # the second signal, as the restore begins its reset
            return real(argv, **kw)

        def gate():
            raise SystemExit(143)

        with mock.patch.object(subprocess, "run", run), self.assertRaises(SystemExit) as done:
            self.merge(gate)
        self.assertEqual(done.exception.code, 143)
        self.assert_back_at(topic)

    def test_an_interrupt_during_the_merge_of_main_aborts_it(self):
        topic = self.commit(self.work, "a.txt", "mine")
        self.commit(self.other, "a.txt", "theirs")
        git(self.other, "push", "-q", "origin", "main")
        real = subprocess.run

        def run(argv, **kw):
            result = real(argv, **kw)
            if argv[:3] == ["git", "merge", "--no-edit"]:
                raise SystemExit(143)  # the signal comes as git stops on the conflict
            return result

        with mock.patch.object(subprocess, "run", run), self.assertRaises(SystemExit):
            self.merge(lambda: self.fail("the gate ran"))
        self.assert_back_at(topic)

    def test_a_restore_that_fails_says_so_on_stderr(self):
        self.moved_main()
        with self.failing("reset", 1), contextlib.redirect_stderr(io.StringIO()) as err:
            self.assertEqual(self.merge(lambda: 1)[0], 1)
        self.assertRegex(err.getvalue(), r"^x merge: the branch is not back at [0-9a-f]{40}: git reset --keep failed: "
                                         r"fatal: broken\n$")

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

    def test_a_refused_push_is_reported_and_puts_the_branch_back(self):
        topic = self.commit(self.work, "b.txt", "change")

        def gate():  # main moves while the gate runs
            self.commit(self.other, "c.txt", "other")
            git(self.other, "push", "-q", "origin", "main")
            return 0

        code, line = self.merge(gate)
        self.assertEqual(code, 1)
        self.assertRegex(line, r"^merge refused: push failed: .*; ./x merge again$")
        self.assertNotEqual(self.main(), git(self.work, "rev-parse", "HEAD"))
        self.assert_back_at(topic)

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

    def test_a_git_merge_that_fails_before_it_starts_is_refused(self):
        self.commit(self.work, "b.txt", "change")
        self.refused_before_the_gate("merge", None, "merge refused: git merge failed: fatal: broken")

    def test_a_git_failure_after_the_gate_pushes_nothing(self):
        for word, line in (("status", "merge refused: git status failed: fatal: broken"),
                           ("rev-parse", "merge refused: git rev-parse failed: fatal: broken")):
            with self.subTest(word=word):
                self.commit(self.work, f"{word}.txt", "change")
                with self.failing(word, 3):  # the third look at the tree: after the merge of main and the gate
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
        """The merge step `./x merge-step specs/m.md` (what `./x merge` runs under the lock) through main on the
        repository of the test: (exit code, line, the argvs of the gate's processes). The gate's process is a stand-in
        exiting with GATE_EXIT; merge's own git commands run."""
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
        status = self.work.parent / "status"  # the token merge_locked_code gives the step
        with mock.patch.object(x, "ROOT", self.work), mock.patch.object(x.subprocess, "Popen", popen), \
                mock.patch.dict(x.os.environ, {x.MERGE_STATUS: str(status)}), \
                mock.patch.object(x, "polite_memory_bytes", return_value=1 << 34), \
                mock.patch.object(sys, "argv", ["x", x.MERGE_STEP, "specs/m.md"]), contextlib.redirect_stdout(out), \
                self.assertRaises(SystemExit) as done:
            x.main()
        return done.exception.code, out.getvalue().strip(), argvs

    def test_x_merge_dispatches_the_real_gate_and_a_red_gate_pushes_nothing(self):
        self.commit(self.work, "b.txt", "change")
        code, line, argvs = self.x_merge(1)
        self.assertEqual((code, line), (1, "merge refused: gate failed (exit 1); nothing pushed"))
        self.assertEqual(len(argvs), 1)
        self.assertEqual(argvs[0][-9:], ["uv", "run", "--no-project", "--script",
                                         str(self.work / "tools/gate/gate.py"), "--tier", "milestone", "--plan",
                                         "specs/m.md"])
        self.assertEqual(self.main(), self.start)

    def test_x_merge_pushes_after_a_green_gate(self):
        head = self.commit(self.work, "b.txt", "change")
        self.assertEqual(self.x_merge(0)[:2], (0, f"merged {head}"))
        self.assertEqual(self.main(), head)


class LockTest(unittest.TestCase):
    """x's `merge_code` in this process, ROOT a temporary directory, with a stand-in `ch` first on PATH that never
    starts the merge step the way a lock refusal does (the waiting and the merge under the lock are
    test_native_tools.py's)."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = pathlib.Path(tmp.name)
        self.bin = self.root / "bin"
        self.bin.mkdir()
        for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):  # run_container sets its handlers
            self.addCleanup(signal.signal, sig, signal.getsignal(sig))

    def ch(self, body):
        """The stand-in `ch`: a Python script with BODY, its arguments in `args` and the merge step's status file (its
        MERGE_STATUS) in `status`."""
        path = self.bin / "ch"
        path.write_text(f"#!{sys.executable}\nimport os, sys, time\nargs = sys.argv[1:]\n"
                        f"status = os.environ[{x.MERGE_STATUS!r}]\n{body}\n")
        path.chmod(0o755)

    def merge_code(self, *argv):
        """(exit code, stdout) of merge_code(ARGV)."""
        out = io.StringIO()
        with mock.patch.object(x, "ROOT", self.root), contextlib.redirect_stdout(out), \
                mock.patch.dict(x.os.environ, {"PATH": f"{self.bin}{x.os.pathsep}{x.os.environ['PATH']}"}):
            code = x.merge_code(list(argv))
        return code, out.getvalue()

    def test_a_ch_error_other_than_a_held_lock_refuses_at_once_in_one_line(self):
        """Refused by ch's error, not by the start timeout and without a second try: the stand-in runs exactly once."""
        runs = self.root / "ch-runs"
        self.ch(f"open({str(runs)!r}, 'a').write('run\\n')\n"
                'print(\'{"error": "usage: ch lock run <name>", "exitCode": 2}\', file=sys.stderr)\nsys.exit(2)')
        start = x.time.monotonic()
        self.assertEqual(self.merge_code("m.md"), (1, "merge refused: lock main-merge not taken: usage: ch lock run "
                                                      "<name>\n"))
        self.assertLess(x.time.monotonic() - start, x.LOCK_START_TIMEOUT / 2)
        self.assertEqual(runs.read_text(), "run\n")

    def test_a_ch_that_never_starts_the_merge_refuses_in_one_line(self):
        self.ch("time.sleep(30)")
        with mock.patch.object(x, "LOCK_START_TIMEOUT", 0.5):
            self.assertEqual(self.merge_code("m.md"), (1, "merge refused: lock main-merge not taken: `ch lock run` did "
                                                          "not start the merge within 0.5 s\n"))

    def test_a_merge_step_without_an_exit_status_refuses_in_one_line(self):
        self.ch("open(status, 'w').write('12345\\n')")  # the step's start, no end
        self.assertEqual(self.merge_code("m.md"), (1, "merge refused: the merge step ended without an exit status\n"))

    def test_a_target_that_is_a_file_refuses_in_one_line(self):
        self.ch("sys.exit(0)")
        (self.root / "target").write_text("")
        self.assertEqual(self.merge_code("m.md"), (1, f"merge refused: lock main-merge not taken: {self.root / 'target'}"
                                                      f": File exists\n"))

    def test_a_merge_without_its_milestone_file_or_with_two_is_a_usage_error(self):
        for argv in ((), ("a.md", "b.md")):
            with self.subTest(argv=argv), contextlib.redirect_stderr(io.StringIO()) as err:
                self.assertEqual(self.merge_code(*argv), (1, ""))
            self.assertEqual(err.getvalue(), "x merge: usage: ./x merge MILESTONE_FILE\n")


# A stand-in `ch lock run`: holds the lock in $FAKE_STATE/holder while it runs the command. Like the real `ch`, it ends
# only after the command does: it ignores SIGTERM (a SIGTERM to the whole process group and run_container's own one
# reach it; `./x merge` signals the step itself), waits for the command, keeps a copy of the step's status file in
# $FAKE_STATE/status-seen in one step (a rename), and releases the lock, all before it exits, which `./x merge` awaits.
SIGNAL_CH = f"""#!{sys.executable}
import os, pathlib, signal, subprocess, sys
signal.signal(signal.SIGTERM, signal.SIG_IGN)
holder = pathlib.Path(os.environ["FAKE_STATE"]) / "holder"
args = sys.argv[1:]
holder.write_text("me")
subprocess.run(args[args.index("--") + 1:])
status = pathlib.Path(os.environ["SIM_MERGE_STATUS"])
if status.exists():
    seen = holder.parent / "status-seen.tmp"
    seen.write_text(status.read_text())
    os.replace(seen, holder.parent / "status-seen")
holder.unlink()
"""
# A stand-in gate scope (systemd-run) that marks its start and then runs until it is killed.
SLOW_GATE = f"""#!{sys.executable}
import os, pathlib, time
(pathlib.Path(os.environ["FAKE_STATE"]) / "gate-started").write_text("")
time.sleep(60)
"""


class StepTest(unittest.TestCase):
    """The merge step as a process: `x merge-step` called directly, and SIGTERM to `./x merge` while its gate runs; a
    copy of x in a temporary repository with a bare local origin, and stand-ins of `ch`, `systemd-run`, and
    `systemctl` first on PATH."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        base = pathlib.Path(tmp.name)
        self.origin, self.work, self.other = base / "origin.git", base / "work", base / "other"
        self.state, bin_dir = base / "state", base / "bin"
        self.state.mkdir()
        bin_dir.mkdir()
        git(base, "init", "-q", "--bare", "-b", "main", str(self.origin))
        git(base, "clone", "-q", str(self.origin), str(self.work))
        git(self.work, "checkout", "-q", "-b", "main")
        (self.work / "x").write_bytes((ROOT / "x").read_bytes())
        (self.work / ".gitignore").write_text("target/\n")
        git(self.work, "add", "-A")
        git(self.work, "commit", "-q", "-m", "start")
        git(self.work, "push", "-q", "origin", "main")
        git(self.work, "checkout", "-q", "-b", "topic")
        (self.work / "b.txt").write_text("change\n")
        git(self.work, "add", "-A")
        git(self.work, "commit", "-q", "-m", "change")
        self.topic = git(self.work, "rev-parse", "HEAD")
        git(base, "clone", "-q", "-b", "main", str(self.origin), str(self.other))
        (self.other / "c.txt").write_text("other\n")
        git(self.other, "add", "-A")
        git(self.other, "commit", "-q", "-m", "other")
        git(self.other, "push", "-q", "origin", "main")
        self.moved = git(self.origin, "rev-parse", "main")
        for name, text in (("ch", SIGNAL_CH), ("systemd-run", SLOW_GATE), ("systemctl", "#!/bin/sh\nexit 0\n")):
            (bin_dir / name).write_text(text)
            (bin_dir / name).chmod(0o755)
        ident = {k: v for k in ("GIT_AUTHOR", "GIT_COMMITTER") for k, v in ((f"{k}_NAME", "t"), (f"{k}_EMAIL", "t@x"))}
        self.env = {"PATH": f"{bin_dir}{x.os.pathsep}/usr/bin:/bin", "HOME": str(base), "FAKE_STATE": str(self.state),
                    **ident}

    def test_the_step_called_directly_refuses_in_one_line(self):
        r = subprocess.run([sys.executable, str(self.work / "x"), x.MERGE_STEP, "specs/m.md"], cwd=self.work,
                           env=self.env, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=30)
        self.assertEqual((r.returncode, r.stdout, r.stderr),
                         (1, f"merge refused: ./x {x.MERGE_STEP} runs only under ./x merge, which holds the lock "
                             f"{x.MERGE_LOCK}\n", ""))
        self.assertFalse((self.state / "gate-started").exists())
        self.assertEqual(git(self.work, "rev-parse", "HEAD"), self.topic)

    def interrupt_during_the_gate(self, signal_it):
        """`./x merge` in a session of its own, SIGNAL_IT(proc) once its gate runs; asserts the end every interrupt
        must reach: nothing pushed, the branch back, no merge in progress, the step's exit code in its status file,
        and the lock released."""
        proc = subprocess.Popen([sys.executable, str(self.work / "x"), "merge", "specs/m.md"], cwd=self.work,
                                env=self.env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                stderr=subprocess.PIPE, text=True, start_new_session=True)
        self.addCleanup(lambda: proc.poll() is None and proc.kill())
        deadline = x.time.monotonic() + 30
        while not (self.state / "gate-started").exists():
            self.assertLess(x.time.monotonic(), deadline, "the gate never started")
            self.assertIsNone(proc.poll(), proc.stderr.read() if proc.poll() is not None else "")
            x.time.sleep(0.05)
        self.assertNotEqual(git(self.work, "rev-parse", "HEAD"), self.topic, "main came in before the gate")
        signal_it(proc)
        _, err = proc.communicate(timeout=60)
        self.assertEqual(proc.returncode, 128 + signal.SIGTERM, err)
        self.assertNotIn("not back", err)
        self.assertEqual((self.state / "status-seen").read_text().split()[1], str(128 + signal.SIGTERM))
        self.assertEqual(git(self.origin, "rev-parse", "main"), self.moved, "nothing pushed")
        self.assertEqual(git(self.work, "rev-parse", "HEAD"), self.topic, "the merge commit is gone")
        self.assertFalse((self.work / ".git/MERGE_HEAD").exists())
        self.assertEqual(git(self.work, "status", "--porcelain"), "")
        self.assertFalse((self.state / "holder").exists(), "the lock main-merge is still held")

    def test_sigterm_during_the_gate_pushes_nothing_puts_the_branch_back_and_releases_the_lock(self):
        self.interrupt_during_the_gate(lambda proc: proc.send_signal(signal.SIGTERM))

    def test_sigterm_to_the_whole_process_group_still_puts_the_branch_back(self):
        """Every process of the merge gets the signal at once, and stop_merge_step sends the step a second one."""
        self.interrupt_during_the_gate(lambda proc: x.os.killpg(proc.pid, signal.SIGTERM))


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
        self.assertEqual(words, {"env", "hw", "tools", "cargo", "gate", "test-tools", "hook", "merge", "mutants",
                                 "corpus", "vectors", "bench", "perf", "perf-baseline"})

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
        # The root has no Cargo.toml: `oracle-unicorn` is a crate of the legacy workspace.
        self.assertEqual(self.dispatch("vectors", "check"),
                         ["cargo", "run", "-q", "--manifest-path", str(x.ROOT / "legacy/Cargo.toml"), "-p",
                          "oracle-unicorn", "--bin", "l1", "--", "check"])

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
