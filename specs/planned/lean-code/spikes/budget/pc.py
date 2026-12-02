"""pc.py OUT.json NAME=RUNNER... [--bench a,b] [--rounds n]: perf counters in the window; NAME 'qemu*' runs qemu."""
import ctypes, struct, os, sys, json, subprocess, pathlib, select, shutil, time
ROOT = pathlib.Path('ROOT')
sys.path.insert(0, str(ROOT/'tools/bench'))
sys.dont_write_bytecode = True
import core, build
from common import BENCHMARKS
libc = ctypes.CDLL(None, use_errno=True)
EV = {"cycles": (0, 0), "instr": (0, 1), "brmiss": (0, 5), "stli": (4, 0x0224), "branches": (0, 4)}
def perf_open(pid, typ, cfg):
    # disabled|inherit|exclude_kernel|exclude_hv|enable_on_exec
    flags = 1 | 2 | (1 << 5) | (1 << 6) | (1 << 12)
    attr = struct.pack('<IIQQQQQ', typ, 112, cfg, 0, 0, 3, flags).ljust(112, b'\0')
    fd = libc.syscall(298, attr, pid, -1, -1, 0)
    if fd < 0: raise OSError(ctypes.get_errno(), 'perf_event_open')
    return fd
def rd(fd):
    v, en, run = struct.unpack('<QQQ', os.read(fd, 24)); return v, en, run
def one(argv, rd_dir, cpus, env=None):
    shutil.rmtree(rd_dir, ignore_errors=True); rd_dir.mkdir(parents=True)
    fds = {}
    for n in ('stop', 'go'):
        os.mkfifo(rd_dir/n); fds[n] = os.open(rd_dir/n, os.O_RDWR)
    p = subprocess.Popen(['taskset', '-c', ','.join(map(str, cpus)), 'sh', '-c', 'read x; exec "$@"', 'sh', *map(str, argv)], cwd=rd_dir,
                         stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=env)
    time.sleep(0.05)
    ev = {k: perf_open(p.pid, *v) for k, v in EV.items()}
    p.stdin.write(b'\n'); p.stdin.flush()
    snap, stops = {}, ''
    try:
        while not stops or stops[-1] not in '0f':
            if not select.select([fds['stop']], [], [], 120)[0]: raise RuntimeError('timeout ' + str(argv))
            b = os.read(fds['stop'], 1).decode(); stops += b
            snap[b] = {k: rd(f) for k, f in ev.items()}; snap[b]['t'] = time.perf_counter()
            os.write(fds['go'], b'g')
        out = p.communicate(timeout=60)[0].decode()
    finally:
        p.kill(); p.wait()
        for f in [*fds.values(), *ev.values()]: os.close(f)
    assert stops == '120', stops
    r = {}
    for k in ev:
        a, b = snap['1'][k], snap['2'][k]
        dv, de, dr = (b[i] - a[i] for i in range(3))
        r[k] = dv * de / dr if dr else 0
    r['t'] = snap['2']['t'] - snap['1']['t']
    if 'cycles ' in out: r['guest'] = int(out.split('cycles ')[1].split()[0])
    return r
def main():
    a = sys.argv[1:]; out = pathlib.Path(a.pop(0)); benches = BENCHMARKS; rounds = 3; runners = []
    while a:
        x = a.pop(0)
        if x == '--bench': benches = a.pop(0).split(',')
        elif x == '--rounds': rounds = int(a.pop(0))
        else: runners.append(x.split('=', 1))
    cpus = [10] 
    res = json.loads(out.read_text()) if out.exists() else {}
    dirs = {t: build.elf_dir(t) for t in ('cpu-only', 'qemu-an505')}
    for b in benches:
        for k in range(rounds):
            for name, runner in runners[k % len(runners):] + runners[:k % len(runners)]:
                if name.startswith('qemu'):
                    elf = dirs['qemu-an505']/f'{b}.elf'
                    argv = [core.BIN/'qemu-system-arm', '-M', 'mps2-an505', '-nographic', '-monitor', 'none', '-serial', 'null',
                            '-semihosting-config', 'enable=on,target=native', '-kernel', elf]
                    c = [8, 10]
                else: argv = [runner, dirs['cpu-only']/f'{b}.elf']; c = cpus
                res.setdefault(b, {}).setdefault(name, []).append(one(argv, pathlib.Path(out).parent/'run', c))
        print(b, {n: round(min(x['cycles'] for x in v)/1e6) for n, v in res[b].items()}, flush=True)
        out.write_text(json.dumps(res))
main()
