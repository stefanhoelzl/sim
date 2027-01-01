#!/usr/bin/env -S uv run --no-project --script
# /// script
# requires-python = ">=3.13"
# ///
"""`./x check`: the fast check while working, of every Cargo workspace (workspace.discover): `cargo fmt --check`, clippy on
the host crates, and the unit tests of the host crates by plain `cargo test`, a binary's tests in one process, which shows
state they share, each binary with its watchdog's mark. A line per check with its time; its output goes to
target/check-logs/<check>.log. CI runs every other check (.github/workflows/gate.yml)."""
import os, pathlib, re, shutil, signal, subprocess, sys, time

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.dont_write_bytecode = True  # no __pycache__ in the tree
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools/gate"))
import workspace  # noqa: E402
from coverage import COMMAND_TIMEOUT, MARKS, environment, missing_marks, new_marks, packages  # noqa: E402
from tool import mold, testfloat  # noqa: E402
from tool.install import ToolError  # noqa: E402

LOGS = ROOT / "target/check-logs"
ERROR_LINE = re.compile(r"^(error(\[\w+\])?:|sim-test-support watchdog:|test \S+ \.\.\. FAILED|Diff in )")


def run(log, argv, env, cwd, stdout=None):
    """(exit code, its first error line) of ARGV, its output appended to the file LOG, its standard output to the file
    STDOUT instead where given; 124 after COMMAND_TIMEOUT."""
    with open(log, "a") as f, open(stdout or os.devnull, "w") as out:
        f.write(f"$ {' '.join(map(str, argv))}\n")
        f.flush()
        start = f.tell()
        try:
            code = subprocess.run(list(map(str, argv)), cwd=cwd, env=env, stdin=subprocess.DEVNULL,
                                  stdout=out if stdout else f, stderr=f if stdout else subprocess.STDOUT,
                                  timeout=COMMAND_TIMEOUT).returncode
        except subprocess.TimeoutExpired:
            f.write(f"timeout after {COMMAND_TIMEOUT} s\n")
            return 124, f"timeout after {COMMAND_TIMEOUT} s"
    if not code:
        return 0, ""
    with open(log, errors="replace") as f:
        f.seek(start)
        lines = f.read().splitlines()
    return code, next((line.strip() for line in lines if ERROR_LINE.match(line)), f"{argv[1]} exit {code}")


def checks(ws):
    """[(name, check)] of the workspace WS, check(log) -> (exit code or True for a failure, its first error line)."""
    env, cwd = environment(ws, [mold, testfloat]), ROOT / ws.dir
    host = packages(ws.host_crates)
    marks = workspace.target_dir(ROOT, ws.dir) / "watchdog-marks"
    # `--all-targets` leaves out the `test = false` targets of the test classes: each is named.
    classes = [a for name in ws.test_classes for a in workspace.class_args(ws, name)]

    def tests(log):
        new_marks(marks)
        listing = log.with_name(f"{log.stem}-build.json")
        argv = ["cargo", "test", *host, *workspace.UNIT_ARGS]
        code, detail = run(log, [*argv, "--no-run", "--message-format", "json-render-diagnostics"], env, cwd, listing)
        if code:
            return code, detail
        code, detail = run(log, [*argv, "--no-fail-fast"], {**env, MARKS: str(marks)}, cwd)
        missing = missing_marks(listing, marks)
        return code or bool(missing), detail or (f"no watchdog: {', '.join(missing)}" if missing else "")
    return [("fmt", lambda log: run(log, ["cargo", "fmt", "--all", "--check"], env, cwd)),
            ("clippy", lambda log: run(log, ["cargo", "clippy", *host, "--all-targets", *classes, "--", "-D", "warnings"],
                                       env, cwd)),
            ("tests", tests)]


def main(argv):
    if argv:
        sys.exit("usage: ./x check")
    shutil.rmtree(LOGS, ignore_errors=True)
    LOGS.mkdir(parents=True)
    failed = False
    try:
        for ws in [workspace.load(ROOT, d) for d in workspace.discover(ROOT)]:
            for name, check in checks(ws):
                log, start = LOGS / f"{f'{name} {ws.dir}'.strip().replace(' ', '-').replace('/', '-')}.log", time.monotonic()
                code, detail = check(log)
                failed |= bool(code)
                print(f"{f'{name} {ws.dir or '.'}':<24} {'FAIL' if code else 'pass'} {time.monotonic() - start:>5.0f} s  "
                      f"{detail}".rstrip(), flush=True)
    except (workspace.WorkspaceError, ToolError) as e:
        sys.exit(f"x check: {e}")
    print(f"check {'FAIL' if failed else 'pass'} (logs: {LOGS.relative_to(ROOT)})")
    return 1 if failed else 0


if __name__ == "__main__":
    for sig in (signal.SIGINT, signal.SIGHUP):  # as SIGTERM: this process ends, its group gets the signal too
        signal.signal(sig, signal.SIG_DFL)
    sys.exit(main(sys.argv[2:]))
