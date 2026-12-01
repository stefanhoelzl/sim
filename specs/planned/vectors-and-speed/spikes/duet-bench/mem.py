"""Peak memory of each simulator on each benchmark, one untimed run each. mem.py WORK OUT.json
At each stop the process waits, so /proc is read there: VmHWM (the peak resident size since its exec), VmSize, and, for
us, the mappings (smaps). The tree is the process and its descendants; GDB isn't in it. ru_maxrss is wait4's, which keeps
as a floor the resident size of what forked the process (this Python)."""
import json, os, pathlib, select, sys, time

import duet

work, out = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
os.sched_setaffinity(0, duet.OTHER)
BENCHMARKS = ["coremark", "st", "nsichneu", "aha-mont64"]


def status(pid):
    d = dict(l.split(":", 1) for l in pathlib.Path(f"/proc/{pid}/status").read_text().splitlines())
    return {k: int(d[k].split()[0]) for k in ("VmHWM", "VmRSS", "VmSize", "VmPeak", "RssAnon", "RssFile", "RssShmem") if k in d}


def tree(pid):
    pids, todo = [], [pid]
    while todo:
        q = todo.pop()
        pids.append(q)
        for t in pathlib.Path(f"/proc/{q}/task").iterdir():
            todo += [int(c) for c in (t / "children").read_text().split()]
    return pids


def mappings(pid):
    """[(name or [anon], size KiB, resident KiB)], the largest resident first, and the largest sizes."""
    rows, cur = [], None
    for line in pathlib.Path(f"/proc/{pid}/smaps").read_text().splitlines():
        f = line.split()
        if "-" in f[0] and not f[0].endswith(":"):
            cur = {"name": " ".join(f[5:]) or "[anon]", "perm": f[1], "size": 0, "rss": 0}
            rows.append(cur)
        elif f[0] in ("Size:", "Rss:"):
            cur["size" if f[0] == "Size:" else "rss"] = int(f[1])
    return rows


res = []
for b in BENCHMARKS:
    for n in ("sim", "qemu", "renode", "unicorn"):
        size = duet.size_of(json.loads((work / "sizes.json").read_text()), n, b)
        s = duet.Sim(work, n, b, size, [duet.CPUS[0]])
        r = {"benchmark": b, "name": n, "stops": {}}
        try:
            s.start()
            deadline = time.monotonic() + 60
            while "0" not in s.stops and "f" not in s.stops:
                if time.monotonic() > deadline or s.proc.poll() not in (None, 0):
                    raise RuntimeError(f"{n} {b}: {s.stops}")
                s.poll_gdb()
                if select.select([s.fds["stop"]], [], [], .02 if s.gdb else .5)[0]:
                    s.stops.append(os.read(s.fds["stop"], 1).decode())
                    pids = tree(s.proc.pid)
                    st = [status(p) for p in pids]
                    r["stops"][s.stops[-1]] = {"processes": len(pids), "main": st[0],
                                               "tree_hwm_sum": sum(x["VmHWM"] for x in st),
                                               "tree_rss_sum": sum(x["VmRSS"] for x in st)}
                    if n == "sim" and s.stops[-1] == "0":
                        r["smaps"] = mappings(s.proc.pid)
                    s.go()
            _, code, ru = os.wait4(s.proc.pid, 0)
            s.proc.returncode = os.waitstatus_to_exitcode(code)
            r["ru_maxrss"] = ru.ru_maxrss
            s.check()
        finally:
            s.close()
        res.append(r)
        e = r["stops"]["0"]
        print(f"{b:12}{n:8} tree {e['processes']} proc, VmHWM sum {e['tree_hwm_sum'] / 1024:.1f} MiB (main {e['main']['VmHWM'] / 1024:.1f}; "
              f"anon {e['main']['RssAnon'] / 1024:.1f}, file {e['main']['RssFile'] / 1024:.1f}, shm {e['main']['RssShmem'] / 1024:.1f}), VmSize "
              f"{e['main']['VmSize'] / 1024:.0f}, ru_maxrss {r['ru_maxrss'] / 1024:.1f}; at first trigger {r['stops']['1']['tree_rss_sum'] / 1024:.1f}", flush=True)
out.write_text(json.dumps(res, indent=1) + "\n")
print("this Python's own peak, the floor of ru_maxrss:", status(os.getpid())["VmHWM"] / 1024)
