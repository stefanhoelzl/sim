#!/usr/bin/env python3
"""Builds counter-forms.elf of tests/props/image_kinds.rs: counter_forms.c with the build of gen.py (flags, startup
code, output and platform layer of the benchmark firmware; plat_init selects 160 MHz).

Run in the dev container: ./x env python3 crates/sim-board-stm32u585/tests/firmware/gen_counter.py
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
        elf = pathlib.Path(tmp) / "counter-forms.elf"
        gen.build.run(["arm-none-eabi-gcc", *gen.build.CFLAGS, *incs, *common, HERE / "counter_forms.c",
                       *gen.build.LDFLAGS, f"-L{gen.FW / 'common'}", "-T", gen.TARGET / "memory.ld", "-o", elf])
        out = HERE / "counter-forms.elf"
        gen.build.run(["arm-none-eabi-objcopy", "--strip-debug", elf, out])
        out.chmod(0o644)  # data for include_bytes!, not a host executable
        print("wrote counter-forms.elf")


if __name__ == "__main__":
    main()
