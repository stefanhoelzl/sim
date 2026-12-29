# Feature 0: fpbench, the hard-float kernels on the competitors

Status: built (2026-12-29; [report](fpbench-report.md)). Milestone: [floating point](README.md). Its model is the
interrupts milestone's feature 0 (`specs/planned/interrupts/irqbench-interrupts.md` at f1260dc14).

Oracle tests: none of sim. The output that QEMU, QEMU `-icount`, Renode, and Unicorn agree on is the verdict. All four
take their soft float from QEMU, so the results of the three arithmetic kernels are also computed once on the host. The
switch kernel's own check is its verify, a direct loop without a switch.

## Goal
Four hard-float kernels, built and checked on the competitors, on which feature 6 measures sim. Done when:
- the four ELFs build in both of `tools/bench/build.py`'s builds for every target, and pass `common.verdict` on every
  competitor that runs them, in the competitor build;
- the loaded segments of every existing ELF are unchanged (`common.elf_hash`), so `bench/numbers.toml` and
  `bench/reference/reference.json` stay current;
- `./x test-tools tools/bench` and `./x gate` pass.

## Public API
None.

## The kernels
Each follows a pattern of open firmware, in our own code. The author confirms it in the source and cites it.

| Kernel | Pattern | Source |
|---|---|---|
| `fpbench-filter` | biquad cascades, transposed direct form II, over blocks of samples | CMSIS-DSP `arm_biquad_cascade_df2T_f32` |
| `fpbench-control` | one step of a motor's current control: Clarke, Park, two PID controllers, inverse Park, limits by compares, conversions from the ADC's integers and to the timer's | CMSIS-DSP `arm_clarke_f32`, `arm_park_f32`, `arm_pid_f32`, `arm_inv_park_f32` |
| `fpbench-matrix` | matrix products, then the normalization of a vector, with a division and a square root | CMSIS-DSP `arm_mat_mult_f32`, `arm_quaternion_normalize_f32` |
| `fpbench-switch` | two threads, each with live values in S0 to S31, that yield through PendSV; the handler tests FType and saves S16 to S31 beside R4 to R11 and LR | FreeRTOS `ARM_CM33_NTZ/non_secure/portasm.c:429` |

- **The interface** is `membench`'s: init, call, and verify, with `membench/main_kernel.c`. The switch kernel keeps
  `irqbench`'s rule that a call is whole; its `run` also saves main's S16 to S31.
- **The filter** has the shape and the coefficients of `cascade_f32` (`bench/firmware/membench/arrays_biquad.c:42`), but
  CMSIS-DSP's order of sums, in a file of its own: that kernel's bytes stay, and its q15 half has no FP instruction.
- **The switch's EXC_RETURN:** the handler saves LR per thread, so a thread that never ran needs a first value. It is
  the LR of the call's first entry with FType set to 1, not a constant: QEMU's AN505 runs Secure and Renode's L552 has
  no Security Extension, and FreeRTOS's constant faults on QEMU. That thread's first frame is then a basic one, which
  takes the other side of the handler's test.
- **The operations are explicit:** `-ffp-contract=off`, and `__builtin_fmaf` at each sum that the pinned GCC fuses by
  default in the pattern's own code, which the author reads from its disassembly. Why: which products GCC fuses depends
  on the code's shape, so verify's second computation would round otherwise; and the mix of instructions must be that
  of firmware, since the target for the FP speed rests on these kernels.
- **VMLA and VMLS** are in no kernel: GCC emits neither here. So feature 6 measures no share for them.
- **Values are normal or zero:** no NaN, infinity, or subnormal reaches an operation or leaves one. FPSCR keeps its
  reset modes.
- **The checksum** is of the results' bits. Never of FPSCR, EXC_RETURN, or a frame.
- **Verify** computes the same results on a plain path. For the three arithmetic kernels the author also builds the
  kernel for the host, whose operations round the same on these values, and the report shows the same checksum.

## How
- **The build:** a list `FPBENCH` in `tools/bench/build.py`, each entry with the fields of `IRQBENCH_PENDSV`: the
  prefix, the calls in the gate's build, and the scale in the competitor build, which `sizes()` returns beside the
  interrupt kernels'. `link` takes the flags of an ELF. These ELFs have `FP_CFLAGS`: `CFLAGS` with `-mfloat-abi=soft`
  replaced by `-mfpu=fpv5-sp-d16 -mfloat-abi=hard`, and `-ffp-contract=off -fno-math-errno`. Without the last, a
  square root calls the library. `manifest.json` records both sets.
- **The FPU's start:** `bench/firmware/common/startup.c` enables CP10 and CP11 in CPACR, then DSB and ISB, first in
  `Reset_Handler`, under a define of its own that `build.py` passes for these ELFs on every target but Unicorn. Unicorn
  starts with the FPU on, and its runner maps no System Control Space (`tools/bench/unicorn/run.c`); mapping it would
  make every Unicorn entry of `reference.json` stale. No other ELF has the define, so the others keep their bytes.
- **The lists:** `common.expected_file` takes the names to `bench/firmware/fpbench/expected.txt`. The runs go through
  each adapter's `core.run_adapter`.
- **Unicorn** doesn't run the switch kernel, as it runs none of `irqbench`.
- **The sizes:** about 4 M instructions a window in the gate's build, and at least about 0.5 s on QEMU in the
  competitor build.
- **Left for feature 6,** since sim raises NOCP until then: `common.BENCHMARKS`, `reference.simulators_of`, and the
  tests that fix the benchmarks' list (`tools/bench/test_expected.py`, `tools/bench/test_membench.py`, and
  `crates/sim-model-bench/tests/benchmarks/list.rs`).

## The files that change
`bench/firmware/fpbench/`: the kernels, their header, and `expected.txt`. The header comments of
`bench/firmware/common/startup.c` and `bench/firmware/membench/main_kernel.c`. `tools/bench/build.py` and `common.py`
with their docstrings, and the tool tests. And
[benchmarks.md](../../architecture/benchmarks.md#the-benchmark-firmware), which describes the firmware.

## Tests that decide "done"
- Each ELF on its competitors: the same lines, with r0 1.
- Tool tests of the list: its names, its expected file, that a wrong line fails the verdict, and that none is in
  `common.BENCHMARKS` yet.
- `common.elf_hash` of each existing ELF in both builds on every target, before and after.
- Each kernel's disassembly in the report: the FP instructions it runs, by count.

## Risks
- **The design read ran a prototype** on the real platform layers: all four have an FPU, QEMU, QEMU `-icount`, and
  Renode run a PendSV switch with FP frames through today's triggers, and the checksums agree. What it left open is
  each kernel's window on Renode, which the author measures.

## Mechanisms added, each with what it replaces
- `build.FPBENCH`, and `FP_CFLAGS` as the flags of an ELF: replace `link`'s fixed `CFLAGS`.
- The FPU's start in `startup.c`: none replaced.

## What it deletes
Nothing.
