#!/usr/bin/env python3
"""Builds the firmware of tests/deferred_writers.rs from deferral.c (one image per case) the way gen.py builds the
other board firmware (its compiler, startup code, output and u585 platform layer), and writes the ELF files (debug
info stripped) next to this script:

  deferral-read.elf        CASE_READ: three GPDMA1 channels copy while the core reads their destinations
  deferral-code.elf        CASE_CODE: the core calls functions a GPDMA1 channel copies into RAM
  deferral-code-first.elf  CASE_CODE with CALL_FIRST: the first function runs once before the copy starts

Run in the dev container: ./x env python3 crates/sim-board-stm32u585/tests/firmware/gen_deferral.py
"""
import importlib.util, pathlib, sys, tempfile

HERE = pathlib.Path(__file__).resolve().parent
sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("board_gen", HERE / "gen.py")
gen = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gen)

CASES = {
    "deferral-read.elf": ["-DCASE_READ"],
    "deferral-code.elf": ["-DCASE_CODE"],
    "deferral-code-first.elf": ["-DCASE_CODE", "-DCALL_FIRST"],
}


def main():
    common = [gen.FW / "common/startup.c", gen.FW / "common/bench.c", gen.TARGET / "plat.c"]
    incs = [f"-I{d}" for d in (gen.FW / "common", gen.TARGET, gen.FW / "targets/stm32")]
    with tempfile.TemporaryDirectory() as tmp:
        for name, defines in CASES.items():
            elf = pathlib.Path(tmp) / name
            gen.build.run(["arm-none-eabi-gcc", *gen.build.CFLAGS, *defines, *incs, *common, HERE / "deferral.c",
                           *gen.build.LDFLAGS, f"-L{gen.FW / 'common'}", "-T", gen.TARGET / "memory.ld", "-o", elf])
            gen.build.run(["arm-none-eabi-objcopy", "--strip-debug", elf, HERE / name])
            (HERE / name).chmod(0o644)  # data for include_bytes!, not a host executable
            print(f"wrote {name}")


if __name__ == "__main__":
    main()
