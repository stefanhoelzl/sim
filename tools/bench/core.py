"""The measuring code of `./x bench-reference` (specs/planned/vectors-and-speed/bench-tools.md): one run of a simulator
alone on its CPUs, timed between the triggers, with what else the machine did, and the machine's part of a key. Every
reference entry's key holds this module's sha256, so it imports only common.py and build.py; a simulator's start is its
adapter's (sims/). The stop protocol: the simulator writes '1', '2', '0', or 'f' to the FIFO `stop` at the triggers
(BKPT #1, #2), its end (BKPT #0), or another stop, and waits for a byte on `go`."""
import os, pathlib, re, select, shutil, signal, subprocess, time

import build
from common import BenchError, ROOT, RunFailed, cpuinfo, run, sha256, verdict  # noqa: F401  (run, sha256: the adapters)

BIN = pathlib.Path.home() / ".cache/sim-dev/bin"
CORES = 2  # physical cores per run: QEMU's vCPU and main-loop threads, Renode's CPU and time threads
RUN_TIMEOUT, ACK_TIMEOUT, START_TIMEOUT = 600, 30, 120  # seconds
CLEANUP_SIGNALS = {signal.SIGINT, signal.SIGTERM, signal.SIGHUP}
CMDLINE_UNKEYED = ("BOOT_IMAGE", "root", "rootflags", "ostree", "resume")  # name a disk or image, not the machine


def symbol(elf, name):
    found = [p[0] for p in (line.split() for line in run([BIN / "arm-none-eabi-nm", elf]).splitlines())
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


def thread_siblings(cpu):
    text = pathlib.Path(f"/sys/devices/system/cpu/cpu{cpu}/topology/thread_siblings_list").read_text()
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


def measure(argv, run_dir, *, benchmark, cpus, iterations, gdb=None, env=None):
    """One run of ARGV in RUN_DIR (emptied first), pinned to CPUS: the wall time from the go of the stop '1' to the stop
    '2', and the peak memory at '2', with the window's translations and marks. GDB: (argv of the simulator's pid, the
    text after which it starts). RunFailed unless verdict() passes. Returns {"window_s", "memory", "load1",
    "siblings_percent", "others_percent", "temperature", "clock_mhz" (the last three at the window's end), "stdout"}."""
    shutil.rmtree(run_dir, ignore_errors=True)
    run_dir.mkdir(parents=True)
    fds = {}
    for name in ("stop", "go"):
        os.mkfifo(run_dir / name)
        fds[name] = os.open(run_dir / name, os.O_RDWR)  # never blocks; the far side may open and close it
    pin = ["taskset", "-c", ",".join(map(str, cpus))]
    procs, stops, times, ticks, result = [], [], {}, {}, {"load1": os.getloadavg()[0]}
    try:
        with open(run_dir / "stdout.txt", "w") as so, open(run_dir / "log.txt", "w") as log:
            def popen(cmd, out, **kw):
                procs.append(subprocess.Popen([*pin, *map(str, cmd)], cwd=run_dir, stdin=subprocess.DEVNULL, stdout=out,
                                              stderr=log, start_new_session=True, **kw))
                return procs[-1]
            proc = popen(argv, so, env=env)  # taskset execs the simulator: its pid is the process's
            if gdb:
                deadline = time.monotonic() + START_TIMEOUT
                while gdb[1] not in (run_dir / "stdout.txt").read_text(errors="replace"):
                    if proc.poll() is not None or time.monotonic() > deadline:
                        raise RunFailed(f"{benchmark}: no {gdb[1]!r} within {START_TIMEOUT} s")
                    time.sleep(0.05)
                popen(gdb[0](proc.pid), log)
            deadline = time.monotonic() + RUN_TIMEOUT
            while not stops or stops[-1] not in "0f":
                byte = read_byte(fds["stop"], max(0.0, deadline - time.monotonic()),
                                 lambda: all(p.poll() is None for p in procs))
                at = time.perf_counter()
                if byte is None:
                    break
                stops.append(byte.decode(errors="replace"))
                if stops[-1] == "1":
                    ticks["1"] = cpu_ticks()
                    times["1"] = time.perf_counter()
                elif stops[-1] == "2":
                    times["2"] = at
                    ticks["2"] = cpu_ticks()
                    result.update(temperature=temperature(), clock_mhz=clock_mhz(cpus),
                                  memory=peak_memory(proc.pid, benchmark))
                os.write(fds["go"], b"g")
            try:
                proc.wait(timeout=ACK_TIMEOUT)
            except subprocess.TimeoutExpired:
                pass
    finally:
        blocked = signal.pthread_sigmask(signal.SIG_BLOCK, CLEANUP_SIGNALS)  # no signal until every group is killed
        try:
            for p in procs:
                try:
                    os.killpg(p.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                p.wait()
            for fd in fds.values():
                os.close(fd)
        finally:
            signal.pthread_sigmask(signal.SIG_SETMASK, blocked)
    verdict(benchmark, stops, run_dir, iterations)
    window_s = times["2"] - times["1"]
    return {**result, "window_s": window_s, **busy(ticks["1"], ticks["2"], cpus, window_s),
            "stdout": (run_dir / "stdout.txt").read_text(errors="replace")}


def run_adapter(adapter, benchmark, out, index, *, cpus, elf_dir):
    """One run of BENCHMARK on the simulator of ADAPTER (sims/) in OUT/<its name>/<benchmark>, then a line."""
    run_dir = out / adapter.NAME / benchmark
    argv, gdb, env = adapter.command(elf_dir / f"{benchmark}.elf", run_dir, index)
    r = measure(argv, run_dir, benchmark=benchmark, cpus=cpus, iterations=build.BENCH_COREMARK_ITERATIONS, gdb=gdb,
                env=env)
    print(f"{benchmark} {adapter.NAME}: {r['window_s']:.3f} s", flush=True)
    return r


# The host

def choose_cpus(n=CORES):
    """The N highest-numbered physical cores this process may use (one CPU each), core 0 only if needed."""
    cores = sorted({min(thread_siblings(c)) for c in os.sched_getaffinity(0)})
    if len(cores) < n:
        raise BenchError(f"{n} physical cores needed, {len(cores)} available")
    rest = [c for c in cores if c != 0]
    return sorted(rest[-n:] if len(rest) >= n else cores[-n:])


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
