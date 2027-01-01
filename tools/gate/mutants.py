# /// script
# requires-python = ">=3.13"
# ///
"""`./x mutants --base REF [--survivors]`: cargo-gamma over the Rust changed since REF, the input of the diff review of
a milestone's last feature (specs/architecture/testing.md "Mutation testing"); with `--survivors`, a rerun of the
mutants the last full run listed.

For each workspace with a `gamma.toml` (workspace.py's `discover`), which names what cargo-gamma mutates (`packages`),
whose tests decide, its profile, mutators, and build timeout, one run of cargo-gamma (its tool module) in the
workspace's directory:
1. target/mutants/<ws>/ emptied (`<ws>` is `root` or the workspace's directory with `/` as `-`); with `--survivors`,
   only its rerun/ and survived-rerun.txt, so the full run's report and survived.txt stay for the diff review;
2. the workspace's `git diff --relative REF` cut to the files below the `src/` of the packages gamma.toml names
   (`cut`): cargo-gamma refuses a diff that names Rust source outside its selection, and the code outside `src/` is
   tests and examples. An empty cut prints `<ws>: no changed code` and runs nothing;
3. `cargo-gamma gamma run` (`tool_args`): a full run `--in-diff` the cut, its artifacts in target/mutants/<ws>/; with
   `--survivors`, `--mutant` with the ID of each mutant the full run's survived.txt lists (`rerun_ids`), its artifacts
   in target/mutants/<ws>/rerun/. Explicit IDs get fresh verdicts of every kind; cargo-gamma's own `--only-survivors`
   reruns only plain survivors, no timeout, out-of-memory, uncovered, pending, not-built, or flaky mutant
   (cargo-gamma-lib's elements/digest.rs). Its output goes to console.log in the artifact directory. With
   `--cache-dir` target/mutants/cache/<ws>/: cargo-gamma keeps its copy of the tracked tree, its build, its lock, and
   its campaign state there, so a rerun reuses the last build; deleting the directory starts cold. Not
   XDG_CACHE_HOME, the default layout's scratch directory, which cargo-gamma refuses inside the workspace. The copy
   holds only the workspace's tracked tree, so hardware/fw's copy has no rust-toolchain.toml and no
   .cargo/config.toml of its own: it builds with the root's toolchain, target directory, and linker only because the
   cache lies below ROOT/target, where rustup and cargo find the root's files by walking up. Its environment holds
   SWITCH, which the test processes inherit, so the watchdog of sim-test-support holds no limit in them: the
   instrumented build is slower than a test's limit allows, and cargo-gamma counts an aborted test process as a kill.
   The run has RUN_TIMEOUT;
4. `verdict`: an exit other than 0 is the workspace's failure, reported before any report is read; else one line of
   the counts of the report and target/mutants/<ws>/survived.txt (survived-rerun.txt of a rerun), one line per
   mutant of every count but killed, unviable, and suppressed.
Exit 1 when cargo-gamma fails or the run's list holds a mutant. Standard library only, with the tool modules."""
import contextlib, json, os, pathlib, posixpath, shutil, signal, subprocess, sys, tomllib

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools/gate"))
import tool.gamma, tool.mold, tool.testfloat  # noqa: E402
from tool.install import ToolError  # noqa: E402
import workspace  # noqa: E402

OUT = ROOT / "target/mutants"
CONFIG = "gamma.toml"  # cargo-gamma's configuration, which it reads from the directory it runs in
REPORT = "gamma-report.json"
LIST, RERUN, RERUN_LIST = "survived.txt", "rerun", "survived-rerun.txt"  # the full run's list, the rerun's artifacts
# The variable that lifts the watchdog's limits in the mutation run (crates/sim-test-support/src/watchdog.rs). `x`
# clears it for every command, so no other test run can have it. Not memcheck's switch: tests relax a comparison by it.
SWITCH = "SIM_WATCHDOG_MUTANTS"
RUN_TIMEOUT = 3 * 3600  # seconds of one workspace's run; the spike's milestone took 38 min
GIT_TIMEOUT = 600  # seconds of `git diff`
STOP_TIMEOUT = 60  # seconds cargo-gamma has to end on SIGTERM before SIGKILL
# The counts of a run, in the order of its line, and those whose mutants go to survived.txt.
COUNTS = ["killed", "survived", "timed out", "out of memory", "no coverage", "pending", "not built", "flaky",
          "unviable", "suppressed"]
NOT_LISTED = {"killed", "unviable", "suppressed"}
# The outcomes the report's statuses `Survived` and `Ignored` hold, told apart by the prefix of their statusReason
# (cargo-gamma-lib's elements/report.rs: TIMEOUT_PREFIX, OUT_OF_MEMORY_PREFIX, NOT_BUILT_PREFIX, FLAKY_PREFIX); the
# rest of `Ignored` is a suppression.
PREFIXES = {"Survived": [("timed out: ", "timed out"), ("out of memory: ", "out of memory")],
            "Ignored": [("not built: ", "not built"), ("flaky: ", "flaky")]}
STATUSES = {"Killed": "killed", "Survived": "survived", "NoCoverage": "no coverage", "Pending": "pending",
            "CompileError": "unviable", "Ignored": "suppressed"}
USAGE = "mutants: usage: ./x mutants --base REF [--survivors]"


class ReportError(Exception):
    """A gamma-report.json this tool can't read: one line naming the file."""


def cut(diff, src_dirs):
    """The part of the unified diff DIFF (`git diff` with the prefixes a/ and b/) of the files below one of SRC_DIRS
    (paths relative to the diff's directory), each file's text unchanged. A file's path is its new one, the old one
    for a deleted file."""
    kept, block = [], []
    for line in diff.splitlines(keepends=True):
        if line.startswith("diff --git ") and block:
            kept += block if below(block_path(block), src_dirs) else []
            block = []
        block.append(line)
    if block:
        kept += block if below(block_path(block), src_dirs) else []
    return "".join(kept)


def block_path(block):
    """The path of the file of one file's part of a diff: its `+++ b/` path, else its `--- a/` path, else the header's
    second path."""
    paths = {}
    for line in block:
        if line.startswith("@@"):
            break
        for marker in ("+++ b/", "--- a/"):
            if line.startswith(marker):
                paths[marker] = line[len(marker):].rstrip("\n").rstrip("\t")
    if paths:
        return paths.get("+++ b/", paths.get("--- a/"))
    return block[0].rstrip("\n").split(" b/", 1)[-1]


def below(path, dirs):
    """Whether the relative PATH lies below one of DIRS."""
    return any(path.startswith(d.rstrip("/") + "/") for d in dirs)


def counts_of(report, ws_dir):
    """({count: mutants} of COUNTS, [(path relative to the root, line, column, text, mutator, id)] of the mutants to
    list, in file order) of the gamma-report.json table REPORT of the workspace in WS_DIR."""
    counts, listed = dict.fromkeys(COUNTS, 0), []
    try:
        for path, entry in report["files"].items():
            for m in entry["mutants"]:
                status, reason = m["status"], m.get("statusReason")
                if status not in STATUSES:
                    raise ReportError(f"status {status} of a mutant in {path}, not one cargo-gamma 0.9 writes")
                kind = next((k for p, k in PREFIXES.get(status, []) if (reason or "").startswith(p)), STATUSES[status])
                counts[kind] += 1
                if kind not in NOT_LISTED:
                    start = m["location"]["start"]
                    listed.append((workspace.rel(ws_dir, path), start["line"], start["column"],
                                   reason or m.get("description"), m["mutatorName"], m["id"]))
    except (KeyError, TypeError, AttributeError) as e:
        raise ReportError(f"no key {e}" if isinstance(e, KeyError) else f"unexpected structure: {e}") from None
    return counts, sorted(listed, key=lambda s: s[:3])


def read_report(path, ws_dir):
    """counts_of the gamma-report.json at PATH; one that can't be read is a ReportError naming it."""
    try:
        return counts_of(json.loads(path.read_text()), ws_dir)
    except (OSError, ValueError, ReportError) as e:
        raise ReportError(f"{rel(path)}: {e}") from None


def verdict(name, ws_dir, code, artifacts, listing=None):
    """(ok, line) of the run of the workspace NAME in WS_DIR that exited with CODE and wrote its artifacts to
    ARTIFACTS; with CODE 0, writes its list LISTING (ARTIFACTS/survived.txt by default). A failed run's directory may
    hold an earlier run's report, which is not read. A report that can't be read is a ReportError."""
    listing = listing or artifacts / LIST
    if code != 0:
        return False, f"{name}: cargo-gamma failed with exit {code}; {rel(artifacts / 'console.log')}"
    counts, listed = read_report(artifacts / REPORT, ws_dir)
    listing.write_text("".join(
        f"{path}:{line}:{column}: {f'{text} ' if text else ''}[{mutator}]\n"
        for path, line, column, text, mutator, _ in listed))
    line = f"{name}: " + ", ".join(f"{n} {kind}" for kind, n in counts.items())
    if listed:
        return False, f"{line}; survivors: {rel(listing)}"
    return True, line


def rerun_ids(out, ws_dir):
    """The IDs of the mutants the full run's survived.txt in OUT lists, in its order, from the full run's report there;
    a missing report is a ReportError."""
    return [m[-1] for m in read_report(out / REPORT, ws_dir)[1]]


def tool_args(program, out, name, ids):
    """The argv of cargo-gamma, the program PROGRAM, for the workspace NAME with the artifact directory OUT: a full run on the cut in
    OUT/diff where IDS is None, else a rerun of exactly the mutants IDS, its artifacts in OUT/rerun."""
    if ids is None:
        select, artifacts = ["--in-diff", str(out / "diff")], out
    else:
        select, artifacts = [a for i in ids for a in ("--mutant", i)], out / RERUN
    return [str(program), "gamma", "run", *select, "--artifact-dir", str(artifacts), "--cache-dir",
            str(OUT / "cache" / name), "--color", "never", "--progress", "never"]


def rel(path):
    """PATH relative to the root where it lies below it."""
    path = pathlib.Path(path)
    return path.relative_to(ROOT) if path.is_relative_to(ROOT) else path


def ws_name(ws_dir):
    """The name of the workspace in WS_DIR: `root`, or its directory with `/` as `-`."""
    return ws_dir.replace("/", "-") if ws_dir else "root"


def src_dirs(ws, config_path):
    """The `src/` directories, relative to the workspace WS, of the packages its gamma.toml (CONFIG_PATH) names."""
    try:
        packages = workspace.strings(workspace.read_toml(ROOT, config_path), "packages", config_path)
    except tomllib.TOMLDecodeError as e:
        raise workspace.WorkspaceError(f"{config_path}: {e}") from None
    if missing := [p for p in packages if p not in ws.members]:
        raise workspace.WorkspaceError(f"{config_path}: packages names {missing[0]}, no member")
    if not packages:
        raise workspace.WorkspaceError(f"{config_path}: packages names no package")
    return [posixpath.join(posixpath.relpath(ws.members[p], ws.dir or "."), "src") for p in packages]


def parse_args(argv):
    """(REF, survivors) of `argv`; None where it isn't the usage."""
    base, survivors, it = None, False, iter(argv)
    for a in it:
        if a == "--survivors" and not survivors:
            survivors = True
        elif a == "--base" and base is None:
            base = next(it, None)
            if base is None or base.startswith("-"):
                return None
        else:
            return None
    return (base, survivors) if base is not None else None


def empty(out, survivors):
    """OUT emptied (created when missing) for a full run; for a rerun (SURVIVORS), only OUT/rerun/ and
    OUT/survived-rerun.txt, so the full run's report and list stay."""
    if survivors:
        (out / RERUN_LIST).unlink(missing_ok=True)
        out = out / RERUN
    out.mkdir(parents=True, exist_ok=True)
    for p in out.iterdir():
        shutil.rmtree(p) if p.is_dir() and not p.is_symlink() else p.unlink()


def run_tool(argv, cwd, env, log):
    """ARGV's exit code, run in CWD with ENV in a session of its own, its output into the file LOG. Past RUN_TIMEOUT
    (subprocess.TimeoutExpired), or when this process ends early, its process group gets SIGTERM, then SIGKILL after
    STOP_TIMEOUT."""
    with open(log, "w") as out:
        proc = subprocess.Popen(argv, cwd=cwd, env=env, stdin=subprocess.DEVNULL, stdout=out,
                                stderr=subprocess.STDOUT, start_new_session=True)
        try:
            return proc.wait(timeout=RUN_TIMEOUT)
        finally:
            if proc.poll() is None:
                with contextlib.suppress(ProcessLookupError):
                    os.killpg(proc.pid, signal.SIGTERM)
                try:
                    proc.wait(timeout=STOP_TIMEOUT)
                except subprocess.TimeoutExpired:
                    with contextlib.suppress(ProcessLookupError):
                        os.killpg(proc.pid, signal.SIGKILL)
                    proc.wait()


def main(argv):
    parsed = parse_args(argv)
    if parsed is None:
        print(USAGE, file=sys.stderr)
        return 1
    base, survivors = parsed
    try:
        program = tool.gamma.path()
        path = [*tool.gamma.env(), *tool.mold.env(), *tool.testfloat.env()]
    except ToolError as e:
        print(f"x mutants: {e}", file=sys.stderr)
        return 1
    try:
        wss = [(workspace.load(ROOT, d), workspace.rel(d, CONFIG))
               for d in workspace.discover(ROOT) if (ROOT / d / CONFIG).is_file()]
        dirs = {ws.dir: src_dirs(ws, config) for ws, config in wss}
    except workspace.WorkspaceError as e:
        print(f"mutants: {e}", file=sys.stderr)
        return 1
    env = {**os.environ, "PATH": os.pathsep.join([*path, os.environ.get("PATH", "")]), SWITCH: "1"}
    ok = True
    for ws, _ in wss:
        try:
            ok &= run_workspace(program, ws, dirs[ws.dir], base, survivors, env)
        except (OSError, ReportError) as e:
            print(f"mutants: {ws_name(ws.dir)}: {e}", file=sys.stderr)
            return 1
    return 0 if ok else 1


def run_workspace(program, ws, src, base, survivors, env):
    """Whether the run of cargo-gamma, the program PROGRAM, on the workspace WS, with the `src/` directories SRC of its packages, passed; prints its line.
    A failed write or `git diff` is an OSError, a full run's report a rerun can't read a ReportError."""
    name, cwd, out = ws_name(ws.dir), ROOT / ws.dir, OUT / ws_name(ws.dir)
    empty(out, survivors)
    try:
        diff = subprocess.run(["git", "diff", "--no-color", "--no-ext-diff", "--src-prefix=a/", "--dst-prefix=b/",
                               "--relative", base], cwd=cwd, capture_output=True, text=True, timeout=GIT_TIMEOUT)
    except subprocess.TimeoutExpired:
        raise OSError(f"git diff {base} ran past {GIT_TIMEOUT} s") from None
    if diff.returncode:
        raise OSError(f"git diff {base} failed: {diff.stderr.strip()}")
    if not (changed := cut(diff.stdout, src)):
        print(f"{name}: no changed code", flush=True)
        return True
    if survivors:
        if not (ids := rerun_ids(out, ws.dir)):
            print(f"{name}: no survivors to rerun", flush=True)
            return True
        artifacts, listing = out / RERUN, out / RERUN_LIST
    else:
        (out / "diff").write_text(changed)
        ids, artifacts, listing = None, out, out / LIST
    log = artifacts / "console.log"
    try:
        code = run_tool(tool_args(program, out, name, ids), cwd, env, log)
        ws_ok, line = verdict(name, ws.dir, code, artifacts, listing)
    except subprocess.TimeoutExpired:
        code, ws_ok, line = None, False, f"{name}: cargo-gamma ran past {RUN_TIMEOUT} s; {rel(log)}"
    except ReportError as e:
        code, ws_ok, line = None, False, f"{name}: {e}"
    if code == 0:
        print(line, flush=True)
    else:
        print(f"mutants: {line}", file=sys.stderr, flush=True)
    return ws_ok


if __name__ == "__main__":
    # cargo-gamma runs in a session of its own (run_tool), which x's stop of this stage's group doesn't reach: a
    # signal ends this process through run_tool's finally, which stops cargo-gamma's group within STOP_TIMEOUT, below
    # x's END_TIMEOUT.
    for sig in (signal.SIGINT, signal.SIGHUP, signal.SIGTERM):
        signal.signal(sig, lambda signum, _frame: sys.exit(128 + signum))
    sys.exit(main(sys.argv[2:]))  # argv[1] is the command, `mutants`
