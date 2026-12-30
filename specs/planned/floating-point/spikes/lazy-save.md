# Spike: the block of the lazy save

Status: done (2026-12-29), on feature 1's code. Its code was throwaway and is in no commit of the
milestone; feature 3
([fp-context.md](../fp-context.md)) builds the block anew. Milestone: [floating point](../README.md#the-fp-frame).

The agreed block works for every outcome. The spike changed it in three places, each to make it smaller: the word is a
value of the state's `exception`, the check's Rust function decides CP10 and SPLIMVIOL, and every rare way out is one
exit. Paths below are in `crates/sim-arch-armv8m/src/` of the spike's code.

```text
 FP check, cold ──► execute_fp_check: CP10 now? ──no──► NOCP
                      │ LSPACT 1: CP10 as recorded refuses ──► exception SAVING, derived NOCP ─┐
                      │           SPLIMVIOL ──► LSPACT 0, the instruction, no block            │
                      ▼           else exception SAVING                                        ▼
 save block:  derived? ──yes──► take_preserve_fp_exception ──► taken | lockup | pended ──► Ended exit
                │ no                                       ▲
                ├─ first memory holds all 17 words ──► stores in place ──► LSPACT 0 ──► indirect table
                └─ else the engine's accesses ──► LSPACT 0 ──► Ended exit ; a fault: Translate::fault ──┘
```

## 1. The outcomes
Each program runs whole, cut at every cycle, and, but for the timer's and the peripheral's, split in two at each cycle;
all end alike. `SVCall` is active at 0x40.

| Case | pc after | CFSR, HFSR | FPCCR | Frame and registers |
|---|---|---|---|---|
| success | behind the instruction | 0, 0 | LSPACT 0 | S0 to S15 and FPSCR at FPCAR; a new context, FPCA 1, FPSCR FPDSCR |
| taken, *RDY 1 | the fault's handler | LSPERR or NOCP, 0 | LSPACT stays 1 | a basic frame, its return address the FP instruction; S0 to S31 as before |
| taken, *RDY 0 | `HardFault`'s | the same, FORCED | LSPACT stays 1 | the same |
| lockup: HFRDY 0, FAULTMASK 1 | 0xEFFFFFFE | the same, 0 | LSPACT stays 1 | none; nothing pends; IPSR stays |
| pended | behind the instruction | the same, FORCED if escalated | LSPACT 0 | none; taken at the handler's return, its FP frame kept |
| SPLIMVIOL | behind the instruction | STKOF of the entry | LSPACT 0 | no store, no block, no cycle |

- LSPERR and the NOCP of the recorded privilege both ran through the taken, lockup, and pended rows.
- LSPACT stays 1 where the instruction ends: `EndOfInstruction` comes before the clearing [DDI0553 rB.z §E2.1.331
  p.2059-2060]. A handler that returns to the instruction starts the save again.
- Stores before the fault stay. A save into the System Control Space faults, one of the outcomes of [§B8.2 p.267,
  RRJHJ].

## 2. Leaving in the middle and coming back
- **Out:** the check's cold path stores the flags and ITSTATE, writes `ret`, and takes `Raise::Exception`, chained to
  the save block (`translate/fp.rs:91`). It charges the block's cycles before the instruction and none for it.
- **Back:** a new block at the instruction, which runs the check again. The fast path uses the indirect table; with
  ITSTATE not 0, or after an access of the engine, the block leaves by `ExitReason::Ended`.
- **Cycles:** the save's own class once, the instruction once. The spike charges `FpStoreMultiple(17)`. The simulator
  keeps no count of instructions; the cost of 1 per instruction shows the instruction isn't counted twice.
- **From a block, a stepping version, and an IT block:** the same exit, tried, with the condition true and false.
- **From a cold copy:** never. A copy is entered behind an access, and the check comes before the first one. The copy's
  own check is dead code. An FP store that goes on in its copy after a save is tried.
- **Last of the budget:** the instruction's boundary has time left, so the save runs whole, past the deadline by its
  cost less one, as an exception entry does. The run ends at the instruction, the save done.
- **A run never ended inside the save** at any cut, but in one case: a store that both faults and ends the run.

## 3. The word and the key
- **The word** is `exception` with a new value, `SAVING`, 1 << 18 (`state.rs:388`), beside `TAKING`. No word of its
  own is needed. `set_pc` then keeps `ret` as the pc, `due` waits, and `scs::reached` refuses the save's stores, all
  with no change.
- **The key** is `SAVE_KEY`, the last address with word 1 << 10 (`translate/fp.rs:33`), from `Translate::key`
  (`translate/mod.rs:999`).
- **Readers of the key:** `exception_class` and `write_exception` (`translate/mod.rs:730`, `:750`), which must test it
  before the prefix of `EXC_RETURN`; the engine's cache and boundary table, which hold 32 bits of the word. The table
  of cold copies holds 9 bits, but the save block has no copy.
- **Readers of the word that change:** `Translate::fault` alone (`translate/mod.rs:865`), for LSPERR.

## 4. Stores that end the run or change code
- **A peripheral that ends the run** at the first, a middle, or the last store: the save completes, each store made once
  at the save's first cycle, and the run ends at the instruction. An exception's frame can't do that today
  (`specs/architecture/agenda.md`, "Limits"); the `Ended` exit is what gives it to the save.
- **Changed code:** the core runs from the RAM and the save writes over the code behind the instruction: the new code
  runs. Where it writes over the FP instruction itself, the new bytes run in its place, since the block comes back by a
  fetch. A core has fetched the old one already; no known firmware does it.
- **A store that ends the run, then one that faults:** the fault's exit drops the end's flag, so the block's last exit
  must be `Ended`, which takes it.

## 5. An exception beside the save
`PendSV`, made pending at each cut, saw four states: before the CMP; before the FP instruction with nothing begun,
LSPACT 1; before it with the save done, LSPACT 0, FPCA 0, a basic frame; behind it, with an FP frame of the new
context. The third is IMPLEMENTATION DEFINED and allowed [§E2.1.127 p.1977, §B3 RSXPP]. `SysTick` wrapping at 1 to 25
cycles gives the same end whole and cut. Where a run ended inside the save by a fault, the fault is decided first.

## 6. The entry and the return
- **`push_stack`** is written twice (`translate/exception.rs:258`): the FP one lies behind the block's code, entered by
  one test. It calls `reserve_fp_frame` (`fpu.rs:419`), `UpdateFPCCR` in Rust, before the stores, since the
  architecture updates FPCCR also where they fault. It differs in the size 0x68 and FType 0.
- **`store_frame` and `frame_loop`** needed nothing: the entry stores 8 words either way. The FP words have a loop of
  their own, `fp_words` (`translate/fp.rs:175`), from the state, with a stage only for its counter.
- **`pop_stack`** gained the FP part between INVPC's test and `restore` (`pop_fp`, `translate/fp.rs:202`): LSPACT 1
  loads nothing; else CP10 by the mode returned to, then 17 words. `load_frame` needs the frame's size in its test of
  the System Control Space (`translate/exception.rs:623`), and `restore` in SP and FPCA.
- **`exceptions.rs`:** FType in `partial_exc_return` (`:334`), the tail chain's LR (`:384`), and the frame that a lockup
  consumes (`:409`); FPCA cleared in `activate_exception` (`:351`).
- **`Fpu::NONE`:** the exception block and the return blocks of 0xFFFFFFB8, BC, B0, and A8, each also stepping, are byte
  for byte those of 553501e49, compared with the Rust functions' addresses zeroed. A displacement known only at
  translation needs `BYTE`, else dynasm writes 32 bits.
- **With an FPU and a basic frame,** over feature 1's code: the entry 2 host instructions, the test of FPCA, whose
  clearing shares the `and` of SPSEL; the return 1, FPCA cleared. Feature 1 added 1 to each. CLRONRET would add 2 to the
  return. These are counts of the code, not a benchmark.
- **The save** takes 31 host instructions in place, besides the check's two calls into Rust.

## 7. What is simpler
The separate block, with the three changes. The reasons:
- **The word `exception` over a new word:** a new word needs its own case in `key`, `set_pc`, `due`, `fault`, and
  `scs::reached`; the value needs it in `key` and `fault`.
- **CP10 and SPLIMVIOL in `execute_fp_check`,** which runs anyway: SPLIMVIOL then needs no block, and a refused CP10
  is a fault that the block finds at its start. The block has one test, not three.
- **One `Ended` exit for the slow path and the three outcomes:** the engine asks what the core does, so taken, lockup,
  and pended need no exit each. It needs a word for `Translate::stopped` that says ITSTATE is in the state
  (`translate/emitter.rs:114`), since the save block knows it only at run time.
- **The stores in the check's own cold path,** by reading only, not built: no key and no way back, but a copy of the
  stores per check, and an end of the run or a change of code in the middle of an instruction.

## What the feature has to decide or change
- **A disabled fault can pend.** `TakePreserveFPException` pends a `BusFault` whose enable was cleared after the entry
  (line 67). `each_takeable` takes any system exception that pends, so a cut run took it and a whole run didn't. The
  spike filters by SHCSR (`interrupts.rs:323`). SHCSR isn't built, so only a test's state reaches it today.
- **`Unit` needs hooks.** The spike asks `context() -> bool` at six places, the question about the kind of FPU that
  the design forbids.
- **The cost class** of the save: `FpStoreMultiple(17)`, or one of its own.
- **Nine existing tests fail.** Eight in `tests/exceptions/fp.rs` expect a frame of 0x20 bytes with FPCA 1, FPCCR
  unchanged by an entry, or LSPACT without effect: `a_store_to_cpacr_…`, `a_store_to_fpccr_…`, `msr_of_npriv_…`,
  `an_entry_and_a_return_…`, `an_entry_clears_…`, `an_entry_without_its_vector_…`,
  `a_word_that_does_not_execute_…`, and `a_list_below_the_limit_…`. `kinds::the_kinds_read_back_from_their_words`
  expects 16 values of `Exception`. The other tests of `sim`, `sim-engine`, `sim-arch-armv8m`, `sim-model-bench`, and
  `sim-model-cortex-m` pass.

## Not tried
- FPCCR.LSPEN 0: the spike reserves instead. CLRONRET. An entry with FPCA 1 and LSPACT 1 together.
- STKERR on an entry with an FP frame; a return's fault that locks up with one; an FP frame that reaches the System
  Control Space on a return.
- A store of the save that moves an interrupt line, and one that both changes code and ends the run.
- The benchmarks, `./x check`, `./x gate`, memcheck, mutation, and the board. The board alone can confirm the
  outcomes; the tests' values come from the pseudocode.
