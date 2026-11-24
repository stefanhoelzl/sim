#!/usr/bin/env python3
"""Competitor benchmark: scenario x simulator matrix (tools/bench/README.md). Use `./x bench`.

  bench.py [--reps N] [--sims qemu,qemu-icount,renode,unicorn] [--scenarios S1-coremark,S5-embench,...] [--cores N]
           [--psi-max PCT] [--stall-max FRAC] [--no-save] [--timeout SECS] [--ours-only [--baseline RESULT.json]]
           [--ours-config NAME=ARGS ...]

--ours-only runs only our simulator and takes the competitor cells from the last full run (or --baseline), but only
when competitor versions, firmware hash, harness version and host fingerprint all match (else it refuses and names
the field). Its result is marked not publishable; the summary says where the competitor cells come from.

--ours-config NAME=ARGS (repeatable) adds the cell ours[NAME]: the same release binary as ours with extra runner
arguments (leading VAR=value words: environment variables), run next to ours in every round (the order within the pair alternates per round) and validated like
it; the summary adds ours[NAME] / ours per scenario as the median of the per-round ratios with a 95 % interval. A
result with configuration cells is not publishable.

Runs inside the bench container that `./x bench` starts (fixed memory limit, no CPU quota, seccomp profile
env/seccomp-perf.json that additionally allows perf_event_open). Steps:
  1. firmware: bench/build.py (cached by content hash), Unicorn runner: cargo build --release;
  2. host: pick fixed physical cores without their SMT siblings (sysfs topology) for `taskset`; probe whether
     user-space perf counters work (else fall back to CPU time from wait4 rusage and say so);
  3. one untimed validation run per cell (output checked: CRCs, data checks, BENCH-END ok), plus an untimed
     guest instruction count for the Unicorn cells;
  4. N interleaved repetitions (every rep runs all cells in turn). Before each run the host CPU pressure
     (/proc/pressure/cpu some avg10) must be below --psi-max; a run during which foreign CPU stall (host minus
     our own container's stall) exceeded --stall-max of its wall time is discarded and repeated;
  5. per cell: median + MAD + coefficient of variation of the primary metric (user-space cycles of the SoC
     threads, or their CPU time in the fallback); CV > 3 % flags the cell unreliable; also the peak memory (VmHWM
     of the simulator's processes) per cell, printed as its own table;
  6. bench/results/<UTC timestamp>-<commit>.json (add-only history) and a text summary with ratios relative
     to QEMU plus ours / competitor where ours runs; N/A cells carry their reason. Ours (release build: fat
     LTO) is timed without `--stats`; its SIM-STATS line (simulated time, CPU cycles, dispatch and JIT
     counters) comes from the untimed validation run, which passes `--stats`, and is kept per cell.
"""
import argparse, datetime, functools, json, math, os, pathlib, platform, re, shlex, shutil, statistics, subprocess, sys, tempfile, threading, time

ROOT = pathlib.Path(__file__).resolve().parents[3]  # the repository: legacy/bench/, target/
sys.dont_write_bytecode = True  # no __pycache__ in the repo
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import matrix  # noqa: E402

RESULTS = ROOT / "legacy/bench/results"
RENODE_REPL = ROOT / "legacy/bench/renode/stm32l552-bench.repl"
UNICORN_BIN = ROOT / "target/release/bench-unicorn"
# Our runners (release build): S1 on the CPU-only machine (S1 measures the CPU only, decided 2026-10-20), every other
# scenario on the machine with the peripheral models the benchmark firmware touches.
OURS_CPU_ONLY_BIN = ROOT / "target/release/u585-cpu-only"
OURS_BENCH_BIN = ROOT / "target/release/u585-bench"
# S1 runs the core at 160 MHz, the U585 maximum (decided 2026-10-25), so the real-time column means something; the
# guest does the same work at any clock. The other scenarios keep the RCC machine's clocks.
CPU_ONLY_ARGS = ["--hclk=160MHz"]


def cpu_only(scenario):
    """S1 and S5 measure the CPU only: no platform init, semihosting for output, ours on the CPU-only machine."""
    return scenario == "S1-coremark" or scenario.startswith("S5-")
CV_UNRELIABLE = 0.03
# Version of the measurement method and cell validation. Bump it with any change that makes cells of an older run
# incomparable (metrics, thread rules, validation, pinning); --ours-only reuses competitor cells only within one version.
# 2: peak RSS per cell (`peak_rss_kb`, sampled VmHWM; the former rusage `maxrss_kb` carried the parent's RSS).
HARNESS_VERSION = 2
QEMU_BASE = ["qemu-system-arm", "-M", "mps2-an505", "-nographic", "-monitor", "none", "-serial", "null",
             "-semihosting-config", "enable=on,target=native"]
# Deterministic guest time (1 instruction = 1 ns, no sleeping in WFI), the counterpart of Renode's virtual time
# and of our simulator's time model. Always on for the timer/DMA scenarios and for the `qemu-icount` simulator;
# plain `qemu` runs the CPU/MMIO scenarios in QEMU's fastest (default) mode.
QEMU_ICOUNT = ["-icount", "shift=0,align=off,sleep=off"]
# CoreMark's own known-CRC check for the standard 2K performance run (seeds 0, 0, 0x66; core_main.c known_id 3).
# Plus the CRC over all iterations, which CoreMark itself does not check: per iteration count, the value QEMU,
# Renode and Unicorn agree on (bench/results 2026-10-18 and 2026-10-20); a new count needs its value here.
COREMARK_CRCFINAL = {2000: "0x4983"}
COREMARK_KNOWN = ["2K performance run parameters for coremark.", "seedcrc          : 0xe9f5",
                  "[0]crclist       : 0xe714", "[0]crcmatrix     : 0x1fd7", "[0]crcstate      : 0x8e3a",
                  f"[0]crcfinal      : {COREMARK_CRCFINAL[matrix.COREMARK_ITERATIONS]}"]
COREMARK_NO_TIMEBASE = "ERROR! Must execute for at least 10 secs for a valid result!"
# S2: per firmware target, the value every UART status read (PLAT_UART_STATUS) returns during the S2 loop on that
# platform; `acc` is checked against s2_acc of it (every read value and the loop count change acc).
#  u585: derived from our specs: USART1 ISR after plat_init's CR1 = TE | UE with FIFOEN = 0 is the reset value
#    0x0280_00C0 (TCBGT, TXFE, TC, TXE; crates/sim-periph-stm32/spec/usart USART-007-isr-reset-usart, USART-011-isr-fifo-flags-off) plus TEACK (bit 21, set in the write
#    instant: USART-042-teack-mirror); nothing in the loop changes it (no TDR write, RE = 0, RXNEIE sets no flag).
#  The competitors' values are not derived from a specification of ours: each is what that simulator's model
#  returns, found by reading the register after plat_init with a probe firmware (2026-10-21), and confirmed by
#  the S2 `acc` of every simulator matching s2_acc of it.
#  qemu-an505: CMSDK UART STATE with nothing sent or received: TX buffer not full, RX buffer not full = 0
#    (QEMU 11.1.2 hw/char/cmsdk-apb-uart.c, STATE bits TXFULL, RXFULL).
#  renode-l552: Renode 1.17.0 STM32L552 USART ISR after CR1 = TE | UE: TXE, TC, TEACK (bit 21) and bit 29.
#  unicorn: the runner's constant `USART_ISR_IDLE` (TXE | TC, crates/oracle-unicorn/src/devices.rs).
S2_UART_STATUS = {"u585": 0x02A0_00C0, "qemu-an505": 0, "renode-l552": 0x2020_00C0, "unicorn": 0xC0}
# S4: the value s4_run returns (matrix.s4_result: the generated functions are chained, so it depends on every one
# of them having run), identical on every simulator.
S4_RESULT = matrix.s4_result(matrix.S4_FUNCS, matrix.S4_SEED)
# S3: result-line fields that must equal the firmware's workload constants (an ISR/DMA completion count is the
# number of events the simulator actually delivered).
S3_EXPECT = {
    "S3-timer": {"irqs": str(matrix.S3_TICKS)},
    "S3-dma": {"blocks": str(matrix.S3_BLOCKS), "irqs": str(matrix.S3_BLOCKS)},
    "S3-timdma": {"transfers": str(matrix.S3_TICKS), "irqs": str(matrix.S3_TICKS // 1000)},
}


# ---------------------------------------------------------------------------------------------- pure logic

def parse_cpu_list(text):
    """'0-3,8,10-11' -> [0, 1, 2, 3, 8, 10, 11]."""
    cpus = []
    for part in text.strip().split(","):
        if not part:
            continue
        lo, _, hi = part.partition("-")
        cpus += range(int(lo), int(hi or lo) + 1)
    return cpus


def physical_cores(siblings):
    """siblings: {cpu: thread_siblings_list text}. One CPU per physical core (its lowest-numbered thread), so a
    pinned set never contains two SMT threads of the same core."""
    return sorted({min(parse_cpu_list(text)) for text in siblings.values()})


def choose_cpus(cores, n):
    """The n highest-numbered physical cores; core 0 (most host interrupt/housekeeping work) only if needed."""
    if n > len(cores):
        raise ValueError(f"{n} cores requested, {len(cores)} physical cores available")
    rest = [c for c in cores if c != 0]
    pick = rest[-n:] if n <= len(rest) else cores[-n:]
    return sorted(pick)


SAMPLE_PERIOD = 1_000_000  # perf record -c: one sample per 10^6 events, so a thread's count is short by < 10^6
PERF_RECORD = ["perf", "record", "-q", "-N", "-B", "-e", "cycles:u", "-e", "instructions:u", "-c", str(SAMPLE_PERIOD)]
# The threads that do SoC work (CPU, peripheral / DMA / timer emulation; tools/bench/README.md), told by
# thread id and name. Start-up, UI / monitor threads and our background compile worker are not SoC work.
VCPU_THREAD = re.compile(r"(CPU \d+|ALL CPUs)/TCG")  # QEMU TCG: the guest runs here (one thread per vCPU, or
# "ALL CPUs/TCG" for single-threaded round-robin TCG, as with -icount); the initial thread is the main loop
RENODE_CPU_THREAD = re.compile(r".+\.cpu\[\d+\]")  # Renode: <machine>.cpu[<n>]; runs tlib and the C# peripherals


def add_comm(thread, comm):
    """Remember a name the thread was seen under (QEMU renames its vCPU thread after creating it)."""
    if comm not in thread["comms"]:
        thread["comms"].append(comm)


def parse_perf_script(text):
    """`perf script -F pid,tid,comm,event,period` of a sampling record (one sample per SAMPLE_PERIOD events) ->
    {(pid, tid): {'comms': [str], 'cycles': int, 'instructions': int}}, every sample counting its period. A thread
    keeps every comm its samples carry, in order of appearance."""
    threads = {}
    for line in text.splitlines():
        m = re.match(r"^\s*(.+?)\s+(\d+)/(\d+)\s+(\d+)\s+(cycles|instructions):", line)
        if m:
            t = threads.setdefault((int(m[2]), int(m[3])), {"comms": [], "cycles": 0, "instructions": 0})
            add_comm(t, m[1])
            t[m[5]] += int(m[4])
    return threads


def is_soc_thread(sim, pid, tid, comms):
    """Whether thread (pid, tid) of `sim`, seen under the names `comms`, does SoC work. Matches by thread id: any
    name seen for the thread counts (perf may attribute all samples to the name a thread had before a rename).
    Ours and Unicorn run the machine on the process's initial thread (ours may add a compile worker); QEMU runs the
    guest on the vCPU thread(s) and devices, timers and DMA on the main-loop thread (the initial one); Renode runs
    the guest and the peripherals on the CPU thread, not on its start-up, monitor or time-source threads."""
    if sim in ("ours", "unicorn"):
        return tid == pid
    if sim in ("qemu", "qemu-icount"):
        return tid == pid or any(VCPU_THREAD.fullmatch(c) for c in comms)
    if sim == "renode":
        return any(RENODE_CPU_THREAD.fullmatch(c) for c in comms)
    raise ValueError(f"no SoC-thread rule for {sim}")


def thread_totals(sim, threads):
    """(all-thread {'cycles', 'instructions'}, SoC-thread cycles) of one run. SoC cycles are 0 when no SoC thread
    got a sample: the work was below one sample period (SAMPLE_PERIOD)."""
    soc = sum(t["cycles"] for (pid, tid), t in threads.items() if is_soc_thread(sim, pid, tid, t["comms"]))
    return {k: sum(t[k] for t in threads.values()) for k in ("cycles", "instructions")}, soc


def parse_schedstat(text):
    """/proc/<pid>/task/<tid>/schedstat -> on-CPU nanoseconds (field 1; user and system time)."""
    return int(text.split()[0])


def parse_psi(text):
    """/proc/pressure/cpu (or a cgroup cpu.pressure) -> {'avg10': float, 'total_us': int} of the 'some' line."""
    for line in text.splitlines():
        if line.startswith("some "):
            kv = dict(x.split("=") for x in line.split()[1:])
            return {"avg10": float(kv["avg10"]), "total_us": int(kv["total"])}
    raise ValueError("no 'some' line in PSI data")


def foreign_stall(host0, host1, own0, own1, wall_s):
    """Share of the run's wall time in which some foreign task waited for a CPU: host 'some' stall minus our
    container's own stall (an approximation: 'some' is not additive), clamped to [0, 1]."""
    if wall_s <= 0:
        return 0.0
    host = host1["total_us"] - host0["total_us"]
    own = own1["total_us"] - own0["total_us"]
    return min(1.0, max(0.0, (host - own) / 1e6 / wall_s))


def stats(samples):
    """median, MAD (median absolute deviation), coefficient of variation (stdev / mean), n, unreliable flag."""
    if not samples:
        return None
    med = statistics.median(samples)
    mad = statistics.median(abs(x - med) for x in samples)
    mean = statistics.fmean(samples)
    cv = statistics.stdev(samples) / mean if len(samples) > 1 and mean else 0.0
    return {"median": med, "mad": mad, "cv": cv, "n": len(samples), "unreliable": cv > CV_UNRELIABLE}


def median_interval(samples, conf=0.95):
    """Distribution-free interval for the median: order statistics (x_(k), x_(n+1-k)) with the largest k such that
    P(Binomial(n, 1/2) < k) <= (1 - conf) / 2; covers the median with probability >= conf. None below 6 samples
    (no such k for conf 0.95)."""
    xs, n = sorted(samples), len(samples)
    tail, k = 0.0, 0
    while k < n and tail + math.comb(n, k) / 2 ** n <= (1 - conf) / 2:
        tail += math.comb(n, k) / 2 ** n
        k += 1
    return (xs[k - 1], xs[n - k]) if k else None


def paired_ratio(config_runs, ours_runs, key):
    """Per-round ratio config / ours of metric `key`, paired by repetition (both ran in the same round, adjacent),
    with its median and 95 % interval; None without a complete pair."""
    ours = {r["rep"]: r[key] for r in ours_runs if r.get(key)}
    ratios = [r[key] / ours[r["rep"]] for r in config_runs if r.get(key) is not None and r["rep"] in ours]
    if not ratios:
        return None
    return {"median": statistics.median(ratios), "interval": median_interval(ratios), "n": len(ratios)}


@functools.lru_cache(maxsize=None)
def s2_acc(iters, status):
    """The acc that s2_mmio.c's run(iters) returns when every UART status read returns `status`: per iteration
    acc = rotl32(acc + status + i, 5), then acc ^= status (32-bit). Reference implementation of s2_mix1/s2_mix2;
    unlike the former `acc += s; acc ^= s` (0 for every constant status) every read value and the loop count
    change the result."""
    acc = 0
    for i in range(iters):
        x = (acc + status + i) & 0xFFFF_FFFF
        acc = (((x << 5) | (x >> 27)) & 0xFFFF_FFFF) ^ status
    return acc


def check_s2(fields, target):
    if target not in S2_UART_STATUS:
        return f"S2: no expected status value for firmware target {target}"
    want = s2_acc(matrix.S2_ITERS, S2_UART_STATUS[target])
    got = fields.get("acc")
    return None if got is not None and int(got, 16) == want else f"S2 acc {got}, expected 0x{want:08x}"


def check_s4(fields):
    got = fields.get("result")
    if got is not None and int(got, 16) == S4_RESULT and fields.get("funcs") == str(matrix.S4_FUNCS):
        return None
    return f"S4 result {got} funcs {fields.get('funcs')}, expected 0x{S4_RESULT:08x} ({matrix.S4_FUNCS} funcs)"


def check_s3(scenario, fields):
    """Event counts must equal the workload constants."""
    if scenario == "S3-multitimer":
        counts = [int(x) for x in fields.get("irqs", "0,0,0").split(",")]
        t0, t1, t2 = counts if len(counts) == 3 else (0, 0, 0)
        # the 40 kHz and 16 kHz timers fire 40 % and 16 % as often as the 100 kHz one: +-1 % of t0, the firmware's own
        # check (s3_multitimer.c). Renode's timers run 0.4 % and 0.6 % slow (tools/bench/README.md, "Fidelity sources").
        if t0 != matrix.S3_TICKS or not (39 * t0 <= 100 * t1 <= 41 * t0 and 15 * t0 <= 100 * t2 <= 17 * t0):
            return f"S3 irqs {fields.get('irqs')}, expected {matrix.S3_TICKS} and 40 % / 16 % of it (+-1 % of the first)"
    for key, want in S3_EXPECT.get(scenario, {}).items():
        if fields.get(key) != want:
            return f"S3 {key} {fields.get(key)}, expected {want}"
    return None


def check_s5(scenario, fields):
    """The kernel's own verify_benchmark passed (correct=1; port.c) at the workload size the matrix builds."""
    if fields.get("correct") != "1" or fields.get("cpu_mhz") != str(matrix.EMBENCH_CPU_MHZ):
        return (f"{scenario}: verify_benchmark correct={fields.get('correct')} cpu_mhz={fields.get('cpu_mhz')}, "
                f"expected correct=1 cpu_mhz={matrix.EMBENCH_CPU_MHZ}")
    return None


def validate(scenario, output, returncode, target):
    """(ok, detail) for one run's console output on firmware target `target`."""
    if "BENCH-END ok" not in output:
        return False, f"no 'BENCH-END ok' (exit status {returncode})"
    if f"BENCH scenario={scenario} " not in output:
        return False, f"no 'BENCH scenario={scenario}' result line"
    if scenario == "S1-coremark":
        missing = [k for k in COREMARK_KNOWN if k not in output]
        errors = [ln for ln in output.splitlines() if "ERROR" in ln and ln.strip() != COREMARK_NO_TIMEBASE]
        if missing or errors:
            return False, f"CoreMark validation: missing {missing}, errors {errors}"
    for bad in ("parallel=bad", "data=bad"):
        if bad in output:
            return False, f"scenario self-check failed: {bad}"
    fields = result_fields(output)
    problem = None
    if scenario.startswith("S2-"):
        problem = check_s2(fields, target)
    elif scenario == "S4-startup":
        problem = check_s4(fields)
    elif scenario.startswith("S3-"):
        problem = check_s3(scenario, fields)
    elif scenario.startswith("S5-"):
        problem = check_s5(scenario, fields)
    return (False, problem) if problem else (True, "")


def result_fields(output):
    """key=value pairs of the 'BENCH scenario=...' line."""
    for line in output.splitlines():
        if line.startswith("BENCH scenario="):
            return dict(kv.split("=", 1) for kv in line.split()[1:] if "=" in kv)
    return {}


def verify_ours(fw, runner, scenarios, timeout=300, run=subprocess.run):
    """Gate statement 3: every scenario of `scenarios` (CPU-only rows, S5) runs on our
    CPU-only machine `runner` from the firmware build `fw` and passes the benchmark's own validation. Returns
    {scenario: problem} for the failures, {} if all pass. No timing, no competitors."""
    failures = {}
    for sc in scenarios:
        elf = pathlib.Path(fw) / matrix.SIMULATORS["ours"] / f"{sc}.elf"
        try:
            r = run([str(runner), *CPU_ONLY_ARGS, str(elf)], capture_output=True, text=True, timeout=timeout)
        except subprocess.TimeoutExpired:
            failures[sc] = f"no result within {timeout} s"
            continue
        ok, detail = validate(sc, r.stdout + r.stderr, r.returncode, matrix.SIMULATORS["ours"])
        if not ok:
            failures[sc] = detail
    return failures


def sim_stats(output):
    """key=int pairs of our simulator's 'SIM-STATS ...' line (u585-cpu-only / u585-bench --stats, untimed runs only), {} if absent."""
    for line in output.splitlines():
        if line.startswith("SIM-STATS "):
            return {k: int(v) for k, v in (kv.split("=", 1) for kv in line.split()[1:])}
    return {}


def renode_script(elf, out_file, info_file):
    """Renode monitor script: STM32L552 + semihosting, load the ELF, virtual time advances immediately when the
    core sleeps (WFI), console to out_file; on 'BENCH-END' write the executed instruction count and quit."""
    return f'''mach create "bench"
machine LoadPlatformDescription @{RENODE_REPL}
sysbus LoadELF @{elf}
emulation SetGlobalAdvanceImmediately true
sysbus.cpu.semihosting.console CreateFileBackend @{out_file} true
python """
import Antmicro.Renode.Hooks.UartHooksExtensions as UartHooks
clr.ImportExtensions(Antmicro.Renode.Hooks.UartHooksExtensions)
bench_machine = monitor.Machine
def bench_end(line):
    open('{info_file}', 'w').write('%d\\n' % bench_machine['sysbus.cpu'].ExecutedInstructions)
    monitor.Parse('quit')
bench_machine['sysbus.cpu.semihosting.console'].AddLineHook(lambda line: 'BENCH-END' in line, bench_end)
"""
start
'''


def qemu_argv(sim, scenario):
    """QEMU argv without the kernel: -icount for the S3 scenarios (guest time) and for the qemu-icount variant."""
    icount = sim == "qemu-icount" or scenario.startswith("S3")
    return QEMU_BASE + (QEMU_ICOUNT if icount else [])


def qemu_args_record(sims, scenarios):
    """Result metadata: per QEMU variant the arguments (without the binary) of the scenario groups it runs, built
    from the same function that builds the commands."""
    rec = {}
    for sim in (s for s in sims if s.startswith("qemu")):
        rec[sim] = {}
        for group, sc in (("S1/S2/S4", "S1-coremark"), ("S3", "S3-timer")):
            rec[sim][group] = (qemu_argv(sim, sc)[1:] if not matrix.na_reason(sim, sc)
                               else f"not run ({matrix.na_reason(sim, sc)})")
    return rec


CONFIG_NAME = re.compile(r"[A-Za-z0-9_.-]+")
ENV_ASSIGN = re.compile(r"[A-Za-z_][A-Za-z0-9_]*=.*")


def config_cell(name):
    """Cell (simulator column) name of `--ours-config NAME=...`: our simulator in configuration NAME."""
    return f"ours[{name}]"


def is_config(s):
    return s.startswith("ours[") and s.endswith("]")


def sim_of(s):
    """The simulator a cell runs: 'ours' for a configuration cell ours[NAME], else the cell name itself."""
    return "ours" if is_config(s) else s


def parse_ours_configs(specs):
    """`--ours-config NAME=ARGS` values -> {cell name: {'env': {VAR: value}, 'args': [arg]}} in the given order.
    ARGS is split like a shell command line; leading VAR=value words set environment variables (as with `env`),
    the rest are extra arguments of our runner. Raises ValueError for a malformed or repeated NAME or no ARGS."""
    configs = {}
    for spec in specs:
        name, sep, args = spec.partition("=")
        if not sep or not CONFIG_NAME.fullmatch(name):
            raise ValueError(f"--ours-config {spec!r}: expected NAME=ARGS with NAME of [A-Za-z0-9_.-]")
        words = shlex.split(args)
        if not words:
            raise ValueError(f"--ours-config {spec!r}: no arguments or variables, the cell would repeat ours")
        n_env = next((i for i, w in enumerate(words) if not ENV_ASSIGN.fullmatch(w)), len(words))
        cell = config_cell(name)
        if cell in configs:
            raise ValueError(f"--ours-config {name!r} given twice")
        configs[cell] = {"env": dict(w.split("=", 1) for w in words[:n_env]), "args": words[n_env:]}
    return configs


def sim_command(sim, scenario, elf, workdir, stats=False, config=None):
    """argv for one run (stats: ours with `--stats`, never for timed runs) plus where its console output and (optional) guest instruction count end up.
    `config` (ours only, from parse_ours_configs): its variables go through `env` (which execs, so the runner keeps
    the pid and its initial thread stays the SoC thread), its arguments before the ELF."""
    if config and sim != "ours":
        raise ValueError(f"configuration cells run ours, not {sim}")
    if sim in ("qemu", "qemu-icount"):
        return qemu_argv(sim, scenario) + ["-kernel", str(elf)], None, None
    if sim == "renode":
        out, info, script = workdir / "console.txt", workdir / "insns.txt", workdir / "run.resc"
        script.write_text(renode_script(elf, out, info))
        return ["renode", "--disable-gui", "-P", "-1", "--plain", "-e", f"include @{script}"], out, info
    if sim == "unicorn":
        return [str(UNICORN_BIN), str(elf)], None, None
    if sim == "ours":
        runner, args = (OURS_CPU_ONLY_BIN, CPU_ONLY_ARGS) if cpu_only(scenario) else (OURS_BENCH_BIN, [])
        env = [f"{k}={v}" for k, v in (config or {}).get("env", {}).items()]
        extra = (config or {}).get("args", [])
        return ([*(["env", *env] if env else []), str(runner), *args, *extra, *(["--stats"] if stats else []),
                 str(elf)], None, None)
    raise ValueError(f"no runner for {sim}")


def fmt_metric(value, method):
    if value is None:
        return "-"
    return f"{value / 1e9:.2f} Gc" if method == "cycles" else f"{value:.2f} s"


METRICS = (("primary", "SoC threads"), ("secondary", "all threads"))  # cell key, scope
MEMORY_KEY = "peak_rss_kb"  # cell key of the peak memory statistics
CELL_W = 36


def realtime_factor(scenario_cells, wall_s):
    """Simulated time / wall time of one run. The simulated time of a scenario is the same for every simulator
    (identical firmware) and taken from ours' SIM-STATS `sim_ps` of the scenario; None while ours has none."""
    sim_ps = ((scenario_cells.get("ours") or {}).get("sim_stats") or {}).get("sim_ps")
    return sim_ps / 1e12 / wall_s if sim_ps and wall_s else None


def scenario_width(scenarios):
    """Width of the scenario column: 14, or wider for the S5 kernel rows (`S5-sglib-combined`)."""
    return max([14] + [len(sc) + 1 for sc in scenarios])


def expand_scenarios(names):
    """`--scenarios` names with groups (matrix.GROUPS, e.g. S5-embench) replaced by their rows, in order, no repeats."""
    rows = [row for name in names for row in matrix.GROUPS.get(name, [name])]
    return list(dict.fromkeys(rows))


def summary(result):
    """Text tables: per metric (primary: SoC threads, secondary: all threads) per scenario and simulator the
    median, its ratio to the reference simulator, the CV ('!' = unreliable) and the real-time factor (simulated
    time / wall time), then ours / competitor; N/A cells explicit. The secondary table appears when the result
    has it; the peak-RSS table (memory_table) follows when it has peak memory."""
    method = result["method"]["primary"]
    tables = [metric_table(result, key, scope, method) for key, scope in METRICS
              if any(c.get(key) for cells in result["cells"].values() for c in cells.values())]
    if any(c.get(MEMORY_KEY) for cells in result["cells"].values() for c in cells.values()):
        tables.append(memory_table(result))
    na = [f"  {sc} / {s}: {c['na']}" for sc in result["scenarios"] for s in result["simulators"]
          for c in [result["cells"][sc][s]] if c.get("na")]
    src = result.get("competitors_from")
    mark = [f"NOT PUBLISHABLE (ours-only run): competitors from run {src['run']}, {src['date']} "
            "(not a same-session ratio)"] if src else []
    configs = [s for s in result["simulators"] if is_config(s)]
    if configs:
        mark.append(f"NOT PUBLISHABLE (configuration cells {', '.join(configs)}): an A/B of our configurations")
        tables.append(config_table(result, configs))
    return "\n\n".join(mark + tables + ["N/A:\n" + "\n".join(na)]) + "\n"


def config_table(result, configs):
    """Per scenario and configuration cell: config / ours of the primary metric and of the SoC threads'
    instructions, each the median of the per-round ratios with its 95 % interval (the A/B figure,
    tools/bench/README.md "Runs that are not published")."""
    w = scenario_width(result["scenarios"])

    def fmt(r):
        if not r:
            return "-"
        iv = r["interval"]
        if not iv:
            return f"{r['median']:.4f} n={r['n']} (no interval)"
        return f"{r['median']:.4f} [{iv[0]:.4f}, {iv[1]:.4f}] n={r['n']}"

    lines = [f"configuration / ours, paired per round (median of the per-round ratios [95 % interval]; "
             f"{result['method']['primary']} and instructions of the SoC threads; below 1: the configuration is lower)"]
    for sc in result["scenarios"]:
        for s in configs:
            vs = (result["cells"][sc].get(s) or {}).get("vs_ours")
            if vs is not None:
                lines.append(f"{sc:<{w}}{s:<16}{result['method']['primary']} {fmt(vs['primary'])}  "
                             f"instructions {fmt(vs['soc_instructions'])}")
    return "\n".join(lines)


def metric_table(result, key, scope, method):
    sims = result["simulators"]
    w = scenario_width(result["scenarios"])
    head = f"{'scenario':<{w}}" + "".join(f"{s:<{CELL_W}}" for s in sims)
    lines = [f"{key} metric, {scope}: {method} (median; ratio to {matrix.REFERENCE}; CV; rt = real-time factor, "
             "simulated time / wall time, simulated time from ours' SIM-STATS sim_ps of the scenario)",
             head, "-" * len(head)]
    for sc in result["scenarios"]:
        cells = result["cells"][sc]
        ref = (cells.get(matrix.REFERENCE) or {}).get(key)
        row = f"{sc:<{w}}"
        for s in sims:
            c = cells[s]
            if c.get("na"):
                row += f"{'N/A':<{CELL_W}}"
                continue
            p = c.get(key)
            if not p:
                row += f"{'FAILED':<{CELL_W}}"
                continue
            ratio = f"{p['median'] / ref['median']:.2f}x" if ref and ref["median"] else "-"
            rt = c.get("realtime_factor")
            cell = (f"{ratio} {fmt_metric(p['median'], method)} {100 * p['cv']:.1f}%" + ("!" if p["unreliable"] else "")
                    + (f" rt {rt:.3g}" if rt else ""))
            row += f"{cell:<{CELL_W}}"
        lines.append(row)
    return "\n".join(lines + ours_ratios(result, key, f"{key} metric, {scope}; below 1: ours is faster"))


def memory_table(result):
    """Peak RSS per scenario and simulator: median over the runs, ratio to the reference simulator, CV, then
    ours / competitor (tools/bench/README.md "Peak memory")."""
    sims = result["simulators"]
    w = scenario_width(result["scenarios"])
    head = f"{'scenario':<{w}}" + "".join(f"{s:<{CELL_W}}" for s in sims)
    lines = [f"peak RSS: VmHWM of the simulator's processes (median; ratio to {matrix.REFERENCE}; CV)",
             head, "-" * len(head)]
    for sc in result["scenarios"]:
        cells = result["cells"][sc]
        ref = (cells.get(matrix.REFERENCE) or {}).get(MEMORY_KEY)
        row = f"{sc:<{w}}"
        for s in sims:
            c, p = cells[s], cells[s].get(MEMORY_KEY)
            if c.get("na"):
                cell = "N/A"
            elif not p:
                cell = "-"
            else:
                ratio = f"{p['median'] / ref['median']:.2f}x" if ref and ref["median"] else "-"
                cell = f"{ratio} {p['median'] / 1024:.1f} MB {100 * p['cv']:.1f}%" + ("!" if p["unreliable"] else "")
            row += f"{cell:<{CELL_W}}"
        lines.append(row)
    return "\n".join(lines + ours_ratios(result, MEMORY_KEY, "peak RSS; below 1: ours uses less"))


def ours_ratios(result, key, caption):
    """'ours / competitor' per scenario where ours and the competitor both have the metric (the main figure,
    tools/bench/README.md); `caption` is the parenthesis of the heading."""
    lines = []
    w = scenario_width(result["scenarios"])
    for sc in result["scenarios"]:
        cells = result["cells"][sc]
        ours = (cells.get("ours") or {}).get(key)
        if not ours:
            continue
        ratios = [f"{s} {ours['median'] / p['median']:.2f}x" for s in result["simulators"] if s != "ours"
                  and not is_config(s)
                  for p in [(cells[s] or {}).get(key)] if p and p["median"]]
        if ratios:
            lines.append(f"{sc:<{w}}ours / " + ", ".join(ratios))
    return ["", f"ours / competitor ({caption}):"] + lines if lines else []


def perf_metrics(sim, script):
    """Run metrics from the `perf script` output of one run. A recording that lost samples fails the run."""
    if "LOST" in script:
        raise RuntimeError("perf record lost samples")
    threads = parse_perf_script(script)
    total, soc = thread_totals(sim, threads)
    return {"cycles": soc, "cycles_all": total["cycles"], "instructions": total["instructions"],
            "soc_instructions": sum(t["instructions"] for (pid, tid), t in threads.items()
                                    if is_soc_thread(sim, pid, tid, t["comms"])),
            "threads": {f"{pid}/{tid} {'|'.join(t['comms'])}": t["cycles"] for (pid, tid), t in threads.items()}}


def schedstat_metrics(sim, polled):
    """Fallback without perf: on-CPU seconds of the SoC threads from the schedstat poll ({(pid, tid): {'comms',
    'ns'}}); the all-thread figure is the run's rusage CPU time (`cpu_s`)."""
    return {"soc_cpu_s": sum(t["ns"] for (pid, tid), t in polled.items()
                             if is_soc_thread(sim, pid, tid, t["comms"])) / 1e9}


def finish_cell(cell, scenario_cells, use_perf):
    """Per-cell statistics of its runs (no-op for a cell without runs or a failed one)."""
    runs = cell.get("runs") or []
    if not runs or cell.get("failed"):
        return
    soc_key, all_key = ("cycles", "cycles_all") if use_perf else ("soc_cpu_s", "cpu_s")
    cell["primary"] = stats([r[soc_key] for r in runs if r[soc_key] is not None])
    cell["secondary"] = stats([r[all_key] for r in runs if r[all_key] is not None])
    for k in ("wall_s", "cpu_s", "instructions", "soc_instructions", MEMORY_KEY):
        cell[k] = stats([r[k] for r in runs if r.get(k) is not None])
    wall = cell["wall_s"]["median"]
    gi = cell.get("guest_instructions")
    cell["guest_mips"] = gi / wall / 1e6 if gi else None
    cell["realtime_factor"] = realtime_factor(scenario_cells, wall)


# ---------------------------------------------------------------------------------------------- ours-only

FINGERPRINT_FIELDS = ("cpu_model", "kernel", "logical_cpus", "pinned_cpus", "governor", "boost", "amd_pstate",
                      "memory_limit_bytes")
COMPETITOR_TOOLS = {"qemu": "qemu", "qemu-icount": "qemu", "renode": "renode", "unicorn": "unicorn_engine_crate"}


def reuse_keys(result, sims):
    """The four values a run's competitor cells depend on, as {key: value}: the versions of the tools behind
    `sims`, the bench firmware hash, the harness version (and the primary metric) and the host fingerprint."""
    versions = result["host"]["versions"]
    return {"competitor_version": {COMPETITOR_TOOLS[s]: versions.get(COMPETITOR_TOOLS[s]) for s in sorted(sims)},
            "firmware_hash": result["firmware"]["cache_key"],
            "harness_version": [result.get("harness_version"), result["method"]["primary"]],
            "host_fingerprint": {f: result["host"].get(f) for f in FINGERPRINT_FIELDS}}


def reuse_mismatch(baseline, current, sims):
    """None if the baseline's competitor cells may be reused for `current` (both full result dicts, `current`
    holding host, firmware and method), else a sentence naming the first mismatching key and field."""
    want, have = reuse_keys(baseline, sims), reuse_keys(current, sims)
    for key in want:
        if want[key] == have[key]:
            continue
        if isinstance(want[key], dict):
            field = next(f for f in want[key] if want[key][f] != have[key][f])
            return f"{key} differs in {field}: baseline run has {want[key][field]!r}, now {have[key][field]!r}"
        return f"{key} differs: baseline run has {want[key]!r}, now {have[key]!r}"
    return None


def reuse_refusal(baseline_id, baseline, current, scenarios, sims):
    """Why the baseline's cells of `sims` x `scenarios` cannot be reused, or None."""
    if baseline.get("mode", "full") != "full":
        return f"run {baseline_id} is itself an ours-only run"
    missing = [f"{s}/{sc}" for sc in scenarios for s in sims if s not in baseline["cells"].get(sc, {})]
    if missing:
        return f"cells {missing} are not in run {baseline_id}"
    mismatch = reuse_mismatch(baseline, current, sims)
    return f"run {baseline_id}: {mismatch}" if mismatch else None


def run_id(path):
    return pathlib.Path(path).stem


def find_baseline(results_dir, scenarios, sims):
    """The newest saved result that is not an ours-only run and has a cell (any state) for every requested
    competitor and scenario; None if there is none. Returns (id, result)."""
    for path in sorted(pathlib.Path(results_dir).glob("*.json"), reverse=True):
        r = json.loads(path.read_text())
        if r.get("mode", "full") != "full":
            continue
        if all(s in r.get("simulators", []) and sc in r.get("scenarios", []) for sc in scenarios for s in sims):
            return run_id(path), r
    return None


def reused_cells(baseline, scenarios, sims):
    """Competitor cells of the baseline for `scenarios` x `sims`, each marked with the run they come from."""
    return {sc: {s: dict(baseline["cells"][sc][s], reused=True) for s in sims} for sc in scenarios}


# ---------------------------------------------------------------------------------------------- shell

def log(msg):
    print(f"[bench] {msg}", file=sys.stderr, flush=True)


def sh(cmd, **kw):
    return subprocess.run(cmd, capture_output=True, text=True, check=True, **kw).stdout.strip()


def read(path, default=""):
    try:
        return pathlib.Path(path).read_text()
    except OSError:
        return default


def topology():
    base = pathlib.Path("/sys/devices/system/cpu")
    return {int(p.name[3:]): (p / "topology/thread_siblings_list").read_text()
            for p in base.glob("cpu[0-9]*") if (p / "topology/thread_siblings_list").exists()}


def perf_available():
    """Whether `perf record` + `perf script` yield per-thread cycle samples here (probe: a short run of `true`)."""
    with tempfile.TemporaryDirectory(prefix="perf-probe-") as tmp:
        data = pathlib.Path(tmp) / "probe.data"
        try:
            r = subprocess.run([*PERF_RECORD, "-o", str(data), "--", "true"], capture_output=True, text=True,
                               timeout=30)
        except (OSError, subprocess.TimeoutExpired) as e:
            return False, str(e)
        if r.returncode != 0:
            return False, (r.stderr.strip().splitlines() or [f"exit {r.returncode}"])[0]
        return True, ""


def psi_host():
    return parse_psi(read("/proc/pressure/cpu"))


def psi_own():
    text = read("/sys/fs/cgroup/cpu.pressure")
    return parse_psi(text) if text else {"avg10": 0.0, "total_us": 0}


def wait_for_quiet_host(psi_max, max_wait=600):
    """Block until host CPU pressure (some avg10) is below psi_max %; returns the waited seconds."""
    t0 = time.monotonic()
    while psi_host()["avg10"] >= psi_max and time.monotonic() - t0 < max_wait:
        time.sleep(2)
    return time.monotonic() - t0


def round_order(todo, rep):
    """`todo` in the order of round `rep`: the ours cells (ours and ours[NAME]) of a scenario run in the given order
    in even rounds and reversed in odd rounds, in the same positions, so that no cell of a pair always runs second."""
    if rep % 2 == 0:
        return list(todo)
    ordered = list(todo)
    for sc in dict.fromkeys(c[0] for c in todo):
        at = [i for i, c in enumerate(todo) if c[0] == sc and sim_of(c[1]) == "ours"]
        for i, c in zip(at, reversed([todo[i] for i in at])):
            ordered[i] = c
    return ordered


def run_matrix(runnable, run_cell, cells, elf, a, wait_quiet=wait_for_quiet_host):
    """Validation, then a.reps interleaved timed repetitions, of every runnable cell; fills cells and returns
    {(scenario, sim): failure}. run_cell(sc, s, stats=False) runs one cell; stats=True (ours with `--stats`,
    exact block counters) only in the untimed validation run, which is where `sim_stats` comes from."""
    failed = {}
    for sc, s in runnable:  # validation (untimed)
        r = run_cell(sc, s, stats=True)  # untimed; the only run that collects SIM-STATS
        ok, detail = validate(sc, r["output"], r["returncode"], matrix.SIMULATORS[sim_of(s)])
        log(f"validate {sc:<18} {s:<12} {'ok' if ok else 'FAILED: ' + detail} ({r['wall_s']:.1f} s)")
        cells[sc][s]["validation"] = {"ok": ok, "detail": detail, "fields": result_fields(r["output"]),
                                      "output_tail": r["output"][-2000:]}
        if not ok:
            failed[(sc, s)] = detail
        if s == "unicorn" and ok:
            c = subprocess.run([str(UNICORN_BIN), "--count-instructions", str(elf[("unicorn", sc)])],
                               capture_output=True, text=True)
            m = re.search(r"instructions=(\d+)", c.stderr)
            cells[sc][s]["guest_instructions"] = int(m.group(1)) if m else None
        if s == "renode" and ok:
            cells[sc][s]["guest_instructions"] = r.get("guest_instructions")
        if sim_of(s) == "ours" and ok:
            cells[sc][s]["sim_stats"] = sim_stats(r["output"])
    todo = [c for c in runnable if c not in failed]
    for rep in range(a.reps):
        for sc, s in round_order(todo, rep):
            for attempt in range(a.retries + 1):
                waited = wait_quiet(a.psi_max)
                r = run_cell(sc, s)
                ok, detail = validate(sc, r["output"], r["returncode"], matrix.SIMULATORS[sim_of(s)])
                if not ok:
                    failed[(sc, s)] = f"rep {rep}: {detail}"
                    break
                noisy = r["foreign_stall"] > a.stall_max
                if noisy and attempt < a.retries:
                    cells[sc][s]["discarded"] += 1
                    continue
                run = {k: v for k, v in r.items() if k != "output"}
                run.update({"rep": rep, "waited_s": round(waited, 1), "pressure_flag": noisy})
                cells[sc][s]["runs"].append(run)
                break
            log(f"rep {rep + 1}/{a.reps} {sc:<18} {s:<12} {r['wall_s']:7.2f} s"
                + (f" {r['cycles'] / 1e9:.2f} Gc SoC / {r['cycles_all'] / 1e9:.2f} Gc all" if r.get("cycles") else "")
                + f" stall {100 * r['foreign_stall']:.1f}%")
        todo = [c for c in todo if c not in failed]
    return failed


class Schedstat(threading.Thread):
    """Fallback without perf: polls /proc/<pid>/task/*/schedstat every millisecond and keeps the last on-CPU
    nanoseconds seen per thread (a thread that exits loses its last interval)."""

    def __init__(self, pid):
        super().__init__(daemon=True)
        self.pid, self.threads, self.stop = pid, {}, threading.Event()

    def run(self):
        task = pathlib.Path(f"/proc/{self.pid}/task")
        while not self.stop.is_set():
            for t in task.glob("*"):
                try:
                    thread = self.threads.setdefault((self.pid, int(t.name)), {"comms": [], "ns": 0})
                    add_comm(thread, (t / "comm").read_text().strip())
                    thread["ns"] = parse_schedstat((t / "schedstat").read_text())
                except OSError:
                    pass  # the thread exited between listing and reading
            self.stop.wait(0.001)


PROC = pathlib.Path("/proc")
RSS_POLL_S = 0.005


def child_pids(proc, pid):
    """The direct children of process `pid` (the `children` file of each of its threads; none if it is gone)."""
    found = []
    for t in (proc / str(pid) / "task").glob("*"):
        try:
            found += [int(c) for c in (t / "children").read_text().split()]
        except OSError:
            pass  # the thread exited, or the kernel has no `children` files (CONFIG_PROC_CHILDREN)
    return found


def process_tree(proc, root):
    """`root` and all its descendants alive now, root first."""
    tree, todo = [], [root]
    while todo:
        pid = todo.pop(0)
        tree.append(pid)
        todo += child_pids(proc, pid)
    return tree


def vm_hwm_kb(status):
    """VmHWM (peak resident set, kB) of a /proc/<pid>/status text, None if it has none."""
    m = re.search(r"^VmHWM:\s+(\d+) kB", status, re.M)
    return int(m[1]) if m else None


class PeakRss(threading.Thread):
    """Peak memory of a run: polls the processes below `pid` and keeps, per process, its last VmHWM, the kernel's
    own high-water mark of the resident set, so a poll after the peak sees it (the last poll before the process
    exits is at most `interval` (RSS_POLL_S) late). The peak of the run is the largest of them. Not rusage ru_maxrss: wait4
    reports the maximum over the process and its waited-for descendants, and a forked child starts with the RSS of
    its parent (kept across exec), so the figure would carry the Python harness's own memory, and under `perf
    record` perf's. VmHWM of a process starts at its exec, and a process that execs after a poll (perf's workload,
    forked from perf) replaces its earlier value. `wrapper`: `pid` is a wrapper (perf record) that is not part of
    the measurement; only its descendants count."""

    def __init__(self, pid, wrapper, proc=PROC, interval=RSS_POLL_S):
        super().__init__(daemon=True)
        self.pid, self.wrapper, self.proc, self.interval = pid, wrapper, proc, interval
        self.stop, self.last = threading.Event(), {}

    def sample(self):
        tree = process_tree(self.proc, self.pid)
        for pid in tree[1:] if self.wrapper else tree:
            try:
                kb = vm_hwm_kb((self.proc / str(pid) / "status").read_text())
            except OSError:
                continue  # the process exited between listing and reading
            if kb is not None:
                self.last[pid] = kb

    def run(self):
        while not self.stop.is_set():
            self.sample()
            self.stop.wait(self.interval)

    @property
    def peak_kb(self):
        return max(self.last.values(), default=None)


def measure(sim, argv, cpus, use_perf, timeout, workdir, out_file):
    """One run under taskset. Wall time, rusage CPU time of the whole process tree via wait4, the peak memory of the
    simulator's processes (PeakRss), and the metrics of the SoC threads and of all threads: with perf from one
    `perf record` of per-thread cycle samples, without it from the schedstat poll (SoC threads) and rusage (all)."""
    perf_file = workdir / "perf.data"
    stdout_file = workdir / "stdout.txt"
    cmd = ["taskset", "-c", ",".join(map(str, cpus))]
    if use_perf:
        cmd += [*PERF_RECORD, "-o", str(perf_file), "--"]
    cmd += argv
    host0, own0 = psi_host(), psi_own()
    t0 = time.perf_counter()
    with open(stdout_file, "w") as so:
        # HOME: Renode writes its config below $HOME (the repo root in the dev container)
        proc = subprocess.Popen(cmd, stdout=so, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, cwd=workdir,
                                env=dict(os.environ, HOME=str(workdir)))
        poll = None if use_perf else Schedstat(proc.pid)
        rss = PeakRss(proc.pid, wrapper=use_perf)
        for p in (poll, rss):
            if p:
                p.start()
        timer = threading.Timer(timeout, proc.kill)
        timer.start()
        _, status, ru = os.wait4(proc.pid, 0)
        timer.cancel()
        proc.returncode = os.waitstatus_to_exitcode(status)
        for p in (poll, rss):
            if p:
                p.stop.set()
                p.join()
    wall = time.perf_counter() - t0
    host1, own1 = psi_host(), psi_own()
    metrics = {"cycles": None, "cycles_all": None, "instructions": None, "soc_cpu_s": None, "threads": None}
    if use_perf:
        script = subprocess.run(["perf", "script", "-i", str(perf_file), "--show-lost-events", "-F", "pid,tid,comm,event,period"],
                                capture_output=True, text=True, check=True).stdout
        metrics.update(perf_metrics(sim, script))
    elif poll.threads:
        metrics.update(schedstat_metrics(sim, poll.threads))
    output = read(out_file) if out_file else read(stdout_file)
    return {"wall_s": wall, "cpu_s": ru.ru_utime + ru.ru_stime, "user_s": ru.ru_utime, "sys_s": ru.ru_stime,
            MEMORY_KEY: rss.peak_kb, **metrics,
            "returncode": proc.returncode, "foreign_stall": foreign_stall(host0, host1, own0, own1, wall),
            "host_psi_avg10": host1["avg10"], "output": output}


def host_info(cpus, mem_limit):
    def first_line(cmd):
        try:
            return sh(cmd).splitlines()[0]
        except (OSError, subprocess.CalledProcessError, IndexError):
            return None
    cpuinfo = read("/proc/cpuinfo")
    model = next((ln.split(":", 1)[1].strip() for ln in cpuinfo.splitlines() if ln.startswith("model name")), None)
    lock = read(ROOT / "Cargo.lock")
    m = re.search(r'name = "unicorn-engine"\nversion = "([^"]+)"', lock)
    return {
        "cpu_model": model, "kernel": platform.release(), "logical_cpus": os.cpu_count(),
        "pinned_cpus": cpus, "governor": read("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor").strip(),
        "boost": read("/sys/devices/system/cpu/cpufreq/boost").strip(),
        "amd_pstate": read("/sys/devices/system/cpu/amd_pstate/status").strip(),
        "perf_event_paranoid": read("/proc/sys/kernel/perf_event_paranoid").strip(),
        "memory_limit_bytes": mem_limit, "loadavg_start": read("/proc/loadavg").strip(),
        "psi_cpu_start": read("/proc/pressure/cpu").strip(),
        "versions": {"qemu": first_line(["qemu-system-arm", "--version"]),
                     "renode": first_line(["renode", "--version"]),
                     "unicorn_engine_crate": m.group(1) if m else None,
                     "arm_none_eabi_gcc": first_line(["arm-none-eabi-gcc", "-dumpversion"]),
                     "perf": first_line(["perf", "--version"]),
                     "python": platform.python_version()},
        "env_image": os.environ.get("SIM_ENV_IMAGE"),
    }


def git_commit():
    try:
        commit = sh(["git", "rev-parse", "HEAD"], cwd=ROOT)
        dirty = bool(sh(["git", "status", "--porcelain", "--untracked-files=no"], cwd=ROOT))
    except (OSError, subprocess.CalledProcessError):
        return "unknown", True
    return commit, dirty


def build():
    fw = pathlib.Path(subprocess.run([sys.executable, "-I", str(ROOT / "legacy/bench/build.py")], check=True,
                                     stdout=subprocess.PIPE, text=True).stdout.strip().splitlines()[-1])
    subprocess.run(["cargo", "build", "-q", "--release", "-p", "oracle-unicorn", "--bin", "bench-unicorn",
                    "-p", "sim-board-stm32u585", "--bin", "u585-cpu-only", "--bin", "u585-bench"], cwd=ROOT, check=True)
    return fw, json.loads((fw / "manifest.json").read_text())


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--reps", type=int, default=7)
    ap.add_argument("--sims", default=",".join(matrix.COMPETITORS))
    ap.add_argument("--scenarios", default=",".join(matrix.DEFAULT_SCENARIOS))
    ap.add_argument("--cores", type=int, default=2, help="physical cores to pin each run to")
    ap.add_argument("--psi-max", type=float, default=10.0, help="max host CPU pressure (some avg10, %%) to start a run")
    ap.add_argument("--stall-max", type=float, default=0.05, help="max foreign CPU stall share during a run")
    ap.add_argument("--retries", type=int, default=3, help="repeats of a run discarded for CPU pressure")
    ap.add_argument("--timeout", type=float, default=900)
    ap.add_argument("--no-save", action="store_true")
    ap.add_argument("--ours-only", action="store_true",
                    help="run only ours; competitor cells from the last full run (or --baseline) if versions, firmware "
                         "hash, harness version and host fingerprint match; the result is not publishable")
    ap.add_argument("--baseline", help="--ours-only: result file whose competitor cells are reused (default: the "
                                       "newest full result in bench/results covering the requested cells)")
    ap.add_argument("--ours-config", action="append", default=[], metavar="NAME=ARGS",
                    help="add the cell ours[NAME]: our simulator (same binary) with extra runner ARGS; leading VAR=value "
                         "words set environment variables; repeatable; run next to ours in every round, in alternating order; the"
                         "result is not publishable")
    a = ap.parse_args(argv)
    try:
        configs = parse_ours_configs(a.ours_config)
    except ValueError as e:
        sys.exit(str(e))
    sims = [s for s in a.sims.split(",") if s]
    scenarios = expand_scenarios([s for s in a.scenarios.split(",") if s])
    unknown = (set(sims) - set(matrix.SIMULATORS)) | (set(scenarios) - set(matrix.SCENARIOS))
    if unknown:
        sys.exit(f"unknown simulator/scenario: {sorted(unknown)}")
    if "ours" not in sims:
        sims.append("ours")  # always listed: N/A until our simulator runs
    sims[sims.index("ours") + 1:sims.index("ours") + 1] = list(configs)  # each config cell right after ours

    log("building firmware and the Unicorn runner")
    fw, manifest = build()
    cpus = choose_cpus(physical_cores(topology()), a.cores)
    use_perf, why = perf_available()
    method = {"primary": "cycles" if use_perf else "cpu_time",
              "primary_scope": "SoC threads: the threads that run the CPU and the peripheral / DMA / timer models",
              "secondary_scope": "all threads of the simulator process",
              "counters": f"perf record -e cycles:u -e instructions:u -c {SAMPLE_PERIOD} (user space; per-thread sums "
                          "of the samples' periods, each thread short by < one period)" if use_perf else None,
              "soc_thread_rule": {"ours": "initial thread (tid == pid)", "unicorn": "initial thread (tid == pid)",
                                  "qemu": f"initial thread (main loop) + comm {VCPU_THREAD.pattern}",
                                  "qemu-icount": f"initial thread (main loop) + comm {VCPU_THREAD.pattern}",
                                  "renode": f"comm {RENODE_CPU_THREAD.pattern}"},
              "fallback_reason": None if use_perf else why,
              "cpu_time": "SoC: schedstat on-CPU time (user + system) of the SoC threads, polled every 1 ms; "
                          "all: wait4 rusage ru_utime + ru_stime of the run's process tree",
              "pinning": f"taskset -c {','.join(map(str, cpus))} (one thread per physical core, no SMT sibling)",
              "qemu_args": qemu_args_record(sims, scenarios),
              "renode": "--disable-gui -P -1, stm32l552-bench.repl, SetGlobalAdvanceImmediately true",
              "psi_max_avg10": a.psi_max, "stall_max": a.stall_max, "cv_unreliable": CV_UNRELIABLE}
    log(f"pinned to CPUs {cpus}; primary metric: {method['primary']}" + (f" (perf unavailable: {why})" if why else ""))
    mem = read("/sys/fs/cgroup/memory.max").strip()
    info = host_info(cpus, int(mem) if mem.isdigit() else mem)

    competitors = [s for s in sims if sim_of(s) != "ours"]
    baseline_id = baseline = None
    if a.ours_only:
        if a.baseline:
            baseline_id, baseline = run_id(a.baseline), json.loads(pathlib.Path(a.baseline).read_text())
        else:
            found = find_baseline(RESULTS, scenarios, competitors)
            if not found:
                sys.exit("ours-only refused: no full result in bench/results covers the requested competitor cells; "
                         "run a full `./x bench` first")
            baseline_id, baseline = found
        current = {"host": info, "firmware": {"cache_key": manifest["cache_key"]}, "method": method,
                   "harness_version": HARNESS_VERSION}
        why_not = reuse_refusal(baseline_id, baseline, current, scenarios, competitors)
        if why_not:
            sys.exit(f"ours-only refused: {why_not}")
        log(f"ours-only: competitor cells from run {baseline_id}")

    elf = {(c["target"], c["scenario"]): fw / c["elf"] for c in manifest["cells"]}
    cells = {sc: {} for sc in scenarios}
    runnable = []
    for sc in scenarios:
        for s in ([s for s in sims if sim_of(s) == "ours"] if baseline else sims):
            na = matrix.na_reason(sim_of(s), sc)
            target = matrix.SIMULATORS[sim_of(s)]
            cells[sc][s] = {"target": target, "na": na}
            if not na:
                cells[sc][s].update({"elf": str(elf[(target, sc)].relative_to(fw)),
                                     "elf_sha256": next(c["sha256"] for c in manifest["cells"]
                                                        if (c["target"], c["scenario"]) == (target, sc)),
                                     "runs": [], "discarded": 0})
                runnable.append((sc, s))

    with tempfile.TemporaryDirectory(prefix="bench-") as tmp:
        tmp = pathlib.Path(tmp)

        def run_cell(sc, s, stats=False):
            work = tmp / f"{sc}-{s}"
            shutil.rmtree(work, ignore_errors=True)
            work.mkdir()
            argv, out_file, insn_file = sim_command(sim_of(s), sc, elf[(matrix.SIMULATORS[sim_of(s)], sc)], work, stats,
                                                           configs.get(s))
            r = measure(sim_of(s), argv, cpus, use_perf, a.timeout, work, out_file)
            if insn_file and read(insn_file).strip().isdigit():
                r["guest_instructions"] = int(read(insn_file))
            return r

        failed = run_matrix(runnable, run_cell, cells, elf, a)

    for (sc, s), detail in failed.items():
        cells[sc][s]["failed"] = detail
    for sc in scenarios:
        for s in sims:
            if s in cells[sc]:
                finish_cell(cells[sc][s], cells[sc], use_perf)
    if baseline:  # the competitor cells keep their statistics (and real-time factors) from their own run
        for sc, row in reused_cells(baseline, scenarios, competitors).items():
            cells[sc].update(row)
    soc_key = "cycles" if use_perf else "soc_cpu_s"
    for sc in scenarios:  # the A/B figure: per-round ratio to ours, paired by repetition
        for s in configs:
            cell, ours = cells[sc][s], cells[sc]["ours"]
            if cell.get("runs") and ours.get("runs") and not cell.get("failed") and not ours.get("failed"):
                cell["vs_ours"] = {"primary": paired_ratio(cell["runs"], ours["runs"], soc_key),
                                   "soc_instructions": paired_ratio(cell["runs"], ours["runs"], "soc_instructions")}

    commit, dirty = git_commit()
    now = datetime.datetime.now(datetime.timezone.utc)
    result = {"schema": 3, "harness_version": HARNESS_VERSION,
              "mode": "ours-only" if baseline else "full",
              # published runs are full, interleaved, alone and of the default configuration (tools/bench/README.md)
              "publishable": not baseline and not configs,
              **({"competitors_from": {"run": baseline_id, "date": baseline["created"][:10]}} if baseline else {}),
              "created": now.isoformat(timespec="seconds"), "commit": commit, "dirty": dirty,
              "firmware": {"cache_key": manifest["cache_key"], "gcc": manifest["gcc"], "cflags": manifest["cflags"],
                           "coremark": manifest["coremark"], "embench": manifest["embench"]},
              "reps": a.reps, "method": method, "host": info, "simulators": sims, "scenarios": scenarios,
              "scenario_descriptions": {sc: matrix.SCENARIOS[sc][2] for sc in scenarios},
              "na_reasons": {f"{s}/{sc}": matrix.na_reason(sim_of(s), sc) for sc in scenarios for s in sims
                             if matrix.na_reason(sim_of(s), sc)},
              "ours_configs": configs,
              "cells": cells, "host_end": {"loadavg": read("/proc/loadavg").strip(),
                                           "psi_cpu": read("/proc/pressure/cpu").strip()}}
    text = summary(result)
    print(text)
    if not a.no_save:
        RESULTS.mkdir(parents=True, exist_ok=True)
        stem = f"{now.strftime('%Y%m%dT%H%M%SZ')}-{commit[:12]}" + ("-ours-only" if baseline else "")
        (RESULTS / f"{stem}.json").write_text(json.dumps(result, indent=1) + "\n")
        (RESULTS / f"{stem}.txt").write_text(text)
        log(f"wrote bench/results/{stem}.json and .txt")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
