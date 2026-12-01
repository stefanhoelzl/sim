"""The condition run's load: per benchmark, simulator, and condition, and per run; and whether the ratios that are off go
with busy runs. load.py cond.jsonl RUNS.txt"""
import json, math, random, statistics as st, sys
from collections import defaultdict

import cond

recs = [json.loads(line) for line in open(sys.argv[1])]
runs = [r for r in recs if "condition" in r and "failed" not in r]
B = defaultdict(dict)
for r in runs:
    B[r["condition"], r["benchmark"], r["round"]][r["slot"]] = r
R = defaultdict(dict)
for (c, b, rnd), v in B.items():
    for s in (1, 3, 5):
        v[s]["near"] = v[s]["per_iter"] / st.mean((v[s - 1]["per_iter"], v[s + 1]["per_iter"]))
        R[c, v[s]["name"], b][rnd] = v[s]["near"]


def clock(r):
    return st.median(r["clock_khz"]) / 1e6, min(r["clock_khz"]) / 1e6


with open(sys.argv[2], "w") as f:
    print("cond round benchmark slot name sibling others cpu_share load1 temp_before temp_go temp_end wait_s clock_med "
          "clock_min us_per_iter near_ratio", file=f)
    for r in runs:
        m, lo = clock(r)
        print(r["condition"], r["round"], r["benchmark"], r["slot"], r["name"], f"{r['sibling_busy']:.2f} {r['other_busy']:.2f} "
              f"{r['cpu_share']:.2f} {r['load1']:.1f} {r['temp_before']:.0f} {r['temp_go']:.0f} {r['temp_end']:.0f} {r['wait_s']:.1f} "
              f"{m:.2f} {lo:.2f} {r['per_iter'] * 1e6:.1f}", f"{r['near']:.3f}" if "near" in r else "-", file=f)
print("median over the runs (maximum, for the CPU share and the clock's minimum the minimum); time in us, NEAR ratio")
print(f"{'':27}{'n':>3} {'sibling':>12} {'others':>12} {'CPU share':>13} {'load1':>6} {'T before':>9} {'T end':>6} {'clock med':>10} {'clock min':>12} {'time':>10} {'ratio':>7}")
for b in cond.BENCHMARKS:
    for n in ["sim", *cond.RIVALS]:
        for c in cond.CONDITIONS:
            s = [r for r in runs if (r["benchmark"], r["name"], r["condition"]) == (b, n, c)]
            g = lambda k: st.median(r[k] for r in s)
            m = [clock(r) for r in s]
            near = [r["near"] for r in s if "near" in r]
            print(f"{b:12}{n:8}{c:6}{len(s):>4} {g('sibling_busy'):5.2f} ({max(r['sibling_busy'] for r in s):.2f}) "
                  f"{g('other_busy'):5.2f} ({max(r['other_busy'] for r in s):.2f}) {g('cpu_share'):6.3f} ({min(r['cpu_share'] for r in s):.2f}) "
                  f"{g('load1'):6.1f} {g('temp_before'):9.0f} {g('temp_end'):6.0f} {st.median(x for x, _ in m):10.2f} "
                  f"{st.median(x for _, x in m):6.2f} ({min(x for _, x in m):.2f}) {g('per_iter') * 1e6:10.1f} " + (f"{st.median(near):7.3f}" if near else ""))


def ranks(v):
    o = sorted(range(len(v)), key=lambda i: v[i])
    out, i = [0.0] * len(v), 0
    while i < len(o):
        j = i
        while j + 1 < len(o) and v[o[j + 1]] == v[o[i]]:
            j += 1
        for k in range(i, j + 1):
            out[o[k]] = (i + j) / 2
        i = j + 1
    return out


def pearson(a, b):
    ma, mb = st.mean(a), st.mean(b)
    sa, sb = math.sqrt(sum((x - ma) ** 2 for x in a)), math.sqrt(sum((x - mb) ** 2 for x in b))
    return sum((x - ma) * (y - mb) for x, y in zip(a, b)) / (sa * sb) if sa and sb else 0.0


rng, N, tests = random.Random(1), 4000, []
print("\nSpearman of |log(NEAR ratio / its cell's median)| with the load of the three runs (the rival and its two neighbours); "
      "the signed deviation with the rival's load minus its neighbours'. n = 72 per condition")
for c in cond.CONDITIONS:
    devs, X = [], defaultdict(list)
    for (cc, b, rnd), v in sorted(B.items()):
        if cc != c:
            continue
        for s in (1, 3, 5):
            x, nb = v[s], (v[s - 1], v[s + 1])
            devs.append(math.log(x["near"] / st.median(R[c, x["name"], b].values())))
            three = (x, *nb)
            X["sibling max"].append(max(r["sibling_busy"] for r in three))
            X["others max"].append(max(r["other_busy"] for r in three))
            X["CPU share min"].append(min(r["cpu_share"] for r in three))
            X["load1"].append(x["load1"])
            X["temp end max"].append(max(r["temp_end"] for r in three))
            X["clock median min"].append(min(clock(r)[0] for r in three))
            X["clock min min"].append(min(clock(r)[1] for r in three))
            X["~sibling rival - neighbours"].append(x["sibling_busy"] - st.mean(r["sibling_busy"] for r in nb))
            X["~CPU share rival - neighbours"].append(x["cpu_share"] - st.mean(r["cpu_share"] for r in nb))
            X["~clock median rival - neighbours"].append(clock(x)[0] - st.mean(clock(r)[0] for r in nb))
    for k, x in X.items():
        y = ranks(devs if k.startswith("~") else [abs(d) for d in devs])
        rx = ranks(x)
        rho, hits, z = pearson(rx, y), 0, y[:]
        for _ in range(N):
            rng.shuffle(z)
            hits += abs(pearson(rx, z)) >= abs(rho) - 1e-12
        tests.append((c, k, rho, (hits + 1) / (N + 1)))
for c, k, rho, p in tests:
    print(f"{c:3}{k:34} rho {rho:+.2f} p {p:.4f}" + ("  *" if p < .05 / len(tests) else ""))
print(f"{len(tests)} tests; * is below 0.05 / {len(tests)} = {.05 / len(tests):.4f}")
print("\nthe ten ratios furthest from their cell's median: deviation %, sibling and CPU share of the neighbour before, the rival, the neighbour after")
w = sorted(((math.log(v[s]["near"] / st.median(R[c, v[s]["name"], b].values())), c, b, rnd, s) for (c, b, rnd), v in B.items()
            for s in (1, 3, 5)), key=lambda t: -abs(t[0]))[:10]
for d, c, b, rnd, s in w:
    v = B[c, b, rnd]
    print(f"{math.expm1(d) * 100:+6.1f} {c:3}{v[s]['name']:8}{b:11} round {rnd}", [f"{v[q]['sibling_busy']:.2f}/{v[q]['cpu_share']:.2f}" for q in (s - 1, s, s + 1)])
