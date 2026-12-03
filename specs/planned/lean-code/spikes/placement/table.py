"""table.py CYCLES_JSON...: abv.py's runs as Markdown (budget/table.py, cut to this spike's counters): per benchmark the
minimum of the rounds of each runner against the first's, in cycles and instructions, `*` a cycles delta past the
benchmark's |A/A| (the second runner, today again) in the same run; the sum over all benchmarks; then the hardware's
L1-I misses (`icmiss`) and op-cache misses (`ocmiss`), the minimum, against the first's. Later files replace a
benchmark of the earlier ones (a flagged benchmark rerun alone)."""
import json, statistics, sys

res = {}
for f in sys.argv[1:]:
    res.update(json.loads(open(f).read()))
benches = list(res)
names = list(res[benches[0]])
z, aa = names[0], names[1]
KEYS = ("cycles", "instr", "icmiss", "ocmiss")
mins = {b: {n: {k: min(x[k] for x in res[b][n]) for k in KEYS} for n in names} for b in benches}


def d(b, n, k):
    return 100 * (mins[b][n][k] / mins[b][z][k] - 1)


print("| benchmark | " + z + " (M cycles) | " + " | ".join(names[1:]) + " | rounds | SMT share |\n"
      + "|---" * (len(names) + 3) + "|")
for b in benches:
    floor = abs(d(b, aa, "cycles"))
    cells = []
    for n in names[1:]:
        c, i = d(b, n, "cycles"), d(b, n, "instr")
        mark = "*" if n != aa and abs(c) > floor else ""
        cells.append(f"{c:+.1f}{mark} / {i:+.1f}")
    smt = statistics.median(x["smtp"] for n in names for x in res[b][n])
    print(f"| {b} | {mins[b][z]['cycles'] / 1e6:,.0f} | " + " | ".join(cells)
          + f" | {len(res[b][z])} | {smt:.0f} % |")
tot = {n: {k: sum(mins[b][n][k] for b in benches) for k in KEYS} for n in names}
pct = {n: {k: 100 * (tot[n][k] / tot[z][k] - 1) for k in KEYS} for n in names}
print(f"| all {len(benches)} | {tot[z]['cycles'] / 1e6:,.0f} | " + " | ".join(
    f"{pct[n]['cycles']:+.2f} / {pct[n]['instr']:+.2f}" for n in names[1:]) + " | | |")
print("\nL1-I misses / op-cache misses, the minimum, against " + z + "'s\n")
print("| benchmark | " + z + " (M) | " + " | ".join(names[1:]) + " |\n" + "|---" * (len(names) + 1) + "|")
for b in benches:
    print(f"| {b} | {mins[b][z]['icmiss'] / 1e6:,.1f} / {mins[b][z]['ocmiss'] / 1e6:,.1f} | " + " | ".join(
        f"{d(b, n, 'icmiss'):+.1f} / {d(b, n, 'ocmiss'):+.1f}" for n in names[1:]) + " |")
print(f"| all {len(benches)} | {tot[z]['icmiss'] / 1e6:,.1f} / {tot[z]['ocmiss'] / 1e6:,.1f} | " + " | ".join(
    f"{pct[n]['icmiss']:+.1f} / {pct[n]['ocmiss']:+.1f}" for n in names[1:]) + " |")
runs = [x for b in benches for n in names for x in res[b][n]]
print(f"\nRuns kept: {len(runs)}; tries: {sum(x['tries'] for x in runs)}; over the SMT limit after 6 tries: "
      f"{sum(x['smtp'] >= 10 for x in runs)}; self-checks failed: {sum(not x['ok'] for x in runs)}; "
      f"load1 median {statistics.median(x['load1'] for x in runs):.1f}, max {max(x['load1'] for x in runs):.1f}")
guest = {b: {n: sorted({x.get('guest') for x in res[b][n]}) for n in names} for b in benches}
odd = [(b, n) for b in benches for n in names if guest[b][n] != guest[b][z]]
print(f"Window guest cycles different from {z}'s: {odd or 'none'}")
