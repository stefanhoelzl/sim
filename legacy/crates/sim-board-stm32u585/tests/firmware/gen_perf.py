#!/usr/bin/env python3
"""Builds the endless firmware variants of the gate's speed workloads (examples/machine_perf_runner.rs) next to
this script, with the build of gen.py (flags, startup code, platform layer of the benchmark firmware). Each variant
is a benchmark scenario with an iteration count that no run reaches, so the runner can cut it into fixed slices of
simulated time:

  s1-coremark-endless.elf    S1 (CoreMark with the benchmark port, no peripherals) with ITERATIONS = 2^31 - 1
  s3-timer-endless.elf       S3-timer (100 kHz timer interrupt, WFI) with S3_TICKS = 2^32 - 1
  s3-multitimer-endless.elf  S3-multitimer with S3_TICKS = 2^32 - 1
  s3-dma-endless.elf         S3-dma (memory-to-memory blocks, completion interrupt) with S3_BLOCKS = 2^32 - 1
  s3-timdma-endless.elf      S3-timdma (timer update DMA requests, block interrupt) with S3_TICKS = 2^32 - 1

  p1-uart-tx-endless.elf       P1 (p1_uart_tx.c next to this script: USART1 transmit poll)
  p2-timebase-endless.elf      P2 (p2_timebase.c: SysTick CVR, CSR, CVR and TIM2 CNT reads)
  p3-isr-status-endless.elf    P3 (p3_isr_status.c: TIM2 status re-reads in the interrupt handler)
  p4-gpio-bitbang-endless.elf  P4 (p4_gpio_bitbang.c: write-only GPIOA stream)
                               The pattern images (tools/bench/README.md "The gate's speed check") loop forever.

  s5-<kernel>-endless.elf    S5 (Embench-IoT 1.0 kernel with the benchmark port, no peripherals) for the kernels in
                             S5_GATE_KERNELS, with CPU_MHZ = 10^6: the kernel repeats its body LOCAL_SCALE_FACTOR x
                             10^6 times (at most 1.5 x 10^9, an int), which no run reaches. Needs the pinned suite in
                             /cache/src-aside (fetched by bench/build.py, e.g. by `./x bench --build`).

S2 is s2-const-endless.elf (gen.py); S4 runs the unchanged s4.elf (gen.py), one start-up per iteration.

Run in the dev container: ./x env python3 crates/sim-board-stm32u585/tests/firmware/gen_perf.py
"""
import pathlib, sys, tempfile

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import gen  # noqa: E402

COREMARK = pathlib.Path("/cache/src-aside") / f"coremark-{gen.build.coremark_pin()[1]}"
EMBENCH = pathlib.Path("/cache/src-aside") / f"embench-iot-{gen.build.embench_pin()[1]}"
# The kernels of the gate's speed check (tools/bench/README.md "S5"): the extremes of what the 19 kernels
# differ in for the JIT (tight byte loop, nested multiply loops, branchy pointer code, soft-float library calls).
S5_GATE_KERNELS = ["crc32", "matmult-int", "huffbench", "nbody"]
S5_ENDLESS_CPU_MHZ = 1_000_000  # x the largest LOCAL_SCALE_FACTOR of the suite (ud, 1478) stays below 2^31
ENDLESS = "0xFFFFFFFFu"  # more than any run reaches
S1_ITERATIONS = 0x7FFF_FFFF  # CoreMark keeps its iteration count in a signed word

# variant -> (scenario source, name of its iteration count)
SCENARIOS = {
    "s3-timer": ("s3_timer.c", "S3_TICKS"),
    "s3-multitimer": ("s3_multitimer.c", "S3_TICKS"),
    "s3-dma": ("s3_dma.c", "S3_BLOCKS"),
    "s3-timdma": ("s3_timdma.c", "S3_TICKS"),
}
# The pattern images: their sources are next to this script and loop forever.
PATTERNS = ["p1_uart_tx", "p2_timebase", "p3_isr_status", "p4_gpio_bitbang"]


def compile_elf(sources, defines, extra_incs, elf, upstream=(), libs=()):
    """`upstream`: third-party sources compiled as in bench/build.py (unmodified, without our warning flags)."""
    fw, target = gen.FW, gen.TARGET
    incs = [*extra_incs, fw / "common", target, fw / "targets/stm32"]
    common = [fw / "common/startup.c", fw / "common/bench.c", target / "plat.c"]
    with tempfile.TemporaryDirectory() as obj_dir:
        objs = gen.build.compile_upstream(upstream, defines, incs, pathlib.Path(obj_dir))
        gen.build.run(["arm-none-eabi-gcc", *gen.build.CFLAGS, *defines, *[f"-I{d}" for d in incs], *common,
                       *sources, *objs, *gen.build.LDFLAGS, f"-L{fw / 'common'}", "-T", target / "memory.ld",
                       "-o", elf, *libs])


def main():
    cells = {
        f"{name}-endless.elf": ([gen.FW / "scenarios" / src], [f"-D{count}={ENDLESS}"], [])
        for name, (src, count) in SCENARIOS.items()
    }
    for pattern in PATTERNS:
        cells[f"{pattern.replace('_', '-')}-endless.elf"] = ([gen.HERE / f"{pattern}.c"], [], [])
    coremark_sources = [COREMARK / f for f in gen.build.COREMARK_FILES] + [gen.FW / "coremark-port/core_portme.c"]
    cells["s1-coremark-endless.elf"] = (
        coremark_sources,
        [f"-DITERATIONS={S1_ITERATIONS}", "-DPERFORMANCE_RUN=1", f'-DCOMPILER_FLAGS="{" ".join(gen.build.CFLAGS)}"'],
        [gen.FW / "coremark-port", COREMARK],
    )
    cells = {name: (*cell, (), ()) for name, cell in cells.items()}
    for kernel in S5_GATE_KERNELS:
        kdir = EMBENCH / "src" / kernel
        cells[f"s5-{kernel}-endless.elf"] = (
            [gen.FW / "embench-port/port.c"],
            [f"-DCPU_MHZ={S5_ENDLESS_CPU_MHZ}", "-DWARMUP_HEAT=1", f'-DEMBENCH_KERNEL="{kernel}"'],
            [kdir, EMBENCH / "support"],
            sorted(kdir.glob("*.c")) + [EMBENCH / "support/beebsc.c"],
            ["-lm"],
        )
    with tempfile.TemporaryDirectory() as tmp:
        for name, (sources, defines, incs, upstream, libs) in cells.items():
            elf = pathlib.Path(tmp) / name
            compile_elf(sources, defines, incs, elf, upstream, libs)
            gen.build.run(["arm-none-eabi-objcopy", "--strip-debug", elf, gen.HERE / name])
            (gen.HERE / name).chmod(0o644)  # data for include_bytes!, not a host executable
            print(f"wrote {name}")


if __name__ == "__main__":
    main()
