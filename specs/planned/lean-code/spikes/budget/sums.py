#!/usr/bin/env -S uv run --no-project --script
"""sums.py CYCLES_JSON: per runner, the sum over the benchmarks of each counter's minimum of the rounds, against the first
runner's: cycles, instructions, stli, fe (the report's "sum of the minima against today")."""
import json, sys

res = json.loads(open(sys.argv[1]).read())
benches = list(res)
names = list(res[benches[0]])
keys = ("cycles", "instr", "stli", "fe")
tot = {n: {k: sum(min(x[k] for x in res[b][n]) for b in benches) for k in keys} for n in names}
z = names[0]
print("| | " + " | ".join(names) + " |\n" + "|---" * (len(names) + 1) + "|")
for k in keys:
    print(f"| `{k}` | {tot[z][k] / 1e6:,.0f} M | " + " | ".join(
        f"{100 * (tot[n][k] / tot[z][k] - 1):+.2f} %" for n in names[1:]) + " |")
