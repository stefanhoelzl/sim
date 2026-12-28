"""cycles.py ELFDIR ROUNDS TAG,TAG,... BENCHMARK...: user cycles and instructions of whole runs of the runners bin/TAG on the
competitor build's ELFs, interleaved by round, each run pinned to one CPU; per benchmark the median
over the rounds against the first tag, which runs twice a round; `noise` is the median difference of its two runs."""
import ctypes, os, statistics, struct, subprocess, sys
here = os.path.dirname(os.path.abspath(__file__))
elfs, rounds, tags, names = sys.argv[1], int(sys.argv[2]), sys.argv[3].split(","), sys.argv[4:]
libc = ctypes.CDLL(None, use_errno=True)
def counter(config):
    """A user-space hardware counter of this process and its children, off until its child's exec."""
    # perf_event_attr: type 0, size 112, config, ..., the flags disabled, inherit, exclude_kernel, exclude_hv, enable_on_exec.
    flags = 1 | 1 << 1 | 1 << 5 | 1 << 6 | 1 << 12
    attr = struct.pack("<IIQQQQQ", 0, 112, config, 0, 0, 0, flags).ljust(112, b"\0")
    fd = libc.syscall(298, attr, 0, -1, -1, 0)
    if fd < 0: raise OSError(ctypes.get_errno(), "perf_event_open")
    return fd
def run(tag, name, cpu):
    fds = [counter(0), counter(1)]
    out = subprocess.run([f"{here}/bin/{tag}", f"{elfs}/{name}.elf", "map"], cwd=f"{here}/w", capture_output=True, text=True,
                         preexec_fn=lambda: os.sched_setaffinity(0, {cpu}))
    v = [struct.unpack("<Q", os.read(fd, 8))[0] for fd in fds]
    for fd in fds: os.close(fd)
    if "stops 120" not in out.stdout: raise SystemExit(out.stdout + out.stderr)
    return v
def quiet():
    """The CPU whose core was idlest over a moment."""
    def read(): return [list(map(int, l.split()[1:9])) for l in open("/proc/stat") if l.startswith("cpu") and l[3].isdigit()]
    import time
    a = read(); time.sleep(0.2); b = read()
    idle = [y[3] - x[3] for x, y in zip(a, b)]
    sib = [min(idle[i], idle[i ^ 1]) for i in range(len(idle))]
    return max(range(len(idle)), key=lambda i: (sib[i], idle[i]))
runs = [*tags, "again"]
raw = open(f"{here}/cycles.raw", "a")
for name in names:
    got = {t: [] for t in runs}
    for r in range(rounds):
        cpu = quiet()
        order = runs[r % len(runs):] + runs[:r % len(runs)]
        for t in order: got[t].append(run(tags[0] if t == "again" else t, name, cpu))
        print(name, r, *(f"{t}:{got[t][-1][0]}" for t in runs), file=raw, flush=True)
    # Each against the mean of the first tag's two runs of its round; the median over the rounds.
    def cell(t): return statistics.median(got[t][r][0] / ((got[tags[0]][r][0] + got["again"][r][0]) / 2) - 1 for r in range(rounds))
    noise = statistics.median(abs(got["again"][r][0] / got[tags[0]][r][0] - 1) for r in range(rounds))
    ins = lambda t: got[t][0][1] / got[tags[0]][0][1] - 1
    print(f"{name:26}", " ".join(f"{t} {100*cell(t):+5.1f} ({100*ins(t):+5.1f}i)" for t in tags[1:]), f"noise {100*noise:.1f}", flush=True)
