"""The generated-files check of gate statement 6 (specs/planned/process-tooling/gate-tiers.md, "The checks by tier":
generated files): the generators of the workspace data (`generators.<name>`: `command`, `inputs`, `outputs`) run, and
their outputs must come out as the working tree holds them. At the task tier the generators whose inputs or outputs the
change holds, at the feature and milestone tiers every generator.

A gate never changes the tree it checks: after its comparison, the tree is put back as the check found it (`restore`),
also when the command fails or runs past GENERATOR_TIMEOUT. The restore writes only what the command changed: each
output file and each file git sees changed against HEAD gets the bytes and mode it had before the command, and a file
that wasn't there goes; every other file stays as it is."""
import contextlib, os, pathlib, signal, subprocess

import change
import docs
import gate
import mutants
import workspace

ROOT = pathlib.Path(__file__).resolve().parents[3]  # the repository checked; covers and run read it when they're called
GENERATOR_TIMEOUT = 3600  # seconds, of one generator's command
WILDCARDS = frozenset("*?[")
EXECUTABLE = 0o111  # the mode bits git keeps of a file besides its type


# ---------------------------------------------------------------- what a tier covers

def generators(tier, paths):
    """[(name, generator)] of every generator TIER runs on the change's PATHS, in workspace and data order."""
    out = []
    for ws_dir in workspace.discover(ROOT):
        for name, generator in workspace.load(ROOT, ws_dir).generators.items():
            globs = generator["inputs"] + generator["outputs"]
            if tier != "task" or any(docs.matches_any(p, globs) for p in paths):
                out.append((name, generator))
    return out


def covers(tier, the_change):
    selected = generators(tier, the_change.paths)
    if not selected:
        return change.Skip("no generator's input or output changed")
    return lambda log: run(log, selected)


# ---------------------------------------------------------------- the files

def walk_root(glob):
    """The directory, relative to ROOT, below which the files GLOB matches lie: its components before the first with a
    wildcard, without its last."""
    fixed = []
    for part in glob.split("/")[:-1]:
        if WILDCARDS & set(part):
            break
        fixed.append(part)
    return "/".join(fixed)


def state(rel):
    """(bytes, mode) of the worktree's file REL (relative to ROOT), or None when there is none."""
    path = ROOT / rel
    return (path.read_bytes(), path.stat().st_mode) if path.is_file() else None


def outputs(globs):
    """{path relative to ROOT: state} of every file of the worktree the GLOBS match."""
    found = {}
    for glob in globs:
        for here, dirs, files in os.walk(ROOT / walk_root(glob)):
            dirs[:] = [d for d in dirs if d != ".git"]
            for name in files:
                rel = pathlib.Path(here, name).relative_to(ROOT).as_posix()
                if docs.matches_any(rel, [glob]):
                    found[rel] = state(rel)
    return found


def snapshot(globs):
    """{path: state} of every file the GLOBS match and of every path git sees changed against HEAD (edited, deleted, or
    untracked and not ignored)."""
    files = outputs(globs)
    return files | {rel: state(rel) for rel in change.changed_paths(ROOT, "HEAD") if rel not in files}


def at_head(rel):
    """The state of REL at HEAD, or None when HEAD has no such file."""
    listed = change.checked_git(ROOT, "ls-tree", "-z", "HEAD", "--", rel).split("\0")[0]
    if not listed:
        return None
    mode, _, blob = listed.split("\t")[0].split()
    data = subprocess.run(["git", "cat-file", "blob", blob], cwd=ROOT, stdin=subprocess.DEVNULL, capture_output=True,
                          check=True, timeout=change.GIT_TIMEOUT).stdout
    return data, int(mode, 8)


def same(a, b):
    """Whether the states A and B hold the same file as git sees it: both none, or the same bytes and executable
    bits."""
    if a is None or b is None:
        return a is b
    return a[0] == b[0] and a[1] & EXECUTABLE == b[1] & EXECUTABLE


def restore(before, globs):
    """Put back what changed since the snapshot BEFORE of the GLOBS: a path it holds as it was then, any other path
    the snapshot now holds as HEAD holds it (git saw it unchanged before), or removed when HEAD has none."""
    for rel in sorted(snapshot(globs).keys() | before.keys()):
        want = before[rel] if rel in before else at_head(rel)
        if same(want, state(rel)):
            continue
        path = ROOT / rel
        if want is None:
            path.unlink()
            continue
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(want[0])
        path.chmod(want[1] & 0o7777)


def drift(before, after):
    """The paths whose files differ between the output states BEFORE and AFTER (changed, added, or removed), sorted."""
    return sorted(p for p in before.keys() | after.keys() if not same(before.get(p), after.get(p)))


# ---------------------------------------------------------------- the run

def command(generator):
    """The argv of GENERATOR: a first word with a slash is a path relative to ROOT."""
    first, *rest = generator["command"]
    return [str(ROOT / first) if "/" in first else first, *rest]


def execute(log, argv):
    """The failure of ARGV, run with cwd ROOT and its output to the open file LOG: its exit code other than 0, or its
    timeout; None when it exits with 0. However the wait ends, its whole process group is stopped first (stop_group),
    so no generator still writes while the tree is restored."""
    proc = subprocess.Popen(argv, cwd=ROOT, stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT,
                            start_new_session=True)
    try:
        code = proc.wait(timeout=GENERATOR_TIMEOUT)
    except subprocess.TimeoutExpired:
        return f"timeout after {GENERATOR_TIMEOUT} s"
    finally:
        stop_group(proc)
    return f"exit {code}" if code else None


def stop_group(proc):
    """Stop the process group PROC leads: PROC itself (mutants.terminate), then every member it left behind, also when
    PROC has already ended, or when a signal ends the wait of mutants.terminate; a group with no member left is no
    error."""
    try:
        mutants.terminate(proc)
    finally:
        with contextlib.suppress(ProcessLookupError):
            os.killpg(proc.pid, signal.SIGKILL)
        proc.wait()  # the killed leader, reaped: no zombie stays in its group


def run_one(log, name, generator):
    """The failures of one generator: its command's, then one per drifting output file; the tree restored after."""
    globs = generator["outputs"]
    before = snapshot(globs)
    log.write(f"$ {' '.join(generator['command'])}  # {name}\n")
    log.flush()
    try:
        failure = execute(log, command(generator))
        drifted = drift({p: s for p, s in before.items() if s is not None and docs.matches_any(p, globs)},
                        outputs(globs))
    finally:
        restore(before, globs)
    failures = [f"{name}: {failure}"] if failure else []
    failures += [f"{path}: drifts from its generator {name}" for path in drifted]
    log.write("".join(f"{line}\n" for line in failures) or f"{name}: no drift\n")
    return failures


def run(log, selected):
    """Every generator of SELECTED, also after one fails; the detail names the first failure."""
    failures = []
    with open(log, "a") as f:
        for name, generator in selected:
            failures += run_one(f, name, generator)
    if not failures:
        return True, f"{len(selected)} generator{'s' if len(selected) != 1 else ''}"
    return False, gate.first_failure(failures)


CHECKS = [change.Check("generated", 6, covers)]
