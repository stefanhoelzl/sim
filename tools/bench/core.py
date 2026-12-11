"""The measuring code of `./x bench-reference` (specs/planned/vectors-and-speed/bench-tools.md): one run of a simulator
alone on its CPUs, timed between the triggers, watched by a Monitor, the gates' check of what it saw, and the machine's
part of a key. Every reference entry's key holds this module's sha256, so it imports only common.py and build.py; a
simulator's start is its adapter's (sims/). The stop protocol: the simulator writes '1', '2', '0', or 'f' to the FIFO
`stop` at the triggers (BKPT #1, #2), its end (BKPT #0), or another stop, and waits for a byte on `go`."""
import collections, contextlib, os, pathlib, re, select, shutil, signal, subprocess, threading, time

import build
from common import BenchError, ROOT, RunFailed, cpuinfo, run, sha256, verdict  # noqa: F401  (run, sha256: the adapters)
from tool import arm_gcc

# The run's cores (choose_cpus, the human's, 2026-12-08 and 2026-12-11): as many physical cores as its simulator has
#   busy threads (its adapter's CORES: Renode 2, the others 1), one SMT thread each, the ones ranked highest by
#   amd_pstate's preferred-core ranking (cpufreq/amd_pstate_prefcore_ranking), the cores that boost highest; core 0 only
#   if needed; the run's siblings are those cores' other threads; the monitor takes a CPU outside the cores of any run.
#   Here (Ryzen 7 7840U): CPU 10 for one core, CPUs 6 and 10 for two (ranking 232; then 12: 226, 14: 220, 4: 214,
#   8: 208, 0: 202, 2: 196), where the highest-numbered ones, 12 and 14, were chosen before. Without the ranking files,
#   the highest-numbered cores.
RUN_TIMEOUT, ACK_TIMEOUT, START_TIMEOUT = 600, 30, 120  # seconds
CLEANUP_SIGNALS = {signal.SIGINT, signal.SIGTERM, signal.SIGHUP}
CMDLINE_UNKEYED = ("BOOT_IMAGE", "root", "rootflags", "ostree", "resume")  # name a disk or image, not the machine

# The gates (the human's, 2026-12-11), from a controlled experiment of 2026-12-11: sim coremark and embench-crc32, QEMU
#   embench-nsichneu, and Renode embench-crc32, 99 runs each: 15 quiet ones, a load of known duty on the run's SMT
#   siblings, loaded other cores, cool, warm, and hot starts, each platform profile; and the 124 real attempts of the
#   attempts log of that day. A run's slowdown is its window time over the median of its workload's quiet runs. The
#   experiment's runs these gates accept are within +7.5 % in nine of ten and +11.2 % at most (QEMU embench-nsichneu,
#   +7.9 % and +11.0 %, within its quiet runs' own spread: +10.1 % and +11.0 %), and the gates accept 119 of the 124
#   real attempts, against 78 under the gates before (specs/planned/vectors-and-speed/data/gates-2026-12-11/:
#   loose_chosen.txt, run with the other threads' limit at 10 %; loose.txt, the grid of limits, whose row of 20 % and
#   15 % gives the same figures).
# No gate stops a run (the human's, 2026-12-11): every run goes to its end, the Monitor and measure record what each
#   gate sees, and check() refuses it afterward with every gate exceeded, so a refused run has its window time too (the
#   attempts log, reference.py). Only the overall timeout cuts a run.
SAMPLE_S = 0.1  # the monitor's period
WINDOW_S = 1.0  # the sliding window of the other threads' gate and the pre-check: /proc/stat counts 10 ms ticks
QUIET_S = 5.0  # the pre-check: every window of the last 5 s meets the load gates
SIBLINGS_LIMIT = 20.0  # % of one CPU: the run's SMT siblings' mean busy share over its window, from the go of the stop
#   '1' to the stop '2' (measure's ticks; the highest 1 s window under 10 % before). Evidence (the experiment): the
#   slowdown follows the mean share, by about 0.3 to 0.4 % a point (Renode about 0.8 at low shares); a share of 20
#   cost +4 to +8 % in the median, 40 cost +9 to +14 %. The desktop's 1 s peaks of 10 to 15 %, which the 1 s limit
#   refused, average 1 to 2 % over a run and cost nothing.
OTHERS_LIMIT = 15.0  # % of those threads: the highest 1 s busy share of the threads the run doesn't use (neither its
#   CPUs nor their siblings), less this process's own (no gate from 2026-12-08 to 2026-12-11). Evidence (the
#   experiment, on two run cores: 12 other threads): quiet runs 2.6 % at most; one busy outside thread about 8 %; two
#   loaded other cores 17.6 to 18.9 %, which cost +2.5 to +12 % in the median; under a limit of 20 % Renode's accepted
#   runs reached +19 % (loose.txt: 10 % and 15 % accept the same runs' figures, 20 % lets slower ones through).
# No clock gate (the human's, 2026-12-11; before, it refused a run whose lowest 1 s clock in the window was under 80 %
#   of cpuinfo_max_freq): a run's time follows its mean clock (in the experiment, time against the mean clock has an
#   exponent of 0.95 to 1.05, about 1.03), so a lower clock is the chip's own heat, not a disturbance: a run
#   over about 1.5 s reaches 95 to 100 degrees C and holds it by lowering the clock. Over the sibling and other
#   threads' gates, a backstop of 80 % of the clock refused nothing more in the experiment, and on the real attempts
#   log the clock gate refused 46 runs needlessly. The run records its lowest 1 s clock and its mean clock, from the go
#   of the stop '1' only.
TEMPERATURE_START = 90.0  # degrees C (k10temp's Tctl), the pre-check only. Quiet sim runs that ended under 90 had
#   4.82 GHz in the median, at 99 or more 4.59 GHz. No temperature refuses a run: the chip runs to 100 under a sustained
#   load (238 of 330 quiet sim runs and 631 of 660 competitor runs ended over 95) and holds it by lowering the clock,
#   which the run's time follows.
# Mains power: a run starts only on it, and check() refuses a run with a sample off it (on_mains). Why: sim's
#   5 h run of 2026-12-07 ran on battery, with the EPP balance_power its machine key shows. A machine without a Mains
#   supply (no battery) passes.
PROFILE = "performance"  # the ACPI platform profile of a run (the human's, 2026-12-08): reference.ProfileHold holds it
#   around each run alone (run_adapter's HOLD), not during the pre-check; check() refuses a run whose own samples read
#   another. Without the daemon, the command needs it at once and the pre-check too
#   (Monitor's profile_quiet); a machine without the file passes. Why: the profile sets the EPP and the clock policy,
#   which the machine key records only afterward.


class GateExceeded(RunFailed):
    """An attempt refused: its pre-check or its profile not in time, or a run the overall timeout cut (RUN: its probes,
    "window_s" None where it was cut before the stop '2'). A run check() refuses is reference.accepted's."""

    def __init__(self, message, run=None):
        super().__init__(message)
        self.run = run


def check(gates, siblings=SIBLINGS_LIMIT, others=OTHERS_LIMIT, profile=PROFILE):
    """{gate: why} of every gate the record GATES of a run (measure's "gates") exceeds, in order: a sample off mains
    power, a sample of another platform profile than PROFILE, the SMT siblings' mean share over the window over
    SIBLINGS % of one CPU, a 1 s window's other threads over OTHERS % of them. Empty: accepted. A value not seen (None
    or absent) passes."""
    over = {}
    if gates.get("mains") is False:
        over["mains"] = "off mains power"
    if other := [p for p in gates.get("profiles") or () if p != profile]:
        over["profile"] = f"the platform profile is {other[0]!r}, not {profile!r}"
    if (share := gates.get("siblings_mean_percent")) is not None and share > siblings:
        over["siblings"] = f"SMT siblings {share:.1f} % over the window (limit {siblings:g} %)"
    if (share := gates.get("other_threads_percent")) is not None and share > others:
        over["others"] = f"other threads {share:.1f} % over {WINDOW_S:g} s (limit {others:g} %)"
    return over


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
    """Samples the probes every SAMPLE_S on a CPU outside the cores of CPUS, every CPU a run may use (start), and sees
    them over windows of WINDOW_S for the run's CPUs (use): their SMT siblings' busy time, the other threads' (less this
    process's own) as a share of them, the clock of the run's CPUs (in a run's window only: timed), the temperature,
    mains power, the platform profile. The pre-check applies the gates (quiet); a watched run's are only recorded
    (unwatch), and the overall timeout alone is its reason to stop (measure, polling it, kills the run). PROBE, CLOCK,
    SLEEP: stand-ins of probe, time.monotonic, time.sleep."""

    def __init__(self, cpus, probe=probe, clock=time.monotonic, sleep=time.sleep, profile_quiet=True):
        self.probe, self.clock, self.sleep = probe, clock, sleep
        self.profile_quiet = profile_quiet  # the pre-check needs PROFILE: none is held for the run
        self.reserved = set(cpus).union(*(thread_siblings(c) for c in cpus))  # the runs' cores: not the monitor's
        self.samples = collections.deque()
        self.lock = threading.Lock()
        self.stopped = threading.Event()
        self.thread = None
        self.watching, self.deadline, self.reason = False, None, None
        self.seen, self.clocks, self.mains, self.profiles, self.go = {}, [], set(), set(), None  # the watched run's
        self.runs = 0  # the watched run of a sample
        self.timing = False  # from the go of the stop '1' (timed) to the end of the watch: the run's clock
        self.use(cpus)

    def use(self, cpus):
        """The next run's CPUS (a subset of the monitor's): its siblings are their cores' other threads, its other
        threads the rest."""
        with self.lock:
            self.cpus = list(cpus)
            self.siblings = set().union(*(thread_siblings(c) for c in self.cpus)) - set(self.cpus)

    def start(self):
        """Pins this process to a CPU outside the runs' cores (the threads it starts follow) and starts sampling."""
        free = sorted(c for c in os.sched_getaffinity(0) if c not in self.reserved)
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
        """One sample; while a run is watched, recorded for it."""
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
                self.observe(s)

    def window(self, end):
        """{"mains" (False where a sample was off mains power), "other_threads_percent", "siblings_percent" (the
        pre-check's), "temperature", "clock_mhz" (watched samples only, else None)} of the samples within WINDOW_S up to
        the sample END, or None where they span no time."""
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

    def exceeded(self, w):
        """The first gate of the pre-check the window W exceeds (mains power, the profile, the siblings and the other
        threads over the run's limits, the temperature), as text, or None."""
        if w.get("mains") is False:
            return "off mains power"
        if w.get("profile"):
            return f"the platform profile is {w['profile']!r}, not {PROFILE!r}"
        if w.get("siblings_percent", 0) > SIBLINGS_LIMIT:
            return f"SMT siblings {w['siblings_percent']:.1f} % over {WINDOW_S:g} s (limit {SIBLINGS_LIMIT:g} %)"
        if w.get("other_threads_percent", 0) > OTHERS_LIMIT:
            return f"other threads {w['other_threads_percent']:.1f} % over {WINDOW_S:g} s (limit {OTHERS_LIMIT:g} %)"
        if w.get("temperature") is not None and w["temperature"] > TEMPERATURE_START:
            return f"temperature {w['temperature']:.1f} degrees C (limit {TEMPERATURE_START:g})"
        return None

    def observe(self, s):
        """The watched run's record at the sample S (the lock held): the extremes of the window up to S, S's clock,
        mains power, and profile; past the deadline, the overall timeout is the reason, and the record ends."""
        if self.deadline is not None and s.t > self.deadline:
            self.reason = "the overall timeout"
            return
        if s.clock is not None:
            self.clocks.append(s.clock)
        self.mains.add(s.mains)
        self.profiles.add(s.profile)
        if w := self.window(s):
            seen = self.seen
            for k, pick in (("other_threads_percent", max), ("temperature", max), ("clock_mhz", min)):
                if w[k] is not None:
                    seen[k] = w[k] if seen.get(k) is None else pick(seen[k], w[k])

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
                if w and (why := self.exceeded({**w, "temperature": None})):
                    return why
            return self.exceeded({"temperature": last.temperature})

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
        """Record a run from now on; past DEADLINE (monotonic), the overall timeout is its reason to stop."""
        with self.lock:
            self.watching, self.deadline, self.reason = True, deadline, None
            self.seen, self.clocks, self.mains, self.profiles, self.go = {}, [], set(), set(), None
            self.runs += 1
            self.timing = False

    def timed(self):
        """The window starts (the go of the stop '1'): the run's clock counts from now to the end of the watch; the
        temperature at the go is the last sample's."""
        with self.lock:
            self.timing = True
            self.go = self.samples[-1].temperature if self.samples else None

    def unwatch(self):
        """Ends the watch: (the overall timeout where it stopped the run, else None; the run's record, which measure
        completes with the siblings' mean share and check() decides on: the highest "other_threads_percent" and
        "temperature", and the lowest "clock_mhz" of its 1 s windows, "clock_mhz_mean" of its window's samples,
        "temperature_go", "mains" (False where a sample was off mains power, None without a Mains supply), the
        "profiles" its samples read)."""
        with self.lock:
            mains = self.mains - {None}
            record = {k: None if v is None else round(v, 1) for k, v in {
                **dict.fromkeys(("clock_mhz", "temperature", "other_threads_percent")), **self.seen,
                "clock_mhz_mean": sum(self.clocks) / len(self.clocks) if self.clocks else None,
                "temperature_go": self.go}.items()}
            found = self.reason, {**record, "mains": False not in mains if mains else None,
                                  "profiles": sorted(self.profiles - {None})}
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
    text after which it starts). MONITOR (a started Monitor) watches the run up to the stop '2' and records it; it
    decides nothing (check does, after the run), but STOP_AT (monotonic), the overall timeout, kills the run:
    GateExceeded with its probes so far ("window_s" None before the stop '2'). RunFailed unless verdict() passes.
    Returns {"window_s", "memory", "load1", "siblings_percent", "others_percent" (over the window), "temperature",
    "clock_mhz" (at its end), "cpus", "gates" (with MONITOR: its record, Monitor.unwatch, with the window's
    "siblings_percent" as "siblings_mean_percent"), "stdout"}."""
    shutil.rmtree(run_dir, ignore_errors=True)
    run_dir.mkdir(parents=True)
    fds = {}
    for name in ("stop", "go"):
        os.mkfifo(run_dir / name)
        fds[name] = os.open(run_dir / name, os.O_RDWR)  # never blocks; the far side may open and close it
    pin = ["taskset", "-c", ",".join(map(str, cpus))]
    procs, stops, times, ticks, result = [], [], {}, {}, {"load1": os.getloadavg()[0], "cpus": list(cpus)}
    gated = None

    def alive():  # the overall timeout ends the run here, in the thread that also reaps: no kill of a reaped pid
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
                    if monitor:
                        monitor.sample()  # the window's end: a run shorter than a sample has one
                        gated = monitor.unwatch()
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
    window_s = times["2"] - times["1"] if {"1", "2"} <= times.keys() else None
    window = busy(ticks["1"], ticks["2"], cpus, window_s) if window_s else {}
    if gated:
        mean = window.get("siblings_percent")  # the sibling gate's: the ticks of the window's own ends
        result["gates"] = {**gated[1], "siblings_mean_percent": None if mean is None else round(mean, 1)}
    if gated and gated[0]:  # the overall timeout
        raise GateExceeded(f"{benchmark}: {gated[0]}", {**result, "window_s": window_s})
    if gdb and len(procs) < 2:
        raise RunFailed(f"{benchmark}: no {gdb[1]!r} within {START_TIMEOUT} s")
    verdict(benchmark, stops, run_dir, iterations)
    return {**result, "window_s": window_s, **window, "stdout": (run_dir / "stdout.txt").read_text(errors="replace")}


def run_adapter(adapter, benchmark, out, index, *, cpus, elf_dir, monitor=None, stop_at=None,
                hold=contextlib.nullcontext):
    """One attempt at BENCHMARK on the simulator of ADAPTER (sims/) in OUT/<its name>/<benchmark>, pinned to the CPUs
    of CPUS {cores: choose_cpus(cores)} for the ADAPTER's CORES, the physical cores of its busy threads: with MONITOR,
    its pre-check for those CPUs, then the run it watches, inside HOLD() (the platform profile held for the run alone).
    The run's "waited_s" is the pre-check's; its line is reference.py's, with the check's verdict."""
    pinned = cpus[adapter.CORES]
    if monitor:
        monitor.use(pinned)
    waited = monitor.precheck(stop_at) if monitor else 0.0
    run_dir = out / adapter.NAME / benchmark
    argv, gdb, env = adapter.command(elf_dir / f"{benchmark}.elf", run_dir, index)
    with hold():
        r = measure(argv, run_dir, benchmark=benchmark, cpus=pinned, iterations=build.BENCH_COREMARK_ITERATIONS,
                    gdb=gdb, env=env, monitor=monitor, stop_at=stop_at)
    return {**r, "waited_s": round(waited, 1)}


# The host

def choose_cpus(n, root=pathlib.Path("/")):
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
