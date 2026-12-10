# /// script
# requires-python = ">=3.13"
# ///
"""`./x env`, `./x hw`, `./x perf`, and `./x corpus`: a command in the pinned dev container, built once per environment
definition. The image tag is a content hash of ENV_FILES, so any checkout computes its own tag and gets the matching
image. Without a terminal, the podman client (and `ch lock run` for `./x hw`) runs in a process group of its own: x's
SIGTERM to the stage's group reaches only this stage, which removes the container first and then ends the client."""
import contextlib, fcntl, hashlib, json, os, pathlib, select, shlex, shutil, signal, subprocess, sys, tempfile
import time, tomllib, uuid

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/gate"))
from host import host_cores, host_memory  # noqa: E402  (the host's share)
sys.path.insert(0, str(ROOT / "tools"))
from tool import cache  # noqa: E402

ENV_FILES = ["env/Containerfile", "env/versions.toml", "env/python-requirements.lock", "env/fetch.py",
             "tools/tool/fetch.py"]
CACHE = cache.root()  # the tool cache
IMAGE = "localhost/sim-env"
SIGNALS = (signal.SIGTERM, signal.SIGINT, signal.SIGHUP)
# The worktree's target/ is mounted here and is every build's CARGO_TARGET_DIR: build state naming the target
# directory (CMake caches, generated sources, OUT_DIR paths in binaries) and the perf binaries are then the same in
# every worktree.
TARGET = "/target"


def tag():
    """The image tag of this checkout's environment definition: a content hash of ENV_FILES."""
    h = hashlib.sha256()
    for f in ENV_FILES:
        h.update(f.encode() + b"\0" + (ROOT / f).read_bytes() + b"\0")
    return h.hexdigest()[:16]


def image():
    """The image name of this checkout; also the key of its firmware corpus."""
    return f"{IMAGE}:{tag()}"


def build():
    subprocess.run([sys.executable, "-I", str(ROOT / "env/fetch.py")], check=True)
    v = tomllib.loads((ROOT / "env/versions.toml").read_text())
    r = v["rust"]
    cmd = ["podman", "build", "-f", "env/Containerfile", "-t", image(),
           "-v", f"{CACHE / 'dl'}:/dl:ro,Z",
           "--build-arg", f"BASE_IMAGE={v['base']['image']}",
           "--build-arg", f"RUST_VERSION={r['version']}",
           "--build-arg", f"RUST_TARGETS={','.join(r['targets'])}",
           "--build-arg", f"RUST_COMPONENTS={','.join(r['components'])}",
           "--label", f"sim-env.tag={tag()}", "."]
    subprocess.run(cmd, cwd=ROOT, check=True)


def ensure_image():
    if subprocess.run(["podman", "image", "exists", image()]).returncode != 0:
        print(f"building {image()} (once per environment definition)", file=sys.stderr)
        build()


def git_common_dir():
    out = subprocess.run(["git", "rev-parse", "--path-format=absolute", "--git-common-dir"],
                         cwd=ROOT, capture_output=True, text=True, check=True)
    return pathlib.Path(out.stdout.strip())


# The lowest CPU and I/O priority, put before the command itself inside the container (a nice on the podman client
# would not reach it).
POLITE_PREFIX = ["nice", "-n", "19", "ionice", "-c3"]
# Equal CPU weight of every polite container, as podman --cpu-shares.
CPU_SHARES = 1024


def polite_cpus():
    """CARGO_BUILD_JOBS of the polite containers: the cores minus the host's share, at least one."""
    cores = os.cpu_count() or 1
    return max(1, cores - host_cores(cores))


def polite_memory_bytes(meminfo="/proc/meminfo"):
    """--memory bytes of every polite container: host RAM minus the host's share, read at run time. cgroup v2 counts
    the container's page cache against it, so build files cannot push the desktop into swap. A host whose RAM is at
    most its own share refuses the run."""
    with open(meminfo) as f:
        total = next(int(line.split()[1]) * 1024 for line in f if line.startswith("MemTotal:"))
    host = host_memory(total)
    if total <= host:
        sys.exit(f"host has {total / 2**30:g} GiB RAM; a run needs more than the host's share of {host / 2**30:g} GiB")
    return total - host


def run_in_env(argv, env=(), opts=()):
    """Run argv in the dev container and exit with its exit code. See env_command."""
    sys.exit(run_container(*env_command(argv, env, opts)))


def env_command(argv, env=(), opts=(), low_priority=True):
    """(podman command, container name) of argv in the dev container, with its share of the machine
    (polite_memory_bytes, polite_cpus). low_priority: the processes run at the lowest CPU and I/O priority
    (POLITE_PREFIX); `./x hw` opts out (the tools' timeouts must not starve behind a gate)."""
    mem = polite_memory_bytes()  # a small host refuses before anything starts
    ensure_image()
    (ROOT / "target").mkdir(exist_ok=True)  # bind mount source of TARGET
    (CACHE / "cache").mkdir(parents=True, exist_ok=True)
    # Shared SELinux label (z, not Z): several containers use the cache volume at the same time, and a
    # private relabel by a new container revokes access for the ones already running.
    mounts = [f"{ROOT}:{ROOT}:z", f"{ROOT / 'target'}:{TARGET}:z", f"{CACHE / 'cache'}:/cache:z"]
    if (CACHE / "sources").is_dir():  # downloaded documents: untrusted data, read-only
        mounts.append(f"{CACHE / 'sources'}:/sources:ro,z")
    common = git_common_dir()
    if not common.is_relative_to(ROOT):  # worktree: its git metadata lives in the main repo
        mounts.append(f"{common}:{common}:z")
    # --init: a reaper as PID 1, so orphaned children (mold, git) do not stay zombies. --name: the client removes
    # the container when it is killed (run_container); podman does not stop a container whose client died.
    name = f"sim-env-{os.getpid()}-{uuid.uuid4().hex[:8]}"
    cmd = ["podman", "run", "--rm", "--init", "--name", name, "--userns=keep-id", "-w", str(ROOT), *opts]
    if sys.stdin.isatty():
        cmd.append("-it")
    for m in mounts:
        cmd += ["-v", m]
    cmd += ["-e", f"CARGO_TARGET_DIR={TARGET}", "-e", "CARGO_HOME=/cache/cargo",
            "-e", "SCCACHE_CACHE_SIZE=50G"]  # default 10 GiB evicts on a full cache
    for e in env:
        cmd += ["-e", e]
    cmd += [f"--cpu-shares={CPU_SHARES}", f"--memory={mem}", f"--memory-swap={mem}"]  # no container swap
    if not any(e.startswith("CARGO_BUILD_JOBS=") for e in env):
        cmd += ["-e", f"CARGO_BUILD_JOBS={polite_cpus()}"]
    cmd.append(image())
    cmd += (POLITE_PREFIX if low_priority else []) + (argv or ["bash"])
    return cmd, name


CLIENT_END_TIMEOUT = 5  # seconds the client process has after SIGTERM before SIGKILL


def run_container(cmd, name, relay=None):
    """Run the podman command; if this stage is terminated (SIGTERM, SIGINT, SIGHUP) or fails, remove the container
    `name`, so that nothing keeps running without a client, then end the client: SIGTERM, and SIGKILL after
    CLIENT_END_TIMEOUT. Without a terminal the client runs in a process group of its own, which that ends whole; with
    one it stays in the terminal's foreground group, where podman reads it. relay: called with the process, its stderr
    a pipe, until the pipe's end; without it, the command writes to this stderr. Returns the exit code."""
    def remove():
        try:
            subprocess.run(["podman", "rm", "-f", "-t", "0", name], stdout=subprocess.DEVNULL,
                           stderr=subprocess.DEVNULL, timeout=60)
        except (OSError, subprocess.TimeoutExpired) as e:  # the client's end below must still come
            print(f"x env: removing the container {name}: {e}", file=sys.stderr)

    def on_signal(signum, _frame):
        for sig in SIGNALS:  # uv forwards x's SIGTERM too: the second must not cut the cleanup short
            signal.signal(sig, signal.SIG_IGN)
        sys.exit(128 + signum)  # the finally below removes the container

    group = not sys.stdin.isatty()
    proc = started(lambda: subprocess.Popen(cmd, stderr=subprocess.PIPE if relay else None,
                                            process_group=0 if group else None), on_signal)
    try:
        resume(on_signal)
        if relay:
            relay(proc)
        return proc.wait()
    finally:
        if proc.poll() is None:  # leaving on a signal or an error: the container goes, then the podman client
            for sig in SIGNALS:
                signal.signal(sig, signal.SIG_IGN)
            remove()
            end(proc, signal.SIGTERM, group)
            try:
                proc.wait(timeout=CLIENT_END_TIMEOUT)
            except subprocess.TimeoutExpired:  # it ignores SIGTERM
                end(proc, signal.SIGKILL, group)
                proc.wait()
            if group:  # what the client started and left behind
                end(proc, signal.SIGKILL, group)


PENDING = []  # the signals that arrived while a client was starting (started)


def started(start, handler):
    """start() with SIGNALS held: one that arrives before the caller holds the process and its `try` is noted, and
    resume() then hands it to `handler`. A blocked signal mask would be inherited by the child, so they are noted
    instead."""
    PENDING.clear()
    for sig in SIGNALS:
        signal.signal(sig, lambda signum, _frame: PENDING.append(signum))
    try:
        return start()
    except BaseException:
        resume(handler)
        raise


def resume(handler):
    """SIGNALS go to `handler` again, which gets the first one that arrived while they were held."""
    for sig in SIGNALS:
        signal.signal(sig, handler)
    if PENDING:
        handler(PENDING[0], None)


def end(proc, sig, group):
    """Sends `sig` to the client `proc`, to its whole group when it has one of its own."""
    with contextlib.suppress(ProcessLookupError):
        os.killpg(proc.pid, sig) if group else proc.send_signal(sig)


HW_LOCK = "fw-probe"  # the CodeHydra lock of the driver module (hardware/fw/README.md)
# The checkout's own lock: CodeHydra's lock belongs to the workspace, but `ch lock run` releases it when its process
# ends, so a second `./x hw` of the same checkout could lose fw-probe while the first still flashes.
HW_CHECKOUT_LOCK = "target/hw.lock"
HW_OPTS = ["-v", "/dev/bus/usb:/dev/bus/usb", "--security-opt", "label=disable"]
# Runs under `ch lock run` on the host: marks the start in the status file, runs the podman command, records its exit
# status. No status file after `ch` returns means `ch` did not run the command (lock refused or a `ch` error).
HW_WRAPPER = 's=$1; shift; : > "$s"; "$@"; echo $? > "$s"'
LOCK_START_TIMEOUT = 30  # seconds from starting `ch` to the wrapper's start mark; the started command has no limit
LOCK_START_POLL = 0.05  # seconds between two looks for the start mark


def hw_code(argv):
    """`./x hw CMD`: CMD in the dev container with the host's USB devices, under the lock fw-probe and the checkout's
    lock HW_CHECKOUT_LOCK; its exit code."""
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
    with lock:  # the kernel releases the lock when this process ends, however
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            print(f"x hw: another ./x hw of this checkout holds {HW_CHECKOUT_LOCK}", file=sys.stderr)
            return 1
        return hw_locked_code(ch, argv)


def hw_locked_code(ch, argv):
    """hw_code once the checkout's lock is held. The status file is fresh per call, so one that a killed run left
    never reads as this run's."""
    cmd, name = env_command(argv, opts=HW_OPTS, low_priority=False)
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="hw-") as tmp:
        status = pathlib.Path(tmp) / "status"
        relay = StartRelay(status)
        try:
            run_container([ch, "lock", "run", HW_LOCK, shlex.join(argv or ["bash"]), "--no-wait", "--",
                           "sh", "-c", HW_WRAPPER, "sh", str(status), *cmd], name, relay)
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
    """`ch` ran LOCK_START_TIMEOUT without starting the command; run_container's cleanup then ends it."""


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
        """After ch's stderr ended: returns once ch exits or the command starts; run_container waits for the end."""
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


PERF_OPTS = ["--security-opt", f"seccomp={ROOT / 'env/seccomp-perf.json'}", "--security-opt", "label=disable"]


def perf_command(rest):
    """(argv, podman opts) of `./x perf ARGS`: perf in the perf-enabled container (a seccomp profile that allows
    perf_event_open, no SELinux label). A polite container; user-space events only (host
    perf_event_paranoid = 2)."""
    if not rest:
        sys.exit("usage: ./x perf stat|record|report|annotate|... ARGS (perf in the container; user-space events, e.g. -e instructions:u)")
    return ["perf", *rest], PERF_OPTS


def main(cmd, rest):
    if cmd == "env":
        if rest[:1] == ["--tag"]:
            print(image())
        elif rest[:1] == ["--build"]:
            build()
        else:
            run_in_env(rest)
    elif cmd == "hw":
        sys.exit(hw_code(rest))
    elif cmd == "corpus":
        run_in_env(["python3", "-I", str(ROOT / "corpus/build.py"), *rest], env=[f"SIM_ENV_IMAGE={image()}"])
    elif cmd == "perf":
        argv, opts = perf_command(rest)
        run_in_env(argv, opts=opts)
    else:
        sys.exit(f"env: unknown command {cmd!r}")


if __name__ == "__main__":
    for sig in (signal.SIGINT, signal.SIGHUP):  # as SIGTERM, until run_container takes them
        signal.signal(sig, signal.SIG_DFL)
    main(sys.argv[1], sys.argv[2:])
