#!/usr/bin/env python3
"""The duet spike (spikes/duet-bench.md): sequential, pair, and all-four runs of sim, QEMU, Renode, and Unicorn.

  duet.py calibrate WORK [--benchmarks B,..]    sizes.json: iterations per simulator and benchmark for TARGET_S
  duet.py run WORK OUT.jsonl --rounds P [--benchmarks B,..] [--designs D,..] [--rivals S,..] [--load N] [--guard]

WORK holds sim-base and sim-f14 (the runners). Each group of simulators waits at the first trigger until all are
there, then all get the go at once; the window ends at each one's second trigger. Wall clock only."""
import argparse, itertools, json, os, pathlib, select, shutil, signal, subprocess, sys, time

ROOT = pathlib.Path(__file__).resolve().parents[5]
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / "tools/bench"))
import build, core  # noqa: E402
from sims import qemu, renode, sim, unicorn  # noqa: E402

TARGET_S = 1.5
ADAPTERS = {"sim": sim, "simb": sim, "f14": sim, "qemu": qemu, "renode": renode, "unicorn": unicorn}
RUNNERS = {"sim": "sim-base", "simb": "sim-base", "f14": "sim-f14"}
RIVALS = ["qemu", "renode", "unicorn"]
PORT = itertools.count(1)
CPUS = core.choose_cpus(4)
ALL = sorted(os.sched_getaffinity(0))
OTHER = sorted(set(ALL) - set().union(*(core.thread_siblings(c) for c in CPUS)))


def elf(work, target, benchmark, size):
    """The ELF of BENCHMARK at SIZE (CoreMark's iterations or Embench's CPU_MHZ) on TARGET."""
    path = work / "elf" / target / f"{benchmark}-{size}.elf"
    if path.exists():
        return path
    path.parent.mkdir(parents=True, exist_ok=True)
    fw = build.FW
    trigger = fw / "targets" / target / "trigger.c"
    common = [fw / "common/startup.c", fw / "common/bench.c", *([trigger] if trigger.exists() else [])]
    tmp = path.with_suffix(".tmp")
    if benchmark == "coremark":
        cm = build.fetch_git("coremark", *build.pin("coremark-git"))
        build.link(tmp, target, [*common, fw / "coremark-port/core_portme.c", *(cm / f for f in build.COREMARK_FILES)],
                   [], [fw / "coremark-port", cm, fw / "common"],
                   [f"-DITERATIONS={size}", f'-DCOMPILER_FLAGS="{" ".join(build.CFLAGS)}"'])
    else:
        em = build.fetch_git("embench-iot", *build.pin("embench-iot-git"))
        kdir = em / "src" / benchmark
        incs = [kdir, em / "support", fw / "common"]
        defs = [f"-DCPU_MHZ={size}", "-DWARMUP_HEAT=1"]
        objdir = path.parent / f"obj-{benchmark}-{size}"
        objs = build.compile_upstream([*sorted(kdir.glob("*.c")), em / "support/beebsc.c"], defs, incs, objdir)
        build.link(tmp, target, [*common, fw / "embench-port/port.c"], objs, incs, defs, ["-lm"])
        shutil.rmtree(objdir)
    tmp.rename(path)
    return path


class Sim:
    """One simulator's run: its process, FIFOs, and times."""

    def __init__(self, work, name, benchmark, size, cpus):
        self.name, self.benchmark, self.size, self.cpus = name, benchmark, size, cpus
        self.adapter, self.procs, self.stops, self.t1 = ADAPTERS[name], [], [], None
        path = elf(work, self.adapter.TARGET, benchmark, size)
        self.dir = work / "run" / name
        shutil.rmtree(self.dir, ignore_errors=True)
        self.dir.mkdir(parents=True)
        argv, self.gdb, self.env = self.adapter.command(path, self.dir, next(PORT))
        self.argv = [work / RUNNERS[name], path] if name in RUNNERS else argv
        self.fds = {}
        for f in ("stop", "go"):
            os.mkfifo(self.dir / f)
            self.fds[f] = os.open(self.dir / f, os.O_RDWR)
        self.log = open(self.dir / "stdout.txt", "wb")

    def popen(self, cpus, argv, out):
        p = subprocess.Popen(["taskset", "-c", ",".join(map(str, cpus)), *map(str, argv)], cwd=self.dir, env=self.env,
                             stdin=subprocess.DEVNULL, stdout=out, stderr=subprocess.STDOUT, start_new_session=True)
        self.procs.append(p)
        return p

    def start(self):
        self.t_launch = time.perf_counter()
        self.proc = self.popen(self.cpus, self.argv, self.log)

    def poll_gdb(self):
        """Starts GDB (off the measured cores) once Renode's server is up."""
        if self.gdb and self.gdb[1] in (self.dir / "stdout.txt").read_text(errors="replace"):
            with open(self.dir / "gdb.txt", "wb") as out:
                self.popen(OTHER, self.gdb[0](self.proc.pid), out)
            self.gdb = None

    def cpu_s(self):
        f = pathlib.Path(f"/proc/{self.proc.pid}/stat").read_text().rpartition(")")[2].split()
        return (int(f[11]) + int(f[12])) / os.sysconf("SC_CLK_TCK")

    def go(self):
        os.write(self.fds["go"], b"g")

    def check(self):
        r0 = (self.dir / "r0.bin").read_bytes() if (self.dir / "r0.bin").exists() else b""
        if self.stops != list("120") or int.from_bytes(r0, "little") != 1:
            raise RuntimeError(f"{self.name} {self.benchmark}: stops {self.stops} r0 {r0}")

    def close(self):
        for p in self.procs:
            try:
                os.killpg(p.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            p.wait()
        for fd in self.fds.values():
            os.close(fd)
        self.log.close()


def read_int(path):
    """PATH's integer, None when unreadable."""
    try:
        return int(pathlib.Path(path).read_text())
    except (OSError, ValueError):
        return None


TEMP = next((p.parent / "temp1_input" for p in pathlib.Path("/sys/class/hwmon").glob("hwmon*/name")
             if p.read_text().strip() == "k10temp"), pathlib.Path("/nonexistent"))


def group(work, specs, timeout=180):
    """One run of SPECS [(name, benchmark, size, cpus)] at the same moment; a dict of results per simulator."""
    sims = []
    try:
        for s in specs:
            sims.append(Sim(work, *s))
        load0 = os.getloadavg()[0]
        for s in sims:
            s.start()
        by_fd = {s.fds["stop"]: s for s in sims}
        deadline, waiting, ended = time.monotonic() + timeout, set(sims), set()
        ticks0 = ticks1 = None
        while len(ended) < len(sims):
            if time.monotonic() > deadline or any(s.proc.poll() not in (None, 0) for s in sims):
                raise RuntimeError("timeout or a dead simulator: " + ", ".join(
                    f"{s.name} {s.stops} {core.read(s.dir / 'stdout.txt')[-200:]!r}" for s in sims))
            for s in sims:
                s.poll_gdb()
            for fd in select.select(list(by_fd), [], [], 0.02 if any(s.gdb for s in sims) else 0.5)[0]:
                now, s = time.perf_counter(), by_fd[fd]
                b = os.read(fd, 1).decode()
                s.stops.append(b)
                if b == "1":
                    s.start_s = now - s.t_launch
                    waiting.discard(s)
                    if not waiting:  # every one is at its first trigger: release all
                        ticks0 = core.cpu_ticks()
                        for x in sims:
                            x.cpu0 = x.cpu_s()
                        for x in sims:
                            x.t0 = time.perf_counter()
                            x.go()
                elif b == "2":
                    s.t1 = now
                    s.window_cpu = s.cpu_s() - s.cpu0
                    s.khz = read_int(f"/sys/devices/system/cpu/cpu{s.cpus[0]}/cpufreq/scaling_cur_freq")
                    if all(x.t1 for x in sims):
                        ticks1 = core.cpu_ticks()
                    s.go()
                else:
                    ended.add(s)
                    s.go()
        for s in sims:
            try:
                s.proc.wait(timeout=20)
            except subprocess.TimeoutExpired:
                pass
            s.check()
        wall_all = max(s.t1 for s in sims) - min(s.t0 for s in sims)
        first_end, hz, out = min(s.t1 for s in sims), os.sysconf("SC_CLK_TCK"), {}
        for s in sims:
            w = s.t1 - s.t0
            sib = set().union(*(core.thread_siblings(c) for c in s.cpus)) - set(s.cpus)
            out[s.name] = {"wall_s": w, "per_iter": w / s.size, "start_s": s.start_s, "size": s.size, "cpus": s.cpus,
                           "cpu_share": s.window_cpu / w, "overlap": (first_end - s.t0) / w,
                           "clock_khz": s.khz, "sibling_busy": sum(ticks1[c] - ticks0[c] for c in sib) / hz / wall_all}
        mine = set().union(*(core.thread_siblings(c) for s in sims for c in s.cpus))
        return {"t": time.time(), "load1": load0, "sims": out, "temp_c": (read_int(TEMP) or 0) / 1000 or None,
                "other_busy": sum(ticks1[c] - ticks0[c] for c in set(ticks0) - mine) / hz / wall_all}
    finally:
        for s in sims:
            s.close()


def machine_load():
    """CPUs busy over 1 s."""
    a = core.cpu_ticks()
    time.sleep(1)
    b = core.cpu_ticks()
    return sum(b[c] - a[c] for c in a) / os.sysconf("SC_CLK_TCK")


def calibrate(work, benchmarks):
    """Sizes so that each window is about TARGET_S, from two runs alone; writes sizes.json."""
    path = work / "sizes.json"
    sizes = json.loads(path.read_text()) if path.exists() else {}
    for b in benchmarks:
        for name in ("sim", "qemu", "renode", "unicorn"):
            if f"{name}/{b}" in sizes:
                continue
            size = 3000 if b == "coremark" else 600
            for _ in range(2):
                w = group(work, [(name, b, size, [CPUS[0]])])["sims"][name]["wall_s"]
                size = max(1, round(size * TARGET_S / w))
            sizes[f"{name}/{b}"] = size
            print(b, name, size, f"{w:.2f}", flush=True)
            path.write_text(json.dumps(sizes, indent=1) + "\n")


def size_of(sizes, name, b):
    return sizes[f"{'sim' if name in RUNNERS else name}/{b}"]


def plan(design, rivals, rnd):
    """The groups (lists of names) of DESIGN in round RND."""
    if design == "seq":
        names = ["sim", "simb", "f14", *rivals]
        k = rnd % len(names)
        return [[n] for n in names[k:] + names[:k]]
    if design == "pair":
        return [["sim", "simb"], ["sim", "f14"], *(["sim", r] for r in rivals)]
    if design == "four":
        left_out = rivals[rnd % len(rivals)]
        return [["sim", *rivals], ["sim", "simb", *(r for r in rivals if r != left_out)]]
    raise ValueError(design)


def run(work, out, rounds, benchmarks, designs, rivals, load, guard):
    sizes = json.loads((work / "sizes.json").read_text())
    burners = [subprocess.Popen(["taskset", "-c", ",".join(map(str, ALL)), "nice", "-n", "10", "sh", "-c",
                                 "while :; do :; done"], stdin=subprocess.DEVNULL, start_new_session=True)
               for _ in range(load)]
    burners += [subprocess.Popen(["taskset", "-c", str(min(core.thread_siblings(c) - {c})), "sh", "-c",
                                  "while :; do :; done"], stdin=subprocess.DEVNULL, start_new_session=True)
                for c in (CPUS[:2] if guard else [])]
    try:
        with open(out, "a") as f:
            print(f"cpus {CPUS}, gdb and the harness on {OTHER}, burners {[p.pid for p in burners]}", flush=True)
            for rnd in range(rounds):
                busy = machine_load()
                print(f"round {rnd} load1 {os.getloadavg()[0]:.1f} busy CPUs {busy:.1f}", flush=True)
                for b in benchmarks:
                    for d, names in [(d, g) for d in designs for g in plan(d, rivals, rnd)]:
                        # the cores rotate round by round: a pair swaps its two, the four rotate through all
                        cpus = CPUS[:max(2, len(names))]
                        specs = [(n, b, size_of(sizes, n, b), [cpus[(i + rnd) % len(cpus)]])
                                 for i, n in enumerate(names)]
                        for attempt in range(3):
                            try:
                                r = group(work, specs)
                                break
                            except RuntimeError as e:
                                print("failed run, repeated:", e, flush=True)
                        else:
                            raise SystemExit("three failures in a row")
                        r.update(design=d, group="+".join(names), benchmark=b, round=rnd, busy=busy, load=load, guard=guard)
                        f.write(json.dumps(r) + "\n")
                        f.flush()
    finally:
        for p in burners:
            try:
                os.killpg(p.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            p.wait()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("cmd", choices=["calibrate", "run"])
    ap.add_argument("work", type=pathlib.Path)
    ap.add_argument("out", nargs="?", type=pathlib.Path)
    ap.add_argument("--rounds", type=int, default=12)
    ap.add_argument("--benchmarks", default="coremark,st,nsichneu,aha-mont64")
    ap.add_argument("--designs", default="seq,pair,four")
    ap.add_argument("--rivals", default=",".join(RIVALS))
    ap.add_argument("--load", type=int, default=0)
    ap.add_argument("--guard", action="store_true", help="a spinner of ours on each SMT sibling of the first two cores")
    a = ap.parse_args()
    os.sched_setaffinity(0, OTHER)
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    bs = a.benchmarks.split(",")
    if a.cmd == "calibrate":
        calibrate(a.work, bs)
    else:
        run(a.work, a.out, a.rounds, bs, a.designs.split(","), a.rivals.split(","), a.load, a.guard)


if __name__ == "__main__":
    main()
