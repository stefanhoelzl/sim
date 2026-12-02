#!/usr/bin/env -S uv run --no-project --script
"""attr.py DIR: the attribution of feature 1's rise (00f1f0884, `base00f`, to 63156ae23, `today`, whose crates are
b99684b41's) per function, from callgrind files in DIR (`callgrind_annotate`, self cost and inclusive):

- a stop's cost: steps-<v> on BENCH with a stop every 100 cycles less the run without stops, per stop;
- coremark's Rust in the window: profile-<v>'s window, every function but the generated code (no symbol).
"""
import collections, pathlib, re, subprocess, sys

d = pathlib.Path(sys.argv[1])
ROW = re.compile(r"^\s*([\d,]+) \([^)]*\)\s+(?:\*\s+)?(.*)$")


def costs(path, inclusive):
    out = subprocess.run(["callgrind_annotate", f"--inclusive={'yes' if inclusive else 'no'}", "--threshold=100",
                          str(path)], capture_output=True, text=True, check=True, timeout=600).stdout
    c = collections.Counter()
    for line in out.splitlines():
        m = ROW.match(line)
        if m and "PROGRAM TOTALS" not in line:
            name = m.group(2).rsplit(" [", 1)[0].split(":", 1)[-1].strip()
            if re.fullmatch(r"0x[0-9a-f]+", name):
                name = "(generated code)"
            c[name] += int(m.group(1).replace(",", ""))
    return c


def short(name):
    for crate in ("sim_isa_armv8m::", "sim_engine::", "sim::exec::block::", "core::iter::adapters::"):
        name = name.replace(crate, "")
    return name[-80:]


def stops(path):
    return int(re.search(r"stops (\d+)", path.read_text())[1])


def table(rows, title, unit, top=12):
    print(f"\n{title}\n\n| function | 00f1f0884 | 63156ae23 | change |\n|---|---|---|---|")
    keys = sorted(set(rows[0]) | set(rows[1]), key=lambda k: -abs(rows[1][k] - rows[0][k]))
    for k in keys[:top]:
        print(f"| `{short(k)}` | {rows[0][k]:,.{unit}f} | {rows[1][k]:,.{unit}f} | {rows[1][k] - rows[0][k]:+,.{unit}f} |")
    print(f"| all | {sum(rows[0].values()):,.{unit}f} | {sum(rows[1].values()):,.{unit}f} | "
          f"{sum(rows[1].values()) - sum(rows[0].values()):+,.{unit}f} |")


for bench in ("coremark", "aha-mont64"):
    rows = []
    for v in ("base00f", "today"):
        n = stops(d / f"{v}.{bench}.100.out")
        a, z = costs(d / f"{v}.{bench}.100.cg", False), costs(d / f"{v}.{bench}.0.cg", False)
        rows.append(collections.Counter({k: (a[k] - z[k]) / n for k in set(a) | set(z)}))
    table(rows, f"{bench}, a stop every 100 cycles: host instructions per stop over the run without stops, self cost "
                f"per function", 1)
rows = []
for v in ("base00f", "today"):
    c = costs(d / f"{v}.coremark.window.cg", False)
    rows.append(collections.Counter({k: x for k, x in c.items() if k != "(generated code)"}))
table(rows, "coremark's bench window (gate build), Rust: self cost per function, generated code left out", 0)
