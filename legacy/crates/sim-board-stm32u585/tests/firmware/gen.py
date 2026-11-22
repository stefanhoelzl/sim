#!/usr/bin/env python3
"""Builds the test firmware of tests/bench.rs and tests/usart_traffic.rs for the u585 benchmark target, with the
compiler flags, startup code, output and platform layer of the benchmark firmware (bench/build.py,
bench/firmware), and writes the ELF files (debug info stripped) next to this script:

  s2-const.elf, s2-ptr.elf   benchmark S2 (bench/firmware/scenarios/s2_mmio.c) with S2_ITERS = 1000
  s2-const-endless.elf       S2-const with S2_ITERS = 2^32 - 1 (does not end in practice): the MMIO workload of the
                             gate's speed check (examples/machine_perf_runner.rs) runs fixed slices of its loop
  s4.elf                     benchmark S4 (bench/firmware/scenarios/s4_startup.c) with S4_FUNCS = 40 generated functions
  probe.elf                  probe.c (board wiring probe)
  usart-traffic.elf          usart_traffic.c (USART1 transmit and receive through a loopback partner)
  tim-dma-<case>.elf         tim_dma.c per case (tests/tim_dma.rs): gated, bases, irqs, reset, t0..t2 (timer TIM2..TIM4
                             update DMA), rearm, usart, bus
  s3-dma.elf, s3-timdma.elf  benchmark S3 (bench/firmware/scenarios/s3_dma.c with S3_BLOCKS = 8, s3_timdma.c)
  s3-timer.elf, s3-multitimer.elf  benchmark S3 timer scenarios with S3_TICKS = 1000 (tests/modes.rs)
  split-160mhz.elf           split_160mhz.c (tests/split_run.rs: DMA, timer interrupts and WFI at 160 MHz)
  pll-switch.elf            pll_switch.c (src/lazy_tests.rs: PLL1 started from MSIS, selected as system clock)

Run in the dev container: ./x env python3 crates/sim-board-stm32u585/tests/firmware/gen.py
"""
import importlib.util, pathlib, subprocess, sys, tempfile

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[3]
FW = ROOT / "bench/firmware"
TARGET = FW / "targets/u585"
S2_ITERS = 1000  # the test's iteration count (the benchmark runs matrix.S2_ITERS)
S4_FUNCS = 40  # the test's function count (the benchmark runs matrix.S4_FUNCS)
S2_ENDLESS = 0xFFFF_FFFF  # the perf workload's S2 iteration count: more than any run reaches

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("bench_build", ROOT / "bench/build.py")
build = importlib.util.module_from_spec(spec)
spec.loader.exec_module(build)

sys.path.insert(0, str(ROOT / "tools/bench"))
import matrix  # noqa: E402

TIM_DMA_CASES = {  # tim_dma.c: one image per case
    "gated": ["-DCASE_GATED"],
    "bases": ["-DCASE_BASES"],
    "irqs": ["-DCASE_IRQS"],
    "reset": ["-DCASE_RESET"],
    "t0": ["-DCASE_TIMDMA", "-DTIMDMA_T=0"],
    "t1": ["-DCASE_TIMDMA", "-DTIMDMA_T=1"],
    "t2": ["-DCASE_TIMDMA", "-DTIMDMA_T=2"],
    "rearm": ["-DCASE_REARM"],
    "usart": ["-DCASE_USART"],
    "bus": ["-DCASE_BUS"],
}
S4_GEN = pathlib.Path("s4_gen.c")  # stands for the generated file, replaced by the generated file in the temporary directory
CELLS = {
    "s2-const.elf": ([FW / "scenarios/s2_mmio.c"], ["-DS2_CONST=1", f"-DS2_ITERS={S2_ITERS}"]),
    "s2-ptr.elf": ([FW / "scenarios/s2_mmio.c"], ["-DS2_PTR=1", f"-DS2_ITERS={S2_ITERS}"]),
    "s2-const-endless.elf": ([FW / "scenarios/s2_mmio.c"], ["-DS2_CONST=1", f"-DS2_ITERS={S2_ENDLESS:#x}u"]),
    "s4.elf": ([FW / "scenarios/s4_startup.c", S4_GEN],
               [f"-DS4_FUNCS={S4_FUNCS}", f"-DS4_SEED=0x{matrix.S4_SEED:08x}u"]),
    "probe.elf": ([HERE / "probe.c"], []),
    "usart-traffic.elf": ([HERE / "usart_traffic.c"], []),
    "s3-dma.elf": ([FW / "scenarios/s3_dma.c"], ["-DS3_BLOCKS=8"]),
    "s3-timdma.elf": ([FW / "scenarios/s3_timdma.c"], []),
    "s3-timer.elf": ([FW / "scenarios/s3_timer.c"], ["-DS3_TICKS=1000"]),
    "s3-multitimer.elf": ([FW / "scenarios/s3_multitimer.c"], ["-DS3_TICKS=1000"]),
    "split-160mhz.elf": ([HERE / "split_160mhz.c"], []),
    "pll-switch.elf": ([HERE / "pll_switch.c"], []),
    **{f"tim-dma-{case}.elf": ([HERE / "tim_dma.c"], defines) for case, defines in TIM_DMA_CASES.items()},
}


def main():
    common = [FW / "common/startup.c", FW / "common/bench.c", TARGET / "plat.c"]
    incs = [f"-I{d}" for d in (FW / "common", TARGET, FW / "targets/stm32")]
    with tempfile.TemporaryDirectory() as tmp:
        gen = pathlib.Path(tmp) / S4_GEN
        build.gen_s4(gen, S4_FUNCS)
        for name, (sources, defines) in CELLS.items():
            sources = [gen if src == S4_GEN else src for src in sources]
            elf = pathlib.Path(tmp) / name
            build.run(["arm-none-eabi-gcc", *build.CFLAGS, *defines, *incs, *common, *sources, *build.LDFLAGS,
                       f"-L{FW / 'common'}", "-T", TARGET / "memory.ld", "-o", elf])
            build.run(["arm-none-eabi-objcopy", "--strip-debug", elf, HERE / name])
            (HERE / name).chmod(0o644)  # data for include_bytes!, not a host executable
            print(f"wrote {name}")


if __name__ == "__main__":
    main()
