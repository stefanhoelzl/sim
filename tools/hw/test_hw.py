"""`./x hw` with a fake `ch` and a fake `podman`, and `hw.py flash` and `test` with fake tools and a fake USB seam, on
temporary repositories."""
import contextlib, ctypes, errno, importlib.machinery, importlib.util, io, json, os, pathlib, re, shutil, signal
import subprocess, sys, tempfile, threading, time, types, unittest
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/hw"))
import hw  # noqa: E402

loader = importlib.machinery.SourceFileLoader("x_script", str(ROOT / "x"))
spec = importlib.util.spec_from_loader("x_script", loader)
x = importlib.util.module_from_spec(spec)
loader.exec_module(x)

PY = sys.executable

# The fake `ch` mirrors `ch guide` "Locks": `lock run <name> <reason> --no-wait -- <cmd>` runs cmd and exits with its
# code while the lock is free or this workspace's; when another workspace holds it, it prints the JSON error on stderr,
# exits 5, and runs nothing. State: $FAKE_STATE/holder (the holding workspace), calls in $FAKE_STATE/ch.jsonl, its
# process IDs in $FAKE_STATE/ch.pids. $FAKE_CH_SAY: a line it prints on stderr before it runs the command.
FAKE_CH = f"""#!{PY}
import json, os, pathlib, sys
state = pathlib.Path(os.environ["FAKE_STATE"])
with open(state / "ch.jsonl", "a") as f:
    f.write(json.dumps(sys.argv[1:]) + "\\n")
with open(state / "ch.pids", "a") as f:
    f.write(f"{{os.getpid()}}\\n")
args = sys.argv[1:]
assert args[:2] == ["lock", "run"] and "--no-wait" in args, args
name, cmd = args[2], args[args.index("--") + 1:]
holder = state / "holder"
if holder.exists() and holder.read_text() != "me":
    print(json.dumps({{"error": f"lock {{name}} is held by workspace {{holder.read_text()}}", "exitCode": 5}}),
          file=sys.stderr)
    sys.exit(5)
if say := os.environ.get("FAKE_CH_SAY"):
    print(say, file=sys.stderr, flush=True)
os.execvp(cmd[0], cmd)
"""

# The fake `podman` records each call in $FAKE_STATE/podman.jsonl; `image exists` succeeds, `run` runs the command
# after the image on the host in a process group of its own, and `rm -f -t 0 <name>` kills that group. `run` writes
# its own process ID to $FAKE_STATE/<name>.podman, the command's to <name>.pid, and, once it has waited for the
# command, its exit code (-N for signal N) to <name>.end.
FAKE_PODMAN = f"""#!{PY}
import json, os, pathlib, signal, subprocess, sys
state = pathlib.Path(os.environ["FAKE_STATE"])
with open(state / "podman.jsonl", "a") as f:
    f.write(json.dumps(sys.argv[1:]) + "\\n")
args = sys.argv[1:]
if args[0] == "run":
    image = next(i for i, a in enumerate(args) if a.startswith("localhost/sim-env:"))
    name = args[args.index('--name') + 1]
    (state / f"{{name}}.podman").write_text(str(os.getpid()))
    proc = subprocess.Popen(args[image + 1:], start_new_session=True)
    (state / f"{{name}}.pid.part").write_text(str(proc.pid))
    (state / f"{{name}}.pid.part").rename(state / f"{{name}}.pid")
    code = proc.wait()
    (state / f"{{name}}.end.part").write_text(str(code))
    (state / f"{{name}}.end.part").rename(state / f"{{name}}.end")
    sys.exit(code)
if args[:4] == ["rm", "-f", "-t", "0"] and (pid := state / f"{{args[4]}}.pid").exists():
    try:
        os.killpg(int(pid.read_text()), signal.SIGKILL)
    except ProcessLookupError:  # the container already ended
        pass
"""


def write_tool(path, text):
    path.write_text(text)
    path.chmod(0o755)


def git(cwd, *args):
    return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false", *args],
                          cwd=cwd, check=True, capture_output=True, text=True, timeout=60).stdout.strip()


def tree_with(files):
    """The tree hash of hardware/fw/ holding exactly `files` (path below hardware/fw/ -> text), from a fresh repo."""
    with tempfile.TemporaryDirectory() as tmp:
        repo = pathlib.Path(tmp)
        git(repo, "init", "-q")
        for name, text in files.items():
            (repo / "hardware/fw" / name).parent.mkdir(parents=True, exist_ok=True)
            (repo / "hardware/fw" / name).write_text(text)
        git(repo, "add", "-A")
        return git(repo, "write-tree", "--prefix=hardware/fw/")


class XHwTest(unittest.TestCase):
    """`./x hw` and `./x env` as processes: a copy of x in a temporary repository, the fakes first on PATH."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        base = pathlib.Path(tmp.name)
        self.repo, self.state, self.bin = base / "repo", base / "state", base / "bin"
        for d in (self.repo / "tools/gate", self.state, self.bin, base / "home"):
            d.mkdir(parents=True)
        shutil.copy(ROOT / "x", self.repo / "x")
        shutil.copy(ROOT / "tools/gate/regsgen.py", self.repo / "tools/gate/regsgen.py")
        for f in x.ENV_FILES:  # the image tag hashes them
            (self.repo / f).parent.mkdir(parents=True, exist_ok=True)
            (self.repo / f).write_text(f"{f}\n")
        git(self.repo, "init", "-q")
        write_tool(self.bin / "podman", FAKE_PODMAN)
        self.env = {"PATH": f"{self.bin}:/usr/bin:/bin", "HOME": str(base / "home"), "FAKE_STATE": str(self.state)}

    def with_ch(self):
        write_tool(self.bin / "ch", FAKE_CH)

    def start(self, *argv):
        return subprocess.Popen([PY, str(self.repo / "x"), *argv], env=self.env, stdin=subprocess.DEVNULL,
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)

    def x(self, *argv):
        """(exit code, stdout, stderr) of `./x ARGV`."""
        proc = self.start(*argv)
        out, err = proc.communicate(timeout=60)
        return proc.returncode, out, err

    def calls(self, tool):
        path = self.state / f"{tool}.jsonl"
        return [json.loads(line) for line in path.read_text().splitlines()] if path.exists() else []

    def podman_runs(self):
        return [c for c in self.calls("podman") if c[0] == "run"]

    def leftovers(self):
        return [p.name for p in (self.repo / "target").iterdir() if p.name.startswith("hw-")]

    def test_without_ch_it_refuses_with_one_line(self):
        code, _out, err = self.x("hw", "true")
        self.assertEqual(code, 1)
        self.assertEqual(err.splitlines(), ["x hw: no `ch` on the host; ./x hw runs under the CodeHydra lock fw-probe"])
        self.assertEqual(self.podman_runs(), [])

    def test_a_refused_lock_is_one_line_naming_the_lock_and_exit_1(self):
        self.with_ch()
        (self.state / "holder").write_text("other")
        code, _out, err = self.x("hw", "true")
        self.assertEqual(code, 1)
        self.assertEqual(err.splitlines(), ["x hw: lock fw-probe not taken: lock fw-probe is held by workspace other"])
        self.assertEqual(self.podman_runs(), [])
        self.assertEqual(self.leftovers(), [])

    def test_a_refusal_after_an_earlier_held_run_is_still_a_refusal(self):
        self.with_ch()
        self.assertEqual(self.x("hw", "sh", "-c", "exit 0")[0], 0)
        (self.state / "holder").write_text("other")
        code, _out, err = self.x("hw", "sh", "-c", "exit 0")
        self.assertEqual((code, len(err.splitlines())), (1, 1))
        self.assertIn("lock fw-probe not taken", err)
        self.assertEqual(len(self.podman_runs()), 1)
        self.assertEqual(self.leftovers(), [])

    def test_a_ch_error_without_json_is_its_last_line(self):
        write_tool(self.bin / "ch", f"#!{PY}\nimport sys\nprint('usage: ch lock run', file=sys.stderr)\nsys.exit(2)\n")
        code, _out, err = self.x("hw", "true")
        self.assertEqual((code, err.splitlines()), (1, ["x hw: lock fw-probe not taken: usage: ch lock run"]))

    def test_a_silent_ch_that_runs_nothing_is_a_refusal(self):
        write_tool(self.bin / "ch", f"#!{PY}\nimport sys\nsys.exit(4)\n")
        code, _out, err = self.x("hw", "true")
        self.assertEqual((code, err.splitlines()), (1, ["x hw: lock fw-probe not taken: ch ran nothing and said nothing"]))

    def test_a_held_lock_forwards_the_exit_code(self):
        self.with_ch()
        (self.state / "holder").write_text("me")
        for status in (0, 5, 7):
            code, _out, err = self.x("hw", "sh", "-c", f"echo out; echo err >&2; exit {status}")
            self.assertEqual((code, err), (status, "err\n"))
        self.assertEqual(self.leftovers(), [])

    def test_the_command_output_reaches_the_terminal(self):
        self.with_ch()
        code, out, err = self.x("hw", "sh", "-c", "echo to-stdout; echo to-stderr >&2")
        self.assertEqual((code, out, err), (0, "to-stdout\n", "to-stderr\n"))

    def test_a_command_ended_without_status_is_one_line(self):
        # a ch that runs the wrapper's start mark only: the status file exists, empty
        write_tool(self.bin / "ch", f"#!{PY}\nimport pathlib, sys\na = sys.argv\n"
                                    "pathlib.Path(a[a.index('--') + 5]).write_text('')\n")
        code, _out, err = self.x("hw", "true")
        self.assertEqual((code, err.splitlines()), (1, ["x hw: the command ended without an exit status"]))

    def test_a_lock_file_that_cannot_be_made_is_one_line_and_exit_1(self):
        self.with_ch()
        (self.repo / "target").write_text("")  # a file where the directory of the lock begins
        code, _out, err = self.x("hw", "true")
        self.assertEqual((code, err), (1, f"x hw: {self.repo / 'target'}: File exists\n"))
        self.assertEqual(self.calls("ch"), [])

    def test_what_ch_says_before_it_closes_its_stderr_and_starts_the_command_reaches_the_terminal(self):
        # ch's stderr ends before the start mark appears, so the relay holds the line until x flushes it.
        write_tool(self.bin / "ch", f"#!{PY}\nimport os, sys, time\na = sys.argv\n"
                                    "print('ch: lock fw-probe taken', file=sys.stderr, flush=True)\n"
                                    "os.close(2)\ntime.sleep(0.3)\ncmd = a[a.index('--') + 1:]\nos.execvp(cmd[0], cmd)\n")
        code, _out, err = self.x("hw", "sh", "-c", "exit 6")
        self.assertEqual((code, err), (6, "ch: lock fw-probe taken\n"))
        self.assertEqual(self.leftovers(), [])

    def test_ch_gets_the_lock_the_reason_and_no_wait(self):
        self.with_ch()
        self.x("hw", "sh", "-c", "exit 0")
        (call,) = self.calls("ch")
        self.assertEqual(call[:5], ["lock", "run", "fw-probe", "sh -c 'exit 0'", "--no-wait"])

    def run_args(self, *argv):
        self.x(*argv)
        (run,) = self.podman_runs()
        image = next(i for i, a in enumerate(run) if a.startswith("localhost/sim-env:"))
        return run[:image], run[image + 1:]

    def assert_share(self, opts):
        self.assertIn("--cpu-shares=1024", opts)
        self.assertTrue(any(o.startswith("--memory=") for o in opts))
        self.assertTrue(any(o.startswith("--memory-swap=") for o in opts))
        self.assertTrue(any(o.startswith("CARGO_BUILD_JOBS=") for o in opts))

    def test_hw_mounts_usb_without_label_keeps_the_share_and_drops_the_priority_prefix(self):
        self.with_ch()
        opts, argv = self.run_args("hw", "sh", "-c", "exit 0")
        self.assertIn("/dev/bus/usb:/dev/bus/usb", opts[opts.index("-v"):])
        self.assertEqual(opts[opts.index("--security-opt") + 1], "label=disable")
        self.assert_share(opts)
        self.assertEqual(argv, ["sh", "-c", "exit 0"])

    def test_env_is_unchanged_share_and_priority_prefix_without_usb(self):
        opts, argv = self.run_args("env", "sh", "-c", "exit 0")
        self.assertNotIn("/dev/bus/usb:/dev/bus/usb", opts)
        self.assertNotIn("label=disable", opts)
        self.assert_share(opts)
        self.assertEqual(argv, [*x.POLITE_PREFIX, "sh", "-c", "exit 0"])

    def test_each_call_has_its_own_status_file(self):
        self.with_ch()
        self.assertEqual(self.x("hw", "sh", "-c", "exit 3")[0], 3)
        self.assertEqual(self.x("hw", "sh", "-c", "exit 4")[0], 4)
        status = [c[c.index("--") + 5] for c in self.calls("ch")]
        self.assertEqual(len(set(status)), 2)
        self.assertEqual(self.leftovers(), [])

    def start_waiting(self):
        """A running `./x hw` whose command has started, with its pid in <name>.pid of the fake podman, and waits for
        $FAKE_STATE/go without a bound; the cleanup touches go and waits for x. The wait for the start has no deadline
        either: x ends at HW_START_TIMEOUT when the command does not start, and the poll sees that."""
        go, started = self.state / "go", self.state / "started"
        # One process without children, so that a kill of its group leaves no orphan behind (test_a_terminated_call_...)
        proc = self.start("hw", PY, "-c", f"import os, pathlib, time\npathlib.Path('{started}.part').write_text("
                                          f"str(os.getpid()))\nos.rename('{started}.part', '{started}')\n"
                                          f"while not os.path.exists('{go}'):\n    time.sleep(0.02)\n")
        self.addCleanup(lambda: proc.poll() is None and proc.kill())
        self.addCleanup(lambda: (go.touch(), proc.communicate(timeout=60)))
        while not (started.exists() and any(self.state.glob("*.pid"))):
            self.assertIsNone(proc.poll())
            time.sleep(0.02)
        return proc, int(started.read_text())

    def test_a_second_call_of_the_checkout_is_refused_while_the_first_holds_its_lock(self):
        self.with_ch()
        first, _cmd = self.start_waiting()
        code, _out, err = self.x("hw", "true")
        self.assertEqual((code, err.splitlines()), (1, ["x hw: another ./x hw of this checkout holds target/hw.lock"]))
        self.assertEqual(len(self.calls("ch")), 1)
        (self.state / "go").touch()
        self.assertEqual(first.wait(timeout=60), 0)
        first.communicate()
        self.assertEqual(self.x("hw", "true")[0], 0)  # released after the first ended

    def test_a_terminated_call_removes_its_container_ends_ch_and_releases_its_lock(self):
        adopt_orphans(self)
        self.with_ch()
        proc, cmd = self.start_waiting()
        proc.send_signal(signal.SIGTERM)
        self.assertEqual(proc.wait(timeout=60), 128 + signal.SIGTERM)
        proc.communicate()
        (run,) = self.podman_runs()
        name = run[run.index("--name") + 1]
        self.assertIn(["rm", "-f", "-t", "0", name], self.calls("podman"))
        (ch,) = map(int, (self.state / "ch.pids").read_text().split())
        self.assertFalse(alive(ch))  # x waited for it
        # The fake `podman run` records how the container's command ended once it has waited for it. Its parent, the
        # wrapper that ch became, has ended, so it is gone or a child of this test process.
        wait_ended(int((self.state / f"{name}.podman").read_text()))
        self.assertEqual(int((self.state / f"{name}.end").read_text()), -signal.SIGKILL)
        self.assertFalse(alive(cmd))
        self.assertEqual(self.leftovers(), [])
        self.assertEqual(self.x("hw", "true")[0], 0)

    def test_what_ch_says_before_the_start_comes_before_the_commands_output(self):
        self.with_ch()
        self.env["FAKE_CH_SAY"] = "ch: lock fw-probe taken"
        code, _out, err = self.x("hw", "sh", "-c", "sleep 0.2; echo from-the-command >&2")
        self.assertEqual((code, err), (0, "ch: lock fw-probe taken\nfrom-the-command\n"))

    def assert_ended_at_the_start_deadline(self, ch_body):
        """`./x hw true` with HW_START_TIMEOUT 0.5 s and a `ch` that runs ch_body (Python) without starting the
        command: one line, exit 1, ch reaped, no container, no status directory."""
        adopt_orphans(self)
        self.set_x_constant("HW_START_TIMEOUT", "30", "0.5")
        write_tool(self.bin / "ch", f"#!{PY}\nimport os, time\n{ch_body}\n")
        code, _out, err = self.x("hw", "true")
        self.assertEqual((code, err.splitlines()), (1, ["x hw: `ch lock run` did not start the command within 0.5 s"]))
        with self.assertRaises(ChildProcessError):  # x reaped ch; a ch left behind would be this process's child now
            os.waitpid(-1, os.WNOHANG)
        self.assertEqual(self.podman_runs(), [])
        self.assertEqual(self.leftovers(), [])

    def test_a_ch_that_does_not_start_the_command_in_time_is_ended_with_one_line(self):
        self.assert_ended_at_the_start_deadline("time.sleep(30)")

    def test_a_ch_that_closes_its_stderr_and_does_not_exit_is_ended_at_the_start_deadline(self):
        self.assert_ended_at_the_start_deadline("os.close(2)\ntime.sleep(30)")

    def set_x_constant(self, name, old, new):
        text = (self.repo / "x").read_text()
        self.assertIn(f"\n{name} = {old} ", text)
        (self.repo / "x").write_text(text.replace(f"\n{name} = {old} ", f"\n{name} = {new} "))

    def test_a_ch_that_ignores_sigterm_is_killed_and_reaped(self):
        adopt_orphans(self)
        self.set_x_constant("CLIENT_END_TIMEOUT", "5", "0.5")
        pids = self.state / "ch.pids"
        # ch writes ch.pids after its trap, and the test terminates x only once ch.pids exists: x's SIGTERM finds ch
        # ignoring it, so only x's SIGKILL after CLIENT_END_TIMEOUT ends this ch.
        write_tool(self.bin / "ch", f"#!/bin/sh\ntrap '' TERM\necho $$ > {pids}.part\nmv {pids}.part {pids}\n"
                                    "exec sleep 120\n")
        self.addCleanup(lambda: pids.exists() and alive(ch := int(pids.read_text())) and os.kill(ch, signal.SIGKILL))
        proc = self.start("hw", "true")
        self.addCleanup(lambda: proc.poll() is None and proc.kill())
        while not pids.exists():  # no deadline of its own: x ends at HW_START_TIMEOUT if ch never writes it
            self.assertIsNone(proc.poll())
            time.sleep(0.02)
        proc.send_signal(signal.SIGTERM)
        _out, err = proc.communicate(timeout=60)
        self.assertEqual((proc.returncode, err), (128 + signal.SIGTERM, ""))
        with self.assertRaises(ChildProcessError):  # x reaped it; one x left behind would be this process's child now
            os.waitpid(int(pids.read_text()), os.WNOHANG)
        self.assertEqual(self.leftovers(), [])


class StartRelayWaitExitTest(unittest.TestCase):
    """StartRelay.wait_exit of the loaded x after ch's stderr ended, on a ch that has not exited: a `sleep 30`."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.status = pathlib.Path(tmp.name) / "status"
        self.proc = subprocess.Popen(["sleep", "30"], stdin=subprocess.DEVNULL)
        self.addCleanup(self.proc.wait)
        self.addCleanup(self.proc.kill)

    def test_a_started_command_returns_past_the_start_deadline(self):
        self.status.write_text("")
        self.assertIsNone(x.StartRelay(self.status).wait_exit(self.proc, deadline=time.monotonic() - 1))
        self.assertIsNone(self.proc.poll())

    def test_no_start_by_the_deadline_is_a_start_timeout(self):
        with self.assertRaises(x.StartTimeout):
            x.StartRelay(self.status).wait_exit(self.proc, deadline=time.monotonic() - 1)


class StartRelayChErrorTest(unittest.TestCase):
    """StartRelay.ch_error of the loaded x on what ch said before the start."""

    def error(self, held):
        relay = x.StartRelay(pathlib.Path("started"))
        relay.held = held
        return relay.ch_error()

    def test_the_error_of_a_json_line(self):
        self.assertEqual(self.error(b'ch: starting\n{"error": "lock fw-probe is held", "exitCode": 5}\n'),
                         "lock fw-probe is held")

    def test_json_without_an_error_is_its_last_line(self):
        for line in (b'{"exitCode": 5}', b"5", b"[5]"):  # no key `error`; not an object
            with self.subTest(line=line):
                self.assertEqual(self.error(b"ch: starting\n" + line + b"\n"), line.decode())


class BuildIdTest(unittest.TestCase):
    """The build ID on a temporary repository: the tree of hardware/fw/ in the working tree (README rule)."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.repo = pathlib.Path(tmp.name)
        git(self.repo, "init", "-q")
        self.fw = self.repo / "hardware/fw"
        (self.fw / "src").mkdir(parents=True)
        (self.fw / "Cargo.toml").write_text("[workspace]\n")
        (self.fw / "src/lib.rs").write_text("// lib\n")
        (self.fw / ".gitignore").write_text("target/\n")
        (self.repo / "other.txt").write_text("outside\n")
        git(self.repo, "add", "-A")
        git(self.repo, "commit", "-q", "-m", "start")
        self.files = {"Cargo.toml": "[workspace]\n", "src/lib.rs": "// lib\n", ".gitignore": "target/\n"}

    def test_a_clean_tree_is_the_committed_tree(self):
        self.assertEqual(hw.build_id(self.repo), git(self.repo, "rev-parse", "HEAD:hardware/fw"))

    def test_a_modified_file_counts_with_its_working_tree_content(self):
        (self.fw / "src/lib.rs").write_text("// changed\n")
        self.assertEqual(hw.build_id(self.repo), tree_with({**self.files, "src/lib.rs": "// changed\n"}))

    def test_a_new_untracked_file_counts(self):
        (self.fw / "src/new.rs").write_text("// new\n")
        self.assertEqual(hw.build_id(self.repo), tree_with({**self.files, "src/new.rs": "// new\n"}))

    def test_an_ignored_file_does_not_count(self):
        (self.fw / "target").mkdir()
        (self.fw / "target/fw.elf").write_text("binary\n")
        self.assertEqual(hw.build_id(self.repo), git(self.repo, "rev-parse", "HEAD:hardware/fw"))

    def test_a_deleted_file_drops_out(self):
        (self.fw / "src/lib.rs").unlink()
        self.assertEqual(hw.build_id(self.repo), tree_with({"Cargo.toml": "[workspace]\n", ".gitignore": "target/\n"}))

    def test_a_change_outside_hardware_fw_does_not_count(self):
        (self.repo / "other.txt").write_text("changed\n")
        self.assertEqual(hw.build_id(self.repo), git(self.repo, "rev-parse", "HEAD:hardware/fw"))

    def test_the_real_index_stays_untouched(self):
        (self.fw / "src/new.rs").write_text("// new\n")
        hw.build_id(self.repo)
        self.assertEqual(git(self.repo, "status", "--porcelain"), "?? hardware/fw/src/new.rs")

    def test_a_failing_git_command_is_a_failure(self):
        empty = self.repo / "empty"
        empty.mkdir()
        git(empty, "init", "-q")
        with self.assertRaisesRegex(hw.Failure, "^git read-tree failed: "):
            hw.build_id(empty)

    def test_a_hanging_git_command_is_a_failure(self):
        with tempfile.TemporaryDirectory() as tmp:
            write_tool(pathlib.Path(tmp) / "git", "#!/bin/sh\nexec sleep 30\n")
            with mock.patch.dict(os.environ, {"PATH": f"{tmp}:{os.environ['PATH']}"}), \
                    mock.patch.object(hw, "GIT_TIMEOUT", 0.2), \
                    self.assertRaisesRegex(hw.Failure, "^git read-tree timed out after 0.2 s$"):
                hw.build_id(self.repo)


class ToolsTest(unittest.TestCase):
    """A temporary directory for fake tools (first on PATH) and logs."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = pathlib.Path(tmp.name)
        self.bin = self.dir / "bin"
        self.bin.mkdir()
        patcher = mock.patch.dict(os.environ, {"PATH": f"{self.bin}:{os.environ['PATH']}"})
        patcher.start()
        self.addCleanup(patcher.stop)

    def tool(self, name, body):
        write_tool(self.bin / name, f"#!/bin/sh\n{body}\n")


def alive(pid):
    """Whether pid is a process that has not ended. A zombie has ended; so has a process whose /proc entry went
    between the look up and the read (its parent reaped it)."""
    try:
        state = pathlib.Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()[0]
    except (FileNotFoundError, ProcessLookupError):
        return False
    return state != "Z"


def wait_ended(pid):
    """Returns once pid, a process whose parent has ended or has waited for it, has ended: an adopted one
    (adopt_orphans) is waited for without a deadline (end_of says why), and one its parent reaped is gone already."""
    with contextlib.suppress(ChildProcessError):
        os.waitpid(pid, 0)


PR_SET_CHILD_SUBREAPER = 36  # linux/prctl.h


def adopt_orphans(test):
    """Makes this test process a child subreaper until the test ends: a process whose parent ends becomes a child of
    this one instead of the container's init, so that end_of can wait for it."""
    libc = ctypes.CDLL(None, use_errno=True)

    def subreaper(on):
        if libc.prctl(PR_SET_CHILD_SUBREAPER, on, 0, 0, 0):
            raise OSError(ctypes.get_errno(), "prctl(PR_SET_CHILD_SUBREAPER)")

    subreaper(1)
    test.addCleanup(subreaper, 0)


def spawned(test):
    """The processes run_child starts until the test ends, the first value of each hw.spawn return: their pids come
    from the start, not from a file the child writes, which a short timeout can end before the child writes it."""
    procs, spawn = [], hw.spawn

    def recorded(*args, **kwargs):
        proc, stream = spawn(*args, **kwargs)
        procs.append(proc)
        return proc, stream

    patcher = mock.patch.object(hw, "spawn", side_effect=recorded)
    patcher.start()
    test.addCleanup(patcher.stop)
    return procs


def end_of(pid):
    """How an adopted process (adopt_orphans) ended, as os.waitstatus_to_exitcode gives it: -9 when SIGKILL ended it.
    The wait has no deadline. A killed process ends only once the kernel runs it again, and the test's own poll runs
    only when it is scheduled: at the container's lowest CPU and I/O priority (x POLITE_PREFIX) on a loaded host, a
    5 s liveness poll saw a killed process still running. A process the kill missed is a `sleep 30` that ends with 0,
    so a missed kill fails the test instead of hanging it."""
    return os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1])


def ends_of_group(pgid):
    """How each adopted member of the process group pgid ended (end_of), once its leader has been reaped: none when
    the leader started no other process. A member becomes this process's child when the leader ends, before the
    leader's parent can reap it, so the members waited for here are all that the group had left."""
    ends = []
    with contextlib.suppress(ChildProcessError):
        while True:
            ends.append(end_of(-pgid))
    return ends


class RunChildTest(ToolsTest):
    def run_tool(self, body, timeout=hw.RUN_TIMEOUT):
        self.tool("t", body)
        return hw.run_child([str(self.bin / "t")], self.dir / "t.log", timeout)

    def test_output_and_exit_code_and_log(self):
        self.assertEqual(self.run_tool("echo one; echo two >&2; exit 0"), (0, b"one\ntwo\n"))
        self.assertEqual((self.dir / "t.log").read_bytes(), b"one\ntwo\n")

    def test_a_nonzero_exit_is_returned(self):
        self.assertEqual(self.run_tool("echo bad; exit 3"), (3, b"bad\n"))

    def test_a_hang_is_killed_with_its_group_after_the_timeout(self):
        adopt_orphans(self)
        procs = spawned(self)
        with self.assertRaisesRegex(hw.Failure, r"^t timed out after 0.3 s \(log: .*t.log\)$"):
            self.run_tool("sleep 30 & wait", timeout=0.3)
        [tool] = procs
        self.assertEqual(tool.returncode, -signal.SIGKILL)  # run_child waited for it
        # Whether or not the tool forked `sleep` before the timeout: every member left ended by SIGKILL (a missed
        # kill is a `sleep 30` that ends with 0), and then the group has no process.
        ends = ends_of_group(tool.pid)
        self.assertLessEqual(set(ends), {-signal.SIGKILL}, ends)
        with self.assertRaises(ProcessLookupError):
            os.killpg(tool.pid, 0)

    def test_an_early_eof_waits_for_the_exit_then_kills_the_group(self):
        procs = spawned(self)
        with mock.patch.object(hw, "EOF_WAIT", 0.3), \
                self.assertRaisesRegex(hw.Failure, r"^t closed its output but did not exit within 0.3 s"):
            self.run_tool("exec >/dev/null 2>&1; sleep 30")
        [tool] = procs
        self.assertFalse(alive(tool.pid))  # run_child waited for it

    def test_an_early_eof_then_an_exit_is_the_exit_code(self):
        self.assertEqual(self.run_tool("echo x; exec >/dev/null 2>&1; sleep 0.1; exit 4"), (4, b"x\n"))

    def test_leftover_group_members_go_when_the_child_ends(self):
        adopt_orphans(self)
        pid = self.dir / "pid"
        self.assertEqual(self.run_tool(f"(exec >/dev/null 2>&1; sleep 30) & echo $! > {pid}; exit 0")[0], 0)
        self.assertEqual(end_of(int(pid.read_text())), -signal.SIGKILL)

    def test_a_missing_tool_is_a_failure(self):
        with self.assertRaisesRegex(hw.Failure, "^nope did not start: "):
            hw.run_child([str(self.bin / "nope")], self.dir / "t.log", hw.RUN_TIMEOUT)


def cargo_message(executable, name="fw"):
    return json.dumps({"reason": "compiler-artifact", "target": {"name": name}, "executable": executable})


class FlashTest(ToolsTest):
    """`hw.flash` on a temporary repository with a fake cargo, a fake picotool, and a fake sysfs USB directory."""

    def setUp(self):
        super().setUp()
        self.repo, self.usb = self.dir / "repo", self.dir / "usb"
        (self.repo / "hardware/fw").mkdir(parents=True)
        (self.repo / "hardware/fw/Cargo.toml").write_text("[workspace]\n")
        git(self.repo, "init", "-q")
        git(self.repo, "add", "-A")
        git(self.repo, "commit", "-q", "-m", "start")
        self.usb.mkdir()
        self.device("usb1", "1d6b", "0002")
        (self.usb / "1-0:1.0").mkdir()  # an interface: no IDs
        self.elf = self.dir / "fw.elf"
        self.cargo(f"echo '{cargo_message(None, 'fw-core')}'; echo 'Compiling fw'; echo '{cargo_message(str(self.elf))}'")
        self.picotool()

    def device(self, name, vid, pid, serial=None):
        """A device directory in the fake sysfs, made complete under another name and then renamed into place."""
        part = self.usb / f".{name}.part"
        part.mkdir()
        (part / "idVendor").write_text(f"{vid}\n")
        (part / "idProduct").write_text(f"{pid}\n")
        if serial is not None:
            (part / "serial").write_text(f"{serial}\n")
        part.rename(self.usb / name)

    def cargo(self, body):
        self.tool("cargo", f'printf "%s\\n" "$(pwd -P)" "$FW_BUILD_ID" "$CARGO_TARGET_DIR" "$@" > {self.dir}/cargo.args\n'
                           f'{body}')

    def picotool(self, reboot="exit 0", load="exit 0"):
        """A fake picotool: each call's arguments go to picotool-<subcommand>.args, then the subcommand's body runs."""
        self.tool("picotool", f'printf "%s\\n" "$@" > {self.dir}/picotool-$1.args\n'
                              f'case $1 in reboot) {reboot};; load) {load};; esac')

    def bootsel_after_reboot(self, serial, load="exit 0"):
        """A fake picotool whose reboot leaves the boot ROM with `serial` on the fake sysfs."""
        part = self.usb / ".1-4.part"
        self.picotool(reboot=f"mkdir {part}; echo 2e8a > {part}/idVendor; echo 000f > {part}/idProduct; "
                             f"echo {serial} > {part}/serial; mv {part} {self.usb}/1-4; exit 0", load=load)

    def args(self, tool):
        return (self.dir / f"{tool}.args").read_text().splitlines()

    def called(self, step):
        return (self.dir / f"picotool-{step}.args").exists()

    def flash(self):
        with contextlib.redirect_stdout(io.StringIO()):
            return hw.flash(self.repo, self.usb)

    def test_bootsel_loads_selected_by_its_serial(self):
        self.device("1-2", "2e8a", "000f", "0123456789ABCDEF")
        self.assertEqual(self.flash()[1], "0123456789ABCDEF")
        self.assertEqual(self.args("picotool-load"),
                         ["load", "-x", "-t", "elf", str(self.elf), "--ser", "0123456789ABCDEF"])
        self.assertFalse(self.called("reboot"))

    def test_bootsel_without_a_serial_loads_plainly(self):
        self.device("1-2", "2e8a", "000f")
        self.assertIsNone(self.flash()[1])
        self.assertEqual(self.args("picotool-load"), ["load", "-x", "-t", "elf", str(self.elf)])

    def test_running_firmware_is_restarted_by_vid_pid_then_loaded_by_its_serial(self):
        self.device("1-2", "1209", "0001", "0123456789ABCDEF")
        self.bootsel_after_reboot("0123456789ABCDEF")
        self.assertEqual(self.flash()[1], "0123456789ABCDEF")
        self.assertEqual(self.args("picotool-reboot"), ["reboot", "-u", "--vid", "0x1209", "--pid", "0x0001", "-f"])
        self.assertEqual(self.args("picotool-load"),
                         ["load", "-x", "-t", "elf", str(self.elf), "--ser", "0123456789ABCDEF"])
        self.assertTrue((self.repo / "target/fw/hw-test/picotool-reboot.log").exists())
        self.assertTrue((self.repo / "target/fw/hw-test/picotool-load.log").exists())

    def test_the_load_waits_until_the_boot_rom_with_the_serial_appears(self):
        self.device("1-2", "1209", "0001", "0123456789ABCDEF")
        self.picotool(load=f"ls {self.usb} > {self.dir}/usb-at-load")

        def appear_later():
            end = time.monotonic() + 10
            while not self.called("reboot") and time.monotonic() < end:
                time.sleep(0.01)
            time.sleep(0.3)
            self.device("1-4", "2e8a", "000f", "0123456789ABCDEF")

        later = threading.Thread(target=appear_later)
        later.start()
        with mock.patch.object(hw, "POLL", 0.02):
            self.flash()
        later.join()
        self.assertIn("1-4", (self.dir / "usb-at-load").read_text().split())

    def test_a_boot_rom_with_another_serial_does_not_count(self):
        self.device("1-2", "1209", "0001", "0123456789ABCDEF")
        self.bootsel_after_reboot("FEDCBA9876543210")
        with mock.patch.object(hw, "BOOTSEL_WAIT", 0.3), mock.patch.object(hw, "POLL", 0.02), \
                self.assertRaisesRegex(hw.Failure, r"^the boot ROM \(2e8a:000f\) with serial number 0123456789ABCDEF "
                                                   r"did not appear within 0.3 s after the restart$"):
            self.flash()
        self.assertFalse(self.called("load"))

    def test_the_wait_for_the_boot_rom_times_out(self):
        self.device("1-2", "1209", "0001", "0123456789ABCDEF")
        start = time.monotonic()
        with mock.patch.object(hw, "BOOTSEL_WAIT", 0.3), mock.patch.object(hw, "POLL", 0.02), \
                self.assertRaisesRegex(hw.Failure, r"did not appear within 0.3 s after the restart$"):
            self.flash()
        self.assertGreaterEqual(time.monotonic() - start, 0.3)
        self.assertFalse(self.called("load"))

    def test_a_failing_reboot_is_a_failure_and_nothing_is_loaded(self):
        self.device("1-2", "1209", "0001", "0123456789ABCDEF")
        self.picotool(reboot="echo 'ERROR: Unable to reboot'; exit 249")
        with self.assertRaisesRegex(hw.Failure, r"^picotool reboot exited 249: ERROR: Unable to reboot "
                                                r"\(log: .*picotool-reboot.log\)$"):
            self.flash()
        self.assertFalse(self.called("load"))

    def test_a_failing_load_after_the_reboot_is_a_failure(self):
        self.device("1-2", "1209", "0001", "0123456789ABCDEF")
        self.bootsel_after_reboot("0123456789ABCDEF", load="echo 'ERROR: load failed'; exit 3")
        with self.assertRaisesRegex(hw.Failure,
                                    r"^picotool load exited 3: ERROR: load failed \(log: .*picotool-load.log\)$"):
            self.flash()

    def test_firmware_without_a_serial_is_a_failure_and_nothing_runs(self):
        self.device("1-2", "1209", "0001")
        with self.assertRaisesRegex(hw.Failure, r"^this firmware \(1209:0001\) has no USB serial number, so its restart "
                                                r"into the boot ROM cannot be followed$"):
            self.flash()
        self.assertFalse(self.called("reboot") or self.called("load"))

    def test_an_empty_serial_counts_as_none(self):
        self.device("1-2", "1209", "0001", "")
        with self.assertRaisesRegex(hw.Failure, r"has no USB serial number"):
            self.flash()

    def test_bootsel_wins_over_running_firmware(self):
        self.device("1-2", "1209", "0001", "0123456789ABCDEF")
        self.device("1-3", "2e8a", "000f", "FEDCBA9876543210")
        self.flash()
        self.assertFalse(self.called("reboot"))
        self.assertEqual(self.args("picotool-load")[-2:], ["--ser", "FEDCBA9876543210"])

    def test_no_module_is_a_failure_and_nothing_is_loaded(self):
        with self.assertRaisesRegex(hw.Failure, r"^no module: neither the boot ROM \(2e8a:000f\) nor this firmware "
                                                r"\(1209:0001\) is on USB$"):
            self.flash()
        self.assertFalse(self.called("reboot") or self.called("load"))

    def test_the_build_is_release_fw_for_the_target_with_the_build_id(self):
        self.device("1-2", "2e8a", "000f")
        with mock.patch.dict(os.environ, {"CARGO_TARGET_DIR": "/target"}):  # as in ./x hw's container
            ident, _ = self.flash()
        self.assertEqual(ident, git(self.repo, "rev-parse", "HEAD:hardware/fw"))
        self.assertEqual(self.args("cargo"), [str((self.repo / "hardware/fw").resolve()), ident, "/target/fw", "build",
                                              "--release", "-p", "fw", "--target", "thumbv8m.main-none-eabihf",
                                              "--message-format=json-render-diagnostics"])
        self.assertTrue((self.repo / "target/fw/hw-test/build-fw.log").exists())
        self.assertTrue((self.repo / "target/fw/hw-test/picotool-load.log").exists())

    def test_without_a_cargo_target_dir_the_build_goes_to_the_checkouts_target_fw(self):
        self.device("1-2", "2e8a", "000f")
        with mock.patch.dict(os.environ):
            os.environ.pop("CARGO_TARGET_DIR", None)
            self.flash()
        self.assertEqual(self.args("cargo")[2], str(self.repo / "target/fw"))

    def test_a_failing_build_is_a_failure_with_its_last_line(self):
        self.cargo("echo 'error: could not compile'; exit 101")
        with self.assertRaisesRegex(hw.Failure, r"^cargo build exited 101: error: could not compile \(log: "):
            self.flash()

    def test_a_build_without_the_fw_executable_is_a_failure(self):
        self.cargo(f"echo '{cargo_message(None)}'; echo '[1]'; echo")
        with self.assertRaisesRegex(hw.Failure, r"^cargo build named no `fw` executable"):
            self.flash()

    def test_a_failing_load_from_bootsel_is_a_failure_with_its_last_line(self):
        self.device("1-2", "2e8a", "000f", "0123456789ABCDEF")
        self.picotool(load="echo 'ERROR: No accessible RP-series devices in BOOTSEL mode were found.'; exit 249")
        with self.assertRaisesRegex(hw.Failure, r"^picotool load exited 249: ERROR: No accessible"):
            self.flash()

    def test_a_silent_failing_picotool_says_no_output(self):
        self.device("1-2", "2e8a", "000f")
        self.picotool(load="exit 1")
        with self.assertRaisesRegex(hw.Failure, r"^picotool load exited 1: no output \(log: "):
            self.flash()


class MainTest(ToolsTest):
    """hw.py as a process: a copy in a temporary repository."""

    def setUp(self):
        super().setUp()
        self.repo = self.dir / "repo"
        (self.repo / "tools/hw").mkdir(parents=True)
        (self.repo / "hardware/fw").mkdir(parents=True)
        (self.repo / "hardware/fw/Cargo.toml").write_text("[workspace]\n")
        shutil.copy(ROOT / "tools/hw/hw.py", self.repo / "tools/hw/hw.py")
        git(self.repo, "init", "-q")
        git(self.repo, "add", "-A")
        git(self.repo, "commit", "-q", "-m", "start")

    def start(self, *args):
        return subprocess.Popen([PY, "-I", str(self.repo / "tools/hw/hw.py"), *args], stdin=subprocess.DEVNULL,
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)

    def test_a_wrong_command_is_one_line_and_exit_1(self):
        for args in ((), ("nope",), ("flash", "extra"), ("test", "extra")):
            out, err = (proc := self.start(*args)).communicate(timeout=30)
            self.assertEqual((proc.returncode, err), (1, "hw.py: usage: hw.py flash | test\n"))

    def test_a_failure_is_one_line_and_exit_1(self):
        self.tool("cargo", "echo 'error: no fw'; exit 101")
        out, err = (proc := self.start("flash")).communicate(timeout=30)
        self.assertEqual(proc.returncode, 1)
        self.assertEqual(len(err.splitlines()), 1)
        self.assertRegex(err, r"^hw.py flash: cargo build exited 101: error: no fw \(log: .*build-fw.log\)\n$")

    def test_a_failure_of_test_is_one_line_and_exit_1(self):
        self.tool("cargo", "echo 'error: no fw'; exit 101")
        out, err = (proc := self.start("test")).communicate(timeout=30)
        self.assertEqual(proc.returncode, 1)
        self.assertRegex(err, r"^hw.py test: cargo build exited 101: error: no fw \(log: .*build-fw.log\)\n$")

    def test_exit_on_a_signal_kills_the_running_child_group(self):
        adopt_orphans(self)
        pids = self.dir / "pids"
        # The group is the fake cargo and its `sleep` only: a shell would fork an `mv` that the kill could leave behind.
        # The fake cargo never waits for `sleep`, so `sleep` ends as this process's child, whichever of the two the kill
        # ends first.
        write_tool(self.bin / "cargo", f"#!{PY}\nimport os, pathlib, subprocess, time\n"
                                       "sleep = subprocess.Popen(['sleep', '30'])\n"
                                       f"pathlib.Path('{pids}.part').write_text(f'{{sleep.pid}} {{os.getpid()}}')\n"
                                       f"os.rename('{pids}.part', '{pids}')\ntime.sleep(30)\n")
        proc = self.start("flash")
        self.addCleanup(lambda: proc.poll() is None and proc.kill())
        while not pids.exists():  # no deadline of its own: hw.py ends with the fake cargo if it never writes pids
            self.assertIsNone(proc.poll())
            time.sleep(0.02)
        proc.send_signal(signal.SIGTERM)
        proc.communicate(timeout=30)
        self.assertEqual(proc.returncode, 128 + signal.SIGTERM)
        sleep, cargo = map(int, pids.read_text().split())
        self.assertEqual(end_of(sleep), -signal.SIGKILL)
        self.assertFalse(alive(cargo))  # hw.py waited for it

    def test_success_exits_0(self):
        usb = self.dir / "usb"
        (usb / "1-2").mkdir(parents=True)
        (usb / "1-2/idVendor").write_text("2e8a\n")
        (usb / "1-2/idProduct").write_text("000f\n")
        self.tool("cargo", f"echo '{cargo_message(str(self.dir / 'fw.elf'))}'")
        self.tool("picotool", "exit 0")
        with mock.patch.object(hw, "ROOT", self.repo), mock.patch.object(hw, "USB_DEVICES", usb), \
                mock.patch.object(signal, "signal"), contextlib.redirect_stdout(io.StringIO()) as out:
            self.assertEqual(hw.main(["flash"]), 0)
        self.assertRegex(out.getvalue(), r"\nflashed fw [0-9a-f]{40}\n$")

    def test_a_closed_output_pipe_ends_it_quietly(self):
        # The reader is gone before hw.py starts, so its first line, "building fw", meets a closed pipe.
        reader, writer = os.pipe()
        os.close(reader)
        with open(writer, "wb") as stdout:
            proc = subprocess.Popen([PY, "-I", str(self.repo / "tools/hw/hw.py"), "flash"], stdin=subprocess.DEVNULL,
                                    stdout=stdout, stderr=subprocess.PIPE, text=True)
        _out, err = proc.communicate(timeout=30)
        self.assertEqual((proc.returncode, err), (1, ""))

    def test_a_log_directory_that_cannot_be_made_is_one_line_and_exit_1(self):
        (self.repo / "target").write_text("")  # a file where the directory of the logs begins
        _out, err = (proc := self.start("flash")).communicate(timeout=30)
        self.assertEqual((proc.returncode, err), (1, f"hw.py flash: {self.repo / hw.LOG_DIR}: Not a directory\n"))

    def test_an_os_error_without_a_file_is_its_cause_alone(self):
        for error, line in ((OSError(errno.EIO, "Input/output error"), "Input/output error"),
                            (OSError("no such cause"), "no such cause")):
            with self.subTest(line=line), mock.patch.dict(hw.COMMANDS, {"flash": mock.Mock(side_effect=error)}), \
                    mock.patch.object(signal, "signal"), contextlib.redirect_stderr(io.StringIO()) as err:
                self.assertEqual(hw.main(["flash"]), 1)
            self.assertEqual(err.getvalue(), f"hw.py flash: {line}\n")


SERIAL = "0123456789ABCDEF"
# The output of `fw-host-cli test` on the module, from a real run; its build ID is the tree's of that run.
CLI_OUTPUT = (ROOT / "tools/hw/testdata/fw-host-cli-test.txt").read_text()

# The identity example's JSON as fw-core prints it (probe/fw-core/src/usb_identity/json.rs), without its build ID.
IDENTITY = {
    "vid": 4617, "pid": 1, "manufacturer": "sim", "product": "fw bridge", "serial_number_digits": 16,
    "max_power_ma": 500, "protocol": 1,
    "interfaces": [{"number": 0, "class": 255, "subclass": 0, "protocol": 1, "string": "Reset", "endpoints": []},
                   {"number": 1, "class": 255, "subclass": 0, "protocol": 0, "string": "fw bridge",
                    "endpoints": [{"transfer": "bulk", "direction": "out", "max_packet_size": 64},
                                  {"transfer": "bulk", "direction": "in", "max_packet_size": 64}]}],
}


def module_answer(**changes):
    """What read_module returns for a module that matches IDENTITY, with `changes`."""
    found = {key: value for key, value in IDENTITY.items() if key not in hw.NOT_DESCRIPTORS}
    return {**found, "serial_number": SERIAL, **changes}


class FakeUsbError(Exception):
    pass


class FakeNoBackendError(Exception):
    pass


class FakeEndpoint:
    def __init__(self, address, attributes=2, size=64):
        self.bEndpointAddress, self.bmAttributes, self.wMaxPacketSize = address, attributes, size


class FakeInterface(list):
    def __init__(self, number, protocol, string, endpoints):
        super().__init__(endpoints)
        self.bInterfaceNumber, self.bInterfaceClass, self.bInterfaceSubClass = number, 255, 0
        self.bInterfaceProtocol, self.iInterface = protocol, string


class FakeConfig(list):
    bMaxPower = 250  # 500 mA


class FakeDevice:
    strings = {4: "Reset", 5: "fw bridge"}

    def __init__(self, serial, interfaces, error=None):
        self.idVendor, self.idProduct, self.manufacturer, self.product = 0x1209, 0x0001, "sim", "fw bridge"
        self.serial_number, self.config, self.error = serial, FakeConfig(interfaces), error

    def get_active_configuration(self):
        if self.error:
            raise self.error
        return self.config


def fake_pyusb(devices, disposed, find_error=None):
    """A stand-in for the module `usb` of pyusb, with `devices` on its bus; disposed devices go to `disposed`."""
    def find(idVendor, idProduct, custom_match):
        if find_error:
            raise find_error
        return next((d for d in devices if (d.idVendor, d.idProduct) == (idVendor, idProduct) and custom_match(d)),
                    None)

    return types.SimpleNamespace(
        core=types.SimpleNamespace(find=find, USBError=FakeUsbError, NoBackendError=FakeNoBackendError),
        util=types.SimpleNamespace(get_string=lambda dev, index: dev.strings[index], dispose_resources=disposed.append))


class ReadModuleTest(unittest.TestCase):
    """read_module, the USB seam, on a fake pyusb."""

    def setUp(self):
        self.disposed = []

    def module(self, serial=SERIAL, endpoints=(), error=None):
        bridge = FakeInterface(1, 0, 5, [FakeEndpoint(0x01), FakeEndpoint(0x81)])
        return FakeDevice(serial, [FakeInterface(0, 1, 4, endpoints), bridge], error)

    def read(self, *devices, find_error=None):
        with mock.patch.object(hw, "usb", fake_pyusb(devices, self.disposed, find_error)):
            return hw.read_module(SERIAL)

    def test_the_descriptors_of_the_module_with_the_serial(self):
        other, module = self.module("FEDCBA9876543210", endpoints=[FakeEndpoint(0x81)]), self.module()
        self.assertEqual(self.read(other, module), module_answer())
        self.assertEqual(self.disposed, [module])

    def test_no_module_with_the_serial_is_a_failure(self):
        with self.assertRaisesRegex(hw.Failure, r"^no module \(1209:0001\) with serial number 0123456789ABCDEF "
                                                r"on USB$"):
            self.read(self.module("FEDCBA9876543210"))

    def test_a_usb_error_is_a_failure_and_the_device_is_released(self):
        module = self.module(error=FakeUsbError("[Errno 13] Access denied"))
        with self.assertRaisesRegex(hw.Failure, r"^reading the module's descriptors failed: \[Errno 13\] "
                                                r"Access denied$"):
            self.read(module)
        self.assertEqual(self.disposed, [module])

    def test_no_usb_backend_is_a_failure(self):
        with self.assertRaisesRegex(hw.Failure, "^reading the module's descriptors failed: No backend available$"):
            self.read(find_error=FakeNoBackendError("No backend available"))

    def test_a_string_pyusb_cannot_read_is_a_failure_and_the_device_is_released(self):
        # pyusb 1.3.1 raises ValueError for a string of a device without a language ID (usb/util.py lines 306 to 310).
        module = self.module(error=ValueError("The device has no langid (permission issue, no string descriptors "
                                              "supported or device error)"))
        with self.assertRaisesRegex(hw.Failure, r"^reading the module's descriptors failed: The device has no langid "):
            self.read(module)
        self.assertEqual(self.disposed, [module])

    def test_endpoint_transfer_types(self):
        dev = self.module(endpoints=[FakeEndpoint(0x83, attributes=3, size=8), FakeEndpoint(0x02, attributes=1)])
        with mock.patch.object(hw, "usb", fake_pyusb([dev], [])):
            endpoints = hw.interface_json(dev, dev.config[0])["endpoints"]
        self.assertEqual(endpoints,
                         [{"transfer": "interrupt", "direction": "in", "max_packet_size": 8},
                          {"transfer": "isochronous", "direction": "out", "max_packet_size": 64}])


class CheckIdentityTest(unittest.TestCase):
    def check(self, **changes):
        hw.check_identity({**IDENTITY, "build_id": "abc"}, module_answer(**changes))

    def test_a_matching_module_passes(self):
        self.check()

    def test_the_build_id_of_the_identity_is_no_descriptor(self):
        for build_id in ("abc", "unset"):
            with self.subTest(build_id=build_id):
                hw.check_identity({**IDENTITY, "build_id": build_id}, module_answer())

    def test_the_protocol_version_of_the_identity_is_no_descriptor(self):
        for protocol in (1, 2):
            with self.subTest(protocol=protocol):
                hw.check_identity({**IDENTITY, "protocol": protocol, "build_id": "abc"}, module_answer())

    def test_a_wrong_descriptor_is_the_first_divergence(self):
        with self.assertRaisesRegex(hw.Failure, r"^the module's product is 'other', the identity of fw-core says "
                                                r"'fw bridge'$"):
            self.check(product="other", max_power_ma=100)

    def test_a_wrong_interface_string_names_its_path(self):
        interfaces = json.loads(json.dumps(IDENTITY["interfaces"]))
        interfaces[0]["string"] = "Other"
        with self.assertRaisesRegex(hw.Failure, r"^the module's interfaces\[0\]\.string is 'Other', the identity of "
                                                r"fw-core says 'Reset'$"):
            self.check(interfaces=interfaces)

    def test_a_missing_interface_is_a_divergence_of_the_list(self):
        with self.assertRaisesRegex(hw.Failure, r"^the module's interfaces is \[\], the identity of fw-core says \[\{"):
            self.check(interfaces=[])

    def test_a_key_the_identity_lacks_is_a_divergence(self):
        with self.assertRaisesRegex(hw.Failure, r"^the module's extra is 1, the identity of fw-core says None$"):
            self.check(extra=1)

    def test_a_serial_number_that_is_not_16_uppercase_hex_digits_is_a_failure(self):
        for serial in ("0123456789abcdef", "0123456789ABCDE", "0123456789ABCDEF0", None):
            with self.subTest(serial=serial), \
                    self.assertRaisesRegex(hw.Failure, r"is not 16 uppercase hex digits$"):
                self.check(serial_number=serial)


class SymbolsTest(unittest.TestCase):
    NM = (b"20000000 B _RNvCs8xk_14fw_target_test7COUNTER\n08000401 T Reset\n         U __pre_init\n"
          b"08000004 R __RESET_VECTOR\n")

    def test_counter_and_the_reset_handler_without_its_thumb_bit(self):
        self.assertEqual(hw.symbols(self.NM), (0x20000000, 0x08000400))

    def test_a_missing_or_doubled_symbol_is_a_failure(self):
        for output, message in ((b"08000401 T Reset\n", "has 0 symbols COUNTER, not 1"),
                                (self.NM + b"20000004 b COUNTER2\n", "has 2 symbols COUNTER, not 1"),
                                (self.NM.replace(b"T Reset", b"T main"), "has 0 symbols Reset, not 1")):
            with self.subTest(message=message), self.assertRaisesRegex(hw.Failure, f"^the target test image {message}$"):
                hw.symbols(output)


class CliArgvTest(unittest.TestCase):
    def test_the_addresses_are_eight_hex_digits_with_their_prefix(self):
        self.assertEqual(hw.cli_argv(pathlib.Path("/t/fw-host-cli"), SERIAL, pathlib.Path("/t/image"), 0x20000000, 0x258),
                         ["/t/fw-host-cli", "test", "--serial", SERIAL, "--target-image", "/t/image", "--counter",
                          "0x20000000", "--reset", "0x00000258"])


FAKE_CARGO = r"""
import json, os, pathlib, sys
state, args = pathlib.Path(os.environ["FAKE_STATE"]), sys.argv[1:]
with open(state / "cargo.jsonl", "a") as f:
    f.write(json.dumps({"args": args, "build_id": os.environ.get("FW_BUILD_ID")}) + "\n")
if "--example" in args:
    name, exe = "identity", state / "identity"
    exe.write_text(f"#!/bin/sh\ncat {state / 'identity.json'}\n")
    exe.chmod(0o755)
elif "fw-host-cli" in args:
    name, exe = "fw-host-cli", state / "fw-host-cli"
    exe.write_text(f"#!/bin/sh\necho \"$@\" > {state / 'cli.args'}\ncat {state / 'cli.out'}\n"
                   f"exit $(cat {state / 'cli.code'})\n")
    exe.chmod(0o755)
else:
    name = args[args.index("-p") + 1]
    exe = state / name
    exe.write_bytes(b"")
print(json.dumps({"reason": "compiler-artifact", "target": {"name": name}, "executable": str(exe)}))
"""


class TestCommandTest(ToolsTest):
    """`hw.test` on a temporary repository with a fake cargo, picotool, sysfs, and USB seam."""

    def setUp(self):
        super().setUp()
        self.state, self.repo, self.usb = self.dir / "state", self.dir / "repo", self.dir / "usb"
        self.state.mkdir()
        patcher = mock.patch.dict(os.environ, {"FAKE_STATE": str(self.state)})
        patcher.start()
        self.addCleanup(patcher.stop)
        (self.repo / "hardware/fw").mkdir(parents=True)
        (self.repo / "hardware/fw/Cargo.toml").write_text("[workspace]\n")
        git(self.repo, "init", "-q")
        git(self.repo, "add", "-A")
        git(self.repo, "commit", "-q", "-m", "start")
        self.ident = hw.build_id(self.repo)
        self.usb.mkdir()
        self.bootsel(SERIAL)
        write_tool(self.bin / "cargo", f"#!{PY}\n{FAKE_CARGO}")
        part = self.usb / ".1-4.part"
        self.tool("picotool", f"[ $1 = load ] && [ -z \"$FAKE_NO_FIRMWARE\" ] && mkdir {part} && echo 1209 > "
                              f"{part}/idVendor && echo 0001 > {part}/idProduct && echo {SERIAL} > {part}/serial && "
                              f"mv {part} {self.usb}/1-4; exit 0")
        (self.state / "nm.out").write_bytes(SymbolsTest.NM)
        self.tool("arm-none-eabi-nm", f"echo \"$@\" > {self.state}/nm.args; cat {self.state}/nm.out")
        self.identity({**IDENTITY, "build_id": self.ident})
        self.cli(re.sub(r"build ID \w+", f"build ID {self.ident}", CLI_OUTPUT))
        self.reads = []
        self.answer = module_answer()

    def bootsel(self, serial):
        dev = self.usb / "1-2"
        dev.mkdir()
        (dev / "idVendor").write_text("2e8a\n")
        (dev / "idProduct").write_text("000f\n")
        if serial:
            (dev / "serial").write_text(f"{serial}\n")

    def identity(self, value):
        (self.state / "identity.json").write_text(value if isinstance(value, str) else json.dumps(value))

    def cli(self, output, code=0):
        """What the fake fw-host-cli prints, and its exit code."""
        (self.state / "cli.out").write_text(output)
        (self.state / "cli.code").write_text(str(code))

    def read_module(self, serial):
        self.reads.append(serial)
        if isinstance(self.answer, hw.Failure):
            raise self.answer
        return self.answer

    def run_test(self):
        with mock.patch.object(hw, "read_module", self.read_module), contextlib.redirect_stdout(io.StringIO()) as out:
            hw.test(self.repo, self.usb)
        return out.getvalue()

    def test_a_passing_run_flashes_checks_the_descriptors_runs_the_bridge_and_swd_steps_and_checks_the_session(self):
        out = self.run_test()
        self.assertEqual(self.reads, [SERIAL])
        steps = "".join(CLI_OUTPUT.splitlines(keepends=True)[1:])
        self.assertRegex(out, rf"(?s)^building fw {self.ident} .*\nflashed fw {self.ident}\nmodule {SERIAL}: "
                              rf"descriptors match fw-core\nsession: build ID {self.ident}, protocol 1, .*\n"
                              rf"{re.escape(steps)}"
                              rf"hardware test of fw {self.ident} passed\n$")
        image = self.state / "fw-target-test"
        self.assertEqual((self.state / "nm.args").read_text(), f"{image}\n")
        self.assertEqual((self.state / "cli.args").read_text(),
                         f"test --serial {SERIAL} --target-image {image} --counter 0x20000000 --reset 0x08000400\n")
        builds = [json.loads(line) for line in (self.state / "cargo.jsonl").read_text().splitlines()]
        self.assertEqual([b["build_id"] for b in builds], [self.ident] * 4)
        self.assertEqual([b["args"][:6] for b in builds],
                         [["build", "--release", "-p", "fw", "--target", "thumbv8m.main-none-eabihf"],
                          ["build", "-p", "fw-core", "--example", "identity", "--message-format=json-render-diagnostics"],
                          ["build", "--release", "-p", "fw-target-test", "--target", "thumbv8m.main-none-eabihf"],
                          ["build", "-p", "fw-host-cli", "--message-format=json-render-diagnostics"]])

    def test_a_failing_bridge_step_is_a_failure_with_its_divergence(self):
        line = "fw-host-cli test: step 2, the DMA checks: a chained pair: op 3, Wait, answered Busy; expected Done"
        self.cli(f"session: build ID {self.ident}, protocol 1, arena 4 bytes\n{line}\n", code=1)
        log = r" \(log: .*fw-host-cli\.log\)$"
        with self.assertRaisesRegex(hw.Failure, rf"^fw-host-cli test exited 1: {re.escape(line)}{log}"):
            self.run_test()

    def test_another_build_id_or_protocol_from_the_session_is_a_failure(self):
        cases = (("build ID other, protocol 1", rf"build ID is 'other', the tree's is '{self.ident}'$"),
                 (f"build ID {self.ident}, protocol 2", r"protocol is 2, the identity of fw-core says 1$"))
        for session, failure in cases:
            with self.subTest(session=session):
                self.cli(f"session: {session}, arena 4 bytes\n")
                with self.assertRaisesRegex(hw.Failure, rf"^the module's {failure}"):
                    self.run_test()

    def test_a_session_build_id_unset_like_the_identity_is_a_failure_when_the_tree_has_another(self):
        self.identity({**IDENTITY, "build_id": "unset"})
        self.cli("session: build ID unset, protocol 1, arena 4 bytes\n")
        with self.assertRaisesRegex(hw.Failure, rf"^the module's build ID is 'unset', the tree's is '{self.ident}'$"):
            self.run_test()

    def test_output_without_a_session_line_is_a_failure(self):
        self.cli("step 1, the I2C loopback at 10 kHz: passed\n")
        with self.assertRaisesRegex(hw.Failure, r"^fw-host-cli test printed no session line \(log: .*fw-host-cli\.log\)"):
            self.run_test()

    def assert_fails_before_the_bridge_steps(self, message):
        """`hw.test` fails with `message`, and fw-host-cli never ran."""
        with self.assertRaisesRegex(hw.Failure, message):
            self.run_test()
        self.assertFalse((self.state / "cli.args").exists())

    def test_a_boot_rom_without_a_serial_number_is_a_failure(self):
        (self.usb / "1-2/serial").unlink()
        self.assert_fails_before_the_bridge_steps(r"^the module's boot ROM has no USB serial number, so the test "
                                                  r"cannot find the module$")

    def test_firmware_that_does_not_appear_after_the_load_is_a_failure(self):
        with mock.patch.dict(os.environ, {"FAKE_NO_FIRMWARE": "1"}), mock.patch.object(hw, "FIRMWARE_WAIT", 0.3), \
                mock.patch.object(hw, "POLL", 0.02):
            self.assert_fails_before_the_bridge_steps(rf"^this firmware \(1209:0001\) with serial number {SERIAL} "
                                                      r"did not appear within 0.3 s after the load$")
        self.assertEqual(self.reads, [])

    def test_no_module_on_usb_is_a_failure(self):
        self.answer = hw.Failure(f"no module (1209:0001) with serial number {SERIAL} on USB")
        self.assert_fails_before_the_bridge_steps(r"^no module \(1209:0001\) with serial number 0123456789ABCDEF on "
                                                  r"USB$")

    def test_a_wrong_descriptor_is_a_failure(self):
        self.answer = module_answer(manufacturer="other")
        self.assert_fails_before_the_bridge_steps(r"^the module's manufacturer is 'other', the identity of fw-core "
                                                  r"says 'sim'$")

    def test_a_target_test_image_without_counter_is_a_failure(self):
        (self.state / "nm.out").write_bytes(b"08000401 T Reset\n")
        self.assert_fails_before_the_bridge_steps(r"^the target test image has 0 symbols COUNTER, not 1$")

    def test_an_identity_example_without_json_is_a_failure(self):
        self.identity("Compiling fw-core\n")
        self.assert_fails_before_the_bridge_steps(r"^the example identity printed no JSON \(log: .*identity.log\)$")


if __name__ == "__main__":
    unittest.main()
