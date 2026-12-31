# Feature 5: derived exceptions and the stack limits

Status: design read done (2026-12-09), its ten findings and the human's two answers in; the board's answers of
feature 4 in (2026-12-10). Milestone:
[exceptions](README.md); split off feature 3 by the human (2026-12-09), after feature 4, the stack-limit vectors on the
board. Designed against feature 3's code (50cc5c411). The Armv8-M rules are in
[exception-model.md](../../hardware/cortex-m33/ref/exception-model.md) sections 2, 3, 9, and 10 and
[registers-and-modes.md](../../hardware/cortex-m33/ref/registers-and-modes.md) section 7, each cited there; the
pseudocode is DDI0553 rB.z's.

Oracle tests: feature 4's squash `tests/vectors/` `crates/sim-isa-armv8m/tests/isa/main.rs`
`crates/sim-engine/tests/cuts/` `crates/sim-model-cortex-m/tests/benchmarks/` `crates/sim-model-bench/tests/benchmarks/`
`bench/firmware/coremark-port/expected.txt` `bench/firmware/membench/expected.txt` `bench/firmware/irqbench/expected.txt`
`bench/firmware/code-in-ram/` `crates/sim-model-cortex-m/tests/unit/end_to_end.rs`

## Goal
A fault while the core stacks a frame, reads a vector, or unstacks a frame is taken as Armv8-M says; an exception left
pending is taken when it becomes due; and every instruction that writes SP checks the stack limit. It completes
feature 3, whose interim `Stop::Derived` goes. Done when:
- a fault of a frame's store, of the vector's load, and of a frame's load is taken as `DerivedLateArrival` [§E2.1.103
  p.1962-1963] and `HandleExceptionTransitions` [§E2.1.196 p.2011-2013] say, with its syndrome (STKERR, VECTTBL,
  UNSTKERR), HFSR.FORCED where it escalates, and the lockups of section 10;
- an exception pending while one of higher priority runs is taken when the execution priority drops below it: at a
  return, tail-chained, and at a change of PRIMASK, FAULTMASK, or BASEPRI (CPS, MSR), as `PendingExceptionDetails`
  chooses [§B3.13 p.93-95];
- an instruction that writes SP below its stack's limit raises STKOF, makes no access below the limit, and leaves SP as
  it was; an entry whose frame goes below the limit sets SP to the limit, skips the stores below it, and raises STKOF;
- feature 4's stack-limit vectors pass; the ISA vectors, the benchmarks' self-checks, and slicing pass;
- the ISA harness's skip of the `!stack_overflow` rows, feature 4's, is gone (isa/main.rs);
- `Stop::Derived` and `ExecutionState::Derived` are gone;
- the 55 benchmarks' windows don't rise past 2 %, and `./x gate` passes.

Out: the FPU's lazy stacking and its faults; MSTKERR and MUNSTKERR, which need an MPU (`A-mpu-enforce`); asynchronous
exceptions (the NVIC milestone, which reuses this feature's check of a pending exception); a change of a priority
register (SHPR), which waits for an SCB model; the Security Extension's stack checks.

## How
- **The target explicitly:** feature 3's `exception_taken` takes the lowest pending bit (exception.rs:306-328), which is
  wrong once two exceptions are pending, as `DerivedLateArrival` leaves the original and the derived one
  [§E2.1.103 lines 55-64]. The entry takes its target from the state's `exception`, the one being taken, and pending
  bits stay the record of what waits; the `bsf` goes.
- **A pending exception becomes due:** one check, `PendingExceptionDetails` [§E2.1.324 p.2053], compares the highest-priority
  pending exception (group priority, then number, [§B3.13 p.95], `ComparePriorities` [§E2.1.53]) with the execution
  priority; where it wins, it's taken. It runs at the end of the return block (the tail chain without unstacking, as
  feature 3's INVPC path does [§E2.1.400]) and at the State exit, which CPS and MSR to the masks already take, and WFI,
  WFE, and SEV with them. Its common case is one test of a zero pending word.
- **A stacking store's fault:** it leaves by `ExitReason::Fault` to `Translate::fault()` (mod.rs:667), which records the
  derived cause in a new field, `derived`, beside `exception` and `ret`; the run resumes at `key()`, the exception
  block's top, whose entry tests `derived` off its common path and goes to the rare path. The rare path, in Rust, runs
  `DerivedLateArrival`: the target, HFSR.FORCED, the derived exception pended, lockup where the pseudocode says, then
  `ExceptionTaken(target, .., IgnoreFaults_STACK)` without a second `PushStack`. Per [§B3.19 p.108] the rest of the
  stacking is abandoned. The vector's fault is terminal: VECTTBL [§B3.12 p.91]; a second one can't beat HardFault, so it
  takes the original with faults ignored and locks up [§E2.1.103 lines 17-31], `ActivateException` in Rust.
- **An unstacking fault:** UNSTKERR goes the way of feature 3's INVPC, `HandleExceptionTransitions` lines 17-67
  [§E2.1.196 p.2012], by `return_fault` and the tail chain, the frame left on the stack, or lockup; `fault()` records it
  for the return block as for a stacking fault, since `key()` has no exception then.
- **The limit, chosen at run time:** `LookUpSPLim` [§E2.1.278] by the mode and CONTROL.SPSEL, which the block key
  doesn't hold (mod.rs:752-759): each check compares first against the larger of the two limits, which the state's
  `StackLimits` keeps beside them and every writer of a limit writes with it (the invariant `limit-larger`, the human's
  choice after the first measurement, 2026-12-10), and only below it reads `ipsr`, `control`, and the active limit from
  the state; no active limit is kept. The author measures its cost per PUSH and POP against the windows; the entry's
  check lands on irqbench's SVC path.
- **The limit before the accesses:** the pseudocode checks the new SP before any access and skips them on a violation:
  STMDB lines 4-13 [§C2.4.223 p.909-910], STR (immediate) lines 6-17 [§C2.4.224 p.913], LDR (immediate)
  [§C2.4.78 p.669-670], STRD [§C2.4.229 p.923], "no accesses below the limit" [§B3.21 p.117]. So the check comes
  first, per form: PUSH and STMDB on SP, POP and LDM (IA and DB) on SP, ADD, SUB, and MOV to SP, and the writeback
  forms with SP as base of LDR, LDRB, LDRH, LDRSB, LDRSH, LDRD, STR, STRB, STRH, and STRD, `_SP` lines 29-30 and
  `RSPCheck` [§E2.1.12 p.1931-1932, §E2.1.356 p.2067]: against the final value, as the board does (item 23). LDM and
  POP on SP check the SP before the loads, the board's choice of LDM's "SPLIM exception on invalid memory access"
  [§C2.4.76 p.662 lines 4-18], so every limit above the old SP faults. LDR into SP doesn't check, the board's choice
  [§B3.21 p.116]. MSR to MSP, PSP, and the limits doesn't check [§C2.4.126 p.762]. registers-and-modes.md section 7
  holds each answer with its rows. `ViolatesSPLim` [§E2.1.432] with CCR.STKOFHFNMIGN 0 from reset.
- **The entry's limit:** `PushStack` [§E2.1.335 p.2061] checks the frame's address; below the limit, SP is set to the
  limit, the stores below it are skipped, and STKOF is the derived exception, through the same rare path. Of the words
  at or above the limit the return address and the xPSR are stored, and no other.
  **Decision** (the human, 2026-12-31): sim follows the board there, whose programs show it
  ([feature 5 of the floating-point milestone](../floating-point/fp-programs-report.md)). Until then an entry below the
  limit stored no word. Where a store of the two faults, CFSR has STKERR beside STKOF, whose UsageFault stays the one
  derived exception: the simulator's choice.
- **IMPLEMENTATION DEFINED, the board's answers taken** (above); the ones no vector shows, each recorded with its choice
  and reason: whether a store's fault and STKOF of a faulting entry merge (`PushStack` [§E2.1.335 p.2062 lines 94-96],
  `MergeExcInfo`); the accesses at or above the limit of a faulting instruction [§B3.21 p.117]; VECTTBL with or without
  FORCED [§B3.12 p.91]; a frame wrapping around 0 [§B3.21 p.116].

## Mechanisms
Adds `derived` and the rare path's derived cases, the check of a pending exception (return block, State exit), the
limit check of each SP-writing form and of the entry. Replaces and deletes: `exception_taken`'s `bsf` by the explicit
target; feature 3's `Stop::Derived`, `ExecutionState::Derived`, and `fault()`'s stop for a frame's or a vector's
fault; the author's feature-3 tests of the interim stop (tests/exceptions/main.rs:662-750, four tests), superseded;
the comments that name the interim stop (memory.rs:4-5, mod.rs:643-666, state.rs:176-178, exception.rs:186, :302,
:360).

## Public API
`sim_isa_armv8m::Stop` is `{ Halted, Lockup }`, as the README's "Public API" agreed; `ExecutionState` loses `Derived`.
No other public item changes.

## Oracle tests
Feature 4's stack-limit vectors are the oracle (the harness reads and compares the limits already). As drafts the
human agrees: the harness's skip of the `!stack_overflow` rows deleted, and what an STKOF entry needs of it (the
frame's place, isa/main.rs's `taken`); and the other
authors' tests that assert the derived stop, 21 sites in 11 files, each asserting the derived exception taken or the
lockup the pseudocode gives:
- sim-engine `tests/unit/main.rs:536` `derived()`, used in callbacks.rs (2), code.rs (2), forms.rs, served.rs, and
  wide.rs (4);
- sim-isa-armv8m `tests/unit/align.rs:321`, `tests/unit/kinds.rs:60`;
- sim-model-cortex-m `tests/unit/run.rs:303`, `tests/unit/debug.rs:87`.

## Tests that decide "done"
- Feature 4's stack-limit vectors.
- The author's own, from the pseudocode: each derived case (a frame's store, the vector's load, a frame's load) with
  its syndrome and target; a derived fault that beats the original and one that doesn't, the latter taken at the
  handler's return and at a CPSIE; the lockups of section 10 (a derived fault in HardFault, a vector fault that can't
  preempt); a pending exception that doesn't beat a mask staying pending; STKOF of each SP-writing form with SP
  unchanged and no store below the limit; none for MSR; a limit raised above SP faulting at the next write; an entry
  below the limit.
- The windows of `./x bench`; PUSH and POP are in every benchmark.

## Invariants not enforced by types
- **`limit-larger`** (the human's choice after the windows' first measurement, 2026-12-10): the state's
  `StackLimits` holds the larger of MSPLIM and PSPLIM beside them, which a write of SP compares first, 2 host
  instructions; only below it the code looks the active stack's limit up. In Rust a type carries it: the fields are
  private, and only the `testing` seam's setters, each with the larger, and `ZERO`, of reset, write them. In the
  generated code no type can: the code writes the state by offsets. `field!` refuses `limits`, and only
  `translate::limit` reads the offsets, whose `write_limit`, MSR's, writes a limit and the larger in one sequence;
  the crate's own unit tests alone reach the words raw, under `cfg(test)`.
  It isn't the lazy freshness flag of FAILED_APPROACHES.md: no value is computed later or skipped, every write of a
  limit writes the larger in the same step, and no writer can reach a limit without it. Its exit: a state the
  generated code reaches through typed accessors. The tests that check it from outside: `limits::` of
  tests/exceptions, the seam's setters, reset, MSR to each limit, and a lowered limit at the next write of SP.
- **`fp-ready`** (specs/planned/floating-point/fp-state.md, "How"; fp-context.md): the state's word `ready` is 1 only
  where CPACR.CP10 lets the current privilege run FP instructions, no FP context is to be saved, FPCCR.LSPACT 0, and none
  is to be made, FPCCR.ASPEN 0 or CONTROL.FPCA 1. In Rust a type carries it for CPACR and FPCCR: `FpState`'s fields are
  private, and their setters clear the word; the end of a lazy save (`FpState::saved`) finds it 0. No type
  carries it for the mode and for CONTROL, whose words stay among the state's own. Their writers clear it: MSR CONTROL
  (`write_control`); an entry with an FP context, which may also set LSPACT, in Rust before its stores
  (`reserve_fp_frame`); a tail chain and a return's fault in Rust (`exception_return`, `return_fault`); a return in the generated code (`Emitter::restore`); and the reset, which builds the
  state anew. An entry without an FP context, FPCA 0, leaves the word, for two reasons: by the invariant, 1 with
  FPCA 0 implies ASPEN 0, so the handler has no context to make either; and the privilege only rises at an entry, so
  CP10, allowed to the code before, is allowed to the handler. In the generated code LSPACT is set by no block, and
  cleared by the save block and by a return whose registers still hold the context, both with the word 0. `field!`
  refuses `fp`, and only `translate::fp` reads the offsets. Its exit: a type that holds IPSR and CONTROL behind
  setters, if another writer of either appears. The tests that check it from outside: in tests/exceptions/fp.rs, those
  whose names end in `check_again` or `clears_the_check`, and
  `an_unprivileged_thread_raises_nocp_behind_a_handler_that_ran_an_fp_instruction`; and the saves of
  tests/exceptions/lazy.rs, which the check starts.

## Risks
- The limit check adds code before PUSH's and POP's accesses, which the windows measure.
- The pending check adds a test to every return and every mask change; irqbench's SVC path shows it.
