# Interrupts: the core's blocks, its own registers, and its lines

Crates: `sim`, `sim-engine`, `sim-arch-armv8m`, `sim-model-cortex-m`
Read first: [the agenda](agenda.md), [signals](signals.md), [the translator](translator.md), and the hardware facts,
[exception-model.md](../hardware/cortex-m33/ref/exception-model.md) and
[system-registers.md](../hardware/cortex-m33/ref/system-registers.md)

The NVIC, the SCB, and `SysTick` are blocks of the core, which the Armv8-M architecture defines with its exception
model. Their bits are the exception model's state, so the architecture's state holds them as fields, and their
registers are views of it that the architecture answers itself. A peripheral's interrupt line reaches the core as one
of its inputs, and `SysTick` counts the core's cycles. The exception model takes what they pend where the engine asks
what the core does. [The board's programs](board-programs.md) test the blocks against real hardware.

```text
 a model's line ──► the core's inputs ──► pend rule ────────┐
                    (the chip's state)    (before a run)    ▼
 firmware ──► the core's own registers ──────────► exception state ──► due? ──► exception block
              of the SCB, the NVIC, SysTick                 ▲
 the core's cycles ──► SysTick's wrap ──────────────────────┘
```

- `sim::exec` holds the contract between an architecture and the engine: `Translate::execution`, `OWN`, `read_own`,
  `write_own`, `input`, `spent`, and `event`, and `Raise::StateAt`; `sim` also holds `Moved`, how an input of the core
  moved.
- `sim-engine` asks the architecture at a run's start and after each exit that changed the state, turns an access of
  the core's own registers to it, bounds a run by its next event, and hands the lines' record, which the bus's
  state holds, over to it (`Core::hand_over`).
- `sim-arch-armv8m` holds the exception state and the decision of the exception that's due
  ([`exceptions`](../../crates/sim-arch-armv8m/src/exceptions.rs)), the interrupts' bits and the pend rule
  ([`interrupts`](../../crates/sim-arch-armv8m/src/interrupts.rs)), the registers
  ([`scs`](../../crates/sim-arch-armv8m/src/scs.rs)), and `SysTick`
  ([`systick`](../../crates/sim-arch-armv8m/src/systick.rs)); each module's rustdoc has its rules.
- `sim-model-cortex-m` holds the processor's options, the count of interrupts among them, the lines in the chip's
  state ([`lines`](../../crates/sim-model-cortex-m/src/lines.rs)), and the run loop.

## Concepts
- **Exception state**: fields of `Armv8mState`: per exception its pending and active bit, its enable, and its
  priority, and each interrupt's line's level.
- **Due**: pending, enabled, and of a higher priority than the execution priority, the architecture's
  `PendingExceptionDetails` against `ExecutionPriority`.
- **Ask**: the call of `Translate::execution`: the engine's at a run's start and after each exit that changed the state,
  and the core's loop's, where it asks whether the core sleeps, which changes nothing for the run's own ask.
- **The core's own registers** (`Translate::OWN`): the addresses that the architecture answers from its state, for
  Armv8-M the System Control Space, `0xE000_E000..0xE000_F000`.
- **Line**: an `Input<Digital>` of the core in the chip's state, which a model's output drives by a connection to the
  consumer `Line<N>`; the **record** holds the lines that moved since the core last took it, each with how (`Moved`).
- **The core's own next event** (`Translate::event`): the wrap of `SysTick`, the cycle that takes its count from 1
  to 0.

## Who holds what
The crates follow the split of the real world.

| Level | In the real world | Crate | Holds |
|---|---|---|---|
| architecture | Armv8-M: one manual defines the instruction set, the exception model [DDI0553 rB.z §B3.9 p.80], the System Control Space [§B8.2 p.266], `SysTick` [§B11.1 p.290], and the NVIC [§B12.1 p.293] | `sim-arch-armv8m` | the instruction set, the registers, the exception model, and the SCB, the NVIC, and `SysTick`, each in modules of its own |
| processor | the Cortex-M33: an implementation of it, whose options the chip fixes, 1 to 480 interrupts and 3 to 8 priority bits among them [100230 r1p0-08 §1.3 p.11] | `sim-model-cortex-m` | those options as the core's configuration, its timing, its resolutions of the UNPREDICTABLE cases, and the run loop |
| chip | the bench machine; the STM32U585 later | `sim-model-bench` | which model drives which line, and the clocks |

"Architecture" names the thing that the engine is generic over, the type that implements `Translate`, with its value
and its state; "ISA" names the instruction set alone.

## How it works
### Taking an asynchronous exception
- **The answer decides first.** For a running core, `Translate::execution` first decides which exception is due
  (`due`, `exceptions.rs`): it writes the exception and its return address, the PC, into the state's word
  `exception`, and the run goes on at the exception block, whose key `Translate::key` answers then. Where the pending
  word is 0 it returns at once. So `execution` may change the state. The engine learns nothing of interrupts.
- **One place asks.** The exit of a changed state (`CPSIE`, `MSR` to a mask, `WFI`, `WFE`, `SEV`) holds no test of
  the pending word and no call: the engine asks after it, with the PC at the next instruction.
- **Each ask decides again.** A run can end between a decision and its block: after an exit of a changed state with
  the budget spent, after an access that ended the run, and between a return and its tail chain. At that boundary a
  line or the wrap may pend an exception of higher priority. So where the word holds a decision whose entry hasn't
  begun, the answer decides again. No instruction runs between the decision and the ask, so the pending bits only
  grow: the new decision is the old one or one of higher priority, and a tail chain's keeps its frame and its
  `EXC_RETURN` value. The answer writes the word only where an exception is due, so that a masked exception leaves
  nothing that depends on where the runs split.
- **The answer leaves three states alone:** a raised cause, as the next bullet says; a derived exception, whose block
  goes on at the same key; and the key of a return block in Handler mode, which decides over the exceptions pending
  then.
- **A raised cause stays.** The word can hold the cause of an `SVC` or of a fault at a run's start. The exception
  block pends the cause's exception and enters the one due, which may be an interrupt of higher priority: the core
  enters it with the cause's return address, and the cause's exception stays pending. The block's common case, an
  `SVC` with no exception active and no mask, tests the pending word with the active one, one host instruction per
  `SVC`.
- **After a derived exception.** A fault of an entry's frame leaves the block, and the run may end there. The block
  then compares the derived exception with the original alone, as the architecture does (`DerivedLateArrival`), so
  that entry leaves for the engine by `Raise::StateAt`, the exit of a changed state at the handler's address, and the
  engine asks before the handler's first instruction. Every other entry and every return leaves without an ask: no
  exception that they leave pending has a higher priority than the one they entered or returned to.
- **Every change reaches an ask.** A line changes between runs or ends the run, the wrap ends a run, a store of one
  of the core's own registers that makes an exception due leaves at the next boundary, a mask's change is an exit of
  a changed state, and a return decides in its block.
- **During an entry.** The entry and the return have one boundary, at their block's start. A line's change or a wrap
  during one ends the run at the boundary after it, and the next run's start asks: the core takes an exception that
  became due there, before the handler's first instruction, with a frame of its own.

### The core's own registers
- **Where the access turns.** At the head of the engine's helper for a transfer that the bus refused (`refused`,
  `sim-engine` native.rs): an address inside `Translate::OWN` goes to the architecture (`read_own`, `write_own`), any
  other faults. The range has no window, so its transfers always arrive there, and no route, leaf, or page-table
  entry knows of it ([route](route.md#the-helpers)): an access that a target answers pays nothing.
- **No target there.** A translator of an architecture and a chip with a window over the range doesn't compile: a
  constant assertion where the code builds `Translator<I, C>` fails with the message that a window of the chip lies
  over the core's own registers. A build shows it; `cargo check` doesn't. No other master reaches these registers:
  the PPB is private to the processor.
- **The answer runs on the state alone,** as a function that the code calls with the state does: it reads and
  writes only the words that the code keeps in the state across an access, for Armv8-M IPSR, CONTROL, the masks, and
  the exception state (the safety text of `Translate`).
- **`None` is a bus fault** at the access's address: a register that the simulator doesn't build, an unprivileged
  access [DDI0553 rB.z §B8.2 p.267], a frame's store, and a vector's load. The eight unprivileged forms, `LDRT`,
  `STRT`, and the others, test their address against the range in their own code and raise the same fault, since the
  engine's access forms carry no privilege.
- **A store that asks.** `write_own` answers `Some(true)` where an exception is due after the store or the store
  moved the core's next event. The instruction completes in its cold copy, and the engine asks at the boundary after
  it ([the early end](agenda.md#the-early-end)); the run goes on while its budget holds. The engine tells the ask from
  a run that the bus ended by the bus's end flag (`Bus::take_end`). An architecture with registers of its own gives
  every access its path to the end, also on a chip whose targets end no run.
- **The cycle of an access.** `read_own` and `write_own` get `at`, the run's cycle at which the access's instruction
  starts, the cycle of a target's access less the run's first, so a run cut anywhere reads the same. `read_own` takes
  the state mutably: a load of `SYST_CSR` clears COUNTFLAG.
- **A frame at these registers.** The core refuses it, one of the two outcomes that the manual allows
  [DDI0553 rB.z §B8.2 p.267], and the board's: a frame's store is STKERR and a vector's load VECTTBL, each told by
  the word `exception`; a frame's load is UNSTKERR, by one test of the stack pointer at the head of the return
  block's slow path, since a load there has no such sign. So no frame's access asks, which has no cold copy
  ([limits](agenda.md#limits)).
- **Outside a run**, host code reaches these registers through the `testing` seam of the state
  (`CortexM::state_mut`) until the debug interface (backlog `A-debug-interface`); `Bus::read` and `Bus::write` don't
  reach them.

### The parts built
The simulator builds a part whole or not at all: a register that exists answers every access as the architecture
says.

| Block | Built | Not built ([backlog](../backlog/cortex-m33.md)) |
|---|---|---|
| NVIC | the interrupt lines and their pend rule; `NVIC_ISERn` and `NVIC_ICERn`; `NVIC_ISPRn` and `NVIC_ICPRn`; `NVIC_IPRn` | `NVIC_IABRn`, ICTR, STIR, `NVIC_ITNSn` |
| SCB | ICSR, its NMI bits apart; `SHPR1` to `SHPR3` | AIRCR, VTOR, CCR, SCR, SHCSR, the fault status and address registers, and the ID registers, as registers |
| `SysTick` | `SYST_CSR`, `SYST_RVR`, and `SYST_CVR` on the processor clock | `SYST_CALIB`, the reference clock, deep sleep |
| exception model | exception numbers 16 and up; PendSV and the exception of `SysTick`; waking from `WFI` and `WFE` | priority grouping, the NMI, late arrival, SLEEPONEXIT and SEVONPEND, the Security Extension |

- **A register that doesn't exist here is a bus fault,** as at every address without a model. So is a write of an
  existing register that asks for a missing part, PENDNMISET of ICSR, and a word of the arrays of the NVIC past the
  last that holds an interrupt of the core. The chip answers a privileged access to an unimplemented register as RES0
  [DDI0553 rB.z §B8.2 p.267]; that rule comes with a block's last register.
- **State without a register keeps its reset value:** the fault enables, PRIGROUP 0, and VTOR as the core's
  configuration gives it (`CortexMConfig`).
- **No reference clock:** the CLKSOURCE bit of `SYST_CSR` reads as 1 and ignores a write [§D1.2.241 p.1855].
- **Where the manual leaves an outcome open, the board decides** ([the board's programs](board-programs.md)). A byte
  or a halfword acts on its lanes of the word, also of a word-only register. A bit that pends and the bit that clears
  it, written together, toggle the pending state. VECTPENDING names the pending and enabled exception of the highest
  priority, whatever masks it. ISRPENDING is 1 where any interrupt pends, with its enable or without. BFAR keeps the
  first fault's address while BFARVALID stays 1. A narrow store of `SYST_CVR` clears the whole count, and a narrow
  load of `SYST_CSR` clears COUNTFLAG.

### The interrupts and their counts
- **One copy, in the architecture's state.** Each interrupt's pending, enable, and active bit, its line's level, and
  its priority are one value at the state's end, for the most that the architecture allows, 496; the core's count of
  them is a field of it. The registers of the NVIC are views of it. The bits of an interrupt past the count read 0
  and ignore a write [DDI0553 rB.z §B12.2 p.294].
- **One-word tests.** The state's words `pending` and `active` keep the system exceptions' bits in their low half.
  The high half of `pending` is the count of the interrupts that are pending and enabled, and the high half of
  `active` the count of the active ones (`interrupt-counts`). So the common case of an `SVC`, the return, and the
  ask each test one word: zero means that no exception can be due, and that none is active. The count leaves out an
  interrupt that pends without its enable: it's never due [§B12.2 p.294], and firmware leaves one pending for long.
- **The choice goes by the bits that are 1** in the words of the core's count, by priority, then by number, and only
  where the count isn't 0.
- **The count is the chip's:** `CortexMChip::INTERRUPTS`, 0 by default, 480 at most, which the core model passes to
  `Armv8m::with_interrupts` (`interrupts-bound`).

### Interrupt lines
- **In the chip's state.** `Lines` is a value of the core model's in the chip's state, which `CortexMChip::LINES`
  names: an `Input<Digital>` per line, the record, and each line's next edge ahead. A chip connects a model's output
  to line `N` by the consumer `Line<N>`, and a board an external one, by the same name ([signals](signals.md#boards)).
  The consumer is the core's, which has no `ModelId`, so a change inside a run ends the run at the next instruction
  boundary ([the early end](agenda.md#the-early-end)). Each number has one connection: sources that share an interrupt
  are one output of a model.
- **The reaction notes each change in the record,** with whether the line rose
  ([signals](signals.md#the-delivery-in-waves)). An input alone keeps its last change only, and the bus keeps one bit
  for all the core's inputs, so without the record the core would miss a rise that a fall follows before the next
  run.
- **Edges ahead.** A line's signal may move by itself, with no change delivered: a pulse of a known length, a train of
  pulses, or a clock. At each change `Lines` keeps the instant of the line's next edge, and the earliest of all lines'
  bounds the run as a wake-up does. The hand-over before the next run notes the edges up to the core's now in the
  record. Two edges, a rise and a fall, note as much as any more, so the note takes no more for a line that moved often.
  The runs aren't so bounded: a core that sleeps takes one turn of the run loop per edge of a line ahead, and so does a
  core without a clock ([limits](#limits)). A change notes the edges that the signal before it had up to its instant.
- **The hand-over before a run.** `CortexM::run_until` calls `Core::hand_over` with the bus after the wake-ups of a run's
  start ([the run loop](agenda.md#the-run-loop)): each noted line goes to `Translate::input` with how it moved, and the
  record starts empty again. Where no line moved it compares one instant and tests one word; a chip without lines has
  no code there. The core walks the noted lines alone, by no scan of every line.
- **The pend rule** [DDI0553 rB.z §B12.2 p.294]
  ([exception-model.md](../hardware/cortex-m33/ref/exception-model.md#14-interrupt-lines-nvic-inputs)) applies in
  three places: at a line's change, where a rise pends the interrupt, active or not, also where the line fell again
  since; at the return, which samples the line and pends an interrupt that isn't active after it
  [PM0264 r8 §4.2.10.1 p.182]; and at a write of `NVIC_ICPRn`, which leaves pending an inactive interrupt whose line
  is high. After each, an interrupt whose line is high and that isn't active is pending. An interrupt without its
  enable still pends.
- **The architecture's copy is current in a run:** a change of a line, or an edge ahead, ends the run, so the level in
  the state is the line's at every instruction, and the return's sample calls nothing.

### The timer on the core's cycles
- **`SysTick` counts the core's cycles.** The processor clock is the core's clock, whose cycles a run counts; a core
  counts cycles and doesn't know the time. The state holds the count at one cycle of the run, and no code writes it
  per cycle or per instruction: a read takes the cycles since then off the count, by the access's `at`. While ENABLE
  is 0 the timer writes no field at all, so a chip that doesn't use it keeps its state.
- **The engine bounds each run by the wrap** ([the core's own next event](agenda.md#the-run-loop)): no instruction
  of a run starts at or after the cycle of `Translate::event` (`wrap-bounds-runs`). At a run's end the engine tells
  the architecture the run's cycles (`Translate::spent`), which brings the count to the run's end, raises COUNTFLAG,
  and pends exception 15 where TICKINT is 1; the next run's start asks and takes it. Only `spent` wraps the count.
- **A store that moves the wrap asks,** as one that makes an exception due does, and the engine bounds the rest of
  the run anew.
- **A halted core** runs no instruction, so the count stands [DDI0553 rB.z §B11.1 p.290].

### Waking
- **The rule** [DDI0553 rB.z §B2.1 p.63-64], where the engine asks: a core asleep by `WFI` runs again once a pending
  exception would preempt with PRIMASK as 0; one asleep by `WFE` once an exception is due with every mask as it
  stands. The state holds the kind of sleep; `ExecutionState::Sleeping` is one value for both. A `WFI` or `WFE` whose
  rule holds already doesn't sleep: the engine asks after its exit. `WFI` under PRIMASK wakes, and the core takes no
  exception until the unmask.
- **When.** A sleeping core's run spends its budget to the first wake-up that changes an input of the core, to the
  first edge that a line has ahead, or to the wrap, and where its clock ends first, to each wake-up
  ([a sleeping core](agenda.md#a-sleeping-core)). It wakes at the wrap's cycle, or, by a line, at the first edge of its
  clock at or after the change or the line's edge, which the hand-over before the run brings.

## Guarantees
- The core takes an exception that's pending, enabled, and of enough priority at the first instruction boundary at
  or after the instant that made it so, and the frame's return address is that boundary's PC.
- Where runs split changes no boundary at which the core takes an exception, no value that a register reads, and no
  cycle of a wrap.
- A rise of a line, delivered as a change or ahead in the line's signal, pends its interrupt, also where a fall follows
  it before the core's next run.
- An access that a target answers pays nothing for the core's own registers, and a chip without lines nothing for
  the hand-over.
- An existing register of the three blocks answers every access as the architecture says or, where the manual
  leaves it open, as the board does; a missing one is a bus fault.

## Invariants not enforced by types
- **`interrupt-counts`** (`sim-arch-armv8m` interrupts.rs, `Armv8mState::change`; translate/interrupt.rs): the high
  half of `pending` is the count of the interrupts that are pending and enabled, and the high half of `active` the
  count of the active ones. No type carries it: the generated code tests each word whole, and writes the bits and the
  counts itself at an entry and a return. In Rust one function writes a bit with its counts; in the generated code
  one module names the bits. Exit: a summary word of its own, three host instructions per `SVC`. Tests: the recount
  after each scenario (`assert_counted`, `tests/exceptions/interrupts.rs`).
- **`interrupts-bound`** (`sim-model-cortex-m` lib.rs, `CortexM::new`): the `expect` on `Armv8m::with_interrupts`
  can't fail, since a constant assertion holds the chip's `INTERRUPTS` at 480 at most, below the architecture's 496.
  No type carries it: `with_interrupts` can't be a constant function, its value owning a `Vec`. Tests: the compile
  test `a_count_of_481`.
- **`wrap-bounds-runs`** (`sim-engine` lib.rs, `Engine::settled`): no instruction of a run starts at or after the
  cycle of `Translate::event`. No type carries it: the engine bounds its spend at the run's start and wherever it
  asks, which is after every exit that can follow a store. Exit: a test of the wrap in generated code, which every
  block would pay. Tests: `a_wrap_at_every_cycle_is_taken_at_the_first_boundary_after_it`,
  `a_store_that_moves_the_wrap_moves_the_tick`,
  `a_store_of_several_that_starts_the_count_and_then_faults_is_followed_by_its_tick`.

## Performance
Host instructions, from `./x bench` at the milestone's end (`specs/planned/interrupts/README.md` at `f1260dc14`,
"Measured"): the entry and return of an `SVC` 220 to 227.6; a PendSV context switch 1 513, of which the choice of the
exception due takes about 200; a tick with `WFI` between 1 782, and one that preempts a handler 5 389; a hand-over with
no change 2, before `Lines` kept the edges ahead; a line's change to the end of its entry about 3 090. The state takes
992 bytes. Of a tick, a run's end and the next run's start take about 800 in Rust. No return of the interrupt kernels
enters a block's stepping version at its PC, and a return compiled a block at a PC inside one 3 times in 113 850, so
the indirect table names no version's boundaries (`specs/planned/interrupts/profile-report.md` at `f1260dc14`).

## Limits
- Each edge ahead of a line ends a run, also where the core sleeps, or stands without a clock, and nothing takes the
  interrupt: about 1 580 host instructions without a clock and 1 820 asleep. A line that carries a fast
  clock slows such a wait to the clock's edges.
- `Lines` takes about 100 KB, 480 inputs of 200 bytes, once per core.
- The simulator takes an exception at the first boundary; the Cortex-M33 executes one to four more instructions
  where no barrier follows the write that made it due, and none behind a DSB and an ISB
  (`specs/planned/interrupts/spikes/board-programs.md` at `f1260dc14`). The architecture fixes the boundary only behind a context
  synchronization event [DDI0553 rB.z §B8.3 p.268, §B3.32 p.145].
- An exception that becomes due during an entry gets a frame of its own after it; the simulator has no late
  arrival, which reuses the entry's frame and is IMPLEMENTATION DEFINED for an asynchronous exception
  [§B3.24 p.124].
- Every rise of a line pends; the simulator has no rule for a pulse shorter than a processor clock
  cycle, and the record holds no instants, which that rule needs. A level that its model raises and lowers within
  one operation is no change ([signals](signals.md#concepts)).
- A line that an access of an exception's frame changes reaches the core at the run's old end
  ([agenda](agenda.md#limits)).
- A core made on a bus that an earlier core ran on, or reset under a high line, misses that line until it changes.
- A change of a line by host code waits for the next run, and while the core stands halted for the first run after its
  resume. A line that a model or a master moved up to the halt's instant pends at the halt.
- Which cycle the count and COUNTFLAG fall on rests on the manual alone: no program of the board records a cycle.
- An exclusive access to one of the core's own registers behaves as any exclusive access (backlog
  `A-ppb-exclusives`).

## Decisions
The human decided each of these but the ones marked as the board's.
- The NVIC, the SCB, and `SysTick` are the real Cortex-M blocks, with only the parts that the benchmarks and the
  tests need. Not a simpler interrupt controller in their place. Why: later chips add registers to the same blocks.
- The crates follow the split of the real world: the architecture's crate holds the blocks that the architecture's
  manual defines, as one crate. Why: the instruction set, the exception model, and the three blocks share the state
  and the emitter of the entry's and the return's code; a second crate would put an interface where the manual has
  none.
- The three blocks' bits are fields of the architecture's state, and their registers views of it. Not models on a
  bus of the core's own. Why: the entry and the return write the bits in generated code, and the decisions in Rust run
  on the state alone (`FAILED_APPROACHES.md`, "Splitting the core's exception state into peripherals").
- `SysTick` lives inside the core: its count follows the core's cycles, and its wrap is the core's own next event.
  Not a model on the chip's bus and agenda, which another master could reach and each chip would list.
- Each ask decides again while no entry has begun, a raised cause stays, and the engine asks after an entry that a
  derived exception changed. Why: a run can end between a decision and its block, and an interrupt of higher
  priority that pends at that boundary is the one to take.
- The lines' changes are a record in the chip's state, which a line's reaction notes. Not a note at the bus's
  commit, which would give the framework's bus a notion of the core's inputs; not a scan of every line
  (`FAILED_APPROACHES.md`, "Polled interrupt lines read by a scan" and the entry on interest keyed on a line without
  its enable).
- Each chip gives the core's count of interrupts, `CortexMChip::INTERRUPTS`, bounded by the 480 of the Cortex-M33.
  Not a constant of the core model's crate. Why: the crate is generic over chips, and the chip fixes the count on
  real hardware.
- A chip names the lines in its state and connects each by `Line<N>`. Not two helpers that a chip calls from an input
  and a reaction of its own. Why: the number would stand twice, and a line wired without the reaction would lose its
  changes in silence.
- The range that a chip may hold no window over is the whole System Control Space. Not the three blocks' ranges
  alone. Why: the space is the processor's [DDI0553 rB.z §B8.2 p.266].
- A register that the simulator doesn't build is a bus fault, and so is a write of an existing register that asks for
  a missing part. Not a read of zero with writes ignored, which would answer as a stub; not a stop of the
  simulation, which needs a stop reason that no core has.
- The counts stand in the high halves of `pending` and `active`. Not a summary word of their own, three host
  instructions per `SVC`; not a summary behind a freshness flag (`FAILED_APPROACHES.md`, "A lazy freshness flag that
  misses paths").
- The engine bounds its own spend by the architecture's next event. Not a bound in `CortexM::run_until` with an end
  flag of the bus: a store that moves the wrap would need an answer of its own, a flag, and the fault path of every
  chip, and another caller of the engine would cross a wrap. Why: one mechanism holds the rule for every way a run
  ends.
- The cycles to the next event are a crate interface, `Translate::event`. Not a field of a run's `Progress`. Why:
  only the simulator's own code needs the value.
- A block's output reserves 256 KiB, and the largest block with its stepping version and the stubs takes at most
  three quarters of the smallest arena, 512 KiB. Not a smallest arena of 1 MiB. Why: the engine needs the three to
  fit beside a chip's routines, which they do with a quarter to spare.
- A PendSV switch takes 1 513 host instructions, 13 over the target of 1 500: the cost of the engine's bound and of
  the access's cycle.
- The board's: the core refuses a frame's store, a frame's load, and a vector's load at its own registers; and each
  outcome of [the parts built](#the-parts-built) that the manual leaves open. The simulator follows the board where
  the manual allows two ways.
