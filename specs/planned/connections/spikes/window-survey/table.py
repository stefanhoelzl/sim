import json, sys
sv = {r["chip"]: r for r in json.load(open(sys.argv[1]))}
sw = json.load(open(sys.argv[2]))
def h(v): return f"{v//1024} K" if v >= 1024 else f"{v}"
print("| Family | Chip | SVD file | Windows | Natural page (all, raw) | Natural page (no PPB, raw) | Natural page (no PPB, decoded) | Windows with an edge < 1 KB (raw / decoded) | Worst window (decoded, no PPB) | Fine pages at 1 KB / 4 KB (decoded) |")
print("|---|---|---|---|---|---|---|---|---|---|")
for r in sw:
    s = sv[r["chip"]]
    w = r["dec_worst"][0] if r["dec_worst"] else None
    worst = f"{w[0]} {w[1]} +{w[2]} (align {w[3]})" if w else "none"
    print(f"| {r['family']} | {r['chip']} | `{r['file'].split('/')[-1]}` | {s['raw']['all']['n']} | {h(s['raw']['all']['natural'])} | {h(s['raw']['noppb']['natural'])} | {h(r['dec_nat'])} | {s['raw']['noppb']['lt1k']} / {r['dec_lt1k']} | {worst} | {r['dec']['1024']} / {r['dec']['4096']} |")
