# The agenda and timed events

Crates: `sim`, `sim-engine`, `sim-arch-armv8m`, `sim-model-cortex-m`
Read first: [signals](signals.md), [the translator](translator.md)

A model of a chip wakes at an instant it computes, and the core runs between the wake-ups. Each chip has one agenda, one
slot per model, which holds the model's next wake-up, and one per [master](masters.md) beside the core, such as a DMA,
whose wake-up makes transfers on the bus. The core's run ends before the first instruction that starts at or after the
agenda's head; the due models wake at their exact instants, and the core runs on, so a model's event at `t` is visible
to the core's accesses at `t`. During a run, only an access that runs a model's callback can move a slot or change an
input of the core, since plain bytes run no model code: the check whether the run's end moved earlier sits on that path
alone, and the run then ends at the instruction boundary after the access. A chip with no model, no master, and no
connection into the core compiles every check of its targets' accesses out.

```text
 CortexM::run_until(t)
   │
   ▼
 ┌► TrackedBus::wake(now, t): each model due at or before now wakes, at its instant ──► waves at it,
 │    │                       and after an instant's models its masters, with their transfers
 │    │ the run's end: the earliest of the head after it, the first edge that a line has ahead, and t
 │    ▼
 │  stopped, or now at or past t? ──yes──► return
 │    │ no
 │    ▼
 │  Translator::run(Budget to the end) ──► access at a ──► a slot moved? the bus wakes the models and masters
 │    │                                       │             due at or before a first
 │    │                                       ▼
 │    │                          callback, reactions: a slot before the end, a range set, or a core input changed
 │    │                                       │ the answer's end bit
 │    │                                       ▼
 │    │                          the instruction completes in its cold copy; Ended at the boundary after it
 └────┘
```

- `sim::memory` holds the agenda in the bus, `Model` and `Chip::MODELS`, `Master`, `Step`, and `Chip::MASTERS`, the slot
  in each operation's `View`, and the bus's wake-ups, run's end, and end flag.
- `sim::signal::Edges` counts a clock input's rises across its changes, for a model that wakes at edge `n` or every `k`
  edges.
- `sim::exec` holds the end's contract between the architecture and the engine: `SLOW_ENDED`, `EndTo`, `Resume`,
  `ExitReason::Resume`, `ExitReason::Ended`, and `Translate::translate_copy`.
- `sim-arch-armv8m` writes each access's path to the end and the cold copies.
- `sim-engine` compiles and enters the cold copies (`copies.rs`), ends the run, and wakes the models and the masters
  between runs (`TrackedBus::wake`).
- `sim-model-cortex-m` runs the loop: `CortexM::run_until`.

## Concepts
- **Model** (`Model`): an entry of `Chip::MODELS`, a const list beside `Chip::TARGETS`: the bases of its targets
  (`Model::at`), one or more, or a name where it has none (`Model::named`), and its wake-up function. The targets of
  one model share its slot and its outputs, so the list has a model of several also where it never wakes. A model merges
  its own timers into its one slot and handles everything due when it wakes.
- **Master** (`Master`): an entry of `Chip::MASTERS`, a model whose wake-up issues transfers on the chip's bus
  ([masters](masters.md)). A target has one model or one master.
- **Slot**: the instant of the next wake-up of a model or a master, an `Option<Instant>`, empty at `Bus::new` and when
  its wake-up starts.
- **Agenda**: the slots of one chip, the models' and then the masters', in a tournament tree allocated once by
  `Bus::new`, each a number, its picoseconds, the last instant's for an empty one; the **head** is its root, the
  earliest slot (`Bus::head`).
- **The run's end**: the instant the engine's budget ends at, which `Bus::end_run_at` sets; `Instant::MAX` at
  `Bus::new`. An operation that sets a slot before it, sets a range of an interceptor, or changes an input of the core,
  ends the run.
- **Watched leaf**: the bus's leaf of a target that has a model or a master, has connections, or consumes one, on a
  chip whose accesses may end a run (`Bus::ENDS_RUNS`); every other target keeps the plain leaf.
- **Cold copy**: an instruction's code again, with an entry after each of its accesses and exits that leave for the
  engine at the instruction's end; the engine enters it where an access of that instruction ended the run inside a
  block, or asked for the engine.
- **The core's own registers** (`Translate::OWN`): the registers that the architecture answers from its state, for
  Armv8-M those of the System Control Space. No target holds one. A store there that changes what the core takes next,
  or that moves the core's own next event, **asks for the engine**: the run goes on at the boundary after the
  instruction, where the engine asks `Translate::execution` ([interrupts](interrupts.md#the-cores-own-registers)).
- **Timed filter**: a consumer's subscription to a clock it consumes, at edge `n` (`Edges::at`) or every `k` edges
  (`Edges::every`), kept in its slot.

## How it works
### The run loop
`CortexM::run_until(t)` returns at once for a stopped core: the chip's time is the core's, so a stopped core's chip
stands still. Otherwise it loops:
1. `TrackedBus::wake(now, t)` wakes every model due at or before the core's now (`Bus::wake`), in the order of their
   instants. The models due at one instant are one operation: each wakes in the list's order, its slot emptied first,
   with the view of its first target's bytes; then the bus delivers along the connections from all of them, in waves,
   at that instant ([signals](signals.md#the-delivery-in-waves)). A reaction may set a slot at that same instant, and
   the loop wakes its model there. After an instant's models wake the masters due at it, with their transfers
   ([masters](masters.md)). The bus hands the stores of each round of an instant's models, and of each step of a master,
   a call or a transfer with its reactions, one hull each, to `TrackedBus::wake` on their own (`Bus::wake_each`), which
   tests each against the translated code (`Code::stored`). Where one lies in it, the bus's code takes a fresh key; the
   translations stay otherwise, also between two transfers on both sides of them, where `TrackedBus::bus_mut` forgets
   them. Then it sets the run's end to the earlier of the head and `t`, or to one instruction on while the cache holds
   code of a lazy transfer's output ([code in an output](interceptors.md#code-in-an-output)). The hand-over of the
   lines follows, and the first edge that a line has ahead bounds the end too
   ([interrupt lines](interrupts.md#interrupt-lines)).
2. Where the core stopped in the last run, the loop returns `t`; at or past `t`, it returns the core's now. Before
   either return it catches the interceptors up ([the catch-ups](interceptors.md#the-catch-ups)).
3. The core reads its clock input; another clock starts a segment ([signals](signals.md#the-cores-clock)).
4. Where a wake-up or a line's edge is due before `t`, the loop asks whether the core sleeps (`Core::asleep`), and the
   wake-ups beside a sleeping one run without a run each ([a sleeping core](#a-sleeping-core)), which moves the end.
5. `Translator::run` gets a budget to the core clock's first edge at or after the end: instructions that start
   before the head run, the first that starts at or after it doesn't. A sleeping core spends the budget, and wakes at
   the start of a later run where the architecture answers so (`Translate::execution`). A run that an
   access ended returns early: `Progress::cycles` counts through that access's instruction, and the state is
   `CoreState::Running`. So does a run that reaches the core's own next event. A run that stopped the core goes to
   step 1 as every other, so the wake-ups through the stop's instant run before the return.

**The core's own next event.** An architecture may have an event of its own in the core's cycles, such as the wrap of
`SysTick`, which counts them (`Translate::event`). It isn't in the agenda, which holds instants of the chip. The engine
bounds the run's budget by it at the run's start and wherever it asks `Translate::execution`, so no instruction of a run
starts at or after it, and tells the architecture the cycles of each run at its end (`Translate::spent`), which then
sees the event. The loop goes on with the next run.

**Why the loop can't spin.** A run starts only after every model and every master due at or before the core's now has
woken, so the head lies after the now, and the core's own next event lies at least one cycle after the run's start, as
`Translate::event` promises, so the budget holds at least one cycle: each turn runs an instruction, or a sleeping core
spends time to the budget's end. A wake-up at `w` sets its own slot after `w` or empties it (`wake-moves-on`), so no
model or master keeps itself due, and what a master's transfers and outputs make due at the instant again ends too
(`steps-end`, [masters](masters.md#invariants-not-enforced-by-types)). A run that a fetch from a lazy transfer's output
cuts short before its first instruction spends nothing; the wake-ups after it bring the bytes up to that instant, past
which nothing more is due there, so the instruction runs within the turns that follow. Runs split anywhere make the same
observations, since every turn wakes first, at the same instants.

At a return, every model and every master due at or before the core's now has woken and none after it: the chip as the
core's next instruction sees it. A stop is no exception: its now is the edge after the stopping instruction.
`CortexM::drive` changes values there, after the models due at the core's now and before the core's accesses at it.

### A sleeping core
```text
 a wake-up or a line's edge due before `t`? ──no──► run to `t`
        │ yes
 Core::asleep? ──no──► run to the earlier of the two
        │ yes
 a rise of the core's clock at or after the bound? ──no──► run to the earlier of the two
        │ yes
        ▼
 the wake-ups due next ──► did they change an input of the core? ──no──► again, up to the bound
        ▲                                 │ yes: to the end of its instant          │
        └─────────────────────────────────┼─────────────────────────────────────────┘
                                          ▼
                           one run spends the time to the instant reached
```

A sleeping core makes no access and changes only by an input or by its own next event. So `TrackedBus::wake_asleep`
wakes one instant after another, with no run between them, up to the **bound**: the earliest of `t`, the first edge that
a line has ahead, and the edge of the core's own next event, which `Core::asleep` answers. It stops after the first
instant whose deliveries changed an input of the core; what else is due at that instant wakes too. Then one run spends
the time to there.
- **Exact because** the loop makes the same wake-ups at the same instants in the same order as with a run per wake-up,
  and the core looks at its inputs at the first edge at or after the change, as it does there. Tests: the random chips
  of `sim-model-cortex-m`'s `tests/unit/random_sleeps.rs`, in one run and in slices.
- **A line's edge ahead bounds the sleep** since no wake-up delivers it: the hand-over before the next run notes it.
- **Where the clock ends before the bound, one run per wake-up.** The core's now stays at the clock's last rise while
  the chip's time goes on. With later wake-ups already made, a clock that one of them starts would count from that
  rise, not from its change. Tests:
  `a_clock_that_starts_after_one_that_ended_beside_a_sleep_counts_from_its_change`.
- **What says that an input changed:** the commit of a wave notes a change of an input whose consumer has no target
  (`commit_wave`), and every way passes it on by value: a model's round, a call of a master, and a master's transfer,
  beside its answer (`finished`), since a refused transfer answers with no change. So a transfer that raises a line and
  is then refused wakes the core at the same cycle at every slicing.
- **The architecture decides whether the core sleeps**, not a flag of the loop's: the hand-over of the lines may have
  pended an interrupt, or the last run `SysTick`'s. The loop asks before the run, and the run asks again at its start
  with nothing in between, so `Translate::execution` asked twice answers the same and changes nothing.
- **Only where a wake-up or a line's edge is due before `t`.** Else one run spends the time, and a machine where
  nothing wakes pays nothing. Beside a busy master, a running core pays one question more per wake-up.
- **The run's end** is the instant reached, as `TrackedBus::wake` sets it to the head.

### The check on the callback path
A callback's, a reaction's, and a wake-up's `View` holds its model's slot, the model's index a constant of the leaf
and of the connection; `View::wake_at` sets it, and walks from its leaf of the tree to the first node that keeps its
value, or to the root: no node over that one can change. A view with no slot, of a
target with no model and no master or of `View::of`, keeps nothing (`wake-has-a-slot`). `View::with_wake` gives a
model's unit test a view whose slot is the test's own.

Setting a slot before the run's end sets the agenda's `moved` flag, and so does setting a range of an interceptor
(`View::intercept`), since the generated code's limits follow the ranges only where a run starts
([access site](access-site.md#the-limits-of-a-chip-that-lists-an-interceptor)). A watched leaf first tests that flag, one
load:
- **Clear:** no slot lies before the end, so none is due at the access's instant, which lies before it. The callback
  runs. Where the target has connections, the leaf then tests whether the callback set one of their outputs, and calls
  the delivery, out of its line, only there (`ending_wired`), also where the callback refused. After it, the leaf takes
  the flag again, which the callback may have set, into the bus's end flag and into the answer's end bit. The leaf
  computes no instant where the target reads none.
- **Set:** the general path, out of the leaf's line, compares the head with the access's instant `a`; a head at or
  before `a` makes the bus wake every model and master due at or before `a` first, not only the callback's own. So an
  instruction's later accesses at its instant (`LDM`, `STM`, a split access) see a wake-up an earlier access moved
  there. Then the callback and the delivery run. The run ends where they leave the flag set, or where a wake-up's
  or a reaction's change reached an input of the core. The wake-ups' stores join the record, and the answer is a
  recorded change ([signals](signals.md)).

**The quick path.** The engine's helpers make an access of a watched target that backs no bytes in the function of its
route (`read_quick_watched`, `write_quick_watched`), with the tests of a clear flag. Where the callback set no output,
no slot before the end, and no range of an interceptor, nothing remains to do, and the value is the answer. Where it set
one, the access has made its transfer and leaves its delivery: the answer is `General::Delivery`, with which a cold
function of the engine calls `Bus::deliver_quick`, the delivery, the end, and the answer. A slot before the end, or for
a read a count without its constants, leaves the whole access to the general path, with nothing done ([the frameless
helper](route.md#the-frameless-helper)). A target that backs bytes takes the watched leaf.

`Bus::ENDS_RUNS` holds where the chip has a model or a master (`Bus::WAKES`) or a connection reaches the core. Where
it doesn't, every leaf is the plain one, and the engine's helpers of a target don't test the end bit. The architecture
writes the path to the end, and the engine the copies, where `Bus::ENDS_RUNS` holds or the architecture has registers
of its own (`Layout::ends_runs`), so with Armv8-M on every chip.

### The early end
- **The answer's end bit.** `Change` is a `Packed` of 2 048 values: the record's two halves and, past them, the bit that
  says the access ended the run (`Change::ends_run`), so `Result<Option<Change>, BusFault>` stays one `u16`, its `None`
  and `Err` the niches 2 048 and 2 049. An access that ended the run and changed no bytes answers a recorded change of
  an empty record.
- **The helper's result.** Where the answer ends the run, the slow helper returns `SLOW_ENDED`, the fault's bit and the
  next higher one, so the code's one test of the fault's bit takes both, and its cold path tells them apart.
- **Out of the block.** The access completes, and so does its instruction, its other accesses at the same instant, the
  instruction's start. The block's path leaves by `ExitReason::Resume`: the access's value and its site (the key word,
  the access's number, the block's cycles before the instruction and its max, `Resume::site_of`) go to the context's
  `Resume`, the stage open at the access stays in the code stack (`stage-stays`), and the PC is the instruction's.
- **The cold copy.** The engine looks the copy up by the instruction's PC, its key word, its block's cycles before it,
  and the block's max (`copies.rs`). It compiles it at its first use (`Translate::translate_copy`) and keeps it until a
  flush; the engine reserves the table's room up front, one entry per arena line, and a copy whose entries don't fit
  flushes the arena first. The engine enters the copy at the entry after the same access, with the budget the block left
  with; the entry puts the access's value back. Where a later access of the instruction ends the run too, it goes on in
  the copy (`EndTo::Label`).
- **The copy's exits** leave by `ExitReason::Ended` at the next PC, built as the changed-code exit is
  ([exits](translator.md#exits-and-chaining)). An instruction that loads the PC (`LDR pc`, `POP {pc}`, `LDM {..pc}`,
  `TBB`, `TBH`) ends its block; its copy ends by `Ended` at the loaded PC, so its boundary is the branch's target.
- **The run's end, or an ask.** A store to one of the core's own registers that makes an exception due, or that moves
  the core's own next event, takes the same way: `Translate::write_own` answers `Some(true)`, and the helper returns
  `SLOW_ENDED`. At an `Ended` exit the engine takes the bus's end flag (`Bus::take_end`), which every operation that
  ends a run sets. Set, the run ends. Clear, a store asked: the engine bounds the budget by `Translate::event` and asks
  `Translate::execution`, and the run goes on there while its budget holds.
- **On from the boundary.** `CortexM` runs on from the boundary the copy left at: the next run enters the block's
  stepping version there, by the boundaries' table, or compiles a block there.

Two routes reach an instruction's end, and both stay: `patch_exit` for a store into translated code, and the end bit.
A patch is undone by the flush its change makes, where an end flushes nothing and a stop writes no code; the end bit
can't take changed code on a chip without models and masters without changing its code. An access that does both
leaves by `Resume`, its copy by `Ended`, and the next run's key check flushes.

A slot moved later ends nothing: the run ends at the old head, and `TrackedBus::wake` finds nothing due.

### An access that faults
A callback's `Err` drops the answer at the leaf's `?`, so the end travels beside it. The bus's end flag outlives the
answer (`Bus::take_end`), and the engine's context has a word `ended`, which each entry clears:
- a single transfer's bus fault sets `ended` from the flag in its fault path;
- a split access carries the end beside the change in each transfer's flags (`code::ENDED`), from the answer on `Ok`
  and from the flag on `Err`, and the alignment fault after the transfers keeps it;
- a fully refused access made no transfer and ended nothing.

`Engine::ended` hands a `Fault` exit to the architecture and then ends the run where the fault path set `ended`: the
run ends at the exception's entry. On a chip with connections, models, or masters, the fault path also tests the bus's
record against the translated code (`Code::faulted`), where a reaction or a wake-up of the faulting access stored.

### The timed filters
A consumer of a clock holds an `Edges` per subscription beside its `Input<Digital>`, and puts the earliest instant of
its subscriptions and its other timers into its slot. `Edges::new(signal, start)` counts the rises whose instants lie
after `start`: none of a level, and as many as it has of a signal that ends. "At edge `n`" is `Edges::at(n)`, the
`n`-th edge after the start; "every `k` edges" is `Edges::every(k, t)`, the first edge after `t` whose number is a
multiple of `k`. `Edges::count(t)` is the edges at or before `t`, an instant or an access's, which it answers from the
core's cycle ([a count at an access](signals.md#a-count-at-an-access)).

Its reaction to a change of the clock calls `Edges::change` and sets its slot again. The count across a change at `c`
keeps the old clock's edges at or before `c`, then counts the new clock's after `c`, on its own grid: a timer on a
switched clock counts the old clock's edges up to the switch and the new one's after it. A jump of the level at the
switch is no edge ([signals](signals.md#edge-inputs-and-clock-inputs)). `Edges` keeps the signal's rises, for a
periodic signal a clock and their count, for a word a bit per rise, and how many lie at or before the last change, so
an instant is one `Clock::edge`, a multiplication; a change computes the rises and two counts of them, its divisions
once per change. It keeps the count at the change, never the clock to convert at a later read. Two changes at one
instant, a bounce from A to B and back, count A's edges to that instant once. Every conversion is `sim::time`'s.

## Guarantees
- A model's wake-up runs at its exact instant, before every access of the core at that instant and after every one
  before it, and so do a master's wake-up and its transfers, after the models' wake-ups at that instant; the accesses
  that the starting instruction makes after a start at its own instant are the exception ([limits](#limits)).
- A run stops before the first instruction that starts at or after the agenda's head, or at the boundary after an
  instruction whose access moved the head before the run's end, set a range of an interceptor, or changed an input of the
  core.
- At the return of a run, whether it ended at its deadline or by a stop of the core, every wake-up due at or before the
  core's now has run, and none after it.
- Where runs split changes no access's instant or value, no wake-up's instant, no byte, and no cycle count.
- Wake-ups, a master's transfers, slot moves, `Edges::change`, and runs ended early allocate nothing once warm.
- On a chip with no model, no master, and no connection into the core no access of a target ends a run or tests for an
  end. Its generated code has the cold path to the end all the same with an architecture that has registers of its
  own.

## Invariants not enforced by types
- **`wake-not-before-now`** (`sim` memory.rs, `after_callback` and the delivery's reactions): an operation at `t` sets
  its model's slot at or after `t`, a callback of a model's target after `t`, and one of a master's target at or after
  `t`. No type carries it: an instant is a value. A model's callback never sets its slot at or before its own instant:
  it does that work in the callback, since only a callback compares the head, and a plain access later in the same
  instruction would read the bytes from before that wake-up. A master's callback can't issue transfers, so it may
  start the master at its instant. Exit: none in a release build, since a check on the access's path costs every
  access; a debug build checks after each callback, in the leaf, and after each reaction. Tests:
  `a_callback_that_sets_its_slot_at_its_instant_panics`,
  `a_reaction_that_sets_its_slot_at_its_instant_wakes_its_model_there`,
  `a_model_s_callback_that_sets_its_slot_at_its_instant_panics_beside_masters`,
  `a_master_s_callback_that_sets_its_slot_before_its_instant_panics`, `a_write_starts_its_master_at_its_own_instant`.
- **`wake-moves-on`** (`sim` memory.rs, `wake_model`; memory/master.rs, `called`): a wake-up at `w` sets its own
  slot after `w`, or empties it; so does each call of a master's `wake` and `answer` that changes its slot. A slot
  that a callback or a reaction set at `w` while the master ran is no breach: it stays, and wakes the master again
  after its `None`. No type carries it. Exit: a debug assertion after each wake-up and each call; in a release build
  the loop wakes the model at `w` again, a hang at one instant, the same on every run, which the test's watchdog
  finds. Tests: `a_wake_up_that_sets_its_own_slot_at_its_instant_panics`,
  `a_wake_of_a_master_that_sets_its_own_slot_at_its_instant_panics`,
  `an_answer_that_sets_its_own_slot_at_its_instant_panics`,
  `a_slot_set_at_the_instant_while_the_master_ran_wakes_it_again`,
  `an_output_set_in_wake_that_arms_its_own_master_wakes_it_again`,
  `an_output_set_in_answer_that_arms_its_own_master_wakes_it_again`.
- **`wakes-are-local`**: a wake-up changes only its model, as `reactions-are-local` asks of a reaction
  ([signals](signals.md#invariants-not-enforced-by-types)), so the list's order of one instant's wake-ups changes no
  result. A master changes another model only through a transfer or an output; a direct change would bypass its
  delivery and the record. The order of the masters' list decides between them, for effects made so. No type carries
  it: a wake-up gets the whole state, as a target's functions do. Exit: a breach makes that instant's results depend
  on the list's order. Tests: `the_wake_ups_of_one_instant_are_one_operation_in_either_order`.
- **`wake-has-a-slot`** (`sim` memory/view.rs, `View::wake_at`): only an operation whose view holds a slot calls it. No
  type carries it: every operation gets a `View`. Exit: a debug assertion; a release build drops the wake-up. Tests:
  `a_view_that_holds_no_slot_told_to_wake_panics`.
- **`count-after-change`** (`sim` signal.rs, `Edges::count`): `Edges::count(t)` takes a `t` at or after the last
  change, since `Edges` keeps no count from before it. No type carries it: an instant is a value. Exit: a debug
  assertion, on both paths; in a release build the count of an earlier instant saturates to the count at the change,
  and an earlier access's by the constants is wrong. An access before the last change would break `changes-in-order`
  first ([signals](signals.md#invariants-not-enforced-by-types)). Tests: `a_count_before_the_last_change_panics`,
  `a_count_at_an_access_before_the_last_change_panics`, `a_count_one_to_one_before_the_last_change_panics`,
  `a_count_by_a_ratio_before_the_last_change_panics`.
- **`stage-stays`** (`sim` exec/block.rs, the block's path to the copy and the copy's entry): nothing runs on the code
  stack between a run's exit at an access that ended it inside a block and the cold copy's entry after that access,
  so the stage open at the access stays in the code stack's words below the context's base, and the copy reads it
  there. It holds because the exit stub moves rsp to the host stack before any push, the engine's resume and the
  copy's compile run on the host stack, the entry stub pushes on the host stack before it moves rsp to the context's
  base, and the stage lies below the base, where no signal handler of the process writes. No type carries it. Exit: a
  stage word changed between the exit and the entry, a wrong register of an `LDM` after a resume. Tests:
  `an_ldm_whose_first_load_ends_the_run_keeps_its_staged_word` (`sim-engine`).
- **`copy-has-the-access`** (`sim-engine` lib.rs, `Engine::resume`): a cold copy has an entry after each access of
  its instruction, numbered as the block's accesses are, since both are the same instruction's code from the same
  emitter. No type carries it: the entries are offsets the emitter records. Exit: an `expect` in the resume. Tests:
  the toy chips' `STM`, `LDR pc`, `POP {pc}`, and `TBB` in `sim-model-cortex-m`'s `tests/unit/agenda.rs`, and
  `runs_split_anywhere_give_the_same_observations`.
- **`copy-of-an-access`** (`sim-arch-armv8m` translate/mod.rs, `write_copy`): the engine compiles a copy only after an
  access of its instruction ended the run, so the copy's instruction is one the plan writes, not one it resolves. No
  type carries it: the engine compiles the copy from the bytes at the PC at its first use. Exit: an `expect` in
  `write_copy`; where the new bytes fetch past their region, the copy's fetch faults as a block's would. Tests:
  `a_copy_whose_own_bytes_its_access_changed_fetches_them_anew`.

## Limits
- A stopped core's chip stands still: a call of `CortexM::run_until` on it wakes nothing and takes no line, and a slot
  that host code's drive sets at the halt waits for the first run after the resume. On hardware only the core stands: in
  Debug state it stops executing instructions and services no interrupt [DDI0553 rB.z §B13.5 p.337], while the GPDMA's
  channels go on by default [RM0456 r7 §17.5 p.731], and each timer goes on or stops by its `DBG_TIMx_STOP` [RM0456 r7
  §54.3.34 p.2181].
- A store that changes its own instruction's bytes and ends the run in one access gets a copy of the new bytes, which
  may fault its fetch or break `copy-of-an-access`. No known firmware does both.
- An access of an exception's frame, in its entry or its return block, has no copy: an end from it takes effect at the
  run's old end, not at the exception's boundary. Frames go to RAM, which runs no callback. Where a stack pointer lies
  in the registers of a peripheral whose access starts a lazy master's transfer ([interceptors](interceptors.md)), a
  frame may start it. An access of the same run that takes the helper, such as an unaligned load or store in a small
  range, then comes after the lazy units due, as on hardware, and before the eager ones, which wake after the run.
- An access with no callback, to bytes a wake-up stores, made by the same instruction at the same instant after a
  callback moved a slot to that instant, sees the bytes from before that wake-up: only a callback compares the head. For
  a model those are its own bytes; for a master that the callback started, any byte it writes, such as the word after a
  register whose read starts a DMA, both read by one `LDM`. The next instruction sees them.
- A run ended inside a block costs the path out of the block, the copy's entry and exit, and a turn of the loop; the
  next run starts at a boundary inside the block, which compiles the block's stepping version at its first stop
  there.
- On a chip with models or masters and no connections, only a quick access of a watched target that backs no bytes
  empties the record, so a fault's code test elsewhere may read an earlier operation's record: at worst a change of the
  code that wasn't needed, at a fault.
- The core's loop wakes every model: one core per chip, and no machine type over several cores.
- A slot set to the last instant, 2^64 - 1 ps or 213 days, is an empty one: `View::wake` answers none for it, and its
  model never wakes. A sum past the range, such as an instant and a long delay, saturates there. No run gets there.

## Decisions
- One agenda per chip, one slot per model and per master, in the bus. Why: no allocation and no scan per run, and an
  operation reaches its slot through the view it gets, so no target's functions change.
- `Chip::MODELS`, a list of models by their targets' bases or their name, and their wake-up, beside `TARGETS`. Why: a
  field of `Target` would leave out models with no target or with two. The compiler checks that each base is a
  target's, that a target and a name are one model's, and that a model has one or the other, since each leads to one
  slot.
- A callback of a master's target may set the master's slot at its own instant, a model's may not. Why: a DMA acts at
  the instant of the write that starts it, as hardware reacts within the cycle.
- The assertion on 512 models has one of its own beside it for the sum of models and masters. Why: a chip of too many
  models keeps its message.
- A run that ends by a stop of the core first wakes every model and master due through the stop's instant. Why: on
  hardware a DMA or a timer doesn't stop because the core meets a breakpoint, so what was due up to the halt has
  happened.
- A call on a core that stopped before does nothing. Why: the chip's time is the core's, and one short rule holds.
- The wake-ups beside a sleeping core run with no run of the core each. Why: firmware sleeps while a DMA works, and the
  end of a run and the start of the next cost about 435 host instructions.
- The loop asks whether the core sleeps before a run, not after each. Why: asked after every run, the kernels of
  `irqbench`, where nothing else wakes, paid up to 4.5 %.
- A refused transfer's change of an input of the core travels beside its answer. Why: the refusal carries no change,
  and the core would sleep through the line in one run and wake by it in slices.
- The loop's owner is `CortexM::run_until`, the chip's part in `Bus::wake` and `TrackedBus::wake`. Why: only the
  core's run needs the head; a machine type over a core trait waits for several cores.
- A tournament tree keeps the minimum, in place of a scan over the slots. Why: a scan is linear in the models, and a
  chip has many.
- A node of the tree is a number, the last instant's for an empty slot, and a walk ends at the first node that keeps
  its value; `View::wake`, `View::wake_at`, and `Bus::head` keep their `Option<Instant>`. Why: a walk of `Option`s to
  the root cost 230 to 245 host instructions more for each unit of a DMA paced by request lines, and no run reaches
  the instant that stands for none. The dead end of a sentinel (FAILED_APPROACHES.md, "Agenda keys as a bare
  `(Instant, u64)` with a sentinel") was a queue of pairs, not a tree of minima.
- The wake-ups at `t` come before the core's accesses at `t`, and a callback at `a` first wakes every model due at or
  before `a`. Why: a model event at `t` is visible to an access at `t`, as the benchmarks' bench models specify; the
  core's accesses first made a run spin where a step at `s` was visible at `s` (FAILED_APPROACHES.md, "A transfer step
  made visible at its own instant").
- One instant's wake-ups are one operation, their changes delivered together. Why: the list's order changes no
  result.
- A change committed to an input of the core ends the run, with no code of the chip's author. Why: the core is a
  model like every other, and a reaction per chip would be each author's to write.
- The end travels in the access's answer, a bit of `Change`, and in the helper's result. Why: the leaf's path where
  nothing ended keeps its code; a rare condition goes into the route's answer at no cost on the hit
  (FAILED_APPROACHES.md, "A per-access occupancy check for a rare condition").
- Cold copies compiled lazily, at their first use, not with every block. Why: eager copies raised CoreMark's compile
  57 % and its window 8.8 %; a block no end falls into pays nothing, as the engine compiles the stepping version at its
  first stop.
- The stage stays in the code stack across the resume (`stage-stays`), not saved to the context and restored. Why:
  nothing runs on the code stack between the exit and the copy's entry, so a save copies words that don't change.
- The debug check of a callback's slot sits in the leaf, after the callback, not in `View::wake_at`. Why: a floor kept
  in the view made the release build compute every access's instant, 127 host instructions per register write against
  55.
- A watched leaf only for a target with a model or a master, with connections, or that consumes one. Why: a callback
  of any other target costs what it costs on a chip without the agenda.
- Reactions stay; a change doesn't only update the consumer's slot for work at its wake-up. Why: on chips of the
  benchmarks' shapes the slot-only update cost 390 to 665 host instructions more per change than the reaction.
- `Edges` lives in `sim::signal`, held by the model. Why: subscriptions held by the framework would change `Consumer`
  and loop per change.
- A run an access ended returns early, with `Progress::cycles` less than its budget. Why: the engine knows no agenda.
- `Bus`'s `PartialEq` leaves out the run's end and its flags. Why: they belong to the run, not to the chip, and runs
  split anywhere leave equal buses whose last runs ended at other instants.
