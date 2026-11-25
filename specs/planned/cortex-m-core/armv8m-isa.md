# Feature 2: the Armv8-M instruction set

Status: built (R66; both reads' findings folded in by the lead). Milestone: [cortex-m-core](README.md).
Builds on [feature 1](framework-core.md).

## Goal
`sim-isa-armv8m`: the T32 instruction set of Armv8-M Mainline with the DSP extension, integer only, without the
Security Extension, decoded and lowered to the IR of feature 1, with the architecture's registers as slots. Done
when every stored vector of `tests/vectors/thumb/` outside the FP and `stkof` files gives its stored outcome on the
interpreter: 7 725 that complete and 175 that raise an exception, plus the 600 `no_cp` vectors of `fp_nocp*.json`.
Four of the raising ones are STREX and STLEX vectors whose stored outcome (both oracles: status 1, no fault)
contradicts DDI0553 §E2.1.125 lines 11-19 (the alignment check precedes the monitor); the runner overrides them by
the document, and capture-queue.md item 10 asks the silicon.

## Crate interfaces (no public API)
- `Armv8mConfig { priority_bits }`: the implemented priority bits, 3 to 8 (DDI0553 §B3.9; 4 on the U585), which
  BASEPRI keeps. The DSP extension is always present; the FPU, the Security Extension, and the MPU come with their
  features, and until then their instructions raise `no_cp` or `undef_instr` as DDI0553 says.
- `Armv8m::new(config, cost: impl Fn(CostClass) -> Cycles1) -> Result<Self, RefillTooLarge>`: tabulates the costs
  once; implements `sim::Isa`.
- `Armv8mSlot`: R0 to R12, `Sp` (the active stack pointer), `OtherSp` (the inactive one), LR; `N`, `Z`, `C`, `V`,
  `Q`, `Ge` (four bits); `ItState`; `T` (EPSR.T); `Ipsr`; `Primask`, `Basepri`, `Faultmask`, `Control`; `Msplim`,
  `Psplim`; `Exclusive` (the local monitor: open or exclusive; the M33's granule is the whole memory, TRM §C.9);
  `Event` (the event register); `HaltingDebug` (DHCSR.C_DEBUGEN, set by the core); `ExecutionState` (running,
  sleeping, halted, lockup); `Exception` (the kind an instruction raised, 0 for none), each kind with its exception
  number and syndrome bit (`number()`, `syndrome()`), read through `TryFrom<u32>`. The pc is beside the words (feature 1).
- `TranslationKey`: the pc, ITSTATE, and T.
- `Armv8m::reset(state, code, vtor)`: TakeReset (§E2.1.402) with its function names; UNKNOWN registers are 0, the
  simulator's choice; a faulting vector read leaves `ExecutionState` lockup and the pc 0xEFFF_FFFE (§B3.33). No slot
  records an active exception yet, so "HardFault active" waits for the exception model; the vectors are read through
  `Code::fetch`, so a vector table in read-write memory locks up until then.
- `Armv8m::exception_for(fault) -> Option<Exception>`: the architecture's kind for a feature 1 fault, by its
  `AccessKind` (fetch, read, write; a field feature 2 adds to `sim::Fault`; STREX's alignment check reads): unaligned; a fetch from an Execute-Never address of the default memory map (bits 31:29 = 010, 101, 110, 111;
  §E2.1.102, §B8.1) MemManage IACCVIOL, other fetches BusFault IBUSERR, data accesses PRECISERR; `ReadOnly` and
  `NotExecutable` are the milestone's limits, not exceptions, and give none.
- `CostClass`: legacy's classes (`legacy/crates/sim-isa-thumb/src/costs.rs:19`) without the FP ones and without
  `AluPc` and `LoadPc`; a taken branch and every write of the pc add one `Charge(cost(Refill))`, the only refill.

## Units
The IT instruction and each instruction of its block write ITSTATE, which is part of the key, so each of them is
the last instruction of its unit (feature 1's contract on `Isa::translate`). A run that stops inside an IT block resumes under the key it left. A unit ends before an
instruction whose fetch faults; only a fault of the unit's first fetch fails `translate`.

## How instructions lower
- **Data processing** composes the 17 computing ops, flags by the pseudocode of DDI0553 (carry and overflow
  composed, R66); a shift by register maps Arm's 0 to 255 rule onto the IR's mod-32 shifts with compares and
  `Select`. CLZ and RBIT compose (about 25 ops each); feature 4 measures them.
- **Order:** an instruction writes its registers, ITSTATE, and a base writeback only after its last memory
  access, so a fault leaves the state as before the instruction (DDI0553 §C1.3.5, §B3.27.5). A conditional
  instruction that doesn't execute still advances ITSTATE, then branches to `Next`.
- **Loads and stores:** the alignment check where DDI0553 requires it (LDM, STM, LDRD, STRD, LDREX, STREX, LDA,
  STL, and their variants, §B7.6). STREX checks alignment first, as `ExclusiveMonitorsPass` does (§E2.1.125):
  a `Load` with the check feeds no result, then the monitor decides the store.
- **Branches:** direct branches are `Branch` inside the unit or `Goto`; BX, BLX, POP, LDM, and LDR into the pc
  write T from bit 0 and `Goto` the target with bit 0 clear (§C1.4.7). A unit translated under T = 0 is one
  instruction that raises `inv_state`.
- **System instructions** (MRS, MSR, CPS) are `Get`, `Set`, and DDI0553's privilege checks: only a privileged
  write changes CONTROL.nPRIV and SPSEL; a change of SPSEL in Thread mode swaps `Sp` and `OtherSp`; MSR of MSP or
  PSP writes `Sp` or `OtherSp` by mode and SPSEL; BASEPRI keeps the implemented bits. A write that can unmask an
  interrupt (CPSIE, PRIMASK, BASEPRI, BASEPRI_MAX, FAULTMASK) ends in `Sync`.
- **Halting, waiting, exceptions,** each ending in `Sync` at the pc DDI0553 gives:

| Instruction | Writes | Sync pc | ITSTATE |
|---|---|---|---|
| BKPT (unconditional, also inside an IT block) | `ExecutionState` halted with `HaltingDebug`, else `Exception::DebugEvent`, HardFault DEBUGEVT (§B13.4.1) | its own | unchanged |
| WFI; WFE with `Event` clear | `ExecutionState` sleeping | next | advanced |
| WFE with `Event` set | clears `Event` | next | advanced |
| SEV | sets `Event` | next | advanced |
| SVC | `Exception` svc | next (§C1.3.7) | advanced |
| UDF, an undefined encoding, a coprocessor instruction, T = 0 | `Exception` undef_instr, no_cp, inv_state | its own | unchanged |

  What follows the `Sync` is the core's (feature 3). A memory fault comes back as feature 1's `RunEnd::Fault`;
  the core maps both routes to one exception kind. Division by zero gives 0 (CCR.DIV_0_TRP is 0 at reset).
- **UNPREDICTABLE encodings** follow the M33 TRM where it states the behavior (§C.4: LDM/STM with an empty list,
  one register, the base in the list; §C.11: single load/store writeback with Rn = Rt), else they decode as
  undefined.
- **Stack limits** are stored, not checked: the check raises an exception, which waits for the exception model.

## Tests that decide "done"
- The L1 vector runner, `tests/l1/` with `sim-engine-interpreter` as a dev-dependency: the oracles' RAM
  `0x1000_0000..0x1040_0000` read-write except the code window `0x1010_0000+128K`, read-only (legacy
  `sim-harness/src/l1/oracle.rs:6-31`); each vector sets the registers, xPSR, the monitor, and memory, runs with a
  deadline one cycle away (one instruction), and compares registers, xPSR, the pc, and the changed bytes. An
  exception outcome compares the `Exception` slot, or for `unaligned` the fault of `RunEnd::Fault`. The FP files
  (but `fp_nocp*`) and `stkof.json` are listed as skipped, with their reasons. The vectors' fixed context: Thread
  mode, privileged, MSP selected, CONTROL 0.
- Unit tests, each with its expected value cited to DDI0553 (testing.md L0), for what no vector covers: MRS and
  MSR of the stack pointers, the limits, the masks, and CONTROL; CPS; WFI, WFE, SEV, BKPT; the privilege checks;
  the `Sync` after an unmask; the cost of each class and the refill `Charge`.
- Hand-written sequences with their final state from DDI0553, each run in one run and split at every cycle: an IT
  block ending in a branch, a split between IT and its first instruction, a counted loop, LDREX and STREX in a
  retry loop.

## Risks
- Units of one instruction inside IT blocks cost a cache lookup each; a later unit that spans IT blocks needs a
  change to feature 1's contract (ideas.md `B-jit-it-blocks-in-unit`).
- Size: the lowering is new code against 17 ops; legacy's decoder and pseudocode can be copied, its lowering not
  (its IR differs). One author, one feature.

## Mechanisms
New in the rebuilt tree, replacing nothing. The author may copy decoding and pseudocode from
`legacy/crates/sim-isa-thumb/`; the diff read reads a copy as new code.
