#!/usr/bin/env -S uv run --no-project --script
"""table.py CYCLES_JSON [EVENT]: the tables of abv.py's runs, as Markdown: per benchmark the minimum of the rounds of each
runner against the first's, in cycles and instructions; `*` marks a cycles delta beyond the benchmark's A/A (the second
runner, today again); the sum over all benchmarks; the share of the bound (runner `2`) each reaches. With EVENT (stli,
fe, brmiss), that event's minimum per benchmark against the first's, as a change in events per 1000 cycles."""
import json, statistics, sys

res = json.loads(open(sys.argv[1]).read())
event = sys.argv[2] if len(sys.argv) > 2 else None
benches = list(res)
names = list(res[benches[0]])
z, aa = names[0], names[1]
mins = {b: {n: {k: min(x[k] for x in res[b][n]) for k in ("cycles", "instr", "stli", "fe", "brmiss")} for n in names}
        for b in benches}


def d(b, n, k):
    return 100 * (mins[b][n][k] / mins[b][z][k] - 1)


if event:
    print(f"`{event}` per 1000 cycles, the minimum of the rounds, then each runner's change\n")
    print("| benchmark | " + z + " | " + " | ".join(names[1:]) + " |\n" + "|---" * (len(names) + 1) + "|")
    for b in benches:
        base = 1000 * mins[b][z][event] / mins[b][z]["cycles"]
        print(f"| {b} | {base:.2f} | " + " | ".join(
            f"{1000 * mins[b][n][event] / mins[b][n]['cycles'] - base:+.2f}" for n in names[1:]) + " |")
    sys.exit()

print("| benchmark | " + z + " (M cycles) | " + " | ".join(names[1:]) + " | SMT share |\n" + "|---" * (len(names) + 2) + "|")
for b in benches:
    floor = abs(d(b, aa, "cycles"))
    cells = []
    for n in names[1:]:
        c, i = d(b, n, "cycles"), d(b, n, "instr")
        mark = "*" if n != aa and abs(c) > floor else ""
        cells.append(f"{c:+.1f}{mark} / {i:+.1f}")
    smt = statistics.median(x["smtp"] for n in names for x in res[b][n])
    print(f"| {b} | {mins[b][z]['cycles'] / 1e6:,.0f} | " + " | ".join(cells) + f" | {smt:.0f} % |")
tot = {n: {k: sum(mins[b][n][k] for b in benches) for k in ("cycles", "instr")} for n in names}
pct = {n: {k: 100 * (tot[n][k] / tot[z][k] - 1) for k in ("cycles", "instr")} for n in names}
print(f"| all {len(benches)} | {tot[z]['cycles'] / 1e6:,.0f} | " + " | ".join(
    f"{pct[n]['cycles']:+.2f} / {pct[n]['instr']:+.2f}" for n in names[1:]) + " | |")
if "2" in names:
    print("\nShare of the bound (runner 2) over all benchmarks, cycles / instructions: " + ", ".join(
        f"{n} {100 * pct[n]['cycles'] / pct['2']['cycles']:.0f} % / {100 * pct[n]['instr'] / pct['2']['instr']:.0f} %"
        for n in names[1:] if n not in (aa, "2")))
runs = [x for b in benches for n in names for x in res[b][n]]
print(f"\nRuns kept: {len(runs)}; tries: {sum(x['tries'] for x in runs)}; over the SMT limit after 6 tries: "
      f"{sum(x['smtp'] >= 10 for x in runs)}; self-checks failed: {sum(not x['ok'] for x in runs)}; "
      f"load1 median {statistics.median(x['load1'] for x in runs):.1f}, max {max(x['load1'] for x in runs):.1f}")
guest = {b: {n: sorted({x.get('guest') for x in res[b][n]}) for n in names} for b in benches}
odd = [(b, n) for b in benches for n in names if n != "2" and guest[b][n] != guest[b][z]]
print(f"Window guest cycles different from {z}'s (but the bound's, which charges nothing): {odd or 'none'}")
