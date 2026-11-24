#!/usr/bin/env -S uv run --no-project --script
"""`./x gate --tier task|feature|milestone [--base REF] [--plan FILE...]`: the checks that must hold for a tree to land
(specs/process/README.md, "The gate"; specs/planned/process-tooling/gate-tiers.md).

The checks are a registry: every module in CHECKS_DIR exports its check objects as `CHECKS` (checks). Each check says
by `covers(tier, change)` what it runs on the run's Change (change.py), or why it is skipped; every check that runs
runs, whatever failed before it. Output of a check goes to target/gate-logs/<nn>-<name>.log; the summary is printed
last and written to target/gate-summary.txt: the commit, whether the tree was clean, and pass, fail, or skipped with
its reason per check. The exit code is 1 when a check failed. Runs inside `./x env`."""
import argparse, importlib.util, json, os, pathlib, shlex, subprocess, sys, time, tomllib, traceback
from xml.etree import ElementTree

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/gate"))
sys.path.insert(0, str(ROOT / "corpus"))
import cgprofile, workspace  # noqa: E402
import build as corpus_build  # noqa: E402  (corpus/build.py: the rule of what counts as built)
import change  # noqa: E402

LOGS = ROOT / "target/gate-logs"
SUMMARY = ROOT / "target/gate-summary.txt"
TARGET = pathlib.Path(os.environ.get("CARGO_TARGET_DIR") or ROOT / "target")
COMMAND_TIMEOUT = 2 * 3600  # seconds; a corpus build takes up to 45 minutes
CHECKS_DIR = ROOT / "tools/gate/checks"
TIERS = ("task", "feature", "milestone")
PLAN_TIERS = ("task", "feature")  # the tiers whose run needs --plan
GB = 10**9
DISK_FLOOR = 40  # GB free on TARGET's filesystem a gate needs
TIMEOUT_FAILURE = "test timeout"  # the `type` of the <failure> of a test nextest terminated for its time limit


# ---------------------------------------------------------------- running commands

def echo(argv):
    return f"$ {shlex.join(map(str, argv))}\n"


def run(log, argv, env=None, cwd=None):
    """Exit code of ARGV, run in the directory CWD (ROOT by default) with the environment ENV (this process's by
    default), its output appended to the file LOG; 124 after COMMAND_TIMEOUT."""
    with open(log, "a") as f:
        f.write(echo(argv))
        f.flush()
        try:
            return subprocess.run(list(map(str, argv)), cwd=cwd or ROOT, env=env, stdin=subprocess.DEVNULL, stdout=f,
                                  stderr=subprocess.STDOUT, timeout=COMMAND_TIMEOUT).returncode
        except subprocess.TimeoutExpired:
            f.write(f"timeout after {COMMAND_TIMEOUT} s\n")
            return 124


def commands(log, *argvs, env=None, cwd=None):
    """Run every argv (run, with ENV and CWD); (ok, the error line of the first that failed, from its output, or its
    exit code)."""
    detail = ""
    for argv in argvs:
        start = (log.stat().st_size if log.exists() else 0) + len(echo(argv).encode())
        if code := run(log, argv, env=env, cwd=cwd):
            if not detail:
                with open(log, errors="replace") as f:
                    f.seek(start)
                    detail = cgprofile.first_error_line(f.read()) or f"exit {code}"
    return not detail, detail


def junit_outcomes(path):
    """(seconds, timed_out, other) of the nextest JUnit report at PATH: seconds maps (binary id, test) to the run time of
    every test in it, timed_out is the set of the tests terminated for their time limit, other lists the tests that failed
    in any other way. A missing report (a build error, no test ran) has none."""
    if not path.is_file():
        return {}, set(), []
    seconds, timed_out, other = {}, set(), []
    for case in ElementTree.parse(path).getroot().iter("testcase"):
        key = (case.get("classname"), case.get("name"))
        seconds[key] = float(case.get("time"))
        failures = [*case.findall("failure"), *case.findall("error")]
        if any(f.get("type") != TIMEOUT_FAILURE for f in failures):
            other.append(key)
        elif failures:
            timed_out.add(key)
    return seconds, timed_out, other


def nextest_with_retry(log, argv, junit, env=None, cwd=None):
    """(ok, detail) of the nextest command ARGV (run with ENV in CWD, as commands), whose JUnit report is the file
    JUNIT. When the run failed only because
    tests hit their time limit, those tests run once more, one at a time, by the same command: its filters still hold. A
    pass passes the run, and the detail names each test and both times; a second timeout or a wrong result fails, and a
    wrong result never retries. ARGV has --no-fail-fast, so the other tests have run; under cargo llvm-cov with --no-clean
    their profile data stays and the retry's report adds the retried test to it."""
    junit.unlink(missing_ok=True)  # the report of an earlier run must not name this run's timeouts
    ok, detail = commands(log, argv, env=env, cwd=cwd)
    if ok:
        return True, ""
    first, timed_out, other = junit_outcomes(junit)
    if other or not timed_out:
        return False, detail
    junit.unlink()
    names = sorted(test for _, test in timed_out)
    ok, detail = commands(log, [*argv, "--test-threads", "1", *names, "--", "--exact"], env=env, cwd=cwd)
    if not ok:
        return False, detail
    again = junit_outcomes(junit)[0]
    if unrun := sorted(key[1] for key in timed_out if key not in again):
        return False, f"the retry did not run: {', '.join(unrun)}"
    return True, "; ".join(f"retried after timeout: {key[1]} ({first[key]:.1f} s, retry {again[key]:.1f} s)" for key in sorted(timed_out))


def checked(log, result):
    """(ok, detail) of a check's (ok, detail, log text); the text goes to LOG."""
    ok, detail, text = result
    with open(log, "a") as f:
        f.write(text + "\n")
    return ok, detail


def combine(*results):
    """(ok, the first failure's detail, or the last detail) of several (ok, detail)."""
    failed = [detail for ok, detail in results if not ok]
    return not failed, failed[0] if failed else results[-1][1]


def git(*args):
    """Stdout of git ARGS in ROOT, through the gate's one git runner (change.checked_git): a GitError when it fails."""
    return change.checked_git(ROOT, *args)


# ---------------------------------------------------------------- statement 3

def corpus_dirs():
    """suite -> corpus cache dir of this tree (`corpus/build.py --keys`; needs SIM_ENV_IMAGE, set by ./x)."""
    out = subprocess.run([sys.executable, "-I", ROOT / "corpus/build.py", "--keys"], cwd=ROOT, capture_output=True,
                         text=True, check=True, timeout=120).stdout
    return dict(line.split("\t") for line in out.splitlines())


def corpus_missing():
    return sorted(s for s, d in corpus_dirs().items() if not (pathlib.Path(d) / "manifest.json").exists())


def corpus_rejected():
    """(ok, detail, log text): the manifests in the cache, by the rule of corpus/build.py (`rejected`). A manifest written
    before that rule can hold a failed build; it stays failed until its directory is removed and built again."""
    suites = {s["name"]: s for s in tomllib.loads((ROOT / "corpus/suites.toml").read_text())["suite"]}
    lines = []
    for name, d in corpus_dirs().items():
        manifest = json.loads((pathlib.Path(d) / "manifest.json").read_text())
        lines += [f"{line} (cached in {d}: remove it to build again)"
                  for line in corpus_build.rejected(suites[name], manifest["tests"], manifest["build_failures"])]
    return not lines, first_failure(lines), "\n".join(lines) or "no unexpected build failure"


def expected_image(test):
    """The load image a corpus manifest entry describes (`entry`, `load_segments` from corpus/build.py's own ELF
    reader), by the loader's rule (crates/sim-loader/src/elf.rs, `segment`): a segment loaded where it runs
    (paddr = vaddr) occupies memsz bytes, any other only its file bytes; empty ones are not loaded."""
    segments = []
    for seg in test["load_segments"]:
        paddr = int(seg["paddr"], 16)
        size = seg["memsz"] if paddr == int(seg["vaddr"], 16) else seg["filesz"]
        if size:
            segments.append({"paddr": paddr, "filesz": seg["filesz"], "size": size})
    return {"entry": int(test["entry"], 16), "segments": sorted(segments, key=lambda seg: seg["paddr"])}


def corpus_mismatches(expected, lines):
    """expected: {elf path: image}; lines: parsed `load-elf` output. One message per ELF that failed to load or loaded
    differently from its manifest."""
    got = {line["path"]: line for line in lines}
    failures = []
    for path, want in sorted(expected.items()):
        line = got.get(path, {"error": "no result from load-elf"})
        if "error" in line:
            failures.append(f"{path}: {line['error']}")
        elif line["image"] != want:
            failures.append(f"{path}: loaded {line['image']}, manifest describes {want}")
    return failures


def first_failure(failures):
    return failures[0] + (f" (+{len(failures) - 1} more)" if len(failures) > 1 else "") if failures else ""


def corpus_load():
    """Every corpus ELF loads with sim-loader, giving the entry and load image its manifest describes."""
    expected = {}
    for d in corpus_dirs().values():
        for test in json.loads((pathlib.Path(d) / "manifest.json").read_text())["tests"]:
            expected[str(pathlib.Path(d) / test["elf"])] = expected_image(test)
    if not expected:
        return False, "0 ELFs load", "0 ELFs load"
    r = subprocess.run(["cargo", "run", "-q", "-p", "sim-harness", "--bin", "load-elf", "--", *sorted(expected)],
                       cwd=ROOT, capture_output=True, text=True, timeout=COMMAND_TIMEOUT)
    if r.returncode not in (0, 1):
        return False, cgprofile.first_error_line(r.stderr) or f"load-elf: exit {r.returncode}", r.stderr
    failures = corpus_mismatches(expected, [json.loads(line) for line in r.stdout.splitlines()])
    return not failures, first_failure(failures), "\n".join(failures) or f"{len(expected)} corpus ELFs load"


def firmware(log, _change):
    """Build the corpus when this environment has none (up to 45 minutes, with network), then check its manifests and
    load every ELF. The Embench and L4 runs of the legacy boards are under legacy/tools/gate/gate_legacy.py."""
    if corpus_missing():
        ok, detail = commands(log, [sys.executable, "-I", ROOT / "corpus/build.py"])
        missing = corpus_missing()
        if not ok or missing:
            return False, f"corpus build failed: {detail or ', '.join(missing)}"
    return combine(checked(log, corpus_rejected()), checked(log, corpus_load()))


# ---------------------------------------------------------------- statement 4

def below_full_coverage(summary, root):
    """{path relative to ROOT: (covered, count)} of the files of a `cargo llvm-cov --json` export below 100 % regions."""
    return {path: (r["covered"], r["count"]) for path, r in tree_files(summary, root).items() if r["covered"] != r["count"]}


def tree_files(summary, root):
    """{path relative to ROOT: its region counts} of the files of a `cargo llvm-cov --json` export under ROOT."""
    prefix = str(root).rstrip("/") + "/"
    return {f["filename"][len(prefix):]: f["summary"]["regions"] for f in summary["data"][0]["files"]
            if f["filename"].startswith(prefix)}


def uncovered(export, filename, limit=40):
    """Uncovered code regions of FILENAME (a path suffix) in an llvm-cov JSON export: ['path:L:C-L:C', ...], in source
    order, at most LIMIT, plus a count line for the rest. The rule of llvm-cov's file summary: of the copies of one
    function (instantiations of a generic function, copies per test binary: the same region geometry) only the best
    single one counts, the one with the most executed code regions; a region that only another copy ran is still a gap."""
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


def coverage_verdict(log, out, root, counted, report_argv, note, env=None, cwd=None):
    """(ok, detail) of the `cargo llvm-cov --json --summary-only` report OUT on the repository at ROOT: of the files it
    lists under ROOT, those whose path relative to ROOT COUNTED holds count; there is one, and each is at 100 %
    regions; else the files below and their uncovered regions (from the export that REPORT_ARGV, run with ENV in CWD,
    writes to its `--output-path`), printed and logged, paths relative to ROOT."""
    if not out.exists():
        return False, "cargo llvm-cov wrote no coverage report"
    report = json.loads(out.read_text())
    if not any(map(counted, tree_files(report, root))):
        return False, "coverage report has no file of the crates it measures"
    below = {path: regions for path, regions in below_full_coverage(report, root).items() if counted(path)}
    if not below:
        return True, note
    lines = []
    if not run(log, report_argv, env=env, cwd=cwd):
        export = json.loads(pathlib.Path(report_argv[report_argv.index("--output-path") + 1]).read_text())
        lines = [line.replace(f"{root}/", "") for path in sorted(below) for line in uncovered(export, path)]
    report = [f"{path}: {c} of {n} regions" for path, (c, n) in sorted(below.items())] + lines
    say("\n".join(report) + "\n")
    with open(log, "a") as f:
        f.write("\n".join(report) + "\n")
    return False, f"{len(below)} files below 100 % regions: {min(below)}"


# ---------------------------------------------------------------- statement 5

def speed(log, _change):
    """Callgrind on this tree against the committed baseline; an agreed slowdown updates the file on the branch."""
    path = ROOT / cgprofile.BASELINE
    if not path.exists():
        return False, f"{cgprofile.BASELINE} missing (./x perf-baseline)"
    try:
        costs = cgprofile.measure_costs(LOGS / "perf", log)
    except RuntimeError as e:
        return False, str(e)
    failures, table = cgprofile.compare(json.loads(path.read_text()), costs)
    with open(log, "a") as f:
        f.write("\n".join(["figure\tbaseline\ttree\tchange", *table, *failures]) + "\n")
    return not failures, first_failure(failures)


# ---------------------------------------------------------------- the frame

def checks():
    """Every check of the modules in CHECKS_DIR, read on every call, sorted by statement; checks of one statement keep the
    order of their module's file name, then of its `CHECKS`. A module is imported from its path, so a new one needs no
    edit here. A module that fails to import, has no `CHECKS`, or has an item there without an int `statement`, a str
    `name`, and a callable `covers`, is one failing check of statement 0 named after it (Broken), so the run still
    writes its summary."""
    found = []
    for path in sorted(pathlib.Path(CHECKS_DIR).glob("*.py")):
        spec = importlib.util.spec_from_file_location(f"gate_checks_{path.stem}", path)
        module = importlib.util.module_from_spec(spec)
        try:
            spec.loader.exec_module(module)
            found += [valid(i, check) for i, check in enumerate(module.CHECKS)]
        except Exception as e:  # noqa: BLE001  (a broken check module fails as a check; the other checks still run)
            found.append(Broken(path.stem, e))
    return sorted(found, key=lambda check: check.statement)


def valid(index, check):
    """CHECK, item INDEX of a module's CHECKS, when it has what the frame reads; else a TypeError naming the item."""
    if not (isinstance(getattr(check, "statement", None), int) and isinstance(getattr(check, "name", None), str)
            and callable(getattr(check, "covers", None))):
        raise TypeError(f"CHECKS[{index}] needs an int statement, a str name, and a callable covers")
    return check


class Broken:
    """The check of a check module that failed to load: statement 0, the module's name, and covers raising its error."""
    statement = 0

    def __init__(self, name, error):
        self.name, self.error = name, error

    def covers(self, _tier, _change):
        raise self.error


def is_clean():
    return not git("status", "--porcelain", "--untracked-files=normal").strip()


def run_check(statement, name, run_spec):
    """(statement, name, pass|fail, seconds, detail) of the run spec RUN_SPEC, given its log file. An exception in it is a
    failure, with its traceback in the log; a log that can't be written is named in the detail."""
    log, start = LOGS / f"{statement:02}-{name}.log", time.monotonic()
    try:
        log.write_text("")
        ok, detail = run_spec(log)
    except Exception as e:  # noqa: BLE001  (a check that cannot finish fails; the other checks still run)
        ok, detail = False, f"{type(e).__name__}: {e}"
        try:
            with open(log, "a") as f:
                f.write(traceback.format_exc())
        except OSError as log_error:
            detail += f" (log not written: {log_error.strerror})"
    return statement, name, "pass" if ok else "fail", time.monotonic() - start, detail


def outcome(check, tier, the_change):
    """The summary entry of CHECK on THE_CHANGE at TIER: its skip with the reason, or the result of its run. An
    exception in `covers` fails the check as one in its run does."""
    try:
        spec = check.covers(tier, the_change)
    except Exception as e:  # noqa: BLE001  (a check that cannot say what it covers fails; the other checks still run)
        error = e

        def spec(_log):
            raise error
    if isinstance(spec, change.Skip):
        return check.statement, check.name, f"skipped: {spec.reason}", 0.0, ""
    return run_check(check.statement, check.name, spec)


def allow_list_flags(base):
    """Each change to an allow-list of a workspace (workspace.allow_list_changes) since the commit BASE, as
    `<workspace directory>: <change>`, the root workspace's as `.`: a flag for the review, not a failure. The
    workspaces are those of the working tree and those of BASE, so one the change deletes or moves shows too."""
    dirs = sorted({*workspace.discover(ROOT), *workspace.discover_at(ROOT, base)})
    return [f"{ws_dir or '.'}: {line}" for ws_dir in dirs for line in workspace.allow_list_changes(ROOT, ws_dir, base)]


def summary_text(commit, clean, results, flags=()):
    """The summary: the commit, the tree, a line per check, the allow-list changes FLAGS under their heading when
    there are any, and the verdict last."""
    lines = [f"commit {commit}", f"tree {'clean' if clean else 'dirty'}"]
    for n, name, state, seconds, detail in results:
        if state.startswith("skipped"):
            lines.append(f"{n:>2} {name:<12} {state}")
        else:
            lines.append(f"{n:>2} {name:<12} {state:<7} {seconds:>6.0f} s  {' '.join(detail.split())}".rstrip())
    if flags:
        lines += ["allow-list changes", *(f"   {flag}" for flag in flags)]
    verdict = "fail" if any(r[2] == "fail" for r in results) else "pass"
    return "\n".join([*lines, f"gate {verdict} {sum(r[3] for r in results):.0f} s"]) + "\n"


class Arguments(argparse.ArgumentParser):
    """An argument parser whose error is one line on stderr, `gate: <message>`, and exit 1."""

    def error(self, message):
        sys.exit(f"gate: {message}")


def arguments(argv):
    parser = Arguments(prog="gate", description="The checks that must hold for a tree to land.")
    parser.add_argument("--tier", required=True, choices=TIERS)
    parser.add_argument("--base", help="the commit the change is measured from (default: the merge base with origin/main)")
    parser.add_argument("--plan", nargs="+", default=[], metavar="FILE", help="the plan files (task and feature tiers)")
    args = parser.parse_args(argv)
    if args.tier in PLAN_TIERS and not args.plan:
        sys.exit("gate: no --plan")
    return args


def say(text):
    """Print TEXT. A closed stdout pipe ends the printing quietly: stdout goes to the null device and the run goes on
    (tooling guidelines)."""
    try:
        print(text, end="", flush=True)
    except BrokenPipeError:
        devnull = os.open(os.devnull, os.O_WRONLY)
        os.dup2(devnull, sys.stdout.fileno())
        os.close(devnull)


def write_summary(text):
    """Write TEXT to SUMMARY through a temporary file and a rename, so a reader never sees half a summary; an OSError is
    one line, exit 1."""
    temporary = SUMMARY.with_name(SUMMARY.name + ".tmp")
    try:
        temporary.write_text(text)
        os.replace(temporary, SUMMARY)
    except OSError as e:
        sys.exit(f"gate: {e.filename}: {e.strerror}")


def free_gb(path):
    """The whole gigabytes available to the user on the filesystem of PATH (its nearest existing ancestor)."""
    path = pathlib.Path(path)
    while not path.exists():
        path = path.parent
    st = os.statvfs(path)
    return st.f_bavail * st.f_frsize // GB


def main(argv):
    """`./x gate ARGV`: the exit code. A wrong argument, an unknown base, a failed git command, a logs directory that
    can't be made, malformed workspace data, and a full disk are one line on stderr, exit 1, before any check is asked
    and before a summary is written; a wrong argument also before the old summary is removed. A git command that fails after the checks is
    the same line, and no summary is written: the run has no result; so is a summary that can't be written."""
    args = arguments(argv)
    try:
        LOGS.mkdir(parents=True, exist_ok=True)
        SUMMARY.unlink(missing_ok=True)  # a run that dies leaves no result of an earlier one
    except OSError as e:
        sys.exit(f"gate: {e.filename}: {e.strerror}")
    try:
        the_change = change.Change.compute(ROOT, change.default_base(ROOT) if args.base is None else args.base,
                                           plans=args.plan)
        flags = allow_list_flags(the_change.base)
        if (free := free_gb(TARGET)) < DISK_FLOOR:
            sys.exit(f"gate: disk too full: {free} GB free, a gate needs about {DISK_FLOOR} GB")
        commit, clean = git("rev-parse", "HEAD").strip(), is_clean()
        results = []
        for check in checks():
            results.append(outcome(check, args.tier, the_change))
            say(f"{results[-1][0]:>2} {results[-1][1]}: {results[-1][2]}\n")
        clean = clean and is_clean() and git("rev-parse", "HEAD").strip() == commit
    except (change.BaseError, change.GitError, workspace.WorkspaceError) as e:
        sys.exit(f"gate: {e}")
    text = summary_text(commit, clean, results, flags)
    write_summary(text)
    say(text)
    return 1 if any(r[2] == "fail" for r in results) else 0


if __name__ == "__main__":
    sys.modules["gate"] = sys.modules[__name__]  # the check modules import gate: one module, not a second copy
    sys.exit(main(sys.argv[1:]))
