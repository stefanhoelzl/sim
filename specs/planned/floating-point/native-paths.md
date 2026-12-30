# Feature 7: native paths for the FP operations

Status: built (2026-12-30; [report](native-paths-report.md)), after a spike ([native-paths.md](spikes/native-paths.md)),
its [decisions](#decisions) the human's. Milestone: [floating point](README.md#native-paths). Builds on features 2b
([soft-float.md](soft-float.md)) and 6 ([fp-benchmarks.md](fp-benchmarks.md)).

Oracle tests: the FP JSON files; the lines of `bench/firmware/fpbench/expected.txt`. The soft float, which TestFloat
tests, is what each native path has to equal.

## Goal
An FP operation runs as an SSE operation behind a guard, exact in its result and in FPSCR, and the rest calls the soft
float. Done when:
- every operation of the soft float has a native path, and each equals the soft float bit for bit;
- sim is at least as fast as QEMU in each kernel of `fpbench`, by `./x bench-reference`: 0.545, 0.576, and 0.589 s in
  the filter, the control, and the matrix kernel;
- a run with the native paths off gives the same observations;
- the other benchmarks keep their generated code, and `./x gate` passes.

## Public API
None. Crate interface of `sim::exec`: `Layout` gains `fp: FpForm`, how the translator writes an FP operation:

```rust
/// Native with FMA and F16C; native without them; or by the soft float alone, the tests' form.
pub enum FpForm { Fma, NoFma, Soft }
```

The engine picks the form beside its test for BMI2 (`crates/sim-engine/src/lib.rs:500`), where it also asks for SSE4.1,
which every CPU with BMI2 has. A test picks one by a seam of the engine, as `without_fast_path` is (`:284`).

## How
```text
 hot   FPSCR & (RMode | FZ | IXC) == IXC ? ──no──────────────────────────┐
       SSE operation ; result finite and above FLT_MIN ? ──no──┐         │
       store S[d]  ◄──────────┬──────────────┬─────────────┐   │         │
 cold                         │              │             │   ▼         ▼
       a zero result of a zero operand ──────┘             │   zero?     FZ 1 alone: operands not subnormal,
       the operation again, FZ 1 ──────────────────────────┘   │ no      then the operation again ; else
       the soft float ◄────────────────────────────────────────┴─────────┘
```

- **The guard** tests FPSCR, then the result, and in the hot code no operand, but that VCMP, VMAXNM, and VMINNM test for
  an unordered pair: with FZ 0 an infinity, a NaN, or a subnormal operand
  either shows in the result or gives the IEEE result on both sides. This changes the milestone's guard, which tested
  every operand; the spike found no mismatch, and it is 10 to 12 % faster. Each operation's FPSCR bits and conditions
  are the spike's table ([every operation](spikes/native-paths.md#4-every-operation)), which says what goes wrong
  without each.
- **The cold path** has the zero result of a zero operand, the second guard for FZ 1, and the soft float's call as
  today.
- **One table of operations:** a row names the SSE instruction, the FPSCR bits, and the conditions; one emitter writes
  the guard from it. Ties away, VRINTA, VMAXNM of equal operands, and VCMP have code of their own.
- **VFMA without FMA** is exact in double precision. The product of two singles has 48 bits and is exact in a double.
  Rounding to double is monotonic, and each tie of single precision is a double, so rounding again to single errs only
  where the double is such a tie. The low 29 bits show it, and it goes to the soft float; a subnormal result, whose tie
  lies higher, is refused by the range test. The halves need F16C and are soft in this form.
- **VMLA and its variants** guard the product and the sum. A zero product of a zero operand is accepted in the cold
  path, as a zero result is elsewhere.
- **MXCSR:** a run reads it once, at its start, and compares its control bits, without the sticky flags, with the
  default, 0x1F80. With the default it enters every time through the entry stub, which has no test. With other bits it
  enters through a holding stub (`crates/sim-engine/src/stubs.rs`), which keeps the word in its frame, loads the
  default, calls the entry stub, and puts the word back when that call returns. Why: a host program may have set FTZ or
  DAZ, with which the paths are wrong. Rust only reads MXCSR: the standard library calls loading another word undefined
  behavior. Between two entries of a run nothing changes the bits: the engine writes none, and a chip's callback, a
  nested run among them, keeps them, as Rust and the System V ABI ask. Every way out of the generated code returns
  through the exit stub, and a panic in a function that it calls aborts. The Rust that a block calls sees the default.
- **The contract:** `Translate`'s `# Safety` says that the code uses only the CPU's features that `Layout` gives, and
  what MXCSR holds.
- **Cold paths:** an arithmetic instruction writes two, the check's and its own, so `cold_paths`
  (`crates/sim-arch-armv8m/src/translate/mod.rs:379`) counts 2 for the arithmetic cost classes, and the invariant
  `cold-paths-bounded` says so. 48 of them stay far below 672.

## Tests that decide "done"
- Each path against the soft float, result and FPSCR, one test per operation, form, and FZ, each within 100 ms of CPU: a
  grid of 48 values an operand, every class and the edges of each border, so 2 304 pairs, and 24 values for three
  operands, 13 824 triples; and cases aimed at the borders of the range and at cancellations. The RModes but the nearest
  get a few cases, since what rounds by them is soft. The spike's 100 M random cases and all 2^32 operands of the
  one-operand operations run once more by hand, in the report.
- Each condition of the guard has a case that fails without it, from the spike's list.
- **That a path is taken:** per operation, ordinary operands with IXC set never reach the soft float, nor do the zero
  of a zero operand and, with FZ 1, ordinary operands. Without this a guard that always refuses would pass every other
  test.
- The ISA files in the three forms, and TestFloat's cases through the generated code, split so that each test stays
  within the limits, with VFMS, VFNMA, and VFNMS beside VFMA.
- Programs of FP instructions with IT blocks, VMSR, and accesses, whole and cut at every cycle, in the three forms.
- MXCSR, in the tests of the engine's `unsafe` module: a run from a thread with FTZ, DAZ, another rounding, and an
  unmasked exception gives the default's results and leaves the word as it was. Where valgrind doesn't model a bit, the
  test says so under `./x memcheck`.
- The largest FP block in each form, VMLA's among them, its size and its cold paths; one run of `./x memcheck`.
- `./x bench` and, on a quiet machine, `./x bench-reference`.

## Risks
- **MXCSR's test runs once a run,** also for firmware without FP. It costs `irqbench-systick-wfi`, whose runs have about
  one entry each, 1.7 %, and with the milestone's earlier features that benchmark is over the 2 %
  ([report](native-paths-report.md#x-bench)).
- **IXC 0 stays soft:** the first inexact operation of a context sets it. A handler's new context starts with it 0, so
  its first operation is soft; firmware whose results are all exact never leaves the soft float. Not measured.
- **`./x bench` counts one form.** Valgrind's CPU decides which; the author checks whether it depends on the host's, and
  only then adds `fma` to `HOST_FLAGS` (`tools/bench/bench.py`).
- **Blocks grow:** 48 VFMAs from 4.3 to 19.2 KB, and their translation from 5.3 to 13.6 µs. The largest stays far
  below the buffer.
- **Measured on one CPU,** a Zen 4.

## Mechanisms added, each with what it replaces
- The native paths and `FpForm`: the common way of an operation, where the soft float's call was the only one.
- The stubs' hold on MXCSR: none replaced.

## What it deletes
Nothing: the soft float is behind each guard.

## Decisions
- **Every operation gets a native path** (the human, 2026-12-30), not only the groups above 5 % of a benchmark. Why:
  each is a few lines on the common guard, and with the largest groups native the others are half of what is left.
- **The guard tests FPSCR and the result, no operand** (the human, 2026-12-30), where the milestone's tested each
  operand. Why: the spike found no mismatch, and it is 10 to 12 % faster.
- **S registers stay in the state,** not in xmm registers across a block (the human, 2026-12-30). That would make the
  filter and the control kernel another 28 to 35 % faster. Why: the target doesn't need it, and it adds an invariant
  that every writer of an S register has to keep.
- **MXCSR is held by a stub around the entry stub, which a run takes only where its thread's word needs it** (the human,
  2026-12-30), not loaded by Rust at a run's start and end. Why: Rust's documentation calls the second undefined
  behavior, and a test in the entry stub costs every entry.
- **FZ 1 has a second guard** (the human, 2026-12-30), though no benchmark sets FZ. Why: without it firmware that turns
  flush-to-zero on runs every FP operation in the soft float.
