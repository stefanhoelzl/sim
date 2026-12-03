"""abv.py OUT NAME=RUNNER... [--bench a,b] [--rounds n]: nsichneu/abv2.py, the placement spike's cycles A/B (pinned,
interleaved, the minimum; runs with a busy SMT sibling repeated, up to 6 times; each run's self-check and window guest
cycles), with lean-code/pc.py's ROOT set to this repository and the L1-I misses (`icmiss`, 0x18E/0x18) and op-cache
misses (`ocmiss`, 0x28F/0x04) counted, as the spike's EXTRA did."""
import os, pathlib, sys
HERE = pathlib.Path(__file__).resolve().parent
os.environ.setdefault('EXTRA', 'icmiss:10000188E,ocmiss:20000048F')
src = (HERE.parent / 'lean-code/pc.py').read_text().replace("pathlib.Path('ROOT')", f"pathlib.Path({str(HERE.parents[4])!r})")
src = src.rsplit('main()', 1)[0]
exec(src)
import common, statistics
EV.clear(); EV.update(cycles=(0, 0), instr=(0, 1), smt=(4, 0x1000001A0 | 0x6000), fe=(4, 0x1000001A0 | 0x0100),
                      )
for kv in os.environ.get('EXTRA', '').split(','):
    if kv: k, v = kv.split(':'); EV[k] = (4, int(v, 16))
LIM = 10.0


def sib(c): return [x for x in core.thread_siblings(c) if x != c][0]


def quietest():
    a = core.cpu_ticks(); time.sleep(0.1); b = core.cpu_ticks()
    return min(sorted({min(core.thread_siblings(c)) for c in os.sched_getaffinity(0)})[1:],
               key=lambda c: (b[c] - a[c]) + (b[sib(c)] - a[sib(c)]))


def checked(argv, d, bench):
    r = one(argv, d, [quietest()])
    r['smtp'] = 100 * r['smt'] / (6 * r['cycles'])
    r['load1'] = os.getloadavg()[0]
    try:
        common.verdict(bench, ['1', '2', '0'], d, build.BENCH_COREMARK_ITERATIONS)
        r['ok'] = True
    except common.RunFailed as e:
        r['ok'] = False; r['why'] = str(e)
    return r


def go(argv, d, bench):
    best = None
    for t in range(6):
        r = checked(argv, d, bench); r['tries'] = t + 1
        if best is None or r['smtp'] < best['smtp']: best = r
        if r['smtp'] < LIM: return r
    return best


a = sys.argv[1:]; out = pathlib.Path(a.pop(0)); benches = BENCHMARKS; rounds = 5; runners = []
while a:
    x = a.pop(0)
    if x == '--bench': benches = a.pop(0).split(',')
    elif x == '--rounds': rounds = int(a.pop(0))
    else: runners.append(x.split('=', 1))
elfs = build.elf_dir('cpu-only')
res = json.loads(out.read_text()) if out.exists() else {}
names = [n for n, _ in runners]
for b in benches:
    if b in res: continue
    for k in range(rounds):
        for n, r in runners[k % len(runners):] + runners[:k % len(runners)]:
            res.setdefault(b, {}).setdefault(n, []).append(go([r, elfs / f'{b}.elf'], out.parent / ('run-' + out.stem), b))
    out.write_text(json.dumps(res))
    med = {n: min(x['cycles'] for x in res[b][n]) for n in names}
    ins = {n: min(x['instr'] for x in res[b][n]) for n in names}
    z = names[0]
    bad = [n for n in names if not all(x['ok'] for x in res[b][n])]
    guests = {n: sorted({x.get('guest') for x in res[b][n]}) for n in names}
    print(f"{b:15} {med[z]/1e6:7.0f}M ipc {ins[z]/med[z]:.2f}",
          *(f"| {n} cyc {100*(med[n]/med[z]-1):+6.1f}% ins {100*(ins[n]/ins[z]-1):+6.1f}%" for n in names[1:]),
          f"smt {statistics.median(x['smtp'] for n in names for x in res[b][n]):.0f}% failed {bad} guest {guests}",
          flush=True)
