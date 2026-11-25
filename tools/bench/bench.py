#!/usr/bin/env python3
"""`./x bench`: our simulator, sim, against the competitors' reference (specs/planned/cortex-m-core/bench-routine.md),
and the gate's count (tools/gate/speed.py). The measurement is core.py's.

  tools/bench/bench.py [--benchmarks coremark,crc32,...] [--others-max PERCENT] [--clock-drop PERCENT]

sim runs once per benchmark: its host instructions (instructions:u) of all its threads and of its emulation thread
between the triggers stand whatever the checks say (sim's runner is single-threaded, reads no time, and blocks in the
kernel at the triggers: R68, R70). Its real-time factor (its guest cycles at CLOCK_HZ over the wall time, and at the
nominal clock, rt_nominal) shows only for a run that passed the quiet checks and the clock check against the
reference's idle clock, else "-" and the failed check; nothing is refused or repeated. A competitor's numbers are the
medians of its reference entry's rounds, for an entry whose key matches this machine's in the parts that affect
instructions (instruction_key), else "-" and the parts that differ; its real-time factor only where the whole
machine part matches (power settings, platform profile, AC). The results go to target/bench/results-<UTC
time>.json and .txt. A failure is one line on stderr and exit 1.
"""
import argparse, datetime, json, re, statistics, types

import reference
from reference import BenchError, core, sim

CLOCK_HZ = 160_000_000  # sim's clock: a window's guest time is its cycles at 160 MHz
NOTE = ("The competitors' wall time carries up to about 10 % uncertainty at --others-max 250 % (turbo); sim's rt nom "
        "is corrected by its cycles.")


def guest_cycles(stdout, benchmark):
    if not (m := re.search(r"^cycles (\d+)$", stdout, re.M)):
        raise BenchError(f"{benchmark}: sim's runner printed no 'cycles N' line")
    return int(m.group(1))


def gate_counts(runner, elf_dir, out, perf, cpus):
    """The gate's speed check: {benchmark: the emulation thread's instructions} of sim's RUNNER on every benchmark of
    the gate build ELF_DIR."""
    adapter = types.SimpleNamespace(NAME=sim.NAME, THREAD=sim.THREAD, command=lambda elf, *_: ([runner, elf], None, None))
    return {b: core.run_adapter(adapter, b, out, 0, perf=perf, cpus=cpus, elf_dir=elf_dir,
                                iterations=core.build.COREMARK_ITERATIONS)["emu_instructions"]
            for b in reference.BENCHMARKS}


def instruction_key(key):
    """KEY without the machine's parts that don't change instructions (all but the CPU, microcode, and kernel)."""
    return {**key, "machine": {k: key["machine"].get(k) for k in ("cpu", "microcode", "kernel")}}


def matching(ref, keys):
    """{entry: its reference entry, or the reason it has none} of KEYS {entry: this machine's key}."""
    held = {(e["simulator"], e["benchmark"]): e for e in ref["entries"]}
    found = {}
    for e, key in keys.items():
        if e not in held:
            found[e] = "no reference entry"
            continue
        a, b = instruction_key(held[e]["key"]), instruction_key(key)
        differ = [p for p in a if a[p] != b[p]]
        machine = [p for p, v in held[e]["key"]["machine"].items() if key["machine"].get(p) != v]
        found[e] = f"its reference's {', '.join(differ)} differ" if differ else {**held[e], "untimed": machine and (
            f"machine differs: {', '.join(machine)}")}  # its instructions, but no wall time of another machine state
    return found


def bench_runs(run_one, benchmarks, idle, others_max, clock_drop):
    """sim on BENCHMARKS, each run checked against the idle clock IDLE (None: none) but never refused;
    RUN_ONE(label, simulator, benchmark, checks). Returns {benchmark: run}: a run holds "rt" and "rt_nominal" only when
    it passed every check, else its "problem"."""
    runs = {}
    for b in benchmarks:
        r = run_one("round-1", "sim", b, core.checks_for("sim", others_max, clock_drop, idle))
        cycles = guest_cycles(r["stdout"], b)
        problem = r["problem"] or ("the reference has no idle clock" if idle is None else None) or (
            "a window too short for the quiet checks" if r["quiet"] is None else None)
        runs[b] = {**reference.without_stdout(r), "cycles": cycles, "problem": problem}
        if not problem:
            runs[b].update(rt=cycles / CLOCK_HZ / r["wall_s"], rt_nominal=rt_nominal(cycles, r["emu_cycles"], idle))
    return runs


def rt_nominal(cycles, emu_cycles, idle_clock_hz):
    """The real-time factor at the nominal clock: CYCLES at CLOCK_HZ over EMU_CYCLES at IDLE_CLOCK_HZ."""
    return cycles / CLOCK_HZ / (emu_cycles / idle_clock_hz)


def table(runs, entries, today):
    """Per benchmark and simulator: the date, the instructions of all threads and of the emulation thread, the CPU time,
    the real-time factor with its spread over the rounds, and sim's at the nominal clock; "-" and the reason where
    there is none."""
    head = (f"{'benchmark':<15} {'guest Mcyc':>10}  {'simulator':<9} {'measured':<10} {'instr G':>8} {'emu G':>8} "
            f"{'CPU s':>7} {'rt':>6} {'spread':>6} {'rt nom':>6}")
    lines = [head, "-" * len(head)]
    for b, r in runs.items():
        lines.append(f"{b:<15} {r['cycles'] / 1e6:>10.1f}  {'sim':<9} {today:<10} {r['instructions'] / 1e9:>8.2f} "
                     f"{r['emu_instructions'] / 1e9:>8.2f} {r['cpu_s']:>7.2f} "
                     + (f"{r['rt']:>6.2f} {'n/a':>6} {r['rt_nominal']:>6.2f}" if "rt" in r else
                        f"{'-':>6} {'-':>6} {'-':>6}  {r['problem']}"))
        for s in reference.COMPETITORS:
            if isinstance(e := entries[s, b], str):
                lines.append(f"{'':26}  {s:<9} {'-':<10} {'-':>8}  {e}")
                continue
            med = {f: statistics.median(x[f] for x in e["runs"]) for f in ("instructions", "emu_instructions", "cpu_s")}
            rt = [r["cycles"] / CLOCK_HZ / x["wall_s"] for x in e["runs"]]
            line = (f"{'':26}  {s:<9} {e['date'][:10]:<10} {med['instructions'] / 1e9:>8.2f} "
                    f"{med['emu_instructions'] / 1e9:>8.2f} ")
            lines.append(line + (f"{'-':>7} {'-':>6} {'-':>6} {'-':>6}  {e['untimed']}" if e["untimed"] else
                                 f"{med['cpu_s']:>7.2f} {statistics.median(rt):>6.2f} "
                                 f"{f'{(max(rt) - min(rt)) / statistics.median(rt) * 100:.1f}%':>6} {'-':>6}"))
    return "\n".join(lines)


def main(argv):
    ap = argparse.ArgumentParser(prog="bench")
    ap.add_argument("--benchmarks", default=",".join(reference.BENCHMARKS))
    ap.add_argument("--others-max", type=float, default=core.OTHERS_MAX, help="%% of one CPU")
    ap.add_argument("--clock-drop", type=float, default=core.CLOCK_DROP, help="%%")
    a = ap.parse_args(argv)
    benchmarks = a.benchmarks.split(",")
    if bad := [b for b in benchmarks if b not in reference.BENCHMARKS]:
        raise BenchError(f"unknown benchmark {bad[0]!r}")
    ctx, ref = reference.Context(benchmarks), reference.load()
    calibration = ref["calibration"] or {"machine": {}}
    same = instruction_key({"machine": calibration["machine"]}) == instruction_key({"machine": ctx.machine})
    idle = calibration["idle_clock_hz"] if same else None
    runs = bench_runs(ctx.run_one, benchmarks, idle, a.others_max, a.clock_drop)
    entries = matching(ref, ctx.keys)
    now = datetime.datetime.now(datetime.timezone.utc)
    commit = core.run(["git", "describe", "--always", "--dirty", "--abbrev=12"]).strip()
    text = (f"{table(runs, entries, now.strftime('%Y-%m-%d'))}\n\n{NOTE}\nsim {commit}; the reference's idle clock "
            f"{(idle or 0) / 1e9:.3f} GHz; {ctx.machine['cpu']}, CPUs {ctx.cpus}, {ctx.perf_version}")
    reference.OUT.mkdir(parents=True, exist_ok=True)
    stamp = now.strftime("%Y%m%dT%H%M%SZ")
    (reference.OUT / f"results-{stamp}.json").write_text(json.dumps({
        "sim": commit, "machine": ctx.machine, "perf": ctx.perf_version, "idle_clock_hz": idle, "others_max":
        a.others_max, "clock_drop": a.clock_drop, "runs": runs}, indent=1) + "\n")
    (reference.OUT / f"results-{stamp}.txt").write_text(text + "\n")
    print(text)


if __name__ == "__main__":
    reference.entry(main, "bench")
