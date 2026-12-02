import sys, json, statistics
res = json.load(open(sys.argv[1]))
for b, rs in res.items():
    names = list(rs); z = names[0]
    m = lambda n, k: min(x[k] for x in rs[n])
    keys = [k for k in rs[z][0] if k not in ('cycles','instr','smt','fe','t','guest','smtp','load1','ok','tries','why')]
    print(b, 'smt% med', round(statistics.median(x['smtp'] for v in rs.values() for x in v), 1), 'over limit', sum(x['smtp']>=10 for v in rs.values() for x in v), 'of', sum(len(v) for v in rs.values()))
    for n in names:
        best = min(rs[n], key=lambda x: x['cycles'])
        print(f"  {n:8} min {m(n,'cycles')/1e6:8.1f}M ({100*(m(n,'cycles')/m(z,'cycles')-1):+5.2f}%) med {statistics.median(x['cycles'] for x in rs[n])/1e6:8.1f}M  fe/kc {min(1000*x['fe']/x['cycles'] for x in rs[n]):7.1f} "
              + ' '.join(f"{k} {min(x[k] for x in rs[n])/1e6:.2f}M" for k in keys))
