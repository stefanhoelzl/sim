"""The Cargo workspaces the gate covers and their data (specs/planned/process-tooling/gate-tiers.md, "Concepts":
Workspace, Workspace data).

`discover(root)` finds every workspace under ROOT; `load(root, ws_dir)` reads one from the working tree, uncommitted
edits included: its members and their dependencies from the manifests (no `cargo metadata`), and its
`[workspace.metadata.gate]`. `allow_list_changes(root, ws_dir, base)` lists what a change adds to or removes from the
allow-lists of that data (`coverage-exempt` and the cases with `boot`) since the commit BASE, for the gate's summary.
The nextest config of a workspace, `.config/nextest.toml` in its directory, names its test classes; `unit_filter`
selects the unit tests from it. Every error is a WorkspaceError of one line, `<path relative to ROOT>: <reason>`.
Standard library only."""
import dataclasses, os, pathlib, posixpath, tomllib

import change

MANIFEST = "Cargo.toml"
LEFT_OUT = {"testdata", "target", ".git"}  # directories discover skips at any depth; and ROOT's legacy/
DEP_TABLES = ("dependencies", "dev-dependencies", "build-dependencies")
CASE_KINDS = ("load", "verify", "l4")
NEXTEST_CONFIG = ".config/nextest.toml"  # in the directory of each workspace
TEST_CLASSES = ("props", "compile")  # the nextest profiles whose filters select a test class; the unit tests are the rest
TARGET_DIR = "target/native"  # below a tree's root: the gate's target directories (target_dir)


class WorkspaceError(Exception):
    """Malformed workspace data, a manifest, or a nextest config: one line that names the file at fault."""


@dataclasses.dataclass(frozen=True)
class Workspace:
    """One workspace: its directory relative to the root ("" for the root), {member: manifest directory relative to
    the root}, {member: the members it depends on}, and its gate data (`load`)."""
    dir: str
    members: dict
    deps: dict
    platforms: list
    target: str | None
    target_only: list
    coverage_exempt: list
    layers: dict
    mutant_groups: dict
    perf_runners: dict
    boards: dict
    generators: dict
    doc_examples: str | None
    inputs: dict


def rel(*parts):
    """The POSIX path of PARTS relative to the root, without a leading "./"."""
    return posixpath.normpath(posixpath.join(*parts)) if any(parts) else ""


def target_dir(root, ws_dir):
    """The target directory of the gate's builds of the workspace in the directory WS_DIR of the tree ROOT (the checks
    and the perf runners alike): TARGET_DIR for the root workspace, the one the root `.cargo/config.toml` names, and
    `TARGET_DIR/workspace/<WS_DIR>` for another."""
    return pathlib.Path(root, TARGET_DIR, "workspace", ws_dir) if ws_dir else pathlib.Path(root, TARGET_DIR)


def parse_toml(text, path):
    try:
        return tomllib.loads(text)
    except tomllib.TOMLDecodeError as e:
        raise WorkspaceError(f"{path}: {' '.join(str(e).split())}") from None


def read_toml(root, path):
    """The table of the TOML file PATH, relative to ROOT."""
    try:
        text = (pathlib.Path(root) / path).read_text(encoding="utf-8")
    except OSError as e:
        raise WorkspaceError(f"{path}: {e.strerror}") from None
    except UnicodeDecodeError:
        raise WorkspaceError(f"{path}: not UTF-8") from None
    return parse_toml(text, path)


def discover(root):
    """The directory, relative to ROOT ("" for ROOT), of every `Cargo.toml` under ROOT with a `workspace` table, sorted;
    ROOT's `legacy/` and every directory in LEFT_OUT are left out."""
    root, found = pathlib.Path(root), []
    for here, dirs, files in os.walk(root):
        top = pathlib.Path(here) == root
        dirs[:] = sorted(d for d in dirs if d not in LEFT_OUT and not (top and d == "legacy"))
        if MANIFEST in files:
            ws_dir = pathlib.Path(here).relative_to(root).as_posix()
            ws_dir = "" if ws_dir == "." else ws_dir
            if "workspace" in read_toml(root, rel(ws_dir, MANIFEST)):
                found.append(ws_dir)
    return sorted(found)


# ---------------------------------------------------------------- typed values

class Table:
    """A table of a manifest, its messages prefixed by PREFIX (the manifest's path) and named WHERE, its dotted key ("" for
    the manifest itself); each accessor checks the type of its value."""

    def __init__(self, value, prefix, where=""):
        self.value, self.prefix, self.where = value, prefix, where
        if not isinstance(value, dict):
            self.fail("must be a table")

    def fail(self, reason):
        raise WorkspaceError(f"{self.prefix}: {self.where}: {reason}" if self.where else f"{self.prefix}: {reason}")

    def key(self, key):
        return f"{self.where}.{key}" if self.where else key

    def keys_in(self, known):
        if unknown := sorted(set(self.value) - set(known)):
            self.fail(f"unknown key {unknown[0]}")

    def table(self, key):
        return Table(self.value.get(key, {}), self.prefix, self.key(key))

    def strings(self, key, required=False):
        if key not in self.value and required:
            self.fail(f"missing {key}")
        value = self.value.get(key, [])
        if not isinstance(value, list) or not all(isinstance(v, str) for v in value):
            self.fail(f"{key} must be a list of strings")
        return list(value)

    def items(self):
        """(key, Table) of each value, which must be a table."""
        return [(k, Table(v, self.prefix, self.key(k))) for k, v in self.value.items()]


# ---------------------------------------------------------------- members and dependencies

def workspace_manifest(root, ws_dir):
    """(path relative to ROOT, table) of the manifest of the workspace in the directory WS_DIR."""
    path = rel(ws_dir, MANIFEST)
    table = read_toml(root, path)
    if "workspace" not in table:
        raise WorkspaceError(f"{path}: no [workspace] table")
    return path, table


def read_members(root, ws_dir, path, table):
    """{package name: manifest directory} and {package name: (its manifest's path, its table)} of the explicit members
    of the workspace in WS_DIR, whose manifest TABLE is at PATH."""
    dirs, manifests = {}, {}
    for member in Table(table, path).table("workspace").strings("members"):
        member_dir = rel(ws_dir, member)
        member_path = rel(member_dir, MANIFEST)
        table = read_toml(root, member_path)
        package = table.get("package")
        if not isinstance(package, dict) or not isinstance(package.get("name"), str):
            raise WorkspaceError(f"{member_path}: no [package] name")
        dirs[package["name"]], manifests[package["name"]] = member_dir, (member_path, table)
    return dirs, manifests


def dep_tables(manifest):
    """(the table's name in DEP_TABLES, Table) of each dependency table of the member's MANIFEST (a Table): plain and
    under each `target.<cfg>`."""
    out = [(name, manifest.table(name)) for name in DEP_TABLES]
    for _, target in manifest.table("target").items():
        out += [(name, target.table(name)) for name in DEP_TABLES]
    return out


def member_edges(name, path, table, members):
    """(member, the table's name in DEP_TABLES) of each dependency of the member NAME (its manifest TABLE at PATH) on
    another member, by key or by `package` when renamed."""
    edges = set()
    for kind, deps_table in dep_tables(Table(table, path)):
        for key, spec in deps_table.value.items():
            package = spec.get("package", key) if isinstance(spec, dict) else key
            if package in members and package != name:
                edges.add((package, kind))
    return edges


def member_deps(name, path, table, members):
    """The members the member NAME (its manifest TABLE at PATH) depends on, of any kind."""
    return {package for package, _ in member_edges(name, path, table, members)}


def edges(root, ws):
    """{member: the set of its member_edges} of the Workspace WS in the working tree ROOT, from the manifests."""
    out = {}
    for name, member_dir in ws.members.items():
        path = rel(member_dir, MANIFEST)
        out[name] = member_edges(name, path, read_toml(root, path), ws.members)
    return out


# ---------------------------------------------------------------- the gate data

GATE_KEYS = ("platforms", "target", "target-only", "coverage-exempt", "layers", "mutant-groups", "perf-runners",
             "boards", "generators", "doc-examples", "inputs")


def gate_table(table, path):
    """`[workspace.metadata.gate]` of a workspace manifest's TABLE at PATH, checked for unknown keys."""
    gate = Table(table, path).table("workspace").table("metadata").table("gate")
    gate.keys_in(GATE_KEYS)
    return gate


def mutant_groups(gate):
    out = {}
    for name, group in gate.table("mutant-groups").items():
        group.keys_in(("crates", "test-packages"))
        out[name] = {"crates": group.strings("crates", required=True),
                     "test_packages": group.strings("test-packages", required=True)}
    return out


def perf_runners(gate):
    return {name: {**runner.value, "crates": runner.strings("crates", required=True)}
            for name, runner in gate.table("perf-runners").items()}


def boards(gate):
    """{board: {"cases": {case: its table}}}, a case's `boot` False when absent."""
    out = {}
    for board, table in gate.table("boards").items():
        table.keys_in(("cases",))
        cases = {}
        for case, spec in table.table("cases").items():
            if spec.value.get("kind") not in CASE_KINDS:
                spec.fail(f"kind must be one of {', '.join(CASE_KINDS)}")
            boot = spec.value.get("boot", False)
            if not isinstance(boot, bool):
                spec.fail("boot must be true or false")
            cases[case] = {**spec.value, "crates": spec.strings("crates", required=True),
                           "boot": boot}
        out[board] = {"cases": cases}
    return out


def generators(gate):
    out = {}
    for name, generator in gate.table("generators").items():
        generator.keys_in(("command", "inputs", "outputs"))
        out[name] = {key: generator.strings(key, required=True) for key in ("command", "inputs", "outputs")}
    return out


def target(gate):
    value = gate.value.get("target")
    if value is not None and not isinstance(value, str):
        gate.fail("target must be a target triple")
    return value


def doc_examples(gate):
    value = gate.value.get("doc-examples")
    if value is not None and not isinstance(value, str):
        gate.fail("doc-examples must be a crate name")
    return value


def named_crates(ws):
    """(where, crate) of every crate the gate data of the Workspace WS names."""
    named = [("target-only", c) for c in ws.target_only] + [("coverage-exempt", c) for c in ws.coverage_exempt]
    named += [(f"mutant-groups.{g}", c) for g, group in ws.mutant_groups.items()
              for c in group["crates"] + group["test_packages"]]
    named += [(f"perf-runners.{r}", c) for r, runner in ws.perf_runners.items() for c in runner["crates"]]
    named += [("boards", b) for b in ws.boards]
    named += [(f"boards.{b}.cases.{k}", c) for b, board in ws.boards.items() for k, case in board["cases"].items()
              for c in case["crates"]]
    if ws.doc_examples is not None:
        named.append(("doc-examples", ws.doc_examples))
    return named + [("inputs", c) for c in ws.inputs]


# ---------------------------------------------------------------- loading

def load(root, ws_dir):
    """The Workspace in the directory WS_DIR ("" for the root) of the working tree ROOT. A WorkspaceError when its
    data or a manifest is malformed."""
    path, table = workspace_manifest(root, ws_dir)
    dirs, manifests = read_members(root, ws_dir, path, table)
    gate = gate_table(table, path)
    ws = Workspace(
        dir=ws_dir, members=dirs,
        deps={name: member_deps(name, *manifests[name], dirs) for name in dirs},
        platforms=gate.strings("platforms"), target=target(gate), target_only=gate.strings("target-only"),
        coverage_exempt=gate.strings("coverage-exempt"),
        layers=gate.table("layers").value, mutant_groups=mutant_groups(gate), perf_runners=perf_runners(gate),
        boards=boards(gate), generators=generators(gate), doc_examples=doc_examples(gate),
        inputs={crate: gate.table("inputs").strings(crate) for crate in gate.table("inputs").value})
    for where, crate in named_crates(ws):
        if crate not in dirs:
            gate.fail(f"{where} names {crate}, no member")
    return ws


# ---------------------------------------------------------------- the allow-lists since the base

def base_manifest(root, path, base):
    """The table of the manifest PATH at the commit BASE, or None when BASE has no such file."""
    listed = change.checked_git(root, "ls-tree", "-z", base, "--", path)
    if not listed:
        return None
    blob = listed.split("\0")[0].split()[2]
    return parse_toml(change.checked_git(root, "cat-file", "blob", blob), f"{path}: at the base")


def base_allowed(root, path, base):
    """(the binaries of `coverage-exempt`, the "<board>/<case>" that boot) at the commit BASE; empty when absent."""
    table = base_manifest(root, path, base)
    if table is None:
        return set(), set()
    gate = Table(table, f"{path}: at the base").table("workspace").table("metadata").table("gate")
    boots = {f"{board}/{case}" for board, spec in gate.table("boards").items()
             for case, case_spec in spec.table("cases").items() if case_spec.value.get("boot") is True}
    return set(gate.strings("coverage-exempt")), boots


def discover_at(root, base):
    """The directory of every workspace at the commit BASE of the repository ROOT, sorted, by discover's rules: each
    `Cargo.toml` of BASE's tree with a `workspace` table, outside ROOT's `legacy/` and the directories LEFT_OUT."""
    found = []
    for path in change.nul_paths(change.checked_git(root, "ls-tree", "-r", "-z", "--name-only", base)):
        parts = pathlib.PurePosixPath(path).parts
        if parts[-1] != MANIFEST or parts[0] == "legacy" or LEFT_OUT & set(parts[:-1]):
            continue
        table = base_manifest(root, path, base)
        if table is not None and "workspace" in table:
            found.append(posixpath.dirname(path))
    return sorted(found)


def allow_list_changes(root, ws_dir, base):
    """The entries added to or removed from the allow-lists of the workspace in WS_DIR between its manifest at the
    commit BASE and the working tree's (load), sorted, one line each: `added coverage_exempt: <binary>`, `removed
    boot: <board>/<case>`, and so on. A list or manifest absent at BASE counts as empty, and so does the working tree's
    when the working tree has no manifest in WS_DIR: a workspace the change deletes or moves shows its entries as
    removed."""
    base_exempt, base_boots = base_allowed(root, rel(ws_dir, MANIFEST), base)
    if not (pathlib.Path(root) / rel(ws_dir, MANIFEST)).is_file():
        exempt, boots = set(), set()
    else:
        ws = load(root, ws_dir)
        exempt = set(ws.coverage_exempt)
        boots = {f"{board}/{case}" for board, spec in ws.boards.items() for case, c in spec["cases"].items() if c["boot"]}
    lines = []
    for name, now, then in (("coverage_exempt", exempt, base_exempt), ("boot", boots, base_boots)):
        lines += [f"added {name}: {entry}" for entry in now - then]
        lines += [f"removed {name}: {entry}" for entry in then - now]
    return sorted(lines)


# ---------------------------------------------------------------- the nextest config

def nextest_config(ws_dir=""):
    """The path, relative to the root, of the nextest config of the workspace in the directory WS_DIR."""
    return rel(ws_dir, NEXTEST_CONFIG)


def nextest_profiles(root, ws_dir=""):
    """{profile name: its table} of the nextest config of the workspace in the directory WS_DIR of ROOT, {} without a
    `[profile]` table; a profile that is no table is left out."""
    profiles = read_toml(root, nextest_config(ws_dir)).get("profile", {})
    return {p: table for p, table in profiles.items() if isinstance(table, dict)} if isinstance(profiles, dict) else {}


def unit_filter(root, ws_dir=""):
    """The nextest filterset of the unit tests of the workspace in the directory WS_DIR of ROOT: everything outside the
    classes TEST_CLASSES, whose filters its nextest config names. One rule for the gate's coverage run and
    `./x mutants`."""
    profiles, filters = nextest_profiles(root, ws_dir), []
    for test_class in TEST_CLASSES:
        expression = profiles.get(test_class, {}).get("default-filter")
        if not isinstance(expression, str):
            raise WorkspaceError(f"{nextest_config(ws_dir)}: [profile.{test_class}] has no default-filter")
        filters.append(f"not ({' '.join(expression.split())})")
    return " and ".join(filters)
