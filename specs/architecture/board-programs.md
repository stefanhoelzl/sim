# The board's programs

Crates: `sim-vectors`, `sim-vectors-format`, `vectors-oracle`, `sim-model-cortex-m`
Read first: [testing.md](testing.md), [ISA vectors](isa-vectors.md), and
[the programs' files](../../tests/vectors/README.md#the-programs)

Real hardware tests the core's own registers, the interrupts, `SysTick`, and waking ([interrupts](interrupts.md)),
as it tests the instruction set. A case is a short program, not one instruction: it sets registers, lets exceptions
happen, and logs what it reads, and each handler adds its mark, so the log holds the order of the events. The
STM32U575 runs each program once, the board's outcome is the expected one, and a test of the core model replays
every program in the gate. Only a record needs the board.

```text
 the plan ──► inputs/<group>/<name>.s ──► assembled, run by the debugger ──► results/<group>.txt
   │            ▲ the rules of a text         on the STM32U575, ./x hw              │
   └─ needs, claims ───────────────────► expect: each claim held ◄──────────────────┘
                                             │
                                             ▼
                                    expected/<group>.txt ──► the replay on CortexM ──► the board's outcome?
```

- `sim-vectors` holds the plan (`programs/plan.rs`): every program with its needs, its claim, and the manual's
  statements that it shows; the generated programs; the rules of a program's text; and the checks of `rules.txt`.
- `sim-vectors-format` holds the files, the one start state, and what an outcome holds and leaves out, which the
  oracle and the replay share.
- `vectors-oracle` runs a program on the board ([its module](../../hardware/fw/host/vectors-oracle/src/programs.rs)).
- `sim-model-cortex-m` replays ([its test binary](../../crates/sim-model-cortex-m/tests/programs/main.rs)).

The files, their formats, and the commands are in [the vector files](../../tests/vectors/README.md#the-programs).

## How it works
### A program
- **An assembly file** in the macros of the shared files, a dozen lines to a hundred, with its handlers; the vector
  table is the shared one, of 16 + 126 entries. A generated program is such a file too, each access a macro's call.
- **One start state** for every program, a table of the format crate; a program sets the rest by its instructions.
  It starts in Thread mode, since the debugger can't write IPSR, and ends at a BKPT, in a lockup, or asleep.
- **The assembler runs at `record` alone,** the pinned one, in the container of `./x hw`. A result holds the image
  that the board ran, and `expect` and the replay take it from there: no test and no check of the gate needs an
  assembler, and a replay runs the bytes that the board ran. A test holds each expected line's hash against its
  input's files, so an input that changed without a record fails the gate.
- **A program waits for what it caused:** a DSB and an ISB follow each store that can make an exception due, a read
  back before them for the line, and an ISB each `CPSIE` and each `MSR` to a mask or to CONTROL. Without them the
  Cortex-M33 executes one to four more instructions before the entry, where sim takes the exception at the first
  boundary ([limits](interrupts.md#limits)). The macros hold the barriers.
- **No observation depends on cycle timing:** the board's cycles aren't the time model's
  ([capture queue](../hardware/capture-queue.md), item 2). No program logs a count that runs or the stacked return
  address of an asynchronous exception; a wait polls a flag or a count in memory.
- **The rules of a text** are a list of the lines that a program may hold, checked over every input: the macros, a
  few instructions that reach no memory, the built registers by their names alone, never R10, R11, or a stack
  pointer. No fence of the MPU keeps a program from the System Control Space, so the register table is the fence.
- **The line that a program raises and lowers** is TIM6's: with its update flag set once by the host, `DIER.UIE` is
  the line of interrupt 49. Not the EXTI's software trigger, whose interrupt comes one instruction late behind the
  barriers.

### On the board
- **The debugger alone runs a program:** it loads the image, sets the start state, starts the core with halting
  debug, and reads the outcome at the end. No code of the ISA vectors' runner takes part, and there is no protocol:
  the runner's collect pends an NMI through ICSR, and its vector table is its own, both of which a program needs for
  itself. The core stays at its reset clock, and the host writes no FLASH register.
- **Between two programs** the host scrubs the state that one could leave: the timer of the line, the active bits,
  the registers, the fault status, and the windows. A core that a program's bug resets halts at the reset's catch.
- **Before every record** a self-test runs four programs whose outcomes come from the manual, worked by hand.
- **The core under the debugger:** `SysTick` stands still during a halt, so a program that counts wraps gives one
  outcome in every run; the halt at the end keeps `C_MASKINTS` 0, since with it at 1 VECTPENDING hides the pending
  exception [DDI0553 rB.z §D1.2.126 p.1679].

### The outcome
The end, the registers, the bytes written to the data window, and the words of the system registers. Left out: the
stack window, since an asynchronous entry leaves a frame there whose return address the Cortex-M33 and sim stack
differently, both legally; `SYST_CVR`; ISRPREEMPT of ICSR and, at an end in Thread mode, its RETTOBASE. A result
keeps the rest of the collect too, so that a later change of an outcome's fields needs no board.

### What the plan covers
From the manual's side:
- **The registers, by construction:** a sweep generated from a table of the built registers: every field of every
  word, each width at each lane, privileged in Thread mode, in a handler, and unprivileged, with the faults.
- **The manual's statements:** `rules.txt` has a line for each labeled rule and information statement of the
  manual's sections on these blocks, with the programs that show it, the test where the board can't record it, or the
  reason the simulator leaves it out. Tests hold that each line has the programs and tests that it names.
- **The decisions, by generated families:** the exception due under the masks, the priorities, and the modes;
  waking; every interrupt end to end; every pair of the sixteen priority levels; sequences three deep; the timer's
  reloads; and the changes of an exception's bits while it's active.
- **The designed programs:** which handler runs first, preemption, the tail chain, the `EXC_RETURN` values, the
  fields of ICSR in a handler, the line's rule, and a frame at the core's own registers.

A claim is what the plan says that a program shows, by the manual: its end, every word of its log, and its faults.
`expect` fails where the board's outcome doesn't hold the claim, so a wrong program doesn't become an oracle.

From sim's side, the feature that builds a block measures the regions of its code that the replay alone reaches and
names each that it doesn't with its reason, and the milestone's mutation run shows code that a program runs without
checking it. Neither is a check of the gate.

### The replay
A test binary of `sim-model-cortex-m` runs each expected line through `CortexM::run_until`, on a chip of the
programs' windows and a core with the board's options: 4 priority bits, 126 interrupts, VTOR at the code window's
start, no FPU, halting debug enabled. It sets the start state through the core's seam (`CortexM::state_mut`), as the
debugger does on the board, and compares the whole outcome. The line has a stand-in: one register at the address of
`DIER` of TIM6, whose bit 0 is the line of interrupt 49. The end `sleep` is the oracle's own: asleep at its limit,
300 ms.

## Guarantees
- Every program of `expected/` runs in the gate with the board's whole outcome; the replay skips none by its name.
- An expected line's image is the one that the board ran, tied to its input's files by their hash.
- A record changes the board's RAM, core registers, System Control Space, and TIM6 alone: no flash memory, option
  byte, or FLASH register.

## Limits
- The board is one STM32U575, a NUCLEO-U575ZI-Q with `DBGMCU_IDCODE` 0x3007_6482, another than the ISA vectors'; it
  recorded every ISA input with the same results.
- What the board can't record takes an author's test from the reference notes, named at its rule in `rules.txt`:
  the value of `SYST_CVR` at a read, a line that rises while the core sleeps, a new reload while the count runs,
  and a count that stops and goes on.
- The sweep stores from a register without bits beyond the store's width, so a narrow store that wrote them too
  would pass the replay; unit tests hold that rule ([planned](../planned/interrupts.md)).
- The probe's lock doesn't keep two worktrees of one workspace apart: a second record fails to open the probe.

## Decisions
The human decided each of these.
- Real hardware tests the three blocks, by programs recorded on the STM32U575. Not a requirement spec of the
  extractors and the reconciler. Why: the manual leaves outcomes open that the board decides, and the blocks are the
  core's, as the instruction set is.
- The debugger alone runs a program. Not a mode of the runner. Why: every program ran without code on the board,
  and the runner's collect and vector table are what a program needs for itself.
- A program is an assembly file, assembled at `record` alone. Not a builder in Rust over the ISA's descriptions,
  about 30 methods that compose an instruction's word, each to check by hand; not the assembler at `inputs`, whose
  check that the words are current would need the assembler in the gate.
- The plan covers the blocks from two directions, and in full where a sample would take a few: every word of the
  registers' arrays, every interrupt, every pair of priority levels. Why: hand-picked programs don't show that they
  cover everything.
- The programs' inputs, shared files, and expected outcomes change only by the human's decision on each change, as
  the ISA vectors' do.
- One session records every program, and a result holds the whole collect, so that the board is free early. A case
  that a later read finds missing or wrong waits for one short session or takes an author's test.
