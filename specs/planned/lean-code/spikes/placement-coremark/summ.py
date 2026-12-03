"""summ.py JSON...: per runner, the min and median of each counter (M) and the deltas against the first runner."""
import json, statistics, sys
for f in sys.argv[1:]:
    d = json.load(open(f))
    for b, v in d.items():
        names = list(v); z = names[0]
        keys = [k for k in v[z][0] if isinstance(v[z][0][k], (int, float)) and k not in ('ok', 'tries', 'load1', 'guest')]
        print(f.rsplit('/', 1)[-1], b, 'n', {n: len(v[n]) for n in names},
              'load', round(statistics.median(x['load1'] for n in names for x in v[n]), 1))
        for k in keys:
            mn = {n: min(x[k] for x in v[n]) for n in names}
            md = {n: statistics.median(x[k] for x in v[n]) for n in names}
            def p(a, b): return f"{100*(a/b-1):+5.1f}" if b else "  n/a"
            print(f"  {k:7} min {mn[z]/1e6:9.2f}M", *(f"{n} {p(mn[n], mn[z])}" for n in names[1:]),
                  f"| med {md[z]/1e6:9.2f}M", *(f"{n} {p(md[n], md[z])}" for n in names[1:]))
