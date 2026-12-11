"""The measuring code of `./x bench-reference` (specs/planned/vectors-and-speed/bench-tools.md): one run of a simulator
alone on its CPUs, timed between the triggers, under the gates of a Monitor, and the machine's part of a key. Every
reference entry's key holds this module's sha256, so it imports only common.py and build.py; a simulator's start is its
adapter's (sims/). The stop protocol: the simulator writes '1', '2', '0', or 'f' to the FIFO `stop` at the triggers
(BKPT #1, #2), its end (BKPT #0), or another stop, and waits for a byte on `go`."""
import collections, contextlib, os, pathlib, re, select, shutil, signal, subprocess, threading, time

import build
from common import BenchError, ROOT, RunFailed, cpuinfo, run, sha256, verdict  # noqa: F401  (run, sha256: the adapters)
from tool import arm_gcc

CORES = 2  # physical cores per run: QEMU's vCPU and main-loop threads, Renode's CPU and time threads
# The run's cores (choose_cpus, the human's, 2026-12-08): the physical cores ranked highest by amd_pstate's preferred-core
#   ranking (cpufreq/amd_pstate_prefcore_ranking), the cores that boost highest; core 0 only if needed; the monitor takes
#   a CPU outside them. Here (Ryzen 7 7840U): CPUs 6 and 10 (ranking 232; then 12: 226, 14: 220, 4: 214, 8: 208,
#   0: 202, 2: 196), where the highest-numbered ones, 12 and 14, were chosen before. Without the ranking files, the
#   highest-numbered cores.
RUN_TIMEOUT, ACK_TIMEOUT, START_TIMEOUT = 600, 30, 120  # seconds
CLEANUP_SIGNALS = {signal.SIGINT, signal.SIGTERM, signal.SIGHUP}
CMDLINE_UNKEYED = ("BOOT_IMAGE", "root", "rootflags", "ostree", "resume")  # name a disk or image, not the machine

# The gates (the human's, 2026-12-07). The evidence: bench/reference/reference.json's probes, each taken over a whole
# window or at its end: sim's quiet runs of 2026-12-07 (330), sim's busy runs of 2026-12-06 (330, commit 977cd1006),
# the competitors' runs of 2026-12-03 (660), and main's file (sim 2026-12-03, 120; competitors 2026-12-01, 240). A
# run's slowdown is its time over the best quiet time of its benchmark (windows of 50 ms or more).
SAMPLE_S = 0.1  # the monitor's period
WINDOW_S = 1.0  # the sliding window of a gate: /proc/stat counts 10 ms ticks, so 1 s of 2 sibling CPUs is 1 % steps
QUIET_S = 5.0  # the pre-check: every window of the last 5 s meets the load gates
# No gate on the other threads (neither the run's CPUs nor their SMT siblings): their load acts through the clock and
#   the siblings, which have gates of their own; the run records it (other_threads_percent). Evidence (2026-12-07,
#   synthetic load on whole other threads, one round): 1 loaded thread changed nothing systematic (-9 to +1 %); with 4,
#   the clock fell to about 4.1 GHz and the siblings got busy, both caught by their gates. Among the recorded sim runs
#   that passed the clock and sibling gates, the slowdown rose by about 1 point from 0 to 6 % of the other threads.
SIBLINGS_LIMIT = 10.0  # % of one CPU, the run's SMT siblings. Quiet sim: p90 4.7, 8 of 294 over 10; busy sim at 10 to
#   25: +9.4 % slower in the median, at 25 to 50: +27 %, quiet sim at 0 to 10: +1.3 %.
CLOCK_SHARE = 0.90  # of the run's CPUs' cpuinfo_max_freq (5134889 kHz here: 4621 MHz; the human's, 2026-12-08). Busy
#   sim at 4000 to 4300 MHz: +18.6 % slower in the median, at 4300 to 4500: +6.5 %. The last paused sim run's window
#   clock: lowest 4525 MHz, median 4716, 5 of 55 windows under 4621. It counts only in a run's window, from the go of
#   the stop '1' to the stop '2': an idle CPU's clock is low (a start waiting for a debugger). It is the share of a
#   simulator that keeps one core busy; CLOCK_SHARES holds it by the cores a simulator keeps busy (its adapter's CORES).
CLOCK_SHARE_2 = 0.80  # of the same (4108 MHz here), for a simulator that keeps two cores busy (Renode), PROPOSED, not
#   yet the human's. Evidence (2026-12-11, quiet, 10 runs each, the gates recording only; the lowest window clock of a
#   run, median and lowest): Renode coremark 4476 and 3630 MHz (1.6 s, 96 degrees C at its end), embench-crc32 4364
#   and 3988 (4.8 s, 99.8 degrees C): none passes 90 %, 15 of 20 pass 80 %. Its window time doesn't follow its clock in
#   that range (crc32 4.69 to 4.88 s at a mean clock of 4290 to 4470 MHz). The second busy core costs about 1 to 2 %
#   of clock against one at equal window length and heat: one-core Unicorn embench-crc32 4305 (5.3 s, 99.5 degrees C),
#   QEMU embench-crc32 4518 (1.6 s, 92); short one-core runs stay high: sim coremark 4823 (0.24 s, 65), embench-crc32
#   4741 (0.45 s, 69).
CLOCK_SHARES = {1: CLOCK_SHARE, 2: CLOCK_SHARE_2}
TEMPERATURE_START = 90.0  # degrees C (k10temp's Tctl), the pre-check only. Quiet sim runs that ended under 90 had
#   4.82 GHz in the median, at 99 or more 4.59 GHz. No temperature stops a run: the chip runs to 100 under a sustained
#   load (238 of 330 quiet sim runs and 631 of 660 competitor runs ended over 95) and holds it by lowering the clock,
#   which CLOCK_SHARE sees.
# Mains power: a run starts only on it, and the monitor stops a run that goes off it (on_mains, any window). Why: sim's
#   5 h run of 2026-12-07 ran on battery, with the EPP balance_power its machine key shows. A machine without a Mains
#   supply (no battery) passes.
PROFILE = "performance"  # the ACPI platform profile of a run (the human's, 2026-12-08): reference.ProfileHold holds it
#   around each run alone (run_adapter's HOLD), not during the pre-check; the monitor stops a run whose own samples read
#   another (a window's watched samples). Without the daemon, the command needs it at once and the pre-check too
#   (Monitor's profile_quiet); a machine without the file passes. Why: the profile sets the EPP and the clock policy,
#   which the machine key records only afterward.


class GateExceeded(RunFailed):
    """A run stopped by a gate, or an attempt whose pre-check did not pass in time."""


class Sample:
    def __init__(self, t, ticks, own, temperature, clock, mains, profile, watched):
        self.t, self.ticks, self.own, self.temperature, self.clock, self.mains, self.profile, self.watched = \
            t, ticks, own, temperature, clock, mains, profile, watched


def probe(cpus):
    """(busy ticks per CPU, this process's own CPU time in ticks, temperature, clock of CPUS, on_mains(),
    platform_profile()) now."""
    own = os.times()
    return (cpu_ticks(), (own.user + own.system) * os.sysconf("SC_CLK_TCK"), temperature(), clock_mhz(cpus),
            on_mains(), platform_profile())


def platform_profile(root=pathlib.Path("/")):
    """ROOT's ACPI platform profile, or None on a machine without one."""
    path = root / "sys/firmware/acpi/platform_profile"
    try:
        return path.read_text().strip()
    except OSError:
        return None


def require_performance(root=pathlib.Path("/")):
    """BenchError unless ROOT's platform profile is PROFILE or absent (after reference.ProfileHold)."""
    if (found := platform_profile(root)) not in (None, PROFILE):
        raise BenchError(f"the platform profile is {found!r}, not {PROFILE!r}")


def on_mains(root=pathlib.Path("/")):
    """Whether a power supply of the type Mains (ROOT's /sys/class/power_supply) is online; None where there is none
    (a machine without a battery)."""
    found = [number(s / "online") for s in (root / "sys/class/power_supply").glob("*")
             if (s / "type").exists() and (s / "type").read_text().strip() == "Mains"]
    return any(f == 1 for f in found) if found else None


class Monitor:
    """Samples the probes every SAMPLE_S on a CPU the runs don't use (start) and applies the gates over WINDOW_S: the
    SMT siblings' busy time of CPUS (and records the other threads', less this process's own, as a share of them), the
    clock of CPUS (in a run's window only: timed) as a share of MAX_MHZ (None: their cpuinfo_max_freq), CLOCK_SHARES
    by the cores the run keeps busy (busy), the temperature.
    While a run is watched, the first gate exceeded is its reason (measure, polling it, kills the run). PROBE, CLOCK,
    SLEEP: stand-ins of probe, time.monotonic, time.sleep."""

    def __init__(self, cpus, max_mhz=None, probe=probe, clock=time.monotonic, sleep=time.sleep, profile_quiet=True):
        self.cpus, self.probe, self.clock, self.sleep = list(cpus), probe, clock, sleep
        self.profile_quiet = profile_quiet  # the pre-check needs PROFILE: none is held for the run
        self.siblings = set().union(*(thread_siblings(c) for c in self.cpus)) - set(self.cpus)
        self.max_mhz = max_mhz or max_clock_mhz(self.cpus)
        if not self.max_mhz:  # the clock gate needs it: no silent run without it
            raise BenchError(f"no cpufreq/cpuinfo_max_freq of the CPUs {self.cpus}: the clock gate has no limit")
        self.samples = collections.deque()
        self.lock = threading.Lock()
        self.stopped = threading.Event()
        self.thread = None
        self.watching, self.deadline, self.reason, self.seen = False, None, None, None
        self.runs = 0  # the watched run of a sample
        self.timing = False  # from the go of the stop '1' (timed) to the end of the watch: the run's clock
        self.busy = 1  # the cores the watched run keeps busy (its adapter's CORES, run_adapter): the clock's share

    def start(self):
        """Pins this process to a CPU outside the runs' cores (the threads it starts follow) and starts sampling."""
        used = self.siblings | set(self.cpus)
        free = sorted(c for c in os.sched_getaffinity(0) if c not in used)
        if not free:
            raise BenchError("no CPU outside the runs' cores for the monitor")
        os.sched_setaffinity(0, {free[0]})
        self.thread = threading.Thread(target=self.loop, name="monitor", daemon=True)
        self.thread.start()

    def close(self):
        self.stopped.set()
        if self.thread:
            self.thread.join()

    def loop(self):
        while not self.stopped.wait(SAMPLE_S):
            self.sample()

    def sample(self):
        """One sample; while a run is watched, its gates applied."""
        timing = self.timing
        s = Sample(self.clock(), *self.probe(self.cpus), watched=None)
        if not (timing and self.timing):  # a probe that began before the go read the idle clock too
            s.clock = None  # before the window (a start, a debugger's wait) a CPU may idle: not the run's clock
        with self.lock:
            s.watched = self.runs if self.watching else None
            self.samples.append(s)
            while self.samples[0].t < s.t - QUIET_S - WINDOW_S - 1:
                self.samples.popleft()
            if s.watched is not None and self.reason is None:
                self.check(s)

    def window(self, end):
        """{"mains" (False where a sample was off mains power), "other_threads_percent", "siblings_percent",
        "temperature", "clock_mhz" (watched samples only, else None)} of the samples within WINDOW_S up to the sample END,
        or None where they span no time."""
        within = [s for s in self.samples if end.t - WINDOW_S - SAMPLE_S / 2 <= s.t <= end.t]
        first, dt = within[0], end.t - within[0].t
        if dt <= 0:
            return None
        hz = os.sysconf("SC_CLK_TCK")

        def share(group, less=0.0):
            return max(0.0, sum(end.ticks[c] - first.ticks[c] for c in group) - less) / hz / dt * 100
        others = set(end.ticks) - set(self.cpus) - self.siblings
        temperatures = [s.temperature for s in within if s.temperature is not None]
        run = end.watched  # in a run, its own samples: the clock from its go, the profile held from just before it
        clocks = [s.clock for s in within[1:] if run is not None and s.watched == run and s.clock is not None]
        mains = [s.mains for s in within if s.mains is not None]
        other = [s.profile for s in within if s.profile not in (None, PROFILE) and (run is None or s.watched == run)]
        return {"mains": all(mains) if mains else None, "profile": other[-1] if other else None,
                "other_threads_percent": share(others, end.own - first.own) / max(1, len(others)),
                "siblings_percent": share(self.siblings),
                "temperature": sum(temperatures) / len(temperatures) if temperatures else None,
                "clock_mhz": sum(clocks) / len(clocks) if clocks else None}

    def exceeded(self, w, run=True):
        """The first gate the window W exceeds, as text, or None; RUN: the run's gates (with the clock, without the
        temperature), else the pre-check's (with the temperature, without the clock)."""
        if w.get("mains") is False:
            return "off mains power"
        if w.get("profile"):
            return f"the platform profile is {w['profile']!r}, not {PROFILE!r}"
        if w["siblings_percent"] > SIBLINGS_LIMIT:
            return f"SMT siblings {w['siblings_percent']:.0f} % over {WINDOW_S:g} s (limit {SIBLINGS_LIMIT:g} %)"
        share = CLOCK_SHARES[self.busy]
        if run and w["clock_mhz"] is not None and w["clock_mhz"] < share * self.max_mhz:
            return (f"clock {w['clock_mhz']:.0f} MHz over {WINDOW_S:g} s (limit {share:.0%} of "
                    f"{self.max_mhz:.0f} MHz, {self.busy} busy {'core' if self.busy == 1 else 'cores'})")
        if not run and w["temperature"] is not None and w["temperature"] > TEMPERATURE_START:
            return f"temperature {w['temperature']:.1f} degrees C (limit {TEMPERATURE_START:g})"
        return None

    def check(self, s):
        """The run's gates at the sample S (the lock held): the first exceeded is the reason; the extremes are seen."""
        if self.deadline is not None and s.t > self.deadline:
            self.reason = "the overall timeout"
        elif w := self.window(s):
            seen = self.seen
            for k, pick in (("other_threads_percent", max), ("siblings_percent", max), ("temperature", max),
                            ("clock_mhz", min)):
                if w[k] is not None:
                    seen[k] = w[k] if seen.get(k) is None else pick(seen[k], w[k])
            self.reason = self.exceeded(w)

    def quiet(self):
        """Why the last QUIET_S are not quiet (mains power and the load gates in every window, the latest temperature
        under TEMPERATURE_START), as text, or None."""
        with self.lock:
            if not self.samples or self.samples[-1].t - self.samples[0].t < QUIET_S + WINDOW_S:
                return f"under {QUIET_S + WINDOW_S:g} s of samples"
            last = self.samples[-1]
            for s in [s for s in self.samples if s.t >= last.t - QUIET_S]:
                w = self.window(s)
                if not self.profile_quiet and w:
                    w["profile"] = None
                if w and (why := self.exceeded({**w, "temperature": None, "clock_mhz": None}, run=False)):
                    return why
            return self.exceeded({"siblings_percent": 0, "clock_mhz": None,
                                  "temperature": last.temperature}, run=False)

    def precheck(self, deadline):
        """The seconds waited until quiet(), without a limit of its own; GateExceeded at DEADLINE (monotonic, None:
        none), with the last reason it was not quiet."""
        start = self.clock()
        while (why := self.quiet()) is not None:
            if deadline is not None and self.clock() >= deadline:
                raise GateExceeded(f"the overall timeout, not quiet: {why}")
            self.sleep(SAMPLE_S)
        return self.clock() - start

    def watch(self, deadline=None):
        """Apply the run's gates from now on; the first exceeded, or DEADLINE (monotonic), is the reason."""
        with self.lock:
            self.watching, self.deadline, self.reason, self.seen = True, deadline, None, {}
            self.runs += 1
            self.timing = False

    def timed(self):
        """The window starts (the go of the stop '1'): the clock gate counts from now to the end of the watch."""
        with self.lock:
            self.timing = True

    def unwatch(self):
        """Ends the watch: (the reason the run was stopped or None, the extremes of its windows)."""
        with self.lock:
            found = self.reason, {k: round(v, 1) for k, v in (self.seen or {}).items()}
            self.watching, self.deadline, self.timing = False, None, False
            return found


def symbol(elf, name):
    found = [p[0] for p in (line.split() for line in run([arm_gcc.path() / "bin/arm-none-eabi-nm", elf]).splitlines())
             if len(p) == 3 and p[2] == name]
    if not found:
        raise BenchError(f"{elf}: no symbol {name}")
    return int(found[0], 16)


def libraries(binary):
    """{name: path} of the shared libraries BINARY links (ldd), the home directory as ~."""
    return {lib.replace(str(pathlib.Path.home()), "~"): lib for lib in re.findall(r"(/\S+) \(0x", run(["ldd", binary]))}


# One run

def read_byte(fd, timeout, alive):
    """One byte from FD within TIMEOUT seconds while ALIVE() holds, else None."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if select.select([fd], [], [], 0.2)[0]:
            return os.read(fd, 1)
        if not alive():
            return None
    return None


def peak_memory(pid, benchmark):
    """The peak resident memory of the process PID in bytes (VmHWM); RunFailed when it is gone or has none."""
    try:
        status = pathlib.Path(f"/proc/{pid}/status").read_text(errors="replace")
    except (FileNotFoundError, ProcessLookupError):
        raise RunFailed(f"{benchmark}: the simulator's process is gone at the stop trigger") from None
    found = re.search(r"^VmHWM:\s+(\d+) kB$", status, re.M)
    if not found or not int(found[1]):
        raise RunFailed(f"{benchmark}: the simulator's process has no peak memory at the stop trigger")
    return int(found[1]) * 1024


def thread_siblings(cpu, root=pathlib.Path("/")):
    text = (root / f"sys/devices/system/cpu/cpu{cpu}/topology/thread_siblings_list").read_text()
    return {x for part in text.strip().split(",") for x in range(int(part.split("-")[0]), int(part.split("-")[-1]) + 1)}


def cpu_ticks():
    """{cpu: busy ticks} of /proc/stat: user, nice, system, irq, softirq, steal."""
    ticks = {}
    for line in pathlib.Path("/proc/stat").read_text().splitlines():
        if m := re.match(r"cpu(\d+) ", line):
            v = [int(x) for x in line.split()[1:]]
            ticks[int(m.group(1))] = v[0] + v[1] + v[2] + v[5] + v[6] + v[7]
    return ticks


def busy(before, after, cpus, wall_s):
    """The busy time over WALL_S, in % of one CPU, of the SMT siblings of CPUS and of the other CPUs."""
    siblings = set().union(*(thread_siblings(c) for c in cpus)) - set(cpus)
    hz = os.sysconf("SC_CLK_TCK")

    def share(group):
        return sum(after[c] - before[c] for c in group) / hz / wall_s * 100
    return {"siblings_percent": share(siblings), "others_percent": share(set(after) - set(cpus) - siblings)}


def number(path):
    """The integer in the file PATH, or None."""
    try:
        return int(pathlib.Path(path).read_text())
    except (OSError, ValueError):
        return None


def temperature():
    """The CPU's hottest sensor in degrees Celsius, or None."""
    found = [number(t) for d in pathlib.Path("/sys/class/hwmon").glob("hwmon*")
             if (d / "name").exists() and (d / "name").read_text().strip() in ("k10temp", "coretemp")
             for t in d.glob("temp*_input")]
    return max((t / 1000 for t in found if t is not None), default=None)


def clock_mhz(cpus):
    """The highest current clock of CPUS in MHz, or None."""
    found = [number(f"/sys/devices/system/cpu/cpu{c}/cpufreq/scaling_cur_freq") for c in cpus]
    return max((f / 1000 for f in found if f is not None), default=None)


def max_clock_mhz(cpus):
    """The highest cpuinfo_max_freq of CPUS in MHz, or None."""
    found = [number(f"/sys/devices/system/cpu/cpu{c}/cpufreq/cpuinfo_max_freq") for c in cpus]
    return max((f / 1000 for f in found if f is not None), default=None)


def kill_groups(procs):
    """SIGKILL the process group of each of PROCS not reaped yet: a reaped one's pid may be another process's now."""
    for p in procs:
        if p.returncode is None:
            try:
                os.killpg(p.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass


def measure(argv, run_dir, *, benchmark, cpus, iterations, gdb=None, env=None, monitor=None, stop_at=None):
    """One run of ARGV in RUN_DIR (emptied first), pinned to CPUS: the wall time from the go of the stop '1' to the stop
    '2', and the peak memory at '2', with the window's translations and marks. GDB: (argv of the simulator's pid, the
    text after which it starts). MONITOR (a started Monitor) watches the run up to the stop '2' and stops it at the
    first gate exceeded or at STOP_AT (monotonic): GateExceeded. RunFailed unless verdict() passes. Returns {"window_s",
    "memory", "load1", "siblings_percent", "others_percent" (over the window), "temperature", "clock_mhz" (at its end),
    "gates" (with MONITOR: the extremes of its windows), "stdout"}."""
    shutil.rmtree(run_dir, ignore_errors=True)
    run_dir.mkdir(parents=True)
    fds = {}
    for name in ("stop", "go"):
        os.mkfifo(run_dir / name)
        fds[name] = os.open(run_dir / name, os.O_RDWR)  # never blocks; the far side may open and close it
    pin = ["taskset", "-c", ",".join(map(str, cpus))]
    procs, stops, times, ticks, result = [], [], {}, {}, {"load1": os.getloadavg()[0]}
    gated = None

    def alive():  # a gate's reason ends the run here, in the thread that also reaps: no kill of a reaped pid
        return not (monitor and monitor.reason) and all(p.poll() is None for p in procs)
    try:
        with open(run_dir / "stdout.txt", "w") as so, open(run_dir / "log.txt", "w") as log:
            def popen(cmd, out, **kw):
                procs.append(subprocess.Popen([*pin, *map(str, cmd)], cwd=run_dir, stdin=subprocess.DEVNULL, stdout=out,
                                              stderr=log, start_new_session=True, **kw))
                return procs[-1]
            proc = popen(argv, so, env=env)  # taskset execs the simulator: its pid is the process's
            if monitor:
                monitor.watch(stop_at)
            if gdb:
                deadline = time.monotonic() + START_TIMEOUT
                while gdb[1] not in (run_dir / "stdout.txt").read_text(errors="replace"):
                    if not alive() or time.monotonic() > deadline:
                        break
                    time.sleep(0.05)
                else:
                    popen(gdb[0](proc.pid), log)
            deadline = time.monotonic() + RUN_TIMEOUT
            while (not gdb or len(procs) > 1) and (not stops or stops[-1] not in "0f"):
                byte = read_byte(fds["stop"], max(0.0, deadline - time.monotonic()), alive)
                at = time.perf_counter()
                if byte is None:
                    break
                stops.append(byte.decode(errors="replace"))
                if stops[-1] == "1":
                    if monitor:
                        monitor.timed()
                    ticks["1"] = cpu_ticks()
                    times["1"] = time.perf_counter()
                elif stops[-1] == "2":
                    times["2"] = at
                    ticks["2"] = cpu_ticks()
                    if monitor:  # a gate at the window's end is a gate, before the peak memory is read
                        monitor.sample()  # the window's end: a run shorter than a sample has one
                        gated = monitor.unwatch()
                        if gated[0]:
                            break
                    result.update(temperature=temperature(), clock_mhz=clock_mhz(cpus),
                                  memory=peak_memory(proc.pid, benchmark))
                os.write(fds["go"], b"g")
            if monitor and gated is None:
                gated = monitor.unwatch()
            try:
                proc.wait(timeout=ACK_TIMEOUT)
            except subprocess.TimeoutExpired:
                pass
    finally:
        blocked = signal.pthread_sigmask(signal.SIG_BLOCK, CLEANUP_SIGNALS)  # no signal until every group is killed
        try:
            if monitor and gated is None:
                gated = monitor.unwatch()
            kill_groups(procs)
            for p in procs:
                p.wait()
            for fd in fds.values():
                os.close(fd)
        finally:
            signal.pthread_sigmask(signal.SIG_SETMASK, blocked)
    if gated and gated[0]:
        raise GateExceeded(f"{benchmark}: {gated[0]}")
    if gdb and len(procs) < 2:
        raise RunFailed(f"{benchmark}: no {gdb[1]!r} within {START_TIMEOUT} s")
    verdict(benchmark, stops, run_dir, iterations)
    window_s = times["2"] - times["1"]
    if gated:
        result["gates"] = gated[1]
    return {**result, "window_s": window_s, **busy(ticks["1"], ticks["2"], cpus, window_s),
            "stdout": (run_dir / "stdout.txt").read_text(errors="replace")}


def run_adapter(adapter, benchmark, out, index, *, cpus, elf_dir, monitor=None, stop_at=None,
                hold=contextlib.nullcontext):
    """One attempt at BENCHMARK on the simulator of ADAPTER (sims/) in OUT/<its name>/<benchmark>: with MONITOR, its
    pre-check, then the run under its gates (the clock gate's share by the ADAPTER's CORES), inside HOLD() (the
    platform profile held for the run alone); then a line. The run's "waited_s" is the pre-check's."""
    waited = monitor.precheck(stop_at) if monitor else 0.0
    if monitor:
        monitor.busy = adapter.CORES  # the clock gate's share
    run_dir = out / adapter.NAME / benchmark
    argv, gdb, env = adapter.command(elf_dir / f"{benchmark}.elf", run_dir, index)
    with hold():
        r = measure(argv, run_dir, benchmark=benchmark, cpus=cpus, iterations=build.BENCH_COREMARK_ITERATIONS, gdb=gdb,
                    env=env, monitor=monitor, stop_at=stop_at)
    print(f"{benchmark} {adapter.NAME}: {r['window_s']:.3f} s", flush=True)
    return {**r, "waited_s": round(waited, 1)}


# The host

def choose_cpus(n=CORES, root=pathlib.Path("/")):
    """The N physical cores this process may use (one CPU each) that amd_pstate ranks highest, the higher-numbered first
    at equal rank (without ranking files: the highest-numbered), core 0 only if needed (ROOT's /sys)."""
    cores = sorted({min(thread_siblings(c, root)) for c in os.sched_getaffinity(0)})
    if len(cores) < n:
        raise BenchError(f"{n} physical cores needed, {len(cores)} available")

    def rank(c):
        return number(root / f"sys/devices/system/cpu/cpu{c}/cpufreq/amd_pstate_prefcore_ranking") or 0
    order = sorted(cores, key=lambda c: (c != 0, rank(c), c), reverse=True)
    return sorted(order[:n])


def machine_key(cpus, root=pathlib.Path("/")):
    """The machine's part of a key from ROOT's /proc and /sys: CPU model, microcode, kernel release and command line
    (without CMDLINE_UNKEYED and rd.*), amd_pstate, each pinned CPU's EPP, boost, SMT, the ACPI platform profile, the
    AC supplies online, the pinned CPUS. A missing file is None."""
    def text(path):
        return path.read_text().strip() if path.exists() else None
    info = cpuinfo(root)
    cpu = root / "sys/devices/system/cpu"
    return {"cpu": info.get("model name"), "microcode": info.get("microcode"),
            "kernel": text(root / "proc/sys/kernel/osrelease"),
            "cmdline": " ".join(p for p in (text(root / "proc/cmdline") or "").split()
                                if p.split("=")[0] not in CMDLINE_UNKEYED and not p.startswith("rd.")),
            "amd_pstate": text(cpu / "amd_pstate/status"),
            "epp": {str(c): text(cpu / f"cpu{c}/cpufreq/energy_performance_preference") for c in cpus},
            "boost": text(cpu / "cpufreq/boost"), "smt": text(cpu / "smt/control"),
            "platform_profile": text(root / "sys/firmware/acpi/platform_profile"),
            "ac_online": [text(s / "online") for s in sorted((root / "sys/class/power_supply").glob("*"))
                          if text(s / "type") == "Mains"], "cpus": list(cpus)}
