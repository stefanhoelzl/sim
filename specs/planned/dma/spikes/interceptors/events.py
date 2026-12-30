"""events.py ELF TAG...: user-space events of whole runs, the median of 5, by perf_event_open: raw Zen 4 events."""
import ctypes, os, statistics, struct, subprocess, sys
here = os.path.dirname(os.path.abspath(__file__)); libc = ctypes.CDLL(None, use_errno=True)
raw = lambda e, u=0: (4, e & 0xFF | u << 8 | (e >> 8) << 32)
EVENTS = {"cycles": (0, 0), "instructions": (0, 1), "mispredicts": raw(0xC3), "indirect misp.": raw(0xCA), "decoder redirects": raw(0x91),
    "op cache misses": raw(0x28F, 4), "stlf": raw(0x35), "store-to-load stalls": raw(0x24, 2), "L1D misses": raw(0x60, 0xE8), "loads": raw(0x29, 1)}
def counter(kind, config):
    attr = struct.pack("<IIQQQQQ", kind, 112, config, 0, 0, 0, 1 | 1 << 1 | 1 << 5 | 1 << 6 | 1 << 12).ljust(112, b"\0")
    fd = libc.syscall(298, attr, 0, -1, -1, 0)
    if fd < 0: raise OSError(ctypes.get_errno(), "perf_event_open")
    return fd
elf, tags = sys.argv[1], sys.argv[2:]
print(f"{'':22}" + "".join(f"{t:>14}" for t in tags))
names = list(EVENTS)
for i in range(0, len(names), 2):
    got = {t: [] for t in tags}
    for _ in range(5):
        for t in tags:
            fds = [counter(*EVENTS[n]) for n in names[i:i+2]]
            subprocess.run([f"{here}/bin/{t}", elf, "map"], cwd=f"{here}/w", capture_output=True, check=True, preexec_fn=lambda: os.sched_setaffinity(0, {6}))
            got[t].append([struct.unpack("<Q", os.read(fd, 8))[0] for fd in fds]); [os.close(fd) for fd in fds]
    for k, n in enumerate(names[i:i+2]):
        print(f"{n:22}" + "".join(f"{statistics.median(r[k] for r in got[t]) / 1e6:14.2f}" for t in tags))
