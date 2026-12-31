# Report: derived exceptions and the stack limits

Status: feature 5 of [exceptions](README.md), design note [derived-exceptions.md](derived-exceptions.md). It records
what the author built differently from the note's words, the choices of the IMPLEMENTATION DEFINED cases, the other
authors' tests drafted, and the numbers: the 55 windows and `irqbench`'s host instructions per SVC.

## Summary
- **Derived exceptions:** a store of a frame (STKERR), the frame below the limit (STKOF), and the vector's load
  (VECTTBL) leave the exception block for `Translate::fault`, which records the cause in the state's `derived`; the run
  comes back to the block, whose rare path runs `DerivedLateArrival` and takes the target without a second
  `PushStack`. A frame's load (UNSTKERR) comes back to the return block, whose rare path takes it as INVPC is taken.
- **The target explicitly:** the rare path writes the exception it decided into the state's `exception`, its number
  with `TAKING` or `TAKING_NO_FRAME`; the block's `ExceptionTaken` reads it, and the `bsf` of the pending bits is gone.
- **A pending exception becomes due:** `PendingExceptionDetails` in Rust, called by the return block after
  `DeActivate` and by the exit of a changed state (CPS, MSR, WFI, WFE, SEV), each only where the pending word isn't 0.
- **The stack limits:** every SP-writing form checks the active stack's limit before any access and raises STKOF with
  the state as before it; the entry's `PushStack` sets SP to the limit and records STKOF.
- **Tests:** feature 4's 366 limit rows run, the 174 `!stack_overflow` ones among them; 23 tests of the author's own,
  clean under valgrind memcheck, run by hand.

## The numbers
**The windows, with the larger limit compared first** (the human's choice, below): `./x bench` against 6ae1a3ffd's
file, 2 of the 55 above 2 %, which the human accepts: membench-system-calls +2.66 %, the worst, and embench-wikisort
+2.15 %. A write of SP costs 2 host instructions where it violates neither limit: a compare against the larger and a
branch. The gate's speed check, against `main`'s file: 2 of 55 above 2 %, the worst membench-system-calls +2.69 %.

**The first measurement**, with the note's check, both limits compared before a look-up, 4 host instructions per write
of SP: +1.02 % in all and 11 windows past 2 %, membench-system-calls +4.71 % and embench-wikisort +3.99 % the worst.
The check explained most of each rise, counted at its first compare in the callgrind files of `target/bench/counts/`
(a script in `target/scratch`):

| ELF | Window | Checks | Their share | Rise |
|---|---:|---:|---:|---:|
| membench-system-calls | 20 774 128 | 190 170 | 3.66 % | +4.71 % |
| embench-wikisort | 11 096 465 | 97 896 | 3.53 % | +3.99 % |
| embench-cubic | 18 118 536 | 106 926 | 2.36 % | +2.77 % |
| embench-minver | 16 196 297 | 85 476 | 2.11 % | +2.55 % |
| embench-nbody | 11 424 861 | 56 702 | 1.99 % | +2.31 % |
| coremark | 17 335 721 | 39 386 | 0.91 % | +1.97 % |

The rest was a PUSH's `lea` of its new SP and the Rust of the translator. No check that reads only the limits costs
under 2 instructions; the human chose a word the limits' writers keep, the larger of them (the note's invariant
`limit-larger`).

**`irqbench`:** host instructions per SVC, entry and return, against the moving estimate of 225: 219 (117 + 102) on
`irqbench-svc-call` and `irqbench-svc-number`, 226.6 (122 + 104.6) on `irqbench-svc-unprivileged`, 221.4 on the mix,
from feature 3's 212 to 220: the entry's store of its target and its check of the frame against the larger limit, the
return's tests of `derived` and of the pending word. Their windows rise 2.0 to 3.2 %, the handlers' PUSH and POP
checked too.

**The gate**, with the drafts applied, on 88be9c1b8 (feature 5's branch, squashed as 0c8e396eb): `gate pass 324 s`, coverage at 100 %, no watchdog abort. The
first gate, before the larger limit, failed only in coverage: the watchdog stopped `sim-isa-armv8m::isa
undefined::second::t32` at 300 ms of CPU at a load of about 22, the known load flake; under callgrind, its CPU limit
lifted in scratch copies, the test runs 1 240.3 M host instructions before this feature and 1 258.7 M after it, +1.5 %.

**memcheck:** the 23 tests of `derived` and `limits` under valgrind memcheck, by hand: no error.

## Choices of the IMPLEMENTATION DEFINED cases
None of these shows in a board vector; each is the simulator's choice, with its reason.
- **Push non-violating locations** [DDI0553 rB.z §E2.1.394 p.2077 lines 13-16]: no. An entry whose frame lies below
  the limit stacks no word, at or above the limit either, so that no store's fault merges with STKOF
  (`MergeExcInfo` [§E2.1.303 p.2046]): the simplest, and the frame is lost either way. Since 2026-12-31 it stores the
  return address and the xPSR there, as the board does ([decision](derived-exceptions.md#how)).
- **The accesses at or above the limit of a faulting instruction** [§B3.21 p.117]: none. The check comes before the
  instruction's first access, as LDR's and STR's pseudocode does; STMDB's would store the words at or above the limit
  [§C2.4.223 p.909 lines 6-10], which the choice drops, so that a faulting instruction has one behavior.
- **VECTTBL with or without FORCED** [§B3.12 p.91]: without, as `DerivedLateArrival` sets FORCED only where the derived
  fault's original fault isn't `HardFault` [§E2.1.103 p.1962 lines 55-58], and a vector's fault creates `HardFault`
  itself [§E2.1.294 p.2040 lines 42-44].
- **A frame wrapping around 0** [§B3.21 p.116]: compared as the raw address, as `ViolatesSPLim` does; its stores fault
  where no memory is.

## Departures from the note
- **The check at the exit of a changed state is in the exit's code**, `Emitter::stop`, not in the engine: the engine
  asks `Translate::execution` and `key` through `&self`, which can't take an exception. With the pending word not 0,
  the code writes `ret` and calls the rare path, which writes the exception due into `exception`; the engine then goes
  on at the exception block's key. WFI, WFE, and SEV share the exit and the test.
- **The return block decides its tail chain in Rust:** INVPC, UNSTKERR, and a due exception call the rare path, which
  pends the fault or locks up, chooses the exception due, and writes LR, `ret`, and `exception`; the exception block
  takes it without a frame. Feature 3's tail-chain code in the exception block goes. A fault of the vector of a tail
  chain `ExceptionReturn` starts is taken by `DerivedLateArrival`, as one after a fault while returning is
  [DDI0553 rB.z §E2.1.196 p.2012 lines 81-96], in place of lines 17-67's handling of a fault in `ExceptionReturn`'s own
  `TailChain`: both take `HardFault`, or lock up in it where its vector faults too, and the lockup without
  `HardFault`'s entry, lines 28-33, needs the execution priority -1, which no due exception beats.
- **The limit's check compares against the larger limit first** (the human's choice, which changes the note's "no
  cached copy"): the state's `StackLimits` holds MSPLIM, PSPLIM, and the larger, its fields private; a value at or
  above the larger passes with no look-up; below it, the code reads IPSR and CONTROL.SPSEL for the active stack's
  limit, `LookUpSPLim`. The writers keep the larger: the `testing` seam's setters, reset's `ZERO`, and MSR through
  `write_limit`, the one writer `field!` leaves the generated code (the note's invariant `limit-larger`). The check's
  STKOF raise is inline, jumped over, not a cold path, so that the bound of cold paths per instruction, 14, holds for
  LDM of 14 registers on SP.
- **`Effects` gains `stack_limit`**, whether an instruction may raise STKOF in place of completing (a write of SP):
  the liveness pass keeps every flag before it, as before an access, and the block's most expensive exit is the most
  of all its exits, not the last one's, since a STKOF before the last instruction may cost more.
- **ADDS and SUBS to SP** compute the value written into a scratch register first and check it, then set the flags.

## The drafts
Uncommitted, the other authors' tests, for the human to agree:
- `crates/sim-isa-armv8m/tests/isa/main.rs`: the skip of the `!stack_overflow` rows, its reason, and its doc gone; UFSR's
  STKOF named `stack_overflow` beside the other bits, as the board's runner names it; the skip's test reads such a row
  as its exception. With them the 174 `!stack_overflow` rows of feature 4 run and pass. `taken`, the frame's place,
  needs no change: an entry below the limit stacks no word.
- `crates/sim-engine/tests/unit/main.rs`: `derived()` becomes `locked_up()`, and `STKERR` beside it; its 10 sites in
  callbacks.rs, code.rs, forms.rs, served.rs, and wide.rs assert the lockup, and their CFSR asserts gain STKERR (and
  wide.rs's INVSTATE, of a vector table of a window's pattern at VTOR 0). code.rs's fetch test's second address faults
  in the `HardFault` the first locked up in, so it locks up at once, without STKERR.
- `crates/sim-isa-armv8m/tests/unit/align.rs:321`: the lockup, CFSR with STKERR.
- `crates/sim-isa-armv8m/tests/unit/kinds.rs`: `ExecutionState::Derived` gone (:60); the first word no kind names is
  16, not 12, with the four new kinds (:54).
- `crates/sim-isa-armv8m/tests/unit/reset.rs`: the field `derived` in the state of a run, and its limits set through
  the seam's setters.
- The limits through `StackLimits`: `tests/isa/main.rs` sets them with the setters and reads them with the getters;
  `tests/unit/system.rs` likewise; `src/translate/runs/system.rs` reaches the words by the crate's `cfg(test)`
  accessors and expects MSR's write of the larger beside the limit's.
- `crates/sim-model-cortex-m/tests/unit/run.rs:303`: `HardFault` taken at its handler's BKPT, 23 cycles, CFSR with
  STKERR.
- `crates/sim-model-cortex-m/tests/unit/debug.rs:87`: the case of a core stopped by a frame's fault goes, since that
  stop no longer exists: the core takes `HardFault` and halts at its BKPT, which resumes.

## Left over
- The rest above 2 % (exit 1, decision): membench-system-calls +2.66 % and embench-wikisort +2.15 %, which the human
  accepts.
