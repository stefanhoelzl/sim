#!/usr/bin/env -S uv run --no-project --script
# /// script
# requires-python = ">=3.13"
# ///
"""`./x gate` and `./x check`: a list of external commands, run natively, the pinned tools first on PATH (tool modules).

The gate, for every Cargo workspace (workspace.discover) with its `[workspace.metadata.gate]`:
`cargo fmt --check`; clippy on the host crates and on the target-only crates for the target; `cargo test` on the host
crates of the test class `compile`, each of its binaries under WALL_BOUND; where the gate data sets `bench`, the class
`bench` in the release profile on the benchmark ELFs (tools/bench/build.py, SIM_BENCH), under the same bound; where it
has `speed`, the speed check, the numbers of `./x bench` (speed.py); `cargo test --doc`; `cargo doc` with the private
items and RUSTDOCFLAGS `-D warnings`, on the host crates and on the target-only crates for the target; the unit
tests of the host crates once, by `cargo llvm-cov nextest` (a process per test, so that no two tests share coverage
counters), each test binary's watchdog checked by its mark (SIM_WATCHDOG_MARKS), the files of the crates outside
`coverage-exempt` at 100 % regions but the `coverage-exempt-files`; `cargo deny check licenses bans`; `cargo machete`. Then the tool tests (tool_tests.py); each capture board of
hardware/boards/, built by `./x board build <board>`;
and over the repository's Markdown (docs.py): the link check and Vale. A line per check with its time goes to target/gate-summary.txt, its
output to target/gate-logs/<check>.log, the speed check's table as Markdown to target/gate-speed.md; exit 1 when one
failed.

The check (`gate.py check`): fmt, clippy on the host crates, and the unit tests of the host crates by plain
`cargo test`, a binary's tests in one process, which shows state they share, with their marks; its logs in
target/check-logs/.

Both are scoped (specs/architecture/testing.md, "The scoped gate and CI"): a check group that the change against the
merge-base with main (change.py) can't reach (scope.py) is skipped; each skipped check is a line
`<name> skip 0 s  <reason>`. With --full, or without a ref main, every check runs."""
import json, os, pathlib, re, shutil, signal, subprocess, sys, time

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.dont_write_bytecode = True  # no __pycache__ in the tree
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools/gate"))
sys.path.insert(0, str(ROOT / "tools/bench"))
import build as bench_build, change, docs, scope, speed, workspace  # noqa: E402
from tool import deny, llvm_cov, machete, mold, nextest, testfloat  # noqa: E402
from tool.install import ToolError  # noqa: E402

TARGET = ROOT / "target"
SPEED_SUMMARY = TARGET / "gate-speed.md"  # the speed check's table, as Markdown, for the job summary
COMMAND_TIMEOUT = 3600  # seconds, of each command
DENY_WARNINGS = ["--", "-D", "warnings"]
DOC_ARGS = ["--no-deps", "--document-private-items"]  # every item's doc, its links included
ERROR_LINE = re.compile(r"^(error(\[\w+\])?:|sim-test-support watchdog:|test \S+ \.\.\. FAILED|\s*(FAIL|SIGABRT) "
                        r"|Diff in )")
# The wall bound of each binary of a test class, whose tests the watchdog doesn't limit: cargo runs each test binary
# through the host's runner.
WALL_BOUND = 180  # seconds
RUNNER = "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER"
MARKS = "SIM_WATCHDOG_MARKS"  # the directory where each test binary's watchdog leaves its mark (sim-test-support)
BOARDS = ROOT / "hardware/boards"  # the capture boards: each directory with a `src/target.py` (lib/src/main.py)


def run(log, argv, env=None, cwd=ROOT, stdout=None):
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


def commands(*argvs, env=None, cwd=ROOT):
    """A check of ARGVS: each runs to its end, whatever failed before; (ok, the first failure's error line)."""
    def check(log):
        failures = [detail for code, detail in (run(log, argv, env, cwd) for argv in argvs) if code]
        return not failures, failures[0] if failures else ""
    return check


# ---------------------------------------------------------------- coverage

def below_full(summary, root, counted):
    """{path relative to ROOT: (covered, count)} of the files of a `cargo llvm-cov --json --summary-only` report that
    COUNTED(path) selects and that are below 100 % regions."""
    prefix = str(root).rstrip("/") + "/"
    files = {f["filename"][len(prefix):]: f["summary"]["regions"] for f in summary["data"][0]["files"]
             if f["filename"].startswith(prefix)}
    return {p: (r["covered"], r["count"]) for p, r in files.items() if counted(p) and r["covered"] != r["count"]}


def uncovered(export, filename, limit=40):
    """The uncovered code regions of FILENAME (a path suffix) in an llvm-cov JSON export, `path:L:C-L:C` in source
    order, at most LIMIT and a count line for the rest. As llvm-cov's summary counts them: of the copies of one function
    (generic instances, one per test binary) only the copy with the most executed regions counts."""
    best = {}  # region geometry of a function -> (executed regions, its code regions)
    for data in export["data"]:
        for fn in data["functions"]:
            code = [(fn["filenames"][r[5]], *r[:5]) for r in fn["regions"] if r[7] == 0 and r[5] == r[6]]
            geometry = tuple(sorted(c[:5] for c in code))
            done = sum(1 for c in code if c[5] > 0)
            if geometry not in best or done > best[geometry][0]:
                best[geometry] = (done, code)
    missing = sorted({(name, ls, cs, le, ce) for _, code in best.values() for name, ls, cs, le, ce, count in code
                      if count == 0 and name.endswith(filename)})
    out = [f"{name}:{ls}:{cs}-{le}:{ce}" for name, ls, cs, le, ce in missing[:limit]]
    return out + [f"... {len(missing) - limit} more"] if len(missing) > limit else out


def coverage_verdict(summary, export, root, counted):
    """(ok, detail, lines) of a coverage SUMMARY: every file COUNTED selects at 100 % regions, and at least one such
    file; LINES name each file below and its uncovered regions from the full EXPORT (a callable that returns it, called
    only when a file is below), paths relative to ROOT."""
    prefix = str(root).rstrip("/") + "/"
    if not any(f["filename"].startswith(prefix) and counted(f["filename"][len(prefix):])
               for f in summary["data"][0]["files"]):
        return False, "the coverage report has no file of the crates it measures", []
    if not (below := below_full(summary, root, counted)):
        return True, "", []
    full = export()
    lines = []
    for path, (c, n) in sorted(below.items()):
        lines += [f"{path}: {c} of {n} regions", *(f"  {r.replace(prefix, '')}" for r in uncovered(full, path))]
    return False, f"{len(below)} files below 100 % regions: {min(below)}", lines


def coverage(ws, cargo, env, cwd, marks):
    """The check of the unit tests, run once: under nextest, a process per test, with the directory MARKS in
    SIM_WATCHDOG_MARKS, a test binary without its mark failing it; and under llvm-cov, the coverage of WS's tested
    crates. The build is incremental wherever it runs, the CI runner's too: a non-incremental build at opt-level 1
    copies small functions into the crates that call them, and llvm-cov scores a function by the first copy it reads
    across the test binaries, often one with no counts."""
    env = {**env, "CARGO_INCREMENTAL": "1"}

    def check(log):
        out, full = (log.with_name(f"{log.stem}{s}.json") for s in ("", "-full"))
        out.unlink(missing_ok=True)
        new_marks(marks)
        listing = log.with_name(f"{log.stem}-build.json")
        code, detail = run(log, cargo("llvm-cov nextest", *packages(ws.host_crates), "--no-fail-fast",
                                      "--cargo-message-format", "json", "--json", "--summary-only",
                                      "--output-path", out), {**env, MARKS: str(marks)}, cwd, stdout=listing)
        missing = missing_marks(log, listing, marks)
        if code or missing:
            return False, detail or f"{len(missing)} test binaries without the watchdog: {missing[0]}"

        def export():
            run(log, cargo("llvm-cov report", "--json", "--output-path", full), env, cwd)
            return json.loads(full.read_text())
        ok, detail, lines = coverage_verdict(json.loads(out.read_text()), export, ROOT,
                                             lambda p: any(p.startswith(ws.members[c] + "/") for c in ws.tested_crates)
                                             and p not in ws.coverage_exempt_files)
        if lines:
            print("\n".join(lines), flush=True)
            with open(log, "a") as f:
                f.write("\n".join(lines) + "\n")
        return ok, detail
    return check


# ---------------------------------------------------------------- the checks

def packages(crates):
    return [a for c in crates for a in ("-p", c)]


def bench_check(argv, env, cwd):
    """The check of the test class `bench`: the benchmark ELFs (tools/bench/build.py), then ARGV with their directory
    in SIM_BENCH."""
    def check(log):
        try:
            elfs = bench_build.elf_dir()
        except (bench_build.BuildError, OSError) as e:
            return False, f"bench build: {e}"
        return commands(argv, env={**env, "SIM_BENCH": str(elfs)}, cwd=cwd)(log)
    return check


def test_executables(messages):
    """The test executables in the text MESSAGES of `cargo test --no-run --message-format json`, one JSON message a
    line."""
    found = []
    for line in messages.splitlines():
        message = json.loads(line) if line.startswith("{") else {}
        if message.get("reason") == "compiler-artifact" and message.get("profile", {}).get("test") \
                and message.get("executable"):
            found.append(message["executable"])
    return found


def unmarked(executables, marks):
    """The EXECUTABLES whose file name isn't among the names MARKS: the test binaries that ran without the watchdog."""
    return [e for e in executables if pathlib.Path(e).name not in marks]


def new_marks(marks):
    """The directory MARKS, emptied."""
    shutil.rmtree(marks, ignore_errors=True)
    marks.mkdir(parents=True)


def missing_marks(log, listing, marks):
    """The test executables of the build messages in the file LISTING without their mark in MARKS, each named in LOG."""
    missing = unmarked(test_executables(listing.read_text()), {p.name for p in marks.iterdir()})
    with open(log, "a") as f:
        f.write("".join(f"no watchdog: {e}\n" for e in missing))
    return missing


def unit_check(argv, marks, env, cwd):
    """The check's run of the unit tests: ARGV (`cargo test` and its selection) builds them, listing each test
    executable, then runs them with the directory MARKS in SIM_WATCHDOG_MARKS; a test binary without its mark fails
    it."""
    def check(log):
        new_marks(marks)
        listing = log.with_name(f"{log.stem}-build.json")
        code, detail = run(log, [*argv, "--no-run", "--message-format", "json-render-diagnostics"], env, cwd,
                           stdout=listing)
        if code:
            return False, detail
        code, detail = run(log, [*argv, "--no-fail-fast"], {**env, MARKS: str(marks)}, cwd)
        missing = missing_marks(log, listing, marks)
        if missing and not detail:
            detail = f"{len(missing)} test binaries without the watchdog: {missing[0]}"
        return not code and not missing, detail
    return check


def workspace_checks(ws, kind):
    """[(name, check)] of the workspace WS, of the KIND "gate" or "check"."""
    manifest = ROOT / ws.dir / workspace.MANIFEST
    env = {**os.environ, "CARGO_TARGET_DIR": str(workspace.target_dir(ROOT, ws.dir))}
    cwd = ROOT / ws.dir

    def cargo(command, *args):
        return ["cargo", *command.split(), "--manifest-path", manifest, *args]

    host = ws.host_crates
    # `--all-targets` leaves out the `test = false` targets of the test classes: each is named.
    classes = [a for name in ws.test_classes for a in workspace.class_args(ws, name)]
    clippy = [cargo("clippy", *packages(host), "--all-targets", *classes, *DENY_WARNINGS)] if host else []
    gate = kind == "gate"
    if gate and ws.target_only:
        clippy.append(cargo("clippy", "--target", ws.target, *packages(ws.target_only), "--all-targets", *DENY_WARNINGS))
    bounded = {**env, RUNNER: f"timeout --kill-after=10 {WALL_BOUND}"}

    def test_class(name, *profile):
        return cargo("test", *packages(host), *profile, "--no-fail-fast", *workspace.class_args(ws, name))
    marks = workspace.target_dir(ROOT, ws.dir) / "watchdog-marks"
    checks = [("fmt", commands(cargo("fmt", "--all", "--check"), env=env, cwd=cwd)),
              ("clippy", commands(*clippy, env=env, cwd=cwd))]
    if not gate:
        checks.append(("tests", unit_check(cargo("test", *packages(host), *workspace.UNIT_ARGS), marks, env, cwd)))
    if gate:
        checks += [(name, commands(test_class(name), env=bounded, cwd=cwd))
                   for name in ws.test_classes if name != workspace.BENCH_CLASS]
    if gate and ws.bench:
        checks.append(("bench", bench_check(test_class(workspace.BENCH_CLASS, "--release"), bounded, cwd)))
    if gate and ws.speed:
        checks.append(("speed", speed.check(ws, env, SPEED_SUMMARY)))
    if gate:
        rustdoc = [cargo("doc", *packages(host), *DOC_ARGS)] if host else []
        if ws.target_only:
            rustdoc.append(cargo("doc", "--target", ws.target, *packages(ws.target_only), *DOC_ARGS))
        checks += [("doctests", commands(cargo("test", *packages(ws.tested_crates), "--doc"), env=env, cwd=cwd)),
                   ("rustdoc", commands(*rustdoc, env={**env, "RUSTDOCFLAGS": "-D warnings"}, cwd=cwd)),
                   ("coverage", coverage(ws, cargo, env, cwd, marks)),
                   ("deny", commands(cargo("deny", "check", "licenses", "bans"), env=env, cwd=cwd)),
                   ("machete", commands(["cargo", "machete", "--skip-target-dir",
                                         *(ROOT / d for d in sorted(ws.members.values()))], env=env, cwd=cwd))]
    return [(f"{name} {ws.dir or '.'}", check) for name, check in checks]


def board_checks():
    """[(name, check)] of the capture boards: `./x board build <board>`, every step of the board, for each directory
    of hardware/boards/ with a `src/target.py`."""
    names = sorted(d.name for d in BOARDS.iterdir() if (d / "src/target.py").is_file()) if BOARDS.is_dir() else []
    return [(f"board {name}", commands([ROOT / "x", "board", "build", name])) for name in names]


def docs_check(check):
    def run_docs(log):
        ok, detail, text = check(ROOT)
        log.write_text(text + "\n")
        return ok, detail
    return run_docs


def select(groups, scoped, paths):
    """([(name, check)] to run, [(name, reason)] skipped) of GROUPS, [(group, [(name, check)])], on the change PATHS
    (None: no change): each check of a group that the Scope SCOPED doesn't run is skipped."""
    checks, skipped = [], []
    for group, entries in groups:
        if scoped.runs(group, paths):
            checks += entries
        else:
            skipped += [(name, "no change reaches it") for name, _ in entries]
    return checks, skipped


def load():
    """(the workspaces, their Scope) of the working tree."""
    try:
        wss = [workspace.load(ROOT, d) for d in workspace.discover(ROOT)]
        return wss, scope.load(ROOT, wss)
    except (workspace.WorkspaceError, scope.ScopeError) as e:
        sys.exit(f"gate: {e}")


def all_checks(kind, paths, wss, scoped):
    """([(name, check)] to run, [(name, reason)] skipped) of the KIND "gate" or "check" of the workspaces WSS on the
    change PATHS (None: no change, every check), by select with the Scope SCOPED. Each check's environment is the
    PATH at this call."""
    groups = [(scope.workspace_group(ws.dir), workspace_checks(ws, kind)) for ws in wss]
    if kind == "gate":
        groups += [(scope.TOOL_TESTS, [("tool tests", commands([sys.executable, "tools/gate/tool_tests.py",
                                                                 "test-tools"]))]),
                   (scope.BOARD, board_checks()),
                   (scope.DOCS, [("links", docs_check(docs.links_check)), ("vale", docs_check(docs.vale_check))])]
    return select(groups, scoped, paths)


def tree_state():
    """(HEAD, `git status --porcelain` of the tracked and untracked files): the docs checks read untracked files too."""
    def git(*args):
        return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True, check=True, timeout=60).stdout
    return git("rev-parse", "HEAD").strip(), git("status", "--porcelain", "--untracked-files=normal")


def tool_path(kind, tested):
    """The PATH of the checks of the KIND "gate" or "check": mold's, and where TESTED (a workspace's checks run)
    TestFloat's, whose generator the unit tests start, and in the gate cargo's nextest, llvm-cov, deny, and machete,
    each installed first where needed, before this one's."""
    cargo_tools = [nextest, llvm_cov, deny, machete] if kind == "gate" else []
    tools = [mold, *([testfloat, *cargo_tools] if tested else [])]
    return os.pathsep.join([*(e for t in tools for e in t.env()), *filter(None, [os.environ.get("PATH")])])


def line(name, verdict, seconds, detail):
    return f"{name:<24} {verdict} {seconds:>5.0f} s  {detail}".rstrip()


def main(argv):
    if argv[:1] not in (["gate"], ["check"]) or argv[1:] not in ([], ["--full"]):
        sys.exit("gate: usage: gate.py gate|check [--full]")
    kind, full = argv[0], argv[1:] == ["--full"]
    try:
        base, base_text = change.base(ROOT, full)
        paths = None if base is None else change.paths(ROOT, base)
    except change.ChangeError as e:
        sys.exit(f"x {kind}: {e}")
    logs = TARGET / ("gate-logs" if kind == "gate" else "check-logs")
    summary = TARGET / "gate-summary.txt"
    shutil.rmtree(logs, ignore_errors=True)
    logs.mkdir(parents=True)
    if kind == "gate":
        summary.unlink(missing_ok=True)
        SPEED_SUMMARY.unlink(missing_ok=True)
    state = tree_state()
    wss, scoped = load()
    try:  # before the checks, which take the PATH into their environment
        os.environ["PATH"] = tool_path(kind, any(scoped.runs(scope.workspace_group(ws.dir), paths) for ws in wss))
    except ToolError as e:
        sys.exit(f"x {kind}: {e}")
    checks, skipped = all_checks(kind, paths, wss, scoped)
    lines = [f"commit {state[0]}", f"tree {'dirty' if state[1] else 'clean'}", f"base {base_text}",
             *(line(name, "skip", 0, reason) for name, reason in skipped)]
    failed, begin = False, time.monotonic()
    print("\n".join(lines), flush=True)
    for name, check in checks:
        log, start = logs / f"{name.replace(' ', '-').replace('/', '-').rstrip('.-')}.log", time.monotonic()
        log.write_text("")
        try:
            ok, detail = check(log)
        except Exception as e:  # noqa: BLE001  (a check that can't finish fails; the others still run)
            ok, detail = False, f"{type(e).__name__}: {e}"
        failed |= not ok
        lines.append(line(name, "pass" if ok else "FAIL", time.monotonic() - start, detail))
        print(lines[-1], flush=True)
    if (now := tree_state()) != state:
        lines.append(f"changed during the run: commit {now[0]}, tree {'dirty' if now[1] else 'clean'}")
        print(lines[-1], flush=True)
    lines.append(f"{kind} {'FAIL' if failed else 'pass'} {time.monotonic() - begin:.0f} s, {len(skipped)} skipped "
                 f"(logs: {logs.relative_to(ROOT)})")
    print(lines[-1], flush=True)
    if kind == "gate":
        summary.write_text("\n".join(lines) + "\n")
    return 1 if failed else 0


if __name__ == "__main__":
    for sig in (signal.SIGINT, signal.SIGHUP):  # as SIGTERM: this process ends, its group gets the signal too
        signal.signal(sig, signal.SIG_DFL)
    sys.exit(main(sys.argv[1:]))
