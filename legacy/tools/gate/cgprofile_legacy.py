#!/usr/bin/env python3
"""./x profile, the legacy part of tools/gate/cgprofile.py: callgrind cost per iteration of a perf workload, grouped into
buckets by the legacy crates' function names (legacy/tools/bench/README.md "Profiling"); the pure logic (parser,
buckets, two-count difference) is unit-tested in test_cgprofile_legacy.py. The measurement it builds on (the runners,
the valgrind arguments, the callgrind files) stays in tools/gate/cgprofile.py.

    cgprofile_legacy.py <workload>... [--prof gate|release] [--config production|compile-first|interpret-only
                [--lockstep L]] [--iters N1,N2]
                [--events-per-iter K] [--rules FILE] [--tag TAG] [--top K] [--jobs J]
    cgprofile_legacy.py --test <test binary>[:<filter>] [--prof ...]   one run of a cargo test (no iteration difference)

Per-iteration cost = (Ir(N2) - Ir(N1)) / (N2 - N1), per function (self cost) and in total, so set-up and translation
cancel. Without --config a workload runs as the speed check measures it (machine workloads: production with the virtual
worker, --lockstep 5120 guest cycles; the `.compile` guard: compile-first). Output in target/profile/<tag>/ (default tag
`<prof>-<config>`, `gate` without --config): callgrind files, logs, report.md, report.json.
"""
import argparse, concurrent.futures, json, pathlib, re, subprocess, sys
from collections import defaultdict

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[3] / "tools/gate"))  # the generic part
from cgprofile import (OUT_ROOT, PERF_ITERS, ROOT, build_runner,  # noqa: E402
                       first_error_line, remove_outputs, runner_workloads, thread_files, valgrind_argv)

# The legacy perf runners (the rebuilt tree's come from its workspace data) and their Cargo profile, in the legacy
# workspace.
PERF_PROFILE = "gate"
PERF_RUNNERS = [{"name": "perf", "dir": "legacy", "example": "perf_runner", "package": "sim-engine"},
                {"name": "machine", "dir": "legacy", "example": "machine_perf_runner", "package": "sim-board-stm32u585"}]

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
    ap =argparse.ArgumentParser(prog="./x profile", description=__doc__.split("\n\n")[0])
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
                built[runner["example"]] = build_runner(outdir / "build.log", ROOT, {**runner, "profile": args.prof})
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
