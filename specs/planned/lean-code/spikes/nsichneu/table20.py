"""table20.py DIR: per benchmark of DIR/<bench>/log.txt (cg.py's lines), the modeled L1-I misses of the generated code
and the arena bytes, f3 against base, and the 64-byte alignment against each."""
import ast, pathlib, sys
d = pathlib.Path(sys.argv[1]); tot = {}
print('| benchmark | i1 base | f3 | base a64 | f3 a64 | arena base | f3 | base a64 | f3 a64 |')
print('|---|---|---|---|---|---|---|---|---|')
for b in sorted(p.name for p in d.iterdir() if (p / 'log.txt').exists()):
    r = {}
    for l in (d / b / 'log.txt').read_text().splitlines():
        n, rest = l.split(' ', 1); r[n] = ast.literal_eval(rest)
    for n in r:
        nxt = next(int(x.split()[2], 16) - int(x.split()[1], 16) for x in (d / b / n / 'map').read_text().splitlines()
                   if x.startswith('arena'))
        r[n]['arena'] = nxt
        t = tot.setdefault(n, {'i1_gen': 0, 'arena': 0}); t['i1_gen'] += r[n]['i1_gen']; t['arena'] += nxt
    z = r['base']
    pc = lambda n, k: f"{100 * (r[n][k] / z[k] - 1):+.1f}%"
    print(f"| {b} | {z['i1_gen']:,} | {pc('f3', 'i1_gen')} | {pc('base_a64', 'i1_gen')} | {pc('f3_a64', 'i1_gen')} | "
          f"{z['arena']:,} | {pc('f3', 'arena')} | {pc('base_a64', 'arena')} | {pc('f3_a64', 'arena')} |")
z = tot['base']
print(f"| all | {z['i1_gen']:,} | " + ' | '.join(f"{100 * (tot[n]['i1_gen'] / z['i1_gen'] - 1):+.1f}%" for n in ('f3', 'base_a64', 'f3_a64'))
      + f" | {z['arena']:,} | " + ' | '.join(f"{100 * (tot[n]['arena'] / z['arena'] - 1):+.1f}%" for n in ('f3', 'base_a64', 'f3_a64')) + ' |')
