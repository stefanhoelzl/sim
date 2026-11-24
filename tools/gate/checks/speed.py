"""The speed checks of gate statement 5 (specs/planned/process-tooling/gate-tiers.md, "The checks by tier": speed, cache
misses, and wall clock A/B), on the perf runners of the workspace data (cgprofile.runners).
- `speed`: callgrind Ir per iteration of each workload. At the task tier on the runners whose crates the change
  touches, at the feature tier on every runner of a touched workspace, each against the committed baseline
  (cgprofile.BASELINE, 2 %), which holds only for the valgrind version that measured it; at the milestone tier on
  every runner, against the targets file a `Targets:` line of the milestone's files names.
- `cache-misses`: cachegrind on the runners `speed` measures at the feature and milestone tiers; reported, never
  compared.
- `wall-clock`: at the milestone tier every runner built from HEAD and from the base, the base in a temporary worktree
  of its own, and each workload run several times per binary, the two sides interleaved; reported, never compared."""
import json, pathlib, shutil, statistics, subprocess, tempfile, time

import cgprofile
import change
import gate
import oracle
import workspace

ROOT = pathlib.Path(__file__).resolve().parents[3]  # the repository checked; covers and run read it when they're called
TARGETS = "Targets:"  # the label of the line of a milestone's file that names its targets file
CACHEGRIND_ARGS = ("--tool=cachegrind", "--cache-sim=yes")
REPEATS = 3  # runs of each workload per binary in the wall clock A/B
RUN_TIMEOUT = cgprofile.CALLGRIND_TIMEOUT  # seconds, of one cachegrind or wall clock run


# ---------------------------------------------------------------- what a tier covers

def touched_workspaces(paths):
    """{workspace directory: its touched crates} of every workspace under ROOT that PATHS touch."""
    out = {}
    for ws_dir in workspace.discover(ROOT):
        if crates := change.crates_of(workspace.load(ROOT, ws_dir), paths):
            out[ws_dir] = set(crates)
    return out


def selected_runners(tier, paths):
    """The runners a tier measures: at the task tier those whose crates meet the touched crates of their workspace, at
    the feature tier every runner of a touched workspace, at the milestone tier every runner."""
    if tier == "milestone":
        return cgprofile.runners(ROOT)
    touched = touched_workspaces(paths)
    selected = []
    for ws_dir, crates in touched.items():
        data = workspace.load(ROOT, ws_dir).perf_runners
        selected += [r for r in cgprofile.runners(ROOT, [ws_dir])
                     if tier == "feature" or crates & set(data[r["name"]]["crates"])]
    return selected


def targets_file(plans):
    """The path, relative to ROOT, the first `Targets:` line of the milestone's files PLANS names, or None."""
    for plan in plans:
        for _, words in oracle.labeled_lines((ROOT / plan).read_text(encoding="utf-8"), TARGETS):
            if words:
                return words[0]
    return None


NO_RUNNER = change.Skip("no perf runner")  # no workspace has a perf runner
NO_RUNNER_TOUCHED = change.Skip("no runner touched")  # runners exist, the tier selects none


def speed_covers(tier, the_change):
    if not cgprofile.runners(ROOT):
        return NO_RUNNER
    if tier == "milestone":
        path = targets_file(the_change.plans)
        if path is None:
            return change.Skip("no targets file: no `Targets:` line in the milestone's files")
        return lambda log: run_targets(log, path)
    selected = selected_runners(tier, the_change.paths)
    if not selected:
        return NO_RUNNER_TOUCHED
    return lambda log: run_baseline(log, selected)


def cache_misses_covers(tier, the_change):
    if tier == "task":
        return change.Skip("cache misses are reported at the feature and milestone tiers")
    if not cgprofile.runners(ROOT):
        return NO_RUNNER
    selected = selected_runners(tier, the_change.paths)
    if not selected:
        return NO_RUNNER_TOUCHED
    return lambda log: run_cache_misses(log, selected)


def wall_clock_covers(tier, the_change):
    if tier != "milestone":
        return change.Skip("the wall clock A/B runs at the milestone tier")
    if not cgprofile.runners(ROOT):
        return NO_RUNNER
    return lambda log: run_wall_clock(log, the_change.base)


# ---------------------------------------------------------------- speed

def scratch(log, name):
    """A directory next to LOG for the measurement NAME's files."""
    return pathlib.Path(log).with_name(f"{pathlib.Path(log).stem}-{name}")


def measured(log, selected):
    """{runner: {figure: Ir per iteration}} of the runners SELECTED, built in ROOT."""
    binaries = cgprofile.build_runners(log, ROOT, selected)
    return cgprofile.measure_costs(binaries, scratch(log, "callgrind"))


def baseline_figures(selected):
    """(the baseline's figures of the runners SELECTED as {figure: Ir}, None) or (None, the failure): a missing
    baseline, one of another valgrind version than the installed one, or one with a runner no workspace's data names
    (a stale runner, which ./x perf-baseline drops)."""
    path = ROOT / cgprofile.BASELINE
    if not path.exists():
        return None, f"{cgprofile.BASELINE} missing (./x perf-baseline)"
    baseline, installed = json.loads(path.read_text()), cgprofile.valgrind_version()
    if "valgrind" not in baseline:
        return None, (f"{cgprofile.BASELINE} names no valgrind version: recapture it with ./x perf-baseline "
                      f"(installed: valgrind {installed})")
    if baseline["valgrind"] != installed:
        return None, (f"{cgprofile.BASELINE} is of valgrind {baseline['valgrind']}, installed is {installed}: "
                      f"recapture it with ./x perf-baseline")
    if stale := sorted(set(baseline["figures"]) - {r["name"] for r in cgprofile.runners(ROOT)}):
        return None, f"stale baseline runner: {stale[0]} (./x perf-baseline drops it)"
    return cgprofile.flat({r["name"]: baseline["figures"].get(r["name"], {}) for r in selected}), None


def run_baseline(log, selected):
    """Each figure of the runners SELECTED against its baseline figure (cgprofile.compare)."""
    expected, failure = baseline_figures(selected)
    if failure:
        return gate.reported(log, [failure], [])
    try:
        costs = cgprofile.flat(measured(log, selected))
    except RuntimeError as e:
        return gate.reported(log, [str(e)], [])
    failures, table = cgprofile.compare(expected, costs)
    return gate.reported(log, failures, ["figure\tbaseline\ttree\tchange", *table])


def target_failures(targets, costs):
    """(failures, table lines) of the measured COSTS against their highest TARGETS (both {figure: Ir}): a figure over
    its target and a target figure not measured fail; a measured figure without a target is listed only."""
    failures, table = [], []
    for figure in sorted(set(targets) | set(costs)):
        target, cost = targets.get(figure), costs.get(figure)
        if cost is None:
            failures.append(f"{figure}: a target, not measured")
        elif target is None:
            table.append(f"{figure}\t-\t{cost:.0f}\tno target")
        else:
            table.append(f"{figure}\t{target:.0f}\t{cost:.0f}")
            if cost > target:
                failures.append(f"{figure}: {cost:.0f} Ir/iteration, over its target {target:.0f}")
    return failures, table


def run_targets(log, path):
    """Every runner's figures against the targets file PATH (relative to ROOT): `{"figures": {runner: {figure: highest
    Ir per iteration}}}`."""
    if not (ROOT / path).is_file():
        return gate.reported(log, [f"the targets file {path} does not exist"], [])
    targets = cgprofile.flat(json.loads((ROOT / path).read_text())["figures"])
    try:
        costs = cgprofile.flat(measured(log, cgprofile.runners(ROOT)))
    except RuntimeError as e:
        return gate.reported(log, [str(e)], [])
    failures, table = target_failures(targets, costs)
    return gate.reported(log, failures, ["figure\ttarget\ttree", *table])


# ---------------------------------------------------------------- cache misses

def cachegrind_summary(binary, workload, out):
    """The line `<workload>\t<event>=<count>...` of one cachegrind run of WORKLOAD, from its output file OUT; a
    RuntimeError when the run fails."""
    argv = ["valgrind", *CACHEGRIND_ARGS, f"--cachegrind-out-file={out}", str(binary), "--workload", workload,
            "--iters", str(cgprofile.PERF_ITERS[-1])]
    r = subprocess.run(argv, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=RUN_TIMEOUT)
    if r.returncode:
        raise RuntimeError(f"cachegrind {workload}: exit {r.returncode}: {cgprofile.first_error_line(r.stderr)}")
    lines = out.read_text().splitlines()
    fields = dict(line.split(": ", 1) for line in lines if line.startswith(("events:", "summary:")))
    counts = zip(fields["events"].split(), fields["summary"].split())
    return f"{workload}\t" + " ".join(f"{event}={count}" for event, count in counts)


def run_cache_misses(log, selected):
    """Cachegrind on each workload of the runners SELECTED, one line each in LOG."""
    out_dir = scratch(log, "cachegrind")
    out_dir.mkdir(parents=True, exist_ok=True)
    try:
        binaries = cgprofile.build_runners(log, ROOT, selected)
        owner, _, _ = cgprofile.runner_workloads(binaries.values())
        lines = [cachegrind_summary(binary, w, out_dir / f"{w.replace('/', '_')}.cg") for w, binary in owner.items()]
    except RuntimeError as e:
        return gate.reported(log, [str(e)], [])
    return gate.reported(log, [], lines)


# ---------------------------------------------------------------- wall clock A/B

def wall_seconds(binary, workload):
    """The wall clock seconds of one run of WORKLOAD on BINARY; a RuntimeError when it fails."""
    start = time.perf_counter()
    r = subprocess.run([str(binary), "--workload", workload, "--iters", str(cgprofile.PERF_ITERS[-1])],
                       stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=RUN_TIMEOUT)
    seconds = time.perf_counter() - start
    if r.returncode:
        raise RuntimeError(f"{workload}: exit {r.returncode}: {cgprofile.first_error_line(r.stderr)}")
    return seconds


def interleaved(base, head):
    """The A/B lines of the workloads of both sides ({workload: binary} each): each workload runs REPEATS times per
    side, base and HEAD in turn; a workload of one side only is listed."""
    lines = ["workload\tbase s\tHEAD s\tchange"]
    for workload in sorted(set(base) | set(head)):
        if workload not in base or workload not in head:
            lines.append(f"{workload}\tonly in {'HEAD' if workload in head else 'the base'}")
            continue
        times = {"base": [], "head": []}
        for _ in range(REPEATS):
            times["base"].append(wall_seconds(base[workload], workload))
            times["head"].append(wall_seconds(head[workload], workload))
        b, h = statistics.median(times["base"]), statistics.median(times["head"])
        lines.append(f"{workload}\t{b:.3f}\t{h:.3f}\t{100 * (h - b) / b if b else 0:+.1f} %")
    return lines


def workloads(log, root):
    """{workload: binary} of every runner of the tree ROOT, built there."""
    return cgprofile.runner_workloads(cgprofile.build_runners(log, root, cgprofile.runners(root)).values())[0]


def run_wall_clock(log, base):
    """Every runner built from HEAD in ROOT and from the commit BASE in a temporary worktree of its own (outside ROOT,
    its target directory inside it), both removed after; their workloads run interleaved (interleaved). A failure of
    the run comes first in the detail, a failure of the removal after it, so the removal never hides the cause."""
    tmp = pathlib.Path(tempfile.mkdtemp(prefix="sim-gate-ab-"))
    tree, failures, lines = tmp / "tree", [], []
    try:
        change.checked_git(ROOT, "worktree", "add", "--detach", "--quiet", str(tree), base)
        lines = interleaved(workloads(log, tree), workloads(log, ROOT))
    except (RuntimeError, ValueError, OSError, subprocess.SubprocessError, change.GitError) as e:
        failures.append(str(e))
    finally:
        failures += removal_failures(tmp)
    return gate.reported(log, failures, lines)


def removal_failures(tmp):
    """Remove the temporary directory TMP with the worktree in it, and git's record of that worktree (`worktree
    prune` drops the record of a worktree whose directory is gone); the failures, each one line."""
    failures = []
    try:
        shutil.rmtree(tmp)
    except OSError as e:
        failures.append(f"the base worktree {tmp} is left: {e.strerror or e}")
    try:
        change.checked_git(ROOT, "worktree", "prune")
    except change.GitError as e:
        failures.append(str(e))
    return failures


CHECKS = [change.Check("speed", 5, speed_covers), change.Check("cache-misses", 5, cache_misses_covers),
          change.Check("wall-clock", 5, wall_clock_covers)]
