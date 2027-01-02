# Exceptions and the run

Crates: `sim`, `sim-engine`, `sim-arch-armv8m`, `sim-model-cortex-m`
Read first: [the translator](translator.md), [the agenda](agenda.md#the-run-loop)

A run of a core takes what it may spend and reports what it spent and whether the core still runs. The architecture's
value holds the core's state; the engine runs the core and owns neither it nor the architecture's value. A core takes
an exception, runs its handler, and returns, each at the exact instruction boundary, by two blocks the architecture
emits beside its instructions' blocks: the engine compiles and chains them as any block, so taking and returning run
as generated code, with no call into Rust on the common path, and their stores and loads take the access path of every
instruction. The engine knows no exception: the architecture decides each, and its rare decisions (escalation, lockup,
a fault while stacking, which pending exception is due) run in a Rust helper the generated code calls, or where the
engine asks what the core does. The split keeps the framework free of any architecture; Armv8-M's exceptions are the
first rules on it, the synchronous ones here and the asynchronous ones, with the blocks that pend them, in
[interrupts](interrupts.md).

```text
 CortexM::run_until(t) ──► Translator::run(&mut core, &mut bus, Budget) ──► Progress { cycles, CoreState }
   clock, cycles, stop       Core: the architecture's value (its state)
                             TrackedBus: the bus, its code tracking
                              │ the architecture's blocks, chained like any block
                              ▼
 a raise (SVC, UDF, ...) ─────────────────────► exception block ──► frame, vector ──► handler
 a fault (access, fetch) ──► Translate::fault ──► exception block
 BX LR to EXC_RETURN ──► return block ──► frame popped ──► back, or a tail chain ──► exception block
 the blocks' rare decisions ──► BlockOut::call_state, in Rust
 the engine asks ──► Translate::execution: an exception due ──► exception block
```

- **`CortexM`** (`sim-model-cortex-m`) runs a core to an instant: it holds the core's clock, the cycles the core used,
  and its stop, and turns the time to the next event into a `Budget` ([the run loop](agenda.md#the-run-loop)).
- **`Translator::run`** (`sim-engine`) runs a `Core` on a `TrackedBus` with a `Budget` and returns its `Progress`.
- **`Core`** (`sim-engine`) holds the architecture's value, and **`TrackedBus`** the bus with its code tracking
  ([memory](memory.md#code-tracking)), every field private.
- **The exception block** and **the return block** are Armv8-M's (`sim-arch-armv8m`'s `translate::exception`); the
  rare path is its `exceptions` module.

## Concepts
- **Budget** (`sim::Budget`): the core's clock, the core's cycle on it at the run's start, and the cycles the run may
  spend.
  An instruction starts only before the run has spent them, and always finishes.
- **Progress** (`sim::Progress`): the cycles the run spent and the core's state after it, a `CoreState`.
- **`CoreState`**: `Running`, or `Stopped` with the architecture's stop reason and the pc where the run ended.
- **Execution** (`sim::Execution`): what the architecture answers from its state (`Translate::execution`): `Running`,
  `Sleeping`, or `Stopped` with its reason, the architecture's `Translate::Stop`. Armv8-M's `Stop` is `Halted` or
  `Lockup`; `sim` names no Arm type. The answer may change the state: it wakes a sleeping core and decides the
  exception that's due ([interrupts](interrupts.md#taking-an-asynchronous-exception)).
- **The architecture's state** (`Armv8mState`): a field per register, which the generated code reads and writes in
  place, held by `Armv8m`. Its fields are its crate's; the cargo feature `testing` of `sim-arch-armv8m`, `sim-engine`,
  and `sim-model-cortex-m`, which only `[dev-dependencies]` enable, makes them public for the tests, with `Core::arch`,
  `Core::arch_mut`, `CortexM::state`, and `CortexM::state_mut`, with which the replay of the board's programs sets a
  case's start state, as the debugger does on the board.
- **Cause**: the `Exception` an instruction or a fault raised, in the state's word `exception`, with its return
  address in `ret`. Once the exception block or the ask decides what the core takes, the word holds that exception's
  number with `TAKING`, or with `TAKING_NO_FRAME` for an entry whose frame is on the stack already.
- **Derived cause**: a fault of an entry's frame, of its vector's load, or of a return's frame, in the state's word
  `derived`, beside the cause.
- **Exception block**: the architecture's block at its reserved key, `EXCEPTION_KEY`, which takes the exception the
  state holds. **Return block**: the architecture's block at an `EXC_RETURN` address, which returns from one.
- **Rare path**: a Rust function of the architecture on its state alone, which the generated code calls itself through
  `BlockOut::call_state` ([calls from generated code](floating-point.md#calls-from-generated-code)): `take_exception`
  from the exception block, `exception_return` with the `EXC_RETURN` value from the return block, and
  `take_preserve_fp_exception` from the [save block](floating-point.md#the-context-across-exceptions).
- **Stepping version**: a block's second translation, which checks the deadline at each boundary
  ([translator](translator.md#concepts)).

## How it works
### The run
- **The levels.** `CortexM` keeps the cycles its core used and its clock; the core's instant derives from them
  ([the core's clock](signals.md#the-cores-clock)). The engine holds only compiled code, and a run borrows the core
  and the bus. `Core::new` takes a value of the architecture that `Armv8m::reset` reset; nothing reaches the
  architecture's value inside a `Core` but the run, `Core::resume`, and the `testing` seam.
- **The start.** Before its first block the run asks `Translate::execution`: a sleeping core spends the budget and the
  run ends `Running`, a stopped one ends the run at once. So a core asleep after `WFI` stays asleep across runs until
  its wake rule holds ([waking](interrupts.md#waking)). The budget ends at the architecture's own next event at the
  latest (`Translate::event`, [the timer on the core's cycles](interrupts.md#the-timer-on-the-cores-cycles)).
- **The cycles.** The run counts its cycles from 0 (`Spend`). Each access gets its instruction's first cycle on
  the budget's clock: the budget's first cycle and the cycles spent before it
  ([the core's clock](signals.md#the-cores-clock)). A
  run that ends `Running` spent its budget and the rest of its last instruction, or through the instruction of an
  access that ended it early ([the early end](agenda.md#the-early-end)); one that ends `Stopped` spent what it ran.
- **Two exits for two meanings.** An instruction that raises an exception leaves by `Raise::Exception`, a direct exit
  the engine chains to the exception block at its first use. One that changes the core's state without an exception
  (`CPSIE`, `MSR` to PRIMASK, BASEPRI, `BASEPRI_MAX`, or FAULTMASK, `SEV`, `WFE`, `WFI`) leaves by `Raise::State` at the
  next pc, `ExitReason::State`, and the engine asks `Translate::execution`: a running core goes on in the run, at the
  exception block where the answer decided an exception due, a sleeping one spends the rest of the budget, a stopped one
  ends the run with the pc of its key. An entry that a derived exception changed leaves by `Raise::StateAt`, the same
  exit at the handler's address ([interrupts](interrupts.md#taking-an-asynchronous-exception)).
- **After a fault**, `ExitReason::Fault` or a fetch that faults while the engine translates, the engine hands the
  fault to `Translate::fault`, which writes the cause into the state, and asks `Translate::execution` again; the run
  goes on at the state's key, the exception block's.
- **The pc.** After each exit the engine sets the pc through `Translate::set_pc`; with a cause raised, Armv8-M keeps
  `ret` as the pc, so that a run that ends before the exception block or inside it leaves one state.
- **A stop.** `CortexM::run_until` keeps a `Stopped` run's reason, pc, and instant as its `Stop`, wakes the chip's
  models and masters through that instant, hands over the lines, and runs the core no more; `CortexM::resume` leaves a
  halt through `Core::resume` and `Armv8m::resume`, the cycles unchanged.

### The stepping version
A block whose max doesn't fit the budget gives it back and leaves by its partial exit; the engine compiles the block's
stepping version there and writes a `jmp` to the version's first boundary over the partial exit's 5-byte
No Operation (NOP), where the block's check leads, so that a later stop in the block writes no code
([the budget](translator.md#the-budget)).
- **No check at its start.** Both ways in, the patched NOP and a boundary's entry, find the budget the block's; its
  max is the block's.
- **Its boundaries** hold the whole state: every flag and ITSTATE in their state words, the boundary's word the key's
  there. At the first boundary the deadline reaches it gives back what the block's charge still holds and leaves by
  `ExitReason::Step`, which ends the run with its budget spent.
- **A run that starts inside a block**, after a stop there, finds the boundary in the engine's table of the versions'
  boundaries, keyed by the whole key, and enters it with the rest of the block's charge
  ([`boundaries`](../../crates/sim-engine/src/boundaries.rs)); the run asks the cache first, then the table, then
  compiles a block there. A boundary whose cycles saturate isn't kept, and a run that starts there compiles a block.
- **A flush** forgets the versions and the table with the blocks; the table never grows, so a stop allocates nothing.
- **The exception and return blocks** have one boundary, at their start: a deadline inside an entry or a return runs
  the block whole.
- The block map (`__private::blocks`) lists each version as a block of its own.

### Taking an exception
- **The raise.** The raising instruction writes its cause into `exception` and its return address into `ret`
  (`Emitter::raise_at`): the faulting instruction's pc with ITSTATE as it was, or the next one's with ITSTATE advanced
  for a Supervisor Call (SVC), also where it escalates [DDI0553 rB.z §B3.18 p.105]. It charges its own cost class,
  `Exception`.
- **The exception block's key.** `Translate::key` gives `EXCEPTION_KEY` while `exception` holds a cause or a decided
  exception, so a raise's
  chained exit, a fault's return to Rust, and every exit of the exception block that returns to Rust (partial, step,
  fault, change of code, miss) come back to it.
- **A fault.** `Translate::fault` writes the fault's cause and `ret`, the pc: one of UNALIGNED, a precise bus fault
  with BFAR, IBUSERR, or IACCVIOL for an execute-never fetch. A data fault with a cause raised is the exception
  block's own: a store of the frame, STKERR, or the vector's load, VECTTBL; one at a pc with the `EXC_RETURN` prefix
  is the return block's frame load, UNSTKERR. Each goes into `derived`, and the run comes back to the same block.
- **The exception block's common case**, SVC from Thread mode with no exception active, none pending, and no mask set,
  pends SVCall and enters it with no call into Rust: every configurable priority is higher than the execution priority
  there. One test of the pending word with the active one finds it. Every other case, an exception pending among them,
  calls the rare path, `take_exception`, which records the syndrome, decides with `CreateException` and
  `HandleException` [§E2.1.78, §E2.1.195] whether the core takes the exception, escalates it to `HardFault` with
  HFSR.FORCED, or locks up, and writes the exception it takes; a derived cause takes `DerivedLateArrival` [§E2.1.103].
  Then:
  - `PushStack` [§E2.1.335]: the bit SPREALIGN, the 8 words at SP less 0x20, RETPSR with the flags, ITSTATE, T, and the
    Interrupt Program Status Register (IPSR) packed.
    Where the first memory holds the whole frame below its limit, one test, the stores go in place; else each
    word goes through the engine's access, so code tracking and a fault hold for them as for an instruction's.
  - `ExceptionTaken` [§E2.1.122]: the `EXC_RETURN` value in LR, the vector loaded as data at the Vector Table Offset
    Register (VTOR) + 4n [§E2.1.426], `ActivateException`, the monitor cleared, the event register set, the T bit of
    the Execution Program Status Register (EPSR) the vector's bit 0, and the branch to the handler through the
    indirect table; the engine's lookup for EPSR.T 0; the fault of the fetch for an address with the prefix.
- **The return.** A branch with interworking (`BX`, `POP`, `LDM`, or `LDR` into the pc) reaches the indirect table at
  an address with the prefix 0xFF; the first such branch misses, and `Translate::translate` gives the return block at
  that pc in place of a fetch, so later branches hit the table. A branch without interworking (`MOV` or `ADD` to the
  pc, `BLX`) and a vector with the prefix take the fault of the fetch, as `FetchInstr` fetches before it tests T
  [§E2.1.137 p.1981]. The return block:
  - in Thread mode, where the value is an address, takes the fault of the fetch, IACCVIOL [§B3.22 p.118];
  - else `ExceptionReturn` [§E2.1.121]: the usage fault Invalid Program Counter (INVPC) where the returning exception
    isn't active, the Stack Pointer Select (SPSEL) bit of CONTROL from the value, `DeActivate`; with an exception
    pending, the rare path with the value; then `PopStack` [§E2.1.330], INVPC where the frame's IPSR doesn't match the
    mode, and the branch back through the table; a return into an IT block or to RETPSR.T 0 takes the engine's lookup.
  - It reads only Mode and SPSEL of the value and ignores the other bits, UNPREDICTABLE where they differ from a basic
    frame's without the Security Extension ([tzen0.md](../hardware/cortex-m33/ref/tzen0.md), section 2).
- **The rare path of a return** takes INVPC and UNSTKERR as `HandleExceptionTransitions` does [§E2.1.196]: the fault
  pends, or the core locks up with the frame consumed; then the exception due, if any, is tail-chained with the frame
  left on the stack [§E2.1.400], its entry the exception block's with `TAKING_NO_FRAME`.
- **A pending exception becomes due** where the execution priority drops below it (`PendingExceptionDetails`
  [§E2.1.324]): at a return, which decides in its block, and where the engine asks after the exit of a changed state,
  its return address the next instruction ([interrupts](interrupts.md#taking-an-asynchronous-exception)). The exit
  holds no test and no call; the common case of the ask is one test of a zero word.
- **BKPT** halts the core at its own pc through the exit of a changed state where halting debug is on, else raises
  DEBUGEVT, which escalates [§B13.4.1 p.322].
- **Lockup** (`Lockup` [§E2.1.274]) sets the pc to 0xEFFFFFFE and the state's execution state, and the block leaves by
  the exit of a changed state, which ends the run `Stopped`.
- **Costs.** The exception block charges the class `ExceptionEntry`, the return block `ExceptionReturn`; `costs::m4`
  gives 12 and 10 cycles, the Cortex-M4's [100166 r0p1 §3.9.2 p.3-48].

The rustdoc of [`exceptions`](../../crates/sim-arch-armv8m/src/exceptions.rs) holds the rare path's decisions, each
transcribed from the pseudocode, and of
[`translate::exception`](../../crates/sim-arch-armv8m/src/translate/exception.rs) the two blocks' code.

### The stack limits
- **Before the accesses.** Each instruction that writes SP checks the value against its stack's limit before any
  access, `RSPCheck` [§E2.1.356]: below it, the instruction raises STKOF, SP as it was, no access made. The forms
  and what each checks, the board's answers among them (`LDM` and `POP` on SP check the SP before the loads, `LDR` into
  SP and `MSR` don't check), are in [registers-and-modes.md](../hardware/cortex-m33/ref/registers-and-modes.md),
  section 7.
- **The larger limit first.** The block key doesn't hold the mode or CONTROL.SPSEL, so `LookUpSPLim` [§E2.1.278]
  runs at run time: the code compares the value with the larger of MSPLIM and PSPLIM, which the state's
  `StackLimits` keeps beside them, and only below it reads IPSR, CONTROL, and the active limit
  ([`translate::limit`](../../crates/sim-arch-armv8m/src/translate/limit.rs)).
- **The entry's limit.** A frame below the active stack's limit sets SP to the limit, stores the return address and the
  xPSR where they lie at the limit or higher, and no other word, and records STKOF in `derived`, which the rare path
  takes as a derived exception. Where a store of the two faults, the Configurable Fault Status Register (CFSR) has
  STKERR beside STKOF, whose UsageFault stays the one derived exception: the simulator's choice, which no board
  vector shows.
- **The block's max** counts a STKOF where it costs more than the instructions after it
  ([the budget](translator.md#the-budget)).

### The public items
- `sim`: `Budget`, `Progress`, `CoreState`, and `Execution`.
- `sim-engine`: `Translator::run`, `Core::new`, `Core::resume`, and `TrackedBus`.
- `sim-arch-armv8m`: `Armv8m::reset`, which takes the bus as `Code`, VTOR, and whether halting debug is on,
  `Armv8m::resume`, `Stop`, `ExecutionState`, and `CostClass::ExceptionEntry` and `CostClass::ExceptionReturn`.
  `Exception`, `Syndrome`, `StatusRegister`, and `StackLimits` are the crate's, public only behind `testing`.
- `sim-model-cortex-m`: `Stop`, with the architecture's reason, the pc, and the instant; `CortexM::cycles`,
  `CortexM::resume`, and `NotHalted`.
- `Translate`'s items of the run: `Stop`, `state_mut`, `execution`, `fault`, `resume`, `set_pc`, and
  `translate_stepping`; those of the core's own registers, its inputs, and its next event are in
  [interrupts](interrupts.md).

## Guarantees
- The core takes an exception, escalates it, or locks up, and a return returns, each at the exact instruction
  boundary, with the state, the memory, and the cycles of the run at block cap 1.
- A raise and a return whose exceptions need no rare decision exit to Rust only at their first use after a flush; a
  steady state of them allocates nothing.
- A stop inside a block writes no code once the block has its stepping version.
- A run returns only at its budget's end, at the architecture's own next event, at an access that ended it early, or
  with the core stopped.
- No crate outside `sim-arch-armv8m` reads or writes a field of the state in a build of the libraries: the compile
  tests `state_field_outside_the_isa` and `state_literal_outside_the_isa` show it.

## Invariants not enforced by types
`cause-raised` and `slot-words` are `sim-arch-armv8m`'s alone, in the rustdoc of
[`exceptions`](../../crates/sim-arch-armv8m/src/exceptions.rs). `space-is-the-bus`, the run's bus at the context's
`space`, is in [memory](memory.md#invariants-not-enforced-by-types), and
`fp-ready`, the word of the FP check, in [floating point](floating-point.md#invariants-not-enforced-by-types).

- **`limit-larger`** (`sim-arch-armv8m` state.rs, `StackLimits`): the state's `StackLimits` holds the larger of MSPLIM
  and PSPLIM beside them, which every write of SP compares first. In Rust a type carries it: the fields are private,
  and only the `testing` seam's setters, each with the larger, and `ZERO`, of reset, write them. In the generated code
  no type can: the code writes the state by offsets. `field!` refuses `limits`, and only `translate::limit` reads the
  offsets, whose `write_limit`, MSR's code, writes a limit and the larger in one sequence; the crate's unit tests
  alone reach the words raw. It isn't a lazy freshness flag: no code computes a value later, and no writer reaches a
  limit without the larger. Exit: a limit written without the larger would let a write of SP below the active limit pass
  the first compare, with no STKOF; a state the generated code reaches through typed accessors would carry it. Tests:
  `the_seams_setters_keep_the_larger_limit`, `reset_clears_the_limits_and_the_larger`,
  `msr_to_each_limit_keeps_the_larger_limit`, `a_lowered_limit_takes_effect_at_the_next_write_of_sp`.

## Performance
- The entry and return of an SVC, the handler left out, run as generated code; their host instructions per SVC are in
  `specs/planned/exceptions/synchronous-exceptions-report.md` and `derived-exceptions-report.md` at `53b89502d`, and
  as the interrupts milestone left them in [interrupts](interrupts.md#performance). A large share of them packs and
  unpacks RETPSR from the state's flag words.
- The limit check is two host instructions where the value is below neither limit
  (`specs/planned/exceptions/derived-exceptions-report.md` at `53b89502d`).
- A stop inside a block that has its version writes no code and costs the exit and the boundary's lookup; a version
  costs its compile at the block's first stop and makes the arena's code larger
  (`specs/planned/exceptions/spikes/stepping.md` and `stepping-version.md`, "Risks," at `53b89502d`).

## Limits
- No NMI; tail chaining serves a return's pending exception, and late arrival only a derived fault.
  [Interrupts](interrupts.md#the-parts-built) lists the built parts of the SCB, the NVIC, and SysTick, and
  [planned](../planned/interrupts.md) the others.
- A fault enable has no register to write it: the System Handler Control and State Register (SHCSR) isn't built, so
  the fault enables keep their reset values, 0, and every fault escalates to `HardFault`. PRIGROUP is 0, and
  `DebugMonitor` never pends (`DEMCR.MON_EN` 0).
- No Security Extension and no MPU: the faults MSTKERR, MUNSTKERR, and DACCVIOL and the
  MemManage Fault Address Register (MMFAR) have no source.
- The cost classes of entry and return are the Cortex-M4's until a capture gives the M33's
  ([capture queue](../hardware/capture-queue.md)).
- An access of a frame has no cold copy: an end of the run from it takes effect at the run's end
  ([the agenda's limits](agenda.md#limits)).
- A debugger reaches the registers only through the `testing` seam.
- One core per chip.

## Decisions
- The engine stops only for the budget or for something the guest did; an event from outside becomes an instant before
  a run starts. Why: a stop at a host-dependent place makes runs nondeterministic.
- The bus has an owner of its own, `TrackedBus`, apart from the core. Why: the bus is the chip's, and its owner's code
  tracking sees every write ([memory](memory.md#decisions)).
- A run takes a budget of cycles on a clock and reports the cycles it spent; the core holds no clock and no budget.
  Why: a core counts cycles and doesn't know the time.
- The engine runs the core on the bus and owns neither them nor the architecture's value. Why: no layer holds another.
- One engine, `Translator`, generic over the architecture and the chip type, with no trait over engines and no `dyn`.
  Why: a trait waits for a second engine.
- No `Sleeping` in `CoreState`: a sleeping core spends its budget, and the caller runs it again. A loop that needs to
  know, so that it can wake the chip's models and masters without a run each, asks `Core::asleep` before the run. Why:
  what a run's end knows is stale by then, since the hand-over of the lines may wake the core; and a loop asks only
  where a wake-up or a line's edge is due, so a machine where none is pays nothing (`irqbench` doesn't rise).
- One stop type, the architecture's `Translate::Stop`. Why: `sim` names no Arm type.
- An instruction that raises leaves by the exception exit, one that changes the core's state without one by the exit
  of a changed state. Why: two meanings, and only the second asks the engine where the core goes on.
- The architecture emits one exception block and one return block, which the engine compiles and chains as any block.
  Why: taking an exception is the architecture's code like any instruction, its accesses take the fast path, and a fault
  while stacking takes the one fault path ([FAILED_APPROACHES.md](../../FAILED_APPROACHES.md), "In-run exception
  stops").
- The two blocks go with the others at a flush. Why: the entry's stores carry the write limit, which a flush renews, but on
  a chip that lists an interceptor, where it's a word of the context
  ([access site](access-site.md#the-limits-of-a-chip-that-lists-an-interceptor)); and a patched exit in either block relies
  on the flush to go.
- The return block is the translation of an `EXC_RETURN` address and checks the mode first. Why: the key holds only
  the pc, and in Thread mode the value is an address ([FAILED_APPROACHES.md](../../FAILED_APPROACHES.md), "An exit
  kind").
- The rare decisions run in a Rust helper on the state alone. Why: they're rare, and the helper aliases nothing.
- The exception state (active and pending bits, the Configurable Fault Status Register (CFSR), HFSR, BFAR, the
  priorities, the fault enables, VTOR) is fields of `Armv8mState`. Why: one copy, of which an SCB is the register view.
- Exception entry and return use plain reads and writes, with no burst access. Why: the frame's accesses are the access
  path's, with its code tracking and its faults.
- The entry takes its target from `exception`, and the pending bits are the record of what waits. Why: two exceptions
  are pending after a derived fault.
- The check of a stack limit compares SP with the larger of the two limits first, one word the writers keep. Why: a
  write of SP costs two host instructions where no limit is near
  (`specs/planned/exceptions/derived-exceptions-report.md` at `53b89502d`).
- A faulting entry stores the return address and the xPSR where they lie at the limit or higher, and no other word.
  Why: the manual leaves it open, and the board's programs show it
  (`specs/planned/floating-point/fp-programs-report.md` at `c819a1fab`).
- The engine compiles a block's stepping version at its first stop, and its check's jump then leads there. Why: a
  block that no deadline falls into pays nothing.
- The partial exit's patch site is a 5-byte NOP, written over with a whole `jmp`. Why: every patch of the engine has one
  shape, which the invariant `nop-exit` covers.
- No register and no state is public; the tests reach them through `testing`, which only `[dev-dependencies]` enable.
  Why: a debugger reaches registers through the architecture's debug interface, and no build of the libraries holds
  the seam.
