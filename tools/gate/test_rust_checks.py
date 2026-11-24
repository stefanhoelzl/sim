"""Oracle tests of the Rust checks by tier (tools/gate/checks/rust.py), feature 3, task 4
(specs/planned/process-tooling/gate-tiers.md, "The checks by tier": build and type-check, unit tests and coverage,
property and compile tests, fmt, clippy, and the guideline lints, crate dependency rules, doctests, licenses and
duplicates, unused dependencies; "Other fixes").

The interface these tests fix, built against by the implementer:

`tools/gate/checks/rust.py`, a module of the registry (gate.checks):
- `ROOT`: a module global, the repository checked (a pathlib.Path); `covers` and `run` read it when they're called,
  and tests patch it.
- The triple the `target-only` binaries of a workspace build and lint for is the workspace data's `target` key
  (`[workspace.metadata.gate] target`, a string; task 3's schema); the module names no triple. A workspace with
  `target-only` binaries and no `target` is a one-line error naming its manifest (`fw/Cargo.toml: ...`): the check
  fails with it, by its detail or an exception (the frame fails a check whose `covers` or `run` raises).
- `CHECKS`: one `change.Check` per row, with today's names and statements: `build` 1 (build and type-check),
  `tests` 2 (property and compile tests), `coverage` 4 (unit tests and coverage), `lints` 7 (fmt, clippy, the
  guideline lints), `layers` 8 (crate dependency rules), `doctests` 9, `licenses` 10 (licenses and duplicates),
  `unused-deps` 11. Task 4 removes the statements these replace from checks/legacy_wrapped.py, so each name is
  registered exactly once in `gate.checks()`.
- Each check covers every workspace of `workspace.discover(ROOT)` that has members (`workspace.load(ROOT, ws_dir)`);
  its touched crates are `change.crates_of(ws, change.paths)`. With no such workspace every check returns
  `Skip("no workspace")` at every tier. A check that has nothing to run in any workspace returns a `Skip` with its
  reason; otherwise a run spec `run(log)` -> `(ok, detail)` that runs its commands in every covered workspace,
  each to its end, and fails with a nonempty detail when one failed. `covers` runs no command.
- The crates each check selects, per workspace ("host crates" are the members outside `target_only`, "tested
  crates" the members outside `coverage_exempt`, which have no tests and no doctests):
  - `build`: at every tier, the host crates on the host and the `target_only` crates with `--target <target>`;
    at the feature and milestone tiers also one type-check (`cargo check` or `cargo clippy`) per triple of the
    workspace's `platforms`, with `--target <triple>`; at the task tier no type-check;
  - `tests`: the tested crates among the touched ones at the task tier, all tested crates at the other tiers; one
    nextest run per test class, `-P props` and `-P compile`;
  - `coverage`: the unit tests (`cargo llvm-cov nextest`) of the tested crates among the touched ones at the task
    tier, all at the other tiers. Its verdict: every file of the report under a selected crate's directory at
    100 % regions; a file of an untouched crate (task tier) or of a `coverage_exempt` binary counts for nothing. A
    failure's detail names the first file below 100 % by its path relative to ROOT. The report is the JSON that
    `cargo llvm-cov` writes to its `--output-path` (`--json --summary-only`, as today);
  - `lints`: at every tier `cargo fmt` with `--check` per workspace, `cargo clippy` over the host crates and over the
    `target_only` crates with `--target <target>`, and the invariants scan (invariants.py) over the whole tree,
    its source directories, manifests, and docs taken from the workspace data (each workspace's member directories
    and manifests), not from fixed paths;
  - `layers`: at every tier, each workspace's `layers` data checked against its members and their dependencies from
    the manifests (tools/layers/check.py's rules: allowed edges, harness-only, `forbid(unsafe_code)`, `__private`);
    a workspace without `layers` data is not checked, and the detail holds `skipped: no layers` for it;
  - `doctests`: `cargo test --doc` of the tested crates among the touched ones at the task tier, all at the other
    tiers;
  - `licenses`: `cargo deny check licenses bans` in each workspace that has a `deny.toml`; at the task tier only in a
    workspace whose manifests (its `Cargo.toml` or a member's) or `Cargo.lock` changed. When no workspace has a
    `deny.toml` (of those the tier would cover), `Skip("no deny.toml")`;
  - `unused-deps`: `cargo machete` per workspace, run in its directory; at the task tier only in a workspace whose
    manifests or lock changed.
- Every command is a `cargo` subcommand run through the `cargo` found on PATH (the native settings, never the
  container or a systemd scope), in the workspace's directory as its working directory. Every one except
  `cargo machete` names the workspace's manifest with `--manifest-path`; every one that builds (`build`, `check`,
  `clippy`, `nextest`, `llvm-cov`, `test`, `clean`) builds below `ROOT/target/native`, by `--target-dir` or
  `CARGO_TARGET_DIR`. No check runs `cargo metadata`: members and dependencies come from `workspace.load`.
- The stale instrumented-build cleanup of `coverage`: a workspace's first coverage run cleans its whole instrumented
  build (a `clean` without `-p`); each later run cleans, with `-p`, exactly the crates `change.crates_of` gives for
  the paths that differ between the tree the instrumented build was made from and the worktree, and none when
  nothing differs.
- Every file a check writes lies below `ROOT/target` or next to the log file `run` is given.

The fixture testdata/rust-checks/ holds two workspaces, the root one (six crates; platforms, a binary outside coverage,
layer rules) and fw/ (a target, a target-only binary, a host binary, a host crate, a deny.toml). Each test copies it
into a temporary git repository and puts a fake `cargo` first on PATH, which records each call (its arguments, working
directory, and CARGO_TARGET_DIR), writes the coverage report the test chose to every `--output-path`, and exits 1
when its arguments hold the test's chosen word, else 0; nothing builds. Run with
`./x test-tools tools/gate/test_rust_checks.py`."""
import importlib.util, json, os, pathlib, shutil, subprocess, sys, tempfile, textwrap, unittest
from unittest import mock

import change

HERE = pathlib.Path(__file__).resolve().parent
MODULE = HERE / "checks/rust.py"
FIXTURE = HERE / "testdata/rust-checks"
NAMES = {"build": 1, "tests": 2, "coverage": 4, "lints": 7, "layers": 8, "doctests": 9, "licenses": 10,
         "unused-deps": 11}
TIERS = ("task", "feature", "milestone")
ROOT_CRATES = {"fx-core": "crates/fx-core", "fx-io": "crates/fx-io", "fx-app": "crates/fx-app",
               "fx-app-bench": "crates/fx-app/bench", "fx-tool": "crates/fx-tool", "fx-lone": "crates/fx-lone"}
FW_CRATES = {"fx-proto": "fw/fx-proto", "fx-probe": "fw/fx-probe", "fx-cli": "fw/fx-cli"}
ROOT_TESTED = set(ROOT_CRATES) - {"fx-tool"}  # outside coverage-exempt
FW_TESTED = {"fx-proto"}
PLATFORMS = ("x86_64-pc-windows-msvc", "aarch64-apple-darwin")  # the root workspace's
IO_TOUCHED = {"fx-io", "fx-app", "fx-app-bench"}  # crates_of a change to fx-io: it and its dependents
FW_TARGET = "thumbv8m.main-none-eabihf"  # fw's `target` in the fixture's data
BUILDING = {"build", "check", "clippy", "nextest", "llvm-cov", "test", "clean"}

FAKE_CARGO = """\
import json, os, pathlib, sys
args = sys.argv[1:]
with open(os.environ["FAKE_CARGO_LOG"], "a") as f:
    f.write(json.dumps({"argv": args, "cwd": os.getcwd(), "target_dir": os.environ.get("CARGO_TARGET_DIR")}) + "\\n")
reports = json.loads(pathlib.Path(os.environ["FAKE_CARGO_REPORTS"]).read_text())
for i, arg in enumerate(args):
    out = args[i + 1] if arg == "--output-path" and i + 1 < len(args) else arg[16:] if arg.startswith("--output-path=") else None
    if out:
        path = pathlib.Path(out)
        path = path if path.is_absolute() else pathlib.Path(os.getcwd()) / path
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(reports.get(str(pathlib.Path(os.getcwd()).resolve()), reports.get("*", {}))))
word = os.environ.get("FAKE_CARGO_FAIL_ON")
sys.exit(1 if word and word in args else 0)
"""


def git(cwd, *args):
    return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false", *args],
                          cwd=cwd, check=True, capture_output=True, text=True, timeout=60).stdout.strip()


def load_rust():
    """checks/rust.py as a module, imported from its path as gate.checks does."""
    spec = importlib.util.spec_from_file_location("gate_checks_rust", MODULE)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def values(argv, *flags):
    """The values of FLAGS in ARGV, given as `--flag value` or `--flag=value`."""
    out = []
    for i, arg in enumerate(argv):
        for flag in flags:
            if arg == flag and i + 1 < len(argv):
                out.append(argv[i + 1])
            elif flag.startswith("--") and arg.startswith(flag + "="):
                out.append(arg[len(flag) + 1:])
    return out


def subcommand(argv):
    return next((a for a in argv if not a.startswith("-")), "")


def report(root, regions):
    """An llvm-cov JSON export with summary: REGIONS maps a path relative to ROOT to (covered, count)."""
    files = [{"filename": str(root / path), "summary": {"regions": {"count": n, "covered": c, "notcovered": n - c,
                                                                    "percent": 100.0 * c / n}}}
             for path, (c, n) in regions.items()]
    return {"type": "llvm.coverage.json.export", "version": "2.0.1", "data": [{"files": files, "functions": []}]}


def full(crates):
    """A report with each of CRATES' src/lib.rs at 100 % regions."""
    return {path + "/src/lib.rs": (4, 4) for path in crates.values()}


class RustChecks(unittest.TestCase):
    """A temporary git repository holding a copy of the fixture, committed once (self.base), checks/rust.py with its ROOT
    there, and the fake cargo first on PATH."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = pathlib.Path(tmp.name).resolve()
        self.root = self.tmp / "repo"
        shutil.copytree(FIXTURE, self.root)
        git(self.root, "init", "-q", "-b", "main")
        self.commit("base")
        self.base = git(self.root, "rev-parse", "HEAD")
        bin_dir, self.logs = self.tmp / "bin", self.tmp / "logs"
        bin_dir.mkdir()
        self.logs.mkdir()
        cargo = bin_dir / "cargo"
        cargo.write_text(f"#!{sys.executable} -I\n{FAKE_CARGO}")
        cargo.chmod(0o755)
        self.record, self.reports = self.tmp / "cargo.jsonl", self.tmp / "reports.json"
        self.set_reports({"*": report(self.root, {})})
        env = mock.patch.dict(os.environ, {"PATH": f"{bin_dir}{os.pathsep}{os.environ.get('PATH', '')}",
                                           "FAKE_CARGO_LOG": str(self.record), "FAKE_CARGO_REPORTS": str(self.reports)})
        env.start()
        self.addCleanup(env.stop)
        os.environ.pop("FAKE_CARGO_FAIL_ON", None)
        os.environ.pop("CARGO_TARGET_DIR", None)
        self.rust = load_rust()
        root = mock.patch.object(self.rust, "ROOT", self.root)
        root.start()
        self.addCleanup(root.stop)
        self.set_reports({str(self.root): report(self.root, full(ROOT_CRATES)),
                          str(self.root / "fw"): report(self.root, full(FW_CRATES))})

    # ------------------------------------------------------------ fixture helpers

    def commit(self, message):
        git(self.root, "add", "-A")
        git(self.root, "commit", "-q", "--allow-empty", "-m", message)

    def write(self, path, text):
        (self.root / path).parent.mkdir(parents=True, exist_ok=True)
        (self.root / path).write_text(text)

    def set_reports(self, reports):
        self.reports.write_text(json.dumps(reports))

    def check(self, name):
        found = [c for c in self.rust.CHECKS if c.name == name]
        self.assertEqual(len(found), 1, f"one check named {name}")
        return found[0]

    def change(self, *paths):
        paths = tuple(sorted(paths))
        return change.Change(base=self.base, paths=paths, docs=tuple(p for p in paths if p.endswith(".md")), plans=())

    def covers(self, name, tier, *paths):
        return self.check(name).covers(tier, self.change(*paths))

    def run_check(self, name, tier, *paths):
        """(ok, detail) of the check NAME at TIER on a change of PATHS; the calls of the fake cargo are self.calls()."""
        spec = self.covers(name, tier, *paths)
        self.assertNotIsInstance(spec, change.Skip, f"{name} at {tier} skipped: {getattr(spec, 'reason', '')}")
        self.record.unlink(missing_ok=True)
        return spec(self.logs / f"{NAMES[name]:02}-{name}.log")

    def passes(self, name, tier, *paths):
        ok, detail = self.run_check(name, tier, *paths)
        self.assertTrue(ok, detail)

    def skips(self, name, tier, *paths):
        spec = self.covers(name, tier, *paths)
        self.assertIsInstance(spec, change.Skip)
        self.assertTrue(spec.reason)
        return spec.reason

    def calls(self, ws_dir=None, sub=None):
        """The fake cargo's calls, those in the workspace directory WS_DIR ("" for the root) and of subcommand SUB."""
        calls = [json.loads(line) for line in self.record.read_text().splitlines()] if self.record.exists() else []
        if ws_dir is not None:
            calls = [c for c in calls if pathlib.Path(c["cwd"]).resolve() == (self.root / ws_dir).resolve()]
        return [c for c in calls if sub is None or subcommand(c["argv"]) == sub]

    def selected(self, call, members):
        """The crates of MEMBERS the call selects: `--workspace` (or `--all`) less `--exclude`, else its `-p`s."""
        argv = call["argv"]
        if "--workspace" in argv or "--all" in argv:
            return set(members) - set(values(argv, "--exclude"))
        return set(values(argv, "-p", "--package"))

    def union(self, calls, members):
        return set().union(*(self.selected(c, members) for c in calls))

    @staticmethod
    def targets(call):
        return values(call["argv"], "--target")


class RegistryTest(RustChecks):
    def test_one_check_per_row_with_todays_names_and_statements(self):
        self.assertEqual({c.name: c.statement for c in self.rust.CHECKS}, NAMES)
        for check in self.rust.CHECKS:
            self.assertIsInstance(check, change.Check)

    def test_no_workspace_skips_every_check_at_every_tier(self):
        """The root until CoreMark: a workspace without members; and a tree with no workspace at all."""
        for manifest in ("[workspace]\nmembers = []\n", None):
            shutil.rmtree(self.root / "crates")
            shutil.rmtree(self.root / "fw")
            if manifest is None:
                (self.root / "Cargo.toml").unlink()
            else:
                self.write("Cargo.toml", manifest)
            for name in NAMES:
                for tier in TIERS:
                    with self.subTest(manifest=manifest, check=name, tier=tier):
                        spec = self.covers(name, tier, "Cargo.toml")
                        self.assertEqual(spec, change.Skip("no workspace"))
            shutil.rmtree(self.root)
            shutil.copytree(FIXTURE, self.root)

    def test_each_rust_check_is_registered_once(self):
        import gate
        names = [c.name for c in gate.checks()]
        for name, statement in NAMES.items():
            with self.subTest(check=name):
                self.assertEqual(names.count(name), 1)
                self.assertEqual([c.statement for c in gate.checks() if c.name == name], [statement])

    def test_native_settings_workspace_directory_manifest_path_and_target_native(self):
        for name in NAMES:
            self.passes(name, "milestone", "Cargo.toml", "fw/Cargo.toml")
            calls = self.calls()
            self.assertTrue(calls or name == "layers", f"{name} ran no cargo")
            for call in calls:
                with self.subTest(check=name, argv=call["argv"]):
                    cwd = pathlib.Path(call["cwd"]).resolve()
                    self.assertIn(cwd, (self.root, self.root / "fw"))
                    if subcommand(call["argv"]) != "machete":
                        manifests = values(call["argv"], "--manifest-path")
                        self.assertEqual([(cwd / m).resolve() for m in manifests], [cwd / "Cargo.toml"])
                    if subcommand(call["argv"]) in BUILDING:
                        target_dir = (values(call["argv"], "--target-dir") or [call["target_dir"]])[-1]
                        self.assertTrue(target_dir, "no target directory")
                        self.assertTrue((cwd / target_dir).resolve().is_relative_to(self.root / "target/native"),
                                        target_dir)
                    self.assertNotEqual(subcommand(call["argv"]), "metadata")

    def test_a_failing_cargo_command_fails_its_check_with_a_detail(self):
        for name, word in (("lints", "fmt"), ("tests", "nextest"), ("build", "build")):
            with self.subTest(check=name):
                os.environ["FAKE_CARGO_FAIL_ON"] = word
                ok, detail = self.run_check(name, "feature", "crates/fx-io/src/lib.rs")
                self.assertFalse(ok)
                self.assertTrue(detail)
        os.environ["FAKE_CARGO_FAIL_ON"] = "fmt"
        self.passes("build", "feature", "crates/fx-io/src/lib.rs")


class BuildTest(RustChecks):
    def test_task_builds_all_crates_and_type_checks_nothing(self):
        self.passes("build", "task", "crates/fx-lone/src/lib.rs")
        host = [c for c in self.calls("", "build") if not self.targets(c)]
        self.assertEqual(self.union(host, ROOT_CRATES), set(ROOT_CRATES))
        fw_host = [c for c in self.calls("fw", "build") if not self.targets(c)]
        self.assertEqual(self.union(fw_host, FW_CRATES), {"fx-proto", "fx-cli"})
        fw_target = [c for c in self.calls("fw", "build") if self.targets(c) == [FW_TARGET]]
        self.assertEqual(self.union(fw_target, FW_CRATES), {"fx-probe"})
        self.assertFalse([c for c in self.calls() if set(self.targets(c)) & set(PLATFORMS)])

    def test_feature_and_milestone_type_check_each_workspaces_platforms(self):
        for tier in ("feature", "milestone"):
            with self.subTest(tier=tier):
                self.passes("build", tier, "crates/fx-lone/src/lib.rs")
                for triple in PLATFORMS:
                    checks = [c for c in self.calls("") if self.targets(c) == [triple]]
                    self.assertTrue(checks, f"no type-check for {triple}")
                    self.assertTrue(all(subcommand(c["argv"]) in ("check", "clippy") for c in checks))
                self.assertFalse([c for c in self.calls("fw") if set(self.targets(c)) & set(PLATFORMS)])


    def test_target_only_binaries_without_a_target_are_an_error_naming_the_manifest(self):
        manifest = self.root / "fw/Cargo.toml"
        text = manifest.read_text()
        self.assertIn(f'target = "{FW_TARGET}"\n', text)
        manifest.write_text(text.replace(f'target = "{FW_TARGET}"\n', ""))
        try:
            spec = self.covers("build", "task", "fw/fx-proto/src/lib.rs")
            self.assertNotIsInstance(spec, change.Skip)
            self.record.unlink(missing_ok=True)
            ok, detail = spec(self.logs / "01-build.log")
        except Exception as e:  # noqa: BLE001  (the frame fails a check whose covers or run raises)
            ok, detail = False, str(e)
        self.assertFalse(ok)
        self.assertEqual(len(detail.splitlines()), 1, detail)
        self.assertIn("fw/Cargo.toml", detail)


class TestsTest(RustChecks):
    def classes(self, ws_dir, members):
        runs = self.calls(ws_dir, "nextest")
        return {profile: self.union([c for c in runs if values(c["argv"], "-P", "--profile") == [profile]], members)
                for profile in ("props", "compile")}

    def test_task_runs_both_classes_of_the_touched_crates(self):
        self.passes("tests", "task", "crates/fx-io/src/lib.rs")
        self.assertEqual(self.classes("", ROOT_CRATES), {"props": IO_TOUCHED, "compile": IO_TOUCHED})
        self.assertFalse(self.calls("fw"))

    def test_feature_runs_every_tested_crate_of_every_workspace(self):
        self.passes("tests", "feature", "crates/fx-io/src/lib.rs")
        self.assertEqual(self.classes("", ROOT_CRATES), {"props": ROOT_TESTED, "compile": ROOT_TESTED})
        self.assertEqual(self.classes("fw", FW_CRATES), {"props": FW_TESTED, "compile": FW_TESTED})

    def test_task_without_a_touched_crate_skips_tests_coverage_and_doctests(self):
        for name in ("tests", "coverage", "doctests"):
            with self.subTest(check=name):
                self.skips(name, "task", "docs/guide.md", "tools/gate/gate.py")


class CoverageTest(RustChecks):
    def coverage_runs(self, ws_dir, members):
        return self.union([c for c in self.calls(ws_dir, "llvm-cov") if "nextest" in c["argv"]], members)

    def test_task_runs_the_unit_tests_of_the_touched_crates(self):
        self.passes("coverage", "task", "crates/fx-io/src/lib.rs")
        self.assertEqual(self.coverage_runs("", ROOT_CRATES), IO_TOUCHED)
        self.assertFalse([c for c in self.calls("fw") if "nextest" in c["argv"]])

    def test_task_verdict_counts_only_the_touched_crates_files(self):
        regions = full(ROOT_CRATES) | {"crates/fx-lone/src/lib.rs": (2, 4)}
        self.set_reports({str(self.root): report(self.root, regions),
                          str(self.root / "fw"): report(self.root, full(FW_CRATES))})
        self.passes("coverage", "task", "crates/fx-io/src/lib.rs")
        ok, detail = self.run_check("coverage", "feature", "crates/fx-io/src/lib.rs")
        self.assertFalse(ok)
        self.assertIn("crates/fx-lone/src/lib.rs", detail)
        ok, detail = self.run_check("coverage", "task", "crates/fx-lone/src/lib.rs")
        self.assertFalse(ok)
        self.assertIn("crates/fx-lone/src/lib.rs", detail)

    def test_coverage_exempt_binaries_are_outside_the_verdict(self):
        regions = full(ROOT_CRATES) | {"crates/fx-tool/src/lib.rs": (0, 4)}
        fw_regions = full(FW_CRATES) | {"fw/fx-cli/src/lib.rs": (1, 4), "fw/fx-probe/src/lib.rs": (0, 4)}
        self.set_reports({str(self.root): report(self.root, regions), str(self.root / "fw"): report(self.root, fw_regions)})
        self.passes("coverage", "milestone", "crates/fx-tool/src/lib.rs")
        self.assertEqual(self.coverage_runs("", ROOT_CRATES), ROOT_TESTED)
        self.assertEqual(self.coverage_runs("fw", FW_CRATES), FW_TESTED)

    def cleaned(self, ws_dir):
        """(whole, crates) of the cleans of the workspace's last run: whether one cleaned everything, and the crates
        the others cleaned by `-p`."""
        cleans = [c for c in self.calls(ws_dir) if "clean" in c["argv"] and "--profraw-only" not in c["argv"]]
        whole = any(not values(c["argv"], "-p", "--package") for c in cleans)
        return whole, set().union(*(values(c["argv"], "-p", "--package") for c in cleans))

    def test_stale_instrumented_builds_are_cleaned_by_crates_of_the_built_tree_against_the_worktree(self):
        self.passes("coverage", "milestone", "Cargo.toml")
        self.assertEqual(self.cleaned("")[0], True, "the first run cleans the whole instrumented build")
        self.passes("coverage", "milestone", "Cargo.toml")
        self.assertEqual(self.cleaned(""), (False, set()), "nothing differs, nothing is cleaned")
        self.write("crates/fx-io/src/lib.rs", "#![forbid(unsafe_code)]\n//! Changed.\n")
        self.passes("coverage", "milestone", "Cargo.toml")
        self.assertEqual(self.cleaned(""), (False, IO_TOUCHED))
        self.assertEqual(self.cleaned("fw")[1], set())


class LintsTest(RustChecks):
    def test_every_tier_runs_fmt_and_clippy_over_all_crates_and_the_scan(self):
        self.passes("lints", "task", "docs/guide.md")
        for ws_dir in ("", "fw"):
            fmt = self.calls(ws_dir, "fmt")
            self.assertTrue(fmt and all("--check" in c["argv"] for c in fmt), ws_dir)
        root_clippy = [c for c in self.calls("", "clippy") if not self.targets(c)]
        self.assertEqual(self.union(root_clippy, ROOT_CRATES), set(ROOT_CRATES))
        fw_host = [c for c in self.calls("fw", "clippy") if not self.targets(c)]
        self.assertEqual(self.union(fw_host, FW_CRATES), {"fx-proto", "fx-cli"})
        fw_target = [c for c in self.calls("fw", "clippy") if self.targets(c) == [FW_TARGET]]
        self.assertEqual(self.union(fw_target, FW_CRATES), {"fx-probe"})

    def test_the_invariants_scan_reads_the_whole_tree_by_the_workspace_data(self):
        """A finding in fw/, a workspace outside crates/ and hardware/fw/, fails a change that touches no crate."""
        self.write("fw/fx-proto/src/lib.rs", textwrap.dedent("""\
            #![forbid(unsafe_code)]
            //! The fixture crate fx-proto.

            #[cfg(debug_assertions)]
            /// One.
            pub fn one() -> u32 {
                1
            }
            """))
        ok, detail = self.run_check("lints", "task", "docs/guide.md")
        self.assertFalse(ok)
        self.assertIn("fw/fx-proto/src/lib.rs", detail)


class LayersTest(RustChecks):
    def test_each_workspace_with_layer_rules_is_checked_at_every_tier(self):
        for tier in TIERS:
            with self.subTest(tier=tier):
                ok, detail = self.run_check("layers", tier, "fw/fx-proto/src/lib.rs")
                self.assertTrue(ok, detail)
                self.assertIn("skipped: no layers", detail, "fw has no layer rules")

    def test_an_edge_the_workspace_data_doesnt_allow_fails(self):
        self.write("crates/fx-lone/Cargo.toml", textwrap.dedent("""\
            [package]
            name = "fx-lone"
            version.workspace = true
            edition.workspace = true

            [dependencies]
            fx-core = { workspace = true }
            """))
        ok, detail = self.run_check("layers", "task", "docs/guide.md")
        self.assertFalse(ok)
        self.assertIn("fx-lone", detail)


class DoctestsTest(RustChecks):
    def doctests(self, ws_dir, members):
        return self.union([c for c in self.calls(ws_dir, "test") if "--doc" in c["argv"]], members)

    def test_task_runs_the_touched_crates_doctests(self):
        self.passes("doctests", "task", "crates/fx-io/src/lib.rs")
        self.assertEqual(self.doctests("", ROOT_CRATES), IO_TOUCHED)
        self.assertFalse(self.calls("fw"))

    def test_feature_runs_every_tested_crates_doctests(self):
        self.passes("doctests", "feature", "crates/fx-io/src/lib.rs")
        self.assertEqual(self.doctests("", ROOT_CRATES), ROOT_TESTED)
        self.assertEqual(self.doctests("fw", FW_CRATES), FW_TESTED)


class DependencyChecksTest(RustChecks):
    def test_task_without_a_manifest_or_lock_change_skips_both(self):
        for name in ("licenses", "unused-deps"):
            with self.subTest(check=name):
                self.skips(name, "task", "crates/fx-io/src/lib.rs", "fw/fx-proto/src/lib.rs")

    def test_task_runs_both_in_the_workspace_whose_lock_changed(self):
        self.passes("licenses", "task", "fw/Cargo.lock")
        deny = self.calls("fw", "deny")
        self.assertTrue(deny)
        self.assertTrue(all({"check", "licenses", "bans"} <= set(c["argv"]) for c in deny))
        self.assertFalse(self.calls(""))
        self.passes("unused-deps", "task", "fw/Cargo.lock")
        self.assertTrue(self.calls("fw", "machete"))
        self.assertFalse(self.calls(""))

    def test_a_member_manifest_counts_and_no_deny_toml_skips_licenses(self):
        self.assertEqual(self.covers("licenses", "task", "crates/fx-io/Cargo.toml"), change.Skip("no deny.toml"))
        self.passes("unused-deps", "task", "crates/fx-io/Cargo.toml")
        self.assertTrue(self.calls("", "machete"))
        self.assertFalse(self.calls("fw"))

    def test_feature_and_milestone_run_in_every_workspace(self):
        for tier in ("feature", "milestone"):
            with self.subTest(tier=tier):
                self.passes("licenses", tier, "crates/fx-io/src/lib.rs")
                self.assertTrue(self.calls("fw", "deny"))
                self.assertFalse(self.calls(""), "the root workspace has no deny.toml")
                self.passes("unused-deps", tier, "crates/fx-io/src/lib.rs")
                self.assertTrue(self.calls("", "machete"))
                self.assertTrue(self.calls("fw", "machete"))

    def test_no_workspace_with_a_deny_toml_skips_licenses(self):
        (self.root / "fw/deny.toml").unlink()
        self.assertEqual(self.covers("licenses", "milestone", "Cargo.toml"), change.Skip("no deny.toml"))


if __name__ == "__main__":
    unittest.main()
