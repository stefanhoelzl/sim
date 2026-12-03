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

OTHERS = 25.0 * os.cpu_count()  # percent of one CPU: 25 % of the whole machine
SIBLINGS = 10.0  # percent of one CPU
AA_LIMIT = 0.08  # tools/bench/reference.py
CLOCK_HZ = 160_000_000
COMPETITORS = ("qemu", "qemu-icount", "renode", "unicorn")


def load(path):
    """{(simulator, benchmark): entry} of the file PATH, each benchmark under its name of today (common.RENAMED)."""
    return {(e["simulator"], renamed(e["benchmark"])): e for e in json.loads(pathlib.Path(path).read_text())}


def best(runs):
    return min(r["window_s"] for r in runs)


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
    our = best(ours["runs"][0::2])
    return ours, {s: best(e["runs"]) / our for s in COMPETITORS if (e := entries.get((s, b)))}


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
            check = best(ours["runs"][1::2]) / best(ours["runs"][0::2])
            if abs(check - 1) > AA_LIMIT:
                why.append(f"sim's two sets apart by {abs(check - 1):.1%}")
        if why:
            again.append(b)
            print(f"quiet: {b}: {'; '.join(why[:3])}", file=sys.stderr)
        if not ours:
            continue
        our = best(ours["runs"][0::2])
        memory = max(r["memory"] for r in ours["runs"]) / 2 ** 20
        rt = ours["cycles"] / CLOCK_HZ / our
        _, then = ratios(before, b)
        cells = [f"{now[s]:.2f}" if s in now else "-" for s in COMPETITORS]
        old = ", ".join(f"{then[s]:.2f}" if s in then else "-" for s in COMPETITORS)
        lines.append(f"| `{b}` | {our:.3f} | {rt:.2f} | {memory:.1f} | " + " | ".join(cells) + f" | {old} |")
    print("\n".join(lines))
    print(f"\n{len(benchmarks)} benchmarks, {len(again)} to run again"
          + (f": ./x bench-reference --all --benchmark {','.join(again)}" if again else ""))
    return 1 if again else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
