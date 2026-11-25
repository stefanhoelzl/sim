"""The measurement every run of the competitor benchmark shares (bench-measurement.md, bench-routine.md): a run, its
self-check, perf, the quiet and clock checks, the calibration, the reference's rounds. Every reference entry's key
holds this module's sha256, so it imports only build.py; a simulator's start is its adapter's (sims/). The stop
protocol: the simulator writes '1', '2', '0', or 'f' to the FIFO `stop` at the triggers (BKPT #1, #2), its end
(BKPT #0), or another stop, and waits for a byte on `go`; at '1' the counters go on, at '2' off (measure)."""
import ast, hashlib, os, pathlib, re, select, shutil, signal, statistics, subprocess, time, tomllib

import build

ROOT = pathlib.Path(__file__).resolve().parents[2]
BIN = pathlib.Path.home() / ".cache/sim-dev/bin"
EXPECTED = ROOT / "bench/firmware/coremark-port/expected.txt"
CRCFINAL = pathlib.Path(__file__).with_name("coremark-crcfinal.toml")
X_FUNCTIONS = ("bench_code", "cargo_env", "prepend")  # x's functions that start the runs: their environment
COREMARK_ITERATIONS = build.BENCH_COREMARK_ITERATIONS
EVENTS = "instructions:u,cycles:u,task-clock"
REFERENCE_ROUNDS = 3
CORES = 2  # physical cores per run: QEMU's vCPU and main-loop threads, Renode's CPU and time threads
QUIET_WINDOW = 0.25  # seconds: the shortest window the quiet checks judge (25 of /proc/stat's 10 ms ticks)
# Measured idle background (600 windows of 0.5 s, 2026-11-25, % of one CPU): means other 30.6, siblings 1.2, foreign
# 8.1; largest 261.7, 38.0, 42.0. The limits: the lead's (QUIET_LIMITS) and the human's after the lead's curve (R68:
# busy other cores lower the turbo clock 5 to 22 %, host cycles at most 4 %).
QUIET_LIMITS = {"siblings": 20.0, "foreign": 25.0}
OTHERS_MAX, CLOCK_DROP = 250.0, 12.0  # --others-max (% of one CPU), --clock-drop (%)
CALIBRATION_AGREE, CALIBRATION_SPAN, CALIBRATION_PAUSE = 0.01, 120, 5  # a hot CPU recovers over about 2 minutes
CALIBRATION_TIMEOUT, COOL_DOWN_TIMEOUT, REFUSAL_ATTEMPTS = 900, 600, 3  # seconds, seconds, runs (the human's)
RUN_TIMEOUT, ACK_TIMEOUT, START_TIMEOUT, COMMAND_TIMEOUT = 600, 30, 120, 120  # seconds
CLEANUP_SIGNALS = {signal.SIGINT, signal.SIGTERM, signal.SIGHUP}
NO_COUNTERS = ("no perf counts instructions:u here: install the host's perf (linux-tools for the running kernel), or "
               "this host has no CPU counters (a VM without a virtual PMU, such as GitHub's hosted runners)")
CMDLINE_UNKEYED = ("BOOT_IMAGE", "root", "rootflags", "ostree", "resume")  # name a disk or image, not the machine


class BenchError(Exception):
    """A failure of the command: its one line."""


class RunFailed(BenchError):
    """A run whose stops, counts, or self-check are wrong."""


def run(cmd, env=None, timeout=COMMAND_TIMEOUT):
    """The stdout of CMD; a failure raises BenchError with its first line."""
    try:
        r = subprocess.run([str(c) for c in cmd], cwd=ROOT, env=env, stdin=subprocess.DEVNULL, capture_output=True,
                           text=True, timeout=timeout)
    except (OSError, subprocess.TimeoutExpired) as e:
        raise BenchError(f"{pathlib.Path(str(cmd[0])).name}: {e}") from None
    if r.returncode:
        first = (r.stderr.strip() or r.stdout.strip() or f"exit {r.returncode}").splitlines()[0]
        raise BenchError(f"{pathlib.Path(str(cmd[0])).name}: {first}")
    return r.stdout


def sha256(path):
    return hashlib.sha256(pathlib.Path(path).read_bytes()).hexdigest()


def symbol(elf, name):
    found = [p[0] for p in (l.split() for l in run([BIN / "arm-none-eabi-nm", elf]).splitlines())
             if len(p) == 3 and p[2] == name]
    if not found:
        raise BenchError(f"{elf}: no symbol {name}")
    return int(found[0], 16)


def libraries(binary):
    """{name: path} of the shared libraries BINARY links (ldd), the home directory as ~."""
    return {lib.replace(str(pathlib.Path.home()), "~"): lib for lib in re.findall(r"(/\S+) \(0x", run(["ldd", binary]))}


# The self-check

def coremark_lines(iterations):
    """expected.txt's lines, crcfinal for ITERATIONS from coremark-crcfinal.toml."""
    lines = [l for l in EXPECTED.read_text().splitlines() if l and not l.startswith("#")]
    if iterations == build.COREMARK_ITERATIONS:
        return lines
    table = tomllib.loads(CRCFINAL.read_text())["iterations"]
    if str(iterations) not in table:
        raise BenchError(f"{CRCFINAL.name} has no crcfinal for {iterations} iterations")
    value = table[str(iterations)]["crcfinal"]
    return [re.sub(r"0x[0-9a-f]+$", value, l) if l.startswith("[0]crcfinal") else l for l in lines]


def verdict(benchmark, stops, counted, r0, output, iterations):
    """RunFailed unless the stops are 1, 2, 0, the instructions counted, r0 = 1, and CoreMark printed its lines in
    order with no other line holding "ERROR"."""
    if stops != ["1", "2", "0"]:
        raise RunFailed(f"{benchmark}: stops {''.join(stops) or 'none'}, not 120")
    if not re.fullmatch(r"[1-9]\d*", counted):
        raise RunFailed(f"{benchmark}: instructions {counted!r}: not counted")
    if r0 != 1:
        raise RunFailed(f"{benchmark}: r0 = {r0}, its verdict failed; its output: {output[-200:]!r}")
    if benchmark == "coremark":
        out, at, want = output.splitlines(), 0, coremark_lines(iterations)
        for line in want:
            if line not in out[at:]:
                raise RunFailed(f"coremark: no line {line!r} in order")
            at = out.index(line, at) + 1
        if extra := [l for l in out if "ERROR" in l and l not in want]:
            raise RunFailed(f"coremark: another ERROR line: {extra[0]!r}")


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


def perf_command(ctl, ack, command):
    """Sends COMMAND to perf and waits for its `ack\\n` (NUL bytes between acks ignored)."""
    os.write(ctl, f"{command}\n".encode())
    line = b""
    while line != b"ack\n":
        byte = read_byte(ack, ACK_TIMEOUT, lambda: True)
        if byte is None or len(line) > 4:
            raise RunFailed(f"perf: no ack of {command}")
        line = line + byte if byte != b"\0" else line


def emulation_tid(pid, name, benchmark):
    """The thread of PID named NAME: the main thread if it has that name, else the only one."""
    found = [int(t.name) for t in pathlib.Path(f"/proc/{pid}/task").iterdir()
             if read(t / "comm").rstrip("\n") == name]
    if pid in found or len(found) == 1:
        return pid if pid in found else found[0]
    raise RunFailed(f"{benchmark}: {len(found)} threads named {name!r} in the simulator")


def read(path):
    """PATH's text; "" when it is gone."""
    try:
        return pathlib.Path(path).read_text(errors="replace")
    except (FileNotFoundError, ProcessLookupError):
        return ""


def thread_counts(text, tid, benchmark):
    """(instructions, cycles, CPU seconds) of the thread TID in `perf stat --per-thread -x,` output TEXT (rows
    `comm-tid,value,unit,event,...`); RunFailed when one isn't counted."""
    row = {}
    for fields in (line.split(",") for line in text.splitlines() if not line.startswith("#")):
        if len(fields) >= 4 and fields[0].rpartition("-")[2] == str(tid):
            row[fields[3].split(":")[0]] = fields[1]
    values = [row.get(e, "") for e in ("instructions", "cycles", "task-clock")]
    if not all(re.fullmatch(r"[0-9.]+", v) for v in values):
        raise RunFailed(f"{benchmark}: thread {tid}: {values}: not counted")
    return int(values[0]), int(values[1]), float(values[2]) / 1e3  # task-clock in ms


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


def quiet(before, after, cpus, wall_s, cpu_s):
    """The quiet checks' values in % of one CPU over WALL_S: the other CPUs', the SMT siblings', and the foreign time
    on CPUS (their busy time minus the simulator's CPU_S)."""
    siblings = set().union(*(thread_siblings(c) for c in cpus)) - set(cpus)
    hz = os.sysconf("SC_CLK_TCK")

    def busy(group):
        return sum(after[c] - before[c] for c in group) / hz / wall_s * 100
    return {"other": busy(set(after) - set(cpus) - siblings), "siblings": busy(siblings),
            "foreign": busy(cpus) - cpu_s / wall_s * 100}


def loud(values, others_max):
    """The quiet checks over their limits, as text."""
    return [f"{n} {values[n]:.1f} % of a CPU (limit {limit})"
            for n, limit in {"other": others_max, **QUIET_LIMITS}.items() if values[n] > limit]


def measure(argv, run_dir, *, benchmark, perf, cpus, iterations, thread, gdb=None, env=None, others_max=None,
            idle_clock_hz=None, clock_drop=CLOCK_DROP):
    """One run of ARGV in RUN_DIR (emptied first), pinned to CPUS, under PERF with the counters off; at the first '1'
    a second perf attaches to count the thread named THREAD apart. Both are enabled at '1' and disabled at '2', each
    acknowledged before the go; the wall time runs from the first ack to the second. GDB: (argv of the simulator's
    pid, the text after which it starts). RunFailed unless verdict() passes. The quiet checks (OTHERS_MAX, QUIET_LIMITS;
    None: none) judge a window of QUIET_WINDOW or more, the clock check the emulation thread's cycles over its
    task-clock against IDLE_CLOCK_HZ (None: none); a failed one is the run's "problem". Returns {"instructions",
    "cpu_s" (all threads), "emu_instructions", "emu_cycles", "emu_cpu_s", "clock_hz", "wall_s", "quiet", "problem",
    "stdout"}."""
    shutil.rmtree(run_dir, ignore_errors=True)
    run_dir.mkdir(parents=True)
    fds = {}
    for name in ("stop", "go", "ctl", "ack", "tctl", "tack"):
        os.mkfifo(run_dir / name)
        fds[name] = os.open(run_dir / name, os.O_RDWR)  # never blocks; the far side may open and close it
    pin = ["taskset", "-c", ",".join(map(str, cpus))]

    def perf_stat(*args, out, ctl):
        return [*pin, *perf, "stat", *args, "-e", EVENTS, "-x,", "-o", str(run_dir / out), "-D", "-1", "--control",
                f"fifo:{run_dir / ctl},{run_dir / ctl.replace('ctl', 'ack')}"]
    procs, stops, acks, ticks, tid = [], [], {}, {}, None

    def popen(cmd, out):
        procs.append(subprocess.Popen(cmd, cwd=run_dir, stdin=subprocess.DEVNULL, stdout=out, stderr=subprocess.STDOUT,
                                      start_new_session=True))
        return procs[-1]
    try:
        with open(run_dir / "stdout.txt", "w") as so, open(run_dir / "log.txt", "w") as log:
            proc = subprocess.Popen([*perf_stat(out="perf.csv", ctl="ctl"), "--", *map(str, argv)], cwd=run_dir,
                                    stdin=subprocess.DEVNULL, stdout=so, stderr=log, env=env, start_new_session=True)
            procs.append(proc)

            def pid():
                return int(pathlib.Path(f"/proc/{proc.pid}/task/{proc.pid}/children").read_text().split()[0])
            if gdb:
                deadline = time.monotonic() + START_TIMEOUT
                while gdb[1] not in (run_dir / "stdout.txt").read_text(errors="replace"):
                    if proc.poll() is not None or time.monotonic() > deadline:
                        raise RunFailed(f"{benchmark}: no {gdb[1]!r} within {START_TIMEOUT} s")
                    time.sleep(0.05)
                popen([*pin, *gdb[0](pid())], log)
            deadline = time.monotonic() + RUN_TIMEOUT
            while not stops or stops[-1] not in "0f":
                byte = read_byte(fds["stop"], max(0.0, deadline - time.monotonic()),
                                 lambda: all(p.poll() is None for p in procs))
                if byte is None:
                    break
                stops.append(byte.decode(errors="replace"))
                if stops[-1] == "1":
                    if tid is None:  # the second perf: attached at the first trigger, outside the window
                        tid = emulation_tid(pid(), thread, benchmark)
                        attached = popen(perf_stat("--per-thread", "-p", str(pid()), out="perf-threads.csv",
                                                   ctl="tctl"), log)
                    perf_command(fds["tctl"], fds["tack"], "enable")
                    ticks.setdefault("1", cpu_ticks())
                    perf_command(fds["ctl"], fds["ack"], "enable")
                    acks.setdefault("1", time.perf_counter())
                elif stops[-1] == "2":
                    perf_command(fds["ctl"], fds["ack"], "disable")
                    acks.setdefault("2", time.perf_counter())
                    ticks.setdefault("2", cpu_ticks())
                    if tid is not None:
                        perf_command(fds["tctl"], fds["tack"], "disable")
                os.write(fds["go"], b"g")
            try:  # then SIGINT makes the attached perf write its counts (it notices the end only about 1 s later)
                proc.wait(timeout=ACK_TIMEOUT)
                if tid is not None:
                    os.killpg(attached.pid, signal.SIGINT)
                    attached.wait(timeout=ACK_TIMEOUT)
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

    def field(text, event):
        return next((l.split(",")[0] for l in text.splitlines() if f",{event}" in l), "")
    perf_out = read(run_dir / "perf.csv")
    r0_bytes = (run_dir / "r0.bin").read_bytes() if (run_dir / "r0.bin").exists() else b""
    verdict(benchmark, stops, field(perf_out, "instructions"), int.from_bytes(r0_bytes, "little")
            if len(r0_bytes) == 4 else None, read(run_dir / "out.bin"), iterations)
    try:
        cpu_s = float(field(perf_out, "task-clock")) / 1e3
    except ValueError:
        raise RunFailed(f"{benchmark}: task-clock not counted") from None
    emu_instructions, emu_cycles, emu_cpu_s = thread_counts(read(run_dir / "perf-threads.csv"), tid, benchmark)
    clock_hz = emu_cycles / emu_cpu_s if emu_cpu_s else 0.0
    wall_s = acks["2"] - acks["1"]
    values = quiet(ticks["1"], ticks["2"], cpus, wall_s, cpu_s) if others_max is not None and wall_s >= QUIET_WINDOW \
        else None
    problem = None
    if values and (bad := loud(values, others_max)):
        problem = f"not quiet: {bad[0]} over {wall_s:.2f} s"
    elif idle_clock_hz and clock_hz < idle_clock_hz * (1 - clock_drop / 100):
        problem = (f"hot: {clock_hz / 1e9:.3f} GHz, more than {clock_drop} % below the idle clock "
                   f"{idle_clock_hz / 1e9:.3f} GHz")
    return {"instructions": int(field(perf_out, "instructions")), "cpu_s": cpu_s, "emu_instructions": emu_instructions,
            "emu_cycles": emu_cycles, "emu_cpu_s": emu_cpu_s, "clock_hz": clock_hz, "wall_s": wall_s,
            "quiet": values, "problem": problem, "stdout": read(run_dir / "stdout.txt")}


def run_adapter(adapter, benchmark, out, index, *, perf, cpus, elf_dir, iterations=COREMARK_ITERATIONS, checks=None):
    """One run of BENCHMARK on the simulator of ADAPTER (sims/) in OUT/<its name>/<benchmark>, after a line."""
    run_dir = out / adapter.NAME / benchmark
    argv, gdb, env = adapter.command(elf_dir / f"{benchmark}.elf", run_dir, index)
    r = measure(argv, run_dir, benchmark=benchmark, perf=perf, cpus=cpus, iterations=iterations, gdb=gdb, env=env,
                thread=adapter.THREAD, **(checks or {}))
    print(f"{out.name} {benchmark} {adapter.NAME}: {r['instructions'] / 1e9:.4f} G instructions "
          f"({r['emu_instructions'] / 1e9:.4f} G emulation thread)", flush=True)
    return r


# The host

def find_perf():
    """(argv, version) of the first perf that counts instructions:u: `perf` on PATH, then the linux-tools ones."""
    for perf in filter(None, [shutil.which("perf"), *sorted(map(str, pathlib.Path("/usr/lib").glob(
            "linux-tools*/perf")), reverse=True)]):
        try:
            r = subprocess.run([perf, "stat", "-e", "instructions:u", "-x,", "--", "true"], capture_output=True,
                               text=True, timeout=COMMAND_TIMEOUT)
            if r.returncode == 0 and re.search(r"^\d+,", r.stderr, re.M):
                return [perf], run([perf, "--version"]).strip()
        except (OSError, subprocess.TimeoutExpired):
            continue
    raise BenchError(NO_COUNTERS)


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
    cpuinfo = dict((k.strip(), v.strip()) for k, v in (l.split(":", 1) for l in (text(root / "proc/cpuinfo") or "")
                                                       .split("\n\n")[0].splitlines() if ":" in l))
    cpu = root / "sys/devices/system/cpu"
    return {"cpu": cpuinfo.get("model name"), "microcode": cpuinfo.get("microcode"),
            "kernel": text(root / "proc/sys/kernel/osrelease"),
            "cmdline": " ".join(p for p in (text(root / "proc/cmdline") or "").split()
                                if p.split("=")[0] not in CMDLINE_UNKEYED and not p.startswith("rd.")),
            "amd_pstate": text(cpu / "amd_pstate/status"),
            "epp": {str(c): text(cpu / f"cpu{c}/cpufreq/energy_performance_preference") for c in cpus},
            "boost": text(cpu / "cpufreq/boost"), "smt": text(cpu / "smt/control"),
            "platform_profile": text(root / "sys/firmware/acpi/platform_profile"),
            "ac_online": [text(s / "online") for s in sorted((root / "sys/class/power_supply").glob("*"))
                          if text(s / "type") == "Mains"], "cpus": list(cpus)}


def core_key(source=None, x=None):
    """The core's part of a key: the sha256 of SOURCE (this module) and of X_FUNCTIONS in X (x's text)."""
    x = (ROOT / "x").read_text() if x is None else x
    found = {n.name: ast.get_source_segment(x, n) for n in ast.parse(x).body if isinstance(n, ast.FunctionDef)}
    if missing := [f for f in X_FUNCTIONS if f not in found]:
        raise BenchError(f"x: no function {missing[0]}")
    source = pathlib.Path(__file__).read_text() if source is None else source
    return {"module": hashlib.sha256(source.encode()).hexdigest(),
            "x": hashlib.sha256("\n".join(found[f] for f in X_FUNCTIONS).encode()).hexdigest()}


# The rounds

def checks_for(simulator, others_max, clock_drop, idle_clock_hz):
    """measure()'s checks: the quiet checks on every run, the clock check on sim's (R68)."""
    return {"others_max": others_max, "idle_clock_hz": idle_clock_hz if simulator == "sim" else None,
            "clock_drop": clock_drop}


def calibrate(clock_run, cpus, others_max, *, timeout=CALIBRATION_TIMEOUT, pause=CALIBRATION_PAUSE,
              span=CALIBRATION_SPAN, now=time.monotonic, sleep=time.sleep, ticks=None):
    """The idle clock: CLOCK_RUN() repeated PAUSE apart until the medians of the thirds of the last SPAN's runs (3 or
    more) agree within CALIBRATION_AGREE and the quiet checks pass over that span (one run's clock scatters by a few %).
    Returns (the span's median clock, {"clocks_hz", "quiet"}); BenchError after TIMEOUT."""
    ticks = ticks or cpu_ticks
    deadline, history, problem = now() + timeout, [], f"under {span} s of runs"
    while True:
        t, before = now(), ticks()
        r = clock_run()
        history.append((t, before, r["clock_hz"], r["cpu_s"]))
        starts = [i for i, h in enumerate(history) if h[0] <= t - span]
        if starts and len(history) - starts[-1] >= 3:
            window = history[starts[-1]:]
            clocks = [h[2] for h in window]
            thirds = [statistics.median(clocks[len(clocks) * k // 3:len(clocks) * (k + 1) // 3]) for k in range(3)]
            values = quiet(window[0][1], ticks(), cpus, now() - window[0][0], sum(h[3] for h in window))
            bad = loud(values, others_max)
            if max(thirds) <= min(thirds) * (1 + CALIBRATION_AGREE) and not bad:
                return statistics.median(clocks), {"clocks_hz": [h[2] for h in history], "quiet": values}
            problem = f"thirds {', '.join(f'{m / 1e9:.3f}' for m in thirds)} GHz{''.join(', ' + b for b in bad)}"
        if now() > deadline:
            raise BenchError(f"the idle clock didn't settle within {timeout} s: {problem}; the machine is busy or hot")
        sleep(pause)


def cool_down(clock_run, idle_clock_hz, clock_drop, *, timeout=COOL_DOWN_TIMEOUT, pause=CALIBRATION_PAUSE):
    """CLOCK_RUN() repeated PAUSE apart until its clock is at most CLOCK_DROP % below IDLE_CLOCK_HZ."""
    deadline = time.monotonic() + timeout
    while (clock := clock_run()["clock_hz"]) < idle_clock_hz * (1 - clock_drop / 100):
        if time.monotonic() + pause > deadline:
            raise BenchError(f"the CPU didn't cool down within {timeout} s: {clock / 1e9:.3f} GHz")
        time.sleep(pause)


def repeated(run_once, cool, name, attempts=REFUSAL_ATTEMPTS):
    """RUN_ONCE()'s result with "repeats": a run that failed a check (its "problem") is dropped and repeated after
    COOL(); BenchError after ATTEMPTS such runs in a row."""
    for repeats in range(attempts):
        if not (r := run_once())["problem"]:
            return {**r, "repeats": repeats}
        if repeats + 1 == attempts:
            raise BenchError(f"{name}: {r['problem']} ({attempts} runs in a row refused)")
        print(f"refused, repeated after a cool-down: {name}: {r['problem']}", flush=True)
        cool()


def rounds(run_one, clock_run, cpus, others_max, clock_drop, entries):
    """The idle clock (calibrate), then ENTRIES [(simulator, benchmark)] over REFERENCE_ROUNDS rounds, each benchmark
    after a cool-down, the simulators' order rotating, a refused run repeated; RUN_ONE(label, simulator, benchmark,
    checks). Returns ({entry: [run]}, the calibration)."""
    idle, calibration = calibrate(clock_run, cpus, others_max)
    print(f"idle clock {idle / 1e9:.3f} GHz", flush=True)
    runs = {e: [] for e in entries}
    for rnd in range(REFERENCE_ROUNDS):
        for b in dict.fromkeys(b for _, b in entries):
            cool_down(clock_run, idle, clock_drop)
            sims = [s for s, eb in entries if eb == b]
            for s in sims[rnd % len(sims):] + sims[:rnd % len(sims)]:
                runs[s, b].append(repeated(lambda: run_one(f"round-{rnd + 1}", s, b, checks_for(
                    s, others_max, clock_drop, idle)), lambda: cool_down(clock_run, idle, clock_drop), f"{b} {s}"))
    return runs, {"idle_clock_hz": idle, **calibration, "others_max": others_max, "clock_drop": clock_drop}
