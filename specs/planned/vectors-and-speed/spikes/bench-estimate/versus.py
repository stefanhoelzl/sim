#!/usr/bin/env -S uv run --no-project --script
"""A count of failed forwardings against the trace: versus.py LK COUNT, per runner and benchmark. Evidence."""
import json, pathlib, sys

import report

lk, cnt = map(pathlib.Path, sys.argv[1:3])
for f in sorted(cnt.glob("*.json")):
    if not (lk / f.name).exists():
        continue
    a, c = json.loads((lk / f.name).read_text()), json.loads(f.read_text())
    tr = {b: report.forwards(a[b]["lk"], "gen") for b in c}
    print(f"\n{f.stem}: trace {sum(tr.values()):,}; " + "; ".join(
        f"{r}: {sum(c[b]['fails'][r] for b in c):,}" for r in sorted(next(iter(c.values()))["fails"], key=int)))
    far = max(next(iter(c.values()))["fails"], key=int)
    for b in sorted(tr, key=lambda b: -abs(tr[b] - c[b]["fails"][far])):
        d = c[b]["fails"][far] - tr[b]
        if d:
            print(f"  {b}: {c[b]['fails'][far]:,} for {tr[b]:,} ({d:+,}, {100 * d / max(tr[b], 1):+.2f} %); by rounds {c[b]['fails']}")
