#!/usr/bin/env -S uv run --no-project --script
"""The cycles byte reads saved against the bound's in-block pairs (state-fields-bound.txt, the gate build) scaled by host
instructions to the bench window, and nsichneu in three cycle runs: pairs.py, in the repository's root. Evidence, not a tool of x."""
import json, re, statistics as st, sys, pathlib
E = pathlib.Path("specs/planned/vectors-and-speed/spikes")
d = json.loads((E / "byte-reads/cycles.json").read_text())
pairs = {}
for l in (E / "state-fields-bound.txt").read_text().splitlines():
    m = re.match(r"\| ([\w-]+) \| ([\d,]+) \|.*\| ([\d,]+) \|$", l)
    if m and "%" in l and "(" in l:
        pairs[m[1]] = (int(m[2].replace(",", "")), int(m[3].replace(",", "")))
bs = list(dict.fromkeys(r["benchmark"] for r in d["runs"]))
med = lambda b, n, k: st.median(r[k] for r in d["runs"] if r["benchmark"] == b and r["variant"] == n)
T = [0, 0, 0, 0]
print("| benchmark | pairs (M, bench window) | cycles saved (M) | saved per pair | IPC today | IPC byte | wall |\n|---|---|---|---|---|---|---|")
for b in bs:
    win, p = pairs[b]
    ct, cb, it, ib = med(b, "today", "emu_cycles"), med(b, "2 byte reads", "emu_cycles"), med(b, "today", "emu_instructions"), med(b, "2 byte reads", "emu_instructions")
    pb = p * it / win
    w = med(b, "2 byte reads", "wall_s") / med(b, "today", "wall_s") - 1
    print(f"| {b} | {pb / 1e6:.1f} | {(ct - cb) / 1e6:,.1f} | {(ct - cb) / pb if pb else float('nan'):.1f} | {it / ct:.2f} | {ib / cb:.2f} | {100 * w:+.1f} % |")
    T[0] += pb; T[1] += ct - cb
print(f"all {T[0] / 1e6:.0f} M pairs, {T[1] / 1e6:,.0f} M saved, {T[1] / T[0]:.1f} each; wall total",
      sum(med(b, '2 byte reads', 'wall_s') for b in bs) / sum(med(b, 'today', 'wall_s') for b in bs) - 1)
for k in ("byte-reads/cycles.json", "byte-reads/feature-9-cycles.json", "register-options/cycles.json"):
    dd = json.loads((E / k).read_text())
    print(k)
    for n in dict.fromkeys(r["variant"] for r in dd["runs"]):
        for b in ("nsichneu",):
            v = sorted(round(r["emu_cycles"] / 1e6) for r in dd["runs"] if r["variant"] == n and r["benchmark"] == b)
            print(" ", b, n, v, "median", round(st.median(v)))
for b in ("nsichneu",):
    print({n: round(med(b, n, "emu_instructions") / 1e6) for n in ("today", "3 layout")})
