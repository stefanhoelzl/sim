#!/usr/bin/env -S uv run --no-project --script
"""`./x gate --tier task|feature|milestone [--base REF] [--plan FILE...]`: the checks that must hold for a tree to land
(specs/process/README.md, "The gate"; specs/planned/process-tooling/gate-tiers.md).

The checks are a registry: every module in CHECKS_DIR exports its check objects as `CHECKS` (checks). Each check says
by `covers(tier, change)` what it runs on the run's Change (change.py), or why it is skipped; every check that runs
runs, whatever failed before it. Output of a check goes to target/gate-logs/<nn>-<name>.log; the summary is printed
last and written to target/gate-summary.txt: the commit, whether the tree was clean, and pass, fail, or skipped with
its reason per check. The exit code is 1 when a check failed. Runs inside `./x env`."""
import argparse, importlib.util, json, os, pathlib, shlex, subprocess, sys, tempfile, time, tomllib, traceback
from xml.etree import ElementTree

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/gate"))
sys.path.insert(0, str(ROOT / "tools/bench"))
sys.path.insert(0, str(ROOT / "corpus"))
import bench, cgprofile, crate_groups, docs, invariants, l4, matrix, regsgen, seams  # noqa: E402
import build as corpus_build  # noqa: E402  (corpus/build.py: the rule of what counts as built)
import change  # noqa: E402

LOGS = ROOT / "target/gate-logs"
SUMMARY = ROOT / "target/gate-summary.txt"
TARGET = pathlib.Path(os.environ.get("CARGO_TARGET_DIR") or ROOT / "target")
COMMAND_TIMEOUT = 2 * 3600  # seconds; a corpus build takes up to 45 minutes
CHECKS_DIR = ROOT / "tools/gate/checks"
MAIN = change.MAIN
TIERS = ("task", "feature", "milestone")
PLAN_TIERS = ("task", "feature")  # the tiers whose run needs --plan
GB = 10**9
DISK_FLOOR = 40  # GB free on TARGET's filesystem a gate needs
PLATFORM_TRIPLES = ["x86_64-pc-windows-msvc", "x86_64-apple-darwin", "aarch64-unknown-linux-gnu",
                    "aarch64-apple-darwin", "aarch64-pc-windows-msvc"]
PROFILE = cgprofile.PERF_PROFILE  # the release-like Cargo profile of the firmware and speed statements
BUILT_TREE_FILE = "gate-built-tree"  # in the instrumented target dir: the worktree tree its artifacts were built from
GLOBAL_PATHS = ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "clippy.toml", ".cargo/**", "env/**", "tests/**"]
TIMEOUT_FAILURE = "test timeout"  # the `type` of the <failure> of a test nextest terminated for its time limit
# The driver-module firmware's Cargo workspace (hardware/fw/README.md): statements 1, 2, 4, 7, 9, and 10 also run there, in
# its directory and with its own target directory TARGET/fw; statement 11 reads its manifests from the root. Its binaries,
# the crates of the group FW_BINARIES in crate-groups.toml, build for FW_TRIPLE only, and its host binaries, the crates of
# FW_HOST_BINARIES, build and lint on the host (no tests, no coverage: the README's "Limits"); every other member is a
# host crate, which builds and tests on the host (fw_crates).
FW = "hardware/fw"
FW_BINARIES = "fw-binaries"
FW_HOST_BINARIES = "fw-host-binaries"
FW_TRIPLE = "thumbv8m.main-none-eabihf"
FW_CLASSES = (("props", ["--cargo-profile", "props"]), ("compile", []))  # statement 2: test class, its extra arguments


# ---------------------------------------------------------------- running commands

def echo(argv):
    return f"$ {shlex.join(map(str, argv))}\n"


def run(log, argv, env=None):
    """Exit code of ARGV, its output appended to the file LOG; 124 after COMMAND_TIMEOUT."""
    with open(log, "a") as f:
        f.write(echo(argv))
        f.flush()
        try:
            return subprocess.run(list(map(str, argv)), cwd=ROOT, env=env, stdin=subprocess.DEVNULL, stdout=f,
                                  stderr=subprocess.STDOUT, timeout=COMMAND_TIMEOUT).returncode
        except subprocess.TimeoutExpired:
            f.write(f"timeout after {COMMAND_TIMEOUT} s\n")
            return 124


def commands(log, *argvs):
    """Run every argv; (ok, the error line of the first that failed, from its output, or its exit code)."""
    detail = ""
    for argv in argvs:
        start = (log.stat().st_size if log.exists() else 0) + len(echo(argv).encode())
        if code := run(log, argv):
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


def junit_report(profile, root=None):
    """The JUnit report of the nextest profile of the workspace at ROOT (the root's by default): under the workspace's
    target/, also for a run with another target directory, as under cargo llvm-cov or with CARGO_TARGET_DIR
    (.config/nextest.toml `junit.path`)."""
    return (root or ROOT) / "target/nextest" / profile / "junit.xml"


def nextest_configs():
    """(ok, the first error line) of the nextest configs of both workspaces, as the gate uses them: every profile it runs
    writes its JUnit report where junit_report reads it, and each test class names its filter (crate_groups.unit_filter).
    """
    try:
        for workspace in ("", FW):
            profiles = crate_groups.nextest_profiles(ROOT, workspace)
            for profile in ("default", *crate_groups.TEST_CLASSES):
                junit = profiles.get(profile, {}).get("junit")
                if not isinstance(junit, dict) or junit.get("path") != "junit.xml":
                    return False, f'{crate_groups.nextest_config(workspace)}: [profile.{profile}] needs junit.path = "junit.xml"'
            crate_groups.unit_filter(ROOT, workspace)
    except crate_groups.GroupsError as e:
        return False, str(e)
    return True, ""


def nextest_with_retry(log, argv, junit):
    """(ok, detail) of the nextest command ARGV, whose JUnit report is the file JUNIT. When the run failed only because
    tests hit their time limit, those tests run once more, one at a time, by the same command: its filters still hold. A
    pass passes the run, and the detail names each test and both times; a second timeout or a wrong result fails, and a
    wrong result never retries. ARGV has --no-fail-fast, so the other tests have run; under cargo llvm-cov with --no-clean
    their profile data stays and the retry's report adds the retried test to it."""
    junit.unlink(missing_ok=True)  # the report of an earlier run must not name this run's timeouts
    ok, detail = commands(log, argv)
    if ok:
        return True, ""
    first, timed_out, other = junit_outcomes(junit)
    if other or not timed_out:
        return False, detail
    junit.unlink()
    names = sorted(test for _, test in timed_out)
    ok, detail = commands(log, [*argv, "--test-threads", "1", *names, "--", "--exact"])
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


def joined(*results):
    """(ok, the first failure's detail, or every non-empty detail joined) of several (ok, detail)."""
    failed = [detail for ok, detail in results if not ok]
    return not failed, failed[0] if failed else "; ".join(detail for _, detail in results if detail)


def git(*args):
    """Stdout of git ARGS in ROOT, through the gate's one git runner (change.checked_git): a GitError when it fails."""
    return change.checked_git(ROOT, *args)


# ---------------------------------------------------------------- the firmware workspace

def fw_argv(*argv):
    """ARGV run in the firmware workspace's directory, building into TARGET/fw."""
    return ["env", "-C", ROOT / FW, f"CARGO_TARGET_DIR={TARGET / 'fw'}", *argv]


def fw_crates():
    """(host crates, host binaries, target crates) of the firmware workspace, each sorted: the target crates are its
    members that the group FW_BINARIES of crate-groups.toml names, the host binaries those that FW_HOST_BINARIES names,
    and every other member is a host crate. A GroupsError without either group."""
    groups = crate_groups.read(ROOT)
    for group in (FW_BINARIES, FW_HOST_BINARIES):
        if group not in groups:
            raise crate_groups.GroupsError(f"{crate_groups.GROUPS_FILE}: no [groups.{group}]")
    binaries, host_binaries = set(groups[FW_BINARIES]["crates"]), set(groups[FW_HOST_BINARIES]["crates"])
    members = sorted(crate_groups.workspace_members(ROOT, FW))
    return ([c for c in members if c not in binaries | host_binaries], [c for c in members if c in host_binaries],
            [c for c in members if c in binaries])


def packages(crates):
    """The cargo arguments that select CRATES."""
    return [a for c in crates for a in ("-p", c)]


def fw_host_args():
    """The cargo arguments that select the firmware workspace's host crates, which have tests and coverage."""
    return packages(fw_crates()[0])


def fw_host_build_args():
    """The cargo arguments that select what of the firmware workspace builds on the host: its host crates and its host
    binaries."""
    host, host_binaries, _ = fw_crates()
    return packages(sorted(host + host_binaries))


def fw_target_args():
    """The cargo arguments that select the firmware workspace's target crates, for FW_TRIPLE."""
    return ["--target", FW_TRIPLE, *packages(fw_crates()[2])]


# ---------------------------------------------------------------- statement 1

def product_crates():
    """The product crates: every workspace crate of layers.toml except the harness-only ones."""
    rules = tomllib.loads((ROOT / docs.LAYERS).read_text())
    harness = set(rules["rules"]["harness_only"])
    return sorted(c for c in rules["allowed"] if c not in harness)


def platform_clippy_argv(triple):
    return ["cargo", "clippy", "--target", triple, *[a for c in product_crates() for a in ("-p", c)], "--lib", "--bins",
            "--", "-D", "warnings"]


def build(log, _paths):
    """The root workspace builds on the host and type-checks on the other platforms; in the firmware workspace the host
    crates and the host binaries build on the host and the target crates for FW_TRIPLE."""
    return commands(log, ["cargo", "build", "--workspace", "--all-targets"],
                    *[platform_clippy_argv(t) for t in PLATFORM_TRIPLES],
                    fw_argv("cargo", "build", *fw_host_build_args(), "--all-targets"),
                    fw_argv("cargo", "build", *fw_target_args()))


# ---------------------------------------------------------------- statement 2

def tool_test_argvs():
    """One unittest discovery per directory of tools/ with tests: a test module may share its name with another's."""
    dirs = sorted({p.parent for p in (ROOT / "tools").rglob("test_*.py") if "testdata" not in p.parts})
    return [[sys.executable, "-B", "-m", "unittest", "discover", "-s", d, "-p", "test_*.py"] for d in dirs]


def fw_tests(log):
    """The property and compile tests of the firmware workspace's host crates, each class its test binary (`tests/<class>/`),
    run like the root's: once per class over every host crate together, so a class only one crate has passes, and a class
    that selects no test fails."""
    return joined(*(nextest_with_retry(log, fw_argv("cargo", "nextest", "run", *fw_host_args(), *extra, "-P", test_class,
                                                    "--no-tests=fail", "--no-fail-fast"), junit_report(test_class, ROOT / FW))
                    for test_class, extra in FW_CLASSES))


def tests(log, _paths):
    """Property, compile and tool tests, in both workspaces; the unit tests run once, under statement 4. The tool tests
    run whenever this statement runs: they read live files outside tools/ too, such as `crates/*/clippy.toml`. A property
    or compile test that hits its time limit gets one retry (nextest_with_retry), so the nextest configs are checked first
    (nextest_configs). Every part runs, whatever failed before it; the first failure is the detail."""
    configs = nextest_configs()
    props = nextest_with_retry(log, ["cargo", "nextest", "run", "--workspace", "--cargo-profile", "props", "-P", "props",
                                      "--no-tests=fail", "--no-fail-fast"], junit_report("props"))
    compiled = nextest_with_retry(log, ["cargo", "nextest", "run", "--workspace", "-P", "compile", "--no-tests=fail", "--no-fail-fast"],
                                  junit_report("compile"))
    return joined(configs, props, compiled, fw_tests(log), commands(log, *tool_test_argvs()))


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


def embench_verify(log):
    """All Embench kernels of benchmark S5 run on the CPU-only machine at the benchmark's workload size and pass their
    own verify_benchmark. The firmware build is the benchmark's (bench/build.py, cached by content)."""
    r = subprocess.run([sys.executable, "-I", ROOT / "bench/build.py"], cwd=ROOT, capture_output=True, text=True,
                       timeout=COMMAND_TIMEOUT)
    if r.returncode:
        return False, cgprofile.first_error_line(r.stderr) or f"bench/build.py: exit {r.returncode}", r.stderr
    ok, detail = commands(log, ["cargo", "build", "-q", "--profile", PROFILE, "-p", "sim-board-stm32u585", "--bin", "u585-cpu-only"])
    if not ok:
        return False, detail, ""
    failures = bench.verify_ours(r.stdout.strip().splitlines()[-1], TARGET / PROFILE / "u585-cpu-only",
                                 matrix.GROUPS["S5-embench"])
    lines = [f"{kernel}: {why}" for kernel, why in failures.items()]
    return not lines, first_failure(lines), "\n".join(lines) or f"{len(matrix.GROUPS['S5-embench'])} Embench kernels pass"


def l4_run(log):
    """The corpus images of l4.CASES run on their boards and meet what their manifests and examples require."""
    ok, detail = commands(log, ["cargo", "build", "-q", "--profile", PROFILE, "-p", "sim-board-stm32u585", "--bin", "u585-full",
                                "-p", "sim-board-armcm33", "--bin", "armcm33"])
    if not ok:
        return False, detail, ""
    failures, costs = l4.run_cases(TARGET / PROFILE, corpus_dirs(), l4.CASES)
    return not failures, first_failure(failures), "\n".join([*failures, *costs])


def firmware(log, _paths):
    """Build the corpus when this environment has none (up to 45 minutes, with network), then run the firmware."""
    if corpus_missing():
        ok, detail = commands(log, [sys.executable, "-I", ROOT / "corpus/build.py"])
        missing = corpus_missing()
        if not ok or missing:
            return False, f"corpus build failed: {detail or ', '.join(missing)}"
    return combine(checked(log, corpus_rejected()), checked(log, corpus_load()), checked(log, embench_verify(log)),
                   checked(log, l4_run(log)))


# ---------------------------------------------------------------- statement 4

def workspace_metadata():
    return json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1", "--no-deps"], cwd=ROOT,
                                     capture_output=True, text=True, check=True, timeout=120).stdout)


def worktree_tree():
    """The git tree id of the worktree as it is now (tracked and untracked, not ignored files), or None if git cannot
    say. Built in a temporary index: the real one is not touched."""
    with tempfile.TemporaryDirectory() as d:
        env = {**os.environ, "GIT_INDEX_FILE": str(pathlib.Path(d) / "index")}
        out = ""
        for args in (["read-tree", "HEAD"], ["add", "-A"], ["write-tree"]):
            code, out = change.git(ROOT, *args, env=env)
            if code != 0:
                return None
    return out.strip()


def tree_diff_paths(old, new):
    """The paths that differ between the git trees OLD and NEW, or None if git cannot say (an unknown tree)."""
    code, out = change.git(ROOT, "diff", "--name-only", "--no-renames", "-z", old, new)
    return None if code != 0 else change.nul_paths(out)


def stale_crates(built_tree, tree, crate_dirs, deps, diff=tree_diff_paths):
    """(full, crates): what of the instrumented artifacts, built from the worktree tree BUILT_TREE (None: unknown, as
    after an interrupted run), must be removed before measuring TREE: everything (full) when either tree is unknown,
    else the crates whose sources differ (all on a global file) and, on a changed manifest, its dependents, whose
    `-C metadata` hash changes. cargo-llvm-cov reports on every instrumented executable it finds, so one built from other
    sources would be counted (jit.rs 100 % -> 77.73 %, 2026-10-29)."""
    if built_tree is None or tree is None:
        return True, []
    changed = [] if built_tree == tree else diff(built_tree, tree)
    if changed is None:
        return True, []

    def owners(paths):
        if any(docs.matches_any(p, GLOBAL_PATHS) for p in paths):
            return set(crate_dirs)
        return {c for c, d in crate_dirs.items() if any(p.startswith(d + "/") for p in paths)}

    stale, grown = owners(changed), owners([p for p in changed if p.endswith("/Cargo.toml")])
    while more := {c for c, ds in deps.items() if ds & grown} - grown:
        grown |= more
    return False, sorted(stale | grown)


def proc_macro_users(md):
    """The workspace crates that depend on a workspace proc-macro crate. A proc macro is covered only while rustc
    expands it, so these crates are recompiled in every coverage run."""
    macros = {p["name"] for p in md["packages"] if any("proc-macro" in t["kind"] for t in p["targets"])}
    return sorted(p["name"] for p in md["packages"] if any(d["name"] in macros for d in p["dependencies"]))


def clean_argv(full, crates):
    """Remove the profile data of earlier runs (it would be merged into this run's counters) and the stale artifacts."""
    if full:
        return ["cargo", "llvm-cov", "clean", "--workspace"]
    clean = "cargo llvm-cov clean --profraw-only"
    if crates:
        clean += f" && cargo clean --target-dir {shlex.quote(str(TARGET / 'llvm-cov-target'))} " + " ".join(f"-p {c}" for c in crates)
    return ["sh", "-c", clean]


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


def coverage(log, _paths):
    """The unit tests of both workspaces under llvm-cov; every file of each report at 100 % regions, or its uncovered
    regions printed. A test that hits its time limit gets one retry (nextest_with_retry). Nothing runs on a nextest config
    that fails its check (nextest_configs)."""
    configs = nextest_configs()
    if not configs[0]:
        return configs
    return joined(root_coverage(log), fw_coverage(log))


def fw_coverage(log):
    """The unit tests of the firmware workspace's host crates together under llvm-cov: every host crate counts for
    coverage. Every run cleans the whole instrumented build of the workspace."""
    out, full_out = LOGS / "coverage-fw.json", LOGS / "coverage-fw-full.json"
    out.unlink(missing_ok=True)  # a run that writes no report must not pass on the report of an earlier one
    ok, note = combine(commands(log, fw_argv("cargo", "llvm-cov", "clean", "--workspace")),
                       nextest_with_retry(log, fw_argv("cargo", "llvm-cov", "nextest", *fw_host_args(), "--no-tests=fail",
                                                       "--no-fail-fast", "-E", crate_groups.unit_filter(ROOT, FW), "--json",
                                                       "--summary-only", "--output-path", out),
                                          junit_report("default", ROOT / FW)))
    if not ok:
        return False, note
    return coverage_verdict(log, out, ROOT / FW, fw_argv("cargo", "llvm-cov", "report", "--json", "--output-path", full_out),
                            note)


def root_coverage(log):
    """The unit tests of the root workspace under llvm-cov, with only the stale instrumented artifacts removed."""
    built_file, out = TARGET / "llvm-cov-target" / BUILT_TREE_FILE, LOGS / "coverage.json"
    out.unlink(missing_ok=True)  # a run that writes no report must not pass on the report of an earlier one
    built = built_file.read_text().strip() if built_file.exists() else None
    built_file.unlink(missing_ok=True)  # unknown until this run is over: an interrupted run leaves mixed artifacts
    md, tree = workspace_metadata(), worktree_tree()
    crate_dirs = {p["name"]: str(pathlib.Path(p["manifest_path"]).parent.relative_to(ROOT)) for p in md["packages"]}
    deps = {p["name"]: {d["name"] for d in p["dependencies"] if d["name"] in crate_dirs} for p in md["packages"]}
    full, stale = stale_crates(built, tree, crate_dirs, deps)
    clean = clean_argv(full, sorted({*proc_macro_users(md), *stale}))
    ok, note = combine(commands(log, clean),
                       nextest_with_retry(log, ["cargo", "llvm-cov", "nextest", "--workspace", "--no-clean", "--no-tests=fail",
                                                "--no-fail-fast", "-E", crate_groups.unit_filter(ROOT), "--json", "--summary-only", "--output-path", out],
                                          junit_report("default")))
    if not ok:
        return False, note
    if tree:
        built_file.write_text(tree + "\n")
    return coverage_verdict(log, out, ROOT, ["cargo", "llvm-cov", "report", "--json", "--output-path", LOGS / "coverage-full.json"],
                            note)


def coverage_verdict(log, out, root, report_argv, note):
    """(ok, detail) of the `cargo llvm-cov --json --summary-only` report OUT of the workspace at ROOT: it lists a file
    under ROOT, and every file at 100 % regions; else the files below and their uncovered regions (from the export that
    REPORT_ARGV writes to its `--output-path`), printed and logged, paths relative to the repository root."""
    if not out.exists():
        return False, "cargo llvm-cov wrote no coverage report"
    report = json.loads(out.read_text())
    if not tree_files(report, root):
        return False, f"coverage report has no file under {root}"
    below = below_full_coverage(report, ROOT)
    if not below:
        return True, note
    lines = []
    if not run(log, report_argv):
        export = json.loads(pathlib.Path(report_argv[report_argv.index("--output-path") + 1]).read_text())
        lines = [line.replace(f"{ROOT}/", "") for path in sorted(below) for line in uncovered(export, path)]
    report = [f"{path}: {c} of {n} regions" for path, (c, n) in sorted(below.items())] + lines
    say("\n".join(report) + "\n")
    with open(log, "a") as f:
        f.write("\n".join(report) + "\n")
    return False, f"{len(below)} files below 100 % regions: {min(below)}"


# ---------------------------------------------------------------- statement 5

def speed(log, _paths):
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


# ---------------------------------------------------------------- statement 6

def drift(log, argvs, outs, generator):
    """Run ARGVS, which regenerate OUTS in place; a change git shows in OUTS is a drift. The files stay in the tree."""
    ok, detail = commands(log, *argvs)
    if not ok:
        return False, detail
    status = git("status", "--porcelain", "--", *outs).splitlines()
    return not status, f"{len(status)} generated files differ ({generator}): {status[0].strip()}" if status else ""


def regs_drift(log):
    """Regenerate the register files as `./x regs` does."""
    script, outs = regsgen.regen_script(ROOT)
    return drift(log, [["bash", "-c", script]], outs, "./x regs")


# The generated test firmware: the generator assembles the `firmware.s` of each of FIRMWARE_DIRS with the pinned
# toolchain into the image (and its label addresses) of the `firmware.rs` beside it; `--check` compares, writing nothing.
FIRMWARE_GENERATOR = "crates/sim-machine/tests/firmware.py"
FIRMWARE_DIRS = ["crates/sim-machine/tests/machine", "crates/sim-machine/tests/model"]


def firmware_drift(log):
    """Check the test firmware of each of FIRMWARE_DIRS against its generator."""
    return commands(log, *[[sys.executable, "-I", "-B", ROOT / FIRMWARE_GENERATOR, "--check", ROOT / d]
                           for d in FIRMWARE_DIRS])


def generated(log, _paths):
    return combine(regs_drift(log), firmware_drift(log),
                   commands(log, [sys.executable, "-I", "-B", ROOT / "tools/docs/gen.py", "--check"]))


# ---------------------------------------------------------------- statements 7, 8, 10 and 11

def lints(log, _paths):
    """fmt and clippy in both workspaces (the firmware's target crates for FW_TRIPLE), the invariant scanner, and the
    users of the hidden seams."""
    return combine(commands(log, ["cargo", "fmt", "--all", "--check"],
                            ["cargo", "clippy", "--workspace", "--all-targets", "--", "-D", "warnings"],
                            fw_argv("cargo", "fmt", "--all", "--check"),
                            fw_argv("cargo", "clippy", *fw_host_build_args(), "--all-targets", "--", "-D", "warnings"),
                            fw_argv("cargo", "clippy", *fw_target_args(), "--all-targets", "--", "-D", "warnings")),
                   checked(log, invariants.check(ROOT)), checked(log, seams.check(ROOT)))


def layers(log, _paths):
    return commands(log, [sys.executable, "-I", ROOT / "tools/layers/check.py"])


def licenses(log, _paths):
    """cargo-deny in both workspaces, each with its deny.toml."""
    return commands(log, ["cargo", "deny", "check", "licenses", "bans"], fw_argv("cargo", "deny", "check", "licenses", "bans"))


def unused_deps(log, _paths):
    """cargo-machete reads every manifest below the root, the firmware workspace's included."""
    return commands(log, ["cargo", "machete", "--skip-target-dir"])


# ---------------------------------------------------------------- statements 9 and 12

def doc_examples(log, _paths):
    """The doc build, the doctests of both workspaces (in the firmware workspace those of its host crates), and the docs
    check."""
    return combine(checked(log, docs.doc_build_check(ROOT)),
                   commands(log, ["cargo", "test", "--workspace", "--doc"], fw_argv("cargo", "test", *fw_host_args(), "--doc")),
                   checked(log, docs.docs_check(str(ROOT), MAIN)))


def style(log, _paths):
    return checked(log, docs.vale_check(str(ROOT), docs.vale_files(str(ROOT))))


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


def summary_text(commit, clean, results):
    lines = [f"commit {commit}", f"tree {'clean' if clean else 'dirty'}"]
    for n, name, state, seconds, detail in results:
        if state.startswith("skipped"):
            lines.append(f"{n:>2} {name:<12} {state}")
        else:
            lines.append(f"{n:>2} {name:<12} {state:<7} {seconds:>6.0f} s  {' '.join(detail.split())}".rstrip())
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
    can't be made, and a full disk are one line on stderr, exit 1, before any check is asked and before a summary is
    written; a wrong argument also before the old summary is removed. A git command that fails after the checks is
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
        if (free := free_gb(TARGET)) < DISK_FLOOR:
            sys.exit(f"gate: disk too full: {free} GB free, a gate needs about {DISK_FLOOR} GB")
        commit, clean = git("rev-parse", "HEAD").strip(), is_clean()
        results = []
        for check in checks():
            results.append(outcome(check, args.tier, the_change))
            say(f"{results[-1][0]:>2} {results[-1][1]}: {results[-1][2]}\n")
        clean = clean and is_clean() and git("rev-parse", "HEAD").strip() == commit
    except (change.BaseError, change.GitError) as e:
        sys.exit(f"gate: {e}")
    text = summary_text(commit, clean, results)
    write_summary(text)
    say(text)
    return 1 if any(r[2] == "fail" for r in results) else 0


if __name__ == "__main__":
    sys.modules["gate"] = sys.modules[__name__]  # the check modules import gate: one module, not a second copy
    sys.exit(main(sys.argv[1:]))
