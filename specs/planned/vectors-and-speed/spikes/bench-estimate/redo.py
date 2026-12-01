#!/usr/bin/env -S uv run --no-project --script
"""The estimate i+f (0.259 an instruction, 11 a failed forwarding, both fixed before) with the count of paths.py beside the
trace's and static.py's: redo.py OUT. Generated code, the gate window. Evidence."""
import json, pathlib, statistics as st, sys

import report

W, FWD = 0.259, 11


def main(out):
    out = pathlib.Path(out)

    def read(kind, name):
        p = out / kind / f"{name}.json"
        return json.loads(p.read_text()) if p.exists() else None

    stat = json.loads((out / "static/static.json").read_text())

    def count(kind, name):
        if kind == "paths":
            return {b: r["fails"][max(r["fails"], key=int)] for b, r in read("paths", name).items()}
        if kind == "static":
            return stat[name]
        t = read("lk", name)
        return t and {b: report.forwards(r["lk"], "gen") for b, r in t.items()}

    def changes(base, var, kind):
        a, b = count(kind, base), count(kind, var)
        if not (a and b):
            return None
        e = {n: {x: W * read("paths", n)[x]["ir"] + FWD * f[x] for x in f} for n, f in ((base, a), (var, b))}
        return {x: report.pct(e[var][x], e[base][x]) for x in a}, report.pct(sum(e[var].values()), sum(e[base].values()))

    pools = {k: [] for k in ("trace", "paths")}
    everything = {k: [] for k in ("paths", "static")}
    report.table(["variant", "measured", "i+f, trace", "i+f, paths.py", "i+f, static.py", "largest difference of a benchmark, trace against paths.py, points"])
    for _, path, (base, mbase, maa), variants in report.SETS:
        runs = json.loads((report.SPIKES / path).read_text())["runs"]
        names = list(dict.fromkeys(r["benchmark"] for r in runs))
        cyc = {v: {b: st.median(r["emu_cycles"] for r in runs if r["benchmark"] == b and r["variant"] == v) for b in names}
               for v in dict.fromkeys(r["variant"] for r in runs)}
        floor = max(abs(report.pct(cyc[maa][b], cyc[mbase][b])) for b in names)
        for title, var, mv in variants:
            meas = {b: report.pct(cyc[mv][b], cyc[mbase][b]) for b in names}
            t, p, s = (changes(base, var, k) for k in ("trace", "paths", "static"))
            report.row([title, f"{report.pct(sum(cyc[mv].values()), sum(cyc[mbase].values())):+.2f}",
                        f"{t[1]:+.2f}" if t else "no trace", f"{p[1]:+.2f}", f"{s[1]:+.2f}",
                        f"{max(abs(t[0][b] - p[0][b]) for b in names):.3f}" if t else "-"])
            for kind, c in (("trace", t), ("paths", p)):
                if t:
                    pools[kind] += [(meas[b], c[0][b], floor) for b in names]
            for kind, c in (("paths", p), ("static", s)):
                everything[kind] += [(meas[b], c[0][b], floor) for b in names]

    def score(rows):
        beyond = [(m, p) for m, p, f in rows if abs(m) > f]
        return (f"rank correlation {report.corr(report.ranks([m for m, _, _ in rows]), report.ranks([p for _, p, _ in rows])):+.3f}, "
                f"sign {sum(m * p > 0 for m, p in beyond)} of {len(beyond)}, mean error {st.mean(abs(m - p) for m, p, _ in rows):.2f} points")

    print("\nthe four traced variants: trace: " + score(pools["trace"]) + "; paths.py: " + score(pools["paths"]))
    print("all eight variants: paths.py: " + score(everything["paths"]) + "; static.py: " + score(everything["static"]))
    c, total = changes("f14-base", "f14-feat", "paths")
    a, b = count("paths", "f14-base"), count("paths", "f14-feat")
    print(f"\nfeature 14 (d777c47ce, 29ae2a164): all 20 {total:+.2f} %; failed forwardings {sum(a.values()):,} -> {sum(b.values()):,}\n")
    ir = {n: sum(r["ir"] for r in read("paths", n).values()) for n in ("f14-base", "f14-feat")}
    print(f"generated instructions {ir['f14-base']:,} -> {ir['f14-feat']:,} ({report.pct(ir['f14-feat'], ir['f14-base']):+.2f} %); "
          + ", ".join(f"{x} {c[x]:+.1f}" for x in sorted(c, key=c.get)))


if __name__ == "__main__":
    main(sys.argv[1])
