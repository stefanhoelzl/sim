import sys, pathlib
sys.dont_write_bytecode = True
R = pathlib.Path('ROOT')
sys.path.insert(0, str(R / 'specs/planned/vectors-and-speed/overhead'))
import overhead as o
P = pathlib.Path(sys.argv[1])
for f in sorted(P.glob('*.window.cg')):
    b = f.name.split('.')[0]
    p, m = o.Profile(f), o.BlockMap(P / f'{b}.window.map')
    tot = ex = 0
    lines = set()
    for s, e, pc, code in m.blocks:
        a = [x for x in range(s, e) if p.addr.get(x, 0) > 1]
        if not a:
            continue
        tot += e - s
        ex += max(a) - s + 8
        lines |= {x >> 6 for x in a}
    print(f'{b:15} touched blocks {tot//1024:4} KiB; hot span {ex//1024:4} KiB; cache lines executed {len(lines)*64//1024:4} KiB')
