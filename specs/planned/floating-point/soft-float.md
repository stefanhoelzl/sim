# Feature 2b: the FP arithmetic in soft float

Status: built (2026-12-30), its [decision](#decisions) the human's. Milestone:
[floating point](README.md#the-soft-float). Builds on features 1 ([fp-state.md](fp-state.md)) and 2a
([call.md](call.md)).

Oracle tests: the 11 FP JSON files still on the skip list (`crates/sim-arch-armv8m/tests/isa/main.rs:73`), whose
outcomes QEMU and Unicorn agree on; Berkeley TestFloat 3e; the manual's pseudocode.

## Goal
A core with `Fpv5Single` runs every FP instruction that rounds, compares, or converts, exact in its result and in FPSCR.
Done when:
- the skip list is empty and goes, and the files pass in a block and stepping;
- the soft float agrees with TestFloat for every operation that TestFloat has, in every rounding mode;
- the generated code of every benchmark is unchanged, and `./x gate` passes.

No chip names `Fpv5Single` before feature 3.

## Public API
None. Crate interface of `sim::exec`, the sibling of `call_state` ([call.md](call.md)):

```rust
/// An argument of a call: the `u32` of the state at the displacement that `BlockOut::field` gives, or a constant.
pub enum Arg { Field(i32), Imm(u32) }
/// Calls `f` with the values of `args`, the map's registers a call doesn't keep saved around it; its result is in rax.
/// `f` reaches no state. Clobbers rax, rcx, rdx, the xmm registers, and the host flags.
pub fn call_value(&mut self, f: extern "C" fn(u32, u32, u32, u32) -> u64, args: [Arg; 4]);
```

## How
- **The instructions:** VADD, VSUB, VMUL, VNMUL, VDIV, VSQRT; VMLA, VMLS, VNMLA, VNMLS, VFMA, VFMS, VFNMA, VFNMS; VCMP
  and VCMPE, with a register and with zero; VCVT, VCVTR, VCVTA, VCVTN, VCVTP, and VCVTM to and from integers; VCVT to
  and from fixed point; VCVTB and VCVTT; VRINTA, VRINTM, VRINTN, VRINTP, VRINTR, VRINTX, and VRINTZ; VMAXNM and
  VMINNM. Each is described in `descriptions/fp.rs` as the moves are, behind the check, its double-precision form
  UNDEFINED.
- **The soft float,** a module of its own, `softfloat.rs`, is the port of
  `4aadb1006:legacy/crates/sim-isa-thumb/src/fp.rs` with the pseudocode's names. It uses no host FP and knows nothing
  of the state or of an instruction.
- **What the port changes:**
  - Legacy's `FpOp`, 49 numbered operations behind one `eval`, goes. Each operation is a function, `fp_add(a, b, _,
    fpscr)`, whose address the code calls, so nothing picks an operation at run time.
  - What an instruction fixes is a constant argument where one of the four is free: the fraction bits, VCMPE's `E`,
    VRINTX's `exact`, the half that VCVTB and VCVTT mean, and a directed rounding as a number, the last arm of whose
    decode takes the rest. The others are const generics: the signs of the multiply-accumulates, which need all four
    arguments, `fp_mul_add::<true, false>`, and the size and the signedness of fixed point. An instruction that rounds
    by FPSCR.RMode has a function of its own.
  - The three formats that `FPRoundBase` rounds to, single, half, and alternative half, are types of a private trait
    `Format` with constants, not an enum that each step matches.
  - Legacy's debug check of a nonzero significand becomes a `NonZeroU128`. `FPRound` takes the four modes of RMode alone
    [DDI0553 rB.z §E2.1.169 p.1994], a type apart from the directed one, and the clamp of the fraction bits goes, since
    the decode refuses them.
- **The code of an instruction:** the emitter's `clobber()` first, which stores the Arm flags that live in the host's,
  and no scratch register held; `call_value` with S registers and FPSCR as fields; then the low word of rax into Sd
  and the high one into FPSCR. VCMP and VCMPE write FPSCR alone. No register of the map is an argument, so nothing is
  stored for the call. VCVTB and VCVTT pass the old Sd and which half they mean, and get the whole new Sd.
- **Exits:** none of these instructions leaves the block behind its check.
- **The contract:** `Translate`'s `# Safety` (`crates/sim/src/exec/block.rs:186`) lets the code call Rust by
  `call_value` too, whose function reaches no state, and the `// SAFETY:` of the `unsafe impl`
  (`crates/sim-arch-armv8m/src/translate/mod.rs:796`) names its callers.
- **UNPREDICTABLE:** negative fraction bits raise UNDEFINSTR, the simulator's choice by `Unpredictable::Encoding`: the
  TRM doesn't name the case, the manual allows it [§C2.4.324 p.1076], and feature 4 records it. The should-be bits of
  VCMP and VCMPE with zero [§C2.4.320 p.1068] are described as such. In an IT block VCVTA, VCVTN, VCVTP, VCVTM, VRINTA,
  VRINTN, VRINTP, VRINTM, VMAXNM, and VMINNM execute as conditional instructions [100230 r1p0-08 §C.7 p.123-124],
  as VSEL does. `Unpredictable::SelectInItBlock` serves them all, under a name that says so.
- **Costs,** the Cortex-M4's [100166 r0p1-04 §7.2.3 p.7-67]: `FpArithmetic` 1, `FpMultiplyAccumulate` 3, and
  `FpDivide` 14, also for VSQRT. The instructions that the Cortex-M4 lacks take 1.
- **TestFloat's build:** `tools/tool/testfloat.py` compiles SoftFloat, with its Arm specialization, and `testfloat_gen`
  with `cc` from the two archives, whose pins come back to `env/versions.toml`. It needs no `make`: cargo's linking
  already needs the C compiler. `tools/tool/install.py` learns to unpack a zip.
- **Its PATH:** the four places that build one for tests: `tools/cargo/cargo.py` (`env`, for `test` too),
  `tools/gate/gate.py` (`tool_path`, for `./x check` too), `tools/gate/mutants.py`, and `tools/memcheck`. The `caches`
  job of `.github/workflows/gate.yml` caches it.
- **Its tests** are legacy's, ported into the crate, since `softfloat.rs` is private: they start the generator, read its
  cases, and derive each case's FPSCR from its index, so every run is the same. A test is one operation in one rounding
  mode. An operation of two operands runs level 1, 46 464 cases, in 12 to 16 ms (the design read measured it); one of a
  single operand has at most 600 cases there and runs 100 000 of level 2. The multiply-add runs every 13th of the first
  million of its 6 million cases, 124 to 154 ms.

## Tests that decide "done"
- The JSON files, whole, in a block and stepping. The parts of them that feature 1 runs by encoding
  (`crates/sim-arch-armv8m/tests/isa/fp.rs`) go into them.
- TestFloat: add, subtract, multiply, divide, square root, fused multiply-add, compare, the conversions, and rounding to
  an integral value, with DN and the cumulative flags as the case's index gives them, and AHP too but for the half
  conversions, since the others ignore it [§E2.1.168, §E2.1.179].
- TestFloat with FZ 1, on the cases without a subnormal operand: its result, but a zero of its sign with UFC alone where
  the result is subnormal or flagged as underflow [§E2.1.169 p.1993].
- The soft float's own rules from the pseudocode, legacy's `fp/tests.rs` ported: subnormal operands under FZ with IDC,
  the alternative half precision, fixed point, NaN selection, and the unfused multiply-accumulates, whose two steps
  TestFloat checks and whose composition and NaN signs these tests check.
- Flags set by CMP before an arithmetic instruction and read by a branch after it, in one block, and in an IT block.
- `call_value`: the arguments of both kinds, the result, the registers saved, the stack's alignment; a compile-fail test
  isn't needed, since the signature names no state.
- NOCP before each kind of instruction, UNDEFINED for each double-precision form and for
  VCVT.F64.F32, whose word lies among the single-precision ones [§C2.4.323], and the UNPREDICTABLE words, those of an
  IT block each.
- One run of `./x memcheck` on the FP tests, which runs the generated call.
- The decode of all words of CP10 and CP11 against legacy's decoder at 4aadb1006, once, by hand, now with the
  arithmetic.
- The host instructions of a VADD, a VMUL, a VFMA, and a VDIV, call included, in the report. No target: feature 6
  measures the share, and these numbers say what a native path could save.

## The cost
Host instructions of one operation with its call, by callgrind in the release build, one set of ordinary operands each
(2026-12-30):

| VCMP | VMUL | VDIV | VSQRT | VADD | VFMA | VMLA | for comparison, VMOV |
|---|---|---|---|---|---|---|---|
| 89 | 281 | 332 | 344 | 402 | 433 | 664 | 2 |

## Risks
- **QEMU and Unicorn share their soft float,** so the JSON files are one oracle, and TestFloat's is Berkeley's, from
  which QEMU's descends. Ours is transcribed from the pseudocode. Feature 4's board vectors settle FZ, DN, and AHP.
  Until then the alternative half precision rests on the manual and 300 JSON cases.
- **Unicorn and QEMU disagree** on the rounding of fixed point to float under another RMode; the manual says to nearest,
  as QEMU does (legacy's finding, `testfloat.rs` at 4aadb1006).
- **The soft float uses 128-bit integers,** which cost most of an operation. The port keeps them: a faster form is
  feature 7's question.
- **The gate builds `testfloat_gen`** on a new machine, from two downloads of about 1 MB in all.

## Mechanisms added, each with what it replaces
- `BlockOut::call_value` and `Arg`: none replaced; it shares `call_state`'s saving of registers.
- `softfloat.rs`: replaces the UNDEFINED that the arithmetic words raise today.
- `tools/tool/testfloat.py`, and the zip in `install.py`: none replaced.

## What it deletes
The skip list of the ISA tests with its reason and its test, and feature 1's runs of parts of files.

## Decisions
- **TestFloat runs when the tests run** (the human, 2026-12-29), not from cases committed as files. Why: the cases are
  46 464 lines per operation and rounding mode, and the generator makes them faster than a file is read. The price:
  `./x check` and the gate need one more built tool. A new machine needs no new program for it: cargo's linking
  already needs a C compiler.
