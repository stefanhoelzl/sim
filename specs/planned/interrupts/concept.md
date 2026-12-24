# Interrupts: the core's blocks, its own registers, and its lines

Status: design, not built; the concept of the [interrupts milestone](README.md), decided with the human question by
question (2026-12-23), the two mechanisms that the milestone read changed among them: the decision made again at each
ask ([Taking an asynchronous exception](#taking-an-asynchronous-exception)) and the record of the lines' changes
([Interrupt lines](#interrupt-lines)). Hardware facts:
[exception-model.md](../../hardware/cortex-m33/ref/exception-model.md) and
[system-registers.md](../../hardware/cortex-m33/ref/system-registers.md).

The NVIC, the SCB, and SysTick are blocks of the core, which the Armv8-M architecture defines with its exception
model. Their bits are the exception model's state, so they are fields of the architecture's state, and their registers
are views of it that the architecture answers itself. A peripheral's interrupt line reaches the core as one of its
inputs, and SysTick counts the core's cycles. The exception model that the exceptions milestone built takes what they
pend: it looks where the engine asks what the core does already. The blocks are tested against real hardware, by short
programs recorded on the board.

```text
 a model's line ──► the core's inputs ──► pend rule ────────┐
                    (the chip's state)    (before a run)    ▼
 firmware ──► the core's own registers ──────────► exception state ──► due? ──► exception block
              of the SCB, the NVIC, SysTick                 ▲
 the core's cycles ──► SysTick's wrap ──────────────────────┘
```

- **a model's line**: an output of type `Level` of a model of the chip, its interrupt line.
- **the core's inputs**: the inputs of the core in the chip's state, beside its clock, with a record of their changes.
- **pend rule**: the NVIC's rule for a line, which the architecture applies to the changes that `CortexM` hands it
  before a run.
- **the core's own registers**: the registers of the three blocks, which the architecture answers from its state.
- **the core's cycles**: the cycles of its clock that the core has used, which `CortexM` counts.
- **SysTick's wrap**: the cycle at which SysTick's count reaches zero, from 1, the core's own next event; it sets
  COUNTFLAG and pends exception 15 where TICKINT is set.
- **exception state**: fields of the architecture's state, `Armv8mState`: per exception its pending and active bits,
  its enable, and its priority.
- **due?**: `PendingExceptionDetails`, the exception model's check of what is pending against the execution priority.
- **exception block**: the entry that the exceptions milestone built, with its return block and its tail chain.

## Who holds what
The code is split as the real world is (the human, 2026-12-23):

| Level | In the real world | Crate | Holds |
|---|---|---|---|
| architecture | Armv8-M: one manual defines the instruction set, the exception model [DDI0553 rB.z §B3.9 p.80], the System Control Space [§B8.2 p.266], SysTick [§B11.1 p.290], and the NVIC [§B12.1 p.293] | `sim-isa-armv8m`, which feature 1 renames `sim-arch-armv8m` | the instruction set, the registers, the exception model, and the SCB, the NVIC, and SysTick, each in modules of its own |
| processor | the Cortex-M33: an implementation of it, whose options the chip fixes, 1 to 480 interrupts and 3 to 8 priority bits among them [100230 r1p0-08 §1.3 p.11] | `sim-model-cortex-m` | those options as the core's configuration, its timing, its resolutions of the UNPREDICTABLE cases, and the run loop |
| chip | the bench machine; the STM32U585 later | `sim-model-bench` | which model drives which line, and the clocks |

- **One crate per architecture, not split.** The instruction set, the exception model, and the three blocks share the
  state and the emitter of the entry's and the return's code; a second crate would put an interface where the manual
  has none.
- **The words.** "Architecture" names what the engine is generic over, `Translate`'s implementor with its value and its
  state; "ISA" names the instruction set alone. This file writes them so already, and cites the code at today's paths.

## What exists
- The exception model takes a pending exception that is due at a return and at the exit of a changed state (`CPSIE`,
  `MSR` to a mask, `WFI`, `WFE`, `SEV`), by an entry or a tail chain
  ([exceptions](../exceptions/README.md#taking-an-exception); `crates/sim-arch-armv8m/src/exceptions.rs:114`,
  `translate/emitter.rs:771`, `translate/exception.rs:396`).
- The state holds the pending and active bits of the exception numbers up to 31 and the system handlers' priorities
  (`state.rs:94-105`), so the model takes PendSV, 14, and SysTick's exception, 15, at those places once their bit is
  set; nothing sets it.
- The exception block takes what the state's word `exception` names: a cause that an instruction raised, or a decision
  already made, an entry's or a tail chain's (`state.rs:78`, `:349-350`; `translate/exception.rs:121`).
- A connection carries a `Level` or `Pulses` from a model to the core, and a change of an input of the core ends the
  run at the next instruction boundary ([signals](../../architecture/signals.md#the-delivery-in-waves),
  [the early end](../../architecture/agenda.md#the-early-end)); a model's wake-up ends a run at its instant
  ([the run loop](../../architecture/agenda.md#the-run-loop)).
- A consumer's reaction runs at each change of its input, at the change's instant, also for a consumer with no target,
  the core (`Connect::REACTION`, `crates/sim/src/memory.rs:654`; `react_wave`, `:1460`); the core's clock has none.
- A core asleep spends its budget and stays asleep (`Engine::settled`, `crates/sim-engine/src/lib.rs:915`).
- The hardware oracle records a case on an STM32U575, and the ISA tests replay it
  ([ISA vectors](../../architecture/isa-vectors.md)); a case is one instruction from a given state.

## How it works
### The exception state and its views
- **One copy, in the architecture's state.** Each interrupt's pending, enable, and active bit, its priority, and its
  line's level are fields of `Armv8mState`, beside the system exceptions' (`state.rs:94-110`); the NVIC's and the
  SCB's registers are views of these fields, their code in the architecture's crate beside the exception model's. Why:
  the entry clears the pending bit and sets the active one in generated code (`translate/exception.rs:356`), the
  return clears the active one (`:445`), and the rare decisions run on the state alone (`Translate::rare`,
  `crates/sim/src/exec/block.rs:234`); the core and its interrupt controller stay one model
  ([FAILED_APPROACHES.md](../../../FAILED_APPROACHES.md), "Splitting the core's exception state into peripherals").
- **One-word tests.** The return tests one word for "an exception pends" (`translate/exception.rs:411`), and the
  entry's common case tests the active word (`:133`). The entry's common case gains the test of the pending word, and
  the architecture's answer to the engine makes it in Rust; the test of the exit of a changed state goes with the call
  it guards (`translate/emitter.rs:779-782`; [Taking an asynchronous exception](#taking-an-asynchronous-exception)).
  With interrupts each stays one test: a word that every writer of the bits it sums keeps, as the larger stack limit
  is kept (`state.rs:155`); nothing is recomputed behind a freshness flag
  ([FAILED_APPROACHES.md](../../../FAILED_APPROACHES.md), "A lazy freshness flag that misses paths"). Feature 4's note
  says whether the pending word counts a disabled interrupt, which pends and is never due.
- **The count of interrupts** is the chip's, an item of `CortexMChip`, 1 to 480 on the M33 [100230 r1p0-08 §1.3 p.11],
  and the architecture's value takes it ([nvic.md](nvic.md#public-api)); the bits
  of an interrupt past it are RES0 [DDI0553 rB.z §B3.9 p.81].

### The core's own registers
- **What they are.** The registers of the NVIC, the SCB, and SysTick are the core's own: a load or store of the core
  at one of their addresses goes to the architecture, which answers it from its state, after the core's alignment
  (`Translate::align`). It reaches no target of the chip, and no other master reaches them: the PPB is private to the
  processor (the human, 2026-12-06, the backlog's `A-nvic-scb-systick`). The mechanism is the framework's and names no
  Arm block: an architecture says which addresses are its own, as a RISC-V one would say of its core-local interrupt
  controller.
- **No target there.** A translator of an architecture and a chip whose target lies over an address the architecture
  answers doesn't compile: the check sits where the two types meet, since a chip's description knows no architecture.
- **A write that changes what is due** leaves its block at the instruction boundary after it, by the path of the early
  end: the instruction completes in its cold copy ([the early end](../../architecture/agenda.md#the-early-end)). The
  run goes on from there while its budget holds, the engine asking `Translate::execution`; it ends only where the
  write moved SysTick's wrap, which bounds the budget. Why: a run of its own per exception costs more
  ([FAILED_APPROACHES.md](../../../FAILED_APPROACHES.md), "A separate progress call per exception sequence").
  Feature 3b's note says how the engine tells the two apart, and how a chip whose accesses end no run today
  (`Bus::ENDS_RUNS`, `crates/sim/src/memory.rs:2301`) gets that path.
- **At no cost to an access elsewhere.** Where the access path turns to the architecture is feature 3b's note's,
  measured. The candidate is the path of an address that no window holds (`Gap`,
  `crates/sim-engine/src/native.rs:845`; `refused`, `:1263`), which no access to a target takes, so that the page
  table and every leaf stay as they are ([route](../../architecture/route.md#the-helpers)); there the helper holds the
  state's address beside the bus's (`Context::state`, `native.rs:115`).
- **The privilege and the width.** An unprivileged access is a BusFault [DDI0553 rB.z §B8.2 p.267]. SHPR1 to SHPR3 and
  NVIC_IPRn take byte and halfword accesses; a narrower access to a word-only register is UNPREDICTABLE
  ([system-registers.md](../../hardware/cortex-m33/ref/system-registers.md#1-scs-overview-address-map-access-rules)),
  and a frame's access at these addresses is CONSTRAINED UNPREDICTABLE [§B8.2 p.267]: the board's cases show what the
  M33 does, and the architecture follows them.
- **A register that isn't built** answers a bus fault ([the parts built](README.md#the-parts-built)).
- **Outside a run**, host code reaches these registers through the `testing` seam of the state until the debug
  interface (backlog `A-debug-interface`); `Bus::read` and `Bus::write` don't reach them.

### Interrupt lines
- **Inputs of the core.** Each interrupt line is an input of type `Level` of the core in the chip's state, as its
  clock is (`CortexMChip::CLOCK`, `crates/sim-model-cortex-m/src/lib.rs:55`), wired by a connection with no target
  (`Connect::TO`, `crates/sim/src/memory.rs:647`). A model's wake-up changes one between runs, and a change inside a
  run ends the run at the next instruction boundary ([the agenda](../../architecture/agenda.md#decisions)).
- **A record of the changes, noted at each.** The lines are one value of the core model's in the chip's state: each
  line's input, and a record of the lines that changed since the core last took it, each with whether it rose. The
  reaction of a line's connection notes the change (`Connect::REACTION`, `crates/sim/src/memory.rs:654`). It runs at
  every change that the connection delivers, at each instant of a wake-up and in each wave (`react_wave`, `:1460`),
  so a rise stays noted where a fall follows it before the next run; an input alone keeps its last change only
  (`crates/sim/src/signal.rs:185`), and the bus keeps one bit for all the core's inputs (`commit_wave`,
  `memory.rs:1439`). The bus stays as it is.
- **Handed to the architecture before a run.** After the wake-ups at a run's start
  (`crates/sim-model-cortex-m/src/lib.rs:294`), `CortexM::run_until` takes the record and hands each noted line, with
  its level and whether it rose, to the architecture, which applies the pend rule. `Core` gains the method for it: it
  reaches the chip's state and keeps what the core translated, as `Core::wake` does
  (`crates/sim-engine/src/lib.rs:153`), and it passes a line to the architecture as it passes a resume
  (`Core::resume`, `:145`); `Translate` gains that item. Nothing else reaches the architecture's value inside a
  `Core`: its accessors are the tests' seam (`:186`, `:192`). The core walks the noted lines alone, by no scan of
  every line ([FAILED_APPROACHES.md](../../../FAILED_APPROACHES.md), "Polled interrupt lines read by a scan"), and
  where no line changed it tests one word.
- **The pend rule** is one for every line [DDI0553 rB.z §B12.2 p.294]
  ([exception-model.md](../../hardware/cortex-m33/ref/exception-model.md#14-interrupt-lines-nvic-inputs), "When a line
  pends"): a line high while its interrupt isn't active pends it; a rise while it is active pends it; the pending bit
  stays until the entry or a write of NVIC_ICPRn, and that write leaves an inactive interrupt pending whose line is
  high [PM0264 r8 §4.2.10.1 p.182]; the return samples the line again; a disabled interrupt still pends. So the rule
  applies at a line's change, at the return, and at a write of NVIC_ICPRn.
- **No rise is lost.** A line that rises and falls between two runs pends its interrupt: the record holds the rise
  ([FAILED_APPROACHES.md](../../../FAILED_APPROACHES.md), "Interest keyed on \"line disabled\" loses pulses"). A level
  set and cleared within one operation of its model is no change, as for every signal
  ([signals](../../architecture/signals.md#concepts)), and pends nothing: a model that pulses its line sets it in one
  operation and clears it in a later one. The rule for a pulse shorter than a processor clock cycle is left
  ([Deferred](README.md#deferred)): here every rise that a connection delivers pends, and the record holds no
  instants, which that rule needs.
- **The architecture's copy is current in a run.** A change of a line ends the run, so the level the architecture
  holds is the line's at every instruction of a run, and the return's sample of the line calls nothing. One access
  is apart: an access of an exception's frame has no cold copy, so a line it changes is taken at the run's old end
  ([agenda](../../architecture/agenda.md#limits)); frames go to RAM, which changes no line.
- **Their users.** In this milestone toy chips drive the lines, as they drove the agenda; the first models that drive
  one are the `dma` milestone's, whose interrupt kernels wait for these lines
  ([beside this milestone](README.md#beside-this-milestone)).

### SysTick
- **Inside the core.** SysTick's registers are among the core's own, and its state is fields of the architecture's
  state, as the NVIC's is: the architecture defines it, and the PPB keeps it private to the core.
- **It counts the core's cycles.** The processor clock is the core's clock, whose cycles a run counts; a core counts
  cycles and doesn't know the time ([exceptions](../exceptions/README.md#decisions)). The engine tells the
  architecture the cycles each run spent, so SYST_CVR and COUNTFLAG follow from the cycles the core has used: computed
  at a read from the cycle of its access in the run (`Context::end`, `crates/sim-engine/src/native.rs:123`), with no
  work per cycle. A position coarser than the access's own cycle would change with where the runs split
  ([FAILED_APPROACHES.md](../../../FAILED_APPROACHES.md), "A retired-instruction position too coarse for split runs").
- **Its wrap is the core's own next event.** The architecture names the cycles to it (`Translate::event`), and the
  engine bounds each run's spend by them, at its start and after an exit that ended or faulted (the human,
  2026-12-24; [systick.md](systick.md#decisions)); `CortexM::run_until` bounds a run by the agenda's head as before
  (`crates/sim-model-cortex-m/src/lib.rs:294`). At the boundary after the wrap, the
  architecture pends exception 15 where TICKINT is set; ICSR's PENDSTSET and PENDSTCLR pend and clear it too. A write
  of SYST_CSR, SYST_RVR, or SYST_CVR that moves the wrap asks, as any store that changes what the core takes next,
  and the engine bounds the rest of the run anew. A sleeping core's run spends its budget to the
  wrap.
- **The rules** [DDI0553 rB.z §B11.1 p.290-291]
  ([system-registers.md](../../hardware/cortex-m33/ref/system-registers.md#4-systick)): a 24-bit down-counter; at the
  count from 1 to 0 it sets COUNTFLAG [§D1.2.241 p.1855] and, where TICKINT is set, pends exception 15, and at the
  next clock it reloads SYST_RVR; a write of SYST_CVR clears it and COUNTFLAG and pends nothing; a read of SYST_CSR
  that returns COUNTFLAG set clears it; a reload value of 0 stops the counter after its next wrap; the counter stands
  still while the core is halted, as the whole chip does. No case of the board records a cycle
  ([The board's cases](#the-boards-cases)), so which cycle each falls on rests on the manual alone.
- **The reference clock** is a clock of the chip's, so a SysTick on it counts edges at instants, beside the core's
  cycles: left ([Deferred](README.md#deferred)).

### Taking an asynchronous exception
- **Where the core looks.** At the places the engine asks `Translate::execution` (`crates/sim/src/exec/block.rs:227`),
  a run's start and each exit that changed the state (`Engine::run_with` and `Engine::ended`,
  `crates/sim-engine/src/lib.rs:743`, `:885`), as the exceptions milestone planned
  ([Levels and time](../exceptions/README.md#levels-and-time)). The architecture's answer first decides what is due:
  `PendingExceptionDetails` picks it, the architecture writes it and its return address, the pc, into the state's
  word `exception`, and the run goes on at the exception block, whose key `Translate::key` answers then
  (`crates/sim-arch-armv8m/src/translate/mod.rs:889`). So `Translate::execution` may change the state, which it only
  reads today. The engine learns nothing of interrupts.
- **One place asks.** The exit of a changed state tests the pending word and calls the rare path itself today, before
  it leaves for the engine (`DUE`, `translate/emitter.rs:779-782`). Feature 3a removes both, the test with the call it
  guards: the engine asks `Translate::execution` after that exit, with the pc at the next instruction, and the answer
  tests the word.
- **A decision is made again at each ask.** A run can end between a decision and its block: after an exit of a changed
  state with the budget spent, after an access that ended the run, where the engine asks at the run's end before the
  models due then wake (`crates/sim-engine/src/lib.rs:893`), and between a return and its tail chain
  (`translate/exception.rs:428`). At that boundary a line or SysTick's wrap may pend an exception of higher priority.
  So where the word holds a decision whose entry hasn't begun, an entry's or a tail chain's, the answer decides
  again. No instruction runs between the decision and that ask, so pending bits are only added: the new decision is
  the old one or one of higher priority, and a tail chain's keeps its frame.
- **What the answer leaves alone.** A raised cause, below. A derived exception, where a fault left an entry or a
  return (`Translate::fault`, `translate/mod.rs:789`): its block goes on at the same key. The key of a return block
  in Handler mode: the return decides over what pends then (`returned`, `exceptions.rs:310`).
- **A raised cause stays.** The word can hold a cause at a run's start: an `SVC`'s or a fault's whose run ended before
  the exception block, also the fault of an access that ended the run (`crates/sim-engine/src/lib.rs:887-892`). The
  exception block pends the cause's exception and enters the one due (`take`, `exceptions.rs:81`), which may be an
  interrupt of higher priority: it is entered with the cause's return address, and the cause's exception stays
  pending. The block's common case, an `SVC` with no exception active and no mask
  (`translate/exception.rs:131-140`), enters SVCall without that decision, so it gains the test of the pending word:
  one host instruction per `SVC`, an estimate that feature 3a measures.
- **After a derived exception.** A fault of an entry's frame leaves the block, and the run may end there. The block
  then compares the derived exception with the original alone, as the architecture does (`DerivedLateArrival`,
  `exceptions.rs:254`), so an interrupt of higher priority that pended meanwhile is due after the entry. That entry
  leaves for the engine, which asks before the handler's first instruction; feature 3a's note names its exit, since
  the exit of a changed state takes a fixed pc today (`Raise::State`, `crates/sim/src/exec/block.rs:380`). Every
  other entry and every return leaves without an ask: what they leave pending is of no higher priority than what they
  entered or returned to.
- **Every change is seen.** A line changes between runs or ends the run, SysTick's wrap ends a run, and a write of one
  of the core's own registers that changes what is due leaves at the next boundary: each reaches an ask. A mask's
  change reaches the ask after its exit, and a return decides in the return block (`translate/exception.rs:411`).
- **PendSV and SysTick's exception** need no new number in the exception model: their bits and their priorities exist.
- **Exception numbers 16 and up.** The state's `active` and `pending` hold the numbers up to 31 (`state.rs:94-96`),
  the entry and the return handle them up to 31 (`translate/exception.rs:356`, `:405`, `:449`), the word `exception`
  holds 8 bits of a number (`state.rs:349`), and `ExceptionPriority` reads the SHPRs alone (`exceptions.rs:188`).
  Feature 4 gives each the interrupts, numbers up to 511 [DDI0553 rB.z §B3.9 p.81], and `ExceptionEnabled` the NVIC's
  enable [§E2.1.118 p.1970].
- **During an entry.** The entry and the return have one boundary, at their block's start (`translate/mod.rs:687`);
  only a fault of the frame or the vector leaves one inside. A line's change or SysTick's wrap during one ends the run
  at the boundary after it, and the next run's start asks: an exception that became due is taken there, before the
  handler's first instruction, with a frame of its own. Late arrival, which reuses the entry's frame, is
  IMPLEMENTATION DEFINED for an asynchronous exception [DDI0553 rB.z §B3.24 p.124] and stays out
  ([Deferred](README.md#deferred)).
- **The tail chain** between asynchronous exceptions is the return block's, built; the M33 supports it
  [100230 r1p0-08 §1.4.4 p.14].

### Waking
- **The rule** [DDI0553 rB.z §B2.1 p.63-64], in exception-model.md
  ([section 12](../../hardware/cortex-m33/ref/exception-model.md#12-sleep-and-events-wfi--wfe--sev--sleeponexit)):
  `WFI` sleeps until an asynchronous exception that would preempt with PRIMASK treated as 0; `WFE` until an exception
  that would preempt, masks included, since SEVONPEND and the event input aren't built. The state gains a word for
  the kind of sleep; `ExecutionState::Sleeping` stays one value for both (`state.rs:259`), which the tests of the two
  instructions compare (`crates/sim-arch-armv8m/tests/unit/power.rs:19-40`).
- **Where.** A sleeping core asks at a run's start, as a running one does: the architecture's answer is `Running` once
  the rule holds, and the exception is taken there where it is due. A `WFI` or `WFE` whose rule holds already doesn't
  sleep: the engine asks after its exit of a changed state.
- **When.** A sleeping core's run spends its budget to the agenda's head or to SysTick's wrap; a wake-up at the head
  changes a line, and the next run starts with the core awake at that edge of its clock
  ([the run loop](../../architecture/agenda.md#the-run-loop)).

## The board's cases
- **Against real hardware, as the instruction set is.** The cases are recorded on the STM32U575 with the hardware
  oracle's probe, host tool, windows, and fences, in its three steps, `inputs`, `record`, and `expect`: the board's
  outcome is the expected outcome, and the architecture's tests replay each case in the gate
  ([ISA vectors](../../architecture/isa-vectors.md)). The board is needed to record alone. Feature 2's note has the
  format, the plan, and the mode ([board-cases.md](board-cases.md)).
- **A case is a short program**, not one instruction: an assembly file with its instructions and its handlers, and
  with the vector table that the cases share, in the code window. Every case starts from one state. The program sets
  registers, lets exceptions happen, and writes what it reads into the data window; each handler adds its mark, so
  the window holds the order of the events. It ends at a BKPT, where the core halts. A single access of a register is
  a program of one access.
- **The debugger alone runs a case** (the human, 2026-12-23): it loads the program, sets the start state, starts the
  core with halting debug, and reads the outcome at the BKPT. No code of the runner takes part, and there is no
  protocol: the runner's collect pends an NMI through ICSR, and its vector table is its own, both of which a case
  needs for itself ([the spike](spikes/board-programs.md#a-program-under-the-runner)).
- **The outcome** is the registers, the system registers, and the bytes written to the data window, as an ISA
  vector's outcome holds its changed bytes ([the vector files](../../../tests/vectors/README.md#an-outcome)). The
  stack window is left out: an asynchronous entry's frame holds a return address that the M33 and sim stack
  differently ([Deferred](README.md#deferred)).
- **What the cases cover** (the human, 2026-12-23; [Oracle tests](README.md#oracle-tests)): every field of each built
  register at each width, lane, and privilege, by a generated sweep, which shows the bits that exist and what the M33
  does where the manual says UNPREDICTABLE; every numbered rule of the manual's sections that the milestone builds, by
  a table that names each rule's case; and the due decision under the masks and the priorities, by a generated
  family. The designed programs show which handler is entered first, preemption, the tail chain, the `EXC_RETURN`
  values, ICSR's fields read in a handler, the line's rule, waking, and SysTick where a count of wraps decides.
- **A program waits for what it caused:** a DSB and an ISB follow each write that can make an exception due, and an
  ISB each `CPSIE` and each `MSR` to a mask. Without them the M33 executes one to four more instructions before the
  entry ([the spike](spikes/board-programs.md#what-a-program-must-wait-for)), where sim takes the exception at the
  first boundary.
- **No observation depends on cycle timing.** The board's cycles aren't the time model's
  ([capture queue](../../hardware/capture-queue.md), item 2), so a program records no value that they decide, as a
  kernel of `sigbench` prints none ([sigbench](../../architecture/sigbench.md#what-a-kernel-prints)). The value of
  SYST_CVR at a read and an interrupt that arrives during an entry are no cases.
- **The core of the replay** has the options of the board's M33: 4 priority bits, 126 interrupts
  ([the spike](spikes/board-programs.md#the-options-and-the-accesses)), and no Security Extension, since the oracle
  refuses a board with TZEN 1. Its vector table is the case's: the oracle writes VTOR on the board, and the replay's
  core takes it by its configuration. No case uses the FPU, so every frame is a basic one. SYST_CSR.CLKSOURCE stays 1
  in every case: the board has the reference clock that this milestone leaves out.
- **A line that a program raises and lowers** is TIM6's: with its update flag set once by the host, `DIER.UIE` is
  the line of interrupt 49, and every clause of the pend rule shows on it
  ([the spike](spikes/board-programs.md#a-line-that-a-program-can-raise-and-lower)). The replay's test chip has a
  stand-in for it, one register whose bit 0 is that line. Not the EXTI's software trigger, whose interrupt comes one
  instruction late behind the barriers. A line that rises while the core sleeps is no case: the core asleep can't
  write the register, so the author's tests take it.
- **SysTick under the debugger** stands still while the core is halted, and a program that counts wraps gives one
  outcome in every run ([the spike](spikes/board-programs.md#systick-under-the-debugger)).
- **Protected paths:** the cases' inputs and expected outcomes change only by the human's decision on each change, as
  the ISA vectors' do.

## Decisions
The human's, 2026-12-23:
- The code is split as the real world is: the architecture's crate holds what the architecture's manual defines, the
  SCB, the NVIC, and SysTick with the exception model; the processor's options and the chip's wiring stay with the
  processor and the chip.
- `sim-isa-armv8m` is renamed `sim-arch-armv8m`, and isn't split; "architecture" names what the engine is generic
  over, and "ISA" the instruction set alone. Why: the crate holds the architecture, more than its instruction set.
- The NVIC's and the SCB's bits are fields of the architecture's state, and their registers are views of it, with their
  code in the architecture's crate. Not models on a bus of the core's own, which the exception model, given the state
  alone, can't reach.
- SysTick lives inside the core: its registers are among the core's own, its count follows the core's cycles, and its
  wrap is the core's own next event. Not a model on the chip's bus and agenda, which another master of the chip could
  reach and each chip would list. Why: the real world's place; the core, its NVIC, its SCB, and SysTick are one model.
- The three blocks are tested against real hardware, as the instruction set is: cases recorded on the STM32U575, the
  board's outcome the expected one. A case is a short program, not one instruction. No requirement spec of the
  extractors and the reconciler; what no case records takes the author's tests from the reference notes.
- What is due is decided again at each ask of the engine while no entry has begun. A raised cause stays, and its
  block decides, the `SVC`'s common case after a test of the pending word; the engine asks after an entry that a
  derived exception changed. Why: a run can end between a decision and its block, and an interrupt of higher priority
  that pends at that boundary is the one to take (the milestone read).
- The lines' changes are a record in the chip's state, which the reaction of a line's connection notes, each with
  whether the line rose; the core takes it before a run. Not a note at the bus's commit, which would give the
  framework's bus a notion of the core's inputs. Why: an input keeps its last change alone, so the hand-over would be
  a scan and would lose a rise that a fall follows before the next run (the milestone read).

It rests on earlier ones:
- The core and its interrupt controller stay one model, and interrupt lines are inputs of the core (R38 Q5,
  `specs/decisions.md` at `e827e9bc2`).
- The exception state is fields of the architecture's state, of which the SCB is the register view (2026-12-08,
  [exceptions](../exceptions/README.md#taking-an-exception), "The exception state is the ISA's state").
- The interrupt controller's question, whether an interrupt is due, is asked where the engine asks
  `Translate::execution` (2026-12-08, [exceptions](../exceptions/README.md#levels-and-time)).
