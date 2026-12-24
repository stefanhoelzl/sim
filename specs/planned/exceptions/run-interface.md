# Feature 1: the run's interface and the ISA's state

Status: drafted; the human agreed its public API and its interim hooks (2026-12-09); its design read's thirteen findings
folded in, the human's answers to four of them included ([Changes after the design read](#changes-after-the-design-read)).
Milestone: [exceptions](README.md), its sections "Levels and time" and "Taking an exception". Designed against main
after memory-access's merge (087124688).

Oracle tests: 087124688 `tests/vectors/thumb/` `crates/sim-isa-armv8m/tests/isa/main.rs`
`crates/sim-engine/tests/cuts/` `crates/sim-model-cortex-m/tests/benchmarks/` `crates/sim-model-bench/tests/benchmarks/`
`bench/firmware/coremark-port/expected.txt` `bench/firmware/membench/expected.txt` `bench/firmware/code-in-ram/`
`crates/sim-model-cortex-m/tests/unit/end_to_end.rs`

## Goal
A run takes what it may spend and reports what it spent, and nothing above the engine counts a core's time inside it:
the core holds no clock and no budget, the ISA value holds its state, and the engine tells an exception apart from a
changed state. It is the shape features 2 to 4 build on. Done when:
- `Translator::run` takes a `Budget` and gives a `Progress`; `CycleBudget` and `RunEnd` are gone;
- `Core` is the ISA value, the code tracking, and the bus, all private; the ISA value holds the state, which no crate
  outside the ISA's reads or writes but through the `testing` seam;
- an instruction that changes the core's state without an exception (`MSR` of PRIMASK, BASEPRI, or FAULTMASK, `CPS`,
  `SEV`, `WFE`, `WFI`) leaves by an exit of its own, and the run goes on where the ISA says the core runs;
- a sleeping core spends its budget, also at a run's start, and stays asleep; `CortexM`'s `StopReason` is gone for the
  ISA's stop type;
- every access's instant is the one it has today, and the oracle tests pass with the changes the human agrees
  ([Oracle tests](#oracle-tests));
- the windows of `./x bench` don't rise past 2 %, and `./x gate` passes.

Out: the exception and return blocks (feature 3), the stepping version (feature 2), and the Armv8-M rules (feature 3).
Until feature 3, an exception, a fault, and a breakpoint stop the core as today.

## Public API
Agreed word for word (the human, 2026-12-09; `reset`'s parameters and the state's visibility as the design read's
findings 2 and 3 settled them):

```rust
// sim
pub struct Budget { pub start: Instant, pub clock: Clock, pub cycles: CycleCount }   // Copy
pub struct Progress<S> { pub cycles: CycleCount, pub core: CoreState<S> }           // Copy
pub enum CoreState<S> { Running, Stopped { stop: S, pc: u32 } }                    // Copy

impl Clock {
    /// The instant `cycles` periods after `start`; `None` past the last instant.
    pub fn after(self, start: Instant, cycles: CycleCount) -> Option<Instant>;      // in place of `edge`
}

// sim-engine
impl<I: Translate, C: Chip> Translator<I, C> {
    pub fn run(&mut self, core: &mut Core<I, Bus<C>>, budget: Budget) -> Progress<I::Stop>;
}
impl<I: Translate, C: Chip> Core<I, Bus<C>> {
    pub fn new(isa: I, bus: Bus<C>) -> Self;                     // no state, clock, or budget; every field private
    pub fn resume(&mut self, return_address: u32);               // leaves Debug state, through `Translate::resume`
}

// sim-isa-armv8m
impl Armv8m {
    pub fn reset(&mut self, code: &dyn Code, vtor: u32, halting_debug: bool);   // TakeReset on its own state
    pub fn resume(&mut self, return_address: u32);   // leaves Debug state [DDI0553 rB.z §B13.6 p.341]
}
pub enum Stop { Halted, Lockup, Exception(Exception) }   // Exception until feature 3
// `Armv8mState` is opaque outside its crate: its fields are `pub(crate)`.

// sim-model-cortex-m
pub struct Stop { pub reason: sim_isa_armv8m::Stop, pub pc: u32, pub at: Instant }   // `StopReason` goes
impl CortexM<C> { pub const fn cycles(&self) -> CycleAt; }   // the cycles the core used, as today
// `CortexM::state` goes; `CortexM::resume` calls `Core::resume`, and `Stop.pc` is `CoreState::Stopped`'s `pc`.
```

No accessor reaches the ISA value inside a `Core` (the human, 2026-12-09, from the author's question): `CortexM::new`
calls `reset` on the ISA value before `Core::new` takes it, `Core::resume` leaves Debug state, and the engine reports
the pc where a run stopped, which it knows from its context. `Code` is today's sealed crate interface (sim memory.rs:253). `halting_debug` is `DHCSR.C_DEBUGEN`, which `CortexM::new`
wrote into the state (cortex-m lib.rs:170) and now passes to `reset`.

No register and no state is public (the human, 2026-12-08): a debugger reaches registers by the architecture's debug
interface, which the backlog's `A-debug-interface` builds. Until then:
- **The seam:** a cargo feature `testing` of `sim-isa-armv8m`, `sim-engine`, and `sim-model-cortex-m` gives the
  state's fields, a core's state after a run, and `CortexM`'s state, as today's `CortexM::state`. Only `[dev-dependencies]` enable it: of `sim-model-bench` for its
  examples (the runners) and tests, of `sim-isa-armv8m` itself for its integration tests, of `sim-model-cortex-m`, and
  of `sim-vectors` for its tests (rules/reads.rs). No crate's `[dependencies]` enables it, so a build of the libraries
  holds no seam; `A-debug-interface` deletes it.
  The interrupts milestone adds `CortexM::state_mut` to it, with which the replay of the board's programs sets a
  case's start state, as the debugger does on the board (the human, 2026-12-24).
- **The benchmark runners** take the halted pc from `Stop.pc`, the debug return address a debugger learns at a halt, and
  the verdict in r0 through the seam; the firmware keeps its bytes.
- **The ISA vector harness**, an oracle test, sets and reads the state through the seam.
- **The ISA's and the engine's white-box tests** reach the state inside their crate (`#[cfg(test)]`) or through the
  seam.

`Clock::edge` goes: a run counts its cycles from its `Budget.start`, not from the machine's start. Crate interfaces:
- `Translate` gains `type Stop`, `state_mut`, `execution`, `fault`, `breakpoint`, and `resume`, six items; `key`,
  `earlier_keys`, `stopped`, `resumed`, and `set_pc` (block.rs:195-240), which take `&Self::State` beside `&self` today,
  read and write the state the ISA value holds. `state_mut` returns the opaque state: the engine needs its address, and
  the layout comes from the ISA (`load_map`), not from its fields.
- `sim` gains `enum Execution<S> { Running, Sleeping, Stopped(S) }`, what `execution` answers.
- `Raise` and `ExitReason` gain `State`; `Raise::Breakpoint` and `ExitReason::Breakpoint` stay until feature 3.
- `__private::write` (sim-engine lib.rs:199-212), the core's write from Rust that the tests use, takes the access's
  instant in place of the core's clock and budget.

## How
- **The run's start.** Before its first block, the engine asks `I::execution`: `Sleeping` spends the budget and ends the
  run as `Running`, `Stopped` ends it at once. So a core asleep after `WFI` stays asleep across runs until an exception
  wakes it [DDI0553 rB.z §B2.1 p.63], which the milestone's later features give.
- **The run.** `run` enters with the budget's cycles and counts its own from 0: `Progress.cycles` is the cycles the
  code spent. A run that ends `Running` spent the budget and the rest of its last instruction, or, where an access ended it
  early, the cycles through that access's instruction (connections feature 5, 2026-12-13); one that ends `Stopped`
  spent what it ran. The context keeps the run's start instant and the clock, and an access's instant is
  `clock.after(start, cycles before its instruction)`, the multiplication of today's `edge` (native.rs:444-449) from
  the run's start. An entry inside a block (`resumed`, `partial`) or at a stop's boundary counts from the same start,
  as today's `end` does (lib.rs:814-821).
- **The ISA's state.** `Armv8m` holds `Armv8mState` as a private field. At a run's entry the engine takes one raw
  pointer to the core (`&raw mut *core`, as today's `space`, lib.rs:822), and derives from it the state's pointer through
  `state_mut` first and then the bus's (`bus_of`, native.rs:549-550); while the code runs it makes no reference to the
  core or to the ISA value. `Translate`'s `# Safety` (block.rs:169-185) gains: `state_mut` returns the same state at
  every call, with no side effect. The engine's tests run under valgrind's memcheck with `--smc-check=all`, as for
  every change of `native.rs` (coding guidelines, "unsafe").
- **Two exits.** `Emitter::stop` (emitter.rs:606-616), today the raise exit with no exception, leaves by
  `Raise::State(next)` and `ExitReason::State`. SVC, which uses `stop` today and writes its own exception into the
  state, leaves by `Raise::Exception` at the next pc instead, with `stop`'s body (the advanced ITSTATE, the cycles), so
  its outcome and cycles stay. The engine asks `I::execution`: `Running` goes on in the run, `Sleeping` spends the rest
  of the budget and ends the run as `Running`, `Stopped(stop)` ends it.
- **Until feature 3:** the engine resolves the other exits through the ISA and asks `execution` after each:
  `Translate::fault(fault)` writes a fault's exception into the state, an access's or a fetch's while translating
  (lib.rs:768, 983, 1002) alike (today's `Armv8m::exception_for` with `CortexM`'s use of it); `Translate::breakpoint`
  halts or raises DEBUGEVT (today's `breakpoint` in cortex-m lib.rs); and `execution` answers
  `Stopped(Stop::Exception(kind))` for a raised exception. Feature 3 routes `fault` into the exception block, the one
  item for both of its faults; feature 3 replaces `breakpoint` with emitted code and deletes `Stop::Exception`.
- **`CortexM`** keeps the cycles its core used and its clock, one fact: now is the clock's instant of those cycles from
  the machine's start (`clock.after(Instant::ZERO, cycles)`), and a run's `Budget.start`. It turns `run_until(t)` into
  the budget of the cycles to `t`, adds `Progress.cycles`, and stops on `CoreState::Stopped`. Like today, it returns
  the edge at or after `t` (cortex-m lib.rs:191-192).

## Oracle tests
Drafted uncommitted by the author, taken over by the lead, agreed by the human (2026-12-09, from the design read's
findings 7 and 8):
- **The type lines** that name `CycleBudget`, `RunEnd`, `Core::new`, or `core.state` change, also in the trybuild
  `.stderr` files of tests/compile/fail/core_*.
- **The cuts** (sim-engine tests/cuts/: cases.rs:495-496, 519, 558-563, 578-587, 615-618; programs.rs:123-126) read
  `core.budget` and `core.clock`: they keep their own cycle count and clock, and give `run` a `Budget`.
- **The ISA vector harness's `exception()`** (isa/main.rs:958-969) matches `RunEnd::Fault` and `Breakpoint`, which
  `Progress` doesn't have: it maps `Stop::Exception(kind)` instead, `Unaligned` to "unaligned", `DebugEvent` to "bkpt",
  with the same outcome for each vector; its state through the seam.
- **`instants.rs`'s `check_extremes`** (sim-engine tests/unit/instants.rs:300 and around) starts runs past the machine's
  last cycles, which a run counted from its own start no longer has: its starts become start instants near
  `Instant::MAX`, and each expected instant stays the instant it is today, or `Instant::MAX` past it.

## Mechanisms
Adds `Budget`, `Progress`, `CoreState`, `Execution`, `Clock::after`, `Core::resume`, the state exit, and `Translate`'s
six items.
Replaces and deletes: `CycleBudget` (sim budget.rs), `RunEnd` (sim exec/mod.rs:17-38), `Core`'s `state`, `clock`, and
`budget` and its public `isa`, `Clock::edge`, the context's `end` as a cycle of the machine, `CortexM`'s `resolved`,
`stopped`, `breakpoint`, `reason`, `edge_or_last`, `StopReason`, and `state` (cortex-m lib.rs), and
`StopReason::Sleeping`'s stop after `WFI`. Adds a temporary seam, the state behind `testing`, which `A-debug-interface`
deletes.

## Tests that decide "done"
- The oracle tests, with the changes above.
- The access instants of sim-engine tests/unit/instants.rs, but `check_extremes`'s starts, and a run started at a start
  instant other than 0 giving each access its instant from that start.
- `Clock::after` takes over `edge`'s cases (sim tests/unit/time.rs:87-102, 179-188), overflow giving `None`.
- The author's own:
  - a sleeping core spends its whole budget, and a second `run_until` runs no instruction; `run_until` returns the edge
    at or after `t`;
  - `MSR PRIMASK`, `CPS`, `SEV`, and `WFE` with the event register set no longer end the run (`Stats.entries`);
  - a stop at an exception, an access fault, a fetch fault while translating, and a breakpoint, as today;
  - a run that ends `Running` spent at least its budget, by the rest of its last instruction;
  - the crates outside the ISA's reach no field of the state (a trybuild compile-fail test).
- The engine's tests under memcheck.
- `./x bench`'s windows against `bench/numbers.toml`.

## Risks
- The change touches every caller of `Core::new` and `Translator::run`: 58 files name `CycleBudget` or `RunEnd` today,
  most of them tests; the oracle files among them are drafts.
- The run's loop, the check at its start, and the instant's arithmetic are on hot paths: the windows decide.
- `Translate` grows by six items, three of them interim until feature 3.

## Changes after the design read
The design read's thirteen findings (2026-12-09), folded in:
1. The engine asks `execution` at a run's start, so a sleeping core stays asleep ([How](#how)).
2. The state is opaque outside its crate, `Core`'s fields private, and halting debug a parameter of `reset` (the human).
3. `reset` takes today's `&dyn Code`; there is no trait `Peek` (the human).
4. `Translate`'s methods that take the state read it from the ISA value; five new items, not six.
5. The order of the raw pointers, `state_mut`'s rule in `Translate`'s `# Safety`, and the memcheck run.
6. `testing` only through `[dev-dependencies]`; `sim-vectors`' tests among the callers.
7. and 8. The oracle changes listed, for the human, who agreed them ([Oracle tests](#oracle-tests)).
9. `CortexM` keeps the cycles alone; now derives from them; `run_until` returns the edge at or after `t`.
10. One item `fault` for an access's and a fetch's fault; the README follows.
11. `Execution`, `__private::write`'s instant, and the trybuild `.stderr` files named.
12. The citations emitter.rs:606-616 and exec/mod.rs:17-38.
13. The tests: a `Stopped` run's cycles, `SEV`, `WFE` with the event set, and `Clock::after`'s cases.

## Changes after the diff read
The human's, 2026-12-09, on the diff read's two questions: `Translate::state_mut` is an `unsafe fn`, which only the
engine calls; `Armv8mState`'s `Debug` prints it opaque outside the `testing` seam and its `Default` goes, so no crate
outside the ISA's makes, reads, or replaces a state; `Armv8m::exception_for` is crate-private, its tests through the
seam.
