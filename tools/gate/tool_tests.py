# /// script
# requires-python = ">=3.13"
# ///
"""`./x test-tools [PATH...]`: the tool tests, one unittest discovery per test location, each under uv in a session of
its own, so that a timeout kills its whole process group (uv and the Python it starts). Without PATHS every directory
under tools/ holding a `test_*.py` outside any testdata/ directory; with PATHS each file as its directory and its
name, each directory with `test_*.py`. Exit 1 when one failed or timed out. On SIGTERM, SIGINT, or SIGHUP it kills the
session of the running discovery and exits with 128 + the signal. The gate runs it too."""
import contextlib, os, pathlib, signal, subprocess, sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
TIMEOUT = 300  # seconds, of the tool tests of one directory
PYTHON = ">=3.13"  # as the stages' requires-python: PurePosixPath.full_match (scope.py)


def argvs(root, paths):
    """One unittest discovery per test location (the module's docstring); a path that doesn't exist is a one-line
    error, exit 1."""
    if paths:
        resolved = [pathlib.Path(p).resolve() for p in paths]
        if missing := [p for p, r in zip(paths, resolved) if not r.exists()]:
            sys.exit(f"test-tools: no such path: {missing[0]}")
        locations = [(p.parent, p.name) if p.is_file() else (p, "test_*.py") for p in resolved]
    else:
        tools = pathlib.Path(root) / "tools"
        locations = [(d, "test_*.py") for d in sorted({p.parent for p in tools.rglob("test_*.py")
                                                         if "testdata" not in p.relative_to(tools).parts})]
    return [["uv", "run", "--no-project", "--python", PYTHON, "python", "-B", "-m", "unittest", "discover", "-s", str(d), "-p", pattern]
            for d, pattern in locations]


def run(argvs, cwd):
    """The test directories (the `-s` of each argv) whose run failed or timed out. Every argv runs in `cwd` to its end
    or to TIMEOUT, in a session of its own; a timeout or a signal kills that session's process group."""
    failed = []
    for argv in argvs:
        where = argv[argv.index("-s") + 1]
        proc = subprocess.Popen(argv, cwd=cwd, stdin=subprocess.DEVNULL, start_new_session=True)
        try:
            if proc.wait(timeout=TIMEOUT) != 0:
                failed.append(where)
        except subprocess.TimeoutExpired:
            print(f"test-tools: {where}: timeout after {TIMEOUT} s", file=sys.stderr, flush=True)
            failed.append(where)
        finally:
            if proc.poll() is None:  # a timeout, or leaving on a signal
                with contextlib.suppress(ProcessLookupError):
                    os.killpg(proc.pid, signal.SIGKILL)
                proc.wait()
    return failed


def on_signal(signum, _frame):
    """A signal raises in the main thread, so the run's `finally` kills the session first; later ones are ignored."""
    for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
        signal.signal(sig, signal.SIG_IGN)
    sys.exit(128 + signum)


if __name__ == "__main__":
    for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
        signal.signal(sig, on_signal)
    sys.exit(1 if run(argvs(ROOT, sys.argv[2:]), ROOT) else 0)
