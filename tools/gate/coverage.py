#!/usr/bin/env -S uv run --no-project --script
# /// script
# requires-python = ">=3.13"
# ///
"""`./x coverage [WORKSPACE]`: the unit tests of a Cargo workspace (its directory; the root one without it), run once by
`cargo llvm-cov nextest`, a process per test, so that no two tests share coverage counters. It fails on a failing test,
on a test binary that ran without its watchdog (its mark, SIM_WATCHDOG_MARKS), and on a file below 100 % regions of the
crates outside `coverage-exempt` but the `coverage-exempt-files` (workspace.py), whose uncovered regions it prints."""
import json, os, pathlib, shutil, signal, subprocess, sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.dont_write_bytecode = True  # no __pycache__ in the tree
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools/gate"))
import workspace  # noqa: E402
from tool import llvm_cov, mold, nextest, testfloat  # noqa: E402
from tool.install import ToolError  # noqa: E402

COMMAND_TIMEOUT = 3600  # seconds, of each command
MARKS = "SIM_WATCHDOG_MARKS"  # the directory where each test binary's watchdog leaves its mark (sim-test-support)


def environment(ws, tools):
    """The environment of the builds of WS: its target directory, and the TOOLS first on PATH, each installed first
    where needed."""
    path = [*(e for t in tools for e in t.env()), *filter(None, [os.environ.get("PATH")])]
    return {**os.environ, "CARGO_TARGET_DIR": str(workspace.target_dir(ROOT, ws.dir)), "PATH": os.pathsep.join(path)}


def packages(crates):
    return [a for c in crates for a in ("-p", c)]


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


def missing_marks(listing, marks):
    """The test executables of the build messages in the file LISTING without their mark in MARKS."""
    return unmarked(test_executables(listing.read_text()), {p.name for p in marks.iterdir()})


def coverage(ws):
    """Runs the unit tests of WS under coverage; its failures, a line each. The build is incremental wherever it runs,
    the CI runner's too: a non-incremental build at opt-level 1 copies small functions into the crates that call them,
    and llvm-cov scores a function by the first copy it reads across the test binaries, often one with no counts.
    Without debug information, which coverage doesn't read, it builds faster. The test processes merge their counts into
    a pool of 4 files per binary (`%4m`) as they end: a file per process left 13 000 files, 33 GB, which took llvm-cov 3
    minutes to merge."""
    target = workspace.target_dir(ROOT, ws.dir)
    marks, listing, out, full = (target / f"coverage-{n}" for n in ("marks", "build.json", "summary.json", "full.json"))
    new_marks(marks)
    out.unlink(missing_ok=True)
    env = {**environment(ws, [mold, testfloat, nextest, llvm_cov]), MARKS: str(marks), "CARGO_INCREMENTAL": "1",
           "CARGO_PROFILE_DEV_DEBUG": "0", "LLVM_PROFILE_FILE_NAME": "gate-%4m.profraw"}

    def llvm(*args, stdout=None):
        return subprocess.run(["cargo", "llvm-cov", *map(str, args)], cwd=ROOT / ws.dir, env=env, stdout=stdout,
                              stdin=subprocess.DEVNULL, timeout=COMMAND_TIMEOUT).returncode

    with open(listing, "w") as f:
        code = llvm("nextest", *packages(ws.host_crates), "--no-fail-fast", "--status-level", "fail",
                    "--final-status-level", "fail", "--cargo-message-format", "json", "--json", "--summary-only",
                    "--output-path", out, stdout=f)
    failures = [f"no watchdog: {e}" for e in missing_marks(listing, marks)]
    if code:
        return [f"cargo llvm-cov nextest: exit {code}", *failures]

    def export():
        llvm("report", "--json", "--output-path", full)
        return json.loads(full.read_text())
    ok, detail, lines = coverage_verdict(json.loads(out.read_text()), export, ROOT,
                                         lambda p: any(p.startswith(ws.members[c] + "/") for c in ws.tested_crates)
                                         and p not in ws.coverage_exempt_files)
    return failures + ([] if ok else [*lines, detail])


def main(argv):
    if len(argv) > 1:
        sys.exit("usage: ./x coverage [WORKSPACE]")
    try:
        found = workspace.discover(ROOT)
        ws_dir = workspace.rel(*argv)
        if ws_dir not in found:
            sys.exit(f"x coverage: {argv[0]}: no workspace, one of {', '.join(d or '.' for d in found)}")
        failures = coverage(workspace.load(ROOT, ws_dir))
    except (workspace.WorkspaceError, ToolError) as e:
        sys.exit(f"x coverage: {e}")
    print("\n".join(failures) or "coverage: every region covered", flush=True)
    return 1 if failures else 0


if __name__ == "__main__":
    for sig in (signal.SIGINT, signal.SIGHUP):  # as SIGTERM: this process ends, its group gets the signal too
        signal.signal(sig, signal.SIG_DFL)
    sys.exit(main(sys.argv[2:]))
