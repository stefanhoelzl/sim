#!/usr/bin/env python3
"""Builds the S3 timer-DMA image of tests/bench_160mhz.rs that differs from gen.py's: s3-timdma.elf with S3_TICKS=10000
(0.1 s of simulated time instead of 1 s, so the test fits the unit-test time limit), same sources and flags and the
current u585 platform layer (plat_init runs SYSCLK at 160 MHz through PLL1: VOS1 + BOOST, flash latency 4). The other
S2 to S4 images of that test are gen.py's own (they run at 160 MHz too); this one goes to mhz160/s3-timdma.elf.

Run in the dev container: ./x env python3 crates/sim-board-stm32u585/tests/firmware/gen_160.py
"""
import importlib.util, pathlib, sys, tempfile

HERE = pathlib.Path(__file__).resolve().parent
OUT = HERE / "mhz160"

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("gen", HERE / "gen.py")
gen = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gen)

EXTRA = {"s3-timdma.elf": ["-DS3_TICKS=10000u"]}  # 0.1 s of simulated time instead of 1 s: the test fits the unit-test time limit
NAMES = ["s3-timdma.elf"]


def main():
    OUT.mkdir(exist_ok=True)
    common = [gen.FW / "common/startup.c", gen.FW / "common/bench.c", gen.TARGET / "plat.c"]
    incs = [f"-I{d}" for d in (gen.FW / "common", gen.TARGET, gen.FW / "targets/stm32")]
    with tempfile.TemporaryDirectory() as tmp:
        s4 = pathlib.Path(tmp) / gen.S4_GEN
        gen.build.gen_s4(s4, gen.S4_FUNCS)
        for name in NAMES:
            sources, defines = gen.CELLS[name]
            defines = [*defines, *EXTRA.get(name, [])]
            sources = [s4 if src == gen.S4_GEN else src for src in sources]
            elf = pathlib.Path(tmp) / name
            gen.build.run(["arm-none-eabi-gcc", *gen.build.CFLAGS, *defines, *incs, *common, *sources, *gen.build.LDFLAGS,
                           f"-L{gen.FW / 'common'}", "-T", gen.TARGET / "memory.ld", "-o", elf])
            gen.build.run(["arm-none-eabi-objcopy", "--strip-debug", elf, OUT / name])
            (OUT / name).chmod(0o644)  # data for include_bytes!, not a host executable
            print(f"wrote mhz160/{name}")


if __name__ == "__main__":
    main()
