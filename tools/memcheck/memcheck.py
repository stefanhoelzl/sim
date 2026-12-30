# /// script
# requires-python = ">=3.13"
# ///
"""`./x memcheck [-p PACKAGE]... [FILTER...]`: the unit tests under valgrind's memcheck, by cargo-nextest.

`cargo nextest run` in the profile `memcheck` of nextest.toml (a timeout of 300 s per test), a process per test, as many
test threads as cargo has build jobs (CARGO_BUILD_JOBS where it is set, else every core), with valgrind and
VALGRIND_OPTS as the target's runner, mold, nextest, and TestFloat from their tool modules first on PATH. The runner also sets
SWITCH, so the watchdog of sim-test-support holds no limit in the test processes only. Without `-p` the packages
are `sim-engine` and every package of the root workspace that depends on it (`dependents`): memcheck's job is the
generated code, which runs only through sim-engine's entry. The other arguments, the FILTERs among them, go to
nextest, which leaves out the ignored tests and reports the counts; its exit code is the command's. Standard library
only, with the tool modules."""
import json, os, pathlib, resource, signal, subprocess, sys

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / "tools"))
from tool import mold, nextest, testfloat  # noqa: E402
from tool.install import ToolError  # noqa: E402
# The variable that lifts the watchdog's limits (crates/sim-test-support/src/watchdog.rs). Only the runner sets it;
# `x` clears it for every command, so no other test run can have it.
SWITCH = "SIM_WATCHDOG_MEMCHECK"
ENGINE = "sim-engine"
RUNNER = "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER"
# memcheck with --smc-check=all, as the design notes ask: the engine's code lies in a file-backed map, whose changed
# code valgrind's default check (all-non-file) ignores (sim-engine's native.rs). 99 marks an error, apart from a test's own
# failure (101). Leaks aren't checked: they are no memory-safety error. -q: valgrind's own output is its errors only.
VALGRIND_OPTS = ["-q", "--tool=memcheck", "--smc-check=all", "--error-exitcode=99", "--leak-check=no"]
METADATA_TIMEOUT = 120  # seconds


def dependents(metadata, root=ENGINE):
    """ROOT and the workspace packages of `cargo metadata --no-deps`'s METADATA that depend on it, directly or through
    another, by a normal or a dev-dependency; sorted. Computed here, not by nextest's `rdeps()` filterset, because
    `-p` limits what cargo builds and what nextest lists through the valgrind runner to these packages, where a filter
    only selects among the tests of every package after they are built and listed."""
    deps = {p["name"]: {d["name"] for d in p["dependencies"] if d.get("kind") != "build"}
            for p in metadata["packages"]}
    found, grew = {root}, True
    while grew:
        more = {name for name, uses in deps.items() if uses & found} - found
        found, grew = found | more, bool(more)
    return sorted(found & set(deps))


def command(argv, packages, jobs):
    """The nextest command of ARGV, PACKAGES `-p` each where ARGV names none, JOBS test threads."""
    named = any(a in ("-p", "--package") or a.startswith(("-p", "--package=")) for a in argv)
    selection = [] if named else [a for p in packages for a in ("-p", p)]
    return ["cargo", "nextest", "run", "--tool-config-file", f"memcheck:{HERE / 'nextest.toml'}", "--profile",
            "memcheck", "--test-threads", str(jobs), *selection, *argv]


def runner():
    """The target's runner: valgrind with VALGRIND_OPTS, SWITCH set for the test process."""
    return " ".join(["env", f"{SWITCH}=1", "valgrind", *VALGRIND_OPTS])


def main(argv):
    try:
        out = subprocess.run(["cargo", "metadata", "--format-version", "1", "--no-deps"], cwd=ROOT,
                             stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=METADATA_TIMEOUT,
                             check=True).stdout
        packages = dependents(json.loads(out))
    except (OSError, subprocess.SubprocessError, ValueError, KeyError) as e:
        print(f"memcheck: cargo metadata: {e}", file=sys.stderr)
        return 1
    env = {k: v for k, v in os.environ.items() if k != SWITCH} | {RUNNER: runner()}
    try:
        jobs = int(os.environ.get("CARGO_BUILD_JOBS") or os.cpu_count() or 1)
    except ValueError:
        print(f"memcheck: CARGO_BUILD_JOBS is no integer: {os.environ['CARGO_BUILD_JOBS']!r}", file=sys.stderr)
        return 1
    # No core files: valgrind writes a vgcore into the test's package directory, outside target/, where the core limit
    # allows one.
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    try:
        return subprocess.run(command(argv, packages, jobs), cwd=ROOT, env=env, stdin=subprocess.DEVNULL).returncode
    except OSError as e:
        print(f"memcheck: cargo: {e.strerror or e}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    for sig in (signal.SIGINT, signal.SIGHUP):  # as SIGTERM: this process ends, its group gets the signal too
        signal.signal(sig, signal.SIG_DFL)
    try:
        os.environ["PATH"] = os.pathsep.join([*mold.env(), *nextest.env(), *testfloat.env(),
                                              *filter(None, [os.environ.get("PATH")])])
    except ToolError as e:
        sys.exit(f"x memcheck: {e}")
    sys.exit(main(sys.argv[2:]))
