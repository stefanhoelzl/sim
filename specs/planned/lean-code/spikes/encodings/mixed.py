"""mixed.py: the sum over all 20 of base, base2, f3 minima, the first run's rows replaced by the alone runs' (the last
run of each benchmark)."""
import json

res = json.load(open("cycles.json"))
for f in ("flagged.json", "flagged2.json"):
    res.update(json.load(open(f)))
tot = {n: sum(min(x["cycles"] for x in res[b][n]) for b in res) for n in ("base", "base2", "f3")}
for n in ("base2", "f3"):
    print(n, f"{100 * (tot[n] / tot['base'] - 1):+.2f} %")
