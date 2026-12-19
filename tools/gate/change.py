"""The change the scoped gate decides on (specs/architecture/testing.md, "The scoped gate and CI"): the paths that
differ between the merge-base with main and the working tree, uncommitted edits, deletions, and untracked files
included. Without a ref main, or with --full, there is no change and every check runs. Standard library only."""
import subprocess

MAIN = "main"


class ChangeError(Exception):
    """A git command that failed: its one line."""


def git(root, *args):
    """The stdout of git ARGS in ROOT; ChangeError where it fails."""
    try:
        r = subprocess.run(["git", *args], cwd=root, stdin=subprocess.DEVNULL, capture_output=True, text=True,
                           timeout=60)
    except (OSError, subprocess.TimeoutExpired) as e:
        raise ChangeError(f"git {args[0]}: {e}") from None
    if r.returncode:
        raise ChangeError(f"git {' '.join(args)}: {(r.stderr.strip().splitlines() or ['exit'])[0]}")
    return r.stdout


def base(root, full):
    """(the base commit, or None for no change; the summary's text of it): the merge-base of main and HEAD in ROOT."""
    if full:
        return None, "none (--full)"
    try:
        git(root, "rev-parse", "--verify", "--quiet", f"{MAIN}^{{commit}}")
    except ChangeError:
        return None, f"none (no {MAIN})"
    commit = git(root, "merge-base", MAIN, "HEAD").strip()
    return commit, f"{git(root, 'rev-parse', '--short', commit).strip()} (merge-base with {MAIN})"


def paths(root, commit):
    """The paths, relative to ROOT, of the working tree's change against COMMIT, both names of a moved file, and the
    untracked files that .gitignore doesn't leave out."""
    diff = git(root, "diff", "--name-only", "--no-renames", "-z", commit, "--")
    untracked = git(root, "ls-files", "-z", "--others", "--exclude-standard")
    return sorted({p for p in (diff + untracked).split("\0") if p})
