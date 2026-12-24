# Feature 5: the report

What the author of [systick.md](systick.md) measured, what each group of its tests showed, what the board's programs
gave, and where the code leaves the note. The profiling run is a report of its own,
[profile-report.md](profile-report.md).

## The numbers
**The spike,** `refused` alone reading the budget and the word and passing the cycle, on `./x bench main`: against the
branch before it, `irqbench-pendsv-switch` rose 0.27 %, 4 host instructions for each of its stores of ICSR, and no other
window more than 0.03 %. `membench-registers-writes` stayed at +1.48 % against `main`.

**The windows of the finished feature,** `./x bench main`:

| Windows | Against `main` | Against feature 4 |
|---|---:|---:|
| `membench-registers-writes` | +1.48 %, the largest rise | 0.00 % |
| the four of `irqbench`'s SVC kernels | +0.20 to +0.29 % | 0.00 % |
| `irqbench-pendsv-switch` | not on `main` | +1.07 % |
| every other | at most +0.07 % | at most +0.03 % |

- No window's generated code moves against feature 4, and no stored guest cycle of an existing benchmark changes.
- **A PendSV switch** takes 1 513 host instructions, 1 497 with feature 4: 4 for the cycle, 12 for the bound at the ask.
  Feature 4's target, under 1 500, is missed by 13.
- **An `SVC`** costs what it did, 220, 220, 227.6, and 222.4 on the mix: the windows' generated code is the same.
- **`event` and `spent` on a chip that never enables SysTick:** nothing in generated code. In Rust `sigbench` takes 203
  026 instructions more over 14 890 runs, about 14 a run, 0.002 % of its window.

**The state** takes 992 bytes, 960 with feature 4; `SysTick` starts at byte 960, so no existing offset moves.

**Host instructions per tick,** by one callgrind run each, a window over its ticks:

| | poll | wfi | preempt |
|---|---:|---:|---:|
| the entry | 119 | 119 | 120 |
| the return | 100 | 100 | 100 |
| the handler, its accesses among them | 79 | 62 | 92 |
| the program between two ticks | 388 588 | 44 | 4 122 |
| Rust: the run's end and start, the choice, and compiling | 8 695 | 1 457 | 955 |
| the whole window | 397 581 | 1 782 | 5 389 |

**How the numbers were taken.** The windows: `./x bench main --write`. The parts: the callgrind files that it leaves in
`target/bench/counts/`, summed over the blocks of the window's map. The state's bytes: `size_of`, in a test that isn't
kept.

## The reloads
No reload changes: the estimates were exact. Between two ticks of one call sim executes 91 414 to 91 416 instructions
in the poll kernel, 91 415 on the average, and 1 143 in the preempt kernel, by a run per instruction with the entry and
the return taken off. The windows of the competitor build, over their ticks, two runs per exception taken off sim's:

| Kernel | sim | QEMU `-icount` | Renode |
|---|---:|---:|---:|
| poll, 7 500 ticks | 91 426.2 | 91 408.6, -0.02 % | 91 402.6, -0.03 % |
| preempt, 200 000 ticks | 1 143.9 | 1 150.7, +0.59 % | 1 100.6, -3.79 % |

Every run passed its verdict. **The preempt kernel's tick on Renode is 3.8 % short,** over the note's 1 %, which
the human accepts (2026-12-24): Renode's SysTick counts in steps of 100 instructions, so a tick is 1 100 or 1 200, and
11 counts are the nearest to sim's 1 143.

## The board's cases
All 721 recorded programs run, and each gives the board's whole outcome: the 136 that waited, 57 of `systick`, 53 of
`sleep`, 24 of both the NVIC and `sleep`, and 2 of `systick` and `sleep`, passed on their first run. **There is no
difference between the board and sim,** and no change of the simulator or of a case came from the replay.

**What the replay alone reaches,** by `cargo llvm-cov` over the replay's binary without its own tests:

| Code | Regions |
|---|---:|
| `crates/sim-arch-armv8m/src/systick.rs` | 106 of 110 |
| `crates/sim-arch-armv8m/src/scs.rs` | 213 of 217 |
| `wakes` and `preempting` in `exceptions.rs`, `Spend::bound` and `Engine::settled` | all |

| Region that no case reaches | Reason |
|---|---|
| `SysTick::counted`, a run that ends before the wrap with the count on: the count brought forward, and no COUNTFLAG | a case is one call of `run_until`, whose runs end at the wrap; what is left of a program after `STOP_TIMER` has the count off. The split runs of the author's tests hold it |
| `scs.rs`, no register is built at the address, and a write of 1 to PENDNMISET or PENDNMICLR refused | as [feature 3c's report](replay-report.md#what-the-replay-alone-reaches) says |

The value of a count at a read is reached and not checked: no outcome holds a value that cycles decide.

## The tests
47 tests are new: 26 in `crates/sim-arch-armv8m/tests/exceptions/systick.rs`, 11 in `waking.rs` beside it, and 10 in
`crates/sim-model-cortex-m/tests/unit/systick.rs`. Nearly every scenario runs whole and cut at every cycle.

| Group of the note | What it showed |
|---|---|
| the count | the value at each cycle for the reloads 1, 2, 5, and the longest; COUNTFLAG from the wrap's cycle on; each position of an `LDM` and an `LDRD`; a new reload, a reload of 0, a stop, a resume, and a clear while it runs; 23 rows of the cost table through `CortexM` |
| the wrap's boundary | a wrap at every cycle of a program with an `SVC`, masks, a tail chain, and a fault ends as an exception that pends through the state's seam at that boundary; also inside an entry that a fault left |
| a store that moves the wrap | each register's; the `STM` over the three registers and SYST_CALIB, on a chip with a model and on one without, whole and cut |
| a halted core | the count stands, through any later call |
| waking | 20 rows of the masks, for `WFI` and `WFE`; the event register; a reset; a wrap; a line at an edge, before, and after it |
| the kernels | their lines and their stored cycles, with the fast path on and off, and in slices |

**Breakages.** Sixteen breakages of the code, one at a time: fifteen failed a test at once. The sixteenth, `WFI` leaving
the kind of an earlier `WFE`'s sleep, failed none, and got its test.

## Changes of other authors' tests
Those of the note's list, and one more, which the human agreed (2026-12-24): `the_statements_tests_exist` in
`crates/sim-vectors/src/programs/coverage_tests.rs` takes `systick` and `waking` among the files whose tests a statement
may name. No assertion changes.

## Where the code leaves the note
- **`since` has 64 bits.** The note says 32 for each field. A store may start the count at any cycle of a run, and a run
  is as long as the caller's budget: past 2^32 cycles, 27 s at 160 MHz, 32 bits would put the wrap at a wrong cycle.
- **ENABLE, TICKINT, and COUNTFLAG are one word,** at their bits of SYST_CSR, where the note has a word each. With the
  wide `since` the state takes the 992 bytes that the note names.
- **The engine bounds the budget where it asks,** in `Engine::settled`, not at the start and after `Ended` and `Fault`
  alone. So every exit that can follow a store is bound, a fault of a cold copy's fetch and a `State` exit too, and the
  note's risk "A `State` exit bounds nothing" is gone.
- **A store of a `SysTick` register asks by comparing `event` before and after it.** An ENABLE that starts a count of 0
  with a reload of 0 moves no wrap and doesn't ask, where the note names every change of ENABLE.
- **The word of the sleep's kind** is a flag, 1 for `WFE`, as the state's other flags are.
- **`SysTick` stands in backticks** in `run_until`'s documentation, which clippy asks for; the words are the note's.
- **`Translator::run`'s documentation** says that a run also ends at the architecture's own next event, since it does.
  No item changes.
- **The mutation skips of a load's arguments to `refused`** stay, with a reason that holds: a load's cycle comes from
  the context's `before`, so its word and budget are still unread. A store's skips are gone.
- **The profiling run's report** is a file of its own, as the author's brief asks, not a section here.

## Left over
- **A PendSV switch misses feature 4's target,** under 1 500 host instructions, by 13: 1 513. The diff read and the
  author found no smaller change that gives them back. Exit 1: the human accepts 1 513, missed by 13 (2026-12-24).
- **The profiling run's answer** on the indirect table is with the human. Exit 1.
- **The milestone's mutation run** is the lead's to start; its survivors come back to be sorted. Exit 1.
- **The wall time** against QEMU `-icount` and Renode, `./x bench-reference`, is the human's. Exit 1.
