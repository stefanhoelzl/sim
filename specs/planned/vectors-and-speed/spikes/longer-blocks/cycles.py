#!/usr/bin/env -S uv run --no-project --script
"""Feature 10's cycle rounds (longer-blocks.md), study/byte-reads' cycles.py with this spike's variants and rule, and the
whole run's CPU time: evidence, not a tool of x.

  cycles.py run RUNNERS OUT       ROUNDS interleaved rounds of bench-today, bench-v2, bench-v3, and bench-today again on
                                  the 20 benchmarks of the bench build; OUT/cycles.json is saved after each benchmark of a
                                  round, and the same command resumes from it
  cycles.py cpu RUNNERS OUT       CPU_RUNS interleaved whole runs of steps-today, -v2, -v3, and -today again on the
                                  gate build's ELFs: the CPU time, user and system; OUT/cpu.json
  cycles.py report OUT            the medians against today, the A/A pairs, the clocks and the load, the decision rule
  cycles.py smoke RUNNERS OUT     one round of one benchmark without the quiet checks, and two CPU runs: that it works

Each run of `run` is tools/bench/core.measure's, as `./x bench` runs sim: the bench build, pinned to two cores, perf's
cycles:u and instructions:u of the emulation thread between the triggers, the self-check (verdict), and the quiet checks
with core's limits; a refused run is repeated after PAUSE. No idle clock and no clock check (the human, 2026-11-30, for
features 6 and 9); each run's clock is recorded. In each round and benchmark the variants run in an order that rotates
by one per round; today runs twice, the A/A pair of the noise floor. The number of rounds is fixed before the first
run: two full rotations of the four runs. SIGINT or SIGTERM ends the run in progress with its processes; a benchmark's
round that was not whole is run again. Nothing else may run on the machine: the human names the time.
"""
import hashlib, json, os, pathlib, re, statistics, subprocess, sys, time, types

sys.dont_write_bytecode = True
ROOT = pathlib.Path(__file__).resolve().parents[5]
sys.path.insert(0, str(ROOT / "tools/bench"))
import build, core, reference  # noqa: E402

ROUNDS = 8  # fixed in advance
CPU_RUNS = 100  # fixed in advance, of each variant and benchmark
PAUSE, ATTEMPTS = 15, 120  # seconds before a refused run is repeated, runs in a row
# The base first, the A/A run last; what the report calls each.
VARIANTS = [("today", "today"), ("V2", "v2"), ("V3", "v3"), ("today-b", "today")]


def now():
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def guest_cycles(text):
    return int(re.search(r"^cycles (\d+)$", text, re.M).group(1))


def save(path, results):
    part = path.with_suffix(".part")
    part.write_text(json.dumps(results, indent=1) + "\n")
    part.replace(path)


def run(runners, out, rounds=ROUNDS, benchmarks=None, quiet=True):
    runners, out = pathlib.Path(runners).resolve(), pathlib.Path(out).resolve()
    benchmarks = benchmarks or reference.BENCHMARKS
    perf, perf_version = core.find_perf()
    cpus = core.choose_cpus()
    elf_dir = build.elf_dir("cpu-only")
    fixed = {"rounds": rounds, "benchmarks": list(benchmarks), "cpus": cpus, "perf": perf_version,
             "machine": core.machine_key(cpus), "elfs": elf_dir.name,
             "sha256": {name: sha256(runners / f"bench-{path}") for name, path in VARIANTS}}
    out.mkdir(parents=True, exist_ok=True)
    saved = out / "cycles.json"
    results = json.loads(saved.read_text()) if saved.exists() else {**fixed, "starts": [], "runs": [], "refused": []}
    if changed := [k for k, v in fixed.items() if results[k] != v]:
        raise core.BenchError(f"{saved} was measured with another {', '.join(changed)}")
    results["starts"].append(now())
    checks = core.checks_for("sim", core.OTHERS_MAX, core.CLOCK_DROP, None) if quiet else None
    index, problem = iter(range(1, 1 << 30)), {}
    for rnd in range(rounds):
        for b in benchmarks:
            # A resumed run keeps a benchmark's round only whole: its variants run together.
            done = [r for r in results["runs"] if r["round"] == rnd + 1 and r["benchmark"] == b]
            if len(done) == len(VARIANTS):
                continue
            results["runs"] = [r for r in results["runs"] if r not in done]
            for name, path in VARIANTS[rnd % len(VARIANTS):] + VARIANTS[:rnd % len(VARIANTS)]:
                runner = runners / f"bench-{path}"
                a = types.SimpleNamespace(NAME=f"sim-{name}", THREAD=runner.name,
                                          command=lambda elf, *_, runner=runner: ([runner, elf], None, None))

                def once():
                    r = core.run_adapter(a, b, out / f"round-{rnd + 1}", next(index), perf=perf, cpus=cpus,
                                         elf_dir=elf_dir, checks=checks)
                    problem["text"] = r["problem"]
                    return r

                def cool():
                    results["refused"].append({"round": rnd + 1, "benchmark": b, "variant": name,
                                               "problem": problem["text"], "time": now()})
                    save(saved, results)
                    time.sleep(PAUSE)
                r = core.repeated(once, cool, f"{b} {name}", ATTEMPTS)
                results["runs"].append({"round": rnd + 1, "benchmark": b, "variant": name, "time": now(),
                                        **{k: r[k] for k in ("emu_cycles", "emu_instructions", "instructions",
                                                             "wall_s", "clock_hz", "repeats", "quiet")},
                                        "loadavg": os.getloadavg(), "guest_cycles": guest_cycles(r["stdout"])})
            save(saved, results)
    results["end"] = now()
    save(saved, results)


def one(argv, cpu):
    """The user and system CPU seconds of ARGV, on the CPU, and its output."""
    p = subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, text=True,
                         preexec_fn=lambda: os.sched_setaffinity(0, {cpu}))
    text = p.stdout.read()
    _, status, use = os.wait4(p.pid, 0)
    p.returncode = os.waitstatus_to_exitcode(status)
    if p.returncode:
        raise core.BenchError(f"{argv}: exit {p.returncode}")
    return use.ru_utime, use.ru_stime, text


def cpu(runners, out, count=CPU_RUNS, benchmarks=None):
    runners, out = pathlib.Path(runners).resolve(), pathlib.Path(out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    benchmarks, elf_dir, pin = benchmarks or reference.BENCHMARKS, build.elf_dir(), core.choose_cpus()[0]
    results = {"runs": count, "cpu": pin, "elfs": elf_dir.name, "start": now(), "load": os.getloadavg(),
               "sha256": {n: sha256(runners / f"steps-{p}") for n, p in VARIANTS},
               "cpu_s": {f"{b} {n}": [] for b in benchmarks for n, _ in VARIANTS}, "cycles": {}}
    for k in range(count):
        for b in benchmarks:
            shift = k % len(VARIANTS)
            for name, path in VARIANTS[shift:] + VARIANTS[:shift]:
                user, system, text = one([str(runners / f"steps-{path}"), str(elf_dir / f"{b}.elf"), "0"], pin)
                results["cpu_s"][f"{b} {name}"].append((user, system))
                cycles = int(re.search(r"cycles (\d+)", text).group(1))
                if results["cycles"].setdefault(b, cycles) != cycles:
                    raise core.BenchError(f"{b} {name}: {cycles} guest cycles, another run {results['cycles'][b]}")
    results.update(end=now(), load_end=os.getloadavg())
    save(out / "cpu.json", results)


def pct(a, b):
    return f"{100 * (a / b - 1):+.2f} %"


def stats(values, form):
    return f"median {form(statistics.median(values))}, {form(min(values))} to {form(max(values))}"


def table(med, benches, title, unit, form):
    """The table of the medians MED[benchmark, name]; the total's A/A and the benchmarks' in percent."""
    base, aa_name, others = VARIANTS[0][0], VARIANTS[-1][0], [n for n, _ in VARIANTS[1:-1]]
    tot = {n: sum(med[b, n] for b in benches) for n, _ in VARIANTS}
    print(f"### {title}\n")
    print(f"| benchmark | {base} ({unit}) | A/A ({aa_name}) | " + " | ".join(others) + " |\n|---|---|---|" + "---|" * len(others))
    for b in benches:
        print(f"| {b} | {form(med[b, base])} | " + " | ".join(pct(med[b, n], med[b, base]) for n in (aa_name, *others)) + " |")
    print(f"| all {len(benches)} | {form(tot[base])} | " + " | ".join(pct(tot[n], tot[base]) for n in (aa_name, *others)) + " |\n")
    aa = {b: abs(med[b, aa_name] / med[b, base] - 1) * 100 for b in benches}
    return tot, aa, abs(tot[aa_name] / tot[base] - 1) * 100


def report(out):
    out = pathlib.Path(out)
    data = json.loads((out / "cycles.json").read_text())
    base, aa_name, others = VARIANTS[0][0], VARIANTS[-1][0], [n for n, _ in VARIANTS[1:-1]]
    names, benches, runs = [n for n, _ in VARIANTS], data["benchmarks"], data["runs"]
    # A benchmark's round counts only whole; one without all rounds has no row.
    of = {(b, n): [r for r in runs if r["benchmark"] == b and r["variant"] == n] for b in benches for n in names}
    if short := [b for b in benches if any(len(of[b, n]) != data["rounds"] for n in names)]:
        sys.exit(f"not complete: {', '.join(short)}")
    ghz = lambda v: f"{v / 1e9:.3f}"  # noqa: E731
    whole = lambda v: f"{v:.0f}"  # noqa: E731
    quiet = [r["quiet"] for r in runs if r["quiet"]]
    print(f"{data['rounds']} rounds, started {', '.join(data['starts'])}, ended {data['end']}; CPUs {data['cpus']}; no idle "
          f"clock, no clock check.\n")
    print(f"- Refused and repeated: {len(data['refused'])}; before one accepted run at most "
          f"{max(r['repeats'] for r in runs)}.")
    if quiet:
        print(f"- Load over the accepted windows, % of a CPU: other {stats([q['other'] for q in quiet], whole)}; siblings "
              f"{stats([q['siblings'] for q in quiet], whole)}; foreign {stats([q['foreign'] for q in quiet], whole)}; "
              f"{len(runs) - len(quiet)} of {len(runs)} runs too short for the quiet checks; load average (1 min) "
              f"{stats([r['loadavg'][0] for r in runs], lambda v: f'{v:.1f}')}.")
    print("- Clock, GHz: " + "; ".join(f"{n} {stats([r['clock_hz'] for b in benches for r in of[b, n]], ghz)}"
                                       for n in names) + ".")
    same = [b for b in benches if len({r["guest_cycles"] for n in names for r in of[b, n]}) == 1]
    print(f"- Window guest cycles equal in every run: {len(same)} of {len(benches)} benchmarks"
          f"{': not ' + ', '.join(b for b in benches if b not in same) if len(same) < len(benches) else ''}.\n")
    tables = {}
    for key, title in (("emu_cycles", "cycles:u"), ("emu_instructions", "instructions:u")):
        med = {(b, n): statistics.median(r[key] for r in of[b, n]) for b in benches for n in names}
        tables[key] = med, *table(med, benches, f"{title} of the emulation thread, the median of the rounds, against today",
                                  "M", lambda v: f"{v / 1e6:,.1f}")
        if key == "emu_cycles":
            aa = tables[key][2]
            spread = [(max(v) - min(v)) / statistics.median(v) * 100 for v in
                      ([r[key] for r in of[b, base] + of[b, aa_name]] for b in benches)]
            print(f"The spread of today's {2 * data['rounds']} runs (max - min over the median): median "
                  f"{statistics.median(spread):.2f} %, max {max(spread):.2f} %.\n")
    cpu_data = json.loads((out / "cpu.json").read_text())
    cpu_tables = {}
    for what, pick in (("user and system", sum), ("user", lambda t: t[0]), ("system", lambda t: t[1])):
        med = {(b, n): statistics.median(pick(t) for t in cpu_data["cpu_s"][f"{b} {n}"]) for b in benches for n in names}
        cpu_tables[what] = table(med, benches, f"The whole run's CPU time on the gate build, {what}: the median of "
                                 f"{cpu_data['runs']} runs", "ms", lambda v: f"{1000 * v:,.2f}")

    # The note's rule: it pays if the total window cycles drop beyond the floor, no benchmark gets slower beyond it, and
    # the whole run's CPU time doesn't rise beyond its own. The floor is the largest A/A of any benchmark, fixed before
    # any run; of the variants that pay, the simplest that no other beats beyond the floor.
    med, tot, aa, _ = tables["emu_cycles"]
    worst = max(aa, key=aa.get)
    floor = aa[worst]
    ctot, caa, _ = cpu_tables["user and system"]
    cpu_floor = max(caa.values())
    print(f"### The decision rule\n\nThe floor: {floor:.2f} % ({worst}), the A/A of the total {tables['emu_cycles'][3]:.2f} %; of "
          f"the CPU time {cpu_floor:.2f} % ({max(caa, key=caa.get)}), of its total {cpu_tables['user and system'][2]:.2f} %.\n")
    pays = []
    for n in others:
        drop = 100 * (1 - tot[n] / tot[base])
        slow = {b: 100 * (med[b, n] / med[b, base] - 1) for b in benches if 100 * (med[b, n] / med[b, base] - 1) > floor}
        rise = 100 * (ctot[n] / ctot[base] - 1)
        ok = drop > floor and not slow and rise <= cpu_floor
        pays += [n] * ok
        print(f"- {n}: the total window cycles drop by {drop:.2f} % ({'beyond' if drop > floor else 'within'} the floor); slower "
              f"beyond it: {', '.join(f'{b} {v:+.2f} %' for b, v in slow.items()) or 'none'}; the whole run's CPU time "
              f"{rise:+.2f} % ({'beyond' if rise > cpu_floor else 'within'} its floor): {'pays' if ok else 'does not pay'}.")
    if pays:
        best = next(n for n in pays if all(100 * (1 - tot[m] / tot[n]) <= floor for m in pays))
        print(f"- The simplest that no other beats beyond the floor: {best}.")


def smoke(runners, out):
    run(runners, out, 1, reference.BENCHMARKS[:1], quiet=False)
    cpu(runners, out, 2, reference.BENCHMARKS[:1])
    report(out)


def main(argv):
    match argv:
        case ["run", runners, out]:
            run(runners, out)
        case ["cpu", runners, out]:
            cpu(runners, out)
        case ["report", out]:
            report(out)
        case ["smoke", runners, out]:
            smoke(runners, out)
        case _:
            sys.exit(__doc__)


if __name__ == "__main__":
    reference.entry(main, "cycles")
