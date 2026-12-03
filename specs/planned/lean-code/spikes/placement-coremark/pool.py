"""pool.py JSON...: all rounds pooled; per runner against `today`, the round's ratio of cycles (paired by round), its
median with a 95 % bootstrap interval; and the min and median of each run's ratios."""
import json, random, statistics, sys
ratios = {}
for f in sys.argv[1:]:
    v = json.load(open(f))['coremark']
    for n in v:
        if n == 'today': continue
        ratios.setdefault(n, []).extend(b['cycles'] / a['cycles'] - 1 for a, b in zip(v['today'], v[n]))
random.seed(1)
for n, r in ratios.items():
    boot = sorted(statistics.median(random.choices(r, k=len(r))) for _ in range(2000))
    print(f"{n:7} rounds {len(r)} paired median {100*statistics.median(r):+.2f} % (95 %: {100*boot[50]:+.2f} to "
          f"{100*boot[1949]:+.2f}) mean {100*statistics.mean(r):+.2f} %")
