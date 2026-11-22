#!/usr/bin/env python3
"""Builds frac-48mhz.elf of tests/frac_clock.rs: frac_48mhz.c with the build of gen.py (flags, startup code, output and
platform layer of the benchmark firmware), but it runs SYSCLK at MSIS 48 MHz (20 833 1/3 ps per cycle, a period that is not
a whole number of picoseconds) and does not call plat_init's clock sequence (PLL1 at 160 MHz).

Run in the dev container: ./x env python3 crates/sim-board-stm32u585/tests/firmware/gen_frac.py
"""
import importlib.util, pathlib, sys, tempfile

HERE = pathlib.Path(__file__).resolve().parent

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("gen", HERE / "gen.py")
gen = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gen)


def main():
    common = [gen.FW / "common/startup.c", gen.FW / "common/bench.c", gen.TARGET / "plat.c"]
    incs = [f"-I{d}" for d in (gen.FW / "common", gen.TARGET, gen.FW / "targets/stm32")]
    with tempfile.TemporaryDirectory() as tmp:
        elf = pathlib.Path(tmp) / "frac-48mhz.elf"
        gen.build.run(["arm-none-eabi-gcc", *gen.build.CFLAGS, *incs, *common, HERE / "frac_48mhz.c", *gen.build.LDFLAGS,
                       f"-L{gen.FW / 'common'}", "-T", gen.TARGET / "memory.ld", "-o", elf])
        out = HERE / "frac-48mhz.elf"
        gen.build.run(["arm-none-eabi-objcopy", "--strip-debug", elf, out])
        out.chmod(0o644)  # data for include_bytes!, not a host executable
        print("wrote frac-48mhz.elf")


if __name__ == "__main__":
    main()
