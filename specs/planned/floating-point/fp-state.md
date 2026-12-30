# Feature 1: the FP state, its registers, and the moves

Status: built (2026-12-29), its architecture [decided](#decisions) by the human. Any store to a register of the FPU ends
the block, not only one to CPACR or FPCCR. Milestone: [floating point](README.md). Builds on feature 2a
([call.md](call.md)).

Oracle tests: `fp_move.json` and `fp_ldst.json`, 800 cases, which leave the skip list
(`crates/sim-arch-armv8m/tests/isa/main.rs:67`), and by encoding the 102 cases of VSEL in `fp_v8.json` and the 173 of
this feature's instructions in `fp_context.json`, whose files stay on it until 2b; the manual's pseudocode for the
registers.

## Goal
A core with `Fpv5Single` runs every FP instruction that only moves bits, behind the FP check, and has the FPU's
registers. Done when:
- the two files pass, in a block and stepping, and `fp_nocp.json` and `fp_nocp2.json` pass on both FPUs, on
  `Fpv5Single` with CPACR 0;
- CPACR, FPCCR, FPCAR, FPDSCR, and MVFR0 to MVFR2 answer as the manual says, and with `NoFpu` are bus faults, as today;
- the code of every existing benchmark is unchanged, and `./x gate` passes.

No chip names `Fpv5Single` before feature 3. The words of feature 2b are UNDEFINED on it until then.

## Public API
None. Crate interfaces: `sim_arch_armv8m::Fpu`, `Armv8m::with_fpu`, and in `sim-model-cortex-m` a constant without a
default, `const FPU: Fpu`:

```rust
/// An FPU a chip can pick: a constant of this type. Its logic is the crate's own.
#[derive(Clone, Copy)]
pub struct Fpu(&'static dyn Unit);
impl Fpu {
    pub const NONE: Self = Self(&NoFpu);
    pub const FPV5_SINGLE: Self = Self(&Fpv5Single);
}

/// The logic of an FPU, which works on the translator's internals.
pub(crate) trait Unit: Sync {
    /// Its name, by which two states compare it.
    fn name(&self) -> &'static str;
    /// The instruction of a word of CP10 or CP11.
    fn decode(&self, hw1: u16, hw2: u16) -> Decoded<Instance>;
    /// The bits of CONTROL that MRS reads and MSR writes.
    fn control_bits(&self) -> u32;
    /// Writes the code after a change of the mode or of CONTROL: the FP check runs again.
    fn check_again(&self, x: &mut Emitter<'_>);
    /// The word of the FPU's register at `addr`, `None` where it has none.
    fn read(&self, state: &Armv8mState, addr: u32) -> Option<u32>;
    /// Writes the lanes of a word to it; `None` is a bus fault.
    fn write(&self, state: &mut Armv8mState, addr: u32, word: u32, lanes: u32) -> Option<()>;
}
```

## How
- **Each FPU has its own decode tables.** `decode` (`translate/mod.rs:272`) gives a word of CP10 or CP11 to the FPU: one
  that `Nocp`'s two patterns match, so not `111x1111`, which is no coprocessor space
  [DDI0553 rB.z §E2.1.243 p.2026]. `NoFpu` answers from the core's tables, today's `Nocp`. `Fpv5Single` has a second
  static `Tables` over its own list of described instructions.
- **The vector generator stays as it is:** it plans `Armv8m::INSTRUCTIONS` with a core without an FPU
  (`crates/sim-vectors/src/cases.rs:29`, `:172`), which hold no FP instruction. Feature 4 adds the second list.
- **The state** gains a private type, `FpState`, as its last field, so no offset of today changes: S0 to S31, FPSCR,
  CPACR, FPCCR, FPCAR, FPDSCR, the check's word `ready`, and the FPU. `field!` refuses it, and one module,
  `translate/fp.rs`, knows its offsets, as `translate/limit.rs` does for the limits. FPCA stays bit 2 of `control`, its
  one place.
- **The check:** `cmp [ready], 0`, and a cold path that stores the flags and ITSTATE and calls the state function
  `execute_fp_check(state, 0)`. It leaves `ready` 0 where CP10 refuses the current privilege; with ASPEN 1 and FPCA 0 it
  sets FPCA and FPSCR to FPDSCR, the condition flags and the cumulative ones 0 [§E2.1.127 p.1977-1978]; then it sets
  `ready`. The cold path tests `ready` again and raises NOCP where it is still 0, at the instruction's address, which
  the function doesn't know. Feature 3 adds the lazy save.
- **An effect, `fp_check`,** says that an instruction has the check, as `stack_limit` does for its own
  (`translate/effects.rs`): it may leave the block, keeps the flags before it live, and counts the exception's cycles in
  the block's most.
- **Every FP word makes a check first.** One that executes makes the whole check. One that doesn't, UNDEFINED or
  UNPREDICTABLE, checks CP10 alone, NOCP where it is refused: the decode's `CheckDecodeFaults` [§E2.1.46 p.1941] comes
  before the tests for both [§C2.4.362 p.1154-1155], and `ExecuteFPCheck`, which saves and makes a context, is the
  operation's [§C2.4.397 p.1235]. It doesn't set `ready`, and the next FP instruction makes its own check. So
  `Fpv5Single` never answers with a bare decode error: an UNDEFINED word and an UNPREDICTABLE one are instances with the
  check, and the block code writes it before their resolution, also before an empty list's, a NOP on the M33. Lists
  past S31 and VMOV to two equal core registers raise UNDEFINSTR [100230 r1p0-08 §C.4 p.122, §C.11 p.127]; VSEL in an
  IT block executes as conditional [§C.7 p.123-124].
- **When a block tests again:** the emitter tracks that the check holds. The writers of what `ready` mirrors:

| Writer | What happens |
|---|---|
| a store to CPACR or FPCCR | its setter clears `ready`; `write_own` answers `Some(true)`, which ends the block after the instruction |
| MSR CONTROL (nPRIV, FPCA) | `check_again`; the next FP instruction tests |
| an exception's entry (the mode) | with FPCA 1 or as a tail chain, the setter in the Rust decisions; else nothing, since the word still holds ([feature 3](fp-context.md#how)) |
| an exception's return (the mode, FPCA) | `check_again`, and in the Rust decisions the setter |
| a reset | `ready` 0 |
| a conditional FP instruction | the tracking is dropped where the two paths join |
| a stepping version, a cold copy | each FP instruction tests |

- **The invariant `fp-ready`** isn't enforced by types for the mode and nPRIV, whose words stay where they are. It gets
  an entry beside `limit-larger`'s, with the sites above and their tests.
- **LSPACT 1,** which firmware can write to FPCCR too, makes the check start the lazy save
  ([feature 3](fp-context.md#how)).
- **Loads and stores** move each word between memory and its S register's place in the state, with no stage. They check
  alignment to 4 bytes, and those that write SP check its limit before any access. After a fault in the middle, the
  registers loaded before it keep their new values and the base its old one [§B3.27.2 p.129, p.131].
- **The largest block:** each access has a cold path, and 48 VLDM of 32 registers would need 1 536, where a block holds
  48 times 14, 672 (`translate/mod.rs:163`), and as many times the code that its buffer reserves. So a block also ends
  before the instruction whose accesses would pass 672, which no block of today reaches. `cold-paths-bounded` and
  `block-fits-arena` then hold with their bounds of today.
- **Costs,** the Cortex-M4's [100166 r0p1-04 §7.2.3 p.7-67]: `FpMove` 1; `FpTransfer` 2, a VMOV between two core
  registers and two S registers or a D register, or between a core register and one S register; `FpLoadMultiple(words)`
  and `FpStoreMultiple(words)` 1 plus the words, to 32, with VLDR and VSTR as one or two words.

## The registers
| Register | Reset | Written | Else |
|---|---|---|---|
| CPACR | 0 | CP10, CP11 | the other fields RAZ/WI; CP11 follows CP10 where they differ, and CP10 10, which is UNPREDICTABLE, refuses as 00: the simulator's choices [§D1.2.14 p.1483, §E2.1.242 p.2025]; UNKNOWN at reset in the architecture, 0 on the M33 [100230 r1p0-08 §3.1 p.33] |
| FPCCR | 0xC0000000 | the Non-secure fields | LSPENS, CLRONRETS, TS, SFRDY, and S RAZ/WI [§D1.2.100 p.1633-1638] |
| FPCAR | 0 | bits 31:3 | UNKNOWN at reset [§D1.2.99 p.1632] |
| FPDSCR | 0 | bits 26:22 | |
| MVFR0 to MVFR2 | 0x10110021, 0x11000011, 0x00000040 | | read-only |

## Tests that decide "done"
- The JSON cases above, whose reader learns S registers, FPSCR, and the fixed context.
- One test per writer of the table: an FP instruction before and after it, in one block and stepping; for the return, to
  an unprivileged thread with CP10 privileged only.
- The check: NOCP at an FP instruction after one that sets flags, with the flags in the frame; an UNPREDICTABLE and an
  UNDEFINED word with CPACR 0 and with CP10 on; a new context over a nonzero FPSCR; a cold copy.
- The loads and stores: 32 registers, a fault in the middle, UNALIGNED, and STKOF of VPUSH, VPOP, VSTM, and VLDM before
  any access [§C2.4.362 p.1156].
- A block of 48 VLDM of 32 registers.
- The registers: reset values, writable bits, lanes, and an unprivileged access.
- The decode of all words of CP10 and CP11 against legacy's decoder, once, by hand.
- A compile-fail test: a chip that names no FPU.

## Risks
- **NOCP before UNDEFINED** for a word of a disabled CP10 or CP11 is IMPLEMENTATION DEFINED [§E2.1.229 p.2022]; Arm
  recommends it for all but VLLDM and VLSTM [§B3.19 p.111 IGGMG]. Feature 4 records such words.
- **VLLDM and VLSTM** raise UNDEFINSTR without the check: from Non-secure state they are UNDEFINED before
  `CheckCPEnabled` [§C2.4.367 p.1174-1175, §C2.4.368 p.1177-1178]. The board raised UNDEFINSTR for VLSTM (item 8 of
  `specs/planned/hw-oracle/spikes/tzen0.md` at 983c36404), with CP10 off there by inference. Feature 4 records both
  words with CPACR read back as 0.
- **A core without an FPU** still raises NOCP for VLLDM and VLSTM, from `Nocp`. No chip we model lacks an FPU.
- **A reference in the state** compares by name, since the addresses of two empty statics may be equal.
- **About 20 chips in tests and examples** each gain a line, and the messages of the compile tests move with it.

## Mechanisms added, each with what it replaces
- `Fpu`, `Unit`, and its tables: replace the core's fixed NOCP for CP10 and CP11 on a core with an FPU.
- `FpState` with `ready`, the effect `fp_check`, and the emitter's tracking of it: none replaced.
- The end of a block by its count of accesses: none replaced; it stands beside the cap of 48 instructions.

## What it deletes
The two files' entries in the skip list.

## Decisions
- **Each FPU has its own decode tables** (the human, 2026-12-29). Not one table with FP entries marked. Why: a mark is
  a question about the kind of FPU in the core, and the vector generator would have to learn the FP instructions at
  once.
- **Feature 1 builds on 2a** (the human, 2026-12-29), not beside it. Why: the check's cold path is then a Rust
  function that a test can call, not about 20 host instructions written by hand. 2a is small.
- **A chip names `Fpu`,** an opaque struct over the trait `Unit` (the human, 2026-12-29), not `&'static dyn Fpu`. The
  design read built the second: the workspace's lints refuse it, since its methods name private types, and another crate
  could call them.
- **Without an FPU its registers are bus faults** (the human, 2026-12-29), as every register that isn't built. The
  architecture has CPACR's CP10 RAZ/WI and FPCCR RES0 there [§D1.2.14 p.1483-1484, §D1.2.100 p.1633]. Why: no chip we
  model lacks an FPU, so the zeros would have no user.
