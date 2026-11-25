#!/usr/bin/env python3
"""`./x bench`: the competitor benchmark (specs/planned/cortex-m-core/competitor-benchmark.md), from legacy's
tools/bench/bench.py.

  tools/bench/bench.py [--rounds N] [--sims ours,qemu,renode,unicorn] [--benchmarks coremark,crc32,...]
                       [--psi-max PERCENT]

It runs CoreMark and the 19 Embench kernels of the bench build (tools/bench/build.py --bench) on our core
(crates/sim-model-cortex-m/examples/bench.rs), QEMU, Renode, and Unicorn (tools/bench/unicorn/run.c), one run per
benchmark and simulator per round, the simulators in an order that rotates from round to round. Each run is pinned
with `taskset` to physical cores without their SMT siblings and runs under `perf stat -D -1 --control fifo:ctl,ack`
with the counters off. Every simulator stops at the benchmark's triggers (BKPT #1, BKPT #2) and its end (BKPT #0) and
tells this harness through the stop protocol: one byte on the FIFO `stop` of its run directory ('1', '2', '0', or 'f'
for any other stop), then it waits for one byte on the FIFO `go`. At '1' the harness enables the counters, at '2' it
disables them, each time waiting for perf's ack before the go; the wall time runs from the first ack to the second.
At the end the simulator has written the output buffer to `out.bin` and r0 to `r0.bin`.

A run passes only with the stops 1, 2, 0, each once and in that order, a counted number of instructions, r0 = 1 (the
benchmark's own verdict), and for CoreMark the expected lines (bench/firmware/coremark-port/expected.txt, its crcfinal
for the bench build's iterations from coremark-crcfinal.toml) and no other line with "ERROR". Any failed run fails
the command. Before each round the host's CPU pressure (/proc/pressure/cpu, some avg10) must be below --psi-max.

The table: per benchmark and simulator the median over the rounds of the host instructions (user space, all threads)
and of the real-time factor (our core's cycles between the triggers at 160 MHz, divided by the run's wall time), each
with its spread ((max - min) / median). Each round also runs the empty window (empty.elf: the triggers back to
back) on each simulator; the results give its host instructions and wall time and their largest share of a window,
the cost of the stops, the counter control, and QEMU's and Renode's trigger handler. The runs' files go to target/bench/<round>/<simulator>/<benchmark>/, the
results to target/bench/results-<UTC time>.json and .txt. A failure is one line on stderr and exit 1.
"""
import argparse, datetime, json, os, pathlib, platform, re, select, shutil, signal, statistics, subprocess, sys, time
import tomllib

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))
import build  # noqa: E402

CACHE = pathlib.Path.home() / ".cache" / "sim-dev"
NATIVE, BIN = CACHE / "native", CACHE / "bin"
OUT = ROOT / "target/bench"
EXPECTED = ROOT / "bench/firmware/coremark-port/expected.txt"
CRCFINAL = HERE / "coremark-crcfinal.toml"
COREMARK_ITERATIONS = build.BENCH_COREMARK_ITERATIONS
BENCHMARKS = ["coremark", *build.EMBENCH_KERNELS]
SIMS = ["ours", "qemu", "renode", "unicorn"]
TARGETS = {"ours": "cpu-only", "qemu": "qemu-an505", "renode": "renode-l552", "unicorn": "unicorn"}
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


def measure(argv, run_dir, *, benchmark, perf, cpus, timeout, iterations, gdb=None, env=None):
    """One run of the simulator ARGV in RUN_DIR (emptied first) under PERF (its argv prefix) on CPUS; GDB: (argv of
    the simulator's pid, ready text of its output) of a debugger started once the simulator prints that text. Returns
    {"instructions", "wall_s", "stdout"}; raises RunFailed."""
    shutil.rmtree(run_dir, ignore_errors=True)
    run_dir.mkdir(parents=True)
    fds = {name: fifo(run_dir / name) for name in ("stop", "go", "ctl", "ack")}
    cmd = ["taskset", "-c", ",".join(map(str, cpus)), *perf, "stat", "-e", "instructions:u", "-x,", "-o",
           str(run_dir / "perf.csv"), "-D", "-1", "--control", f"fifo:{run_dir / 'ctl'},{run_dir / 'ack'}", "--",
           *map(str, argv)]
    procs, stops, acks = [], [], {}
    try:
        with open(run_dir / "stdout.txt", "w") as so, open(run_dir / "stderr.txt", "w") as se:
            proc = subprocess.Popen(cmd, cwd=run_dir, stdin=subprocess.DEVNULL, stdout=so, stderr=se, env=env,
                                    start_new_session=True)
            procs.append(proc)
            if gdb:
                wait_for(run_dir / "stdout.txt", gdb[1], proc, START_TIMEOUT)
                with open(run_dir / "gdb.txt", "w") as gl:
                    procs.append(subprocess.Popen(gdb[0](workload_pid(proc)), cwd=run_dir, stdin=subprocess.DEVNULL, stdout=gl,
                                                  stderr=subprocess.STDOUT, start_new_session=True))
            deadline = time.monotonic() + timeout
            while not stops or stops[-1] not in "0f":
                byte = read_byte(fds["stop"], max(0.0, deadline - time.monotonic()),
                                 lambda: all(p.poll() is None for p in procs))
                if byte is None:
                    break
                stops.append(byte.decode(errors="replace"))
                if stops[-1] in ("1", "2"):
                    perf_command(fds["ctl"], fds["ack"], "enable" if stops[-1] == "1" else "disable")
                    acks.setdefault(stops[-1], time.perf_counter())
                os.write(fds["go"], b"g")
            try:
                proc.wait(timeout=ACK_TIMEOUT)
            except subprocess.TimeoutExpired:
                pass
    finally:
        # A signal now waits until every group is killed (on_signal and SIGINT raise in this thread).
        blocked = signal.pthread_sigmask(signal.SIG_BLOCK, CLEANUP_SIGNALS)
        try:
            for p in procs:
                kill_group(p)
            for fd in fds.values():
                os.close(fd)
        finally:
            signal.pthread_sigmask(signal.SIG_SETMASK, blocked)
    perf_out = (run_dir / "perf.csv").read_text() if (run_dir / "perf.csv").exists() else ""
    counted = next((l.split(",")[0] for l in perf_out.splitlines() if ",instructions" in l), "<no perf output>")
    r0_bytes = (run_dir / "r0.bin").read_bytes() if (run_dir / "r0.bin").exists() else b""
    r0 = int.from_bytes(r0_bytes, "little") if len(r0_bytes) == 4 else None
    output = (run_dir / "out.bin").read_text(errors="replace") if (run_dir / "out.bin").exists() else ""
    verdict(benchmark, stops, counted, r0, output, iterations)
    return {"instructions": int(counted), "wall_s": acks["2"] - acks["1"],
            "stdout": (run_dir / "stdout.txt").read_text(errors="replace")}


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
    renode = NATIVE / f"renode-{renode_version()}" / "renode"
    gdb = [str(BIN / "arm-none-eabi-gdb"), "-nx", "-batch", "-x", str(files / "cmds.gdb"), str(elf)]
    # Renode 1.17.0's GDB server listens on every address and takes none to listen on; so Renode runs in a network
    # namespace of its own with only the loopback, and GDB joins it (the process perf starts is Renode's).
    return ([*RENODE_NETNS, renode, "--disable-gui", "-P", "-1", "--plain", "-e", f"include @{files / 'run.resc'}"],
            (lambda pid: ["nsenter", "--target", str(pid), "--user", "--net", "--preserve-credentials", *gdb],
             RENODE_READY))


def renode_version():
    """The version of the download renode-portable of env/versions.toml."""
    versions = tomllib.loads((ROOT / "env/versions.toml").read_text())["download"]
    found = [d["version"] for d in versions if d["name"] == "renode-portable"]
    if not found:
        raise BenchError("env/versions.toml has no download renode-portable")
    return found[0]


def sim_command(sim, elf, run_dir, run_index, ours):
    """(argv, gdb, env) of the run of the simulator SIM on ELF."""
    if sim == "ours":
        return [ours, elf], None, None
    if sim == "qemu":
        return [BIN / "qemu-system-arm", "-M", "mps2-an505", "-nographic", "-monitor", "none", "-serial", "null",
                "-semihosting-config", "enable=on,target=native", "-kernel", elf], None, None
    if sim == "unicorn":
        return ([NATIVE / "bench-unicorn/run", elf, hex(symbol(elf, "bench_out")), hex(symbol(elf, "bench_out_len"))],
                None, None)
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
    allowed = os.sched_getaffinity(0)
    cores = set()
    for cpu in allowed:
        text = pathlib.Path(f"/sys/devices/system/cpu/cpu{cpu}/topology/thread_siblings_list").read_text()
        siblings = [int(x) for part in text.strip().split(",") for x in
                    (range(int(part.split("-")[0]), int(part.split("-")[-1]) + 1))]
        cores.add(min(siblings))
    return sorted(cores)


def choose_cpus(n=CORES):
    """The N highest-numbered physical cores, core 0 (the host's housekeeping) only if needed."""
    cores = physical_cores()
    if len(cores) < n:
        raise BenchError(f"{n} physical cores needed, {len(cores)} available")
    rest = [c for c in cores if c != 0]
    return sorted(rest[-n:] if len(rest) >= n else cores[-n:])


def pressure():
    """The host's CPU pressure: some avg10 of /proc/pressure/cpu, in percent."""
    m = re.search(r"^some .*\bavg10=([0-9.]+)", pathlib.Path("/proc/pressure/cpu").read_text(), re.M)
    if not m:
        raise BenchError("/proc/pressure/cpu has no 'some' line with avg10")
    return float(m.group(1))


def host_cpu():
    text = pathlib.Path("/proc/cpuinfo").read_text()
    return next((l.split(":", 1)[1].strip() for l in text.splitlines() if l.startswith("model name")), platform.machine())


# The command

def prepare(sims):
    """{sim: ELF directory}, our runner, and the simulators' versions; builds what is missing."""
    missing = {"qemu": BIN / "qemu-system-arm", "renode": NATIVE / f"renode-{renode_version()}" / "renode",
               "unicorn": NATIVE / "bench-unicorn/run"}
    for sim in sims:
        if sim in missing and not missing[sim].exists():
            raise BenchError(f"no {missing[sim]}; ./x tools installs it")
    try:
        elfs = {sim: build.elf_dir(TARGETS[sim]) for sim in sims}
    except (build.BuildError, OSError) as e:
        raise BenchError(f"bench build: {e}") from None
    ours = None
    if "ours" in sims:
        run(["cargo", "build", "--release", "-p", "sim-model-cortex-m", "--example", "bench", "--features", "testing"],
            env={**os.environ, "CARGO_TARGET_DIR": str(ROOT / "target/native")}, timeout=BUILD_TIMEOUT)
        ours = ROOT / "target/native/release/examples/bench"
    versions = {}
    if "ours" in sims:
        versions["ours"] = run(["git", "describe", "--always", "--dirty", "--abbrev=12"]).strip()
    if "qemu" in sims:
        versions["qemu"] = run([BIN / "qemu-system-arm", "--version"]).splitlines()[0]
    if "renode" in sims:
        versions["renode"] = " ".join(run([missing["renode"], "--version"]).split()[:4])
    if "unicorn" in sims:
        versions["unicorn"] = (NATIVE / "unicorn/VERSION").read_text().strip()
    return elfs, ours, versions


def spread(values):
    med = statistics.median(values)
    return (max(values) - min(values)) / med if med else 0.0


def table(results, cycles, sims, benchmarks):
    """The text table: per benchmark the guest cycles, and per simulator the median host instructions and real-time
    factor with their spreads."""
    head = f"{'benchmark':<15} {'guest Mcyc':>10}" + "".join(f" | {s + ' instr G':>15} {'rt':>11}" for s in sims)
    lines = [head, "-" * len(head)]
    for b in benchmarks:
        row = f"{b:<15} {cycles[b] / 1e6:>10.1f}"
        for s in sims:
            runs = results[b][s]
            instr = [r["instructions"] for r in runs]
            rt = [cycles[b] / CLOCK_HZ / r["wall_s"] for r in runs]
            row += (f" | {statistics.median(instr) / 1e9:>8.2f} ±{spread(instr) * 100:>4.1f}%"
                    f" {statistics.median(rt):>5.2f} ±{spread(rt) * 100:>4.1f}%")
        lines.append(row)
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


def cycles_of(stdout, benchmark):
    """Our runner's `cycles N` line; BenchError without one."""
    m = re.search(r"^cycles (\d+)$", stdout, re.M)
    if not m:
        raise BenchError(f"{benchmark}: our runner printed no 'cycles N' line")
    return int(m.group(1))


def main(argv):
    ap = argparse.ArgumentParser(prog="bench", description="the competitor benchmark (./x bench)")
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--sims", default=",".join(SIMS))
    ap.add_argument("--benchmarks", default=",".join(BENCHMARKS))
    ap.add_argument("--psi-max", type=float, default=10.0, help="the highest host CPU pressure (some avg10, %%)")
    a = ap.parse_args(argv)
    sims, benchmarks = a.sims.split(","), a.benchmarks.split(",")
    if bad := [s for s in sims if s not in SIMS] + [b for b in benchmarks if b not in BENCHMARKS]:
        raise BenchError(f"unknown simulator or benchmark {bad[0]!r}")
    if a.rounds < 1:
        raise BenchError("--rounds must be at least 1")
    if "ours" not in sims:
        raise BenchError("--sims must hold ours: the real-time factor divides our core's cycles by the wall time")
    perf, perf_version = find_perf()
    elfs, ours, versions = prepare(sims)
    cpus = choose_cpus()
    results = {b: {s: [] for s in sims} for b in benchmarks}
    empty = {s: [] for s in sims}
    cycles, index = {}, 0
    for rnd in range(a.rounds):
        if (psi := pressure()) >= a.psi_max:
            raise BenchError(f"the host is loaded: CPU pressure {psi} % >= {a.psi_max} % (round {rnd + 1})")
        order = sims[rnd % len(sims):] + sims[:rnd % len(sims)]
        for b in [EMPTY, *benchmarks]:
            for s in order:
                index += 1
                run_dir = OUT / f"round-{rnd + 1}" / s / b
                elf = elfs[s] / f"{b}.elf"
                argv_, gdb, env = sim_command(s, elf, run_dir, index, ours)
                r = measure(argv_, run_dir, benchmark=b, perf=perf, cpus=cpus, timeout=RUN_TIMEOUT,
                            iterations=COREMARK_ITERATIONS, gdb=gdb, env=env)
                (empty[s] if b == EMPTY else results[b][s]).append({"instructions": r["instructions"],
                                                                    "wall_s": r["wall_s"]})
                if s == "ours" and b != EMPTY:
                    c = cycles_of(r["stdout"], b)
                    if cycles.setdefault(b, c) != c:
                        raise BenchError(f"{b}: our core's cycles differ between rounds: {cycles[b]} and {c}")
                print(f"round {rnd + 1} {b} {s}: {r['instructions'] / 1e9:.4f} G instructions, {r['wall_s']:.4f} s",
                      flush=True)
    stamp = datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    info = {"host_cpu": host_cpu(), "cpus": cpus, "perf": perf_version, "versions": versions, "rounds": a.rounds,
            "coremark_iterations": COREMARK_ITERATIONS, "embench": build.BENCH_EMBENCH_DEFINES}
    text = (f"{table(results, cycles, sims, benchmarks)}\n\n{empty_line(empty, results, sims, benchmarks)}\n"
            + (f"{QEMU_PLACEMENT}\n" if "qemu" in sims else "")
            + f"host CPU: {info['host_cpu']}; taskset {cpus}; {perf_version}; {a.rounds} rounds; "
            + "; ".join(f"{k}: {v}" for k, v in versions.items()))
    OUT.mkdir(parents=True, exist_ok=True)
    (OUT / f"results-{stamp}.json").write_text(json.dumps({**info, "cycles": cycles, "runs": results, "empty": empty},
                                                          indent=1) + "\n")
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
