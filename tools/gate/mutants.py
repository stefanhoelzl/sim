# /// script
# requires-python = ">=3.13"
# ///
"""`./x mutants --base REF [--group NAME]...`: cargo-mutants over the Rust changed since REF, the input of the diff read
of a milestone's last feature; with `--group`, only the named mutant groups (a name no workspace has is an error).

For each mutant group of each workspace's data (workspace.py), one run of cargo-mutants (its tool module) in the
workspace's directory: `--in-diff` the workspace's `git diff REF` (the working tree against REF), `--package` the
group's crates, `--test-package` its test packages, the unit tests through nextest (the test classes' targets are
`test = false`, so nextest doesn't build them), `jobs()` mutants at a time,
each in its own copy of the tree with its own target directory and its share of the cores as nextest's test threads,
a build that runs past `BUILD_TIMEOUT` seconds a timeout.
The test timeout comes from the group's own tests. cargo-mutants' baseline runs only the tests of the mutated crates
and sets its timeout from them, while each mutant runs every test package of the group, which takes far longer (the
`sim` group: 85 tests in 0.08 s against 662 in about 15 s, so every mutant that kept the tests passing timed out at
20 s, as a hang does; lean-code feature 9). So before each group the command builds the group's test packages in
the source tree and times one run of them with the mutants' packages, unit tests, and test threads, the timed run.
It passes `--timeout`, cargo-mutants' explicit test timeout, of `test_timeout()` of the timed run: 5 times it, at
least 20 s, the multiplier and minimum of cargo-mutants' auto timeout. `--timeout`, not `--minimum-test-timeout`, so
that no auto timeout enters; the build keeps `--build-timeout`.
Its output goes to target/mutants/<group>/mutants.out/, its copies of the tree below target/mutants/tmp/, a workspace
below the root at its depth with its path dependencies outside it linked to the source tree's (`copy_dir`, `links`). The first
line names the job count and its inputs; then two lines per group: its test timeout with the time it comes from, and
the caught, missed, timeout, and unviable counts with the path of the missed list. Exit 1 when a mutant was missed,
the group's tests fail in the source tree, or cargo-mutants failed. Standard library only, with the tool modules."""
import json, math, os, pathlib, shutil, signal, subprocess, sys, time

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools/gate"))
from host import host_memory  # noqa: E402
import tool.mold, tool.mutants, tool.nextest  # noqa: E402
from tool.install import ToolError  # noqa: E402
import workspace  # noqa: E402

OUT = ROOT / "target/mutants"
# RAM bytes of one job: a hung build grows its rustc about 1 GB a minute, so BUILD_TIMEOUT stops it near 2.5 GB
# (vectors-and-speed feature 2).
JOB_MEMORY = 3 << 30
# A mutant of a loop that a crate's compile-time tables run (sim::desc::tables) never ends its build: the timeout
# makes it a timeout, as a test that never ends is (handler-tier feature 6). Seconds, not a multiple of the base
# build, which a warm target directory makes a few seconds; above a mutant's real build, which takes well under a
# minute, below a hung one's memory.
BUILD_TIMEOUT = 150
COMPLETED = (0, 2, 3)  # cargo-mutants' exit codes of a completed run: all caught, missed mutants, timeouts
OUTCOMES = {"CaughtMutant": "caught", "MissedMutant": "missed", "Timeout": "timeout", "Unviable": "unviable"}
# The multiplier and minimum of cargo-mutants' auto test timeout, applied to the timed run.
TIMEOUT_MULTIPLIER = 5
MINIMUM_TEST_TIMEOUT = 20  # seconds
# Seconds of the source tree's build of a group's test packages, which can be cold, and of their timed run.
TIMING_BUILD_TIMEOUT = 3600
TIMING_TEST_TIMEOUT = 1800


def test_timeout(seconds):
    """The whole seconds of the test timeout of a group whose test packages ran once in SECONDS."""
    return max(MINIMUM_TEST_TIMEOUT, math.ceil(TIMEOUT_MULTIPLIER * seconds))


def verdict(group, code, outcomes, missed_list):
    """(ok, line) of the run of GROUP that exited with CODE and wrote OUTCOMES (its outcomes.json, {} when none)."""
    counts = dict.fromkeys(OUTCOMES.values(), 0)
    for o in outcomes.get("outcomes", []):
        if o.get("summary") in OUTCOMES and o.get("scenario") != "Baseline":
            counts[OUTCOMES[o["summary"]]] += 1
    line = f"{group}: " + ", ".join(f"{n} {kind}" for kind, n in counts.items())
    if code not in COMPLETED:
        return False, f"{line}; cargo-mutants failed with exit {code}"
    if counts["missed"]:
        return False, f"{line}; missed: {missed_list}"
    return True, line


def copy_dir(tmp, ws):
    """The TMPDIR of the runs of the workspace WS below TMP: at the workspace's depth, the directory of its parent
    (TMP/hardware of hardware/fw), so that cargo-mutants' copy of it, a directory there, reaches the paths outside it
    by the manifest's relative paths as the source tree does (../../crates of hardware/fw)."""
    return tmp / pathlib.PurePosixPath(ws.dir).parent if ws.dir else tmp


def links(ws):
    """The top directories, relative to the root, of the path dependencies outside the workspace WS, which TMP links to
    the source tree's: no group of WS mutates them (crates of crates/sim-test-support)."""
    return sorted({pathlib.PurePosixPath(p).parts[0] for p in ws.outside})


def copy_env(env):
    """ENV of a cargo-mutants run: each copy builds in its own target directory, target/native below the copy's
    workspace, a relative path cargo takes from the directory it runs in. A workspace below the root has no
    .cargo/config.toml of its own; its copy finds the root's above target/mutants/tmp, whose target-dir is the source
    tree's, where every copy would build and test the source tree's binaries (the fw groups' mutants all ran there)."""
    return {**env, "CARGO_BUILD_TARGET_DIR": "target/native"}


def jobs(cores, meminfo_text):
    """(jobs, test threads of each job, the run's first line) of a machine with CORES (os.cpu_count()) and
    /proc/meminfo's MEMINFO_TEXT, read once at the run's start. Half the cores, since a mutant's build is mostly one
    rustc; the memory available beyond the host's share (host_memory: the run has no cgroup cap), JOB_MEMORY a job;
    at least 1. Each job's tests get its share of the cores: nextest would start a thread per core in every job, and
    the jobs would slow each other past the test timeout, which one run of the tests alone sets."""
    fields = {}
    for line in meminfo_text.splitlines():
        name, _, rest = line.partition(":")
        fields[name] = rest.split()
    try:
        total, available = (int(fields[name][0]) * 1024 for name in ("MemTotal", "MemAvailable"))
    except (KeyError, IndexError, ValueError):
        sys.exit("mutants: /proc/meminfo has no MemTotal or no MemAvailable line")
    cores = cores or 1
    host = host_memory(total)
    n = max(1, min(cores // 2, (available - host) // JOB_MEMORY))
    threads = max(1, cores // n)
    return n, threads, (f"mutants: {n} jobs, {threads} test threads each, of {cores} cores, "
                        f"{available / 2**30:g} GiB available, the host keeping {host / 2**30:g} GiB")


USAGE = "mutants: usage: ./x mutants --base REF [--group NAME]..."


def parse_args(argv):
    """REF and the groups named by `--group` (none: every group) of `argv`; None where it isn't the usage."""
    base, groups = None, []
    it = iter(argv)
    for a in it:
        v = next(it, None)
        if v is None or v.startswith("-"):
            return None
        if a == "--base" and base is None:
            base = v
        elif a == "--group":
            groups.append(v)
        else:
            return None
    return (base, groups) if base is not None else None


def unknown_groups(wss, groups):
    """The names of `groups` that no workspace's mutant groups have."""
    known = {g for ws in wss for g in ws.mutant_groups}
    return [g for g in groups if g not in known]


def main(argv):
    parsed = parse_args(argv)
    if parsed is None:
        print(USAGE, file=sys.stderr)
        return 1
    base, groups = parsed
    try:
        program = tool.mutants.path()
        path = [*tool.mutants.env(), *tool.nextest.env(), *tool.mold.env()]
    except ToolError as e:
        print(f"x mutants: {e}", file=sys.stderr)
        return 1
    try:
        wss = [workspace.load(ROOT, d) for d in workspace.discover(ROOT)]
    except workspace.WorkspaceError as e:
        print(f"mutants: {e}", file=sys.stderr)
        return 1
    if unknown := unknown_groups(wss, groups):
        print(f"mutants: no mutant group {', '.join(unknown)}", file=sys.stderr)
        return 1
    n_jobs, threads, line = jobs(os.cpu_count(), pathlib.Path("/proc/meminfo").read_text())
    print(line, flush=True)
    tmp = OUT / "tmp"
    shutil.rmtree(tmp, ignore_errors=True)
    tmp.mkdir(parents=True)
    # cargo-mutants builds in a copy of the tree, where the relative linker of .cargo/config.toml can't be executed;
    # the linker is a host tool, not code under mutation, so the copy uses the source tree's by its absolute path.
    env = {**os.environ, "TMPDIR": str(tmp), "PATH": os.pathsep.join([*path, os.environ.get("PATH", "")]),
           "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER": str(ROOT / "tools/linker/cc-mold")}
    ok = True
    for ws in wss:
        cwd = ROOT / ws.dir
        ws_tmp = copy_dir(tmp, ws)
        ws_tmp.mkdir(parents=True, exist_ok=True)
        for top in links(ws):
            if not (tmp / top).exists():
                (tmp / top).symlink_to(ROOT / top, target_is_directory=True)
        env = {**env, "TMPDIR": str(ws_tmp)}
        diff = subprocess.run(["git", "diff", "--no-color", "--no-ext-diff", "--relative", base], cwd=cwd,
                              capture_output=True, text=True, timeout=600)
        if diff.returncode:
            print(f"mutants: git diff {base} failed: {diff.stderr.strip()}", file=sys.stderr)
            return 1
        for group, spec in ws.mutant_groups.items():
            if groups and group not in groups:
                continue
            out = OUT / group
            shutil.rmtree(out, ignore_errors=True)
            out.mkdir(parents=True)
            (out / "diff").write_text(diff.stdout)
            # The group's test packages in the source tree with the mutants' unit tests and test threads: built, then
            # the timed run.
            packages = [a for c in spec["test_packages"] for a in ("--package", c)]
            with open(out / "timing.log", "w") as log:
                try:
                    code = subprocess.run(["cargo", "nextest", "run", "--no-run", *packages], cwd=cwd, env=env,
                                          stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT,
                                          timeout=TIMING_BUILD_TIMEOUT).returncode
                    start = time.monotonic()
                    code = code or subprocess.run(["cargo", "nextest", "run", *packages,
                                                   f"--test-threads={threads}"], cwd=cwd, env=env,
                                                  stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT,
                                                  timeout=TIMING_TEST_TIMEOUT).returncode
                    seconds = time.monotonic() - start
                except subprocess.TimeoutExpired as e:
                    code = f"a timeout after {e.timeout} s"
            if code:
                print(f"mutants: {group}: the test packages fail in the source tree ({code}); "
                      f"{(out / 'timing.log').relative_to(ROOT)}", file=sys.stderr)
                return 1
            timeout = test_timeout(seconds)
            print(f"{group}: test timeout {timeout} s, from the timed run of its test packages in {seconds:.1f} s",
                  flush=True)
            argv_tool = [str(program), "mutants", "--in-diff", str(out / "diff"), "--output", str(out), "--gitignore=true",
                         "--jobs", str(n_jobs),
                         "--build-timeout", str(BUILD_TIMEOUT), "--timeout", str(timeout),
                         *(a for c in spec["crates"] for a in ("--package", c)),
                         *(a for c in spec["test_packages"] for a in ("--test-package", c)),
                         "--test-tool", "nextest", f"--cargo-test-arg=--test-threads={threads}"]
            with open(out / "console.log", "w") as log:
                code = subprocess.run(argv_tool, cwd=cwd, env=copy_env(env),
                                      stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT).returncode
            outcomes_file = out / "mutants.out/outcomes.json"
            outcomes = json.loads(outcomes_file.read_text()) if outcomes_file.is_file() else {}
            group_ok, line = verdict(group, code, outcomes, (out / "mutants.out/missed.txt").relative_to(ROOT))
            ok &= group_ok
            print(line, flush=True)
    shutil.rmtree(tmp, ignore_errors=True)
    return 0 if ok else 1


if __name__ == "__main__":
    for sig in (signal.SIGINT, signal.SIGHUP):  # as SIGTERM: this process ends, its group gets the signal too
        signal.signal(sig, signal.SIG_DFL)
    sys.exit(main(sys.argv[2:]))
