#!/usr/bin/env python3
"""Builds fp-loop.elf next to this script: fp_loop.c, the VADD/VMUL/VDIV loop of the perf runner's profile-only workload
machine/fp_helpers (examples/machine_perf_runner.rs; not part of the speed check: the Ir per soft-float helper call is
measured with `./x profile`, tools/bench/README.md). It uses the build of gen_perf.py (and so of gen.py); the
ABI stays soft (no FP in the compiled code), the source enables the FPU for the assembler itself.

Run in the dev container: ./x env python3 crates/sim-board-stm32u585/tests/firmware/gen_fp.py
"""
import pathlib, sys, tempfile

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import gen  # noqa: E402
import gen_perf  # noqa: E402

NAME = "fp-loop.elf"


def main():
    with tempfile.TemporaryDirectory() as tmp:
        elf = pathlib.Path(tmp) / NAME
        gen_perf.compile_elf([gen.HERE / "fp_loop.c"], [], [], elf)
        gen.build.run(["arm-none-eabi-objcopy", "--strip-debug", elf, gen.HERE / NAME])
        (gen.HERE / NAME).chmod(0o644)  # data for include_bytes!, not a host executable
        print(f"wrote {NAME}")


if __name__ == "__main__":
    main()
