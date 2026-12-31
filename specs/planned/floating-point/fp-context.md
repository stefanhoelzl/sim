# Feature 3: the FP context across exceptions

Status: built (2026-12-30), after a spike ([lazy-save.md](spikes/lazy-save.md)), its [decision](#decisions) the
human's. The deviations of the code from the agreed design are in the text below, marked "as built". Milestone:
[floating point](README.md#the-fp-frame). Builds on features 1 ([fp-state.md](fp-state.md)) and 2a
([call.md](call.md)).

Oracle tests: the manual's pseudocode, until feature 5 records the board's programs; the exception tests of today, but
the nine that [Tests](#tests-that-decide-done) names.

## Goal
A core with an FPU keeps an interrupted FP context as the architecture says. Done when:
- an entry with FPCA 1 stacks the frame of 0x68 bytes, lazily with FPCCR.LSPEN 1 and at once with LSPEN 0; a return
  loads it by FType; a tail chain keeps it; CLRONRET clears S0 to S15 and FPSCR;
- the first FP instruction in a handler saves the context, and a fault of the save has each outcome of
  `TakePreserveFPException`;
- the bench machine has `Fpu::FPV5_SINGLE`, and every benchmark stays within 2 %;
- with `Fpu::NONE` the exception block and the return block are byte for byte today's;
- `./x gate` passes.

## Public API
None. Crate interface: `CostClass` gains `ExceptionEntryFp` and `ExceptionReturnFp`.

## How
- **The entry** tests FPCA where it stacks the frame. With FPCA 1 it goes to a second `PushStack` behind the block's
  code, which differs in the size and in FType 0. That one first calls `reserve_fp_frame(state, 0)`, the pseudocode's
  `UpdateFPCCR` [DDI0553 rB.z §E2.1.418 p.2086-2087], before any store, since FPCCR changes also where a store faults.
  With LSPEN 0 it instead checks CP10 and stores S0 to S15 and FPSCR behind the basic frame [§E2.1.335 p.2061-2062], a
  fault as STKERR, a refused CP10 as NOCP. The word at 0x64 isn't written. Below the stack limit no FP word is stored
  and no CP10 is checked: STKOF alone, the board's, where the pseudocode has NOCP beside it [§E2.1.335 p.2062] and rule
  RVNSK lets the entry abandon its stacking [§B3.19 p.108].
- **`ActivateException`** clears FPCA with SPSEL, in one instruction. As built, it leaves the FP check's word: an entry
  with FPCA 1 clears it in `reserve_fp_frame`, a tail chain in `exception_return`, and an entry with FPCA 0 has no
  need to, since the word is 1 there only with ASPEN 0, and the privilege only rises at an entry. Why: an instruction
  less on the entry's common path.
- **The check** meets LSPACT 1 in `execute_fp_check`: CP10 refused for the privilege in FPCCR.USER is a fault of the
  save, NOCP, in `derived`; SPLIMVIOL clears LSPACT, with no store; else the save runs. In the first and the last case
  the state's `exception` is `SAVING`, a value beside `TAKING`, and the check's cold path leaves for the save block, the
  FP instruction in `ret`, charged nothing for it.
- **The save block,** at a key of its own, tests `derived` first. Without a fault it stores the 17 words at FPCAR, in
  place where the first memory holds them all, else by the engine's access, clears LSPACT, and goes back to the
  instruction, which runs its check again. A store's fault comes back to the block with LSPERR in `derived`
  (`Translate::fault`), and the block calls `take_preserve_fp_exception`: taken now, locked up, or pended with LSPACT 0.
- **One exit:** the way in place leaves through the indirect table. Every other leaves by `Ended`, which lets the engine
  end the run, drop changed code, and ask what the core does. Its word says that ITSTATE is in the state.
- **The return** gets the frame's size from its key's FType. With FType 0 and LSPACT 1 it clears LSPACT and loads
  nothing, since the registers still hold the context; else it checks CP10 for the mode returned to and loads the
  17 words [§E2.1.330 p.2057-2058], FPSCR's reserved bits as 0. FPCA becomes NOT FType, also where a fault of the
  return locks the core up [§E2.1.196 p.2012]: as built, the block writes it with SPSEL, before the frame's loads, by
  the same instruction where it can, and `return_fault` has no part in it. A frame whose FP words reach the System
  Control Space is refused only where the return loads them, so not with LSPACT 1. The tail
  chain's LR keeps FType [§E2.1.400 p.2079].
- **CLRONRET** with FPCA 1 clears S0 to S15 and FPSCR, as built right before `DeActivate` and the write of FPCA, which
  no program can tell from the pseudocode's order, so before the test of what pends, once: not where the return
  raises INVPC for an exception that isn't active, and not when the block comes back with a fault.
- **No question about the kind of FPU:** `Unit` gains what an FPU writes or answers, and `NoFpu` gives today's code:
  - the code that chooses the entry's frame, and the code of a return's FP part and of CLRONRET: nothing;
  - the most that the entry costs: the basic frame's;
  - the frame of an `EXC_RETURN`, its size and FType: the basic one, whatever FType says;
  - the bits that an entry clears come from `control_bits`, which exists: all but nPRIV.
- **A disabled fault can pend:** `TakePreserveFPException` pends a BusFault or a UsageFault by FPCCR's *RDY bits, which
  firmware can write, whether or not it is enabled. `each_takeable` (`interrupts.rs`) then takes only enabled ones, as
  `PendingExceptionDetails` asks.
- **Costs:** the Cortex-M4's exception entry and return take 17 cycles more where they store or load the FP words
  [100166 r0p1-04 p.3-48], so `ExceptionEntryFp` is 29 and `ExceptionReturnFp` 27. An entry that reserves the words, a
  return that loads none, and an entry whose FP store faulted cost the basic frame's. The save costs
  `FpStoreMultiple(17)`, 18. The manual gives no number for the last four, so they are estimates. An exit charges a
  constant, so each cost has an exit of its own; the second one of the entry has its own `ExceptionTaken`, as
  `entry_left` has.
- **The save isn't interruptible,** which is IMPLEMENTATION DEFINED [§E2.1.331 p.2059]; the Cortex-M33 restarts it
  [100230 r1p0-08 §6.2.4 p.52], which firmware sees only in its timing.
- **The simulator's choices,** each the pseudocode's, which feature 5 records on the board:
  - CLRONRET makes no CP10 check on Armv8.0-M [§E2.1.121 p.1972], where rule RQFCN asks for one [§B3.22 p.120];
  - CLRONRET clears first where LSPACT is 1 too, so a return that then loads nothing leaves zeros;
  - SPLIMVIOL is 0 where the limit lies inside the frame, below S0's word, and the save stores [§E2.1.418 p.2086], where
    RVBHY reads otherwise [§B3.19 p.109];
  - a *RDY bit 1 with HFRDY 0, UNPREDICTABLE [§E2.1.401 p.2079], counts as 0: the fault escalates, as on the board
    ([feature 5](fp-programs-report.md)), where this feature had each bit decide alone.
- **UNKNOWN registers** keep their values, after a save too.

## Tests that decide "done"
- The spike's programs, each run whole, cut at every cycle, and split in two at each: a save that succeeds; LSPERR and
  NOCP, each taken, escalated, locked up, and pended; SPLIMVIOL; from a block, a stepping version, and an IT block; with
  a store that ends the run, that changes code, and that does both; with an exception pending at every cycle around it.
- What the spike didn't try: LSPEN 0 with each fault, and below the limit with CP10 refused; CLRONRET before a return, a
  tail chain, and with LSPACT 1; an entry with FPCA 1 and LSPACT 1, which with LSPEN 1 overwrites FPCAR and FPCCR and
  with LSPEN 0 stores and leaves LSPACT 1; STKERR and STKOF with
  an FP frame; a return's fault with one, taken and locked up; an FP frame that reaches the System Control Space on a
  return; a save whose store moves an interrupt line.
- FPCCR as an entry records it: each *RDY bit by its fault's enable and priority. An entry never records HFRDY 0, so the
  lockup's test writes FPCCR, as firmware can; so does the test of a disabled fault that pends.
- A refused CP10 with SPLIMVIOL 1, where NOCP wins, and the limit inside the frame.
- FPCA after a return that locks up, for both FTypes, by INVPC, UNSTKERR, and NOCP.
- FType 0 on `Fpu::NONE`: the tail chain's LR, and a lockup, which consumes 0x20 bytes.
- An entry with an FP frame from an IT block. The cycles of each cost above.
- Two threads with FP contexts switched by PendSV, and by an interrupt inside FP code, each keeping S0 to S31.
- The blocks of `Fpu::NONE` against today's bytes, once, in the report; and that the benchmark tests' cycles stay.
- One run of `./x memcheck` on these tests.
- **Tests of feature 1 that change,** since an entry now stacks and clears the context, as built: seven of
  `crates/sim-arch-armv8m/tests/exceptions/fp.rs`, `a_store_to_cpacr_…`, `a_store_to_fpccr_…`, `msr_of_npriv_…`,
  `an_entry_clears_…`, `an_entry_without_its_vector_…`, `a_list_below_the_limit_…`, and `an_entry_and_a_return_…`; and
  the count of exceptions in `tests/unit/kinds.rs`. Each keeps its rule; only the frame, FPCCR, or LSPACT that it
  expects changes, by the manual.
  - `an_entry_and_a_return_…` sets ASPEN 0 and is now `a_return_to_an_unprivileged_thread_…`. Why: with a context, the
    return's own check of CP10 raises NOCP before the thread's next FP instruction can, whose check it tests.
  - `a_list_of_no_register_…` changes too, by a correction of feature 1: a word that doesn't execute makes no context
    ([fp-state.md](fp-state.md#how)). For the same reason `a_word_that_does_not_execute_…`, which the spike's report
    names, keeps its basic frame, as do feature 2b's tests of words that raise UNDEFINSTR.
- **Test of feature 2b that changes:** `each_kind_of_arithmetic_makes_the_check_first`, whose NOCP comes in an active
  context, so on an FP frame.

## Risks
- **The 2 % on `irqbench`:** with an FPU and a basic frame the entry has 2 more host instructions than without one, and
  the return 3 on the main stack. The highest rise is `irqbench-svc-number`'s, 1.7 %, so one or two further
  instructions on these paths pass the limit.
- **The outcomes have no oracle but the manual** until feature 5.
- **An FP instruction that its own save overwrites** runs as the new bytes, where a core has fetched the old ones. No
  known firmware does it.
- **Feature 2b changes `fpu.rs` and `descriptions/fp.rs` beside this.** It adds instructions and touches no exception
  code; the lead merges.

## The machines with the FPU
As built, `BenchMachine` and `CpuOnly`, the machine of its memories alone, both have `Fpu::FPV5_SINGLE`. Why: both are
the U585's Cortex-M33.

## Mechanisms added, each with what it replaces
- The save block, `SAVING`, and `take_preserve_fp_exception`: replace the check's disregard of LSPACT.
- `Unit`'s parts of the entry and the return: replace the fixed size 0x20 in `translate/exception.rs`.

## What it deletes
Nothing. The texts that become false change with it: `fp-ready` in
`specs/planned/exceptions/derived-exceptions.md:126`, which gains LSPACT and the new writers; section 2 of
`specs/hardware/cortex-m33/ref/tzen0.md`; and the doc of `return_block`.

## Decisions
- **The save block in the spike's shape** (the human, 2026-12-30). The agreed design had a word of its own for a
  running save, and the block checked CP10 and SPLIMVIOL. The spike has a value of `exception` instead, and the
  check's Rust function decides the two. Why: a new word needs a case in five places, the value in two; and the block
  then has one test at its start instead of three.
