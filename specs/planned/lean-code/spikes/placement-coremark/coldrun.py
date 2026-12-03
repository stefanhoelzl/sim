"""coldrun.py DIR: from variant 4's callgrind of the window (DIR/callgrind.out, DIR/map): the instructions executed in
the second area, and the taken jumps between the areas (each a round trip's leg)."""
import pathlib, sys
d = pathlib.Path(sys.argv[1])
m = {l.split()[0]: l.split()[1:] for l in (d / 'map').read_text().splitlines() if l.split()[0] in ('arena', 'bytes')}
lo, top = int(m['arena'][0], 16), int(m['arena'][1], 16)
hot_end = lo + int(m['bytes'][0]); cold_lo = top - int(m['bytes'][1])
cost, taken, prev, pending = {}, {}, 0, None
def at(t):
    return prev if t == '*' else prev + int(t, 0) if t[0] in '+-' else int(t, 0)
for line in (d / 'callgrind.out').read_text().splitlines():
    if line[:1].isdigit() or line[:1] in ('+', '-', '*'):
        p = line.split(); prev = at(p[0])
        if pending is None:
            cost[prev] = cost.get(prev, 0) + int(p[2])
        elif pending != 'call':
            n, tgt = pending; taken.setdefault(prev, {}); taken[prev][tgt] = taken[prev].get(tgt, 0) + n
        pending = None
    elif line.startswith('calls='): pending = 'call'
    elif line.startswith(('jump=', 'jcnd=')):
        n, t = line[5:].split()[:2]; pending = int(n.split('/')[0]), at(t)
def area(a): return 'hot' if lo <= a < hot_end else 'cold' if cold_lo <= a < top else 'other'
ir = {k: 0 for k in ('hot', 'cold', 'other')}
for a, c in cost.items(): ir[area(a)] += c
legs = {}
for s, ts in taken.items():
    for t, n in ts.items():
        k = (area(s), area(t))
        if k[0] != k[1]: legs[k] = legs.get(k, 0) + n
print('instructions', ir); print('cold lines executed', len({a // 64 for a in cost if area(a) == 'cold'}))
print('taken jumps across areas', legs)
