"""Scenario x simulator matrix of the competitor benchmark (tools/bench/README.md).

Shared by bench/build.py (which firmware to build) and tools/bench/bench.py (what to run). Combinations a
simulator cannot run are N/A with the reason; they are never approximated.
"""

# Workload sizes. Identical for every target, so every cell of a row runs the same guest work.
COREMARK_ITERATIONS = 2000
S2_ITERS = 1000000
S3_TICKS = 100000  # 1 s of simulated time at 100 kHz
S3_BLOCKS = 4000  # S3-dma: 4000 x 4 KB
S4_FUNCS = 2600  # S4: ~300 KB of code, each function executed once
S4_SEED = 0x12345678  # S4: the value the first generated function receives
# S5: Embench-IoT 1.0 (bench/firmware/embench-port). The 19 kernels of the suite; each repeats its body
# LOCAL_SCALE_FACTOR x CPU_MHZ times, where LOCAL_SCALE_FACTOR is the kernel's own (tuned by Embench so that every
# kernel takes about the same time: 3.2 to 6.9 M cycles per unit of CPU_MHZ, measured on ours) and CPU_MHZ is the
# clock the suite is told, in MHz. Embench's rule is CPU_MHZ = the core clock, so each kernel runs for 2.7 to 5.8 s of
# simulated time; S5 runs the core at 160 MHz like S1, hence 160 (0.44 to 0.93 G guest cycles on ours, S1 is 0.95 G).
EMBENCH_CPU_MHZ = 160
EMBENCH_KERNELS = ["aha-mont64", "crc32", "cubic", "edn", "huffbench", "matmult-int", "minver", "nbody",
                   "nettle-aes", "nettle-sha256", "nsichneu", "picojpeg", "qrduino", "sglib-combined", "slre", "st",
                   "statemate", "ud", "wikisort"]

def s4_params(i):
    """Constants of generated S4 function i: multiplier seed, addend seed, shift base (bench/build.py gen_s4)."""
    return (i * 2654435761) & 0xFFFFFFFF, (i * 40503 + 0x9E37) & 0xFFFFFFFF, i % 13 + 3


def s4_result(funcs, seed):
    """The value s4_run(seed) returns: the functions are chained (each receives the previous result), so it
    depends on every one of them having run, in order. Reference implementation of the generated code: six
    rounds of multiply-add, xorshift, add and rotate per function."""
    x = seed
    for i in range(funcs):
        a, b, c = s4_params(i)
        r = c % 7 + 1
        for _ in range(6):
            x = (x * (a | 1) + b) & 0xFFFFFFFF
            x ^= x >> c
            x = (x + (a ^ b)) & 0xFFFFFFFF
            x = ((x << r) | (x >> (32 - r))) & 0xFFFFFFFF
    return x


# id -> (sources relative to bench/firmware, defines, description)
SCENARIOS = {
    "S1-coremark": (["coremark"], {"ITERATIONS": COREMARK_ITERATIONS, "PERFORMANCE_RUN": 1},
                    f"CoreMark, {COREMARK_ITERATIONS} iterations (CPU throughput)"),
    "S2-const": (["scenarios/s2_mmio.c"], {"S2_CONST": 1, "S2_ITERS": S2_ITERS},
                 f"MMIO-heavy, constant addresses: {S2_ITERS} x (3 GPIO writes, 2 UART status reads, 2 RMW)"),
    "S2-ptr": (["scenarios/s2_mmio.c"], {"S2_PTR": 1, "S2_ITERS": S2_ITERS},
               "MMIO-heavy, pointer-based (HAL style) variant of S2-const"),
    "S3-timer": (["scenarios/s3_timer.c"], {"S3_TICKS": S3_TICKS},
                 f"100 kHz timer IRQ, short ISR, WFI; {S3_TICKS} IRQs"),
    "S3-multitimer": (["scenarios/s3_multitimer.c"], {"S3_TICKS": S3_TICKS},
                      "three timers in parallel (100/40/16 kHz), short ISRs, WFI"),
    "S3-dma": (["scenarios/s3_dma.c"], {"S3_BLOCKS": S3_BLOCKS},
               f"DMA memory-to-memory, {S3_BLOCKS} x 4 KB, completion IRQ per block"),
    "S3-timdma": (["scenarios/s3_timdma.c"], {"S3_TICKS": S3_TICKS},
                  "100 kHz timer update triggers one DMA transfer each (RAM table -> GPIO), IRQ per 1000"),
    "S4-startup": (["scenarios/s4_startup.c", "@s4_gen.c"], {"S4_FUNCS": S4_FUNCS, "S4_SEED": f"0x{S4_SEED:08x}u"},
                   f"large image ({S4_FUNCS} generated functions), each executed once, then exit"),
}
for _k in EMBENCH_KERNELS:
    SCENARIOS[f"S5-{_k}"] = ([f"embench:{_k}"], {"CPU_MHZ": EMBENCH_CPU_MHZ, "WARMUP_HEAT": 1,
                                                 "EMBENCH_KERNEL": f'"{_k}"'},
                             f"Embench-IoT 1.0 kernel {_k} (CPU only, checked by its verify_benchmark)")

# `--scenarios` names that stand for several rows.
GROUPS = {"S5-embench": [f"S5-{_k}" for _k in EMBENCH_KERNELS]}

# Default `./x bench` rows: every non-S5 row plus the four S5 gate kernels (published runs add S5-embench).
S5_GATE_KERNELS = ["S5-crc32", "S5-matmult-int", "S5-huffbench", "S5-nbody"]
DEFAULT_SCENARIOS = [sc for sc in SCENARIOS if not sc.startswith("S5-") or sc in S5_GATE_KERNELS]

# Simulator -> firmware target (platform layer in bench/firmware/targets/<target>/).
SIMULATORS = {
    "ours": "u585",
    "qemu": "qemu-an505",
    "qemu-icount": "qemu-an505",  # same firmware, run with -icount
    "renode": "renode-l552",
    "unicorn": "unicorn",
}
# What each platform layer implements (bench/firmware/targets/<target>/plat.h PLAT_HAS_*) and what each
# scenario needs.
TARGET_CAPS = {
    "u585": {"timers", "dma", "timdma"},
    "qemu-an505": {"timers", "dma"},
    "renode-l552": {"timers", "dma"},
    "unicorn": set(),
}
NEEDS = {**{sc: set() for sc in SCENARIOS if sc.startswith("S5-")}, "S1-coremark": set(), "S2-const": set(), "S2-ptr": set(), "S3-timer": {"timers"},
         "S3-multitimer": {"timers"}, "S3-dma": {"dma"}, "S3-timdma": {"timdma"}, "S4-startup": set()}
COMPETITORS = ["qemu", "qemu-icount", "renode", "unicorn"]
REFERENCE = "qemu"  # the table's ratio column; summary() adds ours / competitor where ours runs

UNICORN_S3 = "Unicorn is CPU-only: no timers, no DMA, no interrupt delivery"
NA = {
    ("qemu", "S3-timdma"): "mps2-an505: CMSDK APB timers have no DMA request output and no PL081 request line is "
                           "connected (QEMU 11.1.2 hw/arm/mps2-tz.c, hw/dma/pl080.c: peripheral flow control "
                           "not implemented)",
    ("renode", "S3-dma"): "Renode 1.17.0 STM32LDMA has no memory-to-memory mode: CCR.MEM2MEM is reported as "
                          "'unhandled bits ... Value is 0x4AC3' and the channel waits for a peripheral request that "
                          "never comes (renode-l552/S3-dma.elf hangs; checked 2026-10-18)",
    ("renode", "S3-timdma"): "Renode 1.17.0 STM32_Timer: DIER.UDE/CCxDE are unimplemented tags; no timer DMA "
                             "request reaches the DMAMUX",
    ("unicorn", "S3-timer"): UNICORN_S3,
    ("unicorn", "S3-multitimer"): UNICORN_S3,
    ("unicorn", "S3-dma"): UNICORN_S3,
    ("unicorn", "S3-timdma"): UNICORN_S3,
}

# S3 needs deterministic guest time, so plain `qemu` already runs it with -icount (tools/bench/bench.py
# sim_command); a second column would repeat the same command.
for _sc in NEEDS:
    if _sc.startswith("S3"):
        NA[("qemu-icount", _sc)] = "identical to qemu: S3 runs with -icount there already"


def na_reason(sim, scenario):
    """Reason the cell is N/A, or None if the simulator runs the scenario."""
    return NA.get((sim, scenario)) or NA.get((sim, "*"))


def firmware_cells():
    """(target, scenario) pairs to build: every scenario the target's platform layer supports. This includes
    cells that are N/A at run time because of a simulator model gap (e.g. Renode S3-dma), so the gap stays
    reproducible."""
    return sorted((t, sc) for t, caps in TARGET_CAPS.items() for sc, need in NEEDS.items() if need <= caps)
