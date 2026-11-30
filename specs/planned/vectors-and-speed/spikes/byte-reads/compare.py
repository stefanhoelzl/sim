#!/usr/bin/env -S uv run --no-project --script
"""The byte-reads spike's instruction tables from overhead.py's summaries: compare.py OUT (OUT/<variant>/summary.json
for today, byte, layout). Evidence, not a tool of x."""
import json, pathlib, sys

VARIANTS = [("today", "today"), ("2 byte reads", "byte"), ("3 layout", "layout")]


def main(out):
    out = pathlib.Path(out)
    s = {v: json.loads((out / d / "summary.json").read_text()) for v, d in VARIANTS}
    benches = sorted(s["today"]["window"])
    print("### The window's host instructions per benchmark, against today\n")
    print("| benchmark | today | " + " | ".join(v for v, _ in VARIANTS[1:]) + " |\n|---|---|---|---|")
    tot = {v: 0 for v, _ in VARIANTS}
    for b in benches:
        t = s["today"]["window"][b]["total"]
        for v, _ in VARIANTS:
            tot[v] += s[v]["window"][b]["total"]
        print(f"| {b} | {t:,} | " + " | ".join(f"{100 * (s[v]['window'][b]['total'] / t - 1):+.2f} %"
                                                for v, _ in VARIANTS[1:]) + " |")
    print(f"| all 20 | {tot['today']:,} | " + " | ".join(f"{100 * (tot[v] / tot['today'] - 1):+.2f} %"
                                                          for v, _ in VARIANTS[1:]) + " |\n")
    print("### The window's generated code by class, all 20\n")
    print("| class | " + " | ".join(v for v, _ in VARIANTS) + " |\n|---|" + "---|" * len(VARIANTS))
    cats = sorted({c for v, _ in VARIANTS for b in benches for c in s[v]["window"][b]["categories"]})
    for c in cats:
        n = [sum(s[v]["window"][b]["categories"].get(c, 0) for b in benches) for v, _ in VARIANTS]
        print(f"| {c} | " + " | ".join(f"{x:,}" for x in n) + " |")
    print()
    for v, _ in VARIANTS:
        for kind in ("whole", "window"):
            assert all(s[v][kind][b]["cycles"] == s["today"][kind][b]["cycles"] for b in benches), (v, kind)
    print("Guest cycles of the whole run and of the window: the same for every variant, all 20.")
    print("\n### Compiling and dispatch, the whole run, all 20\n")
    print("| variant | compiling | blocks | per block | dispatch | stubs |\n|---|---|---|---|---|---|")
    for v, _ in VARIANTS:
        w = s[v]["whole"]
        c = sum(w[b]["phases"]["compiling"] for b in benches)
        n = sum(w[b]["blocks"] for b in benches)
        d = sum(w[b]["phases"]["dispatch"] for b in benches)
        st = sum(w[b]["phases"]["stubs"] for b in benches)
        print(f"| {v} | {c:,} | {n:,} | {c / n:,.0f} | {d:,} | {st:,} |")


if __name__ == "__main__":
    main(*sys.argv[1:])
