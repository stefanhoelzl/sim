# /// script
# requires-python = ">=3.13"
# ///
"""`./x hw CMD`: a command that uses the boards on USB, natively, with the pinned picotool, Arm GNU toolchain, and mold on
its PATH, under the CodeHydra lock of the driver module (hardware/fw/hardware-test.md, "USB access")."""
import fcntl, json, os, pathlib, select, shlex, shutil, signal, subprocess, sys, tempfile, time

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/env"))
from env import run_client  # noqa: E402
sys.path.insert(0, str(ROOT / "tools"))
from tool import arm_gcc, mold, picotool  # noqa: E402
from tool.install import ToolError  # noqa: E402

HW_LOCK = "fw-probe"  # the CodeHydra lock of the driver module (hardware/fw/README.md)
# The checkout's own lock: CodeHydra's lock belongs to the workspace, but `ch lock run` releases it when its process
# ends, so a second `./x hw` of the same checkout could lose fw-probe while the first still flashes.
HW_CHECKOUT_LOCK = "target/hw.lock"
# CARGO_TARGET_DIR of the command: a directory of its own, so that a gate's builds don't wait for the board's.
TARGET = ROOT / "target/native/hw"
# Runs under `ch lock run` on the host: marks the start in the status file, runs the command, records its exit
# status. No status file after `ch` returns means `ch` did not run the command (lock refused or a `ch` error).
HW_WRAPPER = 's=$1; shift; : > "$s"; "$@"; echo $? > "$s"'
LOCK_START_TIMEOUT = 30  # seconds from starting `ch` to the wrapper's start mark; the started command has no limit
LOCK_START_POLL = 0.05  # seconds between two looks for the start mark


def environment(base):
    """A copy of the environment `base` with picotool, the Arm GNU toolchain, and mold first on PATH, each installed
    first where needed, and CARGO_TARGET_DIR at TARGET."""
    dirs = [picotool.path().parent, arm_gcc.path() / "bin", mold.path().parent]
    path = os.pathsep.join([*map(str, dirs), *filter(None, [base.get("PATH")])])
    return {**base, "PATH": path, "CARGO_TARGET_DIR": str(TARGET)}


def hw_code(argv):
    """`./x hw CMD`: CMD natively in the repository's root with environment(), under the lock fw-probe and the
    checkout's lock HW_CHECKOUT_LOCK; its exit code."""
    ch = shutil.which("ch")
    if ch is None:
        print(f"x hw: no `ch` on the host; ./x hw runs under the CodeHydra lock {HW_LOCK}", file=sys.stderr)
        return 1
    try:
        (ROOT / "target").mkdir(exist_ok=True)
        lock = open(ROOT / HW_CHECKOUT_LOCK, "a")
    except OSError as e:  # for example target/ is a file
        print(f"x hw: {e.filename}: {e.strerror or e}", file=sys.stderr)
        return 1
    try:
        env = environment(os.environ)
    except ToolError as e:
        print(f"x hw: {e}", file=sys.stderr)
        return 1
    with lock:  # the kernel releases the lock when this process ends, however
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            print(f"x hw: another ./x hw of this checkout holds {HW_CHECKOUT_LOCK}", file=sys.stderr)
            return 1
        return hw_locked_code(ch, argv or ["bash"], env)


def hw_locked_code(ch, argv, env):
    """hw_code once the checkout's lock is held. The status file is fresh per call, so one that a killed run left
    never reads as this run's."""
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="hw-") as tmp:
        status = pathlib.Path(tmp) / "status"
        relay = StartRelay(status)
        try:
            run_client([ch, "lock", "run", HW_LOCK, shlex.join(argv), "--no-wait", "--",
                        "sh", "-c", HW_WRAPPER, "sh", str(status), *argv], relay, cwd=ROOT, env=env)
        except StartTimeout:
            print(f"x hw: `ch lock run` did not start the command within {LOCK_START_TIMEOUT} s", file=sys.stderr)
            return 1
        if not status.exists():
            print(f"x hw: lock {HW_LOCK} not taken: {relay.ch_error()}", file=sys.stderr)
            return 1
        relay.flush()  # held output of a start mark that appeared only after ch's stderr ended; usually nothing
        if not (code := status.read_text().strip()):
            print("x hw: the command ended without an exit status", file=sys.stderr)
            return 1
        return int(code)


class StartTimeout(Exception):
    """`ch` ran LOCK_START_TIMEOUT without starting the command; run_client's cleanup then ends it."""


class StartRelay:
    """Passes the stderr of `ch lock run` through once the command started (its status file exists) and holds back
    what came before: `ch`'s own error, which hw_code turns into one line. Raises StartTimeout when the start takes
    longer than LOCK_START_TIMEOUT, also when `ch` closes its stderr before the start and then neither exits nor starts
    the command. The deadline bounds only the start: once the status file exists, the command runs without a limit."""
    def __init__(self, started):
        self.started, self.held = started, b""

    def __call__(self, proc):
        fd = proc.stderr.fileno()
        deadline = time.monotonic() + LOCK_START_TIMEOUT
        while not self.started.exists():
            if (left := deadline - time.monotonic()) <= 0:
                raise StartTimeout
            if select.select([fd], [], [], min(left, LOCK_START_POLL))[0]:
                if not (chunk := os.read(fd, 1 << 16)):
                    return self.wait_exit(proc, deadline)  # ch's stderr ended before the start: a refusal or an error
                self.held += chunk
        self.flush()
        while chunk := os.read(fd, 1 << 16):
            sys.stderr.buffer.write(chunk)
            sys.stderr.buffer.flush()

    def wait_exit(self, proc, deadline):
        """After ch's stderr ended: returns once ch exits or the command starts; run_client waits for the end."""
        while not self.started.exists():
            if (left := deadline - time.monotonic()) <= 0:
                raise StartTimeout
            try:
                proc.wait(timeout=min(left, LOCK_START_POLL))
                return
            except subprocess.TimeoutExpired:
                pass

    def flush(self):
        sys.stderr.buffer.write(self.held)
        sys.stderr.buffer.flush()
        self.held = b""

    def ch_error(self):
        """The `error` of ch's JSON error line, else its last line of text."""
        lines = self.held.decode(errors="replace").strip().splitlines()
        if not lines:
            return "ch ran nothing and said nothing"
        try:
            return str(json.loads(lines[-1])["error"])
        except (ValueError, KeyError, TypeError):
            return lines[-1]


if __name__ == "__main__":
    for sig in (signal.SIGINT, signal.SIGHUP):  # as SIGTERM, until run_client takes them
        signal.signal(sig, signal.SIG_DFL)
    sys.exit(hw_code(sys.argv[2:]))
