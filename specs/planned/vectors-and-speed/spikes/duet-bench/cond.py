"""The duet spike's condition study: one after another in blocks, cooled or not and protected or not, quiet machine.

  cond.py plan                     the runs and the estimate, no run
  cond.py run WORK OUT.jsonl       two cooling curves, then the rounds (fixed)
  cond.py report OUT.jsonl         the tables

A block is one benchmark, condition, and CPU: us, rival, us, rival, us, rival, us, the rivals' order rotating. A rival's
ratio is its time per iteration over the mean of our runs just before and after it (NEAR). Compared with the plain ratio
to one of our runs of the block (PLAIN, the run at a rotating position, fixed in advance) and to the mean of the four
(MEAN4). A/A: each of our two inner runs over the mean of our neighbours (two runs away), and our last over our first.
Conditions: N neither, P protected, CP cooled and protected (cooled only is cut for time). Cooled: before a run, wait
until k10temp is at most the threshold, at most COOL_MAX s. Protected: a core-scheduling cookie (only same-cookie tasks
may share the core) set in the child before its exec, and `systemd-run --user --scope -p CPUWeight=10000`; children and
threads inherit both. The threshold is the temperature CURVE_AT s into the second curve, after 8 runs, rounded up."""
import ctypes, itertools, json, math, os, pathlib, random, select, signal, statistics as st, subprocess, sys, threading, time
from collections import defaultdict

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).parent))

BENCHMARKS = ["coremark", "st", "nsichneu", "aha-mont64"]
RIVALS = ["qemu", "renode", "unicorn"]
ROUNDS, HALF, COOL_MAX, CURVE_AT, CURVE_S, TIMEOUT, STOP_AFTER = 6, 3, 20, 3, 60, 60, 35 * 60
CONDITIONS = {"N": (False, False), "P": (False, True), "CP": (True, True)}
METHODS = ["NEAR", "PLAIN", "MEAN4"]
SECONDS = {"sim": .90, "qemu": .96, "renode": 3.30, "unicorn": .92}  # out/quiet.jsonl's mean seconds a run
PR_SCHED_CORE, CREATE, PIDTYPE_PID = 62, 1, 0
SCOPE = ["systemd-run", "--user", "--scope", "--quiet", "--collect", "-p", "CPUWeight=10000", "--"]


def plan(rnd, index):
    """[(condition, [seven names])] of one benchmark (INDEX) in round RND, and its CPU's index. Each order of the three
    conditions comes four times; a benchmark sees each rivals' order once per half."""
    k = (rnd + index) % 3
    rivals = RIVALS[k:] + RIVALS[:k]
    names = ["sim"] + [x for r in rivals for x in (r, "sim")]
    order = list(itertools.permutations(CONDITIONS))[((rnd * 4 + index) * 5 + 1) % 6]
    return [(c, names) for c in order], (rnd + index) % 4


def estimate(wait=3.0):
    """(runs, minutes) with a mean wait of WAIT s before a cooled run."""
    runs = [(c, n) for rnd in range(ROUNDS) for i in range(len(BENCHMARKS)) for c, ns in plan(rnd, i)[0] for n in ns]
    seconds = sum(SECONDS[n] + (wait if CONDITIONS[c][0] else 0) for c, n in runs)
    return len(runs), (seconds + 2 * CURVE_S + 15) / 60


def run(work, path):
    import duet
    libc = ctypes.CDLL(None, use_errno=True)

    def cookie():  # in the child, before its exec: a new cookie, inherited by its threads and children
        if libc.prctl(PR_SCHED_CORE, CREATE, 0, PIDTYPE_PID, None):
            raise OSError(ctypes.get_errno(), "PR_SCHED_CORE")

    class Protected(duet.Sim):
        def start(self):
            self.t_launch = time.perf_counter()
            self.proc = subprocess.Popen([*SCOPE, "taskset", "-c", str(self.cpus[0]), *map(str, self.argv)],
                                         cwd=self.dir, env=self.env, stdin=subprocess.DEVNULL, stdout=self.log,
                                         stderr=subprocess.STDOUT, start_new_session=True, preexec_fn=cookie)
            self.procs.append(self.proc)

    def temperature():
        return (duet.read_int(duet.TEMP) or 0) / 1000

    def measure(name, b, size, cpu, protected):
        s = (Protected if protected else duet.Sim)(work, name, b, size, [cpu])
        samples, done = [], threading.Event()

        def sample():  # from the go to the window's end
            while not done.is_set():
                samples.append(duet.read_int(f"/sys/devices/system/cpu/cpu{cpu}/cpufreq/scaling_cur_freq"))
                done.wait(.05)
        sampler, r = threading.Thread(target=sample, daemon=True), {"load1": os.getloadavg()[0]}
        try:
            r["temp_before"] = temperature()
            s.start()
            fd, deadline = s.fds["stop"], time.monotonic() + TIMEOUT
            while "0" not in s.stops and "f" not in s.stops:
                if time.monotonic() > deadline or s.proc.poll() not in (None, 0):
                    raise RuntimeError(f"{name} {b}: stops {s.stops} {duet.core.read(s.dir / 'stdout.txt')[-200:]!r}")
                s.poll_gdb()
                if not select.select([fd], [], [], .02 if s.gdb else .5)[0]:
                    continue
                now = time.perf_counter()
                s.stops.append(os.read(fd, 1).decode())
                if s.stops[-1] == "1":
                    s.start_s = now - s.t_launch
                    r["cgroup"] = pathlib.Path(f"/proc/{s.proc.pid}/cgroup").read_text().strip().rpartition("/")[2]
                    t0, cpu0 = duet.core.cpu_ticks(), s.cpu_s()
                    r["temp_go"] = temperature()
                    s.t0 = time.perf_counter()
                    s.go()
                    sampler.start()
                elif s.stops[-1] == "2":
                    done.set()
                    s.t1 = now
                    t1, own = duet.core.cpu_ticks(), s.cpu_s() - cpu0
                    r["temp_end"] = temperature()
                    s.go()
                else:
                    s.go()
            sampler.join(1)
            try:
                s.proc.wait(timeout=20)
            except subprocess.TimeoutExpired:
                pass
            s.check()
            w, hz = s.t1 - s.t0, os.sysconf("SC_CLK_TCK")
            sib = duet.core.thread_siblings(cpu) - {cpu}
            busy = lambda group: sum(t1[c] - t0[c] for c in group) / hz / w
            r.update(wall_s=w, per_iter=w / size, start_s=s.start_s, cpu=cpu, cpu_share=own / w, sibling_busy=busy(sib),
                     other_busy=busy(set(t0) - sib - {cpu}), clock_khz=[c for c in samples if c])
            return r
        finally:
            done.set()
            s.close()

    os.sched_setaffinity(0, duet.OTHER)
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    table = json.loads((work / "sizes.json").read_text())
    size = {(n, b): duet.size_of(table, n, b) for b in BENCHMARKS for n in ("sim", *RIVALS)}
    for (n, b), v in size.items():
        duet.elf(work, duet.ADAPTERS[n].TARGET, b, v)
    cooled_start = time.monotonic()
    with open(path, "x") as f:
        def put(record):
            f.write(json.dumps(record) + "\n")
            f.flush()

        def curve(label):
            """The temperature every second for CURVE_S after the last run; its points, and the seconds to 85, 75, 65."""
            points, t0 = [], time.perf_counter()
            while (t := time.perf_counter() - t0) < CURVE_S:
                points.append((round(t, 2), temperature()))
                time.sleep(1)
            reach = {c: next((t for t, v in points if v <= c), None) for c in (85, 75, 65)}
            put({"curve": label, "points": points, "reach": reach})
            print(f"curve {label}: {points[0][1]:.0f} C, reach {reach}", flush=True)
            return points

        print(f"cpus {duet.CPUS}, load1 {os.getloadavg()[0]:.1f}, busy CPUs {duet.machine_load():.1f}, "
              f"{temperature():.0f} C", flush=True)
        first = measure("sim", "coremark", size["sim", "coremark"], duet.CPUS[0], False)
        put({"warmup": "one", **first})
        curve("after one run")
        for b in BENCHMARKS * 2:
            put({"warmup": "eight", **measure("sim", b, size["sim", b], duet.CPUS[0], False)})
        points = curve("after eight runs")
        threshold = math.ceil(next(v for t, v in points if t >= CURVE_AT))
        put({"threshold": threshold})
        print(f"threshold {threshold} C", flush=True)
        t_begin = time.monotonic()
        for rnd in range(ROUNDS):
            for i, b in enumerate(BENCHMARKS):
                blocks, c_index = plan(rnd, i)
                for condition, names in blocks:
                    cooled, protected = CONDITIONS[condition]
                    for slot, name in enumerate(names):
                        wait0, hot = time.monotonic(), temperature()
                        while cooled and temperature() > threshold and time.monotonic() - wait0 < COOL_MAX:
                            time.sleep(.1)
                        record = {"condition": condition, "name": name, "slot": slot, "benchmark": b, "round": rnd,
                                  "temp_wait_start": hot, "wait_s": time.monotonic() - wait0}
                        try:
                            record.update(measure(name, b, size[name, b], duet.CPUS[c_index], protected))
                        except (RuntimeError, OSError) as e:
                            record["failed"] = str(e)[:300]
                            print("failed:", name, b, condition, str(e)[:300], flush=True)
                        record["seconds"] = time.monotonic() - wait0
                        put(record)
            minutes = (time.monotonic() - t_begin) / 60
            print(f"round {rnd} done, {minutes:.1f} min, {temperature():.0f} C, load1 {os.getloadavg()[0]:.1f}", flush=True)
            if rnd + 1 < ROUNDS and time.monotonic() - cooled_start > STOP_AFTER:
                print(f"stopped after round {rnd}: over {STOP_AFTER / 60:.0f} minutes", flush=True)
                break


def log_sd(v):
    return st.stdev(math.log(x) for x in v) if len(v) > 1 else float("nan")


def pooled(sds):
    """The root mean square of the SDs: the cells have equal sizes."""
    v = [s for s in sds if s == s]
    return math.sqrt(sum(s * s for s in v) / len(v)) if v else float("nan")


def rounds_needed(sigma, target=.02):
    """Rounds so that the median of per-round ratios is within TARGET of its value 95 % of the time (normal, the
    median's variance pi/2 times the mean's)."""
    return math.ceil((1.96 * math.sqrt(math.pi / 2) * sigma / math.log(1 + target)) ** 2) if sigma == sigma else None


def apart(a, b):
    return (max(a, b) / min(a, b) - 1) * 100


def report(path):
    recs = [json.loads(line) for line in open(path)]
    for r in recs:
        if "curve" in r:
            print(f"curve {r['curve']}: every 5 s {[p[1] for p in r['points'][::5]]}, seconds to 85/75/65 C: {r['reach']}")
        if "threshold" in r:
            print("threshold", r["threshold"], "C")
    runs = [r for r in recs if "condition" in r]
    ok = [r for r in runs if "failed" not in r]
    conds = [c for c in CONDITIONS if any(r["condition"] == c for r in ok)]
    B = defaultdict(dict)  # (condition, benchmark, round): {slot: record}
    for r in ok:
        B[r["condition"], r["benchmark"], r["round"]][r["slot"]] = r
    whole = {k: v for k, v in B.items() if len(v) == 7}
    print(f"runs {len(runs)}, failed {len(runs) - len(ok)}, blocks {len(B)}, whole blocks {len(whole)}")
    R, AA = defaultdict(dict), defaultdict(dict)
    for (c, b, rnd), v in whole.items():
        t = [v[s]["per_iter"] for s in range(7)]
        sims = [t[0], t[2], t[4], t[6]]
        for s in (1, 3, 5):
            n = v[s]["name"]
            R["NEAR", c, n, b][rnd] = t[s] / st.mean((t[s - 1], t[s + 1]))
            R["PLAIN", c, n, b][rnd] = t[s] / sims[(rnd + BENCHMARKS.index(b)) % 4]
            R["MEAN4", c, n, b][rnd] = t[s] / st.mean(sims)
        AA["inner", c, b][rnd] = (t[2] / st.mean((t[0], t[4])), t[4] / st.mean((t[2], t[6])))
        AA["last/first", c, b][rnd] = (t[6] / t[0],)
    cells = [(n, b) for n in RIVALS for b in BENCHMARKS]
    print("\nSD of the log ratio per method and condition, pooled over the 12 rival and benchmark cells (and per rival), %")
    for m in METHODS:
        for c in conds:
            sds = {(n, b): log_sd(list(R[m, c, n, b].values())) for n, b in cells if len(R[m, c, n, b]) > 1}
            df = sum(len(R[m, c, n, b]) - 1 for n, b in sds)
            s = pooled(sds.values())
            print(f"{m:6}{c:3} pooled {s * 100:.2f} (+-{s * 100 / math.sqrt(2 * max(df, 1)):.2f}); "
                  + ", ".join(f"{n} {pooled([x for (q, _), x in sds.items() if q == n]) * 100:.1f}" for n in RIVALS))
    print("\nratio per cell: median (min..max), SD of the logs %, by method")
    for n, b in cells:
        for m in METHODS:
            print(f"{n:8}{b:12}{m:6}", "  ".join(
                f"{c} {st.median(v):.3f} ({min(v):.3f}..{max(v):.3f}) {log_sd(v) * 100:.1f}" for c in conds
                for v in [list(R[m, c, n, b].values())] if v))
    print("\nA/A, the log ratio's root mean square about 0, %, and its 95th percentile and maximum (inner runs over "
          "their neighbours; last over first)")
    for kind in ("inner", "last/first"):
        for c in conds:
            v = [math.log(x) for b in BENCHMARKS for xs in AA[kind, c, b].values() for x in xs]
            if v:
                a = sorted(abs(x) for x in v)
                print(f"{kind:11}{c:3} n={len(v)} rms {math.sqrt(sum(x * x for x in v) / len(v)) * 100:.2f}, median of the "
                      f"ratios {math.exp(st.median(v)):.3f}, 95th {a[math.ceil(.95 * len(a)) - 1] * 100:.1f}, max {a[-1] * 100:.1f}; "
                      + ", ".join(f"{b} {math.sqrt(st.mean(math.log(x) ** 2 for xs in AA[kind, c, b].values() for x in xs)) * 100:.1f}" for b in BENCHMARKS if AA[kind, c, b]))
    print("\nhalves (3 rounds against 3): % apart, mean and worst over the 12 cells, and the rivals' geomeans")
    for m in METHODS:
        for c in conds:
            d, g = [], {}
            for n in RIVALS:
                h = [[st.median([x for k, x in R[m, c, n, b].items() if k // HALF == i]) for b in BENCHMARKS
                      if sum(k // HALF == i for k in R[m, c, n, b]) and any(k // HALF == 1 - i for k in R[m, c, n, b])]
                     for i in (0, 1)]
                d += [apart(x, y) for x, y in zip(*h)]
                if h[0] and len(h[0]) == len(h[1]):
                    g[n] = apart(st.geometric_mean(h[0]), st.geometric_mean(h[1]))
            if d:
                print(f"{m:6}{c:3} mean {st.mean(d):.1f} worst {max(d):.1f}; geomeans apart "
                      + ", ".join(f"{n} {x:.1f}" for n, x in g.items()))
    print("\nlimits: for R rounds of the 6 (every subset of R, without replacement), a run's check passes if each cell's "
          "ratio spread (max/min - 1) and A/A stay under the limit; the limit that lets 95 % of the subsets pass, %, for "
          "one cell (pooled over cells) and for all 12 cells at once; the same for the inner A/A median over the R rounds")
    rng = random.Random(1)
    for m in ("NEAR", "PLAIN"):
        for c in conds:
            rounds = sorted({k for n, b in cells for k in R[m, c, n, b]})
            for R_n in (3, 6):
                if len(rounds) < R_n:
                    continue
                subsets = list(itertools.combinations(rounds, R_n))
                one, fam, aa = [], [], []
                for sub in subsets:
                    sp = []
                    for n, b in cells:
                        v = [R[m, c, n, b][k] for k in sub if k in R[m, c, n, b]]
                        if len(v) == R_n:
                            sp.append((max(v) / min(v) - 1) * 100)
                    one += sp
                    fam.append(max(sp) if sp else 0)
                    for b in BENCHMARKS:
                        x = [y for k in sub for y in AA["inner", c, b].get(k, ())]
                        if x:
                            aa.append(abs(math.log(st.median(x))) * 100)
                q = lambda v: sorted(v)[math.ceil(.95 * len(v)) - 1] if v else float("nan")
                print(f"{m:6}{c:3} R={R_n} subsets {len(subsets)}: a cell {q(one):.1f}, all 12 {q(fam):.1f}, A/A median {q(aa):.1f}")
    print("\nrounds for the median of the per-round ratio to be within 2 % of its value, 95 % of the time (normal; an "
          "extrapolation from 6 rounds; pooled SD per rival)")
    for m in METHODS:
        for c in conds:
            print(f"{m:6}{c:3}", ", ".join(f"{n} {rounds_needed(pooled([log_sd(list(R[m, c, n, b].values())) for b in BENCHMARKS if len(R[m, c, n, b]) > 1]))}" for n in RIVALS))
    print("\nclock (GHz): median and minimum over the window's samples; over the runs; within a run (max - min) / median")
    for c in conds:
        for n in ["sim", *RIVALS]:
            sel = [r for r in ok if r["condition"] == c and r["name"] == n and r["clock_khz"]]
            if sel:
                m = [st.median(r["clock_khz"]) / 1e6 for r in sel]
                lo = [min(r["clock_khz"]) / 1e6 for r in sel]
                w = [(max(r["clock_khz"]) - min(r["clock_khz"])) / st.median(r["clock_khz"]) * 100 for r in sel]
                print(f"{c:3}{n:8} median {st.median(m):.2f} ({min(m):.2f}..{max(m):.2f}), minimum {st.median(lo):.2f} "
                      f"({min(lo):.2f}), within {st.median(w):.0f} %")
    print("\ncondition: temperature before/at go/at end, wait, sibling and other busy, CPU share, seconds a run")
    for c in conds:
        sel = [r for r in ok if r["condition"] == c]
        g = lambda k: st.median(r[k] for r in sel)
        hit = sum(r["wait_s"] >= COOL_MAX - .2 for r in sel)
        print(f"{c:3} {g('temp_before'):.0f}/{g('temp_go'):.0f}/{g('temp_end'):.0f} C, wait {g('wait_s'):.1f} s (max "
              f"{max(r['wait_s'] for r in sel):.0f}, capped {hit} of {len(sel)}), sibling {g('sibling_busy'):.2f} (max "
              f"{max(r['sibling_busy'] for r in sel):.2f}), others {g('other_busy'):.2f}, CPU share {g('cpu_share'):.3f} (min "
              f"{min(r['cpu_share'] for r in sel):.2f}), mean {st.mean(r['seconds'] for r in sel):.2f} s a run")
    print("load1", min(r["load1"] for r in ok), "to", max(r["load1"] for r in ok))
    print("protected runs whose cgroup isn't a run-*.scope:", sum("run-" not in r["cgroup"] for r in ok if CONDITIONS[r["condition"]][1]))
    print("\nfor information: time per iteration (us), median by condition")
    for n in ["sim", *RIVALS]:
        for b in BENCHMARKS:
            print(f"{n:8}{b:12}", "  ".join(f"{c} {st.median(v):.1f} ({min(v):.1f}..{max(v):.1f})" for c in conds
                  for v in [[r["per_iter"] * 1e6 for r in ok if (r["condition"], r["name"], r["benchmark"]) == (c, n, b)]] if v))


if __name__ == "__main__":
    a = sys.argv[1:]
    if a[0] == "plan":
        for rnd in range(ROUNDS):
            print(rnd, [(b, *plan(rnd, i)) for i, b in enumerate(BENCHMARKS)][:1])
        for w in (2, 3, 5, 10, 20):
            print("mean wait", w, "->", "runs %d, minutes %.0f" % estimate(w))
    else:
        {"run": run, "report": report}[a[0]](*map(pathlib.Path, a[1:]))
