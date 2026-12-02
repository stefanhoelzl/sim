"""perblock.py A.json B.json [N]: blocks whose executed 64 B lines (l64) or modeled L1-I misses differ, largest first."""
import json, sys
a, b = (json.load(open(p)) for p in sys.argv[1:3]); n = int(sys.argv[3]) if len(sys.argv) > 3 else 25
ba, bb = a['blocks'], b['blocks']
rows = sorted(((bb[k]['l64'] - ba[k]['l64'], bb[k]['i1'] - ba[k]['i1'], k) for k in ba if k in bb), key=lambda r: -abs(r[0]))
print('blocks executed', len(ba), len(bb), 'differ in l64', sum(1 for r in rows if r[0]), 'sum', sum(r[0] for r in rows),
      'up', sum(r[0] for r in rows if r[0] > 0), 'down', sum(r[0] for r in rows if r[0] < 0))
for d, m, k in rows[:n]:
    print(f"{k:>9} l64 {ba[k]['l64']:7} -> {bb[k]['l64']:7} ({d:+6}) i1 {m:+6} ir {ba[k]['ir']:8} off {ba[k]['off']:2} -> {bb[k]['off']:2}")
