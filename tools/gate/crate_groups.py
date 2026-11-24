"""The crate groups of tools/gate/crate-groups.toml, which `./x mutants` (tools/gate/mutants.py) reads until it takes
the groups of each workspace's data (`mutant-groups`, tools/gate/workspace.py). The crates of a group belong to one
Cargo workspace: the root's, or the one its `workspace` names (a directory relative to the root). Standard library only.

Every error is a GroupsError with one line that names the file."""
import pathlib, tomllib

GROUPS_FILE = "tools/gate/crate-groups.toml"


class GroupsError(Exception):
    """A one-line error about the groups file: missing or unreadable."""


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
