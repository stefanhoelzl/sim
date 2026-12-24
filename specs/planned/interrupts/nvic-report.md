# Feature 4: the report

What the author of [nvic.md](nvic.md) measured, what each group of its tests showed, and where the code leaves the note.

## The numbers
**Host instructions per `SVC`,** entry and return: as before the feature. The generated code of the four windows doesn't
move by one instruction: the number's test adds two at the entry, and the return loses two, the note's estimate.

| ELF | Before | After |
|---|---:|---:|
| `irqbench-svc-call` | 220.0 | 220.0 |
| `irqbench-svc-number` | 220.0 | 220.0 |
| `irqbench-svc-unprivileged` | 227.6 | 227.6 |
| `irqbench` | 222.4 | 222.4 |

"Before" is [feature 3a's report](asynchronous-exceptions-report.md); "after" follows from the generated code of each
window, which `./x bench` gives, equal before and after.

**The windows,** `./x bench` against the base of the feature, 931c6cedc: none rises.

| Windows | Generated code | Rust | Window |
|---|---:|---:|---:|
| `irqbench-pendsv-switch` | 0 | -35.08 % | -23.85 %, the largest move |
| the three SVC kernels and their mix | 0 | -0.64 to -1.32 % | -0.01 to 0.00 % |
| the 61 others | 0 | -0.03 to 0.00 % | 0.00 % |

No stored guest cycle changes. `membench-registers-writes` stays where feature 3b left it, at +1.48 % over `main`.

**Host instructions per switch of `irqbench-pendsv-switch`:** 1 497, over its 108 800 switches, 1 966 before the feature;
the target is under 1 500, met by 3. The choice of the exception due, made twice per switch, takes 200 of them, 13 %,
698 before. By iterators over the set bits a switch took 1 627: the walks are loops that inline, and the choice keeps the
priority that it found. 1 268 of the 1 966 lay outside the walks, so the walks alone can't give much more.

**The state** takes 960 bytes, 204 before. No offset of an existing field moved: the interrupts' value lies behind them,
from byte 204 on. The ISA tests took 10.7 s of CPU before and after, the least of three runs each on a loaded machine,
whose runs spread from 10.7 to 18.0 s.

**The first-level data cache,** by callgrind's cache simulation (32 KiB, 8 ways, lines of 64 bytes), the misses of the
window, reads and writes:

| Window | Before | After |
|---|---:|---:|
| `coremark` | 2 643 + 8 330 | 2 407 + 8 141 |
| `irqbench` | 693 + 2 187 | 629 + 2 204 |
| `irqbench-pendsv-switch` | 666 + 2 162 | 651 + 2 157 |

- No window's misses rise in sum. One of the parts does, the write misses of `irqbench`, by 17, where its read misses
  fall by 64. A window that takes no interrupt touches no byte of the interrupts' value.
- **What an interrupt touches that an `SVC` doesn't:** its entry one word of the pending bits and one of the active bits;
  its return one of the active bits and one of the lines' levels. These arrays start at the bytes 204, 332, and 396, so
  an interrupt touches three words of the state, in at most three more lines. The choice in Rust reads the
  count at byte 956, the words of the core's count of the pending, the enable, and the active bits, four each on the
  board's core, and the priority's word of each interrupt that it compares.

**A hand-over with no change:** two host instructions in each turn of `run_until`'s loop, the test of one word: on a toy
chip that names its lines 871.0 per call of two turns, 867.0 on the same chip without lines. The bench machine names no
lines and has no code there.

**From a line's change to its handler's first instruction:** about 3 090, on a toy chip whose model raises its line inside
a loop of the core: from the call of `run_until` in which the model wakes to the end of the entry. It holds the end of
the loop's run, the wake-up with its delivery (585), the hand-over with the pend (about 140), the ask that decides
(about 190), and a second run of the entry alone, each run with its start and its way out.

**How the numbers were taken.** The windows: `./x bench 931c6cedc`. The parts of a switch and the caches: the runner of
the bench machine under callgrind, as `./x bench` runs it, and with `--cache-sim=yes`. The toy chips: a program of the
author's in the release profile, 1 000 and 2 000 calls, not in the tree.

## The tests
| Group of the note | Tests | What it showed |
|---|---:|---|
| the pseudocode, the line's rule, the entry and the return, and the loads at the core's own registers | 32 in `crates/sim-arch-armv8m/tests/exceptions/interrupts.rs` | each clause of RGYCN, IWTFS, and IBLWR; the numbers at the words' edges, up to 511; a frame's and a vector's load refused, with the fast path off too |
| the registers | 13 in `tests/exceptions/nvic.rs` | cores of 1, 4, 32, 33, 126, and 496 interrupts; 3, 4, and 8 priority bits; the three stores that make an interrupt due |
| the lines on toy chips, with the split runs | 20 in `crates/sim-model-cortex-m/tests/unit/lines.rs` | a rise at every cycle of a program with an `SVC`, a tail chain, and a masked stretch gives one end however the runs are cut |
| the compile tests | 4 cases in `crates/sim-model-cortex-m/tests/compile/` | the three messages, and a chip with interrupt 479 of 480 that builds and runs |

- One unit test beside the code holds `ActivateException` for an interrupt, which the model calls in a lockup alone, whose
  original exception is never an interrupt.
- Each scenario of the first and the second group compares the two counts with a recount of the bits.
- **Breakages:** of 33 breakages of the code, one at a time, 32 failed a test of this feature. The other shortens the range
  of the refused frames by the frames that begin below the System Control Space. In this feature it changed no outcome:
  the first built register lay 0x100 above the space's start and none lies in its last 0x20 bytes, so a word of a frame
  over either end was a bus fault in any case, UNSTKERR too. Since feature 5 SYST_CSR lies 0x10 above the start, and a
  frame that is loaded in place of refused can clear its COUNTFLAG before a later word faults. Two tests hold the range:
  `systick::a_frame_over_systick_s_registers_leaves_countflag`, and `below_scs::a_frame_below_the_space_is_loaded_and_one_into_it_is_refused`,
  with a RAM right below the space.

## Changes of other authors' tests
- As the note lists: the two markers in `tests/exceptions/asynchronous.rs`, one line in `tests/unit/reset.rs`, the
  replay's blocks and its chip, and the tests' names in `rules.txt`.
- The plan's test of `rules.txt` (`crates/sim-vectors/src/programs/coverage_tests.rs`): feature 4 is built, and the file
  `interrupts` holds tests that a line may name.
- **Three helpers take the state by reference,** the human's decision (2026-12-24): `Clocked::new`
  (`crates/sim-engine/tests/cuts/cases.rs`), `Runs::new` (`crates/sim-vectors/src/rules/reads.rs`), and `started`
  (`crates/sim-arch-armv8m/src/translate/runs/system.rs`), with their callers. At 960 bytes clippy's
  `large_types_passed_by_value` refuses the state by value. No value, assertion, or case changes.

## The replay
The replay ([its report](replay-report.md)) has the blocks `nvic` and `line`, a core of 126 interrupts, and TIM6's `DIER`.
Every case that needs no other block gives the board's whole outcome, at the first run: no difference to explain.

| Waits for | Cases |
|---|---:|
| nothing: runs | 585: the 130 of `scb`, 450 more of `nvic`, 5 more of `line` |
| `sleep` | 77 |
| `systick` | 57 |
| `systick`, `sleep` | 2 |

`frame/svc` and `unframe/svc` are among them: a frame's store refused, STKERR, and a frame's load refused, UNSTKERR.

**What the replay alone reaches,** by `cargo llvm-cov` over its binary, the cases alone, in regions:

| Code | Reached | Not reached, with its reason |
|---|---:|---|
| the NVIC's registers in `scs.rs` | all | the file's four others are [feature 3b's](replay-report.md#what-the-replay-alone-reaches) |
| `translate/interrupt.rs` | all, as written code | a count says that the code was emitted, not that it ran |
| the return's refusal and the entry in `translate/exception.rs` | all, as written code | the rest is the frame's store in place, for a chip whose first memory a store takes in place |
| `interrupts.rs`, the product's code | all but two | a line past the count: the board's TIM6 has interrupt 49. `ActivateException` in a lockup: the milestone's cases have none |
| what the feature changed in `exceptions.rs` | all | |
| `lines.rs` | all but one | a rise and a fall in one hand-over: a store that moves the line ends the run, so a program's pulse is two hand-overs |

Tests alone reach the debug output, `high`, and `Default` of `interrupts.rs`, which are the seam's. Of eleven breakages
of the rules, run against the replay alone, ten fail a case, among them the refusals of a frame's store and load, the
return's sample, and NVIC_ICPRn under a high line; the eleventh is the pulse in one hand-over, which the author's tests
hold.

## Where the code leaves the note
- **`Translate::input` has no default.** Its one implementor is `Armv8m`, so no test reaches a default's body, and the gate
  wants each region covered.
- **The setters act on a word of 32 interrupts,** not on one: a write of a register is one call, and a single interrupt is
  a word with one bit. One function under them writes the counts.
- **The interrupts' debug output is written by hand,** the interrupts whose bit is set and the
  priorities that aren't 0. The
  cut tests format the state for each run: the derived output took five times the instructions of such a test, over
  the watchdog's 300 ms; with the written one it takes 5 % more than before the feature.
- **The record's summary is a bit per word** of the record, still one word to test, so the hand-over visits the words that
  hold a change alone.
- **A line past the core's count** reaches nothing in `Translate::input`, by the rule of an interrupt that isn't
  implemented; the note doesn't name the case.
- **`Lines` has no `Default`,** which clippy asks for beside `new`: the agreed words name `new` alone.

## Left over
None. A core made on a bus that an earlier core ran on misses a line that is high: a limit that the lead accepted, stated at
`Lines` and `Core::hand_over`.
