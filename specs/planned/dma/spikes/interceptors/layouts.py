"""layouts.py ELFDIR ROUNDS SEEDS FORM,FORM... BENCHMARK...: user cycles of whole runs of bin/s-FORM-SEED, the builds of each form with its
functions in the random order of each seed (mold --shuffle-sections). All runs of a round interleaved, pinned to the idlest CPU. Per
binary the median over the rounds; per form the median over its seeds against the first form's, and the range of its seeds against
that same median."""
import runpy, statistics, sys, os
here = os.path.dirname(os.path.abspath(__file__))
elfs, rounds, seeds, forms, names = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4].split(","), sys.argv[5:]
sys.argv = ["cycles.py", elfs, "0", "none"]
lib = runpy.run_path(f"{here}/cycles.py")
raw = open(f"{here}/layouts.raw", "a")
for name in names:
    runs = [(f, s) for s in range(1, seeds + 1) for f in forms]
    got = {r: [] for r in runs}
    for k in range(rounds):
        cpu = lib["quiet"]()
        for r in runs[k * 7 % len(runs):] + runs[:k * 7 % len(runs)]:
            got[r].append(lib["run"](f"s-{r[0]}-{r[1]}", name, cpu)[0])
        print(name, k, *(f"{f}-{s}:{got[f, s][-1]}" for f, s in runs), file=raw, flush=True)
    med = {r: statistics.median(got[r]) for r in runs}
    base = statistics.median(med[forms[0], s] for s in range(1, seeds + 1))
    spread = statistics.median((sorted(v)[len(v) * 3 // 4] - sorted(v)[len(v) // 4]) / statistics.median(v) for v in got.values())
    out = []
    for f in forms:
        d = sorted(100 * (med[f, s] / base - 1) for s in range(1, seeds + 1))
        out.append(f"{f} {statistics.median(d):+5.1f} [{d[0]:+.1f}, {d[-1]:+.1f}]")
    print(f"{name:27}", "  ".join(out), f" runs' quartiles {100 * spread:.1f}", flush=True)
