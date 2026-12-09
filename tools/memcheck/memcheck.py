# /// script
# requires-python = ">=3.13"
# ///
"""`./x memcheck [-p PACKAGE]... [FILTER...]`: the unit tests under valgrind's memcheck, a process per test.

`cargo test --tests --no-run` builds the test binaries of the packages in the normal test build, without coverage
instrumentation. The packages by default are the crates whose lint policy allows `unsafe` (unsafe_crates): every
member of the root workspace whose `[lints]` don't forbid `unsafe_code`, nor each of its crate roots (its library's
and its binaries'), so a crate that comes to allow it joins. Generated code runs only through their `unsafe` entry, and Rust's checks cover neither it nor that
code, so their tests are memcheck's scope. Each binary lists its tests (`--list`, its ignored ones left out), and a
test whose name contains a FILTER (every test without one) runs alone, `<binary> --exact <test>`, under valgrind with
VALGRIND_OPTS in the package's directory, as cargo runs it, with SWITCH set: the watchdog of sim-test-support then
holds no limit, since under valgrind a test takes many times its CPU (TIMEOUT). TIMEOUT bounds each run's wall time in
its place; a run past it is killed by its process group. `jobs()` runs go at once. A run's output, its own and
valgrind's, goes to target/memcheck-logs/<package>.<target>.<test>.log (log_name).

The first line names the count of tests, binaries, and jobs, and the timeout. Each test that doesn't pass gets a line,
`ERROR`, `FAIL`, `SIGNAL`, or `TIMEOUT` and its package, target, and name, then its first error (first_error),
after the name of the signal that ended it for `SIGNAL`. The last line counts the passed tests, those with errors, the failed ones,
those killed by a signal, and the timed-out ones, and the runs' wall time. Exit 1 when any test didn't pass. Standard
library only."""
import concurrent.futures, json, os, pathlib, re, shutil, signal, subprocess, sys, time, tomllib

ROOT = pathlib.Path(__file__).resolve().parents[2]
LOGS = ROOT / "target/memcheck-logs"
FORBID = re.compile(r"^\s*#!\[forbid\([^)]*\bunsafe_code\b", re.M)  # a crate root's `#![forbid(unsafe_code)]`
NOT_PACKAGE_CODE = {"test", "bench", "example", "custom-build"}  # `cargo metadata`'s target kinds left out
# The variable that lifts the watchdog's limits (crates/sim-test-support/src/watchdog.rs). Set here, in the runs'
# environment only; `x` clears it for every command, so no other test run can have it.
SWITCH = "SIM_WATCHDOG_MEMCHECK"
ERROR_EXIT = 99  # valgrind's exit code where memcheck found an error; libtest's own failure is 101
# memcheck with --smc-check=all, as the design notes ask: the engine's code lies in a file-backed map, whose changed
# code valgrind's default check (all-non-file) ignores (two-maps.md). Leaks aren't checked: they are no memory-safety
# error, and the hand runs before this command counted errors only (valgrind's default leak summary doesn't count
# toward the exit code). -q: valgrind's own output is then its errors and warnings only.
VALGRIND_OPTS = ["-q", "--tool=memcheck", "--smc-check=all", f"--error-exitcode={ERROR_EXIT}",
                 "--leak-check=no"]
# Seconds of one run's wall time. Valgrind's manual puts a program under memcheck at about 20 to 30 times its native
# time (Valgrind User Manual, Quick Start Guide, section 3); 50 times is this file's estimate with margin, not a
# measurement. A unit test takes at most 300 ms of CPU natively (the watchdog), so at most about 15 s under memcheck;
# 300 s leaves 20 times that for valgrind's start and a loaded machine, and a hang costs one job 5 minutes.
TIMEOUT = 300
BUILD_TIMEOUT = 3600  # seconds of the build
CONTEXT = 6  # lines of a first error
VALGRIND_LINE = re.compile(r"^==\d+== ?(.*)$")
USAGE = "usage: ./x memcheck [-p PACKAGE]... [FILTER...]"


def jobs():
    """The runs at once: cargo's build jobs, CARGO_BUILD_JOBS where it is set, else every core."""
    return int(os.environ.get("CARGO_BUILD_JOBS") or os.cpu_count() or 1)


def lint_level(value):
    """The level of a `[lints]` entry: a string, or a table with `level`."""
    return value.get("level") if isinstance(value, dict) else value


def forbids_unsafe(manifest, workspace_level, roots):
    """Whether a package forbids `unsafe_code`: by its `[lints]` (its MANIFEST's table), its own or the workspace's
    (WORKSPACE_LEVEL), or by a `#![forbid(...)]` in each of its crate roots, ROOTS, the texts of its targets' roots."""
    lints = manifest.get("lints", {})
    level = workspace_level if lints.get("workspace") else lint_level(lints.get("rust", {}).get("unsafe_code"))
    return level == "forbid" or bool(roots) and all(FORBID.search(text) for text in roots)


def unsafe_crates(root):
    """The members of the Cargo workspace at ROOT whose lint policy allows `unsafe` (forbids_unsafe), sorted. Their
    targets come from `cargo metadata`; the roots of the test, bench, example, and build-script targets don't count,
    since their code isn't the package's."""
    table = tomllib.loads((root / "Cargo.toml").read_text())
    level = lint_level(table.get("workspace", {}).get("lints", {}).get("rust", {}).get("unsafe_code"))
    out = subprocess.run(["cargo", "metadata", "--format-version", "1", "--no-deps"], cwd=root,
                         stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=120, check=True).stdout
    names = []
    for package in json.loads(out)["packages"]:
        manifest = tomllib.loads(pathlib.Path(package["manifest_path"]).read_text())
        roots = [pathlib.Path(t["src_path"]).read_text() for t in package["targets"]
                 if not set(t["kind"]) & NOT_PACKAGE_CODE]
        if not forbids_unsafe(manifest, level, roots):
            names.append(package["name"])
    return sorted(names)


def parse_args(argv):
    """(packages, filters) of ARGV, the packages empty where it names none; None on a malformed one."""
    packages, filters, args = [], [], list(argv)
    while args:
        arg = args.pop(0)
        if arg in ("-p", "--package"):
            if not args:
                return None
            packages.append(args.pop(0))
        elif arg.startswith("-"):
            return None
        else:
            filters.append(arg)
    return packages, filters


def binaries(messages):
    """[(package, target name, executable, package directory)] of the test artifacts among cargo's JSON MESSAGES
    (lines); the package's name from its manifest, since several packages have a target of one name."""
    out = []
    for line in messages.splitlines():
        try:
            m = json.loads(line)
        except ValueError:
            continue
        if m.get("reason") == "compiler-artifact" and m.get("profile", {}).get("test") and m.get("executable"):
            manifest = pathlib.Path(m["manifest_path"])
            package = tomllib.loads(manifest.read_text())["package"]["name"]
            out.append((package, m["target"]["name"], m["executable"], str(manifest.parent)))
    return out


def tests(listing, ignored):
    """The test names of libtest's `--list --format terse` LISTING that aren't in the IGNORED listing."""
    def names(text):
        return [line[:-len(": test")] for line in text.splitlines() if line.endswith(": test")]
    left_out = set(names(ignored))
    return [name for name in names(listing) if name not in left_out]


def selected(names, filters):
    """The NAMES that contain one of FILTERS; all without a filter."""
    return [n for n in names if not filters or any(f in n for f in filters)]


def first_error(log):
    """The first error of a run's LOG (its text): valgrind's first block that isn't a warning, at most CONTEXT lines,
    else the test's first panic line and the one after it, else its last line. A block ends at an empty valgrind line
    and a warning at the next unindented line."""
    blocks, block = [], []
    for line in log.splitlines():
        m = VALGRIND_LINE.match(line)
        if m and m[1]:
            if block and block[0].startswith("Warning:") and not m[1][0].isspace():
                blocks.append(block)
                block = []
            block.append(m[1])
        elif block:
            blocks.append(block)
            block = []
    blocks += [block] if block else []
    if errors := [b for b in blocks if not b[0].startswith("Warning:")]:
        return errors[0][:CONTEXT]
    lines = [line for line in log.splitlines() if line.strip() and not VALGRIND_LINE.match(line)]
    panic = next((i for i, line in enumerate(lines) if " panicked at " in line), None)
    if panic is not None:
        return lines[panic:panic + 2]
    return lines[-1:]


def outcome(code):
    """`pass`, `error`, `signal`, or `fail` of a run that ended with CODE (Popen's: negative for a signal)."""
    return "pass" if code == 0 else "error" if code == ERROR_EXIT else "signal" if code < 0 else "fail"


def signal_name(number):
    """The name of the signal NUMBER, `SIGSEGV`, else `signal NUMBER`."""
    try:
        return signal.Signals(number).name
    except ValueError:
        return f"signal {number}"


def run_one(argv, cwd, env, log, timeout):
    """(outcome, first error lines) of ARGV run in CWD with ENV, its output into the file LOG; `timeout` after TIMEOUT
    seconds, its process group killed."""
    with open(log, "w") as out:
        try:
            proc = subprocess.Popen(argv, cwd=cwd, env=env, stdin=subprocess.DEVNULL, stdout=out,
                                    stderr=subprocess.STDOUT, start_new_session=True)
        except OSError as e:
            return "fail", [f"{argv[0]}: {e.strerror or e}"]
        try:
            code = proc.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            os.killpg(proc.pid, signal.SIGKILL)
            proc.wait()
            return "timeout", [f"timeout after {timeout} s"]
    if code == 0:
        return "pass", []
    lines = first_error(pathlib.Path(log).read_text(errors="replace"))
    if code < 0:  # valgrind ends by the signal that ended the test, and an OOM kill by SIGKILL
        return "signal", [f"killed by {signal_name(-code)}", *lines]
    return outcome(code), lines or [f"exit {code}"]


def log_name(package, target, test):
    """The file name of the log of TEST of the test target TARGET of PACKAGE."""
    return f"{package}.{target}.{test.replace('::', '.')}.log"


def build(packages):
    """[(package, target name, executable, package directory)] of the test binaries of PACKAGES, built; None on a failed build,
    whose output went to the standard error."""
    argv = ["cargo", "test", "--locked", *[a for p in packages for a in ("-p", p)], "--tests", "--no-run",
            "--message-format", "json-render-diagnostics"]
    code, out = run_build(argv, {k: v for k, v in os.environ.items() if k != SWITCH})
    return binaries(out) if code == 0 else None


def run_build(argv, env, timeout=BUILD_TIMEOUT):
    """(exit code, standard output) of the build ARGV in ROOT with ENV, its standard error passed through. It runs in a
    session of its own: past TIMEOUT seconds its process group (cargo, rustc, the linkers) is killed, and
    TimeoutExpired raised."""
    proc = subprocess.Popen(argv, cwd=ROOT, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, text=True,
                            start_new_session=True)
    try:
        out, _ = proc.communicate(timeout=timeout)
    except subprocess.TimeoutExpired:
        os.killpg(proc.pid, signal.SIGKILL)
        proc.communicate()
        raise subprocess.TimeoutExpired(argv, timeout) from None
    return proc.returncode, out


def listed(executable):
    """The tests of the test binary EXECUTABLE, its ignored ones left out."""
    def run(*args):
        return subprocess.run([executable, "--list", "--format", "terse", *args], stdin=subprocess.DEVNULL,
                              capture_output=True, text=True, timeout=60, check=True).stdout
    return tests(run(), run("--ignored"))


def main(argv):
    args = parse_args(argv)
    if args is None:
        print(USAGE, file=sys.stderr)
        return 1
    packages, filters = args
    valgrind = shutil.which("valgrind")
    if valgrind is None:
        print("memcheck: no valgrind on the PATH", file=sys.stderr)
        return 1
    try:
        packages = packages or unsafe_crates(ROOT)
        built = build(packages)
        if built is None:
            print("memcheck: the build failed", file=sys.stderr)
            return 1
        runs = [(package, target, exe, cwd, name) for package, target, exe, cwd in built
                for name in selected(listed(exe), filters)]
    except (OSError, subprocess.SubprocessError, ValueError, KeyError) as e:
        print(f"memcheck: {e}", file=sys.stderr)
        return 1
    if not runs:
        print(f"memcheck: no test of {', '.join(packages)} matches {' '.join(filters)}", file=sys.stderr)
        return 1
    shutil.rmtree(LOGS, ignore_errors=True)
    LOGS.mkdir(parents=True)
    print(f"memcheck: {len(runs)} tests of {len(built)} binaries of {', '.join(packages)}, {jobs()} jobs, timeout "
          f"{TIMEOUT} s each; logs: {LOGS.relative_to(ROOT)}/", flush=True)
    start = time.monotonic()

    def one(package, target, exe, cwd, name):
        env = {**os.environ, SWITCH: "1", "CARGO_MANIFEST_DIR": cwd}
        argv = [valgrind, *VALGRIND_OPTS, exe, "--exact", name, "--test-threads=1"]
        return run_one(argv, cwd, env, LOGS / log_name(package, target, name), TIMEOUT)

    counts = dict.fromkeys(("pass", "error", "fail", "signal", "timeout"), 0)
    with concurrent.futures.ThreadPoolExecutor(jobs()) as pool:
        futures = {pool.submit(one, *run): run for run in runs}
        for future in concurrent.futures.as_completed(futures):
            kind, lines = future.result()
            counts[kind] += 1
            if kind != "pass":
                package, target, _, _, name = futures[future]
                print("\n".join([f"{kind.upper()} {package} {target} {name}", *(f"  {line}" for line in lines)]),
                      flush=True)
    print(f"memcheck: {counts['pass']} passed, {counts['error']} with errors, {counts['fail']} failed, "
          f"{counts['signal']} killed by a signal, {counts['timeout']} timed out, of {len(runs)} in "
          f"{time.monotonic() - start:.0f} s", flush=True)
    return 0 if counts["pass"] == len(runs) else 1


if __name__ == "__main__":
    for sig in (signal.SIGINT, signal.SIGHUP):  # as SIGTERM: this process ends, its group gets the signal too
        signal.signal(sig, signal.SIG_DFL)
    sys.exit(main(sys.argv[2:]))
