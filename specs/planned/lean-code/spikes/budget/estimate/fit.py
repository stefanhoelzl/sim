#!/usr/bin/env -S uv run --no-project --script
"""fit.py COUNTS: the weights of the estimate's terms by least squares against the measured cycles, the held-out
errors, the ranking of the budget's variants, and the predictions of the unmeasured variants; COUNTS/<variant>.json from
measure.py. The measured cycles: ../cycles.json (the budget spike's runs, the minimum of each benchmark's 5) against
`today`, and ../../lean-code/cycles.txt (feature 1, `all` against `base`; F, FS, and FSI have no commit).

A point is one benchmark of one variant against its reference: the measured change of the bench build's cycles, R, and
per term the change of its count in the gate build's window over that window's cycles, which are the window's host
instructions times the reference's measured cycles per instruction in the bench window. The fit: R = sum(w * z), no
constant, every point the same weight."""
import json, pathlib, re, sys

HERE = pathlib.Path(__file__).resolve().parent
COUNTS = pathlib.Path(sys.argv[1])
MEASURED = ["all", "1b", "2", "3", "4", "4c", "5"]  # each against its reference
REF = {"all": "base"} | {v: "today" for v in MEASURED[1:]} | {v: "today" for v in ("6",)}
PREDICT = ["3", "4", "6"]
# name: terms; the first is today's estimate, its weights fixed. The failed forwardings are 0 in every runner, so no
# fitted model has them. The terms with stores were added after the first fit, for feature 1's aha-mont64 (below).
MODELS = {
    "estimate (0.259 g + 11 f)": None,
    "g": ["generated"],
    "g i1": ["generated", "i1"],
    "g rmw64": ["generated", "rmw64"],
    "g near64": ["generated", "near64"],
    "g i1 rmw64": ["generated", "i1", "rmw64"],
    "g i1 ll rmw64": ["generated", "i1", "ll", "rmw64"],
    "g i1 near64": ["generated", "i1", "near64"],
    "g i1 rmw16": ["generated", "i1", "rmw16"],
    "g i1 rmw256": ["generated", "i1", "rmw256"],
    "g st i1": ["generated", "stores", "i1"],
    "g st i1 rmw64": ["generated", "stores", "i1", "rmw64"],
}
FIXED = {"generated": 0.259, "forwardings": 11}


def bench_cycles():
    """{variant: {benchmark: (cycles, cycles per instruction)}} of the bench build, measured."""
    out = {}
    for b, runs in json.loads((HERE.parent / "cycles.json").read_text()).items():
        for v, rs in runs.items():
            best = min(rs, key=lambda r: r["cycles"])
            out.setdefault(v, {})[b] = best["cycles"], best["cycles"] / best["instr"]
    for line in (HERE.parents[1] / "lean-code/cycles.txt").read_text().splitlines():
        if m := re.match(r"(\S+)\s+(\d+)M ipc ([\d.]+) \|.*\| all cyc\s+([-+\d.]+)%", line):
            b, mc, ipc, pct = m[1], int(m[2]) * 1e6, float(m[3]), float(m[4])
            out.setdefault("base", {})[b] = mc, 1 / ipc
            out.setdefault("all", {})[b] = mc * (1 + pct / 100), None
    return out


def points(counts, cycles, variant, terms):
    """[(benchmark, measured R or None, [z per term], reference's bench cycles, gate window's cycles)]."""
    ref = REF[variant]
    found = []
    for b, n in counts[variant].items():
        r0 = counts[ref][b]
        c_ref, cpi = cycles[ref][b]
        gate = (r0["generated"] + r0["rust"]) * cpi
        measured = cycles[variant][b][0] / c_ref - 1 if variant in cycles else None
        found.append((b, measured, [(n[t] - r0[t]) / gate for t in terms], c_ref, gate))
    return found


def solve(rows, ys):
    """Least squares weights of ROWS against YS (normal equations, Gauss-Jordan)."""
    k = len(rows[0])
    a = [[sum(r[i] * r[j] for r in rows) for j in range(k)] + [sum(r[i] * y for r, y in zip(rows, ys))]
         for i in range(k)]
    for i in range(k):
        p = max(range(i, k), key=lambda j: abs(a[j][i]))
        a[i], a[p] = a[p], a[i]
        for j in range(k):
            if j != i:
                f = a[j][i] / a[i][i]
                a[j] = [x - f * y for x, y in zip(a[j], a[i])]
    return [a[i][k] / a[i][i] for i in range(k)]


def predict(w, pts):
    return {b: sum(wi * zi for wi, zi in zip(w, z)) for b, _, z, _, _ in pts}


def total(pts, per):
    """The change of the sum of the bench build's cycles over all 20 with the per-benchmark changes PER."""
    return sum(c * per[b] for b, _, _, c, _ in pts) / sum(c for *_, c, _ in pts)


def rank(values):
    order = sorted(values, key=values.get)
    return " < ".join(order)


def kendall(a, b):
    keys = list(a)
    pairs = [(x, y) for i, x in enumerate(keys) for y in keys[i + 1:]]
    agree = sum((a[x] - a[y]) * (b[x] - b[y]) > 0 for x, y in pairs)
    return agree, len(pairs)


def main():
    counts = {p.stem: json.loads(p.read_text()) for p in COUNTS.glob("*.json")}
    cycles = bench_cycles()
    out = []
    say = out.append
    measured_total = {v: total(pts, {b: m for b, m, *_ in pts}) for v in MEASURED
                      for pts in [points(counts, cycles, v, [])]}
    say("measured, all 20 (bench cycles, % against the reference): "
        + ", ".join(f"{v} {100 * t:+.2f}" for v, t in measured_total.items()))
    budget = {v: measured_total[v] for v in MEASURED[1:]} | {"today": 0.0}
    say(f"measured rank of the budget's variants: {rank(budget)}")
    for name, terms in MODELS.items():
        say("")
        say(f"== {name}")
        t = terms or list(FIXED)
        data = {v: points(counts, cycles, v, t) for v in MEASURED + PREDICT}
        rows = [(v, p) for v in MEASURED for p in data[v]]
        if terms:
            w = solve([p[2] for _, p in rows], [p[1] for _, p in rows])
            say("weights (cycles per count): " + ", ".join(f"{x} {y:.4g}" for x, y in zip(t, w)))
        else:
            w = [FIXED[x] for x in t]
        fitted = {v: predict(w, data[v]) for v in MEASURED}
        res = [100 * (fitted[v][b] - m) for v in MEASURED for b, m, *_ in data[v]]
        say(f"in-sample: per-benchmark error RMS {(sum(x * x for x in res) / len(res)) ** 0.5:.2f} points, "
            f"mean |error| {sum(map(abs, res)) / len(res):.2f}")
        # held out: one variant at a time, then one benchmark at a time
        lovo, lobo = {}, {}
        for v in MEASURED:
            if terms:
                keep = [p for u, p in rows if u != v]
                wv = solve([p[2] for p in keep], [p[1] for p in keep])
            else:
                wv = w
            lovo[v] = predict(wv, data[v])
        for b in counts["today"]:
            if terms:
                keep = [p for _, p in rows if p[0] != b]
                wb = solve([p[2] for p in keep], [p[1] for p in keep])
            else:
                wb = w
            for v in MEASURED:
                lobo.setdefault(v, {})[b] = predict(wb, [p for p in data[v] if p[0] == b])[b]
        for label, held in (("held-out variant", lovo), ("held-out benchmark", lobo)):
            err = [100 * (held[v][b] - m) for v in MEASURED for b, m, *_ in data[v]]
            sign = sum((held[v][b] > 0) == (m > 0) for v in MEASURED for b, m, *_ in data[v] if abs(m) > 0.01)
            n = sum(abs(m) > 0.01 for v in MEASURED for _, m, *_ in data[v])
            say(f"{label}: per-benchmark error RMS {(sum(x * x for x in err) / len(err)) ** 0.5:.2f} points, "
                f"mean |error| {sum(map(abs, err)) / len(err):.2f}; sign right on {sign} of {n} beyond 1 %")
        say("all 20, % (measured | in-sample | held-out variant):")
        for v in MEASURED:
            say(f"  {v:>4}: {100 * measured_total[v]:+6.2f} | {100 * total(data[v], fitted[v]):+6.2f} | "
                f"{100 * total(data[v], lovo[v]):+6.2f}")
        est = {v: total(data[v], lovo[v]) for v in MEASURED[1:]} | {"today": 0.0}
        agree, pairs = kendall(budget, est)
        say(f"held-out rank: {rank(est)}; pairs in the measured order {agree} of {pairs}; 3 against 4: measured "
            f"{100 * (budget['3'] - budget['4']):+.2f}, held out {100 * (est['3'] - est['4']):+.2f}")
        say("per benchmark, held-out variant, error in points (predicted - measured):")
        for v in MEASURED:
            say(f"  {v:>4}: " + " ".join(f"{b[:6]} {100 * (lovo[v][b] - m):+.1f}" for b, m, *_ in data[v]))
        pred = {v: total(data[v], predict(w, data[v])) for v in PREDICT}
        say("predicted, all 20 against today: " + ", ".join(f"{v} {100 * x:+.2f} %" for v, x in pred.items())
            + f"; 6 - 4 {100 * (pred['6'] - pred['4']):+.2f}, 6 - 3 {100 * (pred['6'] - pred['3']):+.2f}, "
              f"4 - 3 {100 * (pred['4'] - pred['3']):+.2f} points")
        say("  per term, all 20, % (6, 4, 3): " + "; ".join(
            f"{x} " + " ".join(f"{100 * total(data[v], {p[0]: wi * p[2][i] for p in data[v]}):+.2f}"
                               for v in ("6", "4", "3")) for i, (x, wi) in enumerate(zip(t, w))))
    print("\n".join(out))


main()
