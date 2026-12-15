# Feature 5: the agenda and timed events

Status: design note, the design read and the human's answers folded in (2026-12-13). Milestone:
[connections](README.md). Concept: [timed events and the core](concept.md#timed-events-and-the-core),
[the core](concept.md#the-core), [signals](concept.md#signals). It builds on feature 4 ([signals.md](signals.md)), at
c394fc63d, and takes the backlog item `A-access-reports-change`. API drafts: [agenda-api.md](agenda-api.md).

Oracle tests: c394fc63d `tests/vectors/thumb/` `crates/sim-isa-armv8m/tests/isa/main.rs`
`crates/sim-model-cortex-m/tests/benchmarks/` `crates/sim-model-bench/tests/benchmarks/`
`bench/firmware/coremark-port/expected.txt` `bench/firmware/membench/expected.txt`
`bench/firmware/irqbench/expected.txt` `crates/sim-engine/tests/unit/instants.rs`

## Goal
A model of a chip wakes at an instant it computes, and the core runs between the wake-ups. Each chip has one agenda,
one slot per model, holding the model's next wake-up instant; the model merges its own timers into it. The core's run
ends before the first instruction that starts at or after the agenda's head, the due models wake at their exact
instants, and the core runs on, so a model's event at `t` is visible to the core's accesses at `t`. During a run, only
an access that runs a model's callback can move a slot or change a core input, so the check whether the run's end
moved earlier sits on that path alone, and the run then ends at the right instruction boundary. A consumer of a clock
wakes at edge `n` or every `k` edges of it, counted across the clock's changes. Done when:
- [the spike](#the-spike) has measured the result bit and passed;
- the [public texts](#public-api) are in, word for word as the human agreed them; the crate interfaces of
  [agenda-api.md](agenda-api.md#crate-interfaces) are in;
- `CortexM::run_until` is the loop "wake the due models, run the core to the agenda's head, again", and a change of
  the core's clock during a run switches the core at the boundary after the access that changed it;
- the [tests](#tests-that-decide-done) pass on toy models, and the oracle tests with their data and assertions
  unedited, only the [lines below](#tests-that-change) changed as the human approves them;
- the 59 benchmarks stay within 2 % with the check compiled out, and the costs of [Speed](#speed) are reported, the
  reaction against the slot update among them; `./x gate` passes.

Out: the bench models and `sigbench` in sim (feature 7); interrupt lines, the event input, and a sleeping core's wake
(`A-nvic-scb-systick`); what [concept.md](concept.md#out-of-scope) leaves out.

## The spike
**Question:** what does it cost to leave a block at the end of the instruction whose access ended the run, by a bit
of the access helper's result, with no patch of code? `patch_exit` (`native.rs:866-891`) writes code, which a stop
can't ([stepping-version.md](../exceptions/stepping-version.md)), and a lowered budget leaves past the boundary
([instant.md](../memory-access/instant.md#why-the-cycle-is-right)).

**The result bit.** The bus reports the end in the access's answer, a bit of `Change` (`Change::ends_run`), so the
leaf's path where nothing ended stays as it is (`FAILED_APPROACHES.md`, "A per-access occupancy check for a rare
condition": rare conditions go into the route's answer, at zero cost on the hit). The helper's slow path sets the bits
`SLOW_ENDED` of its result, the fault's bit and the one above it, so the slow path's one test of the fault's bit
(`block.rs:525`) takes both, and its cold path tells them apart. Set, it leaves the block for the engine
(`ExitReason::Resume`), the access's value, the open stage, and the access's site saved in the context (`Resume`); the
engine enters the instruction's cold copy after the same access, which it compiles at the copy's first use
(`Translate::translate_copy`), as the stepping version is compiled at its first stop ([Decisions](#decisions), 18), so
the instruction's later accesses (`LDM`, `STM`, `PUSH`, `POP`, `LDRD`, `STRD`) run at its instant. The copy ends at the
next pc by an exit built as the changed exit (`BlockOut::changed_exit`, `block.rs:1195-1208`; `emitter.rs:214-224`)
with a reason of its own, `ExitReason::Ended`, which ends the run where `CodeChanged` flushes and goes on
(`lib.rs:787-790`, `:823-837`). An instruction that loads the pc (`LDR pc`, `POP {pc}`, `LDM {..pc}`, `TBB`, `TBH`)
ends its block and has no changed exit (`emitter.rs:199`, `native.rs:874`): its copy ends, in place of its branch
through the table, by `Ended` at the loaded pc, as `Raise::Target` leaves (`block.rs:1049-1054`), so its boundary is
the branch's target.

**The end's encoding.** `Change` is `Packed`, whose 1024 values are full (`memory.rs:203-226`, `packed.rs:1-10`). The
end is a third bit above the record's: `Packed` generated anew with 2048 values, its niches then 2048 and 2049, so the
size assertion (`size_of::<Result<Option<Change>, BusFault>>() == 2`) holds unchanged. The spike's report names it
against the alternative, a value of its own, 1024, which carries no target.

**Method.** The spike runs `membench-registers`, `coremark`, and membench's other windows, memory-only kernels, on a
variant of the bench machines whose models have slots that never fall due, so every leaf of a model's target, every
helper, and every block has the check and no run ends early, against the bench machines as they are: `./x bench` for
the windows, callgrind for the instructions per callback. A toy test shows the exit's boundary: a store whose callback
moves a slot before the run's end leaves at the next instruction, also in a stepping version, in an `STM` whose first
word moved it, and in an `LDR pc` and a `POP {pc}` whose load did, which leave at the loaded pc.

**Pass:** CoreMark's and membench's plain windows (`system`, `arrays`, `code`) on the chip with a slot within 2 % of
`bench/numbers.toml`'s; a callback of a target with a slot at most 20 host instructions more than today, one of a
target with none unchanged, on `membench-registers`' windows ([Decisions](#decisions), 19); the 59 benchmarks'
generated code identical to c394fc63d's where `Bus::ENDS_RUNS` is false; the toy test's boundaries exact. The report,
[spikes/agenda-end-bit.md](spikes/agenda-end-bit.md), names the encoding, and its numbers go into [Speed](#speed).

## How it works
```text
 CortexM::run_until(t)
   │
   ▼
 ┌► Core::wake(now, t): each model due at or before now wakes, at its instant ──► waves at it
 │    │ the run's end: the earlier of the head after it and t
 │    ▼
 │  now before t, the core not stopped? ──no──► return
 │    │ yes
 │    ▼
 │  Translator::run(Budget): to the end ──► access at a ──► head at or before a? Bus wakes the due
 │    │                                       │              models first
 │    │                                       ▼
 │    │                          callback, reactions: wake_at before the end, or a core input set
 │    │                                       │ the answer's end bit
 │    │                                       ▼
 │    │                          the instruction completes; Ended at the boundary after it
 └────┘
```
- **`Core::wake`** wakes every model whose slot lies at or before the core's now, in the order of their instants
  (`FAILED_APPROACHES.md`, "Catch-up from the due instant"). The models due at one instant are one operation: each
  wakes, in the list's order, its slot emptied first, and then the bus delivers along the connections from all of
  them in waves, at that instant, the bus's now (`FAILED_APPROACHES.md`, "A commit phase that goes slot by slot"). A
  reaction may set a slot at the same instant; `Core::wake` wakes it there. It then sets the bus's end of the next run
  to the earlier of the head after the wake-ups and `t`; at `Bus::new` the end is `Instant::MAX`, so a run that no
  `Core::wake` set up ends at the first slot an access moves. It tests the wake-ups' stores, in the record, against
  the translated code itself (`Code::faulted` tests only with connections, `code.rs:154-156`), and keeps what it
  translated otherwise, where `Core::bus_mut` forgets it (`lib.rs:150-156`).
- **The test** "now before `t`, the core not stopped": at or past `t`, or stopped, `run_until` returns; a stopped core
  runs nothing and wakes no model, as today (`cortex-m/src/lib.rs:201-203`): the chip's time is the core's.
- **`Translator::run`** gets a budget to the core clock's first edge at or after the end, as for `t` today
  (`cortex-m/src/lib.rs:208-212`): instructions that start before the head run, the first that starts at or after it
  doesn't. A sleeping core spends its run to the head and stays asleep.
- **The agenda** is the bus's, beside the chip's state ([views.md](../memory-access/views.md)): its shape comes from
  `Chip::MODELS`, a const list beside `TARGETS`, one `Model` each, its target by base and its wake-up function; its
  slots are an `Option<Instant>` each ("Agenda keys as a bare (Instant, u64) with a sentinel"; the slot-set report
  measures the sentinel against it), in a tournament tree allocated once by `Bus::new` ("Interest decided by a scan
  per deadline"). Setting a slot walks its leaf to the root; the head is the root.
- **The handle** is the view: a callback's, a reaction's, and a wake-up's view holds its target's model's slot, its
  index a constant of the leaf and of the connection (`memory.rs:1208-1245`, `:576-586`), which `View::wake_at` sets.
  A model merges its own timers ("Same-instant order of a model's own timers"). A view with no slot, of a target with
  no model or of `View::of`, keeps nothing, and a debug build panics there; `View::with_wake` gives a model's unit
  test a view whose slot is the test's.
- **The access at `a`** of a target whose model has a slot, that has connections, or that consumes one, a watched
  leaf, first tests whether a slot was set before the run's end since the end was set (`Agenda::moved`), one load;
  only then, in a cold path, it compares the head with `a`: a head at or before `a`, a slot moved during the run, makes
  the bus wake every model due at or before `a` first, not only the callback's own. So no instant is computed where
  the target reads none ("An access's instant the optimizer can't drop"). So an instruction's later accesses at its instant see a wake-up an earlier
  one moved there (`LDM`, `STM`, a split access). The wake-ups' stores go to the record, and the answer is the
  record's, which the code test reads.
- **The check** sits in the same leaves, after the callback and the delivery, picked by the compiler as `Pick` picks
  a wired leaf (`memory.rs:1323-1341`): a slot moved before the run's end, or a change committed to a consumer with no
  target, the core (`memory.rs:1197`), sets the bus's end flag, and the leaf takes it into the answer's end bit.
  `Bus::ENDS_RUNS` is false for a chip with no model and no connection into the core, every leaf as today: the
  comparison and the check compile out. After a callback, a debug build checks that it set its model's slot after its
  own instant (`wake-not-before-now`), in the leaf, not in `View::wake_at`: a floor kept in the view made the release
  build compute every access's instant once the callback went out of line, 127 host instructions per register write
  against 55 ([Decisions](#decisions), 20).
- **The early end.** The access completes, and so does its instruction, its other accesses included at the same
  instant, the instruction's start ([instant.md](../memory-access/instant.md)); the block leaves by `Resume`, and the
  engine enters the instruction's cold copy after the same access, with the budget the block left with: compiled at
  the copy's first use, kept by the instruction's pc and key word and its block's cycles and max until a flush. The
  copy leaves by `Ended`, and the engine ends the run: `Progress::cycles` counts through that instruction. `CortexM` runs on from that boundary,
  entering the block's stepping version by the boundaries' table or compiling a block there
  ([stepping-version.md](../exceptions/stepping-version.md)). A slot moved later ends nothing; the run ends at the
  old head, and `Core::wake` finds nothing due.
- **The fault paths** lose the answer: a callback's `Err` drops it at the leaf's `?` (`memory.rs:1426`). The bus's end
  flag outlives it, and the context gains a word `ended`, which `execute` clears at each entry. Each arm sets the word
  from the flag: a single transfer's bus fault, in `Faults::<C>::REACTED`'s call (`native.rs:684`, `:794`); a split
  access (`native.rs:536-575`), where `code::read` and `code::write` carry the end beside `changed`, from the answer on
  `Ok` and from the flag on `Err`, and the alignment fault after the transfers (`:586`) with them. A fully refused
  access made no transfer and ended nothing. `Engine::ended`'s `Fault` arm (`lib.rs:825`), cold, in Rust, gives the
  fault to the ISA and then ends the run where the word is set: the run ends at the exception's entry. On a chip with
  connections or models, `Faults::<C>::REACTED` also tests the bus's record against the translated code, where a
  reaction or a wake-up of the faulting access stored (`Code::faulted`); on a chip with models and no connections,
  whose accesses don't empty the record, the record may be an earlier operation's, which costs at most a change of
  the code that wasn't needed, at a fault.
- **Two routes reach an instruction's end,** `patch_exit` for changed code and the end bit, and both stay: a patch is
  freed by the flush its change makes, where an end flushes nothing and a stop writes no code; the bit can't take
  changed code on the 59 benchmarks' chips without changing their code. An access that does both leaves by `Resume`,
  its copy by `Ended`, and the next run's key check flushes.
- **The core's clock** is an input of the core, so a change of it during a run ends the run at the boundary after its
  access, and the next run switches the clock there (`cortex-m/src/lib.rs:204-207`), from the new clock's first edge
  at or after that boundary.
- **At a return**, every model due at or before the core's now has woken, and none after it: the chip as the core's
  next instruction sees it. `CortexM::drive` changes values there, after the models due at the core's now and before
  its accesses at it.

**Why the loop can't spin.** Legacy's loop spun where a step at `s` was visible at `s` while the core's accesses at
`s` came first: the run's end was `s` and the core could not pass it (`FAILED_APPROACHES.md`, "A transfer step made
visible at its own instant"); and its split runs broke where a run up to `end` didn't execute at `end` ("The core's
accesses before the instant's hardware actions"). Here a run starts only after `Core::wake` has woken every model due
at or before the core's now, so the head lies after it and the budget holds at least one cycle: each turn runs an
instruction, or a sleeping core spends time to the head. A split changes nothing, since every turn wakes first, at
the same instants. What remains is a model that keeps itself due, which the rule `wake-moves-on` forbids; a loop of
same-instant wake-ups through reactions that never settles is a model's bug, as in
[signals.md](signals.md#how-it-works).

### The timed filters
A consumer of a clock holds an `Edges` per subscription, beside its `Input<Clock>`, and puts the earliest instant of
its subscriptions and its other timers into its slot. "At edge `n`" is `Edges::at(n)`, the `n`-th edge after the
start; "every `k` edges" is `Edges::every(k, t)`, or `at` of the next multiple where the model knows its count. Its
reaction to a change of the clock calls `Edges::change` and sets its slot again. The count across a change at `c`:
the old clock's edges at or before `c`, then the new clock's after `c`, on its own grid, as `sigbench`'s switch rule
counts ([sigbench-competitors.md](sigbench-competitors.md#time-and-clocks), "a switch": 30 ticks at 48 MHz to 100,
75 at 120 MHz after). `Edges` keeps the next edge's number on its clock, so an instant is one `Clock::edge`, a
multiply; a change costs one `edges_through` and one `first_at_or_after`, the divisions done once per change
(`FAILED_APPROACHES.md`, "A u128 division per clock conversion"), and keeps the count at the change, not the clock
at a later read ("A lazy value converted at read time with the current clock"). `Edges::count(t)` takes a `t` at or
after the last change, which a debug assertion checks. Two changes at one instant, an A-B-A bounce, count A's edges
to the instant once (`FAILED_APPROACHES.md`, "A rule with two users changes in both"). `Clock::edges_before` has no
user here either: `Edges` and the bench rule count the edges at or before an instant ([Decisions](#decisions), 9).

What the kernels' bench models ([sigbench-competitors.md](sigbench-competitors.md#behavior-the-models-share)) take
from it, built in feature 7:

| Kernel | Timed event | Built from |
|---|---|---|
| K1 wraps | an update every (`ARR`+1)(`PSC`+1) ticks | `Edges::every`, the slot |
| K2 matches, `CMPOK` | a match at `CCR`; `CMPOK` at the third tick of the slow source after the write | `Edges::at`; a compare write that moves the slot earlier ends the run |
| K4 conversions | a code 3 721 cycles after a start; a start at `TIM0`'s update | `Edges::at`; `Pulses` into a reaction that sets the slot |
| K5 chain, captures | `TIM1` started by `TIM0`'s update; its match and update; `TIM2`'s capture per edge | `Pulses` and `Level` reactions; `Edges::at` |
| K6 switch | `CLK`'s switch at `TIM3`'s update; the timers and the core on the new clock | `Pulses` into `CLK`; `Edges::change`; the core's run ended |

### Invariants not enforced by types
- **`wake-not-before-now`:** an operation at `t` sets a slot at or after `t`. No type carries it: an instant is a
  value. Exit: a wake-up before an earlier delivery breaks `changes-in-order` ([signals.md](signals.md)); nothing
  checks it on the access's path in a release build ([views.md](../memory-access/views.md): a panic there costs every
  access a frame); a debug build checks a callback's and a reaction's in the leaf and the delivery, after the
  operation. Tests: the toy chips keep it; a callback that sets its slot at its own instant panics in a debug build.
- **`stage-stays`** (feature 7, the human's decision of 2026-12-15): nothing runs on the code stack between a run's
  exit at an access that ended it inside a block and the cold copy's entry after that access, so the stage open at the
  access stays in the code stack's words below the context's base, and the copy reads it there. Why it holds: the exit
  stub switches rsp to the host stack before any push; `Engine::resume` and the copy's compile run on the host stack;
  the entry stub pushes on the host stack before `mov rsp, rdi`; and the stage lies in the red zone below the base,
  which no signal handler of the process writes. No type carries it. Exit: a stage word changed between the exit and
  the entry, a wrong register of an `LDM` after a resume. Sites: a comment `// invariant-not-enforced: stage-stays`
  at the block's end path and at the copy's entry (`sim` exec/block.rs). Tests: sim-engine's general.rs, an `LDM`
  whose first load ends the run, equal to the same `LDM` on a plain device.
- **`wake-moves-on`:** a wake-up at `w` sets its own slot after `w`, or empties it. No type carries it. Exit: a debug
  assertion in `Bus::wake`, cold, after each wake-up; in a release build, `Core::wake` wakes the model at `w` again, a
  hang at one instant, the same on every run, which the test's watchdog finds. Tests: the toy chips, in debug builds.
- **`wakes-are-local`:** a wake-up changes only its model, as `reactions-are-local` asks of a reaction
  ([signals.md](signals.md)), so the list's order of one instant's wake-ups changes no result. Tests: the list
  swapped.
- **`wake-has-a-slot`:** only a view that holds a slot is told to wake. Exit: a debug assertion in `View::wake_at`.
- **`count-after-change`:** `Edges::count(t)` takes a `t` at or after the last change, since `Edges` keeps no count
  from before it ([Decisions](#decisions), 17). No type carries it: an instant is a value. Exit: a debug assertion in
  `Edges::count`; in a release build, the count of an earlier `t` saturates to the count at the change. Tests:
  `filters.rs`, a count before the change panics in a debug build.
- **`copy-has-the-access`:** a cold copy has an entry after each access of its instruction, numbered as the block's
  accesses are, since both are the same instruction's code from the same emitter. Exit: an `expect` in the engine's
  resume. Tests: the toy chips' `LDM`, `STM`, `POP {pc}`, and the split runs.
- **`copy-of-an-access`:** the engine compiles a copy only after an access of its instruction ended the run, so the
  copy's instruction is one the plan writes, not one it resolves. Its bytes are read at the copy's first use; a store
  that changed them breaks it (see [Risks](#risks)). Exit: an `expect` in `write_copy`; where the new bytes fetch
  past their region, the copy's fetch faults as a block's would. Tests: `coded.rs`, a store that patches itself into
  the first halfword of a 32-bit encoding at the end of its window.

## Public API
The drafts, word for word, are in [agenda-api.md](agenda-api.md#public-api):
- [`sim::signal::Edges`](agenda-api.md#simsignaledges), `crates/sim/src/signal.rs`: `new`, `count`, `at`, `every`,
  and `change`, and [`sim::signal`'s module text](agenda-api.md#simsignals-module-text) (`signal.rs:6-7`), the
  wake-up among a producer's operations and one sentence on `Edges`;
- [`CortexM::run_until`'s text](agenda-api.md#cortexmrun_until), `crates/sim-model-cortex-m/src/lib.rs:195-199`, with
  its example of a model that wakes;
- [`Progress::cycles`](agenda-api.md#progresscycles) and [`CoreState::Running`](agenda-api.md#corestaterunning),
  `crates/sim/src/budget.rs:20-24`, `:31`, and [`Translator::run`](agenda-api.md#translatorrun),
  `crates/sim-engine/src/lib.rs:392-396`: a run an access ended spends less than its budget and ends `Running`;
- the sentence of [run-interface.md](../exceptions/run-interface.md) (`:101-102`) on what a `Running` run spent,
  with a dated note ([its draft](agenda-api.md#run-interfacemd)).

## Crate interfaces
Temporary crate interfaces until the public API for building machines; their drafts are in
[agenda-api.md](agenda-api.md#crate-interfaces):
- `Model`, `Chip::MODELS`, `View::wake`, `View::wake_at`, `View::with_wake`, `Bus::ENDS_RUNS`, `Bus::head`,
  `Bus::wake`, `Bus::end_run_at`, and `Bus::take_end`, `crates/sim/src/memory.rs` and `memory/view.rs`;
  `Change::ends_run`; compile-time checks of the models' bases beside `All::<C>::WIRING` (`memory.rs:999`);
- `Core::wake`, `crates/sim-engine/src/lib.rs`, and `Engine::ended` ending the run at `ExitReason::Ended` and at a
  `Fault` with the context's `ended` set; the engine's resume at `ExitReason::Resume`, which compiles a copy at its
  first use and enters it;
- `ExitReason::Ended`, `ExitReason::Resume`, `Resume`, `EndTo`, `Layout::ends_runs`, `Layout::resume`, and
  `Translate::translate_copy`, `crates/sim/src/exec/block.rs:284-310`, `:425-440`; the result bits `SLOW_ENDED` beside
  `SLOW_FAULT`, `EndAt`, `BlockOut::ends_runs`, `BlockOut::end_at`, `BlockOut::entry`, `BlockOut::entries`,
  `BlockOut::exit_ended`, and the copy's part of the Armv8-M emitter;
- the text of `sim-engine`'s crate rustdoc (`lib.rs:12-24`), which names the ways a run returns.

## Tests that decide done
Toy models of toy chips, in `crates/sim/tests/unit/agenda.rs` and `crates/sim-model-cortex-m/tests/unit/agenda.rs`
unless named, each with an exact reference of its own, as `clock_input.rs` has:
- **A wake-up at its exact instant:** a model armed by a store wakes once, at the store's instant plus its delay, an
  instant off the core's grid (a 48 MHz edge under a 160 MHz core): its `wake` gets that instant, the bus's now is it,
  and the core's first read at or after it sees the wake-up's store, the reads before it the bytes before. A sleeping
  core (`WFI`) runs to the head, the model wakes, and the core sleeps on. A model's unit test through
  `View::with_wake` sees the instant its callback sets.
- **Runs split anywhere give the same observations:** firmware that polls and rearms two models, one on `Edges` of a
  constant 48 MHz clock, the other by picoseconds, run by one `run_until` and by one `run_until` per instant of a grid of every core cycle and of
  every 7 ps: each access's instant and value, each wake-up's instant, the final bytes, and the cycles are the same
  (`FAILED_APPROACHES.md`, "Timer catch-up inside a JIT slow path"; "A retired-instruction position too coarse").
- **A callback moving the head earlier ends the run at the right boundary:** a store moves a slot to `s`, for `s` at
  the store's own instant, one ps after it, on the next boundary's instant, and past three boundaries: no instruction
  that starts at or after `s` runs before the wake-up, every one that starts before it does, in a block and in its
  stepping version; an `STM` whose first word moves the slot to its own instant makes its other callbacks after the
  wake-up. A callback never sets its model's slot at or before its own instant ([Decisions](#decisions), the human's
  after the fold), so the cases at the store's own instant move the slot through a reaction: the store sets a line,
  whose consumer's reaction sets its slot at the store's instant; an `LDR pc`, a `POP {pc}`, and a `TBB` whose load moves the slot leave at the loaded pc; a store that moves
  a slot later or not before the end ends no run (the engine's `stats().entries`).
- **The fault paths end the run:** a callback that moves the slot and returns `Err`, on a single transfer and on a
  split access's second transfer, and an alignment fault after a split's transfers: the run ends at the exception's
  entry, and a later run with no end isn't ended by the word.
- **A clock change during a run:** in `clock_input.rs`, the change by the `STR`'s callback switches the core at the
  boundary after that `STR` ([Tests that change](#tests-that-change)). With K6's shape, the clock block's clock into
  the core and a timer, switched by the timer's update at `c`: the timer's `Edges` counts the old clock's edges at or
  before `c` and the new one's after it; the core's run ended before its first instruction at or after `c`, and its
  next instruction starts at the new clock's first edge at or after its now after the wake-up.
- **The order at one instant:** the core's read at `s` sees the bytes of the wake-up at `s`, and its read at the
  boundary before `s` the bytes before; two models due at `s`, one of whose wake-ups changes the other's input, give
  the same inputs, changes, and bytes with the list swapped, and the reaction runs after both wake-ups; a reaction
  that sets a slot at its own instant wakes its model at that instant, before the core runs on. `sigbench`'s
  hand-worked "a switch", "a bus timer's update under `SWF`", and "a full capture FIFO" on toy models give their
  table's values.
- **`wake-moves-on`:** a wake-up that sets its own slot at its instant panics in a debug build.
- **Every `k` edges against an exact reference** (`crates/sim/tests/unit/filters.rs`): `Edges::at`, `every`, and
  `count` against a `u128` reference, for 32.768 kHz, 48 MHz, 120 MHz, 160 MHz, and a divided clock, anchors 0 and
  1 ps, starts on an edge and between edges; changes at an edge of the old clock, of the new, of both, between them,
  two at one instant and back (A-B-A), and near `Instant::MAX`; `sigbench`'s hand-worked "a switch" and "a divider".
- **No allocation** (`allocations.rs` of `sim` and of `sim-model-cortex-m`): wake-ups, slot moves, `Edges::change`,
  and runs ended early, warmed, then 1 000 of each, count 0.
- **Code that a callback or a wake-up changes** (`crates/sim-model-cortex-m/tests/unit/coded.rs`, a chip of models
  alone): a wake-up between runs that patches a loop; each answer of one store form and one load form, which patch
  code, end the run, both, or neither, split or not, or refuse; a copy that skips a load of the pc from an unaligned
  address; a copy whose own bytes its access changed. Each leaf's answers (`crates/sim/src/memory/watched.rs`).
- **Compile tests** (`crates/sim/tests/compile/fail/`): `model_of_no_target.rs`, `models_of_one_target.rs`, and
  `too_many_models.rs`.
- **The 59 benchmarks** run as today: `Bus::ENDS_RUNS` false for their chips, and the listing check of the spike.
- The oracle tests pass unedited.

### Tests that change
Drafted by the author uncommitted, taken over by the lead, agreed by the human:
- `crates/sim-model-cortex-m/tests/unit/clock_input.rs:1-6`, the module's text, and `:327-345`,
  `a_clock_changed_during_a_run_reaches_the_core_at_its_next_run`: the run ends at the boundary after the `STR` at
  cycle 4, not at cycle 20, and the next run is on the slow clock from its first edge at or after that boundary; its
  name follows. Feature 4 pinned this until feature 5 ([signals.md](signals.md#the-line-to-feature-5)).
- Beside it: the list of cases in `crates/sim/tests/compile/main.rs:5-19`, and the `mod` lines of the new files.
- What the crate interfaces add to the tests' fixtures: `Layout`'s `ends_runs` and `resume` in the test layouts of
  `crates/sim/src/exec/block.rs` and `crates/sim-isa-armv8m/src/translate/tests.rs`; `ExitReason::Ended` and `Resume`
  in `block.rs`'s list of exit reasons, the word after them 10; the context's size, 65 872 bytes with the `Resume`
  after the table, in `crates/sim-engine/src/native.rs`'s test of the table's offset, which stays 256.

## Speed
- **The 59 benchmarks** have no model and no connection into the core: `Bus::ENDS_RUNS` is false, their leaves are
  today's, the emitter writes no copy, and `run_until` makes one run, with one comparison of an empty head per call.
  **Target:** the windows within 2 %, the generated code identical; a miss is a design finding. **Measured**
  ([spikes/agenda-end-bit.md](spikes/agenda-end-bit.md)): the generated code identical, every block of the 59; the
  windows +0.5 % at most, all 59 together +0.1 %.
- **A chip with a slot:** CoreMark's and membench's plain windows (`system`, `arrays`, `code`) within 2 %; a callback
  of a target with a slot at most 20 host instructions more than today, one of a target with none unchanged
  ([Decisions](#decisions), 19). The verdict on speed is feature 7's, `sigbench` against the competitors. **Measured:**
  CoreMark +1.7 %, `membench-system` +1.8 %, `membench-arrays` +0.4 %, `membench-code` +1.1 %, their windows +1.9 %
  at most; a callback +13 to +18 host instructions on `membench-registers`' windows, which rise +12 to +18 %.
- **Callgrind instructions on toy chips**, estimated in the design and measured
  ([agenda-report.md](agenda-report.md)): a slot set through a callback, estimated 15 to 40, measured 111 with 6
  models and 204 with 64 (the tree's walk 131 and 227 in the `Option` form, 97 and 163 with a sentinel, a scan 98 and
  591; [Decisions](#decisions), 4, 25, 26); a wake-up, estimated about 100, measured 68 beside the model's work and
  its delivery; a run ended early, estimated 500 to 600, measured 718: the end's path out of the block, the copy's
  entry and exit, and a loop's turn; `Edges::at`, estimated 10 to 20, measured about 50, and `Edges::change`,
  estimated about 150, measured about 220 at 48 MHz.
- **A reaction per change against a slot update.** `FAILED_APPROACHES.md`'s +32.7 % ("Waking a noted input's model
  for every change") is legacy's machinery's. Toy chips of the kernels' connections (K4's `TIM0` update into the
  converter; K5's `TIM0` into `TIM1` into `TIM2`'s capture; K6's `TIM3` into the clock block into two timers and the
  core), each built as R, the work in the reaction, and as S, a reaction that records the change and sets its slot to
  the change's instant, the work at the wake-up; callgrind per change, scaled by each kernel's events per call
  ([sigbench-competitors-report.md](sigbench-competitors-report.md#feature-2b): 117, 96, 4). The human decides.

## Risks
- `memory/view.rs:187-198`: `View` grows by the slot's place, built in every callback's leaf (`memory.rs:1239-1245`,
  `:1366-1383`, `:1422-1443`); for a target whose model has none it is a constant, which must fold as the region's
  length does, or `membench-registers` pays for it. The spike measures with it.
- `native.rs:682-690`, `:792-806`: the report joins the answer's `Some` arm; a load's arm goes to `read_changed`
  (`:698-709`), which tests `code.touched` first; an answer that ends a run and changed no bytes must not take a
  fresh key.
- `emitter.rs:196-208`: with `ends_runs`, every access has a path to the engine in its cold path, which grows the
  code a little; its copy comes at its first end, compiled from the instruction's bytes then. A store that changes its
  own instruction's bytes and ends the run in one access is copied from the new bytes, which may fault its fetch or
  panic at `copy-of-an-access`; no firmware the milestone knows does both.
- An access of an exception's frame, in its entry or its return block, has no copy: an end from it is noticed at the
  run's old end, not at the exception's boundary. Frames go to RAM, which runs no callback.
- `cortex-m/src/lib.rs:208-212`: the budget ends at the first edge at or after the end; an end at `Instant::MAX` or
  past the clock's last edge saturates as `first_at_or_after` does.
- `cortex-m/src/lib.rs:229-234`: `CortexM::drive` reaches the bus through `Core::bus_mut`, which forgets every
  translation; the loop must reach it through `Core::wake` alone.
- `time.rs:344-361`: `edges_through` divides in `u128` where the denominator isn't 1; `Edges::count` divides per call,
  which K1's time reads may make often; feature 7 measures it on the kernel.
- `signal.rs:198-214`: `Input::take` assumes changes in instant order; the wake-ups at an instant come before the
  accesses at it, an access's own wake-ups before its callback, and the core's now never runs back.
- The stepping version: its first stop in a block costs 9 455 to 29 960 host instructions
  ([stepping-version.md](../exceptions/stepping-version.md#risks)); a kernel whose runs end early in many blocks pays
  it once per block.
- An access with no callback, to bytes a wake-up stores, made by the same instruction at the same instant after a
  callback moved a slot to that instant, sees the bytes from before that wake-up: only a callback compares the head.

## Mechanisms added, each with what it replaces
- The agenda: the slots, their tree, the run's end, the head's comparison and the check on the callback path; nothing
  of sim did this.
- `Model` and `Chip::MODELS`; the slot in the view; `Bus::wake`, `Bus::head`, `Bus::end_run_at`, and `Bus::take_end`;
  `Core::wake`.
- The early end: the result bit, the cold copy, `ExitReason::Ended`, and the context's `ended`, which replace, for the
  core's clock, feature 4's switch at the next run.
- The loop in `CortexM::run_until`, which replaces its single run.
- `Edges`, the count of a clock's edges across its changes; no model counts today.
The author adds the wake-up and the slot's set, hot paths, with their tests to the list of
[Runtime hygiene](../../architecture/coding-guidelines.md#runtime-hygiene).

## What it deletes
`run_until`'s single run and its sentence "A change made during a run reaches the core at its next run"
(`cortex-m/src/lib.rs:199`, `:208-213`); the expectation of `clock_input.rs:327-345`; the line of
[clocks.md](clocks.md#how-a-clock-is-exact) that moves `edges_before` to feature 5, which names its next user instead.

## Decisions
The human's, 2026-12-13, on the drafted note: every choice of the former list for the human as recommended.
1. **The loop's owner** is `CortexM::run_until`, the chip's part in `Bus::wake` and `Core::wake`. Why: only the core's
   run needs the head; a machine type generic over a core trait waits for several cores (`A-several-cores`).
2. **The handle:** the agenda in the bus, its slot in each operation's view (`View::wake_at`). Why: no target's
   functions change.
3. **`Chip::MODELS`**, a `Model` by its target's base and its wake-up. Why: the concept's list beside `TARGETS`; a
   field of `Target` leaves models with no target or two out.
4. **A tournament tree** keeps the minimum, reported against a scan at 6 and 64 slots; a cheaper scan at 64 comes
   back here. Why: a scan is linear in the U585's models.
5. **The core's accesses at `t` before the wake-ups at `t`**, a callback catching its model up. Why: "A transfer step
   made visible at its own instant". Replaced (2026-12-13, on the design read) by 15.
6. **A change committed to the core ends the run**, with no code of the chip's author. Why: the core as a model with
   a slot needs each chip's author to write its reaction.
7. **One instant's wake-ups are one operation**, their changes delivered together. Why: the list's order changes no
   result.
8. **`Edges` in `sim::signal`, held by the model.** Why: subscriptions held by the framework change `Connect` and
   loop per change.
9. **`Clock::edges_before` stays design.** Why: no user here or in the kernels, which count at or before an instant
   ([its draft](agenda-api.md#clockedges_before-not-built)).
10. **A run an access ended returns early**, `Progress::cycles` less than the budget. Why: the engine knows no agenda.
11. **The reaction against the slot update is measured here on toy chips**, and in feature 7 on the bench models. Why:
    feature 7 would otherwise build its models before the choice.
12. **A stopped core's chip stands still.** Why: models running on would need the bus's now past the core's.
13. **The public texts** of [agenda-api.md](agenda-api.md#public-api), word for word. Why: they are the contract.
    Since 2026-12-13, on the design read, with 16's texts.

The human's, 2026-12-13, on the design read:

14. **The spike measures only the result bit**, the end in the access's answer and a bit of the helper's result, and
    passes with `coremark`'s and membench's memory-only windows on a chip with a slot within 2 % as well. Why: a test
    after each access instruction is "A per-access occupancy check for a rare condition".
15. **Wake-ups before accesses at one instant:** a run ends before the first instruction that starts at or after the
    head, the due models wake, then the core runs on; before any callback at `a`, the bus wakes every model due at or
    before `a`. Why: `sigbench`'s rule "a model event at t is visible to an access at t", which the C model and the
    competitors' checksums follow, and its cases "a switch", "a bus timer's update under `SWF`", and "a full capture
    FIFO" need it; [the loop can't spin](#how-it-works).
16. **The public texts that become false are drafted:** `CoreState::Running`, `Translator::run`, `sim::signal`'s
    module text, and run-interface.md's sentence. Why: each states how a run ends or what a producer's operations are.
17. **`Edges::count(t)` takes `t` at or after the last change**, with a debug assertion. Why: `Edges` keeps no count
    from before its last change.

The human's, 2026-12-14, on the spike's miss ([spikes/agenda-end-bit.md](spikes/agenda-end-bit.md)), and the lead's
answers the same day:

18. **Lazy cold copies:** an instruction's cold copy is compiled at its first use, as the stepping version is at its
    first stop; an ended access leaves to Rust, which compiles the copy once and enters it; no copy is compiled
    eagerly. Why: eager copies raised CoreMark's compile 57 % and its window 8.8 %, and a block no end falls into pays
    nothing, as the exceptions milestone decided for the deadline.
19. **The callback path's target is a budget, in place of the 2 % there:** at most 20 host instructions per callback
    more than today on a target that has a slot, one on a target with no slot unchanged; the verdict on speed is
    feature 7's, `sigbench` against the competitors. Why: a register write of `membench-registers-writes` is 76 host
    instructions of its window, so 2 % is less than one load, test, and branch.
20. **The debug check of a callback's slot stays in the leaf, after the callback**, not in `View::wake_at`. Why: a
    floor kept in the view made the release build compute every access's instant, 127 host instructions per register
    write against 55.
21. **`Bus`'s `PartialEq` leaves out the run's end and its flag**, run state, not chip state. Why: runs split anywhere
    leave equal buses, whose last runs ended at other instants.
22. **`Edges`'s agreed text keeps its first paragraph**, and the lint on its length is expected with that reason.
    Why: the human agreed the text word for word.
23. **Tests of a callback that moves a slot to its own instant move it through a reaction.** Why: a callback never
    sets its model's slot at or before its own instant (the human, after the design read's fold).
24. **Reactions stay; a model is not woken by slot alone on each change** (the human, 2026-12-14). Why: on toy chips
    of the kernels' shapes the slot-only update costs more per change than the reaction, +390 on K4, +473 on K5, and
    +665 on K6 host instructions ([agenda-report.md](agenda-report.md)); `FAILED_APPROACHES.md`'s +32.7 % was legacy's
    machinery, not this one.
25. **The slots stay `Option<Instant>`** (the human, 2026-12-14). Why: a slot is read per wake-up, not per access, so
    the sentinel's saving (97/163 against 131/227 host instructions per tree update at 6/64 models) is small, and
    `FAILED_APPROACHES.md` says not to retry the sentinel.
26. **Setting a slot at 111 host instructions with 6 models and 204 with 64 is accepted** (the human, 2026-12-14).
    Why: it is paid per set, not per access; feature 7 judges it on the kernels.
27. **A copy of an instruction whose own bytes its access changed stays a recorded risk** (the human, 2026-12-14),
    `copy-of-an-access` and [Risks](#risks). Why: no firmware the milestone knows both changes its own instruction and
    ends the run in one access; the copy's fetch fault is tested.
28. **`Bus`'s `PartialEq` as worded in Decision 21** (the human, 2026-12-14). Why: the run's end and its flag are run
    state, not chip state, and runs split anywhere must compare equal.
29. **`clock_input.rs`'s switch test keeps exact values** (the human, 2026-12-14): the instant the run to 125 000 ps
    reaches and the cycles, 125 000 ps and cycle 10, the first boundary at or after it on the slow segment, in place of
    a bound. Why: a test is never weakened; the exact assertion is restored.

## Changes after the design read
1. The spike measures only the result bit (Decision 14).
2. Wake-ups before accesses, the wake before a callback, and why the loop can't spin (Decision 15); concept.md follows.
3. The public texts that become false, drafted word for word (Decision 16).
4. `Edges::count`'s domain (Decision 17).
5. Instructions that load the pc leave by `Ended` at the loaded pc; the toy test has them.
6. The fault paths: the bus's end flag, the context's `ended` cleared in `execute`, every arm named; a test of them.
7. The end's encoding in the full `Packed`, the size assertion kept; the spike's report names it.
8. The two routes to an instruction's end both stay, with the reason.
9. The slots are `Option<Instant>`, measured against the sentinel.
10. `Core::wake(now, t)` sets the end to the earlier of the head and `t`; the end at `Bus::new` is `Instant::MAX`.
11. K6's test states the instant each switch asserts.
12. `View::with_wake`, a test view that holds a slot; `View::wake_at` on a view with no slot.
13. The diagram and its prose in one unit; the stale `#for-the-human` anchors and a leftover sentence removed.

The human's, 2026-12-13, after the design read's fold:
- A model never sets a wake-up at or before the instant of the callback it runs; it does that work in the callback, and
  the leaf asserts it in debug builds, after the callback ([Decisions](#decisions), 20). Why: only a callback compares the head, so a plain access later in the
  same instruction would otherwise read the bytes from before that wake-up; a model merges its own timers.
- The end at `Bus::new` is `Instant::MAX`; a run ended by an access that then faults ends at the exception's entry; an
  access that changes code and ends the run leaves by `Ended`, and the next run's key check discards the stale code; at
  a return, the models due at the core's now have woken, so `CortexM::drive` comes after them. Why: as the note argues
  each.
- The public texts of [agenda-api.md](agenda-api.md), word for word.
