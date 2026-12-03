#!/usr/bin/env -S uv run --no-project --script
"""pairs.py STOPS_JSON VARIANT: per benchmark and N, the stops, the blocks compiled for one stop, and the distinct
(key, count) pairs among them with their code bytes (as placed, and aligned to the arena's 16), as Markdown."""
import json, sys

rows = [r for r in json.loads(open(sys.argv[1]).read()) if r["variant"] == sys.argv[2] and r["n"]]
for n in sorted({r["n"] for r in rows}):
    at = sorted((r for r in rows if r["n"] == n), key=lambda r: r["elf"])
    print(f"\nA stop every {n} cycles\n")
    print("| benchmark | stops | compiled for one stop | distinct pairs | their bytes | aligned | the largest |")
    print("|---|---|---|---|---|---|---|")
    for r in at:
        print(f"| {r['elf']} | {r['stops']:,} | {r['once']:,} | {r['pairs']} | {r['pairbytes']:,} | "
              f"{r['pairaligned']:,} | {r['pairmax']} |")
    s = lambda k: sum(r[k] for r in at)
    m = lambda k: max(r[k] for r in at)
    print(f"| all 20 | {s('stops'):,} | {s('once'):,} | {s('pairs')} (most in a run {m('pairs')}) | {s('pairbytes'):,} | "
          f"{s('pairaligned'):,} (most in a run {m('pairaligned'):,}) | {m('pairmax')} |")
