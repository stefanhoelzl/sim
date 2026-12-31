"""engine-cycles.py ELFDIR ROUNDS SEEDS FORM,FORM... BENCHMARK...: user cycles of whole runs of bin/s-FORM-SEED (engine-build.sh), one run at a
time, interleaved by round, pinned to the CPU whose core was idlest. Per binary the median over the rounds; per form the median over its
seeds against the first form's, [the range of its seeds against that same median], the runs' quartile distance, and the form's median
of the paired ratios (same round and seed). Raw counts in cycles.raw. From ../watches/cycles.py and layouts.py."""
import ctypes, os, statistics as st, struct, subprocess, sys, time
here = os.path.dirname(os.path.abspath(__file__))
elfs, rounds, seeds, forms, names = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4].split(","), sys.argv[5:]
libc = ctypes.CDLL(None, use_errno=True)
def counter():
    flags = 1 | 1 << 1 | 1 << 5 | 1 << 6 | 1 << 12  # disabled, inherit, exclude_kernel, exclude_hv, enable_on_exec
    fd = libc.syscall(298, struct.pack("<IIQQQQQ", 0, 112, 0, 0, 0, 0, flags).ljust(112, b"\0"), 0, -1, -1, 0)
    if fd < 0: raise OSError(ctypes.get_errno(), "perf_event_open")
    return fd
def quiet():
    """The CPU whose core was idlest over a second, once the machine is quiet: that core idle, and at most a fifth of all busy."""
    def read(): return [list(map(int, l.split()[1:9])) for l in open("/proc/stat") if l.startswith("cpu") and l[3].isdigit()]
    while True:
        a = read(); time.sleep(1); b = read()
        idle = [(y[3] - x[3]) / max(1, sum(y) - sum(x)) for x, y in zip(a, b)]
        i = max(range(len(idle)), key=lambda i: (min(idle[i], idle[i ^ 1]), idle[i]))
        if min(idle[i], idle[i ^ 1]) > 0.95 and sum(idle) / len(idle) > 0.8: return i
        time.sleep(5)
def run(tag, name, cpu):
    fd = counter()
    out = subprocess.run([f"{here}/bin/{tag}", f"{elfs}/{name}.elf", "map"], cwd=f"{here}/w", capture_output=True, text=True, preexec_fn=lambda: os.sched_setaffinity(0, {cpu}))
    v = struct.unpack("<Q", os.read(fd, 8))[0]; os.close(fd)
    if "stops 120" not in out.stdout: raise SystemExit(f"{tag} {name}: {out.stdout} {out.stderr}")
    return v
raw = open(f"{here}/cycles.raw", "a")
for name in names:
    runs = [(f, s) for s in range(1, seeds + 1) for f in forms]; got = {r: [] for r in runs}
    for k in range(rounds):
        cpu = quiet(); at = k * 7 % len(runs)
        for f, s in runs[at:] + runs[:at]: got[f, s].append(run(f"s-{f}-{s}", name, cpu))
        print(name, k, *(f"{f}-{s}:{got[f, s][-1]}" for f, s in runs), file=raw, flush=True)
    med = {r: st.median(got[r]) for r in runs}; base = st.median(med[forms[0], s] for s in range(1, seeds + 1))
    q = st.median((sorted(v)[len(v) * 3 // 4] - sorted(v)[len(v) // 4]) / st.median(v) for v in got.values())
    out = []
    for f in forms:
        d = sorted(100 * (med[f, s] / base - 1) for s in range(1, seeds + 1))
        pair = st.median(100 * (got[f, s][k] / got[forms[0], s][k] - 1) for s in range(1, seeds + 1) for k in range(rounds))
        out.append(f"{f} {st.median(d):+5.1f} [{d[0]:+5.1f},{d[-1]:+5.1f}] {pair:+5.1f}")
    print(f"{name:28}", "  ".join(out), f" q {100 * q:.1f}", flush=True)
