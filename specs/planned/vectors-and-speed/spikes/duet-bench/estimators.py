"""Which number of the runs moves least between sessions and between halves of one session: the lead's check of the
quiet-host run (out/cond.jsonl) and of two sessions an hour apart (out/asis.jsonl, out/fresh.jsonl), 2026-12-01.

  uv run --no-project python -I estimators.py out

Prints, per condition, the movement of the ratio to us between 3 of the 6 rounds and the other 3 (all 10 splits, 12
cells) for the median, the mean, best/best, and best/best with equal run counts, and for a cached rival against a new time of ours.
"""
import collections, itertools, json, math, statistics as st, sys

OUT = sys.argv[1]
RIVALS = ("qemu", "renode", "unicorn")


def records(name):
    return [json.loads(l) for l in open(f"{OUT}/{name}.jsonl")]


def cells(condition):
    d = collections.defaultdict(dict)
    for r in records("cond"):
        if "warmup" not in r and "per_iter" in r and r["condition"] == condition:
            d[r["benchmark"], r["round"]][r["slot"]] = r
    out = collections.defaultdict(dict)
    for (b, rd), s in d.items():
        runs = [s[k] for k in sorted(s)]
        us = [x["per_iter"] for x in runs if x["name"] == "sim"]
        for i, r in enumerate(runs):
            if r["name"] in RIVALS:
                out[b, r["name"]][rd] = (r["per_iter"], runs[i - 1]["per_iter"], runs[i + 1]["per_iter"], us)
    return out


ESTIMATES = {
    "median of ratios": lambda rows: st.median(x[0] / ((x[1] + x[2]) / 2) for x in rows),
    "mean of ratios": lambda rows: st.mean(x[0] / ((x[1] + x[2]) / 2) for x in rows),
    "best/best (all ours)": lambda rows: min(x[0] for x in rows) / min(min(x[3]) for x in rows),
    "best/best (neighbours)": lambda rows: min(x[0] for x in rows) / min(min(x[1], x[2]) for x in rows),
    "best/best (run before)": lambda rows: min(x[0] for x in rows) / min(x[1] for x in rows),
}

for condition in ("N", "P", "CP"):
    data = cells(condition)
    print(f"condition {condition}: 3 rounds against the other 3, all 12 cells, all 10 splits")
    for name, est in ESTIMATES.items():
        moves = []
        for rd in data.values():
            for a in itertools.combinations(sorted(rd), 3):
                b = [r for r in rd if r not in a]
                moves.append(abs(math.log(est([rd[r] for r in a]) / est([rd[r] for r in b]))))
        moves.sort()
        print(f"  {name:24} mean {100 * st.mean(moves):4.1f} %  90th {100 * moves[int(.9 * len(moves))]:4.1f} %"
              f"  worst {100 * moves[-1]:4.1f} %")

sessions = {}
for s in ("asis", "fresh"):
    d = collections.defaultdict(list)
    for r in records(s):
        if r["design"] == "seq":
            for n, v in r["sims"].items():
                d[n, r["benchmark"]].append(v["per_iter"] if isinstance(v, dict) else v)
    sessions[s] = d
best = lambda s, n, b: min(sessions[s][n, b])
off, moved = [], []
for r in RIVALS:
    for b in sorted({b for _, b in sessions["asis"]}):
        ina, inb = (best(s, r, b) / best(s, "sim", b) for s in ("asis", "fresh"))
        cross = best("asis", r, b) / best("fresh", "sim", b)
        off.append(abs(math.log(cross / math.sqrt(ina * inb))))
        moved.append(abs(math.log(ina / inb)))
print(f"cached rival (session asis) over new us (session fresh), against the two sessions' mean: mean {100 * st.mean(off):.1f} %"
      f"  worst {100 * max(off):.1f} %;  the two sessions' ratios differ by mean {100 * st.mean(moved):.1f} % worst {100 * max(moved):.1f} %")
