"""The duet spike's tables. analyse.py NAME=FILE.jsonl... : each FILE is one condition. Ratios are the rival's time per
iteration over sim's (above 1: the rival is slower); A/A is simb over sim, A/B is f14 over sim."""
import json, statistics as st, sys
from collections import defaultdict

XS = ["simb", "f14", "qemu", "renode", "unicorn"]


def q(v, p):
    v = sorted(v)
    k = (len(v) - 1) * p
    i = int(k)
    return v[i] + (v[min(i + 1, len(v) - 1)] - v[i]) * (k - i)


def gm(v):
    return st.geometric_mean(v)


def spread(v):
    """The interquartile range in % of the median."""
    return (q(v, .75) - q(v, .25)) / st.median(v) * 100


def load(path):
    """{(design, benchmark, x): [ratio per round]}, the ratios of seq paired within a round; plus the start ratios and
    the records."""
    recs = [json.loads(line) for line in open(path)]
    ratios, starts = defaultdict(dict), defaultdict(dict)
    seq = defaultdict(dict)
    for r in recs:
        s, b, rnd = r["sims"], r["benchmark"], r["round"]
        if r["design"] == "seq":
            seq[b, rnd].update(s)
            continue
        if r["design"] == "four" and "simb" in s:
            ratios["fourAA", b, "simb"][rnd] = s["simb"]["per_iter"] / s["sim"]["per_iter"]
            continue
        for x in s:
            if x != "sim":
                ratios[r["design"], b, x][rnd] = s[x]["per_iter"] / s["sim"]["per_iter"]
                starts[r["design"], b, x][rnd] = s[x]["start_s"] / s["sim"]["start_s"]
    for (b, rnd), s in seq.items():
        for x in s:
            if x != "sim" and "sim" in s:
                ratios["seq", b, x][rnd] = s[x]["per_iter"] / s["sim"]["per_iter"]
                starts["seq", b, x][rnd] = s[x]["start_s"] / s["sim"]["start_s"]
    return ratios, starts, recs


def main(args):
    conds = {a.split("=")[0]: load(a.split("=")[1]) for a in args}
    names = list(conds)
    for c, (_, _, recs) in conds.items():
        busy = [r["busy"] for r in recs]
        l = [r["load1"] for r in recs]
        sib = [s["sibling_busy"] for r in recs for s in r["sims"].values()]
        print(f"{c}: {len(recs)} groups, rounds {1 + max(r['round'] for r in recs)}, load1 {min(l):.1f}..{max(l):.1f} "
              f"(median {st.median(l):.1f}), busy CPUs {min(busy):.1f}..{max(busy):.1f}, SMT sibling busy median "
              f"{st.median(sib):.2f}, span {(recs[-1]['t'] - recs[0]['t']) / 60:.0f} min")
        d = defaultdict(list)
        for a, b in zip(recs, recs[1:]):
            if b["design"] == a["design"]:
                d[b["design"]].append(b["t"] - a["t"])
        print("   mean seconds per group:", {k: round(st.mean(v), 2) for k, v in d.items()})
    benches = sorted({k[1] for k in conds[names[0]][0]})
    print("\nratio (IQR %) per benchmark, condition, design")
    for x in XS:
        for b in benches:
            row = []
            for d in ["seq", "pair", "four"] + (["fourAA"] if x == "simb" else []):
                for c in names:
                    v = list(conds[c][0].get((d, b, x), {}).values())
                    if v:
                        row.append(f"{d}/{c} {st.median(v):.3f} ({spread(v):.1f})")
            print(f"{x:8}{b:12}", "  ".join(row))
    print("\nrepeatability per benchmark: median over conditions, spread max/min-1 % between the conditions' medians")
    for x in XS:
        for d in ["seq", "pair", "four", "fourAA"]:
            per_b = {}
            for b in benches:
                meds = [st.median(conds[c][0][d, b, x].values()) for c in names if conds[c][0].get((d, b, x))]
                if len(meds) == len(names):
                    per_b[b] = (max(meds) / min(meds) - 1) * 100
            if per_b:
                g = [gm([st.median(conds[c][0][d, b, x].values()) for b in per_b]) for c in names]
                print(f"{x:8}{d:7} per benchmark: " + ", ".join(f"{b} {v:.1f}" for b, v in per_b.items())
                      + f" | worst {max(per_b.values()):.1f}, mean {st.mean(per_b.values()):.1f} | geomean "
                      + " ".join(f"{c} {v:.3f}" for c, v in zip(names, g))
                      + f" moves {(max(g) / min(g) - 1) * 100:.1f} %")
    print("\nwithin-condition spread (IQR %, all benchmarks' median)")
    for x in XS:
        for d in ["seq", "pair", "four", "fourAA"]:
            row = []
            for c in names:
                v = [spread(list(conds[c][0][d, b, x].values())) for b in benches if conds[c][0].get((d, b, x))]
                if v:
                    row.append(f"{c} {st.mean(v):.1f}")
            if row:
                print(f"{x:8}{d:7}", "  ".join(row))
    print("\npair against four (median ratio four/pair - 1, %)")
    for x in XS[2:]:
        for c in names:
            row = [f"{b} {(st.median(conds[c][0]['four', b, x].values()) / st.median(conds[c][0]['pair', b, x].values()) - 1) * 100:+.1f}"
                   for b in benches if conds[c][0].get(("four", b, x)) and conds[c][0].get(("pair", b, x))]
            if row:
                print(f"{x:8}{c:10}", ", ".join(row))
    print("\noverlap of each run with the first end (median over simulators of 1st-end / window), and CPU share")
    for c, (_, _, recs) in conds.items():
        for d in ["pair", "four"]:
            sel = [r for r in recs if r["design"] == d]
            for x in ["sim", "simb", "f14", *XS[2:]]:
                o = [r["sims"][x]["overlap"] for r in sel if x in r["sims"]]
                p = [r["sims"][x]["cpu_share"] for r in sel if x in r["sims"]]
                if o:
                    print(f"{c:8}{d:5}{x:8} overlap median {st.median(o):.2f} min {min(o):.2f}; CPU share median "
                          f"{st.median(p):.2f} min {min(p):.2f}")
    print("\nstart ratio (rival / sim, median, IQR %)")
    for x in XS:
        for d in ["seq", "pair", "four"]:
            row = []
            for c in names:
                v = [y for b in benches for y in conds[c][1].get((d, b, x), {}).values()]
                if v:
                    row.append(f"{c} {st.median(v):.2f} ({spread(v):.0f})")
            if row:
                print(f"{x:8}{d:5}", "  ".join(row))


main(sys.argv[1:])
