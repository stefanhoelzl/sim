#!/usr/bin/env -S uv run --no-project --script
"""The register spike's instruction tables from overhead.py's summaries: compare.py OUT (OUT/<variant>/summary.json
for v1, v2, v3, v23). Evidence, not a tool of x."""
import json, pathlib, sys

VARIANTS = [("today", "v1"), ("2 memory operands", "v2"), ("3 one base", "v3"), ("2+3", "v23")]
R = ("R8-R12 loads", "R8-R12 stores")


def main(out):
    out = pathlib.Path(out)
    s = {v: json.loads((out / d / "summary.json").read_text()) for v, d in VARIANTS}
    benches = sorted(s["today"]["window"])
    print("### The window's host instructions per benchmark, against today\n")
    print("| benchmark | today | " + " | ".join(v for v, _ in VARIANTS[1:]) + " |\n|---|---|---|---|---|")
    tot = {v: 0 for v, _ in VARIANTS}
    for b in benches:
        t = s["today"]["window"][b]["total"]
        for v, _ in VARIANTS:
            tot[v] += s[v]["window"][b]["total"]
        print(f"| {b} | {t:,} | " + " | ".join(f"{100 * (s[v]['window'][b]['total'] / t - 1):+.2f} %"
                                                for v, _ in VARIANTS[1:]) + " |")
    print(f"| all 20 | {tot['today']:,} | " + " | ".join(f"{100 * (tot[v] / tot['today'] - 1):+.2f} %"
                                                          for v, _ in VARIANTS[1:]) + " |\n")
    print("### R8 to R12 in the window's generated code, all 20 (separate loads and stores; operands of another "
          "instruction)\n")
    print("| variant | loads + stores | removed | operands | generated code |\n|---|---|---|---|---|")
    base = sum(sum(s["today"]["window"][b]["categories"].get(c, 0) for c in R) for b in benches)
    for v, _ in VARIANTS:
        ls = sum(sum(s[v]["window"][b]["categories"].get(c, 0) for c in R) for b in benches)
        ops = sum(s[v]["window"][b]["categories"].get("R8-R12 operands", 0) for b in benches)
        g = sum(s[v]["window"][b]["phases"]["generated code"] for b in benches)
        print(f"| {v} | {ls:,} | {100 * (1 - ls / base):.1f} % | {ops:,} | {g:,} |")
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
