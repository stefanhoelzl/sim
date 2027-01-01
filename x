#!/usr/bin/env -S uv run --no-project --script
# /// script
# requires-python = ">=3.13"
# ///
"""Project task runner.

  ./x env [--tag | --build] [CMD...]   run CMD in the pinned dev container (builds the image once per definition)
  ./x hw [CMD...]                      run CMD natively with the board tools on PATH, under the lock fw-probe
  ./x cargo ARGS...                    native cargo
  ./x check                            fmt, clippy, and the unit tests of every Cargo workspace; seconds; every other
                                       check runs in CI (.github/workflows/gate.yml)
  ./x coverage [WORKSPACE]             the unit tests of a workspace (hardware/fw; the root one without it), a
                                       process per test, at 100 % regions; prints the uncovered ones
  ./x speed                            bench/numbers.toml against the tree's numbers and main's
  ./x docs                             the link check and Vale, on all Markdown
  ./x bench [REF] [--write]            sim's deterministic numbers (tools/bench/bench.py): under callgrind, per
                                       benchmark, the window's host instructions of generated code and Rust, beside
                                       REF's bench/numbers.toml (the tree's without REF), and an approximate realtime
                                       factor (~) scaled from the last measured one; --write writes the file, which
                                       the gate checks; any load
  ./x bench-reference [ARGS]           sim, QEMU, QEMU with -icount, Renode, and Unicorn in wall time, on a quiet
                                       machine on mains power, holding the platform profile performance for the
                                       whole command through power-profiles-daemon (else checked): runs the entries of
                                       bench/reference/reference.json that are missing or stale, each tried until one
                                       run passes the gates (siblings, other threads, mains, profile; written at
                                       once), and shows the ratios
                                       (tools/bench/reference.py; commit it); --timeout MIN (default 60) alone ends
                                       the attempts after gates (another failure ends its combination at once) and
                                       names the rest; --force: every one; --simulator S,..., --benchmark B,...: only
                                       these; --check: a second run each; --against FILE|REF: sim's times beside
                                       another file's, running nothing; --sim-runner FILE --out FILE: sim alone with
                                       another tree's runner of the bench machine (a tree at connections feature 6c
                                       or later) on every benchmark, into that file; pinned to the highest-ranked
                                       cores, as many as the simulator keeps busy; natively
  ./x test-tools [PATH...]             the tool tests: every tools/ directory with tests, or the given files and dirs
  ./x mutants --base REF [--survivors] cargo-gamma per Cargo workspace on the Rust changed since REF; exit 1 on a
                                       surviving mutant; target/mutants/; --survivors: reruns the full run's listed
                                       mutants into survived-rerun.txt
  ./x memcheck [-p PKG]... [FILTER...] cargo nextest run of PKG's unit tests matching FILTER under valgrind's memcheck
                                       (--smc-check=all, a process per test); without -p sim-engine and every package
                                       that depends on it, since generated code runs only through sim-engine's entry;
                                       the watchdog's limits lifted, 300 s per test; test threads CARGO_BUILD_JOBS,
                                       else every core (tools/memcheck/)
  ./x corpus [SUITE...] [--jobs N]     build the pinned firmware corpus into /cache/corpus (skips cached keys)
  ./x vectors ARGS                     the ISA vectors on tests/vectors: inputs, expect, and list natively; record
                                       [--class C] [--all] [--verify] steps the inputs without a result line of their
                                       hash on the board under ./x hw, every input again with --all, each run twice
                                       with --verify; gen [--class C]: inputs, the board's self-test, record, expect
  ./x vectors programs CMD             the same for the board's programs in tests/vectors/programs, --group for --class:
                                       inputs writes the generated ones and checks every file; record assembles all, then
                                       the debugger alone runs those without a current result on the board
  ./x fuzz SECONDS                     random cases of the translator's cut properties for SECONDS, natively, in the
                                       fuzz profile; a failure prints the line of its fixed case, exit 1
  ./x perf stat|record|annotate ARGS   the host's perf (user-space events)
  ./x board build [--force] [BOARD]    a board of hardware/boards/, the only one if none is named; --force solves
                                       the pin assignment again and doesn't use the one in its build/pins.json:
                                       hardware/boards/lib/src/main.py in the boards' own uv environment
                                       (its project's .venv), TMPDIR target/boards/tmp
                                       (hardware/boards/AGENTS.md); the gate runs it for each board

Each command but board is a stage module under tools/ (COMMANDS), which installs the pinned tools it uses into the
tool cache, sim-dev in the user's cache directory (tools/tool/cache.py), on first use. The image tag is a content hash
of the environment definition (env/Containerfile, the pins of env/versions.toml that it uses,
env/python-requirements.lock, env/fetch.py, tools/tool/fetch.py). Any checkout computes its own tag and gets the matching
image; it is built only if missing.
"""
import contextlib, os, pathlib, signal, subprocess, sys, time

ROOT = pathlib.Path(__file__).resolve().parent
COMMANDS = {
    "env": "tools/env/env.py", "hw": "tools/hw/stage.py", "perf": "tools/perf/perf.py", "corpus": "tools/env/env.py",
    "cargo": "tools/cargo/cargo.py", "fuzz": "tools/cargo/cargo.py",
    "check": "tools/gate/check.py", "coverage": "tools/gate/coverage.py",
    "speed": "tools/gate/speed.py", "docs": "tools/gate/docs.py",
    "test-tools": "tools/gate/tool_tests.py", "mutants": "tools/gate/mutants.py",
    "bench": "tools/bench/bench.py", "bench-reference": "tools/bench/reference.py",
    "vectors": "tools/vectors/vectors.py", "memcheck": "tools/memcheck/memcheck.py",
    "board": "hardware/boards/lib/src/main.py",
}
# The one command with a project of its own: the boards' entry point runs in the boards' uv environment, not as
# a uv script; its environment uv's default .venv in its project directory (the human's decision of 2026-12-18)
# and its temporary directory under target/.
BOARD = ROOT / "hardware/boards"
BOARD_TARGET = ROOT / "target/boards"
# The switches that lift the watchdog's limits, memcheck.SWITCH (tools/memcheck/memcheck.py) and mutants.SWITCH
# (tools/gate/mutants.py); x clears both for every command, and the two stages set their own for their children.
WATCHDOG_SWITCHES = ("SIM_WATCHDOG_MEMCHECK", "SIM_WATCHDOG_MUTANTS")
SIGNALS = (signal.SIGINT, signal.SIGTERM, signal.SIGHUP)
END_TIMEOUT = 90  # seconds the stage's group has after SIGTERM before SIGKILL
POLL = 0.05  # seconds between two looks at the stage's group


def stop(proc):
    """Sends SIGTERM to the stage's group, waits until the group has no process left or END_TIMEOUT passed, then
    SIGKILLs what is left."""
    with contextlib.suppress(ProcessLookupError):
        os.killpg(proc.pid, signal.SIGTERM)
    deadline = time.monotonic() + END_TIMEOUT
    while time.monotonic() < deadline:
        proc.poll()  # reaps the stage's uv, whose zombie would hold the group
        try:
            os.killpg(proc.pid, 0)
        except ProcessLookupError:
            return
        time.sleep(POLL)
    with contextlib.suppress(ProcessLookupError):
        os.killpg(proc.pid, signal.SIGKILL)
    proc.wait()


def main():
    # Only memcheck.py and mutants.py lift the watchdog's limits, each in its own runs' environment: no other command's
    # tests, the gate's and the check's included, can run without them.
    for switch in WATCHDOG_SWITCHES:
        os.environ.pop(switch, None)
    args = sys.argv[1:]
    if not args or args[0] in ("-h", "--help"):
        print(__doc__)
        return 0
    if args[0] not in COMMANDS:
        sys.exit(f"unknown command {args[0]!r}; see ./x --help")
    argv = ["uv", "run", "--no-project", "--script", str(ROOT / COMMANDS[args[0]]), *args]
    env = {**os.environ, "PYTHONDONTWRITEBYTECODE": "1"}  # no __pycache__ of a stage's imports in tools/
    if args[0] == "board":
        argv = ["uv", "run", "--project", str(BOARD), "--locked", "--quiet", "python", "-E", "-s", "-B",
                str(ROOT / COMMANDS["board"]), *args[1:]]  # fmt: skip
        (BOARD_TARGET / "tmp").mkdir(parents=True, exist_ok=True)
        env |= {"TMPDIR": str(BOARD_TARGET / "tmp")}
    def on_signal(signum, _frame):
        sys.exit(128 + signum)  # the finally below stops the stage's group

    pending = []  # a signal before the try below holds the stage: noted, then handed to on_signal there
    try:
        if sys.stdin.isatty():  # the terminal's job control reaches the stage and all it starts
            os.execvpe(argv[0], argv, env)
        for sig in SIGNALS:
            signal.signal(sig, lambda signum, _frame: pending.append(signum))
        proc = subprocess.Popen(argv, env=env, process_group=0)
    except OSError as e:
        sys.exit(f"x {args[0]}: {argv[0]}: {e.strerror or e}")
    try:
        for sig in SIGNALS:
            signal.signal(sig, on_signal)
        if pending:
            on_signal(pending[0], None)
        code = proc.wait()
        return 128 - code if code < 0 else code
    finally:
        if proc.poll() is None:  # leaving on a signal
            for sig in SIGNALS:
                signal.signal(sig, signal.SIG_IGN)
            stop(proc)


if __name__ == "__main__":
    sys.exit(main())
