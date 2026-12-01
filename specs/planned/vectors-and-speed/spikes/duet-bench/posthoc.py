"""Post hoc cuts, chosen after the conditions' tables were seen. posthoc.py ASIS LOAD FRESH (jsonl)."""
import json, statistics as st, sys
from collections import defaultdict

names = ["asis", "load", "fresh"]
R = {n: [json.loads(l) for l in open(p)] for n, p in zip(names, sys.argv[1:])}
XS = ["simb", "f14", "qemu", "renode", "unicorn"]
BS = ["aha-mont64", "coremark", "nsichneu", "st"]
DS = ["seq", "pair", "four"]


def pairs(recs, rounds=None, keep=lambda s: True):
    """{(design, benchmark, x): [(round, rival's record, sim's record)]}; seq pairs a round's runs."""
    out, seq = defaultdict(list), defaultdict(dict)
    for r in recs:
        if rounds is not None and r["round"] not in rounds:
            continue
        if r["design"] == "seq":
            seq[r["benchmark"], r["round"]].update(r["sims"])
        else:
            d = "fourAA" if r["design"] == "four" and "simb" in r["sims"] else r["design"]
            for x in r["sims"]:
                if x != "sim" and (d != "fourAA" or x == "simb"):
                    out["four" if d == "fourAA" else d, r["benchmark"], x].append((r["round"], r["sims"][x], r["sims"]["sim"]))
    for (b, rnd), s in seq.items():
        for x in s:
            if x != "sim":
                out["seq", b, x].append((rnd, s[x], s["sim"]))
    return {k: [t for t in v if keep(t[1]) and keep(t[2])] for k, v in out.items()}


def ratio(t):
    return t[1]["per_iter"] / t[2]["per_iter"]


def med(p, k):
    return st.median(map(ratio, p[k])) if p.get(k) else None


def table(title, P, min_n=1):
    print(f"\n{title}")
    for x in XS:
        for d in DS:
            row = []
            for a, b in (("asis", "fresh"), ("asis", "load"), ("fresh", "load")):
                dev = [(max(u, v) / min(u, v) - 1) * 100 for m in BS
                       if min(len(P[a].get((d, m, x), [])), len(P[b].get((d, m, x), []))) >= min_n
                       for u, v in [(med(P[a], (d, m, x)), med(P[b], (d, m, x)))]]
                row.append(f"{a}/{b} mean {st.mean(dev):5.1f} worst {max(dev):5.1f} (n={len(dev)})" if dev else f"{a}/{b} none")
            if any("mean" in r for r in row):
                print(f"{x:8}{d:5}", " | ".join(row))


full = {n: pairs(R[n]) for n in names}
table("1. difference between two conditions' medians, % per benchmark, all 16 rounds", full)
table("2. the same, today's number of rounds: rounds 0 to 2 alone", {n: pairs(R[n], range(3)) for n in names})
quiet = {n: pairs(R[n], None, lambda s: s["sibling_busy"] < .15) for n in names}
print("\nruns kept with both siblings under 15 % busy:", {n: f"{sum(map(len, quiet[n].values()))}/{sum(map(len, full[n].values()))}" for n in names})
table("3. sibling under 15 % busy only (at least 5 runs)", quiet, 5)

print("\n4. time per iteration against the sibling's share, all conditions: median over busy > .8 / under .1 (n)")
for x in ["sim", *XS]:
    row = []
    for b in BS:
        v = defaultdict(list)
        for n in names:
            for r in R[n]:
                if r["benchmark"] == b and r["design"] in ("seq", "pair") and x in r["sims"]:
                    s = r["sims"][x]
                    v["hi" if s["sibling_busy"] > .8 else "lo" if s["sibling_busy"] < .1 else "mid"].append(s["per_iter"])
        if not v["hi"] or not v["lo"]:
            continue  # a guarded run has no idle sibling
        row.append(f"{b} {st.median(v['hi']) / st.median(v['lo']):.2f} ({len(v['hi'])}/{len(v['lo'])})")
    print(f"{x:8}", ", ".join(row))

print("\n5. A/A pairs: simb/sim median by simb's CPU, asis and fresh")
for b in BS:
    v = defaultdict(list)
    for n in ("asis", "fresh"):
        for t in full[n]["pair", b, "simb"]:
            v[t[1]["cpus"][0]].append(ratio(t))
    print(b, {c: f"{st.median(w):.3f} ({min(w):.2f}..{max(w):.2f})" for c, w in sorted(v.items())})

print("\n6. ratio's absolute deviation from the cell's median (%), by overlap of the run that ends last")
for d in ("pair", "four"):
    bins = defaultdict(list)
    for n in names:
        for (dd, b, x), v in full[n].items():
            if dd == d and v:
                m = st.median(map(ratio, v))
                for t in v:
                    o = min(t[1]["overlap"], t[2]["overlap"])
                    bins["<.6" if o < .6 else "<.8" if o < .8 else "<.95" if o < .95 else ">=.95"].append(abs(ratio(t) / m - 1) * 100)
    print(d, {k: f"{st.median(v):.1f} (n={len(v)})" for k, v in sorted(bins.items())})
