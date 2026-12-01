#!/usr/bin/env -S uv run --no-project --script
"""The estimate against the measured cycles: report.py OUT, with OUT of estimate.py collect and static.py. Evidence."""
import json, pathlib, statistics as st, sys

HERE = pathlib.Path(__file__).resolve().parent
SPIKES = HERE.parent
SETS = [  # name, cycles file, (base runner, measured base, A/A), [(title, runner, measured variant)]
    ("feature 6", "byte-reads/cycles.json", ("br-today", "today", "today-b"),
     [("byte reads", "br-bytes", "2 byte reads"), ("layout", "br-layot", "3 layout")]),
    ("feature 9", "byte-reads/feature-9-cycles.json", ("f9-base_", "base", "base-b"), [("feature 9", "f9-feat_", "feature")]),
    ("feature 10", "longer-blocks/cycles.json", ("lb-today", "today", "today-b"),
     [("10 V2", "lb-v2___", "V2"), ("10 V3", "lb-v3___", "V3")]),
    ("feature 8", "register-options/cycles.json", ("ro-v1___", "today", "today-b"),
     [("8 v2", "ro-v2___", "v2"), ("8 v3", "ro-v3___", "v3"), ("8 v23", "ro-v23__", "v23")]),
]
STORES = [2, 4, 8, 16, 32, 48, 64, 128, 256, 10**9]
INSTRS = [8, 16, 32, 64, 128, 224, 320, 512, 1024, 10**9]
L1, LL, MIS, FWD, K = 10, 100, 10, 11, 64
ANY = 10**9


def forwards(lk, where, k=K, n=ANY, kind="0"):
    """Failed forwardings of a store at most K stores and N instructions old."""
    total = 0
    for key, v in lk[where].items():
        x, s, i = key.split(",")
        if x == kind and STORES[int(s)] <= k and INSTRS[int(i)] <= n:
            total += v
    return total


def terms(r, where, k=K, n=ANY):
    e = r["cg"][where]
    return (e["Ir"], L1 * (e["I1mr"] + e["D1mr"] + e["D1mw"]) + LL * (e["ILmr"] + e["DLmr"] + e["DLmw"]),
            MIS * (e["Bcm"] + e["Bim"]), forwards(r["lk"], where, k, n))


def estimate(t, use="icbf", w=1.0, fwd=FWD):
    return w * t[0] + ("c" in use) * t[1] + ("b" in use) * t[2] + ("f" in use) * fwd * t[3]


def fit(rows):
    """Weights >= 0 of the columns of ROWS [(columns, target)], least squares of the relative error, by coordinate
    descent."""
    rows = [([x / y for x in xs], 1.0) for xs, y in rows]
    ws = [0.0] * len(rows[0][0])
    for _ in range(20000):
        for k in range(len(ws)):
            a = sum(xs[k] * (y - sum(w * x for j, (w, x) in enumerate(zip(ws, xs)) if j != k)) for xs, y in rows)
            b = sum(xs[k] ** 2 for xs, _ in rows)
            ws[k] = max(0.0, a / b) if b else 0.0
    return ws


def pct(a, b):
    return 100 * (a / b - 1)


def ranks(v):
    pos = {}
    for k, x in enumerate(sorted(v)):
        pos.setdefault(x, []).append(k)
    return [st.mean(pos[x]) for x in v]


def corr(a, b):
    ma, mb = st.mean(a), st.mean(b)
    den = (sum((x - ma) ** 2 for x in a) * sum((y - mb) ** 2 for y in b)) ** .5
    return sum((x - ma) * (y - mb) for x, y in zip(a, b)) / den if den else float("nan")


USES = [("instructions", "i"), ("+ caches", "ic"), ("+ branches", "icb"), ("+ forwardings", "icbf"),
        ("instr. + forwardings", "if")]


def table(head):
    print("| " + " | ".join(head) + " |\n" + "|---" * len(head) + "|")


def row(cells):
    print("| " + " | ".join(str(c) for c in cells) + " |")


def main(out):
    out, data = pathlib.Path(out), {}

    stat = json.loads((out / "static/static.json").read_text())

    def traced(name):
        return (out / f"lk/{name}.json").exists()

    def runner(name, static=False):
        """The runner's counts; its failed forwardings from the trace, or the static count where STATIC or untraced."""
        static = static or not traced(name)
        if (name, static) not in data:
            cg = json.loads((out / f"cg/{name}.json").read_text())
            if static:  # the static count, in the youngest bucket
                lk = {b: {"lk": {w: {"0,0,0": n} for w in ("total", "gen")}} for b, n in stat[name].items()}
            else:
                lk = json.loads((out / f"lk/{name}.json").read_text())
            data[name, static] = {b: {**cg[b], **lk[b]} for b in cg}
        return data[name, static]

    cases, levels = [], []
    for name, path, (rbase, mbase, maa), variants in SETS:
        runs = json.loads((SPIKES / path).read_text())["runs"]
        benches = list(dict.fromkeys(r["benchmark"] for r in runs))

        def med(b, v, key="emu_cycles"):
            return st.median(r[key] for r in runs if r["benchmark"] == b and r["variant"] == v)

        cyc = {v: {b: med(b, v) for b in benches} for v in dict.fromkeys(r["variant"] for r in runs)}
        aa = {b: abs(pct(cyc[maa][b], cyc[mbase][b])) for b in benches}
        levels.append((name, rbase, benches, cyc[mbase], {b: med(b, mbase, "emu_instructions") for b in benches}))
        for title, rv, mv in variants:
            cases.append({"title": title, "base": rbase, "var": rv, "benches": benches,
                          "static": not (traced(rbase) and traced(rv)), "floor": max(aa.values()),
                          "aa": aa, "meas": {b: pct(cyc[mv][b], cyc[mbase][b]) for b in benches},
                          "all": pct(sum(cyc[mv].values()), sum(cyc[mbase].values())),
                          "all_aa": pct(sum(cyc[maa].values()), sum(cyc[mbase].values()))})

    def change(c, value):
        e = {v: {b: value(v, b) for b in c["benches"]} for v in (c["base"], c["var"])}
        return ({b: pct(e[c["var"]][b], e[c["base"]][b]) for b in c["benches"]},
                pct(sum(e[c["var"]].values()), sum(e[c["base"]].values())))

    def predict(c, where, use, w=1.0, fwd=FWD, k=K, n=ANY):
        return change(c, lambda v, b: estimate(terms(runner(v, c["static"])[b], where, k, n), use, w, fwd))

    def score(c, pred):
        m, p = [c["meas"][b] for b in c["benches"]], [pred[b] for b in c["benches"]]
        beyond = [(x, y) for x, y in zip(m, p) if abs(x) > c["floor"]]
        return (corr(ranks(m), ranks(p)), sum(x * y > 0 for x, y in beyond), len(beyond),
                st.mean(abs(x - y) for x, y in zip(m, p)))

    def pooled(preds):
        m = [c["meas"][b] for c in cases for b in c["benches"]]
        p = [pred[b] for c, pred in zip(cases, preds) for b in c["benches"]]
        scores = [score(c, pred) for c, pred in zip(cases, preds)]
        return (corr(ranks(m), ranks(p)), sum(s[1] for s in scores), sum(s[2] for s in scores),
                st.mean(abs(x - y) for x, y in zip(m, p)))

    def cell(s):
        return f"{s[0]:+.2f} / {s[1]} of {s[2]} / {s[3]:.2f}"

    # An instruction's weight: the mean of what instructions must cost for the measured cycles per instruction of
    # feature 8's base, the other terms at their weights, in the generated code.
    fits = {}
    print("Failed forwardings by the trace (K = 64 stores) where both runners of a variant have one, else static.py's count:",
          ", ".join(c["title"] for c in cases if not c["static"]), "by the trace.\n")
    for name, rb, benches, cyc, ins in levels:
        for use in ("cbf", "f"):
            fits[name, use] = st.mean(cyc[b] / ins[b] - estimate(t, use, 0) / t[0]
                                      for b in benches for t in [terms(runner(rb)[b], "gen")])
    def columns(r):
        e = r["cg"]["gen"]
        return [e["Ir"], e["I1mr"] + e["D1mr"] + e["D1mw"], e["Bcm"] + e["Bim"], forwards(r["lk"], "gen")]

    free = {}
    for name, rb, benches, cyc, ins in levels:
        free[name] = fit([([x / c[0] for x in c], cyc[b] / ins[b]) for b in benches for c in [columns(runner(rb)[b])]])
        print(f"Free weights >= 0 fitted on {name}'s base (instruction, L1 miss, misprediction, failed forwarding): "
              + ", ".join(f"{x:.3f}" for x in free[name]))
    print()
    fw = free["feature 8"]

    def freely(c):
        return change(c, lambda v, b: sum(x * y for x, y in zip(fw, columns(runner(v, c["static"])[b]))))

    w, wf = fits["feature 8", "cbf"], fits["feature 8", "f"]
    print("The fitted weight of an instruction, per base (with all terms; with the forwardings only): "
          + "; ".join(f"{n} {fits[n, 'cbf']:.3f}, {fits[n, 'f']:.3f}" for n, *_ in SETS)
          + f". Used below: feature 8's, {w:.3f} and {wf:.3f} (with the forwardings only).\n")

    print("## All 20: the change of the sum, %\n")
    table(["variant", "measured (A/A)", "window", "generated code", "gen., w fitted", "gen., i+f, w fitted", "instructions, gen.", "gen., four free weights"])
    for c in cases:
        row([c["title"], f"{c['all']:+.2f} ({c['all_aa']:+.2f})"] + [f"{predict(c, *a)[1]:+.2f}" for a in (
            ("total", "icbf"), ("gen", "icbf"), ("gen", "icbf", w), ("gen", "if", wf), ("gen", "i"))] + [f"{freely(c)[1]:+.2f}"])
    for c in cases:
        print(f"\n## {c['title']}, per benchmark, change in % (largest A/A {c['floor']:.2f} %; forwardings by {'the static count' if c['static'] else 'the trace'})\n")
        cols = [predict(c, *a)[0] for a in (("total", "icbf"), ("gen", "icbf"), ("gen", "i"), ("gen", "icbf", w),
                                             ("gen", "if", wf))] + [freely(c)[0]]
        table(["benchmark", "measured", "A/A", "window", "generated code", "gen., instructions", "gen., w fitted",
               "gen., i+f, w fitted", "gen., four free", "failed forwardings", "mispredicted", "L1 misses"])
        for b in c["benches"]:
            x, y = (runner(v, c["static"])[b] for v in (c["base"], c["var"]))
            g, h = x["cg"]["gen"], y["cg"]["gen"]
            row([b, f"{c['meas'][b]:+.2f}", f"{c['aa'][b]:.2f}"] + [f"{p[b]:+.2f}" for p in cols]
                + [f"{forwards(x['lk'], 'gen'):,} -> {forwards(y['lk'], 'gen'):,}",
                   f"{g['Bcm'] + g['Bim']:,} -> {h['Bcm'] + h['Bim']:,}",
                   f"{g['I1mr'] + g['D1mr'] + g['D1mw']:,} -> {h['I1mr'] + h['D1mr'] + h['D1mw']:,}"])
    print("\n## Each term's worth: rank correlation / sign agreement beyond the floor / mean error in points")
    null = [c["meas"][b] for c in cases for b in c["benches"]]
    print(f"\nThe mean error of predicting no change: all eight {st.mean(map(abs, null)):.2f}, without byte reads "
          f"{st.mean(map(abs, null[20:])):.2f}.")
    for where, ww in (("total", 1.0), ("gen", 1.0), ("total", w), ("gen", w)):
        print(f"\n{'window' if where == 'total' else 'generated code'}, instruction weight {ww:.3f}"
              f"{'' if ww == 1 else f' ({wf:.3f} for instr. + forwardings)'}\n")
        table(["variant"] + [t for t, _ in USES])
        preds = {use: [predict(c, where, use, wf if ww != 1 and use == "if" else ww)[0] for c in cases] for _, use in USES}
        for k, c in enumerate(cases):
            row([c["title"]] + [cell(score(c, preds[use][k])) for _, use in USES])
        row(["all eight"] + [cell(pooled(preds[use])) for _, use in USES])
        row(["without byte reads"] + [f"{corr(ranks(m), ranks(p)):+.2f} / / {st.mean(abs(x - y) for x, y in zip(m, p)):.2f}"
            for _, use in USES for m in [[c["meas"][b] for c in cases[1:] for b in c["benches"]]]
            for p in [[q[b] for c, q in zip(cases[1:], preds[use][1:]) for b in c["benches"]]]])
    print("\nGenerated code, the four free weights of feature 8's base\n")
    table(["variant", "rank correlation / sign / mean error"])
    for c in cases:
        row([c["title"], cell(score(c, freely(c)[0]))])
    row(["all eight", cell(pooled([freely(c)[0] for c in cases]))])
    print("\n## Levels: correlation and rank correlation, over 20 benchmarks, of the measured cycles per instruction "
          "with the estimate per instruction (generated code, w fitted)\n")
    table(["base"] + [t for t, _ in USES])
    for name, rb, benches, cyc, ins in levels:
        m, cells = [cyc[b] / ins[b] for b in benches], []
        for _, use in USES:
            p = [estimate(t, use, wf if use == "if" else w) / t[0] for b in benches for t in [terms(runner(rb)[b], "gen")]]
            cells.append(f"{corr(m, p):+.2f}, {corr(ranks(m), ranks(p)):+.2f}")
        row([name] + cells)
    name, rb, benches, cyc, ins = levels[0]
    print(f"\n{name}'s base, generated code: measured cycles per instruction; per 1000 instructions the L1 misses, last-level "
          "misses, mispredictions, and failed forwardings; the estimate per instruction\n")
    table(["benchmark", "measured", "L1", "LL", "mispredicted", "forwardings", "estimate, w fitted", "i+f"])
    for b in benches:
        e, t = runner(rb)[b]["cg"]["gen"], terms(runner(rb)[b], "gen")
        row([b, f"{cyc[b] / ins[b]:.3f}"] + [f"{1000 * sum(e[x] for x in xs) / e['Ir']:.3f}" for xs in (
            ("I1mr", "D1mr", "D1mw"), ("ILmr", "DLmr", "DLmw"), ("Bcm", "Bim"))] + [
                f"{1000 * t[3] / t[0]:.2f}", f"{estimate(t, 'icbf', w) / t[0]:.3f}", f"{estimate(t, 'if', wf) / t[0]:.3f}"])
    counters = json.loads((out / "counters.json").read_text())
    print("\n## The machine's own counts (counters.py, bench build, whole run) against the simulated ones (generated code, gate window), per 1000 instructions: machine / simulated\n")
    table(["benchmark"] + [f"{v}: {t}" for v in ("br-today", "lb-v3___") for t in ("forwardings", "L1I misses", "mispredicted")] + ["br-bytes: forwardings"])
    for b in benches:
        cells = []
        for v, what in [(v, t) for v in ("br-today", "lb-v3___") for t in ("f", "i", "m")] + [("br-bytes", "f")]:
            n, e, t = counters[v][b], runner(v)[b]["cg"]["gen"], terms(runner(v)[b], "gen")
            real = n[{"f": "forwardings", "i": "icache", "m": "mispredicted"}[what]] / n["instructions"]
            sim = {"f": t[3], "i": e["I1mr"], "m": e["Bcm"] + e["Bim"]}[what] / e["Ir"]
            cells.append(f"{1000 * real:.2f} / {1000 * sim:.2f}")
        row([b] + cells)
    for v in ("br-today", "br-bytes", "f9-base_", "lb-today", "lb-v3___", "ro-v1___", "ro-v3___"):
        xs = [(counters[v][b]["forwardings"] / counters[v][b]["instructions"], terms(runner(v)[b], "gen")[3] / runner(v)[b]["cg"]["gen"]["Ir"]) for b in benches]
        ys = [(counters[v][b]["icache"] / counters[v][b]["instructions"], runner(v)[b]["cg"]["gen"]["I1mr"] / runner(v)[b]["cg"]["gen"]["Ir"]) for b in benches]
        zs = [(counters[v][b]["mispredicted"] / counters[v][b]["instructions"], (runner(v)[b]["cg"]["gen"]["Bcm"] + runner(v)[b]["cg"]["gen"]["Bim"]) / runner(v)[b]["cg"]["gen"]["Ir"]) for b in benches]
        print(f"\n{v}: correlation of machine and simulated rates over the 20: forwardings "
              f"{corr(*map(list, zip(*xs))):+.2f}, L1I {corr(*map(list, zip(*ys))):+.2f}, mispredicted {corr(*map(list, zip(*zs))):+.2f}")
    print("\n## Sensitivity, generated code: K in stores and in instructions, and the penalty\n")
    table(["stores", "instructions", "penalty", "failed forwardings of br-today, all 20", "byte reads, all 20: w 1 / w fitted",
           "pooled, w fitted"])
    br = cases[0]
    for k, n, fwd in ([(x, ANY, 11) for x in (ANY, 256, 64, 32, 16, 8, 4, 2)] + [(64, x, 11) for x in (320, 128, 64, 32, 16, 8)]
                      + [(64, ANY, x) for x in (5, 8, 14, 20)]):
        base = sum(forwards(runner("br-today")[b]["lk"], "gen", k, n) for b in br["benches"])
        row(["any" if k == ANY else k, "any" if n == ANY else n, fwd, f"{base:,}",
             f"{predict(br, 'gen', 'icbf', 1, fwd, k, n)[1]:+.2f} / {predict(br, 'gen', 'icbf', w, fwd, k, n)[1]:+.2f}",
             cell(pooled([predict(c, 'gen', 'icbf', w, fwd, k, n)[0] for c in cases]))])
    print("\n## The trace\n")
    table(["benchmark (br-today)", "lines, whole run", "window instructions: callgrind", "lackey", "callgrind s", "lackey s",
           "window failed forwardings: generated code", "all", "unaligned in a larger store"])
    tot = [0, 0.0, 0.0]
    for b in benches:
        r = runner("br-today")[b]
        tot = [tot[0] + r["lk"]["lines"], tot[1] + r["cg"]["wall"], tot[2] + r["lk"]["wall"]]
        row([b, f"{r['lk']['lines']:,}", f"{r['cg']['total']['Ir']:,}", f"{r['lk']['instrs']:,}", f"{r['cg']['wall']:.1f}",
             f"{r['lk']['wall']:.0f}", f"{forwards(r['lk'], 'gen'):,}", f"{forwards(r['lk'], 'total'):,}",
             f"{forwards(r['lk'], 'gen', kind='1'):,}"])
    row(["all 20", f"{tot[0]:,}", "", "", f"{tot[1]:.0f}", f"{tot[2]:.0f}", "", "", ""])
    if stat:
        print("\n## The static count (static.py) against the trace's, generated code, all 20\n")
        table(["runner", "trace", "static", "largest difference"])
        for v in filter(traced, stat):
            tr = {b: forwards(runner(v)[b]["lk"], "gen") for b in stat[v]}
            worst = max(tr, key=lambda b: abs(stat[v][b] - tr[b]))
            row([v, f"{sum(tr.values()):,}", f"{sum(stat[v].values()):,}", f"{worst}: {stat[v][worst]:,} for {tr[worst]:,}"])
        print("\nInstructions + forwardings, w fitted, all 20 and pooled\n")
        table(["variant", "measured", "trace", "static", "static: " + "rank correlation / sign / mean error"])
        preds = []
        for c in cases:
            p, total = change(c, lambda v, b: wf * runner(v)[b]["cg"]["gen"]["Ir"] + FWD * stat[v][b])
            preds.append(p)
            row([c["title"], f"{c['all']:+.2f}", f"{predict(c, 'gen', 'if', wf)[1]:+.2f}", f"{total:+.2f}", cell(score(c, p))])
        row(["all eight", "", "", "", cell(pooled(preds))])


if __name__ == "__main__":
    main(sys.argv[1])
