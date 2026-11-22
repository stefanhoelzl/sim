# sim-isa-thumb

Read first: [the IR](../sim-ir/README.md), [Engine](../../specs/architecture/engine.md),
[FP execution and stack-limit checks](../../specs/architecture/fp-and-stack-limit.md)

The Thumb front-end for Armv8-M Mainline with the DSP extension and `FPv5` single precision (Cortex-M33). It
decodes T16 and T32 instructions and translates them into well-formed `sim-ir` blocks. The entry point is
[`Thumb`], the front-end behind the `sim_isa::InstructionSet` seam; the core model builds it with its cycle
table and executes the typed traps and helpers the blocks carry.

```text
 fetch (halfwords) ──► decode ──► translate ──► sim_ir::Builder ──► Translation ──► engine
                                     │
            Config, ItState ─────────┤ cycles per instruction from the CostTable
                                     │
                                     └─ ids: StateReg, Trap, Helper, Wait ──► core model
```

## Concepts
- [`Thumb`]: the instruction set with the cycle table of one core, `Thumb::new(&costs::CORTEX_M33)`.
- [`Config`]: the translation inputs that rarely change: `EPSR.T`, `CCR.UNALIGN_TRP`, `CCR.DIV_0_TRP`, and the
  sticky `stack_limits` bit, four independent `bool` switches compared as a whole. A change flushes the code
  cache.
- [`ItState`]: the entry state of a block, ITSTATE at block entry. The engine caches blocks by PC and
  ITSTATE.
- [`StateReg`]: the state fields of the core's register block that blocks read and write, by IR register id.
- [`Trap`], [`Helper`], [`Wait`]: the identifiers the IR carries without meaning; the core model executes them.
- [`CostClass`] and [`costs`]: one class per row of the Arm timing tables, and the cycle values per core.
- [`flags`]: the encoding of `APSR.N` and `APSR.Z` as result words.
- [`fp`]: the integer-only soft float of the FP helpers.

## How it works
`InstructionSet::translate` takes a fetch function, a `BlockStart { pc, entry }`, the [`Config`], and the
maximum number of instructions, and returns a `Translation` or a `TranslateError`:
- A fetch failure of the first instruction is `TranslateError::Fetch { addr }`; a later one ends the block
  before that instruction.
- With `EPSR.T` = 0 the block fetches nothing; its first instruction raises INVSTATE.
- The optional checks of `CCR.UNALIGN_TRP` and `CCR.DIV_0_TRP` are emitted only when the bit is set.
- Every block goes through the `sim_ir::Builder`, so it is well-formed by construction. A broken rule is a
  front-end bug and comes back as `TranslateError::Invalid` with the builder's first violation.
- Each instruction starts with `InstrStart` and the cycles of its [`CostClass`], looked up at translation
  time.

The front-end caches state values as SSA values within a block. It reads a field again after a label, after
`Helper::WriteSpecial`, and after `Helper::FpCheck`, the helpers that write state fields.

### State fields
| Ids | Field | Type |
|---|---|---|
| 0 to 15 | r0 to r15; r13 is the active SP with bits 1:0 written as 0; r15 is written only as a conditional-branch target | `I32` |
| 16, 17 | N and Z as result words ([`flags`]: N is bit 31, Z is set when the word is 0) | `I32` |
| 18, 19, 20 | C, V, Q | `I1` |
| 21 | GE, bits 3:0 | `I8` |
| 22 | ITSTATE | `I8` |
| 23 | `ExclValid`, the local exclusive monitor | `I1` |
| 24 to 55 | S0 to S31, as bit patterns | `I32` |
| 56 | FPSCR | `I32` |
| 57 | `fp_ready`, read-only for blocks | `I8` |
| 58 | `splim`, the limit of the active stack, read-only for blocks | `I32` |

### IT blocks and conditional execution
- ITSTATE at block entry is a translation input. It is 0 except after an exception return or a debugger stop
  inside an IT block. Otherwise a block never ends inside an IT block: an IT block that does not fit starts
  the next block. Exceptions: an IT block that starts a block cut after fewer instructions than it has (a cap
  below 5, a breakpoint), and a fetch failure inside it. `Translation::leaves_default` is false then (ITSTATE
  after the last instruction is not 0), so the engine does not chain the block.
- Every instruction that changes ITSTATE writes it, so a fault sees the state of the faulting instruction.
- A conditional instruction runs in a `BranchIf` region. A conditional direct branch is
  `Terminator::Branch`. A conditional indirect branch stores its target in the r15 field inside the region and
  reads it after the label, because the IR has no phi.
- A conditional trap uses `Helper::Trap`. A conditional WFI or WFE completes at once and ends the block.

### Traps, helpers, and waits
Traps are reported at the trapping instruction:

| Trap | Id | Meaning |
|---|---|---|
| `Undefined` | 0 | UDF, unallocated and UNPREDICTABLE encodings, IT-position violations, FP encodings the core does not execute; ITSTATE not advanced |
| `Svc` | 1 | ITSTATE already advanced; the return address is the PC + 2 |
| `Bkpt(imm)` | 0x100 + imm | ITSTATE not advanced |
| `Usage(cause)` | 0x200 + cause | UNALIGNED, DIVBYZERO, INVSTATE, and NOCP from the front-end; INVPC, NOCP, and STKOF from the core |
| `Abandoned` | 0x300 | an exception pended by lazy FP preservation ended the instruction; no effect of its own |

Helpers have the ids 0 to 5 for `ReadSpecial` (MRS), `WriteSpecial` (MSR, may write any state field),
`ChangeProcessorState` (CPS), `SendEvent` (SEV), `ArmStateBranch` (an interworking branch to an even address
that is not an `EXC_RETURN` candidate), and `Trap` (a trap on a run-time condition: inside an IT block, a
misaligned address, a zero divisor). Then come `FpCheck` (6), `StackCheck` (7), and the pure FP helpers from 8
on, one per operation and variant ([`fp::FpOp`]). MSR, CPS, and ISB end the block after the enclosing IT block;
`FpCheck`, `StackCheck`, and the FP helpers do not.

[`Wait`] is WFI or WFE with the instruction width; the core resumes at the PC plus the width.

### Interworking
`BXWritePC` and `LoadWritePC` targets with bits 31:24 = 0xFF reach `Terminator::Indirect` unchanged as
`EXC_RETURN` candidates; the core decides by its mode, and in Thread mode such a target is an ordinary
interworking branch. ALU writes to the PC clear bit 0 (`BranchWritePC`).

### Cost classes
[`CostClass`] follows the rows of the Cortex-M4 instruction timing table: ALU, ALU writing the PC, multiply,
multiply-accumulate, long multiply, divide, loads and stores (single, PC-relative, dual), LDM and STM by
register count, exclusives, branch, table branch, IT, system, barrier, hint, wait, and exception, and the FPU
rows for FP data processing and FP divide. [`costs::CORTEX_M33`] holds the Cortex-M4 values, every entry
`approx:m4`, with the documented choice where the table gives a range.

### Floating point
FP moves, loads, stores, sign operations, VSEL, and VMRS and VMSR are integer IR on the S and FPSCR fields.
Everything that rounds, compares, or converts is a pure helper:

| Class | Instructions | IR |
|---|---|---|
| Moves | VMOV between S, core, and D registers; VMOV immediate (`VFPExpandImm` at translation time) | `GetReg` and `SetReg` on `I32` fields |
| Load and store | VLDR, VSTR, VLDM, VSTM, VPUSH, VPOP (S and D) | `Load` and `Store` of words; alignment always checked |
| Sign | VABS, VNEG | `Bin And` or `Xor` on bit 31 |
| Select | VSEL | `Select` on the APSR condition |
| Status | VMRS, VMSR | `GetReg` and `SetReg` of FPSCR; VMSR masks to the implemented bits and does not end the block |
| Arithmetic | VADD, VSUB, VMUL, VNMUL, VDIV, VSQRT, VMLA family (unfused), VFMA family (fused) | pure helper |
| Compare | VCMP, VCMPE | pure helper; the result is the new FPSCR |
| Convert and round | VCVT (integer, fixed point, half precision), VCVTA/N/P/M, VRINT | pure helper |
| Minimum and maximum | VMAXNM, VMINNM | pure helper |

- A pure FP helper takes the operand words and then the FPSCR word, and returns `result | new_fpscr << 32` in
  one `u64`. The front-end splits it with `Truncate` and `LShr` and writes the S register and FPSCR. The
  helper writes no state, so the SSA cache survives the call.
- [`fp`] transcribes the Arm pseudocode one to one, with the names kept (`fp_unpack`, `fp_round`, `fp_add`,
  `fp_mul_add`, `fp_to_fixed`). It uses no host float: `u64` and `u128` significands with a sticky bit give
  every single-precision result exactly before rounding.
- The first FP instruction of a block, and the first after a label that could skip an earlier check, emits
  `GetReg(fp_ready)`, `BranchIf(ready, L)`, `Helper(FpCheck, [kind])`, `Label L`. [`FpCheckKind`] is `Execute`
  for a valid FP instruction and `CpOnly` for an encoding that is then UNDEFINED; after the label a `CpOnly`
  instruction traps UNDEFINED, so with `fp_ready` = 1 it goes straight to that trap. Later FP instructions of
  the block skip the test. The front-end tracks "FP checked" with the same region scoping as its SSA cache: a
  check inside an IT region does not count after the region.

FP decode rules:
- Coprocessor space with CP10 and CP11 decodes to the `FPv5` encodings, including the S and D forms of VLDR,
  VSTR, VLDM, VSTM, VPUSH, and VPOP, and the two-register and D forms of VMOV [DDI0553 rB.z §C2.3.1
  p.489-504].
- Armv8.1-M FP (VINS, VMOVX, VSCCLRM, VLDR and VSTR of system registers), MVE, and VLLDM and VLSTM (no
  Security Extension) are UNDEFINED on the M33.
- Inside an IT block, VSEL, VMAXNM, VMINNM, VRINTA/N/P/M, and VCVTA/N/P/M execute as normal conditional
  instructions on the M33 [100230 r1p0-08 §C.7 p.123-124].
- Flush-to-zero does not apply to VMOV [100230 r1p0-08 §6.2.2 p.51].
- Only FPSCR is accessible through VMRS and VMSR on Armv8.0-M [DDI0553 rB.z §C2.4.406 p.1250]. `VMRS
  APSR_nzcv` writes the N and Z words in the [`flags`] encoding and C and V from FPSCR bits 31 to 28.
- The new FPSCR of a pure helper is the old value OR-ed with the new cumulative flags, and with the new NZCV
  for VCMP. The M33 has no FP exception traps [100230 r1p0-08 §6.2.4 p.51], so no FP helper traps.

### Stack-limit checks
With `Config::stack_limits` set, every instruction that writes SP compares its check value with `splim` before
its first access: `Cmp(GeUnsigned, value, splim)`, `BranchIf`, `Helper(StackCheck, [value])`, `Label`.
- Data processing (`ADD`, `SUB`, `MOV` to SP) checks the new SP inside `Emit::set_reg`.
- Writeback forms check the lower of the old and the new SP. `Emit::writeback_check` returns the token
  `SpChecked`, and `Emit::set_base` takes it, so a writeback without a check does not compile.
- `LDR` with SP as destination is not checked; it writes through `Emit::set_sp_loaded`.
- With the bit clear, no check is emitted: every limit is 0 then.

## Details and edge cases
- `ExclValid`: `LDREX` sets it, `CLREX` and every `STREX` clear it, and `STREX` stores only while it is set.
  The reservation granule of the M33 is the whole address space, so no address is compared.
- STREX order, from DDI0553 rB.z §E2.1.125 p.1976: the alignment checks first, then the monitor is tested and
  cleared, then the store. The front-end clears `ExclValid` before the conditional store, so a faulting store
  leaves the monitor cleared.
- A misaligned `STREX` fails with status 1 instead of raising UNALIGNED, as both L1 oracles do (vector
  `ldst_exclusive/0073`).
- On this single-precision core, F64 data processing and F16 arithmetic encodings are UNDEFINED; NOCP is
  checked before UNDEFINED.

## Guarantees
- Blocks are well-formed by construction; the engine runs `sim_ir::optimize` on them and does not check them
  again.
- A translation with a smaller maximum is a prefix of the block a larger one gives, for the same memory,
  start, and configuration.
- `tests/thumb/vectors.rs` runs every stored L1 vector through the decoder, the IR, and the evaluator;
  `sim-harness` runs them through the JIT and the interpreter. `tests/thumb/stack_limit.rs` checks the
  checked value and its position for every SP-writing encoding family.

## Limits
- Coprocessors other than CP10 and CP11 and the CDE encodings raise NOCP.
- The misaligned `STREX` result and the "lower of the old and the new SP" check value are not confirmed on
  hardware.

## Decisions
- N and Z are two result words, as in QEMU's Arm target. Why: a flag-setting instruction stores its result
  instead of computing two flags.
- FP arithmetic runs in pure helpers with an exact soft float. Why: FPSCR flags, flush-to-zero, and NaN
  handling must be exact, and blocks then hold no float values.
- The soft float is an own transcription of the pseudocode, not a dependency. Why: a library would still need
  wrappers for the Arm NaN, flush-to-zero, and half-precision rules, and would break the one-to-one rule.
- Writeback forms check the lower of the old and the new SP. Why: every access then lies at or above the
  checked value, and QEMU checks the same address.
