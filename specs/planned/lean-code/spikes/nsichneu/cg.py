"""cg.py ROOT OUTDIR ELF NAME=RUNNER:SHIFT...: callgrind with Valgrind's cache model (Zen 4 L1-I 32 KiB 8-way 64 B) in
the window, setarch -R, env {SIM_SHIFT}; then per variant: L1-I misses (all, generated code), executed 64 B lines and
32 B windows of the generated code (each line counted with the most executions of an instruction in it), and per
block the same, to OUTDIR/NAME.json."""
import bisect, collections, concurrent.futures, json, pathlib, shutil, subprocess, sys
ROOT = pathlib.Path(sys.argv[1]); sys.dont_write_bytecode = True
src = open(str(pathlib.Path(__file__).parent.parent / 'budget/estimate/measure.py')).read()
src = src.split('def rsp_depths')[0].replace('ROOT = pathlib.Path(sys.argv[1])', 'ROOT = pathlib.Path(%r)' % str(ROOT))
exec(src)
OUT = pathlib.Path(sys.argv[2]); ELF = pathlib.Path(sys.argv[3])


def run(name, runner, shift, align="16"):
    work = OUT / name
    shutil.rmtree(work, ignore_errors=True); work.mkdir(parents=True)
    cmd = ["setarch", "-R", shutil.which("valgrind"), "-q", "--tool=callgrind", "--cache-sim=yes", *CACHE,
           "--smc-check=all", "--dump-instr=yes", "--collect-jumps=yes", "--toggle-collect=*profile::window*",
           "--callgrind-out-file=callgrind.out", runner, str(ELF), "map"]
    r = subprocess.run(cmd, cwd=work, env={"SIM_SHIFT": shift, "SIM_ALIGN": align}, capture_output=True, text=True, timeout=3600)
    assert 'stops 120' in r.stdout, r.stdout[-300:] + r.stderr[-300:]
    cost, taken, totals = parse((work / "callgrind.out").read_text())
    blocks = []; base = nxt = 0
    for l in (work / "map").read_text().splitlines():
        f = l.split()
        if f[0] == 'arena': base, nxt = int(f[1], 16), int(f[2], 16)
        if f[0] == 'block': blocks.append((int(f[1], 16), int(f[2], 16), f[3]))
    blocks.sort()
    gen = {a: c for a, c in cost.items() if base <= a < nxt}
    ir, i1 = EVENTS.index('Ir'), EVENTS.index('I1mr')
    res = {'base': base, 'ir': totals[ir], 'i1': totals[i1], 'ir_gen': sum(c[ir] for c in gen.values()),
           'i1_gen': sum(c[i1] for c in gen.values())}
    for w in (64, 32):
        line = collections.Counter()
        for a, c in gen.items():
            line[a // w] = max(line[a // w], c[ir])
        res[f'lines{w}'] = sum(line.values())
        res[f'distinct{w}'] = len(line)
    per = {}
    starts = [s for s, _, _ in blocks]
    for a, c in gen.items():
        k = bisect.bisect_right(starts, a) - 1
        if k < 0 or a >= blocks[k][1]: continue
        p = per.setdefault(blocks[k][2], {'ir': 0, 'i1': 0, 'l64': {}, 'off': (blocks[k][0] - base) % 64})
        p['ir'] += c[ir]; p['i1'] += c[i1]; p['l64'][a // 64] = max(p['l64'].get(a // 64, 0), c[ir])
    for p in per.values(): p['l64'] = sum(p['l64'].values())
    res['blocks'] = per
    (work / "callgrind.out").unlink()
    (OUT / f'{name}.json').write_text(json.dumps(res))
    return name, {k: v for k, v in res.items() if k != 'blocks'}


with concurrent.futures.ProcessPoolExecutor(4, mp_context=__import__("multiprocessing").get_context("fork")) as pool:
    fs = []
    for spec in sys.argv[4:]:
        n, rs = spec.split("=", 1); r, *sa = rs.split(":")
        fs.append(pool.submit(run, n, r, *sa))
    for f in fs: print(*f.result(), flush=True)
