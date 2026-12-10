# Milestone: exceptions

Status: done, its six features landed and `./x gate` passing on the tip (2026-12-10); the merge into `main` goes with
memory-access's next merge, which takes these commits in (the human, 2026-12-10). Builds on main after memory-access's
merge (087124688).

## Goal
The framework supports core exceptions for any architecture: a core takes an exception, runs its handler, and returns,
each at the exact instruction boundary. No part of the framework is tied to an architecture. The framework's part is the
mechanism, with the Armv8-M rules of synchronous exceptions on it; the interrupt controller, the core's timer, and the
connections between models are models on the framework's APIs, built later (the human, 2026-12-08,
[Later](#later-nvic-systick-and-interrupt-lines)).

Done when:
- a synchronous exception of Armv8-M (SVC, UNDEFINED, an access fault) is taken, escalated, or locks the core up as the
  architecture says, and a return through EXC_RETURN goes back, each at the exact instruction boundary, by the ISA's
  exception and return blocks in generated code;
- a stop inside a block writes no code once its stepping version exists;
- the run takes its budget and reports `Progress`; `Core` holds no clock and no budget;
- the ISA vectors' exception outcomes, the benchmarks' self-checks, and slicing pass; `irqbench`'s SVC kernels run in
  `./x bench` and on QEMU and Renode with the same checksum, faster in wall time than each competitor, and a profiling
  run's report on them is with the human;
- the 55 benchmarks' windows stay within 2 %;
- `./x gate` passes on the tip.

## Features
Proposed, but feature 0 (the human, 2026-12-06); each design note may split or merge them. The exception blocks' mechanism and
Armv8-M's rules are one feature, 3, tested through Armv8-M and its oracles, with no toy ISA (the human, 2026-12-09): the
mechanism has nothing to route to without the rules, and a second `Translate` only for tests has no product user. Feature 1 comes before
feature 2, which builds on its run and the ISA's state (the human, 2026-12-08).

| # | Feature | Builds on | Status |
|---|---|---|---|
| 0 | [`irqbench`](irqbench.md): the SVC kernels and their mix as firmware, checked on QEMU and Renode with their checksums; nothing of sim, so in parallel with 1 to 3 ([Benchmarks](#benchmarks)) | | done ([report](irqbench-report.md)) |
| 1 | [The run's interface](run-interface.md): the core's clock and budget out of `Core`, and its state into the ISA value: `run(core, Budget) -> Progress`, `CoreState`; an exception, a fault, and a breakpoint stop the core as today, as `CoreState::Stopped`, until feature 3; the exit for a changed state and `Translate::execution` | memory-access | done |
| 2 | [Stops without patching](stepping-version.md): the stepping version of a block, ported to memory-access's engine | 1 | done |
| 3 | [Synchronous exceptions](synchronous-exceptions.md): the ISA's exception and return blocks, which the engine compiles as blocks at their first use after a flush and routes a raise, an access fault, and a fetch fault to through feature 1's `fault`; with Armv8-M's: SVC and faults, entry, return, escalation, lockup, BKPT's halt or DEBUGEVT, with the architecture's reset values of the priorities and the vector table; the backlog's `A-exc-return` and `A-vector-table-data-read`; `irqbench`'s SVC kernel in `./x bench`; its profiling run on `irqbench` looks for runs that enter a stepping version at a return's pc in place of a block (feature 2's diff read) | 2 | done ([report](synchronous-exceptions-report.md)) |
| 4 | [Stack-limit vectors on the board](stack-limit-vectors.md): an input line as `key=value` against a default state (the human, 2026-12-09); the SP-writing encodings planned with MSPLIM and PSPLIM levels, the limits in the vectors' format, the protocol, and the board runner, `inputs`, `record`, and `expect`, the backlog's `A-stack-limit-check` (its oracle half) and `A-vectors-stack-limits`; answers capture-queue item 23; `thumb/stkof.json` goes (the human, 2026-12-09) | 3 | done ([report](stack-limit-vectors-report.md)) |
| 5 | [Derived exceptions and the stack limits](derived-exceptions.md): a fault while stacking, unstacking, or reading the vector, its syndromes (STKERR, UNSTKERR, VECTTBL) and `DerivedLateArrival`, in place of feature 3's `Stop::Derived`; a pending exception taken when it becomes due, at a return and at a change of a mask; the MSPLIM and PSPLIM check of every instruction that writes SP and of the entry's stacking (STKOF), checked against feature 4's board vectors | 4 | done ([report](derived-exceptions-report.md)) |

## Measured
Feature 0 (a6e6e93e8): `irqbench`'s three SVC kernels and their mix agree on QEMU, QEMU `-icount`, and Renode; 309
existing ELFs keep their bytes ([report](irqbench-report.md)). Design read eleven findings; diff read seven, fixed. The
gate failed only in coverage, one `sim-engine` test stopped by the CPU watchdog at a load of 44 to 46, which passed
alone; the human chose to go on (2026-12-08). `./x test-tools tools/bench` failed once in five runs at a load of about
55, its failing test not recorded. Agents' time from 2026-12-08 12:20 UTC (tools/session-timing.py): the author 1.0 h,
the diff read 0.1 h, the lead 1.1 h.

Feature 1 (the run's interface and the ISA's state): `./x gate` passes on the finished tree (145 s); the engine's tests
under valgrind memcheck, run by hand, 0 errors; no window of `./x bench` rises over 0.25 % (coremark +0.21 %). Design
read thirteen findings, four with the human's answers; the author's question on reaching the ISA value answered by the
human (`Core::resume`, the stopped pc); diff read four findings and two questions, fixed. The other authors' tests are
drafts the human agreed. Agents' time from 2026-12-09 09:00 UTC (tools/session-timing.py): the author 3.6 h, the reads
0.2 h, the lead 2.8 h.

Feature 2 (stops without patching): a stop costs 405 / 350 / 349 / 408 host instructions on coremark, aha-mont64,
statemate, and wikisort, against 2 331 / 2 464 / 2 668 / 2 561, under the 600 target; `./x gate` passes (431 s), no window
of `./x bench` rising over 0.01 %; memcheck by hand partial (40 of the lib's tests and 218 of the unit binary's clean, the
rest stopped by the watchdog under valgrind), which the human accepts until `x memcheck` lands. Design read twelve findings
with the human's answers (512 KiB, the tests as drafts); the author blocked once on the ISA vector harness's arena, which
the human agreed to 512 KiB; diff read ten findings, fixed. The other authors' tests are drafts the human agreed.
Agents' time from 2026-12-09 13:00 UTC (tools/session-timing.py): the author 2.2 h, the reads 0.2 h, the lead 2.5 h.

Feature 3 (synchronous exceptions): an SVC's entry and return cost 212 to 220 host instructions against the moving
estimate of 225; `irqbench` runs 138 to 719 times faster than the competitors, at a load of 30 to 55 (a quiet run is
deferred to before the merge); no run enters a stepping version at a return's pc; `./x gate` passes (237 s), the 55
windows within 2 % (+0.44 % at most); memcheck by hand partial. Design read sixteen findings with the human's three
answers (two cost classes, feature 4 split off, the kinds crate-private); the author's questions answered (the cuts'
`bkpt_t1`, opt-level 1 for `sim` and `dynasmrt` in test builds, `ExecutionState::Derived`); a gate counted as passed
with `strd_immediate`'s timeout under coverage recorded; diff read eleven findings and two questions, fixed. The other
authors' tests are drafts the human agreed.

Feature 4 (the stack-limit vectors on the board): input lines as `key=value` against a default state, R13 derived;
MSPLIM and PSPLIM in the inputs and outcomes; 366 limit rows of 32 encodings in 22 classes, 18 levels named `never`;
the board recorded all 68 777 inputs (about 45 minutes with `--verify`, one probe error resumed), then 2 446, 2, and 4
changed ones, `expect` 68 517 cases; the board's answers in registers-and-modes.md section 7 (item 23: the final
value is checked; LDM and POP on SP check the old SP; LDR into SP and MSR don't check). Grown by the human's decisions:
a SEE exclusion in the decode tables (LDRT and its siblings, the register loads, PLD, PLDW, PLI at Rn = 15), a PLD
(register) model fix from the board's rows (PLD with Rm 13 or 15 UNDEFINED, PLDW executes), and the PLDW rows that show
it. Design read eleven findings and the human's format answer; diff reads seven and eight findings, fixed; `./x gate`
passes (140 s, coverage 100 %, bench +0.00 %). The other authors' tests and the protected vector files are changes the
human agreed.

Feature 5 (derived exceptions and the stack limits): a fault of a frame's store, the vector's load, or a frame's load is
taken as DerivedLateArrival and HandleExceptionTransitions say (STKERR, VECTTBL, UNSTKERR, FORCED, lockups), the
entry's target explicit; a pending exception is taken when it becomes due, at a return and at every State exit; the
stack limit checked before any access, per form as the board answered, and at the entry; `Stop::Derived` gone. The
limit check's cost, by the human's choice: one word holding the larger limit, compared first (2 host instructions),
its writers structural (`limit-larger`); 2 of the 55 windows stay above 2 %, accepted (membench-system-calls +2.64 %,
embench-wikisort +2.15 %); irqbench 219 to 226.6 host instructions per SVC, the moving estimate moved to 227. All 1 036
ISA vector tests pass, the board's 174 STKOF rows among them. Design read ten findings and two answers, the board's
answers added; diff read eight findings, fixed; `./x gate` passes (337 s, coverage 100 %); memcheck by hand on the
author's 23 tests clean. The other authors' tests are drafts the human agreed.

Features 4 and 5, session timing since 2026-12-09 19:04 UTC (tools/session-timing.py): the lead 15.7 h of wall clock,
0.3 h of it the model; two authors, 1.6 h in tools and 0.8 h of the model; five reviews, 0.6 h of wall clock, 0.4 h
of the model; most of the wall clock waits on the human and the board.

## Benchmarks
- The 55 benchmarks of `bench/numbers.toml` have no exception, so they are the oracle of "costs nothing when unused":
  the gate's speed check reports a rise over 2 %, and the lead checks that line at each feature.
- `irqbench` (the human, 2026-12-06): this milestone's own benchmarks, as memory-access's `membench-*` are: kernels of
  the patterns of open firmware, each a benchmark of its own, and their mix. SVC calls; a PendSV context switch between
  two threads; SysTick at 1 kHz with a `HAL_Delay` poll of a RAM tick (memory-access's backlog `A-membench-ram-flag-poll`);
  SysTick at 100 kHz with WFI between; SysTick preempting a lower-priority PendSV. Each joins `./x bench` with the
  feature that makes sim run it: the SVC kernels with feature 3 of this milestone, the others with the NVIC, the SCB, and
  SysTick ([Later](#later-nvic-systick-and-interrupt-lines)).
- The competitors: QEMU, QEMU with `-icount`, and Renode, by a self-check (handler counts, a checksum), not guest cycles:
  the M33's entry timing isn't published. Unicorn has no exception model and is left out.
- Measured: host instructions per exception, entry and return, per kernel, and the windows. [targets.md](../targets.md)
  gives for a whole timer interrupt, its MMIO included, at most 7 k with the exception in Rust and 5 k with in-run stops;
  both are guesses from the legacy framework, and neither is the SVC kernels' quantity. The target on `irqbench` has no
  number in advance (the human, 2026-12-08): sim faster than each competitor, then a profiling run for more speed
  ([irqbench.md](irqbench.md#the-target)).
- The interrupts of bench peripherals ([benchmarks](../benchmarks.md) T, C, T3, G, J) wait for a peripheral that makes
  something due ([Deferred](#deferred)) (the human, 2026-12-06).

## Levels and time
Memory-access's shape (features 10, 12, and 14, [bus.md](../memory-access/bus.md)), which the human took for this
milestone (2026-12-06), with one change: the core's clock and budget leave `Core`.
```text
 machine ──► CortexM ──► engine.run(&mut core, run)
   now       Core: ISA value, state, code tracking, bus ──► Bus<C>: the chip's targets
```
- **The machine** holds now, the world time. **`CortexM`** holds the `Core` and the engine, and does a chip's work until
  peripherals have events of their own: it divides its time at the events it knows. **The engine** runs the core: it
  owns neither the core nor the ISA value, and holds only compiled code.
- **`Core`** (sim-engine) holds the ISA value, configured with the core's options, costs, and choices; the state; the
  code tracking; and the bus. The core owns the bus because it is the only
  master and every write passes its code tracking. A second master (DMA, a debug port) reopens this.
- **`Chip`** is the chip as a type and **`Bus<C>`** leads each transfer to a target of it. The core reaches memory only
  through memory-access's path; exception stacking is stores of generated code
  ([Taking an exception](#taking-an-exception)).
- **World time** is the one source of time, as in the [memory-access concept](../memory-access/concept.md#time). Instants
  above the core, cycles below.
- **A clock** is the length of a cycle, constant within a run: an access that changes it ends the run at the next
  instruction boundary. The core's clock is one constant until a clock tree derives it from a root clock.
- **A run of the core** takes its start instant, the clock, and a budget in cycles, until the next external event or the
  outer limit, in place of `Core`'s fields `clock` and `budget`. It reports the cycles used, which exceed the budget by
  the rest of the last instruction. The start and the clock serve only the instants of its accesses.
- **The run's interface** (the human, 2026-12-06):

  ```rust
  fn run(&mut self, core: &mut Core<I, B>, budget: Budget) -> Progress;
  struct Budget { start: Instant, clock: Clock, cycles: CycleCount }
  struct Progress<S> { cycles: CycleCount, core: CoreState<S> }   // cycles used, and the core's state after the run
  enum CoreState<S> { Running, Stopped { stop: S, pc: u32 } }   // S: the ISA's `Translate::Stop`
  ```
  A run ends with the core `Running`, its budget spent, or `Stopped` (halted, locked up). A sleeping core uses its budget
  up: the run returns as when the budget is spent, and the caller delivers its events and runs the core again, which a
  due exception wakes later (the human, 2026-12-08, from the milestone read: no `Sleeping` in `Progress`, since the
  caller needs it for nothing). An exception and a fault go to the ISA's exception block inside the run and never reach
  the caller: today's `RunEnd::Sync` and `Fault` and `CortexM`'s `StopReason::Exception` and `Sleeping` go
  ([Taking an exception](#taking-an-exception)).
- **Two exits for two meanings** (the human, 2026-12-08, from the milestone read): an instruction that raises an
  exception (SVC, UDF, INVSTATE, NOCP) leaves to the exception block; one that changes the core's state without one
  (`MSR` of PRIMASK, BASEPRI, or FAULTMASK, `CPS`, `SEV`, `WFE`, `WFI`) leaves to the engine, which asks the ISA:

  ```rust
  type Stop;                                           // Translate's: the ISA's stop reasons
  fn execution(state: &Self::State) -> Execution<Self::Stop>;
  enum Execution<S> { Running, Sleeping, Stopped(S) }
  ```
  `Running`: the run goes on; `Sleeping`: the engine moves to the budget's end; `Stopped`: the run ends. Later the
  interrupt controller's question, whether an interrupt is due, is asked at the same place.
- The engine is generic, not `dyn`. A trait `Engine`, with today's `Translator` as `JitEngine`, waits for a second
  engine; the names are agreed with memory-access.

## Taking an exception
The human's (2026-12-08), in place of the discussion's earlier event helper, exception model, and Rust exception:
```text
 SVC, UDF, an access fault ──► exception block (emitted by the ISA, compiled once)
                                 cause from the state; escalation or lockup on a rare path (a Rust helper)
                                 the frame pushed by stores, the vector loaded, LR, IPSR, the mode set
                                 ──► the handler, through the indirect table
 a branch to EXC_RETURN ──────► return block: the frame popped, the mode restored ──► back, through the table
```
- **Two blocks the ISA emits**, an exception block and a return block, as it emits any block: the engine compiles each
  like any block, at its first use after a flush, and discards them with the others at a flush, and routes a raise and
  an access fault to the exception block in place of the exit stub. Taking and returning run as generated code, with no
  call into Rust on the common path. Why not kept across a flush (the human, 2026-12-08, from the milestone read): their
  stores carry memory-access's write limits, which a flush renews (`write-below-code`,
  [site-layout.md](../memory-access/site-layout.md)), and a patched exit in them relies on the flush to go.
- **How a branch reaches the return block** (the human, 2026-12-08, from the milestone read): the return block is the
  ISA's translation of an EXC_RETURN address. A branch to one (`BX LR`, `POP` or `LDM` or `LDR` into the pc) misses the
  indirect table once, the engine compiles the block at that pc as always, and the ISA's `translate` emits the return
  block where the address is an EXC_RETURN value, in place of a fetch; later branches hit the table. The block checks the
  mode first, since the key holds only the pc: in Thread mode the value is an address, and the block takes the fault of a
  fetch from it into the exception block (`FAILED_APPROACHES.md`, "An exit kind is not an architectural fact"). The
  exception block has a key the ISA reserves the same way, so the engine names neither.
- **Faults that arise in Rust** (the human, 2026-12-08, from the milestone read): a fetch fault while translating
  (`block`, `chain`, `fill` return `RunEnd::Fault` today) goes to `Translate::fault`, feature 1's item for an access's
  fault and a fetch's alike, which writes the cause (IBUSERR, IACCVIOL) into the state, and the engine goes on at the exception block's key, as a raise does. A
  breakpoint becomes the ISA's (feature 3): its code tests `halting_debug` and halts the core through the exit for a
  changed state, or raises DEBUGEVT [DDI0553 rB.z §B13.4.1 p.322] through the exception exit; `RunEnd::Breakpoint`,
  `Raise::Breakpoint`, and `CortexM`'s handling of it go.
- **What the blocks do is the ISA's:** for a synchronous exception the instruction gives the cause, and whether it may
  be taken or escalates is an architectural rule (masks, the current priority, escalation to HardFault, lockup).
  Which interrupt is due is the interrupt controller's, later ([Later](#later-nvic-systick-and-interrupt-lines)); the
  ISA's rule then decides whether it preempts.
- **The frame's stores and the vector's load** are ordinary accesses of generated code: code tracking, memory-access's
  fast path, and an access's instant hold for them as for an instruction's. A store that faults while stacking takes the
  normal fault path into the exception block with its new cause, where the ISA applies the rule of a derived exception:
  one mechanism, not a compiled no-fault path beside a Rust one (`FAILED_APPROACHES.md`, "In-run exception stops").
- **The exception state is the ISA's state** (the human, 2026-12-08, from the milestone read): the active and pending
  bits of the system exceptions, CFSR, HFSR, the priorities and fault enables with their reset values, and VTOR are
  fields of `Armv8mState`, which generated code doesn't read. The SCB later is the register view of these fields, not a
  second copy ([Later](#later-nvic-systick-and-interrupt-lines)).
- **The rare decisions** (escalation, lockup) may call a Rust helper, as the access helper serves the slow path. Lockup
  and a halt end the run with the core `Stopped`.
- **A return into the middle of a block** compiles a block from that pc on its first miss of the indirect table, as any
  branch's target does today. An entry per boundary of the stepping version, which charges the rest of the block, is a
  candidate for interrupts, which return to many such pcs, measured then against a block per pc (the human, 2026-12-08,
  from the milestone read: it has no user in this milestone, and it would give one pc two codes).
- **A real exit** stays for a block to compile, a target the table doesn't name (a return into an IT block), a change of
  translated code, a stop, and the end of a run.
- **The ISA holds its state** (the human, 2026-12-08; feature 1): the ISA value holds the registers beside its options and costs; generated code
  reads and writes them in place through the pointer `Translate` gives the engine, and `Core` holds the ISA value, the
  code tracking, and the bus. Translating happens only while no generated code runs, an invariant of `native.rs`.

## Oracle tests
The author drafts each change of another author's test uncommitted; the lead takes it over and the human agrees it
([process](../../process/README.md#a-feature)). Two changes are planned (the human, 2026-12-08, from the milestone
read):
- **Feature 1:** the lines that name `CycleBudget` and `RunEnd` in `crates/sim-engine/tests/cuts/`, the benchmark tests,
  and `crates/sim-isa-armv8m/tests/isa/main.rs` name `Budget` and `Progress`; no value or assertion changes.
- **Feature 3:** the ISA vectors' harness installs a vector table whose handlers are each a `BKPT`, with halting debug
  on, so that a vector that raises stops in its handler. It compares what the architecture leaves: IPSR, CFSR, HFSR, and
  the frame on the stack with its stacked pc. The expected cause stays the vector's own (UNDEFINSTR, NOCP, UNALIGNED, and
  the others), read from CFSR in place of the state's `exception` field; with every fault enable 0 at reset, a fault
  escalates to HardFault with HFSR.FORCED, by the architecture's rule.

## Public API
What users of the framework use changes, each item agreed word for word in its feature's note
([process](../../process/README.md#public-api)):
- `Translator::run` and `RunEnd`: `run(core, Budget) -> Progress`, `Budget`, `Progress`, `CoreState` (feature 1).
- `sim::CycleBudget`, which holds now and the deadline, goes: `Budget` takes its place, and `Progress` gives the cycles
  used (feature 1).
- `sim::time::Clock`: its edge of an absolute cycle, "cycle 0 at the machine's start", becomes the instant a number of
  cycles after a given instant, since a run counts its cycles from its `Budget.start` (feature 1).
- `Core`'s fields and `Core::new`: no clock and no budget, the state held by the ISA value, and no state public
  (feature 1, [run-interface.md](run-interface.md#public-api)): registers are reached by the debug interface later
  (the backlog's `A-debug-interface`), a seam behind `testing` until then.
- `CortexM`: `cycles` (feature 1); `state` goes, `Stop` gains the halted `pc`, and `StopReason` goes for the ISA's
  stop type (feature 1), whose interim `Exception` goes in feature 3.
- One stop type: `CoreState::Stopped` names the ISA's `Translate::Stop`, so that `sim` names no Arm type; `Armv8m`'s
  is `Stop { Halted, Lockup }`, and `CortexM` uses it, with no enum of its own (the human, 2026-12-08, from the milestone
  read).

Crate interfaces: `Translate` gains `Stop`, `state_mut`, `execution`, `fault`, `breakpoint`, and `resume` (feature 1,
[run-interface.md](run-interface.md#public-api)), the stepping translation (feature 2), and the exception and return
blocks (feature 3), which take feature 1's `fault`; it loses `earlier_keys`, `resumed`, and `translate_first`
(feature 2) and `breakpoint` (feature 3). `BlockOut` gains the stepping check; `RunEnd::Breakpoint` and `Raise::Breakpoint` go (feature 3).

## Later: NVIC, SysTick, and interrupt lines
The shared understanding of the human and the lead (2026-12-08): a peripheral that makes an interrupt due raises a line,
a connection between models carries it, the interrupt controller latches it as pending, and the core's exception model
asks only its controller what is due.
```text
 peripheral ──line──► interrupt controller (NVIC) ──"due"──► exception model
 sets a flag  a connection  pending, enabled, priority     asks at a boundary
```
- The core looks only where something may have changed: at an instant a run stops at (a timer's wrap is a deadline),
  after a write that reports a change (firmware writes `ISPR`, or starts a peripheral), and after an instruction that
  raises an event (`CPSIE`, a return).
- Connections between models and an access that reports a change are generic mechanisms of their own; the NVIC, SysTick,
  and the SCB are Cortex-M models on them, with the `soc-boot` milestone's NVIC and SysTick. The PPB is private to the
  processor, so the core owns those models; the exception model reaches its controller synchronously, typed, not by
  address (`FAILED_APPROACHES.md`, "Splitting the core's exception state into peripherals").
- The discussion's decision of 2026-12-06 on the PPB bus and its write rule moves there with them.

## The milestone read
The first (2026-12-06) read a design the human has since changed (2026-12-08); its findings were folded in
or went with what they named. The second (2026-12-08) had thirteen findings, each folded in with the
human's answers. Both are in git history, under the commits named here before this branch's rebases.

## Deferred
- The comparison with QEMU, QEMU `-icount`, and Renode on a quiet machine (the human, 2026-12-09): run on 2026-12-10
  from a quiet start, the load rising to 14 during it; 51 of the 59 benchmarks within the tool's precision, the 8 it
  marks (irqbench's four, membench-arrays-strided, membench-registers-items, -config, and membench-registers) run
  again in memory-access's quiet run, which takes this milestone in, so the numbers are taken once (the human,
  2026-12-10).
- How changed code is reported and what it invalidates (the human, 2026-12-03): settled by memory-access's feature 14
  ([code-tracking.md](../memory-access/code-tracking.md)).
- How a peripheral sets an earlier deadline from an access (the human, 2026-12-03). Until then a load or store answers as
  memory-access builds it.
- How host input reaches a core, with it (the human, 2026-12-06): the proposal is a queue that the machine takes when a
  run returns. Until then tests change a line between two runs.
- Several cores of one chip, until a chip has them (the human, 2026-12-06).
- Connections between models, interrupt lines among them, and the NVIC, SysTick, and SCB on them (the human,
  2026-12-08): [Later](#later-nvic-systick-and-interrupt-lines).

## Decisions
The human's, 2026-12-03:
- The engine stops only for the budget or for something the guest did; an event from outside becomes an instant before a
  run starts. Why: a stop at a host-dependent place makes runs nondeterministic.
- A load or store returns its result to the framework, which derives from it whether the run goes on.
- Memory may be spent for speed, without an allocation in the hot path.
- Exception entry and return use plain reads and writes, with no burst access. Since 2026-12-08 they are stores and loads
  of the ISA's exception and return blocks, on the access path of generated code.
- A block's stepping version is compiled at its first stop, and its check's jump then leads there (variant B). Why: a
  block that no deadline falls into pays nothing.
- The engine is a generic parameter, not `dyn`.
- 2026-12-08: the ISA emits one exception block and one return block, which the engine jumps to; their rare decisions
  call a Rust helper; the interrupt controller later answers which interrupt is due. It replaces the discussion's Rust
  exception of 2026-12-03 and the exception model of 2026-12-06. Why: taking an exception is the ISA's code like any
  instruction, its accesses take the fast path, and a fault while stacking takes the one fault path.
- [Levels and time](#levels-and-time) (2026-12-03, restated on memory-access's shape 2026-12-06). Why the core owns the
  bus: it is the only master, and every write passes its code tracking. Why a budget and not now in the core: a core
  counts cycles and doesn't know the time. Why the engine runs the core and owns neither it nor the ISA value: no layer
  holds another, the human's choice.
