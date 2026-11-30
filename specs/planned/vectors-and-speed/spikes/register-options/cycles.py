#!/usr/bin/env -S uv run --no-project --script
"""The register spike's cycles (specs/planned/vectors-and-speed/register-spike.md): evidence, not a tool of x.

  cycles.py run VARIANT_DIR OUT     ROUNDS interleaved rounds of every variant's bench runner on the 20 benchmarks
  cycles.py report OUT              the medians, each variant against today and the A/A pair against today

VARIANT_DIR holds one directory per variant with its `bench` runner (v1 today, v2, v3, v23). Each run is
tools/bench/core.measure's, as `./x bench` runs sim: the bench build, pinned to two cores, perf's cycles:u and
instructions:u of the emulation thread between the triggers, the self-check (verdict), and the quiet and clock
checks against the reference's idle clock; a refused run is repeated after a pause (core.repeated). In each
round and benchmark the variants run in an order that rotates by one per round; today runs twice (today, today-b),
the A/A pair of the noise floor. The number of rounds is fixed before the first run.
"""
import json, pathlib, statistics, sys, time, types

ROOT = pathlib.Path(__file__).resolve().parents[5]
sys.path.insert(0, str(ROOT / "tools/bench"))
import build, core, reference  # noqa: E402

ROUNDS = 5  # fixed in advance
PAUSE, ATTEMPTS = 15, 120  # seconds before a refused run is repeated, runs in a row
VARIANTS = [("today", "v1"), ("v2", "v2"), ("v3", "v3"), ("v23", "v23"), ("today-b", "v1")]


def adapter(name, runner):
    return types.SimpleNamespace(NAME=name, THREAD="bench", command=lambda elf, *_: ([runner, elf], None, None))


def run(variant_dir, out):
    variant_dir, out = pathlib.Path(variant_dir).resolve(), pathlib.Path(out).resolve()
    perf, perf_version = core.find_perf()
    cpus = core.choose_cpus()
    elf_dir = build.elf_dir("cpu-only")
    ref = reference.load()
    machine = core.machine_key(cpus)
    cal = ref["calibration"] or {"machine": {}}
    same = all(cal["machine"].get(k) == machine.get(k) for k in ("cpu", "microcode", "kernel"))
    idle = cal["idle_clock_hz"] if same else None
    if idle is None:
        sys.exit("the reference's calibration is of another machine: no idle clock")
    checks = core.checks_for("sim", core.OTHERS_MAX, core.CLOCK_DROP, idle)
    index = iter(range(1, 1 << 30))

    def cool():
        # Not core.cool_down: its clock run, the gate build's CoreMark, reads 1.3 to 1.5 GHz here on every run (its
        # window of about 6 ms), so it never passes; each run's own clock check judges the bench build's window.
        time.sleep(PAUSE)

    saved = out / "cycles.json"
    results = json.loads(saved.read_text()) if saved.exists() else {
        "rounds": ROUNDS, "cpus": cpus, "perf": perf_version, "idle_clock_hz": idle, "machine": machine,
        "start": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "runs": []}
    for rnd in range(ROUNDS):
        for b in reference.BENCHMARKS:
            # A resumed run keeps a benchmark's round only whole: its variants run together.
            done = [r for r in results["runs"] if r["round"] == rnd + 1 and r["benchmark"] == b]
            if len(done) == len(VARIANTS):
                continue
            results["runs"] = [r for r in results["runs"] if r not in done]
            order = VARIANTS[rnd % len(VARIANTS):] + VARIANTS[:rnd % len(VARIANTS)]
            for name, d in order:
                a = adapter(f"sim-{name}", variant_dir / d / "bench")
                r = core.repeated(lambda: core.run_adapter(a, b, out / f"round-{rnd + 1}", next(index), perf=perf,
                                                           cpus=cpus, elf_dir=elf_dir, checks=checks),
                                  cool, f"{b} {name}", ATTEMPTS)
                load = r["quiet"] or {}
                results["runs"].append({"round": rnd + 1, "benchmark": b, "variant": name,
                                        **{k: r[k] for k in ("emu_cycles", "emu_instructions", "instructions",
                                                             "wall_s", "clock_hz", "repeats")},
                                        "others": load.get("other")})
            saved.write_text(json.dumps(results, indent=1) + "\n")
    results["end"] = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
    (out / "cycles.json").write_text(json.dumps(results, indent=1) + "\n")


def pct(a, b):
    return f"{100 * (a / b - 1):+.2f} %"


def report(out):
    data = json.loads((pathlib.Path(out) / "cycles.json").read_text())
    runs = data["runs"]
    names = [n for n, _ in VARIANTS]
    med = {}
    for b in reference.BENCHMARKS:
        for n in names:
            rs = [r for r in runs if r["benchmark"] == b and r["variant"] == n]
            med[b, n] = {k: statistics.median(r[k] for r in rs) for k in ("emu_cycles", "emu_instructions")}
    print(f"{data['rounds']} rounds, {data['start']} to {data.get('end', '?')}; CPUs {data['cpus']}; idle clock "
          f"{data['idle_clock_hz'] / 1e9:.3f} GHz; refused and repeated: {sum(r['repeats'] for r in runs)}; "
          f"others' load over the windows (% of a CPU): median "
          f"{statistics.median(r['others'] for r in runs if r['others'] is not None):.0f}, max "
          f"{max(r['others'] for r in runs if r['others'] is not None):.0f}\n")
    for key, title in (("emu_cycles", "cycles:u"), ("emu_instructions", "instructions:u")):
        print(f"### {title} of the emulation thread, the median of the rounds, against today\n")
        print("| benchmark | today (M) | A/A (today-b) | 2 memory operands | 3 one base | 2+3 |\n|---|---|---|---|---|---|")
        for b in reference.BENCHMARKS:
            t = med[b, "today"][key]
            print(f"| {b} | {t / 1e6:,.1f} | " + " | ".join(pct(med[b, n][key], t) for n in names[4:] + names[1:4])
                  + " |")
        tot = {n: sum(med[b, n][key] for b in reference.BENCHMARKS) for n in names}
        print(f"| all 20 | {tot['today'] / 1e6:,.1f} | " + " | ".join(pct(tot[n], tot["today"])
                                                                       for n in names[4:] + names[1:4]) + " |")
        aa = [abs(med[b, "today-b"][key] / med[b, "today"][key] - 1) * 100 for b in reference.BENCHMARKS]
        spread = []
        for b in reference.BENCHMARKS:
            rs = [r[key] for r in runs if r["benchmark"] == b and r["variant"] in ("today", "today-b")]
            spread.append((max(rs) - min(rs)) / statistics.median(rs) * 100)
        print(f"\nA/A: |today-b - today| median {statistics.median(aa):.2f} %, max {max(aa):.2f} %; the spread of "
              f"today's {2 * data['rounds']} runs (max - min over the median): median {statistics.median(spread):.2f} "
              f"%, max {max(spread):.2f} %\n")


def main(argv):
    match argv:
        case ["run", variant_dir, out]:
            run(variant_dir, out)
        case ["report", out]:
            report(out)
        case _:
            sys.exit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
