#!/usr/bin/env -S uv run --no-project --script
"""sums.py COUNTS: the table of the counts of every variant, summed over the 20 benchmarks (sums.txt)."""
import json, pathlib, sys
O = pathlib.Path(sys.argv[1])
V = ["base", "all", "today", "1b", "2", "3", "4", "4c", "5", "6"]
K = ["generated", "rust", "forwardings", "loads", "stores", "i1", "ll", "near64", "rmw64", "bytes"]
d = {v: json.loads((O / f"{v}.json").read_text()) for v in V}
print("| | " + " | ".join(K) + " |")
print("|---" * (len(K) + 1) + "|")
for v in V:
    s = {k: sum(n[k] for n in d[v].values()) for k in K}
    print(f"| {v} | " + " | ".join(f"{s[k]:,}" for k in K) + " |")
