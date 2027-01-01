"""x, the dispatcher. Without a terminal, a SIGTERM to x stops the stage and its children, also a tool test's child in
a session of its own; from a terminal, x execs the stage, which reads the terminal, and ^C ends it and its children.
Guards: a stopped `x` that leaves its stage's processes running (AGENTS.md rule 7), an `x` between the terminal and the
stage, and a shell's switch that lifts the watchdog's limits in a command's tests."""
import contextlib, fcntl, os, pathlib, shutil, signal, subprocess, termios, time, unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
WORK = ROOT / "target/tool-tests/x"
# A stage, in place of the cargo stage of a copy of x: with --read it reads a line first; then it starts a child that
# sleeps and writes the file `pids` into the directory ARGV[2]: its pid, the child's, its group, its parent (uv), the
# line.
STAGE = """
import os, pathlib, signal, subprocess, sys
signal.signal(signal.SIGINT, signal.SIG_DFL)
out = pathlib.Path(sys.argv[2])
line = sys.stdin.readline() if "--read" in sys.argv else ""
child = subprocess.Popen(["sleep", "300"])
(out / "pids.part").write_text(f"{os.getpid()} {child.pid} {os.getpgrp()} {os.getppid()}\\n{line}")
(out / "pids.part").rename(out / "pids")
child.wait()
"""
# A tool test whose child sleeps, for `./x test-tools`, which runs it in a session of its own.
SLEEPER = """
import os, pathlib, subprocess, unittest
class Sleep(unittest.TestCase):
    def test_sleep(self):
        child = subprocess.Popen(["sleep", "300"])
        out = pathlib.Path(__file__).parent
        (out / "pids.part").write_text(f"{os.getpid()} {child.pid} {os.getpgrp()} {os.getppid()}\\n")
        (out / "pids.part").rename(out / "pids")
        child.wait()
"""
WAIT = 60  # seconds, only for a failure: the time a process has to end
POLL = 0.02  # seconds between two looks


def alive(pid):
    """Whether the process PID exists and isn't a zombie."""
    try:
        return pathlib.Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()[0] != "Z"
    except (OSError, IndexError):
        return False


def live(pgid):
    """The pids of the processes of the group PGID that are not zombies."""
    found = []
    for stat in pathlib.Path("/proc").glob("[0-9]*/stat"):
        try:
            fields = stat.read_text().rsplit(")", 1)[1].split()
        except (OSError, IndexError):
            continue
        if fields[0] != "Z" and int(fields[2]) == pgid:
            found.append(int(stat.parent.name))
    return found


class Dispatch(unittest.TestCase):
    def setUp(self):
        self.dir = WORK / self.id().rsplit(".", 1)[-1]
        shutil.rmtree(self.dir, ignore_errors=True)
        self.dir.mkdir(parents=True)
        self.fds, self.procs, self.watched, self.groups = [], [], [], []

    def tearDown(self):
        """Whatever a failed test left running goes."""
        for fd in self.fds:
            os.close(fd)
        for group in self.groups:
            with contextlib.suppress(ProcessLookupError):
                os.killpg(group, signal.SIGKILL)
        for pid in self.watched:
            with contextlib.suppress(ProcessLookupError):
                os.kill(pid, signal.SIGKILL)
        for proc in self.procs:
            with contextlib.suppress(ProcessLookupError):
                if proc.poll() is None and os.getpgid(proc.pid) == proc.pid:  # a session of its own: x is in it
                    os.killpg(proc.pid, signal.SIGKILL)
            proc.kill()
            proc.wait()

    def start(self, argv, **kw):
        self.procs.append(subprocess.Popen(argv, **kw))
        return self.procs[-1]

    def copy_x(self):
        """A copy of x whose cargo stage is STAGE."""
        root = self.dir / "root"
        (root / "tools/cargo").mkdir(parents=True)
        shutil.copy2(ROOT / "x", root / "x")
        (root / "tools/cargo/cargo.py").write_text(STAGE)
        return root / "x"

    def pids(self, proc):
        """(the group; the line read) once the file `pids` is there; the stage, its child, and its parent are watched."""
        out, deadline = self.dir / "pids", time.monotonic() + WAIT
        while not out.exists():
            self.assertIsNone(proc.poll(), "x ended before its stage started")
            self.assertLess(time.monotonic(), deadline, "the stage didn't start, or didn't read its line")
            time.sleep(POLL)
        head, line = out.read_text().split("\n", 1)
        stage, child, group, parent = map(int, head.split())
        self.watched += [stage, child, parent]
        self.groups.append(group)
        return group, line

    def assert_ended(self, group):
        """Every watched process ends, and the group has no live process."""
        deadline = time.monotonic() + WAIT
        while any(map(alive, self.watched)) and time.monotonic() < deadline:
            time.sleep(POLL)
        self.assertEqual([p for p in self.watched if alive(p)], [], "a process of the stage is still running")
        self.assertEqual(live(group), [])

    def test_a_sigterm_without_a_terminal_ends_the_stage_and_its_child(self):
        proc = self.start([self.copy_x(), "cargo", self.dir], stdin=subprocess.DEVNULL)
        group, _ = self.pids(proc)
        self.assertNotEqual(group, os.getpgrp())
        proc.send_signal(signal.SIGTERM)
        self.assertEqual(proc.wait(timeout=WAIT + 30), 128 + signal.SIGTERM)
        self.assertEqual(live(group), [])  # x waited for its group
        self.assert_ended(group)

    def test_a_sigterm_without_a_terminal_ends_a_tool_test_in_its_own_session(self):
        tests = self.dir / "tests"
        tests.mkdir()
        (tests / "test_sleeper.py").write_text(SLEEPER)
        self.dir = tests
        proc = self.start([ROOT / "x", "test-tools", tests], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                          stderr=subprocess.DEVNULL)
        group, _ = self.pids(proc)
        self.assertNotEqual(group, os.getpgid(proc.pid))  # the test's session, not x's group
        proc.send_signal(signal.SIGTERM)
        self.assertEqual(proc.wait(timeout=WAIT + 30), 128 + signal.SIGTERM)
        self.assert_ended(group)

    def test_from_a_terminal_the_stage_reads_it_and_ctrl_c_ends_it_and_its_child(self):
        master, slave = os.openpty()
        self.fds.append(master)
        proc = self.start([self.copy_x(), "cargo", self.dir, "--read"], stdin=slave, stdout=slave, stderr=slave,
                          start_new_session=True, preexec_fn=lambda: fcntl.ioctl(0, termios.TIOCSCTTY, 0))
        os.close(slave)
        os.write(master, b"a line\n")
        group, line = self.pids(proc)
        self.assertEqual(line, "a line\n")
        self.assertEqual(group, proc.pid)  # x's group: x exec'd the stage, which holds the terminal
        os.write(master, b"\x03")
        proc.wait(timeout=WAIT)
        self.assert_ended(group)

    def test_the_stage_gets_no_switch_that_lifts_the_watchdogs_limits(self):
        x = self.copy_x()
        (x.parent / "tools/cargo/cargo.py").write_text(
            "import os\nprint(*sorted(k for k in os.environ if k.startswith('SIM_WATCHDOG_')))\n")
        switches = {"SIM_WATCHDOG_MEMCHECK": "1", "SIM_WATCHDOG_MUTANTS": "1"}
        out = subprocess.run([x, "cargo"], env={**os.environ, **switches, "SIM_WATCHDOG_MARKS": "kept"},
                             stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=WAIT, check=True).stdout
        self.assertEqual(out.split(), ["SIM_WATCHDOG_MARKS"])


if __name__ == "__main__":
    unittest.main()
