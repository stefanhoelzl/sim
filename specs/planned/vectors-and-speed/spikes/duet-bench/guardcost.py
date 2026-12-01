"""Guarded against unguarded, and four against pair, from the kept data (post hoc). guardcost.py WORK"""
import json, pathlib, statistics as st, sys
from collections import defaultdict

w = pathlib.Path(sys.argv[1])
rd = lambda *ns: [json.loads(l) for n in ns for l in open(w / f"{n}.jsonl")]
U, G = rd("asis", "fresh"), rd("gasis", "gfresh")
BS = ["aha-mont64", "coremark", "nsichneu", "st"]
N = ["sim", "f14", "qemu", "renode", "unicorn"]


def times(recs, design, x, b, lim=None):
    return [s["per_iter"] for r in recs if r["design"] == design and r["benchmark"] == b and x in r["sims"]
            for s in [r["sims"][x]] if lim is None or s["sibling_busy"] < lim]


print("1. time per iteration, sequential: guarded / unguarded with the sibling under 10 % busy (n guarded/unguarded)")
for x in N:
    print(f"{x:8}", ", ".join(f"{b} {st.median(g) / st.median(u):.2f} ({len(g)}/{len(u)})" for b in BS
                              for g, u in [(times(G, 'seq', x, b), times(U, 'seq', x, b, .1))]))

print("\n3. rival/sim: ratio of medians, sequential and pair, unguarded (all runs; both siblings < 10 %) and guarded")


def pair_ratio(recs, x, b, lim=None):
    v = [r["sims"][x]["per_iter"] / r["sims"]["sim"]["per_iter"] for r in recs if r["design"] == "pair"
         and r["group"] == f"sim+{x}" and r["benchmark"] == b
         and (lim is None or max(s["sibling_busy"] for s in r["sims"].values()) < lim)]
    return f"{st.median(v):.3f}({len(v)})" if v else "none"


for x in N[1:]:
    for b in BS:
        sq = lambda recs, lim: st.median(times(recs, "seq", x, b, lim)) / st.median(times(recs, "seq", "sim", b, lim))
        print(f"{x:8}{b:11} seq: all {sq(U, None):.3f}, idle sibling {sq(U, .1):.3f}, guarded {sq(G, None):.3f} | pair: all "
              f"{pair_ratio(U, x, b)}, idle siblings {pair_ratio(U, x, b, .1)}, guarded {pair_ratio(G, x, b)}")

print("\n4a. unguarded, idle sibling (<10 %): time per iteration over sequential, pair and four (n seq/pair/four)")
for x in ["sim", *N[2:]]:
    row = []
    for b in BS:
        s, p, f = (times(U, d, x, b, .1) for d in ("seq", "pair", "four"))
        row.append(f"{b} pair {st.median(p) / st.median(s):.2f} four {st.median(f) / st.median(s):.2f} ({len(s)}/{len(p)}/{len(f)})"
                   if s and p and f else f"{b} none ({len(s)}/{len(p)}/{len(f)})")
    print(f"{x:8}", ", ".join(row))

print("\n4b. the pinned CPU's sibling busy share, asis and fresh: share of runs above 50 %, by CPU and design")
for d in ("seq", "pair", "four"):
    v = defaultdict(list)
    for r in U:
        if r["design"] == d:
            for s in r["sims"].values():
                v[s["cpus"][0]].append(s["sibling_busy"])
    print(d, {c: f"{sum(y > .5 for y in q) / len(q):.2f} (n={len(q)})" for c, q in sorted(v.items())})
v = defaultdict(list)
for r in U:
    v[r["design"]].append(sum(s["sibling_busy"] > .5 for s in r["sims"].values()) > 0)
print("share of groups with at least one sibling above 50 %:", {d: f"{st.mean(q):.2f}" for d, q in v.items()})

print("\n4c. sim's time in four over its median, A/A four groups: with Renode, and without (the left-out round), idle and any sibling")
for lim in (.1, None):
    row = []
    for b in BS:
        g = defaultdict(list)
        for r in U:
            if r["design"] == "four" and "simb" in r["sims"] and r["benchmark"] == b:
                for n in ("sim", "simb"):
                    if lim is None or r["sims"][n]["sibling_busy"] < lim:
                        g["renode" in r["sims"]].append(r["sims"][n]["per_iter"])
        base = st.median(times(U, "seq", "sim", b, .1))
        row.append(f"{b} with " + (f"{st.median(g[True]) / base:.2f}" if g[True] else "none") + f" ({len(g[True])}) without "
                   + (f"{st.median(g[False]) / base:.2f}" if g[False] else "none") + f" ({len(g[False])})")
    print("idle" if lim else "any ", ", ".join(row))

A = rd("all20")
print("\nall20 partial: QEMU and f14 pairs, guarded, rounds kept, A/A simb/sim")
for x in ("simb", "f14", "qemu"):
    v = defaultdict(list)
    for r in A:
        if r["group"] == f"sim+{x}":
            v[r["benchmark"]].append(r["sims"][x]["per_iter"] / r["sims"]["sim"]["per_iter"])
    print(x, {b: f"{st.median(q):.3f} IQR {(st.quantiles(q, n=4)[2] - st.quantiles(q, n=4)[0]) / st.median(q) * 100:.1f}% n{len(q)}" for b, q in sorted(v.items())})
