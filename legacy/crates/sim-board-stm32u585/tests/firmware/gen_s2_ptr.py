#!/usr/bin/env python3
"""Builds s2-ptr-endless.elf next to this script: benchmark S2-ptr (bench/firmware/scenarios/s2_mmio.c, addresses
loaded from a register-set struct) with S2_ITERS = 2^32 - 1, the pointer twin of s2-const-endless.elf (gen.py) for the
gate's speed workload machine/s2_ptr_mmio (examples/machine_perf_runner.rs). It uses the build of gen_perf.py
(and so of gen.py).

Run in the dev container: ./x env python3 crates/sim-board-stm32u585/tests/firmware/gen_s2_ptr.py
"""
import pathlib, sys, tempfile

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import gen  # noqa: E402
import gen_perf  # noqa: E402

NAME = "s2-ptr-endless.elf"


def main():
    with tempfile.TemporaryDirectory() as tmp:
        elf = pathlib.Path(tmp) / NAME
        gen_perf.compile_elf([gen.FW / "scenarios/s2_mmio.c"], ["-DS2_PTR=1", f"-DS2_ITERS={gen.S2_ENDLESS:#x}u"], [],
                             elf)
        gen.build.run(["arm-none-eabi-objcopy", "--strip-debug", elf, gen.HERE / NAME])
        (gen.HERE / NAME).chmod(0o644)  # data for include_bytes!, not a host executable
        print(f"wrote {NAME}")


if __name__ == "__main__":
    main()
