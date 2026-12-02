#!/usr/bin/env -S uv run --no-project --script
"""quiet.py CYCLES_JSON [A/A LIMIT %]: per benchmark, the runs kept over the SMT limit (10 %) and the A/A; then the sums of
the minima against the first runner (cycles, instructions, stli, fe) over the benchmarks whose A/A is within the limit
(default 1 %), and the variants' cycle deltas beyond their benchmark's A/A, counted."""
import json, sys

res = json.loads(open(sys.argv[1]).read())
limit = float(sys.argv[2]) if len(sys.argv) > 2 else 1.0
benches = list(res)
names = list(res[benches[0]])
z, aa = names[0], names[1]
keys = ("cycles", "instr", "stli", "fe")
mins = {b: {n: {k: min(x[k] for x in res[b][n]) for k in keys} for n in names} for b in benches}
aas = {b: 100 * (mins[b][aa]["cycles"] / mins[b][z]["cycles"] - 1) for b in benches}
print("| benchmark | runs over the SMT limit (of 25) | A/A |\n|---|---|---|")
for b in benches:
    over = sum(x["smtp"] >= 10 for n in names for x in res[b][n])
    print(f"| {b} | {over} | {aas[b]:+.1f} % |")
quiet = [b for b in benches if abs(aas[b]) <= limit]
print(f"\nWithin {limit} % A/A: {len(quiet)} benchmarks: {', '.join(quiet)}\n")
tot = {n: {k: sum(mins[b][n][k] for b in quiet) for k in keys} for n in names}
print("| | " + " | ".join(names) + " |\n" + "|---" * (len(names) + 1) + "|")
for k in keys:
    print(f"| `{k}` | {tot[z][k] / 1e6:,.0f} M | " + " | ".join(
        f"{100 * (tot[n][k] / tot[z][k] - 1):+.2f} %" for n in names[1:]) + " |")
for a, c in (("6", "4"), ("6", "3"), ("4", "3")):
    if a in names and c in names:
        d = [100 * (mins[b][a]["cycles"] / mins[b][c]["cycles"] - 1) for b in quiet]
        print(f"\n{a} against {c}, cycles, the quiet benchmarks: " + ", ".join(f"{b} {x:+.1f}" for b, x in zip(quiet, d)))
