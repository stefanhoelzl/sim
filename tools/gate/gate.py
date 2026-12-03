#!/usr/bin/env -S uv run --no-project --script
"""`./x gate` and `./x check`: a list of external commands, run natively in the scope of `./x cargo`.

The gate, for every Cargo workspace (workspace.discover; legacy/ left out) with its `[workspace.metadata.gate]`:
`cargo fmt --check`; clippy on the host crates and on the target-only crates for the target; nextest on the host
crates, the unit tests and the test classes `props` (in the props cargo profile, unless the gate data sets `props` to
false) and `compile`; where the gate data sets `bench`, the class `bench` in the release profile on the benchmark ELFs
(tools/bench/build.py, SIM_BENCH); where it has `speed`, the speed check, the numbers of `./x bench` (speed.py);
`cargo test --doc`; llvm-cov over the unit tests of the crates outside `coverage-exempt`, each of their files at
100 % regions;
`cargo deny check licenses bans`; `cargo machete`. Then over the repository's Markdown (docs.py): the link check and
Vale. Every check runs; a line per check with its time goes to target/gate-summary.txt, its output to
target/gate-logs/<check>.log; exit 1 when one failed.

The check (`gate.py check`): fmt, clippy on the host crates, and the unit tests of the host crates; its logs in
target/check-logs/."""
import json, os, pathlib, re, shutil, subprocess, sys, time

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.dont_write_bytecode = True  # no __pycache__ in the tree
sys.path.insert(0, str(ROOT / "tools/gate"))
sys.path.insert(0, str(ROOT / "tools/bench"))
import build as bench_build, docs, speed, workspace  # noqa: E402

TARGET = ROOT / "target"
COMMAND_TIMEOUT = 3600  # seconds, of each command
DENY_WARNINGS = ["--", "-D", "warnings"]
ERROR_LINE = re.compile(r"^(error(\[\w+\])?:|\s*FAIL |Diff in |\s*TIMEOUT )")
# The cargo profile of each test class built in one of its own: props optimized with its checks, the benchmarks in the
# release profile.
CARGO_PROFILES = {"props": "props", "bench": "release"}


def run(log, argv, env=None, cwd=ROOT):
    """(exit code, its first error line) of ARGV, its output appended to the file LOG; 124 after COMMAND_TIMEOUT."""
    with open(log, "a") as f:
        f.write(f"$ {' '.join(map(str, argv))}\n")
        f.flush()
        start = f.tell()
        try:
            code = subprocess.run(list(map(str, argv)), cwd=cwd, env=env, stdin=subprocess.DEVNULL, stdout=f,
                                  stderr=subprocess.STDOUT, timeout=COMMAND_TIMEOUT).returncode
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


def coverage(ws, cargo, env, cwd):
    """The check of the coverage of WS's tested crates."""
    def check(log):
        out, full = (log.with_name(f"{log.stem}{s}.json") for s in ("", "-full"))
        out.unlink(missing_ok=True)
        code, detail = run(log, cargo("llvm-cov nextest", *packages(ws.tested_crates), "--no-fail-fast",
                                      "-E", workspace.unit_filter(ROOT, ws), "--json", "--summary-only",
                                      "--output-path", out), env, cwd)
        if code:
            return False, detail

        def export():
            run(log, cargo("llvm-cov report", "--json", "--output-path", full), env, cwd)
            return json.loads(full.read_text())
        ok, detail, lines = coverage_verdict(json.loads(out.read_text()), export, ROOT,
                                             lambda p: any(p.startswith(ws.members[c] + "/") for c in ws.tested_crates))
        if lines:
            print("\n".join(lines), flush=True)
            with open(log, "a") as f:
                f.write("\n".join(lines) + "\n")
        return ok, detail
    return check


# ---------------------------------------------------------------- the checks

def packages(crates):
    return [a for c in crates for a in ("-p", c)]


def bench_check(nextest, env, cwd):
    """The check of the test class `bench`: the benchmark ELFs (tools/bench/build.py), then NEXTEST with their
    directory in SIM_BENCH."""
    def check(log):
        try:
            elfs = bench_build.elf_dir()
        except (bench_build.BuildError, OSError) as e:
            return False, f"bench build: {e}"
        return commands(nextest, env={**env, "SIM_BENCH": str(elfs)}, cwd=cwd)(log)
    return check


def workspace_checks(ws, full):
    """[(name, check)] of the workspace WS: the gate's when FULL, else the check's."""
    manifest = ROOT / ws.dir / workspace.MANIFEST
    env = {**os.environ, "CARGO_TARGET_DIR": str(workspace.target_dir(ROOT, ws.dir))}
    cwd = ROOT / ws.dir

    def cargo(command, *args):
        return ["cargo", *command.split(), "--manifest-path", manifest, *args]

    host, unit = ws.host_crates, ["-E", workspace.unit_filter(ROOT, ws)]
    clippy = [cargo("clippy", *packages(host), "--all-targets", *DENY_WARNINGS)] if host else []
    if full and ws.target_only:
        clippy.append(cargo("clippy", "--target", ws.target, *packages(ws.target_only), "--all-targets", *DENY_WARNINGS))
    nextest = [cargo("nextest run", *packages(host), "--no-fail-fast", *unit)]

    def test_class(name):
        return cargo("nextest run", *packages(host), "--no-fail-fast", "-P", name,
                     *(["--cargo-profile", CARGO_PROFILES[name]] if name in CARGO_PROFILES else []))
    if full:
        nextest += [test_class(name) for name in ws.test_classes if name != workspace.BENCH_CLASS]
    checks = [("fmt", commands(cargo("fmt", "--all", "--check"), env=env, cwd=cwd)),
              ("clippy", commands(*clippy, env=env, cwd=cwd)),
              ("nextest", commands(*nextest, env=env, cwd=cwd))]
    if full and ws.bench:
        checks.append(("bench", bench_check(test_class(workspace.BENCH_CLASS), env, cwd)))
    if full and ws.speed:
        checks.append(("speed", speed.check(ws, env)))
    if full:
        checks += [("doctests", commands(cargo("test", *packages(ws.tested_crates), "--doc"), env=env, cwd=cwd)),
                   ("coverage", coverage(ws, cargo, env, cwd)),
                   ("deny", commands(cargo("deny", "check", "licenses", "bans"), env=env, cwd=cwd)),
                   ("machete", commands(["cargo", "machete", "--skip-target-dir",
                                         *(ROOT / d for d in sorted(ws.members.values()))], env=env, cwd=cwd))]
    return [(f"{name} {ws.dir or '.'}", check) for name, check in checks]


def docs_check(check):
    def run_docs(log):
        ok, detail, text = check(ROOT)
        log.write_text(text + "\n")
        return ok, detail
    return run_docs


def all_checks(full):
    try:
        wss = [workspace.load(ROOT, d) for d in workspace.discover(ROOT)]
    except workspace.WorkspaceError as e:
        sys.exit(f"gate: {e}")
    checks = [c for ws in wss for c in workspace_checks(ws, full)]
    if full:
        checks += [("links", docs_check(docs.links_check)), ("vale", docs_check(docs.vale_check))]
    return checks


def tree_state():
    """(HEAD, `git status --porcelain` of the tracked and untracked files): the docs checks read untracked files too."""
    def git(*args):
        return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True, check=True, timeout=60).stdout
    return git("rev-parse", "HEAD").strip(), git("status", "--porcelain", "--untracked-files=normal")


def main(argv):
    if argv not in ([], ["check"]):
        sys.exit("gate: usage: gate.py [check]")
    full = not argv
    logs = TARGET / ("gate-logs" if full else "check-logs")
    summary = TARGET / "gate-summary.txt"
    shutil.rmtree(logs, ignore_errors=True)
    logs.mkdir(parents=True)
    if full:
        summary.unlink(missing_ok=True)
    state = tree_state()
    lines, failed, begin = [f"commit {state[0]}", f"tree {'dirty' if state[1] else 'clean'}"], False, time.monotonic()
    print("\n".join(lines), flush=True)
    for name, check in all_checks(full):
        log, start = logs / f"{name.replace(' ', '-').replace('/', '-').rstrip('.-')}.log", time.monotonic()
        log.write_text("")
        try:
            ok, detail = check(log)
        except Exception as e:  # noqa: BLE001  (a check that can't finish fails; the others still run)
            ok, detail = False, f"{type(e).__name__}: {e}"
        failed |= not ok
        lines.append(f"{name:<24} {'pass' if ok else 'FAIL'} {time.monotonic() - start:>5.0f} s  {detail}".rstrip())
        print(lines[-1], flush=True)
    if (now := tree_state()) != state:
        lines.append(f"changed during the run: commit {now[0]}, tree {'dirty' if now[1] else 'clean'}")
        print(lines[-1], flush=True)
    lines.append(f"{'gate' if full else 'check'} {'FAIL' if failed else 'pass'} {time.monotonic() - begin:.0f} s "
                 f"(logs: {logs.relative_to(ROOT)})")
    print(lines[-1], flush=True)
    if full:
        summary.write_text("\n".join(lines) + "\n")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
