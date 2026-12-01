"""The tables of the one-after-another run (quiet.py run ... seq). alone.py quiet.jsonl"""
import json, statistics as st, sys
from collections import defaultdict

import quiet

recs = [json.loads(line) for line in open(sys.argv[1])]
ran = [r for r in recs if "sims" in r]
NAMES = ["sim", "simb", *quiet.RIVALS]


def one(r):
    return next(iter(r["sims"].values()))


print(f"records {len(recs)}, failed {len(recs) - len(ran)}, marked {sum(r['marked'] for r in recs)}, span "
      f"{(ran[-1]['t'] - ran[0]['t']) / 60:.1f} min, load1 {min(r['load1'] for r in ran):.1f}..{max(r['load1'] for r in ran):.1f}, "
      f"other CPUs busy median {st.median(r['other_busy'] for r in ran):.2f} max {max(r['other_busy'] for r in ran):.2f}, "
      f"temperature C {min(r['temp_c'] for r in ran):.0f}..{max(r['temp_c'] for r in ran):.0f}")
for r in recs:
    if r["marked"]:
        print("marked:", r["round"], r["benchmark"], r["group"], "attempt", r["attempt"],
              f"sibling {one(r)['sibling_busy']:.2f}" if "sims" in r else r["failed"])
sets = {"first attempts": quiet.used(recs, True), "with repeats": quiet.used(recs)}
for title, good in sets.items():
    T = defaultdict(dict)
    for r in good:
        T[r["group"], r["benchmark"]][r["round"]] = one(r)
    print(f"\n== {title}")
    print("time per iteration (us), median (min..max) over 6, % of median; halves' medians")
    for n in NAMES:
        for b in quiet.BENCHMARKS:
            v = {k: s["per_iter"] * 1e6 for k, s in T[n, b].items()}
            m = st.median(v.values())
            h = [st.median(quiet.half(v, k)) for k in (0, 1)]
            print(f"{n:8}{b:12}{m:10.1f} ({min(v.values()) / m * 100 - 100:+.1f} .. {max(v.values()) / m * 100 - 100:+.1f} %)"
                  f"  halves {quiet.apart(*h):.1f} %")
    R = quiet.ratios(good)
    print("ratio to us of the same round, median (min..max) over 6; halves; median of medians by halves")
    worst = defaultdict(list)
    for n in NAMES[1:]:
        for b in quiet.BENCHMARKS:
            v = R["seq", b, n]
            h = [st.median(quiet.half(v, k)) for k in (0, 1)]
            # what today's form would say: each simulator's median of the half's 3 runs, divided
            d = [st.median(quiet.half({k: s["per_iter"] for k, s in T[n, b].items()}, k2)) /
                 st.median(quiet.half({k: s["per_iter"] for k, s in T["sim", b].items()}, k2)) for k2 in (0, 1)]
            worst[n].append((quiet.apart(*h), quiet.apart(*d)))
            print(f"{n:8}{b:12}{st.median(v.values()):7.3f} ({min(v.values()):.3f}..{max(v.values()):.3f})  "
                  f"{h[0]:.3f} {h[1]:.3f} {quiet.apart(*h):4.1f} % | ratio of medians {d[0]:.3f} {d[1]:.3f} {quiet.apart(*d):4.1f} %")
        g = [st.geometric_mean([st.median(quiet.half(R["seq", b, n], k)) for b in quiet.BENCHMARKS]) for k in (0, 1)]
        print(f"{n:8}halves: mean {st.mean(a for a, _ in worst[n]):.1f} worst {max(a for a, _ in worst[n]):.1f} % (ratio of "
              f"medians mean {st.mean(b for _, b in worst[n]):.1f} worst {max(b for _, b in worst[n]):.1f} %), geomean "
              f"{g[0]:.3f} {g[1]:.3f} {quiet.apart(*g):.1f} %")
print("\nmarked runs against the unmarked ones of the same simulator and benchmark (all attempts): time over their median")
base = defaultdict(list)
for r in ran:
    if not r["marked"]:
        base[r["group"], r["benchmark"]].append(one(r)["per_iter"])
for r in ran:
    if r["marked"]:
        print(r["group"], r["benchmark"], r["round"], f"attempt {r['attempt']} sibling {one(r)['sibling_busy']:.2f}: "
              f"{one(r)['per_iter'] / st.median(base[r['group'], r['benchmark']]):.2f}" if base[r["group"], r["benchmark"]] else "no base")
print("\nsibling share and time over the cell's median, all attempts: by band (n), median")
bands = defaultdict(list)
for r in ran:
    s = one(r)
    m = st.median(one(q)["per_iter"] for q in ran if (q["group"], q["benchmark"]) == (r["group"], r["benchmark"]))
    k = "<5 %" if s["sibling_busy"] < .05 else "<15 %" if s["sibling_busy"] < .15 else "<60 %" if s["sibling_busy"] < .6 else ">=60 %"
    bands[k].append(s["per_iter"] / m)
print({k: f"{st.median(v):.3f} max {max(v):.2f} (n={len(v)})" for k, v in bands.items()})
print("\nclock at the window's end (GHz), CPU share, by CPU and by simulator: median (min..max)")
for key in ("cpu", "simulator"):
    v = defaultdict(list)
    for r in ran:
        v[one(r)["cpus"][0] if key == "cpu" else r["group"]].append(one(r)["clock_khz"] / 1e6)
    print({k: f"{st.median(q):.2f} ({min(q):.2f}..{max(q):.2f})" for k, q in sorted(v.items(), key=str)})
print("time over the cell's median, by CPU:", {c: f"{st.median(q):.3f} (n={len(q)})" for c, q in sorted((lambda v: (
    [v[one(r)["cpus"][0]].append(one(r)["per_iter"] / st.median(one(q)["per_iter"] for q in ran if (q["group"], q["benchmark"])
     == (r["group"], r["benchmark"]))) for r in ran], v)[1])(defaultdict(list)).items())})
print("start (launch to first trigger), seconds, median (min..max):", {n: f"{st.median(v):.3f} ({min(v):.3f}..{max(v):.3f})"
      for n in NAMES for v in [[one(r)["start_s"] for r in ran if r["group"] == n]]})
print("window seconds, median:", {n: f"{st.median([one(r)['wall_s'] for r in ran if r['group'] == n]):.2f}" for n in NAMES},
      "| mean seconds a run", f"{st.mean(r['seconds'] for r in recs):.2f}")
