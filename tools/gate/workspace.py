"""The Cargo workspaces of the repository and their `[workspace.metadata.gate]`, for `./x gate`, `./x check`, and
`./x mutants`.

`discover(root)` finds every workspace under ROOT (legacy/ left out) and fails on a package that belongs to none;
`load(root, ws_dir)` reads one from the working tree: its members (the root package too, if it has one) and the members
each depends on, from the manifests (no `cargo metadata`), and its gate data
(`target`, `target-only`, `coverage-exempt`, `coverage-exempt-files`, `mutant-groups`, `bench`, `speed`). The unit
tests are every test target `cargo test --tests` selects (UNIT_ARGS); a test class is a test target of its own name in
each crate that has one, `test = false` in its manifest, so that `cargo test` runs it only by name (`class_args`).
Every error is a WorkspaceError of one line naming the file. Standard library only."""
import dataclasses, os, pathlib, posixpath, tomllib

MANIFEST = "Cargo.toml"
LEFT_OUT = {"testdata", "target", ".git", "legacy"}  # directories discover skips at any depth
DEP_TABLES = ("dependencies", "dev-dependencies", "build-dependencies")
GATE_KEYS = {"target", "target-only", "coverage-exempt", "coverage-exempt-files", "mutant-groups", "bench", "speed"}
SPEED_KEYS = {"package", "example", "features"}
# The test classes of every workspace, each with the name of its test target (`tests/<name>/`); the unit tests are
# the rest.
TEST_CLASSES = {"compile": "compile"}
# The class of the compute benchmarks: a class of the workspaces whose gate data sets `bench` (gate.py's bench check).
BENCH_CLASS = "bench"
BENCH_TARGET = "benchmarks"
# The arguments of `cargo test` that select the unit tests: every class target is `test = false`.
UNIT_ARGS = ["--tests"]


class WorkspaceError(Exception):
    """Malformed workspace data, a manifest, or a nextest config: one line that names the file at fault."""


@dataclasses.dataclass(frozen=True)
class Workspace:
    """One workspace: its directory relative to the root ("" for the root), {member: its directory relative to the
    root}, {member: the members it depends on}, and its gate data."""
    dir: str
    members: dict
    deps: dict
    target: str | None
    target_only: list
    coverage_exempt: list
    mutant_groups: dict  # {group: {"crates": [...], "test_packages": [...]}}
    coverage_exempt_files: list = dataclasses.field(default_factory=list)  # paths relative to the root
    bench: bool = False  # the test class `bench` runs, on the benchmark ELFs of tools/bench/build.py
    speed: dict | None = None  # the speed check: {machine: {"package", "example", "features": [...]}}
    # The directories, relative to the root, of the path dependencies of [workspace.dependencies] outside the workspace.
    outside: list = dataclasses.field(default_factory=list)

    @property
    def test_classes(self):
        """{class: its test target} of the workspace."""
        return {**TEST_CLASSES, **({BENCH_CLASS: BENCH_TARGET} if self.bench else {})}

    @property
    def host_crates(self):
        return [c for c in sorted(self.members) if c not in self.target_only]

    @property
    def tested_crates(self):
        return [c for c in sorted(self.members) if c not in self.coverage_exempt]


def rel(*parts):
    """The POSIX path of PARTS relative to the root, without a leading "./" ("" for the root)."""
    path = posixpath.normpath(posixpath.join(*parts)) if any(parts) else ""
    return "" if path == "." else path


def target_dir(root, ws_dir):
    """The target directory of the builds of the workspace in WS_DIR: target/native for the root workspace (the one the
    root `.cargo/config.toml` names), target/native/workspace/<WS_DIR> for another."""
    return pathlib.Path(root, "target/native", *(["workspace", ws_dir] if ws_dir else []))


def read_toml(root, path):
    """The table of the TOML file PATH, relative to ROOT."""
    try:
        return tomllib.loads((pathlib.Path(root) / path).read_text(encoding="utf-8"))
    except OSError as e:
        raise WorkspaceError(f"{path}: {e.strerror}") from None
    except (UnicodeDecodeError, tomllib.TOMLDecodeError) as e:
        raise WorkspaceError(f"{path}: {' '.join(str(e).split())}") from None


def manifests(root):
    """The directory, relative to ROOT ("" for ROOT), of every `Cargo.toml` under ROOT, sorted; the directories LEFT_OUT
    are skipped."""
    root, found = pathlib.Path(root), []
    for here, dirs, files in os.walk(root):
        dirs[:] = sorted(d for d in dirs if d not in LEFT_OUT)
        if MANIFEST in files:
            found.append(rel(pathlib.Path(here).relative_to(root).as_posix()))
    return sorted(found)


def discover(root):
    """The directory of every workspace under ROOT (a `Cargo.toml` with a `workspace` table), sorted. A manifest that
    is no workspace and no member of one is a WorkspaceError: its Rust would go unchecked."""
    dirs = manifests(root)
    found = [d for d in dirs if "workspace" in read_toml(root, rel(d, MANIFEST))]
    claimed = set(found) | {m for d in found for m in member_dirs(root, d, read_toml(root, rel(d, MANIFEST)))}
    if orphans := [d for d in dirs if d not in claimed]:
        raise WorkspaceError(f"{rel(orphans[0], MANIFEST)}: belongs to no workspace")
    return found


def member_dirs(root, ws_dir, table):
    """The member directories, relative to ROOT, that the `members` of the workspace manifest TABLE in WS_DIR name,
    globs expanded."""
    out = []
    for member in strings(table.get("workspace", {}), "members", rel(ws_dir, MANIFEST)):
        if any(c in member for c in "*?["):
            out += sorted(rel(ws_dir, p.relative_to(pathlib.Path(root, ws_dir)).as_posix())
                          for p in pathlib.Path(root, ws_dir).glob(member) if (p / MANIFEST).is_file())
        else:
            out.append(rel(ws_dir, member))
    return out


def strings(table, key, where):
    value = table.get(key, [])
    if not isinstance(value, list) or not all(isinstance(v, str) for v in value):
        raise WorkspaceError(f"{where}: {key} must be a list of strings")
    return value


def member_deps(name, table, members):
    """The members the member NAME (its manifest TABLE) depends on, plain or under `target.<cfg>`, by key or by
    `package` when renamed."""
    tables = [table, *(t for t in table.get("target", {}).values() if isinstance(t, dict))]
    found = set()
    for t in tables:
        for kind in DEP_TABLES:
            for key, spec in t.get(kind, {}).items():
                package = spec.get("package", key) if isinstance(spec, dict) else key
                if package in members and package != name:
                    found.add(package)
    return found


def speed_data(gate, where):
    """The `speed` tables of the gate data GATE, one per machine of sim (tools/bench/build.py's `machine`), checked:
    {machine: {"package", "example", "features"}}, None when there is none."""
    if "speed" not in gate:
        return None
    if not isinstance(gate["speed"], dict) or not gate["speed"]:
        raise WorkspaceError(f"{where}: must be a table of a table per machine")
    speed = {}
    for machine, table in gate["speed"].items():
        at = f"{where}.{machine}"
        if not isinstance(table, dict) or set(table) != SPEED_KEYS:
            raise WorkspaceError(f"{at}: must be a table of exactly {', '.join(sorted(SPEED_KEYS))}")
        if not all(isinstance(table[k], str) and table[k] for k in ("package", "example")):
            raise WorkspaceError(f"{at}: package and example must be names")
        speed[machine] = {k: table[k] for k in ("package", "example")}
        speed[machine].update(features=strings(table, "features", at))
    return speed


def outside_paths(ws_dir, table):
    """The directories, relative to the root, of the path dependencies of TABLE's [workspace.dependencies] (the
    manifest of the workspace in WS_DIR) that lie outside the workspace, sorted."""
    deps = table.get("workspace", {}).get("dependencies", {})
    paths = (rel(ws_dir, d["path"]) for d in deps.values() if isinstance(d, dict) and isinstance(d.get("path"), str))
    inside = rel(ws_dir)
    return sorted(p for p in paths if inside and p != inside and not p.startswith(inside + "/"))


def load(root, ws_dir):
    """The Workspace in the directory WS_DIR ("" for the root) of the working tree ROOT."""
    path = rel(ws_dir, MANIFEST)
    table = read_toml(root, path)
    gate = table.get("workspace", {}).get("metadata", {}).get("gate", {})
    where = f"{path}: workspace.metadata.gate"
    if unknown := sorted(set(gate) - GATE_KEYS):
        raise WorkspaceError(f"{where}: unknown key {unknown[0]}")
    dirs, tables = {}, {}
    for member_dir in [*([ws_dir] if "package" in table else []), *member_dirs(root, ws_dir, table)]:
        member_path = rel(member_dir, MANIFEST)
        manifest = read_toml(root, member_path)
        name = manifest.get("package", {}).get("name")
        if not isinstance(name, str):
            raise WorkspaceError(f"{member_path}: no [package] name")
        dirs[name], tables[name] = member_dir, manifest
    groups = {}
    for group, spec in gate.get("mutant-groups", {}).items():
        groups[group] = {"crates": strings(spec, "crates", f"{where}.mutant-groups.{group}"),
                         "test_packages": strings(spec, "test-packages", f"{where}.mutant-groups.{group}")}
    if not isinstance(gate.get("bench", False), bool):
        raise WorkspaceError(f"{where}: bench must be true or false")
    ws = Workspace(dir=ws_dir, members=dirs, deps={n: member_deps(n, m, dirs) for n, m in tables.items()},
                   target=gate.get("target"), target_only=strings(gate, "target-only", where),
                   coverage_exempt=strings(gate, "coverage-exempt", where), mutant_groups=groups,
                   coverage_exempt_files=strings(gate, "coverage-exempt-files", where), bench=gate.get("bench", False),
                   speed=speed_data(gate, f"{where}.speed"), outside=outside_paths(ws_dir, table))
    named = [*ws.target_only, *ws.coverage_exempt, *(c for g in groups.values() for c in g["crates"] + g["test_packages"]),
             *(s["package"] for s in (ws.speed or {}).values())]
    if missing := [c for c in named if c not in dirs]:
        raise WorkspaceError(f"{where}: names {missing[0]}, no member")
    if ws.target_only and not isinstance(ws.target, str):
        raise WorkspaceError(f"{where}: target-only needs a target triple")
    if missing := [f for f in ws.coverage_exempt_files if not (pathlib.Path(root) / f).is_file()]:
        raise WorkspaceError(f"{where}: coverage-exempt-files names {missing[0]}, no file")
    return ws


def class_args(ws, test_class):
    """The arguments of `cargo test` that select the test class TEST_CLASS of the workspace WS: its test target by name,
    in every crate that has one."""
    return ["--test", ws.test_classes[test_class]]
