"""The change a gate run checks: the paths that differ from a base commit, read once per run
(specs/planned/process-tooling/gate-tiers.md, "Change" and "Base"), and `crates_of`, the members of a workspace that
some paths touch.

Git is read through plumbing with NUL-separated output and without rename detection, so user configuration
(`diff.renames`, `core.quotePath`) doesn't change the result: a rename is its old and its new path."""
import dataclasses, pathlib, posixpath, subprocess

import docs

MAIN = "origin/main"
GIT_TIMEOUT = 600  # seconds, of each git command


class BaseError(Exception):
    """A base git can't resolve to a commit; the message is one line."""


class GitError(Exception):
    """A git command that failed; the message is one line."""


@dataclasses.dataclass(frozen=True)
class Skip:
    """What a check's `covers` returns when the check doesn't run, with the reason the summary shows."""
    reason: str


class Check:
    """One check of the registry (gate.checks): its name, its gate statement, and `covers(tier, change)`, which returns
    a Skip or a run spec."""

    def __init__(self, name, statement, covers):
        self.name, self.statement, self.covers = name, statement, covers


def git(root, *args, env=None, binary=False):
    """(exit code, stdout) of git ARGS in ROOT, in the environment ENV (this process's by default): as text, paths as
    they are (surrogate escapes for bytes that aren't UTF-8); as the bytes git wrote when BINARY, for file contents. A
    GitError after GIT_TIMEOUT or when git can't start. The gate's one git runner: every git command of the gate's
    tools runs through it."""
    text = {} if binary else {"text": True, "encoding": "utf-8", "errors": "surrogateescape"}
    try:
        r = subprocess.run(["git", *args], cwd=root, env=env, stdin=subprocess.DEVNULL, capture_output=True,
                           timeout=GIT_TIMEOUT, **text)
    except subprocess.TimeoutExpired:
        raise GitError(f"git {args[0]}: timeout after {GIT_TIMEOUT} s") from None
    except OSError as e:
        raise GitError(f"git {args[0]}: {e.strerror or e}") from None
    return r.returncode, r.stdout


def checked_git(root, *args, codes=(0,), env=None, binary=False):
    """Stdout of git ARGS in ROOT (git, with ENV and BINARY); a GitError when its exit code isn't one of CODES."""
    code, out = git(root, *args, env=env, binary=binary)
    if code not in codes:
        raise GitError(f"git {args[0]} failed: exit {code}")
    return out


def resolve(root, ref):
    """The full commit id REF names in the repository at ROOT; a BaseError when it names none."""
    code, out = git(root, "rev-parse", "--verify", "--quiet", "--end-of-options", f"{ref}^{{commit}}")
    if code:
        raise BaseError(f"unknown base: {' '.join(str(ref).split())}")
    return out.strip()


def default_base(root):
    """The full commit id of the merge base of HEAD with origin/main; a BaseError when there is none."""
    code, out = git(root, "merge-base", "HEAD", MAIN)
    if code:
        raise BaseError(f"no merge base of HEAD with {MAIN}")
    return out.strip()


def nul_paths(out):
    return [p for p in out.split("\0") if p]


def changed_paths(root, base):
    """The paths that differ between the commit BASE and HEAD, plus the worktree's changes against HEAD (staged and
    unstaged edits, deletions, and untracked files that aren't ignored); sorted, each once. The index's stat data is
    refreshed first, so a file only touched isn't a change (exit 1 of the refresh names files that differ)."""
    checked_git(root, "update-index", "-q", "--refresh", codes=(0, 1))
    return sorted({*nul_paths(checked_git(root, "diff-tree", "-r", "-z", "--name-only", "--no-renames", base, "HEAD")),
                   *nul_paths(checked_git(root, "diff-index", "-z", "--name-only", "--no-renames", "HEAD")),
                   *nul_paths(checked_git(root, "ls-files", "--others", "--exclude-standard", "-z"))})


@dataclasses.dataclass(frozen=True)
class Change:
    """The change of one gate run: `paths` since `base` (the full commit id), its Markdown paths `docs`, and the
    `--plan` files `plans` as given."""
    base: str
    paths: tuple
    docs: tuple
    plans: tuple

    @classmethod
    def compute(cls, root, base, plans=()):
        """The Change of the repository at ROOT against the commit BASE names; a BaseError when it names none."""
        root = pathlib.Path(root)
        commit = resolve(root, base)
        paths = tuple(changed_paths(root, commit))
        return cls(base=commit, paths=paths, docs=tuple(p for p in paths if p.endswith(".md")), plans=tuple(plans))


# Paths that touch every crate of a workspace (crates_of): in the workspace's directory; in it or in any directory above
# it up to the root, since cargo, rustup, and clippy search up the tree; and in the repository.
WORKSPACE_FILES = ("Cargo.toml", "Cargo.lock", "deny.toml")
UP_THE_TREE = (".cargo/**", "rust-toolchain.toml", "clippy.toml")
REPOSITORY_WIDE = ("tests/**", "env/**")


def workspace_wide(ws_dir):
    """The globs, relative to the root, of the paths that touch every crate of the workspace in the directory WS_DIR."""
    parts = pathlib.PurePosixPath(ws_dir).parts
    above = [pathlib.PurePosixPath(*parts[:n]).as_posix() if n else "" for n in range(len(parts) + 1)]
    return [*(posixpath.join(ws_dir, f) for f in WORKSPACE_FILES),
            *(posixpath.join(d, f) for d in above for f in UP_THE_TREE), *REPOSITORY_WIDE]


def owner(ws, path):
    """The member of the Workspace WS whose manifest directory is the longest one holding PATH, or None."""
    holders = [c for c, d in ws.members.items() if path.startswith(d + "/")]
    return max(holders, key=lambda c: len(ws.members[c]), default=None)


def crates_of(ws, paths):
    """The members of the Workspace WS that PATHS (relative to the root) touch, sorted: each path's owner and each
    member whose `inputs` match it, and every member that depends on one of them, transitively; every member when a
    path is workspace-wide (workspace_wide)."""
    if any(docs.matches_any(p, workspace_wide(ws.dir)) for p in paths):
        return sorted(ws.members)
    touched = {owner(ws, p) for p in paths} - {None}
    touched |= {c for c, globs in ws.inputs.items() if any(docs.matches_any(p, globs) for p in paths)}
    dependents = {c: {d for d, deps in ws.deps.items() if c in deps} for c in ws.members}
    todo = list(touched)
    while todo:
        new = dependents[todo.pop()] - touched
        touched |= new
        todo += new
    return sorted(touched)
