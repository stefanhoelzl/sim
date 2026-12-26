# /// script
# requires-python = ">=3.13"
# ///
"""`./x env` and `./x corpus`: a command in the pinned dev container, built once per environment definition. The image
tag is a content hash of ENV_FILES and the image's pins (image_pins), so any checkout computes its own tag and gets the
matching image. Without a terminal, the podman client runs in a process group of its own: x's SIGTERM to the stage's
group reaches only this stage, which removes the container first and then ends the client."""
import contextlib, hashlib, json, os, pathlib, re, signal, subprocess, sys, time, tomllib, uuid

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/gate"))
from host import host_cores, host_memory  # noqa: E402  (the host's share)
sys.path.insert(0, str(ROOT / "tools"))
from tool import cache  # noqa: E402

CONTAINERFILE = "env/Containerfile"
VERSIONS = "env/versions.toml"
ENV_FILES = [CONTAINERFILE, "env/python-requirements.lock", "env/fetch.py", "tools/tool/fetch.py"]
CACHE = cache.root()  # the tool cache
IMAGE = "localhost/sim-env"
SIGNALS = (signal.SIGTERM, signal.SIGINT, signal.SIGHUP)
# The worktree's target/ is mounted here and is every build's CARGO_TARGET_DIR: build state naming the target
# directory (CMake caches, generated sources, OUT_DIR paths in binaries) is then the same in every worktree.
TARGET = "/target"


def image_pins(versions, containerfile):
    """The part of VERSIONS (parsed) that the image is built from: every table but the downloads, and of those the ones
    CONTAINERFILE's text names as /dl/<name>-<version>/. The other downloads are the native tool modules'."""
    named = set(re.findall(r"/dl/([^/\s]+)", containerfile))
    downloads = {f"{d['name']}-{d['version']}": d for d in versions["download"]}
    if unknown := sorted(named - downloads.keys()):
        sys.exit(f"x env: {CONTAINERFILE} names /dl/{unknown[0]}, which {VERSIONS} doesn't pin")
    return {**versions, "download": [downloads[n] for n in sorted(named)]}


def checkout_pins():
    """image_pins of this checkout."""
    return image_pins(tomllib.loads((ROOT / VERSIONS).read_text()), (ROOT / CONTAINERFILE).read_text())


def tag():
    """The image tag of this checkout's environment definition: a content hash of ENV_FILES and image_pins."""
    h = hashlib.sha256()
    for f in ENV_FILES:
        h.update(f.encode() + b"\0" + (ROOT / f).read_bytes() + b"\0")
    h.update(json.dumps(checkout_pins(), sort_keys=True).encode())
    return h.hexdigest()[:16]


def image():
    """The image name of this checkout; also the key of its firmware corpus."""
    return f"{IMAGE}:{tag()}"


def build():
    v = checkout_pins()
    subprocess.run([sys.executable, "-I", str(ROOT / "env/fetch.py"), *(d["name"] for d in v["download"])], check=True)
    cmd = ["podman", "build", "-f", CONTAINERFILE, "-t", image(),
           "-v", f"{CACHE / 'dl'}:/dl:ro,Z",
           "--build-arg", f"BASE_IMAGE={v['base']['image']}",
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


def run_in_env(argv, env=()):
    """Run argv in the dev container and exit with its exit code. See env_command."""
    sys.exit(run_container(*env_command(argv, env)))


def env_command(argv, env=()):
    """(podman command, container name) of argv in the dev container, with its share of the machine
    (polite_memory_bytes, polite_cpus), at the lowest CPU and I/O priority (POLITE_PREFIX)."""
    mem = polite_memory_bytes()  # a small host refuses before anything starts
    ensure_image()
    (ROOT / "target").mkdir(exist_ok=True)  # bind mount source of TARGET
    (CACHE / "cache").mkdir(parents=True, exist_ok=True)
    # Shared SELinux label (z, not Z): several containers use the cache volume at the same time, and a
    # private relabel by a new container revokes access for the ones already running.
    mounts = [f"{ROOT}:{ROOT}:z", f"{ROOT / 'target'}:{TARGET}:z", f"{CACHE / 'cache'}:/cache:z"]
    common = git_common_dir()
    if not common.is_relative_to(ROOT):  # worktree: its git metadata lives in the main repo
        mounts.append(f"{common}:{common}:z")
    # --init: a reaper as PID 1, so orphaned children do not stay zombies. --name: the client removes
    # the container when it is killed (run_container); podman does not stop a container whose client died.
    name = f"sim-env-{os.getpid()}-{uuid.uuid4().hex[:8]}"
    cmd = ["podman", "run", "--rm", "--init", "--name", name, "--userns=keep-id", "-w", str(ROOT)]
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
    cmd += POLITE_PREFIX + (argv or ["bash"])
    return cmd, name


CLIENT_END_TIMEOUT = 5  # seconds the client process and its group have after SIGTERM before SIGKILL
GROUP_POLL = 0.05  # seconds between two looks at the client's group


def run_container(cmd, name):
    """run_client of the podman command, which removes the container `name` first when the stage ends early, so that
    nothing keeps running without a client."""
    def remove():
        try:
            subprocess.run(["podman", "rm", "-f", "-t", "0", name], stdout=subprocess.DEVNULL,
                           stderr=subprocess.DEVNULL, timeout=60)
        except (OSError, subprocess.TimeoutExpired) as e:  # the client's end below must still come
            print(f"x env: removing the container {name}: {e}", file=sys.stderr)

    return run_client(cmd, cleanup=remove)


def run_client(cmd, relay=None, cleanup=lambda: None, **popen):
    """Run cmd; if this stage is terminated (SIGTERM, SIGINT, SIGHUP) or fails, call `cleanup`, then end the client:
    SIGTERM, and SIGKILL after CLIENT_END_TIMEOUT. Without a terminal the client runs in a process group of its own,
    which that ends whole, each process of it with that time; with one it stays in the terminal's foreground group,
    where it reads the terminal. relay: called with the process, its stderr a pipe, until the pipe's end; without it,
    the command writes to this stderr. popen: Popen's cwd and env. Returns the exit code."""
    def on_signal(signum, _frame):
        for sig in SIGNALS:  # uv forwards x's SIGTERM too: the second must not cut the cleanup short
            signal.signal(sig, signal.SIG_IGN)
        sys.exit(128 + signum)  # the finally below ends the client

    group = not sys.stdin.isatty()
    proc = started(lambda: subprocess.Popen(cmd, stderr=subprocess.PIPE if relay else None,
                                            process_group=0 if group else None, **popen), on_signal)
    try:
        resume(on_signal)
        if relay:
            relay(proc)
        return proc.wait()
    finally:
        if proc.poll() is None:  # leaving on a signal or an error
            for sig in SIGNALS:
                signal.signal(sig, signal.SIG_IGN)
            cleanup()
            end(proc, signal.SIGTERM, group)
            deadline = time.monotonic() + CLIENT_END_TIMEOUT
            try:
                proc.wait(timeout=CLIENT_END_TIMEOUT)
            except subprocess.TimeoutExpired:  # it ignores SIGTERM
                end(proc, signal.SIGKILL, group)
                proc.wait()
            if group:  # what the client started: the rest of the time for its own cleanup, then what is left of it
                while alive(proc) and time.monotonic() < deadline:
                    time.sleep(GROUP_POLL)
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


def alive(proc):
    """Whether the process group of the client `proc` has a process left."""
    try:
        os.killpg(proc.pid, 0)
        return True
    except ProcessLookupError:
        return False


def end(proc, sig, group):
    """Sends `sig` to the client `proc`, to its whole group when it has one of its own."""
    with contextlib.suppress(ProcessLookupError):
        os.killpg(proc.pid, sig) if group else proc.send_signal(sig)


def main(cmd, rest):
    if cmd == "env":
        if rest[:1] == ["--tag"]:
            print(image())
        elif rest[:1] == ["--build"]:
            build()
        else:
            run_in_env(rest)
    elif cmd == "corpus":
        run_in_env(["python3", "-I", str(ROOT / "corpus/build.py"), *rest], env=[f"SIM_ENV_IMAGE={image()}"])
    else:
        sys.exit(f"env: unknown command {cmd!r}")


if __name__ == "__main__":
    for sig in (signal.SIGINT, signal.SIGHUP):  # as SIGTERM, until run_container takes them
        signal.signal(sig, signal.SIG_DFL)
    main(sys.argv[1], sys.argv[2:])
