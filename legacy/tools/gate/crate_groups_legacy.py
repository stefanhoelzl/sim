"""The legacy copy of tools/gate/crate_groups.py, for the legacy tools only (docs_legacy.py, test_docs_api.py): the
rebuilt tree reads its workspaces through tools/gate/workspace.py. The text below is the module's as it was.

The crate groups of tools/gate/crate-groups.toml, one loader for all its readers: `./x mutants` (the groups in scope
of the mutation run), the doc build of gate statement 9 (the model API crates), the gate's statements in the firmware
workspace (the binaries of `fw-binaries` and `fw-host-binaries`), and `./x docs-gen` (the `[docs]` binaries). The crates
of a group belong to one Cargo workspace: the root's, or the one its `workspace` names (a directory relative to the
root, such as `hardware/fw`). The facts of a workspace that the gate and `./x mutants` both read live here too: its
members, its nextest profiles, and its unit-test filter. Standard library only.

Every error is a GroupsError with one line that names the file."""
import pathlib, tomllib

GROUPS_FILE = "tools/gate/crate-groups.toml"
MODEL_API = "model-api"  # the group whose crates are the model API
NEXTEST_CONFIG = ".config/nextest.toml"  # in the directory of each Cargo workspace
TEST_CLASSES = ("props", "compile")  # the nextest profiles whose filters select a test class; the unit tests are the rest


class GroupsError(Exception):
    """A one-line error about the groups file (missing, unreadable, a missing group, an unknown crate), about a
    workspace's nextest config (missing, unreadable, a test class without its filter), or about a Cargo manifest of a
    workspace (missing, unreadable, a member without its package name)."""


def parse(text):
    """{group: {"crates": [...], "test_packages": [...] or None, "workspace": directory}} from the text of
    crate-groups.toml, in file order; the workspace directory is relative to the root, "" for the root workspace."""
    try:
        groups = tomllib.loads(text).get("groups", {})
    except tomllib.TOMLDecodeError as e:
        raise GroupsError(f"{GROUPS_FILE}: {e}") from None
    return {name: {"crates": list(g.get("crates", [])), "test_packages": g.get("test-packages"),
                   "workspace": g.get("workspace", "").rstrip("/")}
            for name, g in groups.items()}


def read(root):
    """The groups of the working tree at ROOT."""
    path = pathlib.Path(root) / GROUPS_FILE
    if not path.is_file():
        raise GroupsError(f"{GROUPS_FILE}: missing")
    return parse(path.read_text())


def cli_binaries(root):
    """The product CLI binaries, `[docs] cli-binaries` of the working tree's crate-groups.toml (human-approved list;
    `./x docs-gen` collects their `--help`); [] without that key."""
    path = pathlib.Path(root) / GROUPS_FILE
    if not path.is_file():
        raise GroupsError(f"{GROUPS_FILE}: missing")
    return docs_list(path.read_text(), "cli-binaries", "binary names")


def docs_table(text):
    """`[docs]` of the text of crate-groups.toml, {} without it."""
    try:
        return tomllib.loads(text).get("docs", {})
    except tomllib.TOMLDecodeError as e:
        raise GroupsError(f"{GROUPS_FILE}: {e}") from None


def docs_list(text, key, what="path globs"):
    """`[docs] <key>` of the text of crate-groups.toml, a list of WHAT (strings); [] without that key."""
    values = docs_table(text).get(key, [])
    if not isinstance(values, list) or not all(isinstance(v, str) for v in values):
        raise GroupsError(f"{GROUPS_FILE}: [docs] {key} must be a list of {what}")
    return list(values)


def nextest_config(workspace=""):
    """The path, relative to the root, of the nextest config of the Cargo workspace in the directory WORKSPACE."""
    return str(pathlib.PurePosixPath(workspace) / NEXTEST_CONFIG)


def nextest_profiles(root, workspace=""):
    """{profile name: its table} of the nextest config of the Cargo workspace in the directory WORKSPACE of ROOT ("": the
    root workspace), {} without a `[profile]` table; a profile that is no table is left out."""
    name = nextest_config(workspace)
    try:
        profiles = tomllib.loads((pathlib.Path(root) / name).read_text()).get("profile", {})
    except OSError as e:
        raise GroupsError(f"{name}: {e.strerror}") from None
    except tomllib.TOMLDecodeError as e:
        raise GroupsError(f"{name}: {e}") from None
    return {p: table for p, table in profiles.items() if isinstance(table, dict)} if isinstance(profiles, dict) else {}


def unit_filter(root, workspace=""):
    """The nextest filterset of the unit tests of the Cargo workspace in the directory WORKSPACE of ROOT ("": the root
    workspace): everything outside the classes TEST_CLASSES, whose filters its `.config/nextest.toml` names.
    One rule for the gate's coverage run and `./x mutants`."""
    profiles, filters = nextest_profiles(root, workspace), []
    for test_class in TEST_CLASSES:
        expression = profiles.get(test_class, {}).get("default-filter")
        if not isinstance(expression, str):
            raise GroupsError(f"{nextest_config(workspace)}: [profile.{test_class}] has no default-filter")
        filters.append(f"not ({' '.join(expression.split())})")
    return " and ".join(filters)


def workspace_members(root, workspace=""):
    """{crate name: directory relative to ROOT} of the Cargo workspace in the directory WORKSPACE of ROOT ("": the root
    workspace), from its explicit `members`."""
    base = pathlib.PurePosixPath(workspace)
    out = {}
    for member in manifest(root, base / "Cargo.toml").get("workspace", {}).get("members", []):
        path = base / member / "Cargo.toml"
        try:
            out[manifest(root, path)["package"]["name"]] = str(base / member.rstrip("/"))
        except (KeyError, TypeError):
            raise GroupsError(f"{path}: no [package] name") from None
    return out


def manifest(root, path):
    """The table of the Cargo manifest at PATH, relative to ROOT."""
    try:
        return tomllib.loads((pathlib.Path(root) / path).read_text())
    except OSError as e:
        raise GroupsError(f"{path}: {e.strerror}") from None
    except tomllib.TOMLDecodeError as e:
        raise GroupsError(f"{path}: {e}") from None


def all_members(root, groups):
    """{crate name: directory relative to ROOT} of the root workspace and of every workspace a group of GROUPS names."""
    out = {}
    for workspace in dict.fromkeys(["", *(g["workspace"] for g in groups.values())]):
        out |= workspace_members(root, workspace)
    return out


def model_api(groups, members):
    """The crates of [groups.model-api], in file order; every one must be a workspace member (MEMBERS: names)."""
    if MODEL_API not in groups:
        raise GroupsError(f"{GROUPS_FILE}: no [groups.{MODEL_API}]")
    crates = groups[MODEL_API]["crates"]
    unknown = [c for c in crates if c not in members]
    if unknown:
        raise GroupsError(f"{GROUPS_FILE}: [groups.{MODEL_API}] names {', '.join(unknown)}, no workspace member")
    if not crates:
        raise GroupsError(f"{GROUPS_FILE}: [groups.{MODEL_API}] has no crates")
    return list(crates)
