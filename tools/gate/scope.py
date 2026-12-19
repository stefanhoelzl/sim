"""The check groups of the scoped gate (specs/architecture/testing.md, "The scoped gate and CI") and their skip lists,
tools/gate/scope.toml, read from the working tree and checked against the discovered workspaces: a table per workspace,
`[workspace."<dir>"]` ("." for the root), `[tool-tests]`, and `[board]` of the capture boards, without which every
change reaches them. A group runs unless every changed path matches its list; no change (None) runs every group, and
the docs group has no list. The files workspace.load reads, every `Cargo.toml` and each workspace's
`coverage-exempt-files`, never skip the tool tests, which load every workspace. Standard library only."""
import pathlib, sys, tomllib

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import workspace  # noqa: E402

FILE = "tools/gate/scope.toml"
TOOL_TESTS = "tool-tests"
BOARD = "board"
DOCS = "docs"


class ScopeError(Exception):
    """A skip lists' file that can't be used: one line naming it."""


def workspace_group(ws_dir):
    """The check group of the workspace in WS_DIR ("" for the root)."""
    return f"workspace {ws_dir or '.'}"


class Scope:
    """The skip list of each check group, and the files workspace.load reads."""

    def __init__(self, lists, loaded):
        self.lists, self.loaded = lists, loaded

    def skipped(self, group, path):
        if group == TOOL_TESTS and (pathlib.PurePosixPath(path).name == workspace.MANIFEST or path in self.loaded):
            return False
        return any(pathlib.PurePosixPath(path).full_match(glob) for glob in self.lists[group])

    def runs(self, group, paths):
        """Whether the check group GROUP runs on the change PATHS (None: no change, every group runs)."""
        if paths is None or group == DOCS:
            return True
        return not all(self.skipped(group, p) for p in paths)


def skip_list(table, where):
    if not isinstance(table, dict) or set(table) != {"skip"}:
        raise ScopeError(f"{FILE}: {where}: must be a table of exactly skip")
    if not isinstance(table["skip"], list) or not all(isinstance(g, str) and g for g in table["skip"]):
        raise ScopeError(f"{FILE}: {where}: skip must be a list of globs")
    return table["skip"]


def parse(text, exempt):
    """The Scope of the file TEXT for the workspaces EXEMPT, {directory ("" for the root): its coverage-exempt-files}:
    a table per workspace and none for another, and the table of the tool tests."""
    try:
        table = tomllib.loads(text)
    except tomllib.TOMLDecodeError as e:
        raise ScopeError(f"{FILE}: {' '.join(str(e).split())}") from None
    if unknown := sorted(set(table) - {"workspace", TOOL_TESTS, BOARD}):
        raise ScopeError(f"{FILE}: unknown table {unknown[0]}")
    wss = table.get("workspace", {})
    named = {("" if d == "." else d): d for d in wss}
    if missing := sorted(d for d in exempt if d not in named):
        raise ScopeError(f'{FILE}: no table [workspace."{missing[0] or "."}"] of the workspace {missing[0] or "."}')
    if extra := sorted(d for d in named if d not in exempt):
        raise ScopeError(f'{FILE}: [workspace."{named[extra[0]]}"] names no workspace')
    if TOOL_TESTS not in table:
        raise ScopeError(f"{FILE}: no table [{TOOL_TESTS}]")
    lists = {workspace_group(d): skip_list(wss[key], f'workspace."{key}"') for d, key in named.items()}
    lists[TOOL_TESTS] = skip_list(table[TOOL_TESTS], TOOL_TESTS)
    lists[BOARD] = skip_list(table[BOARD], BOARD) if BOARD in table else []
    return Scope(lists, {f for files in exempt.values() for f in files})


def load(root, wss):
    """The Scope of ROOT's working tree: its scope.toml for its workspaces WSS (workspace.load); ScopeError."""
    try:
        text = (pathlib.Path(root) / FILE).read_text(encoding="utf-8")
    except OSError as e:
        raise ScopeError(f"{FILE}: {e.strerror}") from None
    return parse(text, {ws.dir: ws.coverage_exempt_files for ws in wss})
