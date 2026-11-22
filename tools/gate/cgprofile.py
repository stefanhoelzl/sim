#!/usr/bin/env python3
"""./x profile: callgrind cost per iteration of a perf workload, grouped into buckets (tools/bench/README.md
"Profiling"). Runs inside `./x env`; the pure logic (parser, buckets, two-count difference) is unit-tested in
test_cgprofile.py.

    ./x profile <workload>... [--prof gate|release] [--config production|compile-first|interpret-only
                [--lockstep L]] [--iters N1,N2]
                [--events-per-iter K] [--rules FILE] [--tag TAG] [--top K] [--jobs J]
    ./x profile --test <test binary>[:<filter>] [--prof ...]       one run of a cargo test (no iteration difference)
    ./x perf-baseline       measure every workload twice; when the runs agree, write the baseline of gate statement 5

Per-iteration cost = (Ir(N2) - Ir(N1)) / (N2 - N1), per function (self cost) and in total, so set-up and translation
cancel. Without --config a workload runs as the speed check measures it (machine workloads: production with the virtual
worker, --lockstep 5120 guest cycles; the `.compile` guard: compile-first). Output in target/profile/<tag>/ (default tag
`<prof>-<config>`, `gate` without --config): callgrind files, logs, report.md, report.json.
"""
import argparse, concurrent.futures, json, os, pathlib, re, subprocess, sys
from collections import defaultdict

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
OUT_ROOT = ROOT / "target/profile"
CONFIGS = ("production", "compile-first", "interpret-only")  # the runner's --config values
# (bucket, sub-label, regex on the demangled function name); the first matching rule takes a function's self cost,
# so the buckets add up to the total (A-profile-v1, specs/archive/reviews/2026-10-25-profile-v1.md at 922dd838). Generated code is the
# unsymbolized `0x...` addresses. Inlined code stays with the function that contains it.
RULES = [
    ("jit_guest", "generated code", r"^0x[0-9a-f]+$"),
    ("compile", "compile", r"cranelift|regalloc2|sim_engine::lower|sim_engine::runtime::code|Jit<.*>>::translate|"
                           r"^<?sim_isa_thumb|^<?sim_ir::|sim_engine::(ssa|opt|decode|frontend)|cranelift_"),
    ("input", "input restore/compare", r"restore_inputs|settle_inputs|Restore as|Restore>|visit_input|"
                                        r"Input<|clock::Clock>::.*input|LiveInputs"),
    ("output", "output evaluation/reconcile", r"Book>::after|Instance<.*>>::collect|visit_outputs|Slot>::effects|"
                                              r"take_warnings|end_round|Warn"),
    ("agenda", "agenda", r"Agenda"),
    ("agenda", "timer queue/lines", r"TimerQueue|visit_clock_timers|update_lines|ClockTimer|sim_periph::timer"),
    ("agenda", "machine instant", r"System>::(instant|fire_line)|BitSet|MachineHost>::(handle|slot|catch_up_before)|"
                                  r"sim_machine::host::refresh|catch_up_writers"),
    ("periph", "deferral (framework)", r"sim_periph::deferral"),
    ("clock", "clock arithmetic", r"clock::Clock|ClockDomain|__udivti3|__umodti3|sim_periph::clock|sim_time::"),
    ("nvic", "NVIC/exception", r"sim_cortex_m::exceptions|ExceptionBits|handle_exception_transitions|pop_stack|"
                               r"push_words|^<?sim_cortex_m"),
    ("mmio", "block-side handler/trampoline", r"Handler<|handler::local|load_trampoline|store_trampoline"),
    ("mmio", "access glue (RunEnv/System/Host)", r"RunEnv<.*>>::access|System>::(cpu_access|access_time|ends_block)|"
                                                r"MachineHost>::(access|run|routed|dispatch|answer|dynamic|observed)|"
                                                r"Lent as|CoreAccesses|TapHit|observers|sim_machine::table|Routes|"
                                                r"sim_machine::wire|sim_machine::bus|sim_periph::layer|Layer>"),
    ("mmio", "slot register dispatch", r"Registers>::of|RegMut|regs::block|read_pure_at|write_at|RegisterMethods>::"
                                         r"|sim_periph::regs|sim_periph::instance"),
    ("dispatch", "dispatch loop", r"Jit<.*>>::drive|CodeModule>::entry|Machine<.*>>::(run_for|execute)|System>::"
                                  r"(plan_core|plan|begin_run)|Env>::helper|on_exit|System>::(cpu_time|end_run|first_access)"),
    ("dispatch", "code cache", r"sim_engine::cache|Blocks>"),
    ("dispatch", "guest memory", r"GuestMemory|GuestMem>"),
    ("periph", "model", r"sim_periph_stm32|sim_periph_generic|sim_board"),
    # Copies apart from allocation: a hot path may copy, but must not allocate (coding guidelines "Runtime hygiene").
    ("libc", "libc/copy", r"memcpy|memset|memmove"),
    ("libc", "libc/alloc", r"malloc|free|alloc::|core::ptr::drop_glue|realloc"),
]
OTHER = ("other", "other")


# ---------------------------------------------------------------- pure logic (unit-tested)

def parse_callgrind(text):
    """(total Ir, {function: self Ir}) of a callgrind out file. Cost lines after `calls=` are the inclusive cost
    of a call and are not self cost. Function names are compressed (`(id) name`, later `(id)`)."""
    names, self_, total = {}, defaultdict(int), 0
    cur, in_call = None, False

    def name_of(token):
        m = re.match(r"\((\d+)\)(?: (.*))?$", token)
        if m is None:
            return token
        if m.group(2):
            names[m.group(1)] = m.group(2)
        return names.get(m.group(1), m.group(1))

    for line in text.splitlines():
        if line.startswith("fn="):
            cur, in_call = name_of(line[3:]), False
        elif line.startswith("cfn="):
            name_of(line[4:])  # registers a compressed name; the callee's cost is its own self cost
        elif line.startswith("calls="):
            in_call = True
        elif line.startswith("totals:"):
            total = int(line.split()[1])
        elif line and (line[0].isdigit() or line[0] in "+-*"):
            parts = line.split()
            if len(parts) >= 2:
                if in_call:
                    in_call = False
                else:
                    self_[cur] += int(parts[1])
    return total, dict(self_)


def per_iteration(low, high, n1, n2):
    """Per-iteration cost: (high - low) / (n2 - n1) for a number or, per key, for two {key: number} dicts (a key
    missing on one side counts 0)."""
    span = n2 - n1
    if span <= 0:
        raise ValueError(f"iteration counts must increase: {n1}, {n2}")
    if isinstance(low, dict):
        return {k: (high.get(k, 0) - low.get(k, 0)) / span for k in set(low) | set(high)}
    return (high - low) / span


def load_rules(text):
    """Rules from a file: one `bucket<TAB>sub-label<TAB>regex` per line (`#` comments, blank lines skipped)."""
    rules = []
    for n, line in enumerate(text.splitlines(), 1):
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        parts = line.split("\t")
        if len(parts) != 3:
            raise ValueError(f"rules line {n}: expected bucket<TAB>sub-label<TAB>regex")
        re.compile(parts[2])
        rules.append(tuple(parts))
    return rules


def classify(name, rules=RULES):
    """(bucket, sub-label) of a function: the first rule whose regex matches; model code is split per model."""
    for bucket, sub, rx in rules:
        if re.search(rx, name):
            if bucket == "periph":
                m = re.search(r"sim_periph_(?:stm32|generic)::(?:\w+::)?(\w+)", name)
                return bucket, (m.group(1) if m else sub)
            return bucket, sub
    return OTHER


def group(self_, rules=RULES):
    """({bucket: cost}, {(bucket, sub): cost}) of a {function: cost} dict; the buckets add up to the sum."""
    by_bucket, by_sub = defaultdict(float), defaultdict(float)
    for name, cost in self_.items():
        b, s = classify(name, rules)
        by_bucket[b] += cost
        by_sub[(b, s)] += cost
    return dict(by_bucket), dict(by_sub)


def thread_costs(low, high, n1, n2):
    """{thread: (per-iteration total, per-iteration {function: self})} from the per-thread parses (total, self) of
    the two runs ({thread: (total, self)} each); a thread that only one run has counts 0 in the other."""
    out = {}
    for t in sorted(set(low) | set(high)):
        lt, ls = low.get(t, (0, {}))
        ht, hs = high.get(t, (0, {}))
        out[t] = (per_iteration(lt, ht, n1, n2), per_iteration(ls, hs, n1, n2))
    return out


def format_table(title, total, self_, rules=RULES, per=None, top=0, min_share=0.002):
    """Markdown lines: the bucket table of one thread. `per` = (label, divisor): a Ir per <label> column."""
    by_bucket, by_sub = group(self_, rules)
    head = "| bucket | Ir/iter | share |" + (f" Ir/{per[0]} |" if per else "")
    lines = [f"### {title}: {total:,.0f} Ir/iter", "", head, "|---|---:|---:|" + ("---:|" if per else "")]

    def row(label, v):
        share = f"{100 * v / total:.2f} %" if total else "-"
        return f"| {label} | {v:,.0f} | {share} |" + (f" {v / per[1]:,.1f} |" if per else "")

    for b, v in sorted(by_bucket.items(), key=lambda kv: -kv[1]):
        lines.append(row(f"**{b}**", v))
        for (bb, s), vv in sorted(by_sub.items(), key=lambda kv: -kv[1]):
            if bb == b and s != b and abs(vv) >= min_share * total:
                lines.append(row(f"&nbsp;&nbsp;{s}", vv))
    if top:
        lines += ["", f"Top {top} functions (self Ir/iter):", ""]
        for name, v in sorted(self_.items(), key=lambda kv: -kv[1])[:top]:
            lines.append(f"- {v:,.0f} {classify(name, rules)[0]}: `{name[:140]}`")
    return lines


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


def runner_config_args(args):
    """The runner's `--config` (and `--lockstep`) arguments of the profile options: none for the speed check's own
    configuration of the workload."""
    if args.config is None:
        return []
    return ["--config", args.config, *(["--lockstep", str(args.lockstep)] if args.lockstep is not None else [])]


def label_of(args):
    """The configuration as the report and the default output directory name it."""
    if args.config is None:
        return "gate"
    return args.config + (f"-lockstep{args.lockstep}" if args.lockstep is not None else "")


def is_threaded(args, lockstep):
    """The run has a compile thread: `production` (explicit, or the speed check's own for a lockstep workload:
    `lockstep` says whether the workload is one)."""
    return args.config == "production" or (args.config is None and lockstep)


def remove_outputs(out):
    """Delete the callgrind files of an earlier run with the same `out` (`out` and every `out-*`), so only the files
    of the next run are parsed (a stale `out-NN` would otherwise win over a fresh `out`)."""
    for p in [out, *out.parent.glob(out.name + "-*")]:
        p.unlink(missing_ok=True)


def run_callgrind(argv, log):
    with log.open("w") as f:
        rc = subprocess.run(argv, stdout=f, stderr=subprocess.STDOUT).returncode
    if rc != 0:
        raise RuntimeError(f"{' '.join(argv)}: exit {rc}: {first_error_line(log.read_text())} (log {log})")


def parse_threads(out):
    files = thread_files(out)
    if not files:
        raise RuntimeError(f"no callgrind output {out}")
    return {t: parse_callgrind(p.read_text(errors="replace")) for t, p in files.items()}


def runner_for(workload, override):
    name = override or ("machine_perf_runner" if workload.startswith("machine/") else "perf_runner")
    for r in PERF_RUNNERS:
        if r["example"] == name:
            return r
    raise SystemExit(f"unknown runner {name}; known: {[r['example'] for r in PERF_RUNNERS]}")


def profile_workload(binary, workload, lockstep, args, outdir, pool):
    """{thread: (per-iteration total, per-iteration {function: self})} of the workload (`lockstep`: it is a lockstep one)."""
    n1, n2 = args.iters
    outs = {n: outdir / f"{workload.replace('/', '_')}.{n}.cg" for n in (n1, n2)}

    def one(n):
        remove_outputs(outs[n])
        argv = [*valgrind_argv(is_threaded(args, lockstep), outs[n]), str(binary), "--workload", workload,
                "--iters", str(n), *runner_config_args(args)]
        run_callgrind(argv, outs[n].with_suffix(".log"))
        return parse_threads(outs[n])

    low, high = pool.map(one, (n1, n2))
    return thread_costs(low, high, n1, n2)


def test_binary(spec, prof, log):
    """Build the cargo test `spec` (`<test name>[:<filter>]`, any package) with the profile; (binary, args)."""
    name, _, flt = spec.partition(":")
    argv = ["cargo", "test", "--no-run", "--profile", prof, "--test", name, "--message-format=json"]
    r = subprocess.run(argv, cwd=ROOT, capture_output=True, text=True)
    log.write_text(r.stderr)
    if r.returncode != 0:
        raise SystemExit(f"{' '.join(argv)}: exit {r.returncode}: {first_error_line(r.stderr)} (log {log})")
    for line in r.stdout.splitlines():
        msg = json.loads(line) if line.startswith("{") else {}
        if msg.get("executable") and msg.get("target", {}).get("name") == name:
            return msg["executable"], (["--exact", flt] if flt else [])
    raise SystemExit(f"no test binary named {name} in the cargo output")


def profile_test(spec, args, outdir):
    binary, targs = test_binary(spec, args.prof, outdir / "build.log")
    out = outdir / f"test_{spec.replace(':', '_')}.cg"
    remove_outputs(out)
    run_callgrind([*valgrind_argv(args.config == "production", out), binary, *targs], out.with_suffix(".log"))
    return {t: (float(total), {k: float(v) for k, v in s.items()}) for t, (total, s) in parse_threads(out).items()}


def main(argv=None):
    if (sys.argv[1:] if argv is None else argv) == ["--write-baseline"]:
        out_dir = OUT_ROOT / "baseline"
        out_dir.mkdir(parents=True, exist_ok=True)
        write_baseline(out_dir, out_dir / "build.log", ROOT / BASELINE)
        print(f"wrote {BASELINE}")
        return
    ap = argparse.ArgumentParser(prog="./x profile", description=__doc__.split("\n\n")[0])
    ap.add_argument("workloads", nargs="*", help="perf workloads, e.g. machine/s3_timer (see --list of the runners)")
    ap.add_argument("--prof", choices=(PERF_PROFILE, "release"), default=PERF_PROFILE,
                    help="build profile (default: the speed check's, PERF_PROFILE)")
    ap.add_argument("--config", choices=CONFIGS, help="tiering of a machine workload (default: the speed check's: "
                                                       "production with --lockstep 5120, `.compile`: compile-first); "
                                                       "production reports threads separately")
    ap.add_argument("--lockstep", type=int, metavar="L", help="virtual worker latency in guest cycles, with --config "
                                                                "production (default: free-running worker)")
    ap.add_argument("--iters", default=",".join(map(str, PERF_ITERS)), help="N1,N2 (default: the speed check's)")
    ap.add_argument("--events-per-iter", type=float, help="events (e.g. IRQs) per iteration: adds an Ir/event figure")
    ap.add_argument("--rules", type=pathlib.Path, help="bucket rules file (bucket<TAB>sub-label<TAB>regex) instead of "
                                                        "the A-profile-v1 buckets, e.g. the pieces of one access")
    ap.add_argument("--runner", help="runner example (default: by workload prefix)")
    ap.add_argument("--test", help="profile one run of a cargo test `<name>[:<filter>]` instead of a workload")
    ap.add_argument("--tag", help="output directory name (default <prof>-<config>, `gate` without --config)")
    ap.add_argument("--top", type=int, default=0, help="also list the K most expensive functions")
    ap.add_argument("--jobs", type=int, default=4, help="parallel callgrind runs")
    args = ap.parse_args(argv)
    try:
        args.iters = tuple(int(x) for x in args.iters.split(","))
        if len(args.iters) != 2 or args.iters[0] >= args.iters[1]:
            raise ValueError
    except ValueError:
        ap.error("--iters needs N1,N2 with N1 < N2")
    if bool(args.workloads) == bool(args.test):
        ap.error("give workloads or --test")
    rules = load_rules(args.rules.read_text()) if args.rules else RULES
    if args.lockstep is not None and args.config != "production":
        ap.error("--lockstep needs --config production")
    outdir = OUT_ROOT / (args.tag or f"{args.prof}-{label_of(args)}")
    outdir.mkdir(parents=True, exist_ok=True)
    report, data = [], {}
    pool = concurrent.futures.ThreadPoolExecutor(max_workers=args.jobs)
    targets = [args.test] if args.test else args.workloads
    built = {}
    for target in targets:
        if args.test:
            threads, n_elem, label = profile_test(target, args, outdir), None, f"test {target} (one run)"
        else:
            runner = runner_for(target, args.runner)
            if runner["example"] not in built:
                built[runner["example"]] = build_runner(outdir / "build.log", args.prof, runner)
            if built[runner["example"]] is None:
                raise SystemExit(f"build of {runner['example']} failed: {outdir / 'build.log'}")
            binary = built[runner["example"]]
            if args.config and binary.name != "machine_perf_runner":
                raise SystemExit(f"--config {args.config}: only machine_perf_runner takes a config")
            _, elements, lockstep = runner_workloads([binary])
            threads = profile_workload(binary, target, target in lockstep, args, outdir, pool)
            n_elem = elements.get(target)
            label = f"{target} ({args.prof}, {label_of(args)}, iters {args.iters[0]}/{args.iters[1]})"
        report += [f"## {label}", ""]
        data[target] = {}
        for t, (total, self_) in threads.items():
            who = "main thread" if t == 1 else f"worker thread {t}"
            per = None if not n_elem else ("element", n_elem)
            report += format_table(who if len(threads) > 1 else "total", total, self_, rules, per, args.top) + [""]
            data[target][who] = {"per_iter": total, "elements": n_elem}
            if args.events_per_iter and t == 1:
                report += [f"Ir per event (main thread): {total / args.events_per_iter:,.1f} "
                           f"({args.events_per_iter:g} events per iteration)", ""]
                data[target][who]["per_event"] = total / args.events_per_iter
    (outdir / "report.md").write_text("\n".join(report))
    (outdir / "report.json").write_text(json.dumps(data, indent=1))
    print("\n".join(report))
    print(f"files: {outdir}")


if __name__ == "__main__":
    main()
