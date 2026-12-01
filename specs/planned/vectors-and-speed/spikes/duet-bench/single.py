"""The condition run's single-round view: is one round enough? single.py cond.jsonl
A round's ratio against the median of the 6 rounds (which holds it, so the error is understated) and against the median of
the other 5; NEAR and PLAIN as in cond.py."""
import json, statistics as st, sys
from collections import defaultdict

import cond

recs = [json.loads(line) for line in open(sys.argv[1])]
B = defaultdict(dict)
for r in recs:
    if "condition" in r and "failed" not in r:
        B[r["condition"], r["benchmark"], r["round"]][r["slot"]] = r
R = defaultdict(dict)
for (c, b, rnd), v in B.items():
    if len(v) == 7:
        t = [v[s]["per_iter"] for s in range(7)]
        sims = t[::2]
        for s in (1, 3, 5):
            R["NEAR", c, v[s]["name"], b][rnd] = t[s] / st.mean((t[s - 1], t[s + 1]))
            R["PLAIN", c, v[s]["name"], b][rnd] = t[s] / sims[(rnd + cond.BENCHMARKS.index(b)) % 4]
print("per cell: each round's deviation from the median of the 6, % in round order; worst; rounds off by > 3 %, > 5 %")
tot = defaultdict(lambda: [0, 0, 0, 0, 0, 0])
for m in ("NEAR", "PLAIN"):
    for n in cond.RIVALS:
        for b in cond.BENCHMARKS:
            row = []
            for c in cond.CONDITIONS:
                v = R[m, c, n, b]
                md = st.median(v.values())
                d = [(v[k] / md - 1) * 100 for k in sorted(v)]
                lo = [abs(v[k] / st.median([x for j, x in v.items() if j != k]) - 1) * 100 for k in sorted(v)]
                e = tot[m, c]
                e[0] += len(d)
                e[1] += sum(abs(x) > 3 for x in d)
                e[2] += sum(abs(x) > 5 for x in d)
                e[3] += sum(x > 3 for x in lo)
                e[4] += sum(x > 5 for x in lo)
                e[5] = max(e[5], max(abs(x) for x in d))
                row.append(f"{c}: {' '.join(f'{x:+.1f}' for x in d)} worst {max(map(abs, d)):.1f}, >3 % {sum(abs(x) > 3 for x in d)}, "
                           f">5 % {sum(abs(x) > 5 for x in d)}")
            print(f"{m:6}{n:8}{b:11}", " | ".join(row))
print("\nall 12 cells: of the rounds, off by > 3 %, > 5 % (median of 6); against the median of the other 5; worst %")
for (m, c), e in tot.items():
    print(f"{m:6}{c:3} {e[0]} rounds: {e[1]} > 3 %, {e[2]} > 5 % (others: {e[3]}, {e[4]}); worst {e[5]:.1f}")
print("\nof the 6 rounds, how many have at least one of the 12 cells off by > 5 % (median of 6)")
for m in ("NEAR", "PLAIN"):
    for c in cond.CONDITIONS:
        bad = defaultdict(int)
        for n in cond.RIVALS:
            for b in cond.BENCHMARKS:
                v = R[m, c, n, b]
                md = st.median(v.values())
                for k, x in v.items():
                    bad[k] += abs(x / md - 1) > .05
        print(f"{m:6}{c:3} cells off per round:", {k: x for k, x in sorted(bad.items())})
print("\nthe rivals' geomean over the 4 benchmarks in each round against the median of the 6 rounds' geomeans, %")
for m in ("NEAR", "PLAIN"):
    for c in cond.CONDITIONS:
        for n in cond.RIVALS:
            g = [st.geometric_mean([R[m, c, n, b][k] for b in cond.BENCHMARKS]) for k in range(6)]
            md = st.median(g)
            print(f"{m:6}{c:3}{n:8}", " ".join(f"{(x / md - 1) * 100:+.1f}" for x in g), f"worst {max(abs(x / md - 1) for x in g) * 100:.1f}")
print("\nmedian of the 12 cells' SD of the log ratios, %, and the pooled one without nsichneu")
for m in ("NEAR", "PLAIN"):
    for c in cond.CONDITIONS:
        s = {(n, b): cond.log_sd(list(R[m, c, n, b].values())) * 100 for n in cond.RIVALS for b in cond.BENCHMARKS}
        print(f"{m:6}{c:3} median {st.median(s.values()):.1f}, pooled without nsichneu {cond.pooled([x for (n, b), x in s.items() if b != 'nsichneu']):.1f}")
print("\npost hoc: each run's time over its (condition, name, benchmark) median; by CPU share and by sibling share; n, median, max")
runs = [r for r in recs if "condition" in r and "failed" not in r]
med = defaultdict(list)
for r in runs:
    med[r["condition"], r["name"], r["benchmark"]].append(r["per_iter"])
for c in cond.CONDITIONS:
    for key, bands in (("cpu_share", ((0, .95), (.95, .98), (.98, 2))), ("sibling_busy", ((-1, .05), (.05, .15), (.15, 2)))):
        row = []
        for lo, hi in bands:
            v = [r["per_iter"] / st.median(med[c, r["name"], r["benchmark"]]) for r in runs
                 if r["condition"] == c and lo <= r[key] < hi]
            row.append(f"{lo}-{hi}: {len(v)} " + (f"{st.median(v):.3f} max {max(v):.2f}" if v else ""))
        print(f"{c:3}{key:13}", " | ".join(row))
print("the ten slowest runs over their median:")
for x, r in sorted(((r["per_iter"] / st.median(med[r["condition"], r["name"], r["benchmark"]]), i) for i, r in enumerate(runs)), reverse=True)[:10]:
    q = runs[r]
    print(f"{x:.2f} {q['condition']} {q['name']} {q['benchmark']} round {q['round']} slot {q['slot']}: CPU share {q['cpu_share']:.2f}, sibling "
          f"{q['sibling_busy']:.2f}, others {q['other_busy']:.1f}, clock median {st.median(q['clock_khz']) / 1e6:.2f}, temp {q['temp_go']:.0f}/{q['temp_end']:.0f}")
print("a wait at the cap, and the clock's median, in CP:", sum(r["wait_s"] > 19.8 for r in runs if r["condition"] == "CP"))
