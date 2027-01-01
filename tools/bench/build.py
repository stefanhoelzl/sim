#!/usr/bin/env python3
"""The benchmark ELFs (specs/architecture/benchmarks.md, "The benchmark firmware"), taken from 13e771fc7:legacy/bench/build.py: CoreMark,
the 19 kernels of Embench-IoT 1.0, membench's data parts, membench-code, and membench-registers
(specs/architecture/benchmarks.md, "membench"), the test firmware of code in RAM (specs/architecture/benchmarks.md,
"The test firmware of code in RAM"), irqbench's SVC kernels and interrupt kernels
(specs/architecture/benchmarks.md, "irqbench"), sigbench's kernels (specs/architecture/benchmarks.md, "sigbench"),
fpbench's hard-float kernels (specs/architecture/benchmarks.md, "fpbench"), and dmabench's
(specs/architecture/benchmarks.md, "dmabench"), built
natively with the pinned arm-none-eabi-gcc of its tool module (tools/tool/arm_gcc.py), installed on first use. Each ELF
links its target's memory.ld, then a section layout of bench/firmware/common/: sections-ram.ld for membench-code,
sections.ld for the others.

  tools/bench/build.py [--bench TARGET]

Without arguments: the gate's build on sim's platform layer, its bench machine's memories, Embench's CPU_MHZ 1, CoreMark
at 10 iterations, MEMBENCH_SCALE 1. With --bench: the competitor benchmark's build (specs/architecture/benchmarks.md)
on the platform layer bench/firmware/targets/TARGET, CPU_MHZ 600, 3000 iterations, MEMBENCH_SCALE 600 for membench's
kernels and 150 for its mixes (10 for membench-registers', BENCH_MEMBENCH_SCALE's own for irqbench's and sigbench's,
each kernel's own for irqbench's interrupt kernels, fpbench's, and dmabench's), and the empty window empty.elf
(empty-port/). A platform layer's trigger.c, where it has one, links into every ELF of its target.

CoreMark and Embench are fetched at the commits of sources/manifest.toml (coremark-git, embench-iot-git) into the
source cache cache/src-aside/<name>-<commit> of the tool cache (the container's /cache/src-aside); only the compiler
and the linker run on them. The ELFs go to bench/<key>/<benchmark>.elf of the tool cache with a manifest.json; the key
is the sha256 of bench/firmware/, this script, both commits, the compiler's version, and the build's target and sizes,
so a cached key is never rebuilt. It prints the directory; the gate and `./x bench` import this file and call
`elf_dir()`, reference.py `elf_dir(TARGET)`. A failure is one line on stderr (BuildError for an importer), the failed
command's output in target/bench-build.log, and exit 1.
"""
import hashlib, json, pathlib, shutil, subprocess, sys, tomllib, uuid

ROOT = pathlib.Path(__file__).resolve().parents[2]
if str(ROOT / "tools") not in sys.path:  # for the package tool
    sys.path.insert(0, str(ROOT / "tools"))
from tool import arm_gcc, cache  # noqa: E402
from tool.install import ToolError  # noqa: E402

FW = ROOT / "bench/firmware"
CACHE = cache.root()  # the tool cache
SOURCES = CACHE / "cache" / "src-aside"
OUT = CACHE / "bench"
LOG = ROOT / "target" / "bench-build.log"
TARGET = "sim"  # the gate's platform layer, bench/firmware/targets/<TARGET>/
CFLAGS = ["-mcpu=cortex-m33", "-mthumb", "-mfloat-abi=soft", "-O2", "-g", "-std=gnu11", "-Wall", "-Wextra",
          "-Werror", "-ffreestanding", "-fno-common"]
# fpbench's: hard float on the Cortex-M33's FPU. No sum is fused but where the source says so (bench/firmware/fpbench/
# fpbench.h), and a square root is an instruction, not a call of the library that sets errno.
FP_CFLAGS = [*(f for f in CFLAGS if f != "-mfloat-abi=soft"), "-mfpu=fpv5-sp-d16", "-mfloat-abi=hard",
             "-ffp-contract=off", "-fno-math-errno"]
LDFLAGS = ["-nostartfiles", "--specs=nano.specs", "-Wl,--gc-sections", "-Wl,--no-warn-rwx-segments"]
COREMARK_FILES = ["core_list_join.c", "core_main.c", "core_matrix.c", "core_state.c", "core_util.c"]
COREMARK_ITERATIONS = 10
# Embench's CPU_MHZ: 1, a workload, never a score (the note); WARMUP_HEAT is Embench's default.
EMBENCH_DEFINES = {"CPU_MHZ": 1, "WARMUP_HEAT": 1}
# The competitor benchmark's build (specs/architecture/benchmarks.md, "Decisions"): QEMU's shortest window about 0.54 s.
BENCH_COREMARK_ITERATIONS = 3000
BENCH_EMBENCH_DEFINES = {"CPU_MHZ": 600, "WARMUP_HEAT": 1}
BENCH_TARGETS = ["sim", "qemu-an505", "renode-l552", "unicorn"]
# Embench's kernels: {the benchmark's name, embench-<kernel>: the kernel's directory in Embench's src/}.
EMBENCH_KERNELS = {f"embench-{k}": k for k in [
    "aha-mont64", "crc32", "cubic", "edn", "huffbench", "matmult-int", "minver", "nbody", "nettle-aes", "nettle-sha256",
    "nsichneu", "picojpeg", "qrduino", "sglib-combined", "slre", "st", "statemate", "ud", "wikisort"]}
# membench (bench/firmware/membench/): per part, its kernels in the order of the mix's sequence, each with its calls per
# unit of MEMBENCH_SCALE (as Embench's LOCAL_SCALE_FACTOR), which size the window of the kernel's ELF in the gate's
# build to about 4 M guest cycles (specs/planned/memory-access/membench-data-report.md at 53b89502d); registers' to
# about 1 M accesses to the bench peripherals (specs/planned/memory-access/bench-peripherals-competitors-report.md at
# 53b89502d). The mix's repeat counts are frozen in its source, main_<part>.c.
MEMBENCH_PARTS = {
    "system": {"queue": 60, "stream": 49, "lists": 68, "alloc": 65, "packets": 51, "calls": 90, "copies": 79,
               "interpreter": 40},
    "arrays": {"dot": 8, "biquad": 15, "fft": 21, "strided": 8, "cipher": 61, "hash": 13, "bignum": 25, "pixels": 12},
    "registers": {"poll-short": 1700, "timebase": 3000, "status": 2000, "items": 2000, "writes": 2600, "config": 5700},
}
# Per part, kernels with an ELF of their own outside the part's mix: registers' poll-long, one wait of 108 us, 2 170 reads,
# per poll, which any share in the mix would fill with one spinning read (specs/architecture/benchmarks.md,
# "Decisions").
MEMBENCH_SOLO = {"registers": {"poll-long": 29}}
# Each kernel's ELF: its entry points' prefix in membench.h (a hyphen of its name an underscore), its calls per unit,
# and its part.
MEMBENCH_KERNELS = {f"membench-{part}-{k}": (f"{part}_{k.replace('-', '_')}", calls, part)
                    for parts in (MEMBENCH_PARTS, MEMBENCH_SOLO)
                    for part, kernels in parts.items() for k, calls in kernels.items()}
MEMBENCH_MIXES = {f"membench-{part}": [f"membench-{part}-{k}" for k in kernels]
                  for part, kernels in MEMBENCH_PARTS.items()}
# membench-registers (specs/architecture/benchmarks.md, "membench"): its kernels and its mix, on the bench peripherals
# at the fixed base 0x4040_0000. Out of MEMBENCH; common.BENCHMARKS holds it after MEMBENCH_CODE since sim has the
# bench peripherals (crates/sim-model-bench/src/machine.rs, "A target per block"), and common.verdict checks
# their lines.
MEMBENCH_REGISTERS = [b for b in [*MEMBENCH_KERNELS, *MEMBENCH_MIXES] if b.startswith("membench-registers")]
MEMBENCH = [b for b in [*MEMBENCH_KERNELS, *MEMBENCH_MIXES] if b not in MEMBENCH_REGISTERS]
# membench-code (specs/architecture/benchmarks.md, "membench"): each ELF of the system part, under the part name code,
# linked with common/sections-ram.ld so that its code runs from RAM: {its name: the membench ELF it links}. Out of
# MEMBENCH; common.BENCHMARKS holds it after MEMBENCH (specs/planned/memory-access/code-in-ram.md at 53b89502d).
MEMBENCH_CODE = {**{f"membench-code-{k}": f"membench-system-{k}" for k in MEMBENCH_PARTS["system"]},
                 "membench-code": "membench-system"}
# irqbench (specs/architecture/benchmarks.md, "irqbench"; bench/firmware/irqbench/): the SVC kernels, each built from
# membench/main_kernel.c with {its name: (its entry points' prefix in irqbench.h, its calls per unit of its
# MEMBENCH_SCALE)}, then the mix, built from main_irqbench.c with the repeat counts of its source (None). The calls size
# each kernel's window in the gate's build to about 4 M instructions on QEMU -icount, as membench's to about 4 M guest
# cycles (specs/planned/exceptions/irqbench-report.md at 53b89502d). In common.BENCHMARKS, after membench's, since sim
# takes an SVC (specs/architecture/exceptions.md, "Taking an exception"); common.verdict checks their lines, of
# bench/firmware/irqbench/expected.txt.
IRQBENCH = {**{f"irqbench-{k}": (f"irqbench_{k.replace('-', '_')}", calls)
               for k, calls in {"svc-call": 16200, "svc-number": 23700, "svc-unprivileged": 20500}.items()},
            "irqbench": None}
# irqbench's interrupt kernels (specs/architecture/benchmarks.md), each built from
# membench/main_kernel.c with {its name: (its entry points' prefix in irqbench.h, its calls in the gate's build, its
# MEMBENCH_SCALE in the competitor build)}: PendSV's, then SysTick's, two lists since each enters the benchmarks whole,
# with the feature that makes sim run it. The calls size a window in the gate's build to about 4 M instructions on QEMU
# -icount, or 4 M of sim's cycles by the count of its ticks (25 at 1 kHz, 2 500 at 100 kHz); the scales size it to 0.5 s
# or more on QEMU and to a few seconds on Renode (specs/planned/interrupts/irqbench-interrupts-report.md at f1260dc14).
# Both are in common.BENCHMARKS, after irqbench's, PendSV's first; common.verdict checks their lines, of
# bench/firmware/irqbench/expected.txt.
IRQBENCH_PENDSV = {"irqbench-pendsv-switch": ("irqbench_pendsv_switch", 3400, 4)}
IRQBENCH_SYSTICK = {"irqbench-systick-poll": ("irqbench_systick_poll", 5, 300),
                    "irqbench-systick-wfi": ("irqbench_systick_wfi", 25, 60),
                    "irqbench-systick-preempt": ("irqbench_systick_preempt", 25, 80)}
# What a SysTick kernel's reload derives from (systick_reload; specs/architecture/benchmarks.md, "irqbench's interrupt
# kernels"). Per kernel, a tick's length: sim's cycles, 1 kHz or 100 kHz at 160 MHz, and a competitor's instructions.
# Those of the poll and the preempt kernel are what sim executes between two ticks, counted (specs/planned/interrupts/
# systick-report.md at f1260dc14, "The reloads"); the wfi kernel's 1 600 are guest time that fixes no work.
IRQBENCH_TICKS = {"irqbench-systick-poll": (160_000, 91_415), "irqbench-systick-wfi": (1600, 1600),
                  "irqbench-systick-preempt": (1600, 1143)}
# Per platform layer, SysTick's count in instructions, None where it is a cycle (sim, and Unicorn's layer, built as
# sim's), and what a period has over the reload: 1 count, but none on Renode (measured, the same report).
SYSTICK_COUNTS = {"sim": (None, 1), "qemu-an505": (50, 1), "renode-l552": (100, 0), "unicorn": (None, 1)}
# sigbench (specs/architecture/benchmarks.md, "sigbench"; bench/firmware/sigbench/): its six kernels, each built
# from membench/main_kernel.c with {its name: (its entry points' prefix in sigbench.h, its calls per unit of its
# MEMBENCH_SCALE)}, then the mix of all but serial, built from main_sigbench.c with the repeat counts of its source
# (None). The calls size each kernel's window in the gate's build to about 4 M bench cycles, a whole call at least, as
# membench's. In common.BENCHMARKS, after irqbench's, with sim's bench models (connections feature 7); common.verdict
# checks their lines, of bench/firmware/sigbench/expected.txt.
SIGBENCH = {**{f"sigbench-{k}": (f"sigbench_{k}", calls)
               for k, calls in {"periodic": 1, "deadline": 5, "serial": 1, "sampling": 1, "chain": 4,
                                "clocks": 1}.items()},
            "sigbench": None}
# fpbench (specs/architecture/benchmarks.md, bench/firmware/fpbench/): the hard-float kernels, each built with FP_CFLAGS
# from membench/main_kernel.c with {its name: (its entry points' prefix in fpbench.h, its calls in the gate's build, its
# MEMBENCH_SCALE in the competitor build)}, as IRQBENCH_PENDSV's. The calls size a window in the gate's build to about
# 4 M instructions, the scales to 0.5 s or more on QEMU (specs/planned/floating-point/fpbench-report.md at c819a1fab).
# In common.BENCHMARKS, after sigbench's; common.verdict checks their lines, of bench/firmware/fpbench/expected.txt.
# Unicorn runs all but the switch kernel, as it takes no exception.
FPBENCH = {"fpbench-filter": ("fpbench_filter", 475, 80),
           "fpbench-control": ("fpbench_control", 830, 70),
           "fpbench-matrix": ("fpbench_matrix", 278, 180),
           "fpbench-switch": ("fpbench_switch", 680, 4)}
# dmabench (specs/architecture/benchmarks.md, "dmabench"; bench/firmware/dmabench/): its ten kernels, each built from
# membench/main_kernel.c with {its name: (its entry points' prefix in dmabench.h, its calls in the gate's build, its
# MEMBENCH_SCALE in the competitor build)}, then the mix, built from main_dmabench.c with the repeat counts of its source
# (None), one sequence of about 4.3 s in both builds. The calls size each kernel's window in the gate's build to about
# 4 M bench cycles, a whole call at least; the scales size it to 0.5 s or more on QEMU -icount and to a few seconds on
# Renode, whose time goes with the beats, not with the guest's time (specs/planned/dma/dmabench-report.md at
# 70e57ea9b). In common.BENCHMARKS, last; common.verdict checks their lines, of bench/firmware/dmabench/expected.txt.
DMABENCH = {**{f"dmabench-{k}": (f"dmabench_{k.replace('-', '_')}", calls, scale)
               for k, (calls, scale) in {
                   "copy": (114, 5), "message-irq": (8, 15), "message-poll": (31, 3), "ring-in": (1, 130),
                   "ring-out": (1, 20), "periph": (42, 15), "list": (8, 50), "2d-poll": (50, 2), "2d-irq": (50, 5),
                   "head": (21, 35)}.items()},
            "dmabench": None}
# The ticks of its kernels that a timer of firmware's own starts, in bench cycles: the instructions of a competitor's
# tick follow from the rate of the ELF (systick_reload).
DMABENCH_TICKS = {"dmabench-message-irq": 8000, "dmabench-periph": 8000, "dmabench-head": 48_000}
# The ELFs that use the bench peripherals (specs/architecture/bench-board.md), whose time is the guest's: only sim, QEMU
# -icount, and Renode run them (reference.simulators_of).
BENCH_BOARD = [*MEMBENCH_REGISTERS, *SIGBENCH, *DMABENCH]
# Their rates on the competitors (bench_rate): sim's cycles, those of them without an instruction, and instructions of
# each ELF's window, by rates.py.
RATES = ROOT / "bench/rates.toml"
# The test firmware of code in RAM (bench/firmware/code-in-ram/): never benchmarks.
CODE_IN_RAM = ["code-ram-loaded", "code-self-modifying"]
# The test firmware of the fast path's u585p map (bench/firmware/plainregs/, specs/architecture/benchmarks.md, "The test
# firmware of the u585p map"): never benchmarks; {its name: its defines}.
PLAINREGS = {"plainregs-reads": [], "plainregs-writes": ["-DWRITES"], "plainregs-callback-reads": ["-DCALLBACK"],
             "plainregs-callback-writes": ["-DCALLBACK", "-DWRITES"]}
# MEMBENCH_SCALE of the kernels and of the mixes, as CPU_MHZ 1 and 600; the competitor build's mixes at 150, since at
# 600 the arrays mix is about 4 minutes of guest time (specs/planned/memory-access/membench-data.md at 53b89502d,
# "Changes after the agreement"). A part with scales of its own has them under its name: registers' competitor build
# makes about 10 M accesses to the bench peripherals per ELF, about 7.5 s on Renode
# (specs/planned/memory-access/bench-peripherals-competitors.md at 53b89502d, "Speed"); irqbench's SVC kernels' and
# mix's 1 in both builds, since at 1 the slowest window on Renode, the mix's, is about 4 s already
# (specs/planned/exceptions/irqbench-report.md at 53b89502d), while its interrupt kernels have their scales in their
# lists; sigbench's competitor build sizes each kernel to about 1 s of guest time, and the mix, one sequence of about
# 3.9 s, is 1 in both (specs/planned/connections/sigbench-competitors.md at caefe55d3, "Speed").
# dmabench has its scales in its list.
MEMBENCH_SCALE = {"kernels": 1, "mixes": 1, "irqbench": {"kernels": 1, "mixes": 1},
                  "sigbench": {"kernels": 1, "mixes": 1}}
BENCH_MEMBENCH_SCALE = {"kernels": 600, "mixes": 150, "registers": {"kernels": 10, "mixes": 10},
                        "irqbench": {"kernels": 1, "mixes": 1}, "sigbench": {"kernels": 40, "mixes": 1}}
COMMAND_TIMEOUT = 600  # seconds, of each command


class BuildError(Exception):
    """A failed step: its one line."""


def pin(source_id):
    """(url, commit) of the source SOURCE_ID of sources/manifest.toml."""
    sources = tomllib.loads((ROOT / "sources/manifest.toml").read_text())["source"]
    entry = next(s for s in sources if s["id"] == source_id)
    return entry["url"], entry["revision"].split()[0]


def gcc():
    """arm-none-eabi-gcc of the pinned Arm GNU toolchain, installed first where needed; ToolError where it can't be."""
    return arm_gcc.path() / "bin/arm-none-eabi-gcc"


def run(cmd, cwd=None):
    """The stdout of CMD; a failure writes its output to LOG and raises a BuildError."""
    cmd = [str(c) for c in cmd]
    try:
        r = subprocess.run(cmd, cwd=cwd, stdin=subprocess.DEVNULL, capture_output=True, text=True,
                           timeout=COMMAND_TIMEOUT)
    except (OSError, subprocess.TimeoutExpired) as e:
        raise BuildError(f"{cmd[0]}: {e}") from None
    if r.returncode:
        LOG.parent.mkdir(exist_ok=True)
        LOG.write_text(f"$ {' '.join(cmd)}\n{r.stdout}{r.stderr}")
        raise BuildError(f"{pathlib.Path(cmd[0]).name} exit {r.returncode} (output in {LOG.relative_to(ROOT)})")
    return r.stdout


def hash_tree(d):
    h = hashlib.sha256()
    for p in sorted(x for x in d.rglob("*") if x.is_file()):
        h.update(str(p.relative_to(d)).encode() + b"\0" + p.read_bytes() + b"\0")
    return h.hexdigest()


def cache_key(coremark, embench, gcc, build_sizes):
    blob = json.dumps({"firmware": hash_tree(FW), "build": hashlib.sha256(pathlib.Path(__file__).read_bytes()).hexdigest(),
                       "coremark": coremark, "embench": embench, "gcc": gcc, "sizes": build_sizes}, sort_keys=True)
    return hashlib.sha256(blob.encode()).hexdigest()


def fetch_git(name, url, commit):
    """The source at COMMIT, fetched aside and moved into the source cache in one rename, so an entry that is there
    is whole (13e771fc7:legacy/bench/build.py, corpus/build.py)."""
    dest = SOURCES / f"{name}-{commit}"
    if dest.exists():
        return dest
    tmp = dest.with_name(f".tmp-{dest.name}-{uuid.uuid4().hex[:8]}")
    tmp.mkdir(parents=True)
    try:
        run(["git", "init", "-q"], cwd=tmp)
        run(["git", "remote", "add", "origin", url], cwd=tmp)
        run(["git", "fetch", "-q", "--depth", "1", "origin", commit], cwd=tmp)
        run(["git", "checkout", "-q", "--detach", "FETCH_HEAD"], cwd=tmp)
        try:
            tmp.rename(dest)
        except OSError:
            if not (dest / ".git").exists():
                raise
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    return dest


def link(elf, target, srcs, objs, incs, defs, libs=(), layout="sections.ld", cflags=CFLAGS):
    """ELF from our sources SRCS (with our warnings) and the objects OBJS, on the platform layer TARGET: its memory.ld,
    then the section layout LAYOUT of bench/firmware/common/, compiled with CFLAGS."""
    run([gcc(), *cflags, *defs, *(f"-I{i}" for i in incs), *srcs, *objs, *LDFLAGS,
         "-T", FW / "targets" / target / "memory.ld", "-T", FW / "common" / layout,
         f"-Wl,-Map={elf.with_suffix('.map')}", "-o", elf, *libs])


def compile_upstream(srcs, defs, incs, objdir):
    """Objects of third-party sources, compiled unmodified and without our warnings (their warnings are upstream's)."""
    objdir.mkdir(parents=True, exist_ok=True)
    flags = [f for f in CFLAGS if f not in ("-Wall", "-Wextra", "-Werror")]
    objs = []
    for src in srcs:
        obj = objdir / f"{src.stem}.o"
        run([gcc(), *flags, "-w", *defs, *(f"-I{i}" for i in incs), "-c", src, "-o", obj])
        objs.append(obj)
    return objs


def sizes(target=None):
    """The build: the gate's (TARGET None) or the competitor benchmark's on the platform layer TARGET."""
    if target is None:
        return {"target": TARGET, "iterations": COREMARK_ITERATIONS, "embench": EMBENCH_DEFINES,
                "membench": MEMBENCH_SCALE, "interrupts": dict.fromkeys([*IRQBENCH_PENDSV, *IRQBENCH_SYSTICK], 1),
                "fpbench": dict.fromkeys(FPBENCH, 1), "dmabench": dict.fromkeys(DMABENCH, 1),
                "reloads": reloads(TARGET), "empty": False}
    if target not in BENCH_TARGETS:
        raise BuildError(f"no platform layer {target!r}; one of {', '.join(BENCH_TARGETS)}")
    return {"target": target, "iterations": BENCH_COREMARK_ITERATIONS, "embench": BENCH_EMBENCH_DEFINES,
            "membench": BENCH_MEMBENCH_SCALE,
            "interrupts": {name: scale for name, (_, _, scale) in {**IRQBENCH_PENDSV, **IRQBENCH_SYSTICK}.items()},
            "fpbench": {name: scale for name, (_, _, scale) in FPBENCH.items()},
            "dmabench": {name: kernel[2] if kernel else 1 for name, kernel in DMABENCH.items()},
            "reloads": reloads(target), "empty": True}


def tick_instructions(name, elf):
    """A competitor's instructions in a tick of the SysTick kernel NAME in the ELF ELF: irqbench's as counted, dmabench's
    the tick's bench cycles by the ELF's rate, the mix's in the mix. BuildError without a rate."""
    if name in IRQBENCH_TICKS:
        return IRQBENCH_TICKS[name][1]
    if not (rate := bench_rate(elf)):
        raise BuildError(f"{RATES.relative_to(ROOT)} has no rate of {elf}, from which {name}'s tick follows; "
                         "tools/bench/rates.py --write writes it")
    cycles, instructions = rate
    return DMABENCH_TICKS[name] * instructions / cycles


def systick_reload(name, elf, target):
    """SYST_RVR's value of the SysTick kernel NAME, irqbench's or dmabench's, in the ELF ELF on the platform layer TARGET:
    the counts of a tick, rounded to a whole count, less what a period has over the reload."""
    per_count, over = SYSTICK_COUNTS[target]
    if per_count is None:
        return (IRQBENCH_TICKS[name][0] if name in IRQBENCH_TICKS else DMABENCH_TICKS[name]) - over
    return round(tick_instructions(name, elf) / per_count) - over


def dmabench_reloads(elf, target):
    """{kernel: its reload} of the kernels with a tick in dmabench's ELF: its own, or in the mix each."""
    return {name: systick_reload(name, elf, target) for name in DMABENCH_TICKS if elf in (name, "dmabench")}


def reloads(target):
    """{ELF: {kernel: its reload}} of every ELF with a SysTick kernel on the platform layer TARGET. A part of the sizes,
    and so of the cache's key, which holds no hash of the file RATES."""
    return {**{name: {name: systick_reload(name, name, target)} for name in IRQBENCH_SYSTICK},
            **{elf: found for elf in DMABENCH if (found := dmabench_reloads(elf, target))}}


def bench_rate(name):
    """(cycles, instructions) of the ELF NAME of BENCH_BOARD: on QEMU -icount and on Renode the bench clock advances by
    that many cycles per that many instructions. The cycles are those in which sim's core executes instructions: the
    window's but those asleep and in an exception's entry or return. None for every other ELF."""
    entry = tomllib.loads(RATES.read_text()).get(name)
    return (entry["cycles"] - entry["idle"], entry["instructions"]) if entry else None


def common_sources(target):
    """What every ELF of the platform layer TARGET links."""
    trigger = FW / "targets" / target / "trigger.c"
    return [FW / "common/startup.c", FW / "common/bench.c", *([trigger] if trigger.exists() else [])]


def build_dmabench(stage, build_sizes, defines=()):
    """dmabench's ELFs of BUILD_SIZES into STAGE, with DEFINES (BENCH_EVENTS, a debug build). They alone take interrupts
    of the bench board, so they link the lines' vectors, which follow startup.c's."""
    target, scale, ticks = build_sizes["target"], build_sizes["dmabench"], build_sizes["reloads"]
    dma, membench = FW / "dmabench", FW / "membench"
    incs = [dma, FW / "irqbench", membench, FW / "common"]
    startup, *others = common_sources(target)
    common = [startup, FW / "common/vectors_lines.c", *others, membench / "membench_common.c"]
    sources = {name: dma / f"{name.removeprefix('dmabench-').replace('-', '_')}.c" for name, kernel in DMABENCH.items()
               if kernel}
    for name, kernel in DMABENCH.items():
        if kernel:
            srcs = [membench / "main_kernel.c", sources[name]]
            defs = [f"-DMEMBENCH_SCALE={scale[name]}", f"-DMEMBENCH_ELF={kernel[0]}",
                    f"-DMEMBENCH_CALLS={kernel[1]}"]
        else:
            srcs = [dma / "main_dmabench.c", *sources.values()]
            defs = [f"-DMEMBENCH_SCALE={scale[name]}", "-DDMABENCH_MIX"]
        link(stage / f"{name}.elf", target, [*common, *srcs], [], incs,
             [*defs, *(f"-D{kernel.replace('-', '_').upper()}_RELOAD={reload}"
                       for kernel, reload in ticks.get(name, {}).items()), *defines])


def build(stage, coremark, embench, build_sizes):
    """Every ELF of BUILD_SIZES (sizes()) into STAGE: coremark.elf, embench-*.elf, membench-*.elf, code-*.elf,
    plainregs-*.elf, irqbench*.elf, sigbench*.elf, fpbench-*.elf, dmabench*.elf, and for the bench build empty.elf."""
    target = build_sizes["target"]
    common = common_sources(target)
    if build_sizes["empty"]:
        link(stage / "empty.elf", target, [*common, FW / "empty-port/empty.c"], [], [FW / "common"], [])
    defs = [f"-DITERATIONS={build_sizes['iterations']}", f'-DCOMPILER_FLAGS="{" ".join(CFLAGS)}"']
    link(stage / "coremark.elf", target,
         [*common, FW / "coremark-port/core_portme.c", *(coremark / f for f in COREMARK_FILES)],
         [], [FW / "coremark-port", coremark, FW / "common"], defs)
    defs = [f"-D{k}={v}" for k, v in build_sizes["embench"].items()]
    for name, kernel in EMBENCH_KERNELS.items():
        kdir = embench / "src" / kernel
        incs = [kdir, embench / "support", FW / "common"]
        objs = compile_upstream([*sorted(kdir.glob("*.c")), embench / "support/beebsc.c"], defs, incs,
                                stage / "obj" / kernel)
        link(stage / f"{name}.elf", target, [*common, FW / "embench-port/port.c"], objs, incs, defs, ["-lm"])
    shutil.rmtree(stage / "obj")
    membench = FW / "membench"
    incs, scale = [membench, FW / "common"], build_sizes["membench"]
    for name, of in [*((b, b) for b in [*MEMBENCH, *MEMBENCH_REGISTERS]), *MEMBENCH_CODE.items()]:
        layout = "sections-ram.ld" if name in MEMBENCH_CODE else "sections.ld"
        if of in MEMBENCH_KERNELS:
            kernel, calls, part = MEMBENCH_KERNELS[of]
            srcs = [membench / "main_kernel.c", membench / f"{kernel}.c"]
            defs = [f"-DMEMBENCH_SCALE={scale.get(part, scale)['kernels']}",
                    f"-DMEMBENCH_ELF={kernel}", f"-DMEMBENCH_CALLS={calls}"]
        else:
            part = of.removeprefix("membench-")
            srcs = [membench / f"main_{part}.c",
                    *(membench / f"{MEMBENCH_KERNELS[k][0]}.c" for k in MEMBENCH_MIXES[of])]
            defs = [f"-DMEMBENCH_SCALE={scale.get(part, scale)['mixes']}"]
        link(stage / f"{name}.elf", target, [*common, *srcs, membench / "membench_common.c"], [], incs, defs,
             layout=layout)
    code = FW / "code-in-ram"
    for name in CODE_IN_RAM:
        stem = name.removeprefix("code-").replace("-", "_")
        link(stage / f"{name}.elf", target, [*common, code / f"{stem}.c", code / f"{stem}_code.S"], [],
             [code, FW / "common"], [])
    for name, defs in PLAINREGS.items():
        link(stage / f"{name}.elf", target, [*common, FW / "plainregs/plainregs.c"], [], [FW / "common"], defs)
    irq, incs, scale = FW / "irqbench", [FW / "irqbench", membench, FW / "common"], scale["irqbench"]
    sources = {name: irq / f"{name.removeprefix('irqbench-').replace('-', '_')}.c" for name, kernel in IRQBENCH.items()
               if kernel}
    for name, kernel in IRQBENCH.items():
        if kernel:
            srcs = [membench / "main_kernel.c", sources[name]]
            defs = [f"-DMEMBENCH_SCALE={scale['kernels']}", f"-DMEMBENCH_ELF={kernel[0]}",
                    f"-DMEMBENCH_CALLS={kernel[1]}"]
        else:
            srcs = [irq / "main_irqbench.c", *sources.values()]
            defs = [f"-DMEMBENCH_SCALE={scale['mixes']}", "-DIRQBENCH_MIX"]
        link(stage / f"{name}.elf", target, [*common, *srcs, membench / "membench_common.c"], [], incs, defs)
    for name, (prefix, calls, _) in {**IRQBENCH_PENDSV, **IRQBENCH_SYSTICK}.items():
        source = irq / f"{name.removeprefix('irqbench-').replace('-', '_')}.c"
        defs = [f"-DMEMBENCH_SCALE={build_sizes['interrupts'][name]}", f"-DMEMBENCH_ELF={prefix}",
                f"-DMEMBENCH_CALLS={calls}"]
        if name in IRQBENCH_SYSTICK:
            defs.append(f"-DIRQBENCH_RELOAD={build_sizes['reloads'][name][name]}")
        srcs = [membench / "main_kernel.c", source, membench / "membench_common.c"]
        link(stage / f"{name}.elf", target, [*common, *srcs], [], incs, defs)
    sig, incs, scale = FW / "sigbench", [FW / "sigbench", membench, FW / "common"], build_sizes["membench"]["sigbench"]
    sources = {name: sig / f"{name.removeprefix('sigbench-')}.c" for name, kernel in SIGBENCH.items() if kernel}
    for name, kernel in SIGBENCH.items():
        if kernel:
            srcs = [membench / "main_kernel.c", sources[name]]
            defs = [f"-DMEMBENCH_SCALE={scale['kernels']}", f"-DMEMBENCH_ELF={kernel[0]}",
                    f"-DMEMBENCH_CALLS={kernel[1]}"]
        else:
            srcs = [sig / "main_sigbench.c", *(s for k, s in sources.items() if k != "sigbench-serial")]
            defs = [f"-DMEMBENCH_SCALE={scale['mixes']}"]
        link(stage / f"{name}.elf", target, [*common, *srcs, membench / "membench_common.c"], [], incs, defs)
    fp, incs = FW / "fpbench", [FW / "fpbench", irq, membench, FW / "common"]
    for name, (prefix, calls, _) in FPBENCH.items():
        defs = [f"-DMEMBENCH_SCALE={build_sizes['fpbench'][name]}", f"-DMEMBENCH_ELF={prefix}",
                f"-DMEMBENCH_CALLS={calls}"]
        if target != "unicorn":  # it starts with the FPU on, and its runner maps no CPACR
            defs.append("-DBENCH_FPU")
        srcs = [membench / "main_kernel.c", fp / f"{name.removeprefix('fpbench-')}.c", membench / "membench_common.c"]
        link(stage / f"{name}.elf", target, [*common, *srcs], [], incs, defs, cflags=FP_CFLAGS)
    build_dmabench(stage, build_sizes)


def elf_dir(target=None):
    """The directory of the ELFs of the build sizes(TARGET), built unless their key is cached. Raises BuildError or
    OSError."""
    build_sizes = sizes(target)
    try:
        gcc_version = run([gcc(), "--version"]).splitlines()[0]
    except ToolError as e:
        raise BuildError(str(e)) from None
    (url, commit), (embench_url, embench_commit) = pin("coremark-git"), pin("embench-iot-git")
    key = cache_key(commit, embench_commit, gcc_version, build_sizes)
    dest = OUT / key
    if not (dest / "manifest.json").exists():
        coremark = fetch_git("coremark", url, commit)
        embench = fetch_git("embench-iot", embench_url, embench_commit)
        stage = OUT / f".tmp-{key}-{uuid.uuid4().hex[:8]}"
        stage.mkdir(parents=True)
        try:
            build(stage, coremark, embench, build_sizes)
            manifest = {"key": key, "gcc": gcc_version, "cflags": CFLAGS, "fp_cflags": FP_CFLAGS, "ldflags": LDFLAGS,
                        "target": build_sizes["target"],
                        "coremark": {"repo": url, "commit": commit, "iterations": build_sizes["iterations"]},
                        "embench": {"repo": embench_url, "commit": embench_commit, "defines": build_sizes["embench"]},
                        "elfs": {p.stem: hashlib.sha256(p.read_bytes()).hexdigest() for p in sorted(stage.glob("*.elf"))}}
            (stage / "manifest.json").write_text(json.dumps(manifest, indent=1) + "\n")
            try:
                stage.rename(dest)
            except OSError:
                if not (dest / "manifest.json").exists():  # another build of this key moved in first: keep it
                    raise
        finally:
            shutil.rmtree(stage, ignore_errors=True)
    return dest


if __name__ == "__main__":
    sys.dont_write_bytecode = True
    try:
        args = sys.argv[1:]
        if args and (len(args) != 2 or args[0] != "--bench"):
            raise BuildError("usage: tools/bench/build.py [--bench TARGET]")
        print(elf_dir(args[1] if args else None), flush=True)
    except (BuildError, OSError) as e:
        sys.exit(f"bench build: {e}")
