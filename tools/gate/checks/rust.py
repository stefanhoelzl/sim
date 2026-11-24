"""The Rust checks of the gate by tier (specs/planned/process-tooling/gate-tiers.md, "The checks by tier"): `build`
(statement 1: build, and type-check each workspace's platforms at the feature and milestone tiers), `tests` (2: the
property and compile tests), `coverage` (4: the unit tests under llvm-cov, 100 % regions), `lints` (7: fmt, clippy,
and the invariants scan over the whole tree), `layers` (8: the layer rules of the workspace data), `doctests` (9:
the tested crates' doctests, and the Markdown examples as the doctests of the workspace data's `doc-examples` crate),
`licenses` (10: licenses and duplicates), and `unused-deps` (11).

Each check covers every workspace with members (workspace.discover, workspace.load) and names no crate, triple, or
directory of its own: the host crates are the members outside `target-only`, which build for the workspace's
`target`; the tested crates are the members outside `coverage-exempt`; at the task tier the tests, the coverage run,
and the doctests select the tested crates the change touches (change.crates_of), the Markdown examples run only when
the change holds docs, and licenses and unused dependencies run only in a workspace whose manifests, lock, or
deny.toml changed. Every command is cargo from PATH, run in the workspace's directory with its manifest, building into
the workspace's target directory (workspace.target_dir); every command runs to its end, and the first failure is the
check's detail."""
import importlib.util, os, pathlib, tempfile

import change, gate, invariants, workspace

REPOSITORY = pathlib.Path(__file__).resolve().parents[3]  # the repository this module lies in
ROOT = REPOSITORY  # the repository checked; covers and run read it when they're called
LAYERS_CHECK = REPOSITORY / "tools/layers/check.py"  # the layer rules
# The worktree tree each workspace's instrumented build was made from, one file per workspace below ROOT: outside
# cargo's target directory, which the gate never creates (cargo writes CACHEDIR.TAG only into one it creates itself,
# and `cargo clean -p` refuses one without it).
BUILT_TREES = "target/gate-built-trees"
TEST_CLASSES = (("props", ["--cargo-profile", "props"]), ("compile", []))  # nextest profile, its extra arguments
DENY_WARNINGS = ["--", "-D", "warnings"]
JUNIT = "junit.xml"  # the JUnit report each nextest profile writes (nextest_configs)
NO_EXAMPLES = "no doc-examples crate"  # the skip of the Markdown examples where no workspace names their crate


# ---------------------------------------------------------------- workspaces and their crates

def workspaces():
    """Every workspace of ROOT that has members, by directory."""
    return [ws for ws in (workspace.load(ROOT, ws_dir) for ws_dir in workspace.discover(ROOT)) if ws.members]


def manifest(ws):
    """The path of the workspace's manifest relative to ROOT."""
    return workspace.rel(ws.dir, workspace.MANIFEST)


def target(ws):
    """The triple the target-only binaries of WS build for; a WorkspaceError naming the manifest when it has none."""
    if ws.target is None:
        raise workspace.WorkspaceError(f"{manifest(ws)}: target-only names {ws.target_only[0]}, but there is no target")
    return ws.target


def host_crates(ws):
    return [c for c in sorted(ws.members) if c not in ws.target_only]


def tested_crates(ws):
    return [c for c in sorted(ws.members) if c not in ws.coverage_exempt]


def platform_crates(ws):
    """The crates type-checked on the workspace's platforms: the host crates outside the layers' `harness_only`."""
    harness = set(ws.layers.get("rules", {}).get("harness_only", []))
    return [c for c in host_crates(ws) if c not in harness]


def selected(ws, tier, the_change):
    """The tested crates of WS a check of tests runs: those the change touches at the task tier, else all."""
    tested = tested_crates(ws)
    if tier != "task":
        return tested
    touched = set(change.crates_of(ws, the_change.paths))
    return [c for c in tested if c in touched]


def no_tests(ws, crates):
    """nextest's `--no-tests`: a run of every tested crate fails when it selects no test (an emptied filter); a run
    of some of them passes, since a touched crate may have no test of a class."""
    return "--no-tests=fail" if crates == tested_crates(ws) else "--no-tests=pass"


def setup_changed(ws, paths):
    """Whether PATHS hold the workspace's manifest, a member's, its lock, or its deny.toml."""
    files = {workspace.rel(ws.dir, f) for f in (workspace.MANIFEST, "Cargo.lock", "deny.toml")}
    files |= {workspace.rel(d, workspace.MANIFEST) for d in ws.members.values()}
    return any(p in files for p in paths)


# ---------------------------------------------------------------- running cargo

def packages(crates):
    """The cargo arguments that select CRATES."""
    return [a for c in crates for a in ("-p", c)]


def cargo(ws, command, *args):
    """The argv of `cargo COMMAND` (a list of words) on the workspace WS's manifest with ARGS."""
    return ["cargo", *command, "--manifest-path", str(ROOT / manifest(ws)), *args]


class Runner:
    """The commands of one workspace: run in its directory, building into workspace.target_dir."""

    def __init__(self, ws):
        self.cwd = ROOT / ws.dir
        self.env = {**os.environ, "CARGO_TARGET_DIR": str(workspace.target_dir(ROOT, ws.dir))}

    def commands(self, log, *argvs):
        return gate.commands(log, *argvs, env=self.env, cwd=self.cwd)

    def nextest(self, log, argv, junit):
        return gate.nextest_with_retry(log, argv, junit, env=self.env, cwd=self.cwd)


def each_workspace(parts, nothing):
    """The `covers` of a check whose parts in a workspace PARTS(ws, tier, change) gives, each a function of the log
    file that returns (ok, detail): Skip("no workspace") without a workspace, Skip(NOTHING) without a part, else a run
    spec that runs every part."""
    def covers(tier, the_change):
        wss = workspaces()
        if not wss:
            return change.Skip("no workspace")
        found = [part for ws in wss for part in parts(ws, tier, the_change)]
        if not found:
            return change.Skip(nothing)
        return lambda log: gate.combine(*(part(log) for part in found))
    return covers


def commands_part(ws, argvs):
    """A part that runs ARGVS in the workspace WS."""
    return lambda log: Runner(ws).commands(log, *argvs)


# ---------------------------------------------------------------- statement 1

def build_parts(ws, tier, _change):
    """The host crates on the host, the target-only ones for the target, and at the feature and milestone tiers a
    type-check per platform of the workspace."""
    argvs = []
    if host := host_crates(ws):
        argvs.append(cargo(ws, ["build"], *packages(host), "--all-targets"))
    if ws.target_only:
        argvs.append(cargo(ws, ["build"], "--target", target(ws), *packages(ws.target_only)))
    if tier != "task" and (crates := platform_crates(ws)):
        argvs += [cargo(ws, ["clippy"], "--target", triple, *packages(crates), "--lib", "--bins", *DENY_WARNINGS)
                  for triple in ws.platforms]
    return [commands_part(ws, argvs)] if argvs else []


# ---------------------------------------------------------------- statements 2, 4 and 9

def junit_report(ws, profile):
    """The JUnit report of the nextest profile of WS: under the workspace's own target/, also when it builds into
    another target directory (seen with nextest 0.9 and CARGO_TARGET_DIR)."""
    return ROOT / ws.dir / "target/nextest" / profile / JUNIT


def nextest_configs(ws):
    """(ok, the first error line) of the workspace's nextest config, as the gate uses it: every profile it runs writes
    its JUnit report where junit_report reads it, and each test class names its filter (workspace.unit_filter)."""
    try:
        profiles = workspace.nextest_profiles(ROOT, ws.dir)
        for profile in ("default", *workspace.TEST_CLASSES):
            junit = profiles.get(profile, {}).get("junit")
            if not isinstance(junit, dict) or junit.get("path") != JUNIT:
                return False, f'{workspace.nextest_config(ws.dir)}: [profile.{profile}] needs junit.path = "{JUNIT}"'
        workspace.unit_filter(ROOT, ws.dir)
    except workspace.WorkspaceError as e:
        return False, str(e)
    return True, ""


def tests_parts(ws, tier, the_change):
    """The property and compile tests of the selected crates, one nextest run per class; a test that hits its time
    limit gets one retry (gate.nextest_with_retry). The config is checked first, and every run runs whatever it says."""
    if not (crates := selected(ws, tier, the_change)):
        return []

    def run(log):
        runner = Runner(ws)
        return gate.combine(nextest_configs(ws), *(
            runner.nextest(log, cargo(ws, ["nextest", "run"], *packages(crates), *extra, "-P", test_class,
                                      no_tests(ws, crates), "--no-fail-fast"), junit_report(ws, test_class))
            for test_class, extra in TEST_CLASSES))
    return [run]


def worktree_tree():
    """The git tree id of ROOT's worktree as it is now (tracked and untracked, not ignored files), or None if git
    can't say. Built in a temporary index: the real one is not touched."""
    with tempfile.TemporaryDirectory() as d:
        env = {**os.environ, "GIT_INDEX_FILE": str(pathlib.Path(d) / "index")}
        out = ""
        for args in (["read-tree", "HEAD"], ["add", "-A"], ["write-tree"]):
            code, out = change.git(ROOT, *args, env=env)
            if code != 0:
                return None
    return out.strip()


def tree_diff_paths(old, new):
    """The paths that differ between the git trees OLD and NEW, or None if git can't say (an unknown tree)."""
    if old == new:
        return []
    code, out = change.git(ROOT, "diff-tree", "-r", "-z", "--name-only", "--no-renames", old, new)
    return None if code != 0 else change.nul_paths(out)


def proc_macro_users(ws):
    """The members that depend on a member proc-macro crate: a proc macro is covered only while rustc expands it, so
    these are compiled again in every coverage run."""
    macros = {name for name, d in ws.members.items()
              if workspace.read_toml(ROOT, workspace.rel(d, workspace.MANIFEST)).get("lib", {}).get("proc-macro")
              is True}
    return {name for name, deps in ws.deps.items() if deps & macros}


def built_tree_file(ws):
    return ROOT / BUILT_TREES / (f"{ws.dir.replace('/', '-')}.tree" if ws.dir else "root.tree")


def cleanup(ws, built, tree):
    """The commands that remove what of the workspace's instrumented build, made from the worktree tree BUILT (None:
    unknown, as on the first run or after an interrupted one), would count in a report of TREE: everything when either
    tree is unknown; else the profile data of earlier runs and the crates change.crates_of gives for the paths that
    differ, with the proc-macro users. cargo-llvm-cov reports on every instrumented executable it finds, so one built
    from other sources would be counted (jit.rs 100 % -> 77.73 %, 2026-10-29)."""
    paths = None if built is None or tree is None else tree_diff_paths(built, tree)
    if paths is None:
        return [cargo(ws, ["llvm-cov", "clean"], "--workspace")]
    argvs = [cargo(ws, ["llvm-cov", "clean"], "--profraw-only")]
    if stale := sorted(set(change.crates_of(ws, paths)) | proc_macro_users(ws)):
        target = workspace.target_dir(ROOT, ws.dir) / "llvm-cov-target"
        argvs.append(cargo(ws, ["clean"], "--target-dir", str(target), *packages(stale)))
    return argvs


def coverage_parts(ws, tier, the_change):
    """The unit tests of the selected crates under llvm-cov; each file of a selected crate in the report at 100 %
    regions. Nothing runs on a nextest config that fails its check (nextest_configs)."""
    if not (crates := selected(ws, tier, the_change)):
        return []
    return [lambda log: coverage(ws, crates, log)]


def coverage(ws, crates, log):
    configs = nextest_configs(ws)
    if not configs[0]:
        return configs
    name = ws.dir.replace("/", "-") or "root"
    out, full_out = (log.with_name(f"{log.stem}-{name}{suffix}.json") for suffix in ("", "-full"))
    out.unlink(missing_ok=True)  # a run that writes no report must not pass on the report of an earlier one
    record = built_tree_file(ws)
    built = record.read_text().strip() if record.exists() else None
    record.unlink(missing_ok=True)  # unknown until this run is over: an interrupted run leaves mixed artifacts
    tree, runner = worktree_tree(), Runner(ws)
    ok, note = gate.combine(
        runner.commands(log, *cleanup(ws, built, tree)),
        runner.nextest(log, cargo(ws, ["llvm-cov", "nextest"], *packages(crates), "--no-clean", no_tests(ws, crates),
                                  "--no-fail-fast", "-E", workspace.unit_filter(ROOT, ws.dir), "--json",
                                  "--summary-only", "--output-path", str(out)),
                       junit_report(ws, "default")))
    if not ok:
        return False, note
    if tree:
        record.parent.mkdir(parents=True, exist_ok=True)
        record.write_text(tree + "\n")
    return gate.coverage_verdict(log, out, ROOT, lambda path: change.owner(ws, path) in crates,
                                 cargo(ws, ["llvm-cov", "report"], "--json", "--output-path", str(full_out)), note,
                                 env=runner.env, cwd=runner.cwd)


def examples_due(tier, the_change):
    """Whether the Markdown examples run: at the task tier when the change holds docs, always at the other tiers."""
    return tier != "task" or bool(the_change.docs)


def doctests_parts(ws, tier, the_change):
    """`cargo test --doc` of the selected crates and, when the examples are due, of the workspace's `doc-examples`
    crate."""
    crates = set(selected(ws, tier, the_change))
    if ws.doc_examples is not None and examples_due(tier, the_change):
        crates.add(ws.doc_examples)
    return [commands_part(ws, [cargo(ws, ["test"], *packages(sorted(crates)), "--doc")])] if crates else []


def doctests_covers(tier, the_change):
    """The doctests of every workspace (doctests_parts). When the examples are due and no workspace names a
    `doc-examples` crate, a run says `skipped: no doc-examples crate` in its detail, and a check with nothing else to
    run skips for that reason."""
    due = examples_due(tier, the_change)
    missing = due and not any(ws.doc_examples is not None for ws in workspaces())
    spec = each_workspace(doctests_parts, NO_EXAMPLES if missing else "no touched crate with tests")(tier, the_change)
    if isinstance(spec, change.Skip) or not missing:
        return spec
    return lambda log: gate.combine(spec(log), (True, f"skipped: {NO_EXAMPLES}"))


# ---------------------------------------------------------------- statements 7 and 8

def lints_parts(ws, _tier, _change):
    """fmt, and clippy over the host crates and over the target-only ones for the target."""
    argvs = [cargo(ws, ["fmt"], "--all", "--check")]
    if host := host_crates(ws):
        argvs.append(cargo(ws, ["clippy"], *packages(host), "--all-targets", *DENY_WARNINGS))
    if ws.target_only:
        argvs.append(cargo(ws, ["clippy"], "--target", target(ws), *packages(ws.target_only), "--all-targets",
                           *DENY_WARNINGS))
    return [commands_part(ws, argvs)]


def lints_covers(tier, the_change):
    """Each workspace's fmt and clippy, and the invariants scan once over the whole tree (invariants.inputs reads its
    product code, manifests, and designs from the workspace data)."""
    spec = each_workspace(lints_parts, "no crate to lint")(tier, the_change)
    if isinstance(spec, change.Skip):
        return spec
    return lambda log: gate.combine(spec(log), gate.checked(log, invariants.check(ROOT)))


def layers_check():
    """tools/layers/check.py as a module."""
    spec = importlib.util.spec_from_file_location("layers_check", LAYERS_CHECK)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def layers_parts(ws, _tier, _change):
    """The workspace's layer rules against its members and their dependencies from the manifests; a workspace
    without layer rules passes with `skipped: no layers` in the detail."""
    where = manifest(ws)
    if not ws.layers:
        return [lambda _log: (True, f"{where}: skipped: no layers")]

    def run(log):
        errors = layers_check().violations(ws.layers, ws.members, workspace.edges(ROOT, ws), ROOT, where)
        with open(log, "a") as f:
            f.write("\n".join([*errors, f"{where}: {len(ws.members)} crates, {len(errors)} violations"]) + "\n")
        return not errors, gate.first_failure(errors)
    return [run]


# ---------------------------------------------------------------- statements 10 and 11

def setup_covers(command, needs=None):
    """The `covers` of a check that runs COMMAND(ws) in each workspace, at the task tier only in one whose manifests,
    lock, or deny.toml changed (setup_changed); NEEDS, a file of the workspace's directory, leaves out a workspace
    without it."""
    def covers(tier, the_change):
        wss = workspaces()
        if not wss:
            return change.Skip("no workspace")
        if tier == "task" and not (wss := [ws for ws in wss if setup_changed(ws, the_change.paths)]):
            return change.Skip("no manifest or lock changed")
        if needs and not (wss := [ws for ws in wss if (ROOT / ws.dir / needs).is_file()]):
            return change.Skip(f"no {needs}")
        return lambda log: gate.combine(*(Runner(ws).commands(log, command(ws)) for ws in wss))
    return covers


def deny(ws):
    return cargo(ws, ["deny"], "check", "licenses", "bans")


def machete(ws):
    """cargo-machete over the member directories only, so it reads no manifest of another workspace or of legacy/."""
    return ["cargo", "machete", "--skip-target-dir", *(str(ROOT / d) for d in sorted(ws.members.values()))]


CHECKS = [change.Check("build", 1, each_workspace(build_parts, "no crate to build")),
          change.Check("tests", 2, each_workspace(tests_parts, "no touched crate with tests")),
          change.Check("coverage", 4, each_workspace(coverage_parts, "no touched crate with tests")),
          change.Check("lints", 7, lints_covers),
          change.Check("layers", 8, each_workspace(layers_parts, "no crate to check")),
          change.Check("doctests", 9, doctests_covers),
          change.Check("licenses", 10, setup_covers(deny, needs="deny.toml")),
          change.Check("unused-deps", 11, setup_covers(machete))]
