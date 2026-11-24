#!/usr/bin/env python3
"""The callgrind measurement of gate statement 5 and `./x perf-baseline`: Ir per iteration of every workload of the perf
runners the workspace data names (`runners`), compared with the committed baseline (`compare`); `--write-baseline`
measures every runner twice and writes the baseline when the runs agree. Unit-tested in test_cgprofile.py and
test_speed_firmware.py. Per-iteration cost = (Ir(N2) - Ir(N1)) / (N2 - N1), so set-up and translation cancel.

A runner is a perf runner of a workspace's data (`perf-runners.<name>`: `crates`, `package`, `example`, `profile`). It
builds in its workspace's directory into the gate's target directory of that workspace (`target_dir`), answers
`--list` with `<workload>\\t<elements>[\\tlockstep]` lines, and runs `--workload W --iters N`; workload names are unique
across all runners. The baseline (BASELINE) is `{"valgrind": <version>, "figures": {<runner>: {<figure>: <Ir per
iteration>}}}`: its counts hold for the valgrind version that measured them (`valgrind_version`).

    cgprofile.py --write-baseline       measure every workload twice; when the runs agree, write the baseline
"""
import concurrent.futures, json, os, pathlib, re, subprocess, sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/gate"))
import workspace  # noqa: E402

OUT_ROOT = ROOT / "target/profile"
BASELINE = "tools/gate/perf-baseline.json"  # gate statement 5: {"valgrind": ..., "figures": ...}, by ./x perf-baseline
GATE_TARGET = "target/gate"  # below a tree's root: the gate's target directory of each workspace (target_dir)
PERF_ITERS = (10, 40)  # two iteration counts N1 < N2; their difference gives the cost per iteration
PERF_MAX_REGRESSION = 0.02  # a figure may cost at most 2 % more instructions per iteration than the baseline
PERF_MAX_SPREAD = 0.001  # 0.1 %: the two runs of a capture must agree within this
CALLGRIND_ARGS = ("--tool=callgrind",)  # valgrind arguments of every measurement (besides the per-run out file)
# Besides CALLGRIND_ARGS, a workload with a compile thread: one callgrind file per thread, and a fair scheduler
# (without it the worker may starve and the main thread's counts are not representative).
THREAD_ARGS = ("--separate-threads=yes", "--fair-sched=yes")
# A runner marks a lockstep workload `lockstep` in the third column of `--list`. Its figures are `<workload>:main`
# (thread 1) and `<workload>:worker` (the sum of the threads >= 2). A worker figure counts only when its baseline or its
# measured cost is at least max(WORKER_FLOOR_IR, WORKER_FLOOR_SHARE of the main figure): below, a worker's total is noise.
LOCKSTEP_MARK = "lockstep"
MAIN_FIGURE, WORKER_FIGURE = ":main", ":worker"
WORKER_FLOOR_IR, WORKER_FLOOR_SHARE = 50_000, 0.05
BUILD_TIMEOUT, CALLGRIND_TIMEOUT = 2 * 3600, 3600  # seconds: a hung build or workload fails the statement
VALGRIND_PREFIX = "valgrind-"  # `valgrind --version` prints the version after it
ERROR_LINE = re.compile(r"^\s*(error|ERROR|FAIL|TIMEOUT|TOO SLOW|Diff in|thread '.*' panicked|.*: error:|\S+ -- \S*Cargo\.toml:)")


# ---------------------------------------------------------------- the runners

def runners(root, workspaces=None):
    """Every perf runner of the workspaces under ROOT (all of them, or those in the directories WORKSPACES), in
    workspace and data order: {"name", "dir" (its workspace's directory), "package", "example", "profile"}."""
    out = []
    for ws_dir in workspace.discover(root) if workspaces is None else workspaces:
        for name, runner in workspace.load(root, ws_dir).perf_runners.items():
            out.append({"name": name, "dir": ws_dir, **{k: runner[k] for k in ("package", "example", "profile")}})
    return out


def target_dir(root, ws_dir):
    """The gate's target directory of the builds of the workspace in the directory WS_DIR of the tree ROOT."""
    return pathlib.Path(root) / GATE_TARGET / (ws_dir.replace("/", "-") or "root")


def build(log, root, artifact):
    """The binary ARTIFACT names, built in the tree ROOT in its workspace's directory into its target_dir, or None when
    it does not build. ARTIFACT: `dir` (its workspace's directory), `package`, `profile`, and either `example` (a perf
    runner, an entry of `runners`) or `bin` (a board binary)."""
    kind = "example" if "example" in artifact else "bin"
    target = target_dir(root, artifact["dir"])
    argv = ["cargo", "build", "--profile", artifact["profile"], "-p", artifact["package"], f"--{kind}", artifact[kind],
            "--target-dir", str(target)]
    with open(log, "a") as f:
        f.write(f"$ {' '.join(argv)}\n")
        f.flush()
        try:
            rc = subprocess.run(argv, cwd=pathlib.Path(root) / artifact["dir"], stdin=subprocess.DEVNULL, stdout=f,
                                stderr=subprocess.STDOUT, timeout=BUILD_TIMEOUT).returncode
        except subprocess.TimeoutExpired:
            f.write(f"timeout after {BUILD_TIMEOUT} s\n")
            return None
    if rc:
        return None
    return target / artifact["profile"] / ("examples" if kind == "example" else "") / artifact[kind]


def build_runners(log, root, selected):
    """{runner name: binary} of the runners SELECTED, built in the tree ROOT; a RuntimeError naming the example of the
    first that does not build."""
    binaries = {}
    for runner in selected:
        binary = build(log, root, runner)
        if binary is None:
            raise RuntimeError(f"runner {runner['example']} does not build (log: {log})")
        binaries[runner["name"]] = binary
    return binaries


def valgrind_version():
    """The version of the valgrind on PATH: what `valgrind --version` prints, without VALGRIND_PREFIX."""
    out = subprocess.run(["valgrind", "--version"], stdin=subprocess.DEVNULL, capture_output=True, text=True,
                         check=True, timeout=60).stdout.strip()
    return out.removeprefix(VALGRIND_PREFIX)


# ---------------------------------------------------------------- the measurement

def first_error_line(text):
    """The first line of TEXT that reads as an error of cargo, rustc, rustfmt, nextest or cargo-machete, else the last."""
    lines = [line.rstrip() for line in text.splitlines() if line.strip()]
    for line in lines:
        if ERROR_LINE.match(line):
            return line.strip()
    return lines[-1].strip() if lines else ""


def callgrind_total(text):
    """Total instruction count (Ir) of a callgrind output file."""
    m = re.search(r"^totals: (\d+)$", text, re.M)
    if m is None:
        raise ValueError("callgrind output has no 'totals:' line")
    return int(m.group(1))


def thread_files(out):
    """{thread number: path} of the callgrind files of one run: `out` itself without --separate-threads,
    `out-01`, `out-02`, ... with it (thread 1 is the main thread; `out` itself is then only the sum, not used)."""
    found = {}
    for p in out.parent.glob(out.name + "-*"):
        m = re.fullmatch(r"-(\d+)", p.name[len(out.name):])
        if m:
            found[int(m.group(1))] = p
    return found or ({1: out} if out.is_file() else {})


def runner_workloads(binaries):
    """({workload: binary}, {workload: throughput elements per iteration}, {lockstep workloads}) from `--list` of each
    binary: `<workload>\t<elements>[\t<mark>]`."""
    owner, elements, lockstep = {}, {}, set()
    for binary in binaries:
        out = subprocess.run([str(binary), "--list"], stdin=subprocess.DEVNULL, capture_output=True, text=True, check=True,
                             timeout=CALLGRIND_TIMEOUT).stdout
        for name, n, *mark in (line.split("\t") for line in out.splitlines()):
            if name in owner:
                raise ValueError(f"workload {name} is in {owner[name].name} and {binary.name}")
            owner[name], elements[name] = binary, int(n)
            if LOCKSTEP_MARK in mark:
                lockstep.add(name)
    return owner, elements, frozenset(lockstep)


def callgrind_ir(binary, workload, iters, out, threaded):
    """{figure: Ir} of one callgrind run: {workload: total}, or for a lockstep workload (THREADED) thread 1 as
    `<workload>:main` and the sum of the threads >= 2 as `<workload>:worker` (0 if the run started none)."""
    remove_outputs(out)
    try:
        r = subprocess.run([*valgrind_argv(threaded, out), str(binary), "--workload", workload, "--iters", str(iters)],
                           stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=CALLGRIND_TIMEOUT)
    except subprocess.TimeoutExpired:
        raise RuntimeError(f"callgrind {workload} --iters {iters}: timeout after {CALLGRIND_TIMEOUT} s") from None
    if r.returncode != 0:
        raise RuntimeError(f"callgrind {workload} --iters {iters}: exit {r.returncode}: {first_error_line(r.stderr)}")
    if not threaded:
        return {workload: callgrind_total(out.read_text(errors="replace"))}
    totals = {t: callgrind_total(p.read_text(errors="replace")) for t, p in thread_files(out).items()}
    if 1 not in totals:
        raise RuntimeError(f"callgrind {workload} --iters {iters}: no output of the main thread for {out}")
    return {workload + MAIN_FIGURE: totals[1], workload + WORKER_FIGURE: sum(ir for t, ir in totals.items() if t >= 2)}


def measure_costs(binaries, out_dir):
    """{runner name: {figure: Ir per iteration}} of every workload of the built runners BINARIES ({runner name:
    binary}), one run per iteration count; callgrind's files go to OUT_DIR. Instruction counts do not depend on load,
    so the runs go in parallel."""
    out_dir.mkdir(parents=True, exist_ok=True)
    owner, _, lockstep = runner_workloads(binaries.values())
    name_of = {binary: name for name, binary in binaries.items()}
    (n1, n2) = PERF_ITERS

    def run(job):
        w, n = job
        return callgrind_ir(owner[w], w, n, out_dir / f"{w.replace('/', '_')}-{n}.cg", w in lockstep)

    jobs = [(w, n) for w in owner for n in PERF_ITERS]
    with concurrent.futures.ThreadPoolExecutor(len(os.sched_getaffinity(0))) as pool:
        irs = list(pool.map(run, jobs))
    by_n = {n: {} for n in PERF_ITERS}
    for (w, n), figures in zip(jobs, irs):
        by_n[n].update({f: (w, ir) for f, ir in figures.items()})
    costs = {name: {} for name in binaries}
    for f, (w, low) in by_n[n1].items():
        costs[name_of[owner[w]]][f] = (by_n[n2][f][1] - low) / (n2 - n1)
    return costs


def flat(figures):
    """{figure: Ir} of FIGURES by runner ({runner: {figure: Ir}}); figure names are unique across runners."""
    return {f: ir for by_figure in figures.values() for f, ir in by_figure.items()}


def counted(figure, baseline, cost):
    """False for a worker figure whose baseline cost and measured COST are both below its floor, max(WORKER_FLOOR_IR,
    WORKER_FLOOR_SHARE of the main figure): it is listed, not compared."""
    if not figure.endswith(WORKER_FIGURE):
        return True
    main = baseline.get(figure[:-len(WORKER_FIGURE)] + MAIN_FIGURE, 0)
    return max(baseline[figure], cost) >= max(WORKER_FLOOR_IR, WORKER_FLOOR_SHARE * main)


def compare(baseline, costs):
    """(failures, table lines) of the measured COSTS against BASELINE (both {figure: Ir}). A figure fails when it is
    over the limit, not positive, or on one side only: a new or removed workload updates the file on the branch, so it
    shows in the diff. No figure on either side fails too: the comparison measured nothing."""
    if not baseline and not costs:
        return ["no figures: nothing measured, nothing in the baseline"], []
    failures, table = [], []
    for figure in sorted(set(baseline) | set(costs)):
        base, cost = baseline.get(figure), costs.get(figure)
        if base is None or cost is None:
            side = "no baseline" if base is None else "in the baseline, not measured"
            failures.append(f"{figure}: {side} (./x perf-baseline updates the file)")
            continue
        table.append(f"{figure}\t{base:.0f}\t{cost:.0f}\t{100 * (cost - base) / base if base else 0:+.2f} %")
        if not counted(figure, baseline, cost):
            continue
        if cost <= 0:
            failures.append(f"{figure}: {cost:.0f} Ir/iteration (not positive)")
        elif cost - base > base * PERF_MAX_REGRESSION:
            change = f"+{100 * (cost - base) / base:.2f} %" if base > 0 else "up from nothing"
            failures.append(f"{figure}: {cost:.0f} Ir/iteration, baseline {base:.0f}: {change} "
                            f"(limit {100 * PERF_MAX_REGRESSION:g} %)")
    return failures, table


def disagreeing(first, second):
    """The figures of two capture runs ({figure: Ir}) that differ by more than PERF_MAX_SPREAD (a worker figure only
    above its floor)."""
    return [f for f in sorted(first) if counted(f, first, second[f])
            and abs(first[f] - second[f]) > PERF_MAX_SPREAD * max(abs(first[f]), abs(second[f]))]


def write_baseline(out_dir, log, path):
    """`./x perf-baseline`: build every runner of the tree ROOT, measure each twice, and write the baseline to PATH when
    the runs agree."""
    binaries = build_runners(log, ROOT, runners(ROOT))
    first, second = measure_costs(binaries, out_dir / "1"), measure_costs(binaries, out_dir / "2")
    if differ := disagreeing(flat(first), flat(second)):
        pairs = "; ".join(f"{f}: {flat(first)[f]:.0f}, {flat(second)[f]:.0f}" for f in differ)
        raise RuntimeError(f"the two runs disagree, nothing written: {pairs}")
    figures = {name: {f: round(c, 1) for f, c in sorted(by_figure.items())} for name, by_figure in second.items()}
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps({"valgrind": valgrind_version(), "figures": figures}, indent=1) + "\n")


# ---------------------------------------------------------------- running

def valgrind_argv(threaded, out):
    """callgrind arguments: a run with a compile thread (`threaded`) reports its threads separately and schedules
    them fairly (THREAD_ARGS: without --fair-sched the worker may starve and the main thread's counts are not
    representative)."""
    return ["valgrind", *CALLGRIND_ARGS, *(THREAD_ARGS if threaded else ()), f"--callgrind-out-file={out}"]


def remove_outputs(out):
    """Delete the callgrind files of an earlier run with the same `out` (`out` and every `out-*`), so only the files
    of the next run are parsed (a stale `out-NN` would otherwise win over a fresh `out`)."""
    for p in [out, *out.parent.glob(out.name + "-*")]:
        p.unlink(missing_ok=True)


def main(argv=None):
    """`./x perf-baseline`: cgprofile.py --write-baseline. Any other arguments, and a failure of the capture (a runner
    that does not build, a missing or failing valgrind, a runner's `--list` that fails, a workload in two runners, or
    two runs that disagree), are one line `cgprofile: ...`, exit 1."""
    if (sys.argv[1:] if argv is None else argv) != ["--write-baseline"]:
        sys.exit("cgprofile: usage: cgprofile.py --write-baseline (./x perf-baseline)")
    out_dir = OUT_ROOT / "baseline"
    out_dir.mkdir(parents=True, exist_ok=True)
    try:
        write_baseline(out_dir, out_dir / "build.log", ROOT / BASELINE)
    except (RuntimeError, ValueError, OSError, subprocess.SubprocessError) as e:
        sys.exit(f"cgprofile: {' '.join(str(e).split())}")
    print(f"wrote {BASELINE}")


if __name__ == "__main__":
    main()
