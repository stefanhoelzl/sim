#!/usr/bin/env -S uv run --no-project --script
"""ctable.py DIR VARIANT...: icount.py's numbers (`./x bench`'s counts of the gate build's window) as Markdown: per
benchmark the generated code's and Rust's host instructions of each variant against the first."""
import json, pathlib, sys

d, vs = pathlib.Path(sys.argv[1]), sys.argv[2:]
n = {v: json.loads((d / f"{v}.json").read_text()) for v in vs}
z = vs[0]
print(f"Generated code / Rust, against {z}\n")
print(f"| benchmark | {z} generated | {z} Rust | " + " | ".join(vs[1:]) + " |\n" + "|---" * (len(vs) + 2) + "|")


def pct(a, b):
    return f"{100 * (a / b - 1):+.2f}"


for b in n[z]:
    print(f"| {b} | {n[z][b]['generated']:,} | {n[z][b]['rust']:,} | " + " | ".join(
        f"{pct(n[v][b]['generated'], n[z][b]['generated'])} / {pct(n[v][b]['rust'], n[z][b]['rust'])}" for v in vs[1:]) + " |")
tot = {v: {k: sum(x[k] for x in n[v].values()) for k in ("generated", "rust")} for v in vs}
print(f"| all 20 | {tot[z]['generated']:,} | {tot[z]['rust']:,} | " + " | ".join(
    f"{pct(tot[v]['generated'], tot[z]['generated'])} / {pct(tot[v]['rust'], tot[z]['rust'])}" for v in vs[1:]) + " |")
