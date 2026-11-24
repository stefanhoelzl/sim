"""The oracle check of the gate: the oracle tests a plan names are unchanged in the tree under test
(specs/planned/process-tooling/gate-tiers.md, "The checks by tier", row "oracle tests unchanged";
specs/planned/rebuild/process-howto.md, "The gate (feature 3)").

A plan names its oracle tests in lines `Oracle tests: <commit> <path>...`; a milestone's file names its plans in lines
`Plan: <path>`. Only lines outside fenced code blocks and code spans count, so an example in a how-to isn't a line.
Git is read through plumbing (change.py's runner), with literal pathspecs, so a path is never a pattern."""
import collections, os, pathlib, re

import change

ORACLE = "Oracle tests:"
PLAN = "Plan:"
FENCE = re.compile(r"^ *(`{3,}|~{3,})")
LIST_MARKER = re.compile(r"^[-*+][ \t]+")
LITERAL = {**os.environ, "GIT_LITERAL_PATHSPECS": "1"}

Line = collections.namedtuple("Line", "line commit paths")


def labeled_lines(text, label):
    """[(1-based line number, the words after LABEL)] of the lines of the Markdown TEXT that start with LABEL, after
    their indentation and an optional list marker, outside fenced code blocks; a word in backticks counts without
    them."""
    out, fence = [], None
    for n, raw in enumerate(text.splitlines(), 1):
        if m := FENCE.match(raw):
            mark = m.group(1)
            if fence is None:
                fence = mark
                continue
            if mark[0] == fence[0] and len(mark) >= len(fence) and not raw[m.end():].strip():
                fence = None
                continue
        if fence is not None:
            continue
        line = LIST_MARKER.sub("", raw.lstrip(" \t"), count=1)
        if line.startswith(label):
            out.append((n, [w.strip("`") for w in line[len(label):].split() if w.strip("`")]))
    return out


def parse_plan(text):
    """The `Oracle tests:` lines of the Markdown TEXT, in file order: [Line(line, commit, paths)], `commit` the first
    word after the colon ("" for none), `paths` a tuple of the others."""
    return [Line(n, words[0] if words else "", tuple(words[1:])) for n, words in labeled_lines(text, ORACLE)]


def milestone_plans(text):
    """The plan paths of the `Plan:` lines of a milestone's Markdown TEXT, in file order."""
    return [path for _, words in labeled_lines(text, PLAN) for path in words]


def git(root, *args):
    """(exit code, stdout) of git ARGS in ROOT with literal pathspecs."""
    return change.git(root, *args, env=LITERAL)


def checked_git(root, *args):
    """Stdout of git ARGS in ROOT with literal pathspecs (change.checked_git); a GitError when it fails."""
    return change.checked_git(root, *args, env=LITERAL)


def nul_paths(out):
    return sorted(p for p in out.split("\0") if p)


def read(root, path):
    """The text of the repository-relative PATH in the worktree ROOT, or None when it isn't a file."""
    try:
        return (pathlib.Path(root) / path).read_text(encoding="utf-8", errors="replace")
    except OSError:
        return None


def commit_of(root, commit):
    """The full id of the commit COMMIT names, or None when git knows none."""
    code, out = git(root, "rev-parse", "--verify", "--quiet", "--end-of-options", f"{commit}^{{commit}}")
    return None if code else out.strip()


def line_failures(root, plan, line):
    """The failures of one `Oracle tests:` LINE of PLAN: no commit, an unknown one, no path, a path the commit doesn't
    hold, and the changed files of its paths from the commit to the worktree (untracked files under them included)."""
    where = f"{plan}:{line.line}"
    if not line.commit:
        return [f"{where}: no commit after '{ORACLE}'"]
    if (full := commit_of(root, line.commit)) is None:
        return [f"{where}: unknown commit {line.commit}"]
    if not line.paths:
        return [f"{where}: no path after the commit {line.commit}"]
    missing = [p for p in line.paths if not checked_git(root, "ls-tree", "-r", "-z", "--name-only", full, "--", p)]
    if missing:
        return [f"{where}: {line.commit} holds no {p}" for p in missing]
    changed = sorted({*nul_paths(checked_git(root, "diff-index", "-z", "--name-only", "--no-renames", full, "--",
                                             *line.paths)),
                      *nul_paths(checked_git(root, "ls-files", "-z", "--others", "--exclude-standard", "--",
                                             *line.paths))})
    return [f"{where}: oracle tests changed since {line.commit}: {' '.join(changed)}"] if changed else []


def plan_failures(root, plan, base, tier):
    """(the failures of one plan file, the number of its `Oracle tests:` lines): it is missing, at the task tier a
    commit of BASE..HEAD changes it, it has no line (R58), and those of each of its lines."""
    text = read(root, plan)
    if text is None:
        return [f"{plan}: no such plan file"], 0
    out, lines = [], parse_plan(text)
    if tier == "task" and nul_paths(checked_git(root, "diff-tree", "-r", "-z", "--name-only", "--no-renames", base,
                                                "HEAD", "--", plan)):
        out.append(f"{plan}: the task's commits {base[:12]}..HEAD change the plan")
    if not lines:
        out.append(f"no oracle tests in {plan}")
    for line in lines:
        out += line_failures(root, plan, line)
    return out, len(lines)


def check(root, plans, base, tier):
    """The failures of the oracle check, each one line; empty when it passes (checked)."""
    return checked(root, plans, base, tier)[0]


def checked(root, plans, base, tier):
    """(the failures of the oracle check, each one line, the number of `Oracle tests:` lines checked). PLANS: the
    repository-relative plan files (at the milestone tier the milestone's files, whose `Plan:` lines name the plans),
    read from the worktree ROOT; BASE: the commit of the run's base; TIER: `task`, `feature`, or `milestone`."""
    change.checked_git(root, "update-index", "-q", "--refresh", codes=(0, 1))  # a file only touched isn't a change
    failures, files, count = [], list(plans), 0
    if tier == "milestone":
        files = []
        for milestone in plans:
            text = read(root, milestone)
            if text is None:
                failures.append(f"{milestone}: no such milestone file")
            elif listed := milestone_plans(text):
                files += listed
            else:  # a feature plan given by mistake: it must not pass as 0 lines
                failures.append(f"no plans in {milestone}")
    for plan in files:
        found, lines = plan_failures(root, plan, base, tier)
        failures += found
        count += lines
    return failures, count
