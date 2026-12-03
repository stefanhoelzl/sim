"""The quiet runs of feature 7 (specs/planned/memory-access/measurement.md, "Wall time" and Decisions 1): the runs
the ratios use inside the agreed bounds, no benchmark with a "?", and the ratios and peak memory, beside an earlier
file's ratios.

  uv run --no-project python -I quiet.py REFERENCE [--before EARLIER]

REFERENCE is bench/reference/reference.json after `./x bench-reference --all` on a quiet machine; EARLIER, a copy of
865aa8648's file (`git show 865aa8648:bench/reference/reference.json`). The bounds apply to the runs the ratios use,
each competitor's best run and sim's best of the runs 1, 3, and 5: such a run passes with the other CPUs at most
OTHERS percent of the whole machine busy (OTHERS times the CPU count, in core.measure's percent of one CPU) and the
pinned cores' SMT siblings at most SIBLINGS percent of one CPU. A benchmark passes when those runs pass and sim's two
sets of runs are within AA_LIMIT (reference.py). It prints a Markdown table of the ratios (a competitor's best time
over sim's best of the runs 1, 3, and 5), sim's real-time factor and peak memory, and the benchmarks to run again
with `./x bench-reference --all --benchmark B,...`; exit 1 if any."""
import argparse, json, os, pathlib, sys

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[4] / "tools/bench"))
from common import renamed  # noqa: E402
from reference import AA_LIMIT, CLOCK_HZ, COMPETITORS, aa, best  # noqa: E402

OTHERS = 25.0 * os.cpu_count()  # percent of one CPU: 25 % of the whole machine
SIBLINGS = 10.0  # percent of one CPU


def load(path):
    """{(simulator, benchmark): entry} of the file PATH, each benchmark under its name of today (common.RENAMED)."""
    return {(e["simulator"], renamed(e["benchmark"])): e for e in json.loads(pathlib.Path(path).read_text())}


def used(e, simulator):
    """The run of entry E that the ratios use: sim's best of the runs 1, 3, and 5, a competitor's best run; with its
    number."""
    runs = list(enumerate(e["runs"]))
    return min(runs[0::2] if simulator == "sim" else runs, key=lambda kr: kr[1]["window_s"])


def failing(run):
    """Why the run RUN isn't quiet, or None."""
    others, siblings = run.get("others_percent"), run.get("siblings_percent")
    if others is None or siblings is None:
        return "no busy figures recorded"
    if others > OTHERS:
        return f"other CPUs {others:.0f} % busy"
    if siblings > SIBLINGS:
        return f"siblings {siblings:.0f} % busy"
    return None


def ratios(entries, b):
    ours = entries.get(("sim", b))
    if not ours:
        return None, {}
    our, _ = aa(ours["runs"])
    return ours, {s: best(e["runs"]) / our for s in COMPETITORS if (e := entries.get((s, b)))}


def percentile(values, share):
    """The value of VALUES at SHARE (0 to 1) of their sorted order, the nearest rank."""
    ranked = sorted(values)
    return ranked[min(len(ranked) - 1, max(0, round(share * len(ranked)) - 1))]


def busy(entries):
    """The lines of the busy figures of the runs the ratios use: the other CPUs' and the siblings' median, 90th
    percentile, and largest, with its run, in percent of one CPU."""
    runs = [(s, b, k, r) for (s, b), e in entries.items() for k, r in [used(e, s)]
            if r.get("others_percent") is not None]
    lines = [f"{len(runs)} runs the ratios use, busy in % of one CPU:"]
    for name, key in (("other CPUs", "others_percent"), ("siblings", "siblings_percent")):
        values = [r[key] for *_, r in runs]
        s, b, k, top = max(runs, key=lambda x: x[3][key])
        lines.append(f"  {name}: median {percentile(values, 0.5):.1f}, 90th percentile {percentile(values, 0.9):.1f}, "
                     f"largest {top[key]:.1f} ({s}'s run {k + 1} of {b})")
    return lines


def main(argv):
    ap = argparse.ArgumentParser(prog="quiet")
    ap.add_argument("reference")
    ap.add_argument("--before")
    a = ap.parse_args(argv)
    entries = load(a.reference)
    before = load(a.before) if a.before else {}
    benchmarks = list(dict.fromkeys(b for _, b in entries))
    again, lines = [], []
    head = "| Benchmark | sim, s | x real time | peak MB | " + " | ".join(COMPETITORS) + " | before: " + \
        ", ".join(COMPETITORS) + " |"
    lines += [head, "|---" * (head.count("|") - 1) + "|"]
    for b in benchmarks:
        why = [f"{s} run {k + 1}: {w}" for (s, bb), e in entries.items() if bb == b
               for k, r in [used(e, s)] if (w := failing(r))]
        ours, now = ratios(entries, b)
        if ours:
            _, check = aa(ours["runs"])
            if abs(check - 1) > AA_LIMIT:
                why.append(f"sim's two sets apart by {abs(check - 1):.1%}")
        if why:
            again.append(b)
            print(f"quiet: {b}: {'; '.join(why[:3])}", file=sys.stderr)
        if not ours:
            continue
        our, _ = aa(ours["runs"])
        memory = max(r["memory"] for r in ours["runs"]) / 2 ** 20
        rt = ours["cycles"] / CLOCK_HZ / our
        _, then = ratios(before, b)
        cells = [f"{now[s]:.2f}" if s in now else "-" for s in COMPETITORS]
        old = ", ".join(f"{then[s]:.2f}" if s in then else "-" for s in COMPETITORS)
        lines.append(f"| `{b}` | {our:.3f} | {rt:.2f} | {memory:.1f} | " + " | ".join(cells) + f" | {old} |")
    print("\n".join(lines))
    print("\n" + "\n".join(busy(entries)))
    print(f"\n{len(benchmarks)} benchmarks, {len(again)} to run again"
          + (f": ./x bench-reference --all --benchmark {','.join(again)}" if again else ""))
    return 1 if again else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
