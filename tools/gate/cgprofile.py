#!/usr/bin/env python3
"""The callgrind measurement of gate statement 5: Ir per iteration of every workload of the perf runners, compared with
the committed baseline (`compare`), and `./x perf-baseline` (`--write-baseline`), which measures twice and writes the
baseline when the runs agree. Runs inside `./x env`; unit-tested in test_cgprofile.py. Per-iteration cost =
(Ir(N2) - Ir(N1)) / (N2 - N1), so set-up and translation cancel.

    cgprofile.py --write-baseline       measure every workload twice; when the runs agree, write the baseline
"""
import concurrent.futures, json, os, pathlib, re, subprocess, sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
TARGET = pathlib.Path(os.environ.get("CARGO_TARGET_DIR") or ROOT / "target")
OUT_ROOT = ROOT / "target/profile"
BASELINE = "tools/gate/perf-baseline.json"  # gate statement 5: {figure: Ir per iteration}, written by ./x perf-baseline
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
# The fixed-iteration runners (workload names are unique across them): the JIT microbenchmarks and the machine workloads.
PERF_RUNNERS = [{"example": "perf_runner", "package": "sim-engine"},
                {"example": "machine_perf_runner", "package": "sim-board-stm32u585"}]
PERF_PROFILE = "gate"  # Cargo profile of both runners (Cargo.toml: release without LTO)
ERROR_LINE = re.compile(r"^\s*(error|ERROR|FAIL|TIMEOUT|TOO SLOW|Diff in|thread '.*' panicked|.*: error:|\S+ -- \S*Cargo\.toml:)")


# ---------------------------------------------------------------- the gate's measurement (statement 5)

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


def build_runner(log, profile, runner):
    """Build of the perf runner (an entry of PERF_RUNNERS) in this tree; returns the binary, or None if it does not build."""
    argv = ["cargo", "build", "--profile", profile, "-p", runner["package"], "--example", runner["example"]]
    with log.open("a") as f:
        f.write(f"$ {' '.join(argv)}\n")
        f.flush()
        try:
            rc = subprocess.run(argv, cwd=ROOT, stdin=subprocess.DEVNULL, stdout=f, stderr=subprocess.STDOUT,
                                timeout=BUILD_TIMEOUT).returncode
        except subprocess.TimeoutExpired:
            f.write(f"timeout after {BUILD_TIMEOUT} s\n")
            return None
    return TARGET / profile / "examples" / runner["example"] if rc == 0 else None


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


def measure_costs(out_dir, log):
    """{figure: Ir per iteration} of every workload of the runners of this tree, one run per iteration count. Instruction
    counts do not depend on load, so the runs go in parallel. RuntimeError when a runner does not build."""
    out_dir.mkdir(parents=True, exist_ok=True)
    binaries = [build_runner(log, PERF_PROFILE, r) for r in PERF_RUNNERS]
    for runner, binary in zip(PERF_RUNNERS, binaries):
        if binary is None:
            raise RuntimeError(f"runner {runner['example']} does not build (log: {log})")
    owner, _, lockstep = runner_workloads(binaries)
    (n1, n2) = PERF_ITERS

    def run(job):
        w, n = job
        return callgrind_ir(owner[w], w, n, out_dir / f"{w.replace('/', '_')}-{n}.cg", w in lockstep)

    jobs = [(w, n) for w in owner for n in PERF_ITERS]
    with concurrent.futures.ThreadPoolExecutor(len(os.sched_getaffinity(0))) as pool:
        irs = list(pool.map(run, jobs))
    by_n = {n: {} for n in PERF_ITERS}
    for (_, n), figures in zip(jobs, irs):
        by_n[n].update(figures)
    return {f: (by_n[n2][f] - by_n[n1][f]) / (n2 - n1) for f in by_n[n1]}


def counted(figure, baseline, cost):
    """False for a worker figure whose baseline cost and measured COST are both below its floor, max(WORKER_FLOOR_IR,
    WORKER_FLOOR_SHARE of the main figure): it is listed, not compared."""
    if not figure.endswith(WORKER_FIGURE):
        return True
    main = baseline.get(figure[:-len(WORKER_FIGURE)] + MAIN_FIGURE, 0)
    return max(baseline[figure], cost) >= max(WORKER_FLOOR_IR, WORKER_FLOOR_SHARE * main)


def compare(baseline, costs):
    """(failures, table lines) of the measured COSTS against BASELINE. A figure fails when it is over the limit, not
    positive, or on one side only: a new or removed workload updates the file on the branch, so it shows in the diff. No
    figure on either side fails too: the comparison measured nothing."""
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
    """The figures of two capture runs that differ by more than PERF_MAX_SPREAD (a worker figure only above its floor)."""
    return [f for f in sorted(first) if counted(f, first, second[f])
            and abs(first[f] - second[f]) > PERF_MAX_SPREAD * max(abs(first[f]), abs(second[f]))]


def write_baseline(out_dir, log, path):
    """`./x perf-baseline`: measure the tree twice and write {figure: Ir per iteration} to PATH when the runs agree."""
    first = measure_costs(out_dir / "1", log)
    second = measure_costs(out_dir / "2", log)
    if differ := disagreeing(first, second):
        lines = [f"{f}: {first[f]:.0f}, {second[f]:.0f}" for f in differ]
        raise SystemExit("perf-baseline: the two runs disagree, nothing written:\n" + "\n".join(lines))
    path.write_text(json.dumps({f: round(c, 1) for f, c in sorted(second.items())}, indent=1) + "\n")
    return first, second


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
    """`./x perf-baseline`: cgprofile.py --write-baseline. Any other arguments are a one-line error, exit 1."""
    if (sys.argv[1:] if argv is None else argv) != ["--write-baseline"]:
        sys.exit("cgprofile: usage: cgprofile.py --write-baseline (./x perf-baseline)")
    out_dir = OUT_ROOT / "baseline"
    out_dir.mkdir(parents=True, exist_ok=True)
    write_baseline(out_dir, out_dir / "build.log", ROOT / BASELINE)
    print(f"wrote {BASELINE}")


if __name__ == "__main__":
    main()
