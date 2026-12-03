"""ab.py JSON...: abv.py's runs compared round by round (the milestone's decision; placement-coremark/pool.py's method):
per benchmark, each runner's cycles against the first runner's of the same round, the median of those ratios and a 95 %
bootstrap range (2,000 resamples, seed 1); over all benchmarks the same of every (benchmark, round) pair pooled. The
second runner is the first again, the A/A; a later runner loses where its range lies wholly above the A/A's. Then the
hardware's L1-I misses (`icmiss`) and op-cache misses (`ocmiss`), the median of the paired ratios. Later files replace
a benchmark of the earlier ones (a flagged benchmark rerun alone)."""
import json, random, statistics, sys

res = {}
for f in sys.argv[1:]:
    res.update(json.loads(open(f).read()))
benches = list(res)
names = list(res[benches[0]])
z, aa = names[0], names[1]


def ratios(b, n, k="cycles"):
    return [y[k] / x[k] - 1 for x, y in zip(res[b][z], res[b][n])]


def summary(r):
    random.seed(1)
    boot = sorted(statistics.median(random.choices(r, k=len(r))) for _ in range(2000))
    return 100 * statistics.median(r), 100 * boot[50], 100 * boot[1949]


def cell(s):
    return f"{s[0]:+.2f} ({s[1]:+.2f} to {s[2]:+.2f})"


print("Cycles against " + z + " in the same round, in %: the median (95 % range); `loss` where the range lies wholly "
      "above the A/A's.\n")
print("| benchmark | " + z + " (M cycles, median) | " + " | ".join(names[1:]) + " | rounds | SMT share |\n"
      + "|---" * (len(names) + 3) + "|")
pooled = {n: [] for n in names[1:]}
losses = []
for b in benches:
    floor = summary(ratios(b, aa))
    cells = []
    for n in names[1:]:
        r = ratios(b, n)
        pooled[n] += r
        s = summary(r)
        lost = n != aa and s[1] > floor[2]
        losses += [f"{b} ({n})"] if lost else []
        cells.append(cell(s) + (" **loss**" if lost else ""))
    smt = statistics.median(x["smtp"] for n in names for x in res[b][n])
    base = statistics.median(x["cycles"] for x in res[b][z])
    print(f"| {b} | {base / 1e6:,.0f} | " + " | ".join(cells) + f" | {len(res[b][z])} | {smt:.0f} % |")
print(f"| all {len(benches)}, pooled | | " + " | ".join(cell(summary(pooled[n])) for n in names[1:]) + " | | |")
print("\nLosses: " + (", ".join(losses) or "none"))
print("\nL1-I misses / op-cache misses against " + z + "'s in the same round, the median, in %\n")
print("| benchmark | " + " | ".join(names[1:]) + " |\n" + "|---" * len(names) + "|")
for b in benches:
    print(f"| {b} | " + " | ".join(f"{100 * statistics.median(ratios(b, n, 'icmiss')):+.1f} / "
                                     f"{100 * statistics.median(ratios(b, n, 'ocmiss')):+.1f}" for n in names[1:]) + " |")
runs = [x for b in benches for n in names for x in res[b][n]]
print(f"\nRuns kept: {len(runs)}; tries: {sum(x['tries'] for x in runs)}; over the SMT limit after 6 tries: "
      f"{sum(x['smtp'] >= 10 for x in runs)}; self-checks failed: {sum(not x['ok'] for x in runs)}; "
      f"load1 median {statistics.median(x['load1'] for x in runs):.1f}, max {max(x['load1'] for x in runs):.1f}")
guest = {b: {n: sorted({x.get('guest') for x in res[b][n]}) for n in names} for b in benches}
odd = [(b, n) for b in benches for n in names if guest[b][n] != guest[b][z]]
print(f"Window guest cycles different from {z}'s: {odd or 'none'}")
