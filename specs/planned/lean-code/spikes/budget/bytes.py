#!/usr/bin/env -S uv run --no-project --script
"""bytes.py STOPS_JSON VARIANT...: the code bytes of the whole runs without a stop (N = 0) on the gate's 20, as the
steps runner counts them: in all, per boundary over all 20 (code over instructions less blocks, stops.py's measure), and
the least of one benchmark, each against the first variant."""
import json, sys

data = json.loads(open(sys.argv[1]).read())
at = {(r["elf"], r["variant"]): r for r in data if r["n"] == 0}
elfs = sorted({e for e, _ in at})
variants = sys.argv[2:]
base = sum(at[e, variants[0]]["code"] for e in elfs)
print("| variant | code bytes, all 20 | against " + variants[0] + " | bytes per boundary, all 20 | the least |")
print("|---|---|---|---|---|")
for v in variants:
    code = sum(at[e, v]["code"] for e in elfs)
    bounds = sum(at[e, v]["instructions"] - at[e, v]["blocks"] for e in elfs)
    per = {e: at[e, v]["code"] / (at[e, v]["instructions"] - at[e, v]["blocks"]) for e in elfs}
    low = min(per, key=per.get)
    print(f"| {v} | {code:,} | {100 * (code / base - 1):+.2f} % | {code / bounds:.1f} | {per[low]:.1f} ({low}) |")
