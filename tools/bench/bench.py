#!/usr/bin/env python3
"""`./x bench` and `./x bench-reference`: the competitor benchmark
(specs/planned/cortex-m-core/competitor-benchmark.md), measured on a quiet machine (bench-measurement.md), from
legacy's tools/bench/bench.py.

  tools/bench/bench.py [--benchmarks coremark,crc32,...]     our core, against the reference of this machine
  tools/bench/bench.py --reference                           the competitors: bench/reference/<key digest>.json

It runs CoreMark and the 19 Embench kernels of the bench build (tools/bench/build.py --bench) on our core
(crates/sim-model-cortex-m/examples/bench.rs), QEMU, Renode, and Unicorn (tools/bench/unicorn/run.c). Each run is
pinned with `taskset` to physical cores without their SMT siblings and runs under `perf stat -D -1 --control
fifo:ctl,ack` with the counters off. Every simulator stops at the benchmark's triggers (BKPT #1, BKPT #2) and its end
(BKPT #0) and tells this harness through the stop protocol: one byte on the FIFO `stop` of its run directory ('1',
'2', '0', or 'f' for any other stop), then it waits for one byte on the FIFO `go`. At the first '1' the harness finds
the emulation thread by its name (THREADS) and attaches a second perf to the simulator, `perf stat --per-thread -p`,
pinned the same way; it enables the attached perf, then the launching one, and at '2' disables them in the reverse
order, each time waiting for perf's ack before the go. The wall time runs from the launching perf's first ack to its
second. At the end the simulator has written the output buffer to `out.bin` and r0 to `r0.bin`.

A run's measurements: the host instructions (user space) and the CPU time (task-clock) of all its threads (the
launching perf) and of the emulation thread (its row of the attached perf), the wall time, and the emulation thread's
run delay (/proc/<pid>/task/<tid>/schedstat). A run passes only with the stops 1, 2, 0, each once and in that order,
counted instructions in both perfs, r0 = 1 (the benchmark's own verdict), for CoreMark the expected lines
(bench/firmware/coremark-port/expected.txt, its crcfinal for the bench build's iterations from
coremark-crcfinal.toml) and no other line with "ERROR", and, for a window of QUIET_WINDOW or more but the empty
window's, the three quiet checks: the busy time (/proc/stat) of the CPUs outside the run's own and their SMT siblings
(under --others-max), that of the SMT siblings, and the foreign time on the run's own CPUs (their busy time minus the
simulator's CPU time) (under QUIET_LIMITS), each in percent of one CPU over the window. On our core's benchmark
windows, the clock check: the emulation thread's effective clock (its user-mode cycles over its task-clock) at most
--clock-drop percent below the idle clock (a hot CPU runs slower). The competitors get no clock check (this host's
perf counts user-mode cycles only, and Renode's emulation thread spends time in the kernel). A run refused by a quiet
or the clock check is repeated after a cool-down, REFUSAL_ATTEMPTS runs in all, its measurement dropped; every stored
run passed every check and records its "repeats". Any other failed run, or REFUSAL_ATTEMPTS refusals in a row, fails
the command.

The idle clock: --reference first calibrates it (CALIBRATION_BENCHMARK of the gate build on our core, repeated
CALIBRATION_PAUSE apart until the medians of the thirds of the last CALIBRATION_SPAN's runs agree within
CALIBRATION_AGREE and the quiet checks pass over that span) and stores it in the reference; without --reference it
comes from the reference. Before each benchmark both wait for the CPU to cool down: the calibration run is repeated
until its clock passes the clock check (COOL_DOWN_TIMEOUT).

--reference runs the competitors, REFERENCE_ROUNDS rounds, the simulators in an order that rotates from round to
round, and writes their raw measurements with the date and the key (the machine, the tools, the workload, and the
method: the sha256 of this file's text up to MEASUREMENT_END and of the Renode platform) to
bench/reference/<key digest>.json, only when every run passed. Without it the command reads the reference of this
machine's key (none: it fails, naming `./x bench-reference`), runs the canary (QEMU on the reference's shortest checked
benchmark CANARY_RUNS times: its instructions must lie within CANARY_INSTRUCTIONS of the reference's, and its median
wall time within the reference's range widened by CANARY_MARGIN), then our core, one round. The table: per benchmark
and simulator the instructions and CPU time of all threads and of the emulation thread, the run delay, and the
real-time factor (our core's cycles between the triggers at 160 MHz over the run's wall time; for our core also at
the nominal clock, rt_nominal), the competitors' as the median of the
reference's rounds with the spread of the real-time factor ((max - min) / median). Each round also runs the empty
window (empty.elf: the triggers back to back) on each simulator: the cost of the stops, the counter control, and
QEMU's and Renode's trigger handler. The runs' files go to target/bench/<round>/<simulator>/<benchmark>/, the results
to target/bench/results-<UTC time>.json and .txt. A failure is one line on stderr and exit 1.
"""
import argparse, datetime, hashlib, json, os, pathlib, platform, re, select, shutil, signal, statistics, subprocess
import sys, time, tomllib

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))
import build  # noqa: E402

CACHE = pathlib.Path.home() / ".cache" / "sim-dev"
NATIVE, BIN = CACHE / "native", CACHE / "bin"
QEMU, UNICORN_RUNNER = BIN / "qemu-system-arm", NATIVE / "bench-unicorn/run"
OUT = ROOT / "target/bench"
EXPECTED = ROOT / "bench/firmware/coremark-port/expected.txt"
CRCFINAL = HERE / "coremark-crcfinal.toml"
COREMARK_ITERATIONS = build.BENCH_COREMARK_ITERATIONS
BENCHMARKS = ["coremark", *build.EMBENCH_KERNELS]
SIMS = ["ours", "qemu", "renode", "unicorn"]
COMPETITORS = SIMS[1:]
TARGETS = {"ours": "cpu-only", "qemu": "qemu-an505", "renode": "renode-l552", "unicorn": "unicorn"}
# The emulation thread of each simulator, by its name (comm): our runner's main thread, Unicorn's runner, QEMU's vCPU
# thread (named with -name debug-threads=on), Renode's CPU thread (run.resc's machine "bench" and the repl's cpu).
THREADS = {"ours": "bench", "qemu": "CPU 0/TCG", "renode": "bench.cpu[0]", "unicorn": "run"}
EVENTS = "instructions:u,cycles:u,task-clock"
REFERENCE_ROUNDS = 3  # rounds of the competitors; our core's counts repeat exactly, so it runs one
QUIET_WINDOW = 0.25  # seconds: the shortest window the quiet checks judge (25 of /proc/stat's 10 ms ticks)
PROC_STAT = pathlib.Path("/proc/stat")
# The idle background measured on this host, 600 windows of 0.5 s over 5 minutes (2026-11-25), in percent of one CPU
# (one busy CPU is 100): means other CPUs 30.6, siblings 1.2, foreign 8.1; p95 57.9, 4.0, 16.0; the largest 261.7,
# 38.0, 42.0. The siblings' and the foreign time's limits (the lead's):
QUIET_LIMITS = {"siblings": 20.0, "foreign": 25.0}
# Set by the lead's curve, R68 (the human chose them): the defaults of --others-max (the other CPUs' busy time, % of
# one CPU, over a window) and --clock-drop (how far, in %, our core's effective clock may lie below the idle clock).
# Measured (our core's CoreMark speed run on CPU 12, cool-downs between steps): busy other cores barely change host
# cycles (209 to 223 M against 212 to 215 M idle, at most about 4 %, cache-heavy or compute-only alike) but lower the
# turbo clock: 1 core 5 to 6 %, 2 cores 7 %, 4 cores 13 %, 6 cores 22 % (idle 4.41 to 4.47 GHz).
OTHERS_MAX = 250.0
CLOCK_DROP = 12.0
# The table's footnote on what OTHERS_MAX admits.
OTHERS_NOTE = ("The competitors' real-time factor is wall time: at --others-max 250 % other cores' load can lower "
               "the turbo clock by up to about 10 %, so it carries up to about 10 % uncertainty; our core's rt nom is "
               "corrected by its cycles.")
# The idle clock's calibration: our runner on the gate build's CoreMark (tools/bench/build.py, about 0.1 s), its
# emulation thread's cycles over its task-clock, repeated CALIBRATION_PAUSE apart until the medians of the first,
# middle, and last third of the runs of the last CALIBRATION_SPAN (a hot CPU recovers over about 2 minutes, about
# 1 % per 5 s) agree within CALIBRATION_AGREE; the
# cool-down before each benchmark repeats it until it is within the clock check's drop.
CALIBRATION_BENCHMARK = "coremark"
CALIBRATION_AGREE = 0.01
CALIBRATION_SPAN = 120  # seconds
CALIBRATION_TIMEOUT = 900  # seconds, until the idle clock settles
COOL_DOWN_TIMEOUT = 600  # seconds, until a cool-down's run passes the clock check
CALIBRATION_PAUSE = 5  # seconds between the calibration's and the cool-down's runs
REFUSAL_ATTEMPTS = 3  # runs of a benchmark, each after a cool-down, before its refusals abort the command (the human)
CLOCK_HZ = 160_000_000  # our core's clock: the guest time of a window is its cycles at 160 MHz
CORES = 2  # physical cores per run: QEMU's vCPU and main-loop threads, Renode's CPU and time threads
RUN_TIMEOUT = 600  # seconds, of one run
ACK_TIMEOUT = 30  # seconds, of perf's ack and of a simulator's exit after its end
START_TIMEOUT = 120  # seconds, until Renode's GDB server is up
COMMAND_TIMEOUT = 120  # seconds, of the other commands
BUILD_TIMEOUT = 1800  # seconds, of the build of our runner
CLEANUP_SIGNALS = {signal.SIGINT, signal.SIGTERM, signal.SIGHUP}  # held back while a run's processes are killed
EMPTY = "empty"  # the empty window's image: the triggers back to back (bench/firmware/empty-port/)
# Risks of the note: QEMU's host instructions depend on code placement (the spike).
QEMU_PLACEMENT = ("QEMU's host instructions depend on code placement: the same crc32 work cost 4.75 G or 6.81 G "
                  "after a 20-byte shift of the code (spike, 2026-11-25).")
PERF_HINT = "install the host's perf (linux-tools for the running kernel, e.g. linux-tools-$(uname -r))"
RENODE_READY = "GDB server with all CPUs started"
RENODE_REPL = ROOT / "bench/firmware/targets/renode-l552/stm32l552-bench.repl"
GDB_PORT_BASE = 47300  # Renode's GDB server port: this plus the run's index, below 47300 + 1000
# A user and network namespace with only the loopback up; `unshare` and `sh` exec, so Renode keeps their pid.
RENODE_NETNS = ["unshare", "--user", "--map-root-user", "--net", "sh", "-c", 'ip link set lo up && exec "$@"', "sh"]


class BenchError(Exception):
    """A failure of the command: its one line."""


class RunFailed(BenchError):
    """A run whose stops, counts, or self-check are wrong."""


class Refused(RunFailed):
    """A run refused by a quiet check or the clock check: repeated after a cool-down (repeated())."""


# The self-check

def crcfinal(iterations):
    """CoreMark's crcfinal for ITERATIONS, recorded in coremark-crcfinal.toml."""
    table = tomllib.loads(CRCFINAL.read_text())["iterations"]
    if str(iterations) not in table:
        raise BenchError(f"{CRCFINAL.relative_to(ROOT)} has no crcfinal for {iterations} iterations")
    return table[str(iterations)]["crcfinal"]


def coremark_lines(iterations):
    """The lines CoreMark's run prints that decide it: expected.txt's (feature 4's, for its iterations), with crcfinal
    for ITERATIONS."""
    lines = [l for l in EXPECTED.read_text().splitlines() if l and not l.startswith("#")]
    if iterations == build.COREMARK_ITERATIONS:
        return lines
    value = crcfinal(iterations)
    return [re.sub(r"0x[0-9a-f]+$", value, l) if l.startswith("[0]crcfinal") else l for l in lines]


def check_coremark(output, lines):
    """None if OUTPUT holds LINES in order, each a whole line, and no other line with "ERROR"; else the problem."""
    out = output.splitlines()
    at = 0
    for line in lines:
        try:
            at = out.index(line, at) + 1
        except ValueError:
            return f"no line {line!r} in order"
    if extra := [l for l in out if "ERROR" in l and l not in lines]:
        return f"another ERROR line: {extra[0]!r}"
    return None


def verdict(benchmark, stops, counted, r0, output, iterations):
    """Raises RunFailed unless the run passed (the module's docstring)."""
    if stops != ["1", "2", "0"]:
        raise RunFailed(f"{benchmark}: stops {''.join(stops) or 'none'}, not 120 (BKPT #1, #2, #0 once each)")
    if not re.fullmatch(r"\d+", counted) or int(counted) == 0:
        raise RunFailed(f"{benchmark}: instructions {counted!r}: the counters were not counted")
    if r0 != 1:
        raise RunFailed(f"{benchmark}: r0 = {r0}, its verdict failed; its output: {output[-200:]!r}")
    if benchmark == "coremark" and (problem := check_coremark(output, coremark_lines(iterations))):
        raise RunFailed(f"coremark: {problem}")


# One run

def fifo(path):
    """A new FIFO at PATH, opened read-write: the open never blocks, and the far side may open and close it."""
    os.mkfifo(path)
    return os.open(path, os.O_RDWR)


def read_byte(fd, timeout, alive):
    """One byte from FD within TIMEOUT seconds while ALIVE() holds; None when it doesn't or time is up."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if select.select([fd], [], [], 0.2)[0]:
            return os.read(fd, 1)
        if not alive():
            return None
    return None


def perf_command(ctl, ack, command):
    """Sends COMMAND to perf and waits for its ack (`ack\\n`, NUL bytes between acks ignored)."""
    os.write(ctl, f"{command}\n".encode())
    line = b""
    while line != b"ack\n":
        byte = read_byte(ack, ACK_TIMEOUT, lambda: True)
        if byte is None:
            raise RunFailed(f"perf: no ack of {command} within {ACK_TIMEOUT} s")
        line = line + byte if byte != b"\0" else line
        if len(line) > 4:
            raise RunFailed(f"perf: {line!r} for {command}, not ack")


def kill_group(proc):
    """SIGKILL to the process group of PROC (a session of its own, started here), then its exit."""
    try:
        os.killpg(proc.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    proc.wait()


def wait_for(path, text, proc, timeout):
    """Until the file PATH holds TEXT; RunFailed when PROC ends or TIMEOUT passes first."""
    deadline = time.monotonic() + timeout
    while text not in path.read_text(errors="replace"):
        if proc.poll() is not None or time.monotonic() > deadline:
            raise RunFailed(f"no {text!r} in {path} within {timeout} s")
        time.sleep(0.05)


def workload_pid(proc):
    """The pid of the process that perf (PROC, after taskset's exec) started: the simulator."""
    children = pathlib.Path(f"/proc/{proc.pid}/task/{proc.pid}/children").read_text().split()
    if not children:
        raise RunFailed("perf has started no simulator")
    return int(children[0])


def emulation_tid(pid, name, benchmark):
    """The thread of the process PID named NAME (comm): the main thread (tid = PID) if it has that name, else the only
    one; with NAME None the main thread. RunFailed when none or several have it."""
    if name is None:
        return pid
    found = []
    for task in pathlib.Path(f"/proc/{pid}/task").iterdir():
        try:
            if (task / "comm").read_text().rstrip("\n") == name:
                found.append(int(task.name))
        except (FileNotFoundError, ProcessLookupError):
            pass
    if pid in found:
        return pid
    if len(found) == 1:
        return found[0]
    raise RunFailed(f"{benchmark}: no thread named {name!r} in the simulator" if not found else
                    f"{benchmark}: {len(found)} threads named {name!r} in the simulator")


def run_delay_ns(pid, tid):
    """The run delay of the thread TID of PID so far (the second field of its schedstat), in ns."""
    return int(pathlib.Path(f"/proc/{pid}/task/{tid}/schedstat").read_text().split()[1])


def parse_per_thread(text):
    """{tid: {"comm", event: value}} of `perf stat --per-thread -x,` output: rows `comm-tid,value,unit,event,...`, the
    event without its modifier (`:u`); comment and blank lines skipped."""
    rows = {}
    for line in text.splitlines():
        fields = line.split(",")
        comm, _, tid = fields[0].rpartition("-")
        if line.startswith("#") or len(fields) < 4 or not comm or not tid.isdigit():
            continue
        rows.setdefault(int(tid), {"comm": comm})[fields[3].split(":")[0]] = fields[1]
    return rows


def thread_counts(rows, tid, benchmark):
    """(instructions, cycles, CPU seconds) of the thread TID in ROWS (parse_per_thread); RunFailed when it has no row or
    a value isn't counted."""
    row = rows.get(tid)
    if row is None:
        raise RunFailed(f"{benchmark}: the attached perf has no row of thread {tid}")
    instructions, cycles, clock = (row.get(e, "<no row>") for e in ("instructions", "cycles", "task-clock"))
    if not re.fullmatch(r"\d+", instructions) or not re.fullmatch(r"\d+", cycles) \
            or not re.fullmatch(r"[0-9.]+", clock):
        raise RunFailed(f"{benchmark}: thread {row['comm']}-{tid}: instructions {instructions!r}, cycles {cycles!r}, "
                        f"task-clock {clock!r}: not counted")
    return int(instructions), int(cycles), float(clock) / 1e3  # perf reports task-clock in ms


def quiet(before, after, cpus, wall_s, cpu_s):
    """The quiet checks' values, in percent of one CPU over WALL_S, from BEFORE and AFTER (cpu_ticks): the busy time of
    the CPUs outside CPUS and their SMT siblings ("other"), of the siblings ("siblings"), and of CPUS minus the
    simulator's CPU_S ("foreign")."""
    own = set(cpus)
    siblings = set().union(*(thread_siblings(c) for c in cpus)) - own
    hz = os.sysconf("SC_CLK_TCK")

    def busy(group):
        return sum(after[c] - before[c] for c in group) / hz

    return {"other": busy(set(after) - own - siblings) / wall_s * 100, "siblings": busy(siblings) / wall_s * 100,
            "foreign": (busy(own) - cpu_s) / wall_s * 100}


QUIET_NAMES = {"other": "other CPUs busy", "siblings": "SMT siblings busy", "foreign": "foreign time on the run's CPUs"}


def check_quiet(values, benchmark, wall_s, others_max):
    """RunFailed when a value of quiet() is above its limit: OTHERS_MAX for "other", QUIET_LIMITS for the rest."""
    for name, limit in {"other": others_max, **QUIET_LIMITS}.items():
        if values[name] > limit:
            raise Refused(f"{benchmark}: the machine is not quiet: {QUIET_NAMES[name]} {values[name]:.1f} % of a "
                            f"CPU, the limit {limit} %, over the window of {wall_s:.2f} s")


def check_clock(clock_hz, idle_clock_hz, clock_drop, benchmark):
    """RunFailed when CLOCK_HZ, a window's effective clock, lies more than CLOCK_DROP percent below IDLE_CLOCK_HZ."""
    if clock_hz < idle_clock_hz * (1 - clock_drop / 100):
        raise Refused(f"{benchmark}: the CPU is hot: its clock {clock_hz / 1e9:.3f} GHz is "
                        f"{(1 - clock_hz / idle_clock_hz) * 100:.1f} % below the idle clock "
                        f"{idle_clock_hz / 1e9:.3f} GHz, the limit {clock_drop} %")


def read(path):
    return path.read_text(errors="replace") if path.exists() else ""


def end(proc, interrupt):
    """Waits ACK_TIMEOUT for PROC's exit; then, if INTERRUPT, SIGINT to its group and ACK_TIMEOUT more."""
    try:
        proc.wait(timeout=ACK_TIMEOUT)
    except subprocess.TimeoutExpired:
        if not interrupt:
            return
        try:
            os.killpg(proc.pid, signal.SIGINT)
            proc.wait(timeout=ACK_TIMEOUT)
        except (ProcessLookupError, subprocess.TimeoutExpired):
            pass


def measure(argv, run_dir, *, benchmark, perf, cpus, timeout, iterations, gdb=None, env=None, thread=None,
            others_max=None, idle_clock_hz=None, clock_drop=CLOCK_DROP):
    """One run of the simulator ARGV in RUN_DIR (emptied first) under PERF (its argv prefix) on CPUS; GDB: (argv of
    the simulator's pid, ready text of its output) of a debugger started once the simulator prints that text; THREAD:
    the emulation thread's name (None: the main thread). The quiet checks judge a window of QUIET_WINDOW or more, with
    OTHERS_MAX the other CPUs' limit (None: no quiet checks, checks_for() sets it); the clock check judges every window,
    with IDLE_CLOCK_HZ (None: no clock check) and CLOCK_DROP. Returns {"instructions", "cycles", "cpu_s" (all
    threads), "emu_instructions", "emu_cycles", "emu_cpu_s", "clock_hz" (the emulation thread's), "wall_s",
    "run_delay_s", "quiet" (quiet()'s values, None when unchecked), "stdout"}; raises RunFailed."""
    shutil.rmtree(run_dir, ignore_errors=True)
    run_dir.mkdir(parents=True)
    fds = {name: fifo(run_dir / name) for name in ("stop", "go", "ctl", "ack", "tctl", "tack")}
    pin = ["taskset", "-c", ",".join(map(str, cpus))]
    cmd = [*pin, *perf, "stat", "-e", EVENTS, "-x,", "-o", str(run_dir / "perf.csv"), "-D", "-1", "--control",
           f"fifo:{run_dir / 'ctl'},{run_dir / 'ack'}", "--", *map(str, argv)]
    procs, attached, stops, acks, marks, pid, tid = [], [], [], {}, {}, None, None
    try:
        with open(run_dir / "stdout.txt", "w") as so, open(run_dir / "stderr.txt", "w") as se, \
                open(run_dir / "perf-threads.txt", "w") as po:
            proc = subprocess.Popen(cmd, cwd=run_dir, stdin=subprocess.DEVNULL, stdout=so, stderr=se, env=env,
                                    start_new_session=True)
            procs.append(proc)
            if gdb:
                wait_for(run_dir / "stdout.txt", gdb[1], proc, START_TIMEOUT)
                with open(run_dir / "gdb.txt", "w") as gl:
                    procs.append(subprocess.Popen([*pin, *gdb[0](workload_pid(proc))], cwd=run_dir,
                                                  stdin=subprocess.DEVNULL, stdout=gl, stderr=subprocess.STDOUT,
                                                  start_new_session=True))
            deadline = time.monotonic() + timeout
            while not stops or stops[-1] not in "0f":
                byte = read_byte(fds["stop"], max(0.0, deadline - time.monotonic()),
                                 lambda: all(p.poll() is None for p in procs))
                if byte is None:
                    break
                stops.append(byte.decode(errors="replace"))
                if stops[-1] == "1":
                    if not attached:  # the second perf: attached at the first trigger, outside the window
                        pid = workload_pid(proc)
                        tid = emulation_tid(pid, thread, benchmark)
                        attached.append(subprocess.Popen(
                            [*pin, *perf, "stat", "--per-thread", "-p", str(pid), "-e", EVENTS, "-x,", "-o",
                             str(run_dir / "perf-threads.csv"), "-D", "-1", "--control",
                             f"fifo:{run_dir / 'tctl'},{run_dir / 'tack'}"], cwd=run_dir, stdin=subprocess.DEVNULL,
                            stdout=po, stderr=subprocess.STDOUT, start_new_session=True))
                    perf_command(fds["tctl"], fds["tack"], "enable")
                    marks.setdefault("1", (cpu_ticks(), run_delay_ns(pid, tid)))
                    perf_command(fds["ctl"], fds["ack"], "enable")
                    acks.setdefault("1", time.perf_counter())
                elif stops[-1] == "2":
                    perf_command(fds["ctl"], fds["ack"], "disable")
                    acks.setdefault("2", time.perf_counter())
                    if attached:
                        marks.setdefault("2", (cpu_ticks(), run_delay_ns(pid, tid)))
                        perf_command(fds["tctl"], fds["tack"], "disable")
                os.write(fds["go"], b"g")
            end(proc, interrupt=False)
            for p in attached:  # it ends with the simulator; else SIGINT makes it write its counts
                end(p, interrupt=True)
    finally:
        # A signal now waits until every group is killed (on_signal and SIGINT raise in this thread).
        blocked = signal.pthread_sigmask(signal.SIG_BLOCK, CLEANUP_SIGNALS)
        try:
            for p in procs + attached:
                kill_group(p)
            for fd in fds.values():
                os.close(fd)
        finally:
            signal.pthread_sigmask(signal.SIG_SETMASK, blocked)
    perf_out = read(run_dir / "perf.csv")
    counted = next((l.split(",")[0] for l in perf_out.splitlines() if ",instructions" in l), "<no perf output>")
    r0_bytes = (run_dir / "r0.bin").read_bytes() if (run_dir / "r0.bin").exists() else b""
    r0 = int.from_bytes(r0_bytes, "little") if len(r0_bytes) == 4 else None
    verdict(benchmark, stops, counted, r0, read(run_dir / "out.bin"), iterations)
    clock = next((l.split(",")[0] for l in perf_out.splitlines() if ",task-clock" in l), "")
    try:
        cpu_s = float(clock) / 1e3  # perf reports task-clock in ms
    except ValueError:
        raise RunFailed(f"{benchmark}: task-clock {clock!r}: not counted") from None
    cycles = next((l.split(",")[0] for l in perf_out.splitlines() if ",cycles" in l), "")
    if not re.fullmatch(r"\d+", cycles):
        raise RunFailed(f"{benchmark}: cycles {cycles!r}: not counted")
    emu_instructions, emu_cycles, emu_cpu_s = thread_counts(parse_per_thread(read(run_dir / "perf-threads.csv")), tid,
                                                            benchmark)
    clock_hz = emu_cycles / emu_cpu_s if emu_cpu_s else 0.0
    wall_s = acks["2"] - acks["1"]
    checked = others_max is not None and wall_s >= QUIET_WINDOW
    values = quiet(marks["1"][0], marks["2"][0], cpus, wall_s, cpu_s) if checked else None
    if values:
        check_quiet(values, benchmark, wall_s, others_max)
    if idle_clock_hz:
        check_clock(clock_hz, idle_clock_hz, clock_drop, benchmark)
    return {"instructions": int(counted), "cycles": int(cycles), "cpu_s": cpu_s, "emu_instructions": emu_instructions,
            "emu_cycles": emu_cycles, "emu_cpu_s": emu_cpu_s, "clock_hz": clock_hz, "wall_s": wall_s,
            "run_delay_s": (marks["2"][1] - marks["1"][1]) / 1e9, "quiet": values,
            "stdout": read(run_dir / "stdout.txt")}


# The simulators

def run(cmd, cwd=ROOT, env=None, timeout=COMMAND_TIMEOUT):
    """The stdout of CMD; a failure raises BenchError with its first line."""
    try:
        r = subprocess.run([str(c) for c in cmd], cwd=cwd, env=env, stdin=subprocess.DEVNULL, capture_output=True,
                           text=True, timeout=timeout)
    except (OSError, subprocess.TimeoutExpired) as e:
        raise BenchError(f"{pathlib.Path(str(cmd[0])).name}: {e}") from None
    if r.returncode:
        first = (r.stderr.strip() or r.stdout.strip() or f"exit {r.returncode}").splitlines()[0]
        raise BenchError(f"{pathlib.Path(str(cmd[0])).name}: {first}")
    return r.stdout


def symbol(elf, name):
    """The address of the symbol NAME of the ELF; BenchError if it has none."""
    out = run([BIN / "arm-none-eabi-nm", elf])
    found = [int(p[0], 16) for p in (l.split() for l in out.splitlines()) if len(p) == 3 and p[2] == name]
    if not found:
        raise BenchError(f"{elf}: no symbol {name}")
    return found[0]


def renode_files(run_index, elf, run_dir):
    """(argv, gdb) of Renode's run: its monitor script and GDB's command file, written before the run directory is
    emptied, so they live in a directory of their own next to it."""
    port = GDB_PORT_BASE + run_index % 1000
    handler = symbol(elf, "Trigger_Handler") & ~1
    files = run_dir.with_name(run_dir.name + ".renode")
    shutil.rmtree(files, ignore_errors=True)
    files.mkdir(parents=True)
    (files / "run.resc").write_text(f'mach create "bench"\nmachine LoadPlatformDescription @{RENODE_REPL}\n'
                                    f"sysbus LoadELF @{elf}\nemulation SetGlobalAdvanceImmediately true\n"
                                    f"machine StartGdbServer {port}\n")
    # At the handler's breakpoint: the stacked frame, the BKPT at its return address; '1' and '2' go to the harness
    # and the run goes on; at '0' or 'f' the commands end, and the outer `continue` returns to the results.
    (files / "cmds.gdb").write_text(f"""set pagination off
set confirm off
target remote 127.0.0.1:{port}
break *{handler:#x}
commands
silent
set $f = (unsigned int *)$sp
set $i = *(unsigned short *)$f[6]
set $c = ($i & 0xff00) == 0xbe00 && ($i & 0xff) <= 2 ? '0' + ($i & 0xff) : 'f'
if $c == '1' || $c == '2'
eval "shell printf %c >stop; head -c 1 go >/dev/null", $c
continue
end
end
continue
dump binary memory out.bin &bench_out[0] &bench_out[bench_out_len]
dump binary value r0.bin (unsigned int)$f[0]
eval "shell printf %c >stop; head -c 1 go >/dev/null", $c
monitor quit
""")
    renode = renode_dir() / "renode"
    gdb =[str(BIN / "arm-none-eabi-gdb"), "-nx", "-batch", "-x", str(files / "cmds.gdb"), str(elf)]
    # Renode 1.17.0's GDB server listens on every address and takes none to listen on; so Renode runs in a network
    # namespace of its own with only the loopback, and GDB joins it (the process perf starts is Renode's).
    return ([*RENODE_NETNS, renode, "--disable-gui", "-P", "-1", "--plain", "-e", f"include @{files / 'run.resc'}"],
            (lambda pid: ["nsenter", "--target", str(pid), "--user", "--net", "--preserve-credentials", *gdb],
             RENODE_READY))


def renode_dir():
    """Renode's tree: the download renode-portable of env/versions.toml, as `./x tools` installs it."""
    downloads = tomllib.loads((ROOT / "env/versions.toml").read_text())["download"]
    found = [d["version"] for d in downloads if d["name"] == "renode-portable"]
    if not found:
        raise BenchError("env/versions.toml has no download renode-portable")
    return NATIVE / f"renode-{found[0]}"


def sim_command(sim, elf, run_dir, run_index, ours):
    """(argv, gdb, env) of the run of the simulator SIM on ELF."""
    if sim == "ours":
        return [ours, elf], None, None
    if sim == "qemu":
        return [QEMU, "-M", "mps2-an505", "-nographic", "-monitor", "none", "-serial", "null", "-name",
                "debug-threads=on", "-semihosting-config", "enable=on,target=native", "-kernel", elf], None, None
    if sim == "unicorn":
        return [UNICORN_RUNNER, elf, hex(symbol(elf, "bench_out")), hex(symbol(elf, "bench_out_len"))], None, None
    argv, gdb = renode_files(run_index, elf, run_dir)
    return argv, gdb, {**os.environ, "HOME": str(run_dir.with_name(run_dir.name + ".renode"))}


# The host

def find_perf():
    """(argv, version) of the first perf that counts instructions:u here: `perf` on PATH, then the linux-tools ones."""
    candidates = [shutil.which("perf"), *sorted(map(str, pathlib.Path("/usr/lib").glob("linux-tools*/perf")),
                                                reverse=True)]
    for perf in filter(None, candidates):
        try:
            r = subprocess.run([perf, "stat", "-e", "instructions:u", "-x,", "--", "true"], capture_output=True,
                               text=True, timeout=COMMAND_TIMEOUT)
            if r.returncode == 0 and re.search(r"^\d+,", r.stderr, re.M):
                return [perf], run([perf, "--version"]).strip()
        except (OSError, subprocess.TimeoutExpired):
            continue
    raise BenchError(f"no perf that counts instructions:u; {PERF_HINT}")


def physical_cores():
    """One CPU per physical core (its lowest-numbered thread), of the CPUs this process may use."""
    return sorted({min(thread_siblings(cpu)) for cpu in os.sched_getaffinity(0)})


def thread_siblings(cpu):
    """The CPUs of CPU's physical core, CPU among them."""
    text = pathlib.Path(f"/sys/devices/system/cpu/cpu{cpu}/topology/thread_siblings_list").read_text()
    return {x for part in text.strip().split(",") for x in range(int(part.split("-")[0]), int(part.split("-")[-1]) + 1)}


def cpu_ticks(path=None):
    """{cpu: busy ticks} of PATH (PROC_STAT): user, nice, system, irq, softirq, and steal (not idle or iowait)."""
    ticks = {}
    for line in (path or PROC_STAT).read_text().splitlines():
        if m := re.match(r"cpu(\d+) ", line):
            v = [int(x) for x in line.split()[1:]]
            ticks[int(m.group(1))] = v[0] + v[1] + v[2] + v[5] + v[6] + v[7]
    return ticks


def choose_cpus(n=CORES):
    """The N highest-numbered physical cores, core 0 (the host's housekeeping) only if needed."""
    cores = physical_cores()
    if len(cores) < n:
        raise BenchError(f"{n} physical cores needed, {len(cores)} available")
    rest = [c for c in cores if c != 0]
    return sorted(rest[-n:] if len(rest) >= n else cores[-n:])


def host_cpu():
    text = pathlib.Path("/proc/cpuinfo").read_text()
    return next((l.split(":", 1)[1].strip() for l in text.splitlines() if l.startswith("model name")),
                platform.machine())


# The rounds

def run_sim(sim, benchmark, out, index, *, perf, cpus, elf_dir, ours, iterations=COREMARK_ITERATIONS, checks=None):
    """One run of BENCHMARK (of ELF_DIR) on SIM in OUT/<sim>/<benchmark>, the run's INDEX setting Renode's GDB port,
    CHECKS measure()'s others_max, idle_clock_hz, and clock_drop; its measure() result, after a line on stdout."""
    run_dir = out / sim / benchmark
    argv, gdb, env = sim_command(sim, elf_dir / f"{benchmark}.elf", run_dir, index, ours)
    r = measure(argv, run_dir, benchmark=benchmark, perf=perf, cpus=cpus, timeout=RUN_TIMEOUT, iterations=iterations,
                gdb=gdb, env=env, thread=THREADS[sim], **(checks or {}))
    print(f"{out.name} {benchmark} {sim}: {r['instructions'] / 1e9:.4f} G instructions "
          f"({r['emu_instructions'] / 1e9:.4f} G {THREADS[sim]}), {r['wall_s']:.4f} s wall, {r['cpu_s']:.4f} s CPU "
          f"({r['emu_cpu_s']:.4f} s), {r['run_delay_s'] * 1e3:.1f} ms run delay, {r['clock_hz'] / 1e9:.3f} GHz",
          flush=True)
    return r


def checks_for(sim, benchmark, others_max, clock_drop, idle_clock_hz):
    """measure()'s checks of a run of BENCHMARK on SIM: the quiet checks on every window but the empty one's, the clock
    check (IDLE_CLOCK_HZ, CLOCK_DROP) on our core's benchmark windows only (user-mode cycles, R68)."""
    return {"others_max": None if benchmark == EMPTY else others_max,
            "idle_clock_hz": idle_clock_hz if sim == "ours" and benchmark != EMPTY else None, "clock_drop": clock_drop}


def calibrate(clock_run, cpus, others_max, *, timeout=CALIBRATION_TIMEOUT, pause=CALIBRATION_PAUSE,
              span=CALIBRATION_SPAN, now=time.monotonic, sleep=time.sleep, ticks=cpu_ticks):
    """The idle clock: CLOCK_RUN() (a calibration run's measure() result) repeated, PAUSE seconds apart, until the
    medians of the first, middle, and last third of the runs of the last SPAN seconds (at least 3 runs) agree within
    CALIBRATION_AGREE and the quiet checks (OTHERS_MAX, QUIET_LIMITS, on CPUS) pass over that span. A single run's
    clock scatters by a few percent on an idle machine (4.67 to 4.89 GHz, 2026-11-25), so the thirds' medians judge
    the trend. Returns (the span's median clock, {"clocks_hz": every clock, "quiet": the span's quiet values});
    BenchError when that takes over TIMEOUT."""
    deadline = now() + timeout
    history = []  # (time before the run, its ticks, its clock, its CPU seconds)
    while True:
        t, before = now(), ticks()
        r = clock_run()
        history.append((t, before, r["clock_hz"], r["cpu_s"]))
        starts = [i for i, h in enumerate(history) if h[0] <= t - span]
        problem = f"under {span} s of runs"
        if starts and len(history) - starts[-1] >= 3:
            window = history[starts[-1]:]
            clocks = [h[2] for h in window]
            thirds = [statistics.median(clocks[len(clocks) * k // 3:len(clocks) * (k + 1) // 3]) for k in range(3)]
            values = quiet(window[0][1], ticks(), cpus, now() - window[0][0], sum(h[3] for h in window))
            loud = [n for n, limit in {"other": others_max, **QUIET_LIMITS}.items() if values[n] > limit]
            if max(thirds) <= min(thirds) * (1 + CALIBRATION_AGREE) and not loud:
                return statistics.median(clocks), {"clocks_hz": [h[2] for h in history], "quiet": values}
            problem = (f"the medians of the last {span} s's thirds "
                       + ", ".join(f"{m / 1e9:.3f}" for m in thirds) + " GHz"
                       + "".join(f", {QUIET_NAMES[n]} {values[n]:.1f} % of a CPU" for n in loud))
        if now() > deadline:
            raise BenchError(f"the idle clock didn't settle within {timeout} s: {problem} (agreeing within "
                             f"{CALIBRATION_AGREE:.0%}, the machine quiet, wanted); the machine is busy or hot")
        sleep(pause)


def cool_down(clock_run, idle_clock_hz, clock_drop, *, timeout=COOL_DOWN_TIMEOUT, pause=CALIBRATION_PAUSE,
              now=time.monotonic, sleep=time.sleep):
    """Repeats CLOCK_RUN() (a calibration run), PAUSE seconds apart, until its clock is at most CLOCK_DROP percent below
    IDLE_CLOCK_HZ; the clocks seen. BenchError when that takes over TIMEOUT."""
    deadline = now() + timeout
    clocks = []
    while True:
        clocks.append(clock_run()["clock_hz"])
        if clocks[-1] >= idle_clock_hz * (1 - clock_drop / 100):
            return clocks
        if now() + pause > deadline:
            raise BenchError(f"the CPU didn't cool down within {timeout} s: its clock {clocks[-1] / 1e9:.3f} GHz, the "
                             f"idle clock {idle_clock_hz / 1e9:.3f} GHz, the limit {clock_drop} % below it")
        sleep(pause)


def measure_reference(run_one, benchmarks, before=lambda benchmark: None):
    """{"runs": {benchmark: {sim: [run]}}, "empty": {sim: [run]}} of the competitors over REFERENCE_ROUNDS rounds, the
    empty window first in each, the simulators in an order that rotates from round to round; RUN_ONE(round, sim,
    benchmark) measures one run, BEFORE(benchmark) runs before each benchmark's runs (the cool-down)."""
    runs = {b: {s: [] for s in COMPETITORS} for b in benchmarks}
    empty = {s: [] for s in COMPETITORS}
    for rnd in range(REFERENCE_ROUNDS):
        order = COMPETITORS[rnd % len(COMPETITORS):] + COMPETITORS[:rnd % len(COMPETITORS)]
        for b in [EMPTY, *benchmarks]:
            if b != EMPTY:
                before(b)
            for s in order:
                (empty[s] if b == EMPTY else runs[b][s]).append(run_one(rnd, s, b))
    return {"runs": runs, "empty": empty}


def repeated(run, cool, attempts=REFUSAL_ATTEMPTS):
    """RUN()'s result with "repeats", the number of refused runs (Refused) before it, each followed by COOL(); a
    refused run's measurement is dropped. BenchError naming the check and its values when ATTEMPTS runs in a row are
    refused; any other failure passes through at once."""
    for repeats in range(attempts):
        try:
            return {**run(), "repeats": repeats}
        except Refused as e:
            if repeats + 1 == attempts:
                raise BenchError(f"{e} ({attempts} runs in a row refused)") from None
            print(f"refused, repeated after a cool-down: {e}", flush=True)
            cool()


def reference_sequence(run_one, clock_run, cpus, others_max, clock_drop, benchmarks):
    """--reference: the idle clock calibrated (calibrate), then the competitors (measure_reference), each benchmark
    after a cool-down, a refused run repeated (repeated); RUN_ONE(label, sim, benchmark, checks) measures a run,
    CLOCK_RUN() a calibration run. Returns measure_reference's dict with "calibration" (the idle clock, its clocks and
    quiet values, and the limits)."""
    idle, calibration = calibrate(clock_run, cpus, others_max)
    print(f"idle clock {idle / 1e9:.3f} GHz ({len(calibration['clocks_hz'])} calibration runs)", flush=True)

    def cool(_benchmark=None):
        cool_down(clock_run, idle, clock_drop)

    measured = measure_reference(
        lambda rnd, s, b: repeated(lambda: run_one(f"round-{rnd + 1}", s, b,
                                                   checks_for(s, b, others_max, clock_drop, idle)), cool),
        benchmarks, cool)
    return {**measured, "calibration": {"idle_clock_hz": idle, **calibration, "others_max": others_max,
                                        "clock_drop": clock_drop}}


def bench_sequence(ref, benchmarks, run_one, clock_run, others_max, clock_drop):
    """Without --reference: the idle clock from the reference REF, a cool-down, the canary, then our core on the empty
    window and on each of BENCHMARKS after a cool-down; RUN_ONE(label, sim, benchmark, checks) measures a run (with
    its stdout), CLOCK_RUN() a calibration run. Returns {"idle_clock_hz", "canary", "empty", "runs" {benchmark: run},
    "cycles" {benchmark: our core's cycles}}."""
    if "calibration" not in ref:
        raise BenchError("the reference has no idle clock (no \"calibration\"); ./x bench-reference measures one")
    idle = ref["calibration"]["idle_clock_hz"]

    def cool():
        cool_down(clock_run, idle, clock_drop)

    def run(label, s, b):
        return repeated(lambda: run_one(label, s, b, checks_for(s, b, others_max, clock_drop, idle)), cool)

    cool()
    checked = canary(ref, lambda s, b: without_stdout(run("canary", s, b)))
    print(f"canary: QEMU {checked['benchmark']}, {CANARY_RUNS} runs, the reference's instructions, median wall time "
          f"within {checked['range_s'][0]:.4f} to {checked['range_s'][1]:.4f} s", flush=True)
    runs, empty, cycles = {}, None, {}
    for b in [EMPTY, *benchmarks]:
        if b != EMPTY:
            cool()
        r = run("round-1", "ours", b)
        if b == EMPTY:
            empty = without_stdout(r)
            continue
        cycles[b], runs[b] = cycles_of(r["stdout"], b), without_stdout(r)
        runs[b].update(rt=cycles[b] / CLOCK_HZ / r["wall_s"], rt_nominal=rt_nominal(cycles[b], r["emu_cycles"], idle))
    return {"idle_clock_hz": idle, "canary": checked, "empty": empty, "runs": runs, "cycles": cycles}


MEASUREMENT_END = "# The end of the measurement: what follows changes no run's numbers\n"
# The end of the measurement: what follows changes no run's numbers

# The reference

REFERENCE_DIR = ROOT / "bench/reference"
SOURCE = pathlib.Path(__file__).resolve()
CANARY_RUNS = 5
# The canary's margin around the reference's range of wall times: feature 5 saw QEMU's real-time factor spread up to
# 13 % over rounds on a busier machine; two idle rounds of a partial reference here (2026-11-25) differed by 0.8 to
# 3.3 % on QEMU (aha-mont64, the shortest, 0.49 s: 0.8 %), so 10 % is about three times that.
CANARY_MARGIN = 0.10
# The canary's instructions, relative to the reference's median (the human): QEMU's counts varied by 48 and 2 304
# between two idle rounds (aha-mont64 12.48 G, crc32 37.84 G), under 10^-7.
CANARY_INSTRUCTIONS = 1e-5
# Kernel command-line parameters that name the boot image or a disk, not how the machine runs: not in the key.
CMDLINE_UNKEYED = ("BOOT_IMAGE", "root", "rootflags", "ostree", "resume")


def sha256(path):
    return hashlib.sha256(pathlib.Path(path).read_bytes()).hexdigest()


def machine_key(cpus, root=pathlib.Path("/")):
    """The machine's part of the key, from ROOT's /proc and /sys: the CPU model, its microcode, the kernel release and
    command line (without CMDLINE_UNKEYED and rd.*), the amd_pstate mode, each pinned CPU's EPP, boost, SMT, whether
    the AC supplies are online, and the pinned CPUS. A missing file is None."""
    def text(path):
        return path.read_text().strip() if path.exists() else None

    first = (text(root / "proc/cpuinfo") or "").split("\n\n")[0]
    cpuinfo = {k.strip(): v.strip() for k, v in (l.split(":", 1) for l in first.splitlines() if ":" in l)}
    cmdline = [p for p in (text(root / "proc/cmdline") or "").split()
               if p.split("=")[0] not in CMDLINE_UNKEYED and not p.startswith("rd.")]
    cpu = root / "sys/devices/system/cpu"
    supplies = sorted((root / "sys/class/power_supply").glob("*"))
    return {"cpu": cpuinfo.get("model name"), "microcode": cpuinfo.get("microcode"),
            "kernel": text(root / "proc/sys/kernel/osrelease"), "cmdline": " ".join(cmdline),
            "amd_pstate": text(cpu / "amd_pstate/status"),
            "epp": {str(c): text(cpu / f"cpu{c}/cpufreq/energy_performance_preference") for c in cpus},
            "boost": text(cpu / "cpufreq/boost"), "smt": text(cpu / "smt/control"),
            "ac_online": [text(s / "online") for s in supplies if text(s / "type") == "Mains"], "cpus": list(cpus)}


def tools_key(versions, files, trees):
    """The tools' part of the key: VERSIONS {name: version}, the sha256 of FILES {name: path}, and of the trees TREES
    {name: directory} (every file's path and content)."""
    return {"versions": versions, "files": {n: sha256(p) for n, p in sorted(files.items())},
            "trees": {n: build.hash_tree(pathlib.Path(d)) for n, d in sorted(trees.items())}}


def workload_key(elf_dirs):
    """The workload's part of the key: {target: {ELF name: sha256}} of ELF_DIRS {target: directory}."""
    return {t: {p.name: sha256(p) for p in sorted(pathlib.Path(d).glob("*.elf"))} for t, d in sorted(elf_dirs.items())}


def method_key(source=None, repl=RENODE_REPL):
    """The method's part of the key: the sha256 of SOURCE (this file's text) up to MEASUREMENT_END, which holds every
    simulator's argv, run.resc, and GDB's commands, and of the Renode platform REPL."""
    text = SOURCE.read_text() if source is None else source
    if text.count(MEASUREMENT_END) != 1:
        raise BenchError(f"{SOURCE.name}: not one line {MEASUREMENT_END.strip()!r}")
    return {"measurement": hashlib.sha256(text.split(MEASUREMENT_END)[0].encode()).hexdigest(),
            "renode_repl": sha256(repl)}


def key_digest(key):
    return hashlib.sha256(json.dumps(key, sort_keys=True, separators=(",", ":")).encode()).hexdigest()[:16]


def differences(a, b, at=""):
    """The dotted paths of the leaves where the dicts A and B differ."""
    if not isinstance(a, dict) or not isinstance(b, dict):
        return [] if a == b else [at or "."]
    return [d for k in sorted(set(a) | set(b)) for d in differences(a.get(k), b.get(k), f"{at}.{k}" if at else k)]


def find_reference(key, directory=REFERENCE_DIR):
    """(path, contents) of the reference of KEY in DIRECTORY; BenchError naming `./x bench-reference` without one."""
    path = directory / f"{key_digest(key)}.json"
    if path.exists():
        return path, json.loads(path.read_text())
    near = ""
    if others := sorted(directory.glob("*.json")) if directory.exists() else []:
        diffs = min((differences(json.loads(p.read_text())["key"], key) for p in others), key=len)
        near = f" (the nearest differs in {', '.join(diffs[:4])}{', ...' if len(diffs) > 4 else ''})"
    raise BenchError(f"no reference numbers for this machine and its tools, key {key_digest(key)}{near}; "
                     "./x bench-reference measures them")


def write_reference(directory, key, measured):
    """Writes MEASURED (measure_reference) with KEY and the date to DIRECTORY/<key digest>.json and returns its path;
    BenchError, nothing written, unless it holds REFERENCE_ROUNDS runs of every benchmark and the empty window on
    every competitor, and the calibration."""
    if not measured.get("calibration"):
        raise BenchError("the reference set has no calibration (the idle clock); nothing written")
    sets = [(b, measured["runs"].get(b, {})) for b in BENCHMARKS] + [(EMPTY, measured["empty"])]
    for b, per_sim in sets:
        for s in COMPETITORS:
            if len(per_sim.get(s, [])) != REFERENCE_ROUNDS:
                raise BenchError(f"the reference set has {len(per_sim.get(s, []))} runs of {b} on {s}, not "
                                 f"{REFERENCE_ROUNDS}; nothing written")
    date = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    directory.mkdir(parents=True, exist_ok=True)
    path = directory / f"{key_digest(key)}.json"
    part = path.with_name(path.name + ".part")
    part.write_text(json.dumps({"date": date, "rounds": REFERENCE_ROUNDS, "key": key, **measured}, indent=1,
                               sort_keys=True) + "\n")
    part.replace(path)
    return path


def canary(ref, run_one):
    """QEMU on the reference REF's shortest benchmark whose median wall time is QUIET_WINDOW or more (so the quiet
    checks judge it), CANARY_RUNS runs of RUN_ONE(sim, benchmark): BenchError naming `./x bench-reference` unless the
    instructions of all threads and of the emulation thread of every run lie within CANARY_INSTRUCTIONS of the
    reference's median and the median wall time within the reference's range widened by CANARY_MARGIN. REF is never
    changed. Returns {"benchmark", "runs", "range_s"}."""
    walls = {b: statistics.median(r["wall_s"] for r in ref["runs"][b]["qemu"]) for b in BENCHMARKS}
    if not (long := [b for b in BENCHMARKS if walls[b] >= QUIET_WINDOW]):
        raise BenchError(f"the reference has no QEMU window of {QUIET_WINDOW} s or more for the canary")
    b = min(long, key=walls.get)
    want = ref["runs"][b]["qemu"]
    runs = [run_one("qemu", b) for _ in range(CANARY_RUNS)]
    for field in ("instructions", "emu_instructions"):
        median = statistics.median(r[field] for r in want)
        if bad := [r[field] for r in runs if abs(r[field] - median) > CANARY_INSTRUCTIONS * median]:
            raise BenchError(f"canary {b} on QEMU: {field} {bad[0]}, {(bad[0] / median - 1) * 1e6:+.1f} per million "
                             f"of the reference's {median:.0f} (of {ref['date']}), more than "
                             f"{CANARY_INSTRUCTIONS * 1e6:.0f}; the tools or the machine changed: ./x bench-reference")
    lo = min(r["wall_s"] for r in want) * (1 - CANARY_MARGIN)
    hi = max(r["wall_s"] for r in want) * (1 + CANARY_MARGIN)
    wall = statistics.median(r["wall_s"] for r in runs)
    if not lo <= wall <= hi:
        raise BenchError(f"canary {b} on QEMU: median wall time {wall:.4f} s outside {lo:.4f} to {hi:.4f} s (the "
                         f"reference's of {ref['date']} and {CANARY_MARGIN:.0%}); the machine changed: "
                         "./x bench-reference")
    return {"benchmark": b, "runs": runs, "range_s": [lo, hi]}




# The command

def prepare(sims):
    """{sim: ELF directory} of SIMS and our runner (None unless "ours" is among them); builds what is missing; a
    competitor not installed is a BenchError (every command keys the reference by the competitors' tools)."""
    for path in (QEMU, renode_dir() / "renode", UNICORN_RUNNER):
        if not path.exists():
            raise BenchError(f"no {path}; ./x tools installs it")
    try:
        elfs = {sim: build.elf_dir(TARGETS[sim]) for sim in sims}
        elfs["calibration"] = build.elf_dir()  # the gate build: the idle clock's calibration
    except (build.BuildError, OSError) as e:
        raise BenchError(f"bench build: {e}") from None
    ours = None
    if "ours" in sims:
        run(["cargo", "build", "--release", "-p", "sim-model-cortex-m", "--example", "bench", "--features", "testing"],
            env={**os.environ, "CARGO_TARGET_DIR": str(ROOT / "target/native")}, timeout=BUILD_TIMEOUT)
        ours = ROOT / "target/native/release/examples/bench"
    return elfs, ours


def versions():
    """Each simulator's version: ours its commit, the competitors' their own."""
    return {"ours": run(["git", "describe", "--always", "--dirty", "--abbrev=12"]).strip(),
            "qemu": run([QEMU, "--version"]).splitlines()[0],
            "renode": " ".join(run([renode_dir() / "renode", "--version"]).split()[:4]),
            "unicorn": (NATIVE / "unicorn/VERSION").read_text().strip()}


def shared_libraries(binary):
    """The paths of the shared libraries BINARY links (ldd)."""
    return sorted(set(re.findall(r"(/\S+) \(0x", run(["ldd", binary]))))


def current_key(cpus, perf_version, elfs):
    """This machine's key of the competitors' reference: the machine, the tools (perf's and GDB's versions, the sha256
    of QEMU, the Unicorn runner, and the shared libraries they and Renode link, Renode's tree), the workload (the
    competitors' ELFs), and the method."""
    gdb = run([BIN / "arm-none-eabi-gdb", "--version"]).splitlines()[0]
    files = {"qemu-system-arm": QEMU.resolve(), "bench-unicorn/run": UNICORN_RUNNER}
    home = str(pathlib.Path.home())
    for binary in (QEMU.resolve(), UNICORN_RUNNER, renode_dir() / "renode"):
        files.update({lib.replace(home, "~"): lib for lib in shared_libraries(binary)})
    return {"machine": machine_key(cpus),
            "tools": tools_key({"perf": perf_version, "gdb": gdb}, files, {"renode": renode_dir()}),
            "workload": workload_key({**{TARGETS[s]: elfs[s] for s in COMPETITORS},
                                      "calibration": elfs["calibration"]}),
            "method": method_key()}


def spread(values):
    med = statistics.median(values)
    return (max(values) - min(values)) / med if med else 0.0


def rt_nominal(guest_cycles, emu_cycles, idle_clock_hz):
    """The real-time factor at the nominal clock: the guest time (GUEST_CYCLES at CLOCK_HZ) over the emulation
    thread's EMU_CYCLES at the calibrated IDLE_CLOCK_HZ; cycles hardly change with heat or turbo, so it removes the
    clock's effect but keeps cache and memory stalls."""
    return guest_cycles / CLOCK_HZ / (emu_cycles / idle_clock_hz)


def table(ours, cycles, ref, today, benchmarks):
    """The text table: per benchmark and simulator the date of its runs, the instructions and CPU time of all threads
    and of the emulation thread, the emulation thread's run delay, the real-time factor (wall time), and for OURS (its
    runs with "rt_nominal") the real-time factor at the nominal clock; the competitors' the median of the reference's
    rounds."""
    head =(f"{'benchmark':<15} {'guest Mcyc':>10}  {'simulator':<8} {'measured':<10} {'instr G':>8} {'emu G':>8} "
            f"{'CPU s':>7} {'emu s':>7} {'delay ms':>8} {'rt':>6} {'spread':>6} {'rt nom':>6}")
    lines = [head, "-" * len(head)]
    for b in benchmarks:
        for s in SIMS:
            runs = [ours[b]] if s == "ours" else ref["runs"][b][s]
            med = {f: statistics.median(r[f] for r in runs) for f in
                   ("instructions", "emu_instructions", "cpu_s", "emu_cpu_s", "run_delay_s")}
            rt = [cycles[b] / CLOCK_HZ / r["wall_s"] for r in runs]
            nominal = f"{ours[b]['rt_nominal']:.2f}" if s == "ours" else "-"
            first = f"{b:<15} {cycles[b] / 1e6:>10.1f}" if s == "ours" else " " * 26
            lines.append(f"{first}  {s:<8} {today if s == 'ours' else ref['date'][:10]:<10} "
                         f"{med['instructions'] / 1e9:>8.2f} {med['emu_instructions'] / 1e9:>8.2f} "
                         f"{med['cpu_s']:>7.2f} {med['emu_cpu_s']:>7.2f} {med['run_delay_s'] * 1e3:>8.1f} "
                         f"{statistics.median(rt):>6.2f} "
                         f"{'n/a' if len(runs) == 1 else f'{spread(rt) * 100:.1f}%':>6} {nominal:>6}")
    return "\n".join(lines)


def empty_line(empty, results, sims, benchmarks):
    """The empty window per simulator: median host instructions and wall time, and its largest share of a
    benchmark's window (the median runs), in instructions and in wall time."""
    parts = []
    for s in sims:
        instr = statistics.median(r["instructions"] for r in empty[s])
        wall = statistics.median(r["wall_s"] for r in empty[s])
        share_i = max(instr / statistics.median(r["instructions"] for r in results[b][s]) for b in benchmarks)
        share_w = max(wall / statistics.median(r["wall_s"] for r in results[b][s]) for b in benchmarks)
        parts.append(f"{s} {instr / 1e6:.3f} M instr, {wall * 1e3:.3f} ms "
                     f"(at most {share_i * 100:.3f} % / {share_w * 100:.3f} % of a window)")
    return "empty window (median; its largest share of a window in instructions / wall time): " + "; ".join(parts)


def quiet_line(runs, limits):
    """The largest value of each quiet check over RUNS, with its limit of LIMITS."""
    checked = [r["quiet"] for r in runs if r["quiet"]]
    if not checked:
        return f"quiet checks: no window of {QUIET_WINDOW} s or more"
    return "quiet checks (the largest of our core's windows, % of a CPU): " + ", ".join(
        f"{n} {max(q[n] for q in checked):.1f} (limit {limit})" for n, limit in limits.items())


def cycles_of(stdout, benchmark):
    """Our runner's `cycles N` line; BenchError without one."""
    m = re.search(r"^cycles (\d+)$", stdout, re.M)
    if not m:
        raise BenchError(f"{benchmark}: our runner printed no 'cycles N' line")
    return int(m.group(1))


def without_stdout(r):
    return {k: v for k, v in r.items() if k != "stdout"}


def options(argv):
    ap = argparse.ArgumentParser(prog="bench", description="the competitor benchmark (./x bench, ./x bench-reference)")
    ap.add_argument("--reference", action="store_true",
                    help="measure the competitors into bench/reference/ (./x bench-reference)")
    ap.add_argument("--benchmarks", default=",".join(BENCHMARKS), help="our core's benchmarks (not with --reference)")
    ap.add_argument("--others-max", type=float, default=OTHERS_MAX,
                    help="the other CPUs' busy time a window may hold, %% of one CPU")
    ap.add_argument("--clock-drop", type=float, default=CLOCK_DROP,
                    help="how far our core's effective clock may lie below the idle clock, %%")
    return ap.parse_args(argv)


def main(argv):
    a = options(argv)
    benchmarks = a.benchmarks.split(",")
    if bad := [b for b in benchmarks if b not in BENCHMARKS]:
        raise BenchError(f"unknown benchmark {bad[0]!r}")
    if a.reference and benchmarks != BENCHMARKS:
        raise BenchError("--reference measures every benchmark: a reference is a complete set")
    perf, perf_version = find_perf()
    cpus = choose_cpus()
    elfs, ours = prepare(SIMS)
    key = current_key(cpus, perf_version, elfs)
    index = iter(range(1, 1 << 30))

    def run_one(label, sim, b, checks):
        return run_sim(sim, b, OUT / label, next(index), perf=perf, cpus=cpus, elf_dir=elfs[sim], ours=ours,
                       checks=checks)

    def clock_run():
        return run_sim("ours", CALIBRATION_BENCHMARK, OUT / "calibration", next(index), perf=perf, cpus=cpus,
                       elf_dir=elfs["calibration"], ours=ours, iterations=build.COREMARK_ITERATIONS)

    if a.reference:
        measured = reference_sequence(lambda *args: without_stdout(run_one(*args)), clock_run, cpus, a.others_max,
                                      a.clock_drop, BENCHMARKS)
        path = write_reference(REFERENCE_DIR, key, measured)
        print(f"wrote {path.relative_to(ROOT)}: the competitors, {REFERENCE_ROUNDS} rounds; commit it")
        return
    ref_path, ref = find_reference(key)
    done = bench_sequence(ref, benchmarks, run_one, clock_run, a.others_max, a.clock_drop)
    results, empty, cycles, checked = done["runs"], done["empty"], done["cycles"], done["canary"]
    checks = {"others_max": a.others_max, "clock_drop": a.clock_drop, "idle_clock_hz": done["idle_clock_hz"]}
    now = datetime.datetime.now(datetime.timezone.utc)
    stamp = now.strftime("%Y%m%dT%H%M%SZ")
    info = {"host_cpu": host_cpu(), "cpus": cpus, "perf": perf_version, "versions": versions(),
            "coremark_iterations": COREMARK_ITERATIONS, "embench": build.BENCH_EMBENCH_DEFINES,
            "reference": str(ref_path.relative_to(ROOT)), "reference_date": ref["date"], "checks": checks}
    merged = {b: {"ours": [results[b]], **ref["runs"][b]} for b in benchmarks}
    text = (f"{table(results, cycles, ref, now.strftime('%Y-%m-%d'), benchmarks)}\n\n"
            f"{empty_line({'ours': [empty], **ref['empty']}, merged, SIMS, benchmarks)}\n{QEMU_PLACEMENT}\n"
            f"{OTHERS_NOTE}\n"
            f"{quiet_line(list(results.values()), {'other': a.others_max, **QUIET_LIMITS})}\n"
            f"host CPU: {info['host_cpu']}; taskset {cpus}; {perf_version}; ours 1 round; the competitors "
            f"{REFERENCE_ROUNDS} rounds of {ref['date']} ({info['reference']}); canary QEMU {checked['benchmark']}; "
            + "; ".join(f"{k}: {v}" for k, v in info["versions"].items()))
    OUT.mkdir(parents=True, exist_ok=True)
    (OUT / f"results-{stamp}.json").write_text(json.dumps(
        {**info, "cycles": cycles, "runs": results, "empty": empty, "canary": checked}, indent=1) + "\n")
    (OUT / f"results-{stamp}.txt").write_text(text + "\n")
    print(text)


def on_signal(signum, _frame):
    """SIGINT, SIGTERM, and SIGHUP end the command through the cleanup of the run in progress; every later one is
    ignored (uv relays the signal its process group got too), so nothing interrupts that cleanup."""
    for sig in CLEANUP_SIGNALS:
        signal.signal(sig, signal.SIG_IGN)
    raise BenchError(f"stopped by signal {signum}")


if __name__ == "__main__":
    for sig in CLEANUP_SIGNALS:
        signal.signal(sig, on_signal)
    try:
        main(sys.argv[1:])
    except BenchError as e:
        sys.exit(f"bench: {e}")
    except KeyboardInterrupt:
        sys.exit("bench: interrupted")
    except OSError as e:
        sys.exit(f"bench: {e.filename or ''}: {e.strerror or e}")
