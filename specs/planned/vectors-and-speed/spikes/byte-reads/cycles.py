#!/usr/bin/env -S uv run --no-project --script
"""Cycle rounds of two comparisons (specs/planned/vectors-and-speed/state-fields.md, and feature 9's), the register
spike's script with its variants, rounds, and checks changed: evidence, not a tool of x.

  cycles.py run SET RUNNERS OUT     ROUNDS interleaved rounds of SET's runners on the 20 benchmarks; OUT/cycles.json is
                                    saved after each benchmark of a round, and the same command resumes from it
  cycles.py report OUT              the medians against the base, the A/A pair, the clocks and the load

SET is `byte-reads` (RUNNERS holds today/bench, byte/bench, layout/bench) or `feature-9` (RUNNERS holds bench-base and
bench-feature). Each run is tools/bench/core.measure's, as `./x bench` runs sim: the bench build, pinned to two cores,
perf's cycles:u and instructions:u of the emulation thread between the triggers, the self-check (verdict), and the
quiet checks with core's limits; a refused run is repeated after PAUSE. No idle clock and no clock check (the human,
2026-11-30); each run's clock is recorded. In each round and benchmark the variants run in an order that rotates by
one per round; the base runs twice, the A/A pair of the noise floor. The number of rounds is fixed before the first
run: two full rotations of byte-reads' four runs; of feature-9's three, two full rotations and two rounds more, so
each variant takes two of its positions three times and one twice. SIGINT or SIGTERM ends the run in progress with its
processes; a benchmark's round that was not whole is run again.
"""
import hashlib, json, os, pathlib, re, statistics, sys, time, types

ROOT = pathlib.Path(__file__).resolve().parents[5]
sys.path.insert(0, str(ROOT / "tools/bench"))
import build, core, reference  # noqa: E402

ROUNDS = 8  # fixed in advance
PAUSE, ATTEMPTS = 15, 120  # seconds before a refused run is repeated, runs in a row
# The base first, the A/A run last; what the report calls each.
SETS = {
    "byte-reads": [("today", "today/bench"), ("2 byte reads", "byte/bench"), ("3 layout", "layout/bench"),
                   ("today-b", "today/bench")],
    "feature-9": [("base", "bench-base"), ("feature", "bench-feature"), ("base-b", "bench-base")],
}


def now():
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())


def guest_cycles(text):
    return int(re.search(r"^cycles (\d+)$", text, re.M).group(1))


def run(which, runners, out):
    variants, runners, out = SETS[which], pathlib.Path(runners).resolve(), pathlib.Path(out).resolve()
    perf, perf_version = core.find_perf()
    cpus = core.choose_cpus()
    elf_dir = build.elf_dir("cpu-only")
    fixed = {"set": which, "rounds": ROUNDS, "cpus": cpus, "perf": perf_version, "machine": core.machine_key(cpus),
             "elfs": elf_dir.name, "sha256": {name: hashlib.sha256((runners / path).read_bytes()).hexdigest()
                                              for name, path in variants}}
    out.mkdir(parents=True, exist_ok=True)
    saved = out / "cycles.json"
    results = json.loads(saved.read_text()) if saved.exists() else {**fixed, "starts": [], "runs": [], "refused": []}
    if changed := [k for k, v in fixed.items() if results[k] != v]:
        raise core.BenchError(f"{saved} was measured with another {', '.join(changed)}")
    results["starts"].append(now())
    checks = core.checks_for("sim", core.OTHERS_MAX, core.CLOCK_DROP, None)
    index, problem = iter(range(1, 1 << 30)), {}

    def save():
        part = saved.with_suffix(".part")
        part.write_text(json.dumps(results, indent=1) + "\n")
        part.replace(saved)

    for rnd in range(ROUNDS):
        for b in reference.BENCHMARKS:
            # A resumed run keeps a benchmark's round only whole: its variants run together.
            done = [r for r in results["runs"] if r["round"] == rnd + 1 and r["benchmark"] == b]
            if len(done) == len(variants):
                continue
            results["runs"] = [r for r in results["runs"] if r not in done]
            for name, path in variants[rnd % len(variants):] + variants[:rnd % len(variants)]:
                runner = runners / path
                a = types.SimpleNamespace(NAME=f"sim-{name.replace(' ', '-')}", THREAD=runner.name,
                                          command=lambda elf, *_: ([runner, elf], None, None))

                def once():
                    r = core.run_adapter(a, b, out / f"round-{rnd + 1}", next(index), perf=perf, cpus=cpus,
                                         elf_dir=elf_dir, checks=checks)
                    problem["text"] = r["problem"]
                    return r

                def cool():
                    results["refused"].append({"round": rnd + 1, "benchmark": b, "variant": name,
                                               "problem": problem["text"], "time": now()})
                    save()
                    time.sleep(PAUSE)
                r = core.repeated(once, cool, f"{b} {name}", ATTEMPTS)
                results["runs"].append({"round": rnd + 1, "benchmark": b, "variant": name, "time": now(),
                                        **{k: r[k] for k in ("emu_cycles", "emu_instructions", "instructions",
                                                             "wall_s", "clock_hz", "repeats", "quiet")},
                                        "loadavg": os.getloadavg(), "guest_cycles": guest_cycles(r["stdout"])})
            save()
    results["end"] = now()
    save()


def pct(a, b):
    return f"{100 * (a / b - 1):+.2f} %"


def stats(values, form):
    return f"median {form(statistics.median(values))}, {form(min(values))} to {form(max(values))}"


def report(out):
    data = json.loads((pathlib.Path(out) / "cycles.json").read_text())
    names = [n for n, _ in SETS[data["set"]]]
    base, aa_name, others = names[0], names[-1], names[1:-1]
    benches, runs = reference.BENCHMARKS, data["runs"]
    # A benchmark's round counts only whole; one without all rounds has no row.
    of = {(b, n): [r for r in runs if r["benchmark"] == b and r["variant"] == n] for b in benches for n in names}
    if short := [b for b in benches if any(len(of[b, n]) != data["rounds"] for n in names)]:
        sys.exit(f"not complete: {', '.join(short)}")
    ghz = lambda v: f"{v / 1e9:.3f}"  # noqa: E731
    whole = lambda v: f"{v:.0f}"  # noqa: E731
    quiet = [r["quiet"] for r in runs if r["quiet"]]
    print(f"{data['set']}: {data['rounds']} rounds, started {', '.join(data['starts'])}, ended {data['end']}; CPUs "
          f"{data['cpus']}; no idle clock, no clock check.\n")
    print(f"- Refused and repeated: {len(data['refused'])}; before one accepted run at most "
          f"{max(r['repeats'] for r in runs)}; refusals by round: "
          f"{[sum(r['round'] == k + 1 for r in data['refused']) for k in range(data['rounds'])]}.")
    print(f"- Load over the accepted windows, % of a CPU: other {stats([q['other'] for q in quiet], whole)}; siblings "
          f"{stats([q['siblings'] for q in quiet], whole)}; foreign {stats([q['foreign'] for q in quiet], whole)}; "
          f"{len(runs) - len(quiet)} of {len(runs)} runs too short for the quiet checks; load average (1 min) "
          f"{stats([r['loadavg'][0] for r in runs], lambda v: f'{v:.1f}')}.")
    print("- Clock, GHz: " + "; ".join(f"{n} {stats([r['clock_hz'] for b in benches for r in of[b, n]], ghz)}"
                                       for n in names) + ".")
    same = [b for b in benches if len({r["guest_cycles"] for n in names for r in of[b, n]}) == 1]
    print(f"- Window guest cycles equal in every run: {len(same)} of {len(benches)} benchmarks"
          f"{': not ' + ', '.join(b for b in benches if b not in same) if len(same) < len(benches) else ''}.\n")
    for key, title in (("emu_cycles", "cycles:u"), ("emu_instructions", "instructions:u")):
        med = {(b, n): statistics.median(r[key] for r in of[b, n]) for b in benches for n in names}
        tot = {n: sum(med[b, n] for b in benches) for n in names}
        shown = [aa_name, *others]
        print(f"### {title} of the emulation thread, the median of the rounds, against {base}\n")
        print(f"| benchmark | {base} (M) | A/A ({aa_name}) | " + " | ".join(others) + " |\n|---|---|---|" +
              "---|" * len(others))
        for b in benches:
            print(f"| {b} | {med[b, base] / 1e6:,.1f} | " + " | ".join(pct(med[b, n], med[b, base]) for n in shown) + " |")
        print(f"| all 20 | {tot[base] / 1e6:,.1f} | " + " | ".join(pct(tot[n], tot[base]) for n in shown) + " |")
        aa = {b: abs(med[b, aa_name] / med[b, base] - 1) * 100 for b in benches}
        worst = max(aa, key=aa.get)
        spread = [(max(v) - min(v)) / statistics.median(v) * 100 for v in
                  ([r[key] for r in of[b, base] + of[b, aa_name]] for b in benches)]
        print(f"\nA/A: median {statistics.median(aa.values()):.2f} %, largest {aa[worst]:.2f} % ({worst}), of the total "
              f"{abs(tot[aa_name] / tot[base] - 1) * 100:.2f} %; the spread of the base's {2 * data['rounds']} runs (max - "
              f"min over the median): median {statistics.median(spread):.2f} %, max {max(spread):.2f} %\n")
        if key != "emu_cycles":
            continue
        # The floors, fixed before any run: the A/A of the total, and for a benchmark the largest A/A of any; its own
        # A/A for information. byte-reads' rule is the note's; feature 9 is landed, and the numbers inform.
        for n in others:
            d = {b: 100 * (med[b, n] / med[b, base] - 1) for b in benches}
            for what, slow in (("the largest A/A", {b: v for b, v in d.items() if v > aa[worst]}),
                               ("its own A/A", {b: v for b, v in d.items() if v > aa[b]})):
                print(f"- {n}: slower beyond {what}: {', '.join(f'{b} {v:+.2f} %' for b, v in slow.items()) or 'none'}")
            if n == "2 byte reads":
                drop = (1 - tot[n] / tot[base]) * 100
                pays = drop > abs(tot[aa_name] / tot[base] - 1) * 100 and max(d.values()) <= aa[worst]
                print(f"- {n}: the rule (total drops beyond its A/A, no benchmark slower beyond the largest A/A): "
                      f"{'met' if pays else 'not met'}")
        print()


def main(argv):
    match argv:
        case ["run", which, runners, out] if which in SETS:
            run(which, runners, out)
        case ["report", out]:
            report(out)
        case _:
            sys.exit(__doc__)


if __name__ == "__main__":
    reference.entry(main, "cycles")
