# Feature 6a: watches in the bus

Status: design note, rewritten for the human's decision of 2026-12-28 that a lazy master's registers are a watched
range; its design read is next. Milestone: [dma](README.md). Builds on [feature 5d](stop-wakes.md). [Feature
6b](watches-engine.md) builds on it: the engine's side. Concept: [watches](concept.md#watches). Every `file:line` is at
f0624321d; `memory.rs` is `crates/sim/src/memory.rs`, `master.rs` is `crates/sim/src/memory/master.rs`. **[M]** marks
what the prototype measured or ran ([its results](spikes/watches/results.txt)), **[E]** an estimate, **[U]** what nobody
verified. Costs are host instructions under callgrind.

## Goal
A lazy transfer leaves its units undone until something looks. A **watch** is a range whose accesses first run a
**catch-up**, which moves every unit due by then: the transfer's plain bytes, and its master's own registers. So
whatever looks sees the bytes that an eager transfer would have left at that instant. This feature gives the bus the
watches and every catch-up that the bus itself can make: for other masters, reactions, callbacks, wake-ups, and host
code. The core's accesses in translated code are [6b's](watches-engine.md). Done when:
- the toy chips pass, which have no core, no engine, and no generated code: each cell of [the
  enumeration](#the-enumeration), and the seeded chips, equal with the transfer lazy and eager in every byte, every
  value read, every line, and the instant of every access;
- on a chip with no lazy master no stored cycle, no trace, and no generated code changes, since every test is behind a
  constant, and the windows of `./x bench` stay within [6b's bound](watches-engine.md#goal), too;
- with a lazy master listed that starts nothing, `dmabench`'s ten eager kernels and its mix stay within [6b's
  bound](watches-engine.md#goal), which holds both features' cost, measured by a patch that isn't committed;
- `./x gate` passes.

Out: the engine, fetches, and the turn to eager, which are 6b's; the transfer's description, `Progress`, the bulk move,
and `BenchDma`'s lazy form, which are feature 7's.

**This feature's user** is a test master in the tests of `sim`: a copier of words, lazy or eager by a field of its
state, one unit every few cycles, with a second, eager channel.

## The design in short
```text
 a lazy master's start ──► View::watch ──► the bus's table of watches, or a refusal: the transfer runs eagerly
                                                │ while one stands
 something acts at the instant s ──► catch-up ──► the mover moves the units due ──► the act, as if the units had been
                                     as far as the turn says                        moved at their instants
 its end ──► View::release
```

- **Refuse what can't be exact.** A watch lies only where no function of the chip can see its bytes, but for a flash's
  write callback. Every other transfer runs eagerly, which is always right.
- **One rule says how far a catch-up goes:** the turn, how far the wake-ups of an instant are.
- **One mechanism:** an access to a watched range catches up first. A range is a transfer's output or input, or the
  whole target of a master that has a lazy transfer. So no register needs a rule of its own, and the model's author
  names nothing.
- **While no watch stands,** a chip with a lazy master pays the test of one byte: at the start of a run of wake-ups,
  after each master's own wake-up, and at the start of a delivery.

## How it works
### Setting and releasing
- **The bus holds the watches,** in a table that is allocated only where the chip has a lazy master. A transfer's
  watches are its output's and its inputs', set together or not at all, and dropped together at its end.
- **An output lies in a bare target alone, an input in a bare one or in a flash.** Two constants of the chip per target
  say so, new and private to `sim::memory`, computed by the compiler from the shape's `RANGES`, `MODELS.of_target`
  (`memory.rs:1322`), and `WIRING` (`:1262`). The leaf's constants don't: `WATCHED` (`:1968`) leaves out callbacks, and
  `WIRED` (`:1951`) says only that a target produces a signal.
- **`All::<C>::BARE: [bool; MAX_TARGETS]`:** no function of the chip gets a view of the target's bytes. It has no
  callback, no model, no master, and no connection to it.
- **`All::<C>::SOURCE: [bool; MAX_TARGETS]`:** the bare targets, and those whose only functions are write callbacks, as
  a flash's, which refuses a write or programs the bytes. Reading such a target runs none of its functions, so nothing
  sees whether a unit is read at its instant or later. Its conditions, beside a write callback:

| Condition | Why |
|---|---|
| no read callback | a unit's read would run it, at the unit's instant |
| no model, no master | its wake-up gets a view of the bytes, and may change them with no write |
| no connection to it | the reaction gets a view of the bytes, at another target's instant; the constant sees the connection, also where the reaction does nothing |
| no connection from it | its writes then deliver nothing and end no run, so its leaf is never a watched one, and the core's write has one place for the catch-up |

- **A set is refused** where the output isn't wholly in one target of `BARE`, or an input isn't wholly in one of
  `SOURCE`: a range that spans two targets, one that lies partly or wholly in any other target, one past the backed
  bytes. Also where a range overlaps a standing watch and either is an output, past the table's 64, and on a view that
  isn't a lazy master's, whose watches nobody would catch up. `Bus::new` fills the table's list of targets from the two
  constants.
- **A refused set** answers `None` and sets nothing, no watch of the transfer's other ranges either. The master then
  runs the whole transfer eagerly, from its first unit.
- **An output counts as stored** when it is set, and again when it is released: it goes to the function that takes each
  store of a wake-up (`Bus::wake_each`, `memory.rs:3100`), so 6b's code tracking discards what was translated from it
  before the transfer, and during its last run.
- **Watches change between runs,** or inside an access that ends its run. The store that starts a transfer sets the
  master's slot at its own instant and so ends the run ([a start](masters.md#a-start-at-the-writes-instant)); the
  wake-up sets the watches; the next run begins with them. An end is a wake-up, too.

### A lazy master's own registers
**While a master has a lazy transfer, its whole target is watched,** both ways, by the framework: the window of its
registers. Nobody sets it, names it, or calls for it.
- **It is a range of its own kind.** No unit goes there, it has no place in the region, and it is met by a read and by a
  write. What a set is tested against doesn't apply: `BARE` and `SOURCE`, the overlaps, and the 64.
- **It stands with the master's watches:** from the set of its first lazy transfer to the release of its last. The table
  holds each lazy master's target from `Bus::new` on, and the range counts while any watch of that master stands. So
  there is no count to keep, and several transfers of one master have one such range. Two lazy masters have one each.
- **It is met like the others.** The lazy master is caught up by the turn's rule, then the access goes on as it would:
  the callback answers from the state. For the core that is `Bus::meet` ([6b](watches-engine.md#the-helper)); for
  another master's transfer, the catch-up that every transfer has.
- **What needs no test:** an access to any other peripheral, since the bus's paths of a target get none; and host code,
  for which `Bus::wake` has caught up already.

### The catch-up
The framework calls the lazy master's **mover** with the chip's state, the region of the chip's bytes, the master's
standing watches, each with the place of its range in the region, and an instant. It moves every unit of the master due
at or before the instant. In this feature the mover is the test's; in feature 7 the framework's, which asks the model's
`done` and moves by the transfer's transform. The call keeps its shape.
- **It sets no output and no slot,** so it ends no run. What firmware can see besides the bytes (flags, lines, the half,
  the end) stays in the master's wake-ups.
- **The instant may lie before the last one's,** by up to 1 ps: then nothing is due.
- **A watch stands whole until its transfer ends.** A hit on bytes already moved finds nothing due and lands.
- **A catch-up by the turn's rule is right at any time,** also where nothing looks, since nobody can tell that it ran.
  So where something is about to act, the bus catches every lazy master up, and doesn't work out which one it is about,
  nor whether it meets a watch.

**What the lazy master must keep to,** each an [invariant](#invariants):
- **A stopped transfer moves nothing more.** A callback or a reaction that stops or changes a transfer leaves a state in
  which the mover moves nothing of it. The watches still stand, until the wake-up that the stop sets at its instant
  drops them, and that wake-up catches up first.
- **Nothing is due at a set.** The units due at or before the set's instant are done before it.
- **An end has its unit's place.** A master with several channels does the end of a lazy transfer where the transfer's
  last unit would go in its order at that instant, not before its other channels.
- **A register's value comes from the state.** A read callback of a lazy master answers a count, an address, or a status
  from what its state says, never from the access's instant: before it runs, the bus has moved every unit that an eager
  run would have moved, and no other, since the target is watched. A count computed from the instant is one unit ahead
  where another master listed before the lazy one reads it at a unit's instant: 44 of 1 500 toy chips differ **[M]**.

### Who acts, and how far a catch-up goes
At one instant the models wake first, then the masters in the list's order, then the core
([agenda](../../architecture/agenda.md#masters)). So something that acts while the wake-ups of `s` run must not see a
unit that an eager run would move after it. **While a watch stands the bus keeps the turn:** the latest instant at which
something woke or an access came, and the last slot that woke at it, or that all have. A catch-up for something at `s`
goes:
- **through `s`** where the lazy master has had its turn at `s`: a slot at or past its own has woken at `s`, or an
  access of the core or of host code came at `s`, which comes after every wake-up of `s`;
- **up to before `s`,** 1 ps less, else.

An access marks the turn before anything that may look runs: so a master that the core's store starts at `s`, listed
before the lazy one, sees the lazy unit of `s`. While a watch stands four places do it, each off the quick path or
behind a test that it makes today:

| The place | What may look |
|---|---|
| `watched_general` (`memory.rs:2757`), where a slot lies before the run's end | the wake-ups that it makes |
| `ending` (`:2664`), where the access ends the run | the wake-ups after the run |
| `delivering` (`:2650`), where the callback set an output | the reactions |
| `write_plain` (`:2546`), for a flash | its write callback |

**The quick path stays as it is.** An earlier form of this note sent every access of a target with a model to the
general path while a watch stood, by a second bit beside `Agenda::moved` (`crates/sim/src/memory/agenda.rs:92`). The
human didn't take it ([decisions](#decisions)): `Agenda` keeps its one `bool`, and no peripheral but the lazy master's
gets dearer under a watch.

| Who acts | Where the catch-up is | How far |
|---|---|---|
| the lazy master's own wake-up | before it: `wake` (`master.rs:210`) | through `s` |
| a master's transfer, whatever it reaches: a watched range, a lazy master's registers, a flash | before its leaf: `made` (`master.rs:284`); the leaves pay nothing for it | the turn |
| the write callback of a flash, run by the core or host code | before it: `write_plain` (`:2546`) | the turn |
| the reactions of a delivery | before the first: `waves` (`:1657`) | the turn |
| host code after `Bus::wake(t)`, whatever it does | in it, after the wake-ups (`:3083`); `wake_each`, which the run loop calls, makes none | through `t` |
| a core's access of a watched range: a transfer's bytes, or a lazy master's registers | `Bus::meet`, which [6b's helper](watches-engine.md#the-helper) calls before the access, off its quick path | through `s` |
| a transfer of the same master | as every master's, but the order at `s` is the master's own | [conflicts](#transfers-in-conflict) |

- **No other function looks.** A `View` reaches the bytes of its own target alone, and a watch lies in no target with a
  read callback, a model, a master, or a connection to it. A model's wake-up reaches a lazy master only by an output,
  whose reaction is a delivery's.
- **Before a flash's write callback** the catch-up is for the bytes beside the written ones, which the callback may
  change. A write into the watched input itself meets the watch as every write does.
- **Two lazy masters** each have their own watches and their own place in the turn.

**Host code** acts between runs, at the core's now, or at the last `Bus::wake`'s instant. There every unit due has
moved, so it may use:
- `Bus::view`, `fetch`, `==`, and a clone;
- `Bus::view_mut` (`:3155`), whose bytes a later unit reads or overwrites as in an eager run;
- `Bus::state` and `Bus::state_mut` (`:3040`): a lazy master's registers are what the state says; what a change of them
  means is the master's contract, as for a callback;
- `Bus::read`, `Bus::write`, and `Bus::drive` (`:3046`).

At a later instant `Bus::wake` comes first. Without it a read of plain bytes misses the later wake-ups, as today, and
the later lazy units; and an access that runs a callback takes its instant for complete.

### Transfers in conflict
Two transfers of one master conflict where, at an instant at which both move a unit, their order can be told. The order
is the master's own, which a catch-up can't keep. **Both then run eagerly,** from the instant at which the second
starts: the master makes its own standing one eager, and sets no watch for the second. No firmware of the study has such
a pair. An eager transfer conflicts with a lazy one of its master where:

| The eager transfer | Why |
|---|---|
| writes what the lazy one reads or writes, or reads what it writes | the unit's bytes |
| writes into the flash that the lazy one reads, anywhere in it | the write callback may change any of the target's bytes |
| reads or writes the master's own target: its count, a stop, a start | it runs the master's own callback between two units: see below |
| writes into a target whose callback or connection stops, starts, or changes a lazy transfer of the master | the same, by another way |

- **The watch over the registers doesn't replace the third row.** A master is caught up through `s` before its own
  wake-up at `s`. Where its order puts the eager channel's unit first, the lazy unit of `s` has moved already when that
  unit reads the count or writes the stop. Without the rule 126 cells of the enumeration differ, and 1 630 of 8 000 of
  [own.rs](spikes/watches/own.rs)'s chips; with it none **[M]**.
- **The master finds it.** It knows its eager transfers' ranges, and what its own callbacks and reactions do. In this
  feature that is the test's master, which knows its chip. In feature 7 the framework follows each start's ranges
  through the route, and so finds the first three by itself.
- **Nothing else would catch it:** the bus refuses only overlapping watches, and an eager transfer has none.
- **Transfers of two masters** need no such rule: the turn knows both masters' order. Where the second one's range
  overlaps a watch, the bus refuses its set.

## Interfaces
No item is for a peripheral's author, and none is public API until feature 7 (the human, 2026-12-28): all are
`#[doc(hidden)]`. `Step` doesn't change. Of `sim::memory`:

```rust
/// A lazy master of a chip: one of [`Chip::MASTERS`] that leaves units undone until something looks.
pub struct Lazy<S> {
    /// The base of the master's target.
    pub master: u32,
    /// What moves the master's units: the tests' door.
    pub mover: Mover<S>,
}

/// Moves the units of a master due at or before the instant, over the region of the chip's bytes, and changes nothing
/// else that can be observed. The watches are the master's that stand.
pub type Mover<S> = fn(&mut S, &mut [u8], &[Watch], Instant);

/// A watched range of a running transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Watch {
    /// The first address, the bytes, and where the first lies in the region.
    pub base: u32,
    pub len: u32,
    pub at: u32,
    /// Whether the transfer writes the range: then reads and fetches meet the watch too, not writes alone.
    pub output: bool,
    // the transfer's number and its master's slot, private
}

pub trait Chip {
    /// The chip's lazy masters, none by default. An entry that names no master of [`Chip::MASTERS`], or one that another
    /// names, doesn't compile.
    const LAZY: &'static [Lazy<Self::State>] = &[];
}

impl<C: Chip> Bus<C> {
    /// Whether the chip has a lazy master.
    pub const LAZY: bool;
    /// Whether a watch stands.
    pub const fn is_watched(&self) -> bool;
    /// The catch-up before a core's access of `width` at `addr`, where it meets a watch: a transfer's range, or the
    /// target of a master that has one.
    pub fn meet(&mut self, addr: u32, width: Width, write: bool, at: Instant);
    /// The catch-up of every lazy master through `at`, for host code that looks at the bus between runs.
    pub fn catch_up(&mut self, at: Instant);
}

impl View<'_> {
    /// A lazy transfer of the view's master starts, its units due by now done: the watches of its `output` and its
    /// `inputs`, all or none. Its number; `None` where the bus refuses them: a range that isn't wholly in one target, or
    /// lies in one with a callback, a model, a master, or a connection to it, but for an input in a target whose
    /// callbacks are all of writes and that has no connection; one that overlaps a watch, either an output; or the view
    /// of any target but a lazy master's. The transfer isn't refused, it runs eagerly.
    pub fn watch(&mut self, output: Range<u64>, inputs: &[Range<u64>]) -> Option<u8>;
    /// The transfer `id` of the view's master ended: its watches go.
    pub fn release(&mut self, id: u8);
}
```

**Three are the tests' doors,** `View::watch`, `View::release`, and `Lazy::mover`. That a master calls the first two
from its `wake` and `answer` alone has no type behind it ([`watch-between-runs`](#invariants)).

| Door | What feature 7 has in its place |
|---|---|
| `View::watch` | the framework's own call of the same set, with the output and the inputs of the `Transfer` that a master starts |
| `View::release` | the same at the transfer's end, by the framework |
| `Lazy::mover` | `done` and `transform`, the model's; the framework's mover, one function with `Mover`'s arguments, calls them |

Nothing else goes: the table, its set and its release, the catch-ups and their places, and the turn are what feature 7
starts from. The prototype has these interfaces, but for `catch_up`'s name **[M]**.

## Invariants
- **`watch-between-runs`**, new: a watch is set and released in a lazy master's `wake` or `answer` alone, so between two
  runs of the core or in an access that ends its run. No type carries it, since both doors are on every view. Exit: a
  run whose code tests no watch meets one: stale bytes. Tests: the bus refuses a set on any view but a lazy master's; a
  start inside an `STM`, in 6b.
- **`no-view-of-a-watch`**, new: no function of the chip gets a view of a watched byte, but a flash's write callback,
  before which the bus catches up. `View` carries half of it, since it holds its own target's bytes alone; `BARE` and
  `SOURCE`, computed by the compiler, the other half. Exit: a function that sees a unit too early or too late. Tests:
  the enumeration's target with a model.
- **`no-lazy-beside-a-conflict`**, new: no lazy transfer stands beside an eager one of the same master that
  [conflicts](#transfers-in-conflict) with it. No type carries it: the test's master in this feature. Exit: a unit moved
  on the wrong side of the other's act. Tests: the enumeration's second channel, which reads and writes both ranges, the
  flash, the master's count, stop, and start, and a line whose reaction stops it.
- **`mover-is-silent`**, new: a mover sets no output and no slot, and changes no byte but an output's and nothing
  observable of its master. No type carries it, since it gets the state. Exit: a run that goes on past an event. Tests:
  lazy against eager.
- **`registers-from-the-state`**, new: a read callback of a lazy master computes nothing from the access's instant. The
  framework keeps the state current, by the watch over the master's target; that the callback answers from it no type
  carries, since every callback gets the instant. Exit: a count one unit ahead. Tests: another master, listed before,
  that reads the count at a unit's instant.
- **`stopped-moves-nothing`**, new: after a callback or a reaction that stops or changes a transfer, the mover moves
  nothing more of it. No type carries it: the test master's here, the framework's mover from feature 7 on, which asks
  `done`. Exit: a unit too many. Tests: a stop at a unit's instant by a master listed before.
- **`set-after-the-due`**, new: a master sets a watch when no unit of its transfer is due. No type carries it. Exit: a
  unit seen too late. Tests: the seeded chips.
- **`end-in-its-place`**, new: a lazy transfer's end comes at its last unit's place in the master's order. No type
  carries it. Exit: a flag or a line too early for the master's other channel. Tests: the second channel at the last
  unit's instant, before and after it.
- **A lazy master is one of the chip's masters,** and listed once: a compile-time check in `All`, approved by the human
  (2026-12-28), with a compile test for each message: "a lazy master is one of the chip's masters", "a master is listed
  as lazy at most once".

## Limits
- **64 watches a bus.** `dmabench` needs at most 3 at once, a blend's **[M]**. `BenchDma`'s eight channels and its 2D
  unit need 19 at most, a DMA of 16 channels with a list each beside a 2D unit 51 **[E]**. One past the room is refused.
- **A buffer across two targets** runs eagerly, also where both are bare and lie side by side, such as two banks of SRAM
  described as two targets.
- **A 2D area** is one range from its first byte to its last, the skipped bytes included. An access there catches up for
  nothing.
- **A transfer from or into a target with functions of its own,** such as a message RAM or a peripheral's registers,
  isn't lazy: its watch is refused, and it runs eagerly. A flash makes only those into it eager.
- **A poll of a lazy master's registers gets dearer** while a transfer of it runs: 184 instructions where nothing is due
  ([measured](#what-a-poll-costs)). An access to any other peripheral doesn't.
- **Two cores on one bus, one behind the other:** an eager unit shows to the core behind before its instant, since the
  core ahead woke the bus; a lazy one shows as far as the last catch-up ([6b](watches-engine.md#limits)).

### What a poll costs
A core's read of a lazy master's register leaves the helper's quick path, has the master caught up, and goes on through
the bus. On a toy chip whose units are 100 000 cycles apart, so that nothing is due, a loop of polls costs 134 host
instructions a round with the transfer eager and 319 with it lazy **[M]**:

| The 184 more | Instructions |
|---|---:|
| `Bus::meet`: which lazy master, one pass over the ranges, the instant, the turn | 72 |
| the mover, which finds nothing due | 38 |
| the bus's general path in place of the quick one, and the rest | 74 |

- **A catch-up doesn't return at once where no unit came due since the last.** Only the model knows its next unit's
  instant. The mover could hand it back, and the framework keep it until the master's state changes: by its wake-up, a
  callback, a reaction. That saves at most the mover's 38 of the 184 **[E]**, for a rule that can go stale; so it isn't
  built. The turn decides nothing here: a catch-up at an instant already reached costs the same.
- **`2d-poll` with `BenchDma`'s lazy stand-in** polls 628 000 times while its transfers run, two pixels due at each
  poll. It takes 64.6 % less than eager (without that catch-up, which this status doesn't need, it would take 73.6 %
  less) **[M]**. The numbers of this note's earlier form, 72 and 86 %, were measured on another prototype and another
  `BenchDma`.
- **The other peripherals pay nothing,** by reading: whether a target can be watched is a constant of the compiler, so a
  timer's access has no test, also while a watch stands. Only a target that shares its page with another tests one byte.
- **Feature 7 can win more back:** a status that changes only in the master's own wake-ups needs no catch-up, but only
  the model knows which registers those are.

## Risks
- **A new way to look at the bus** that forgets the catch-up shows stale bytes; a debugger will be one more.
- **The wake-ups' shape.** The rows with an idle lazy master came under their bound only when each test on the way of a
  wake-up and of a poll was gone but one, and `2d-poll` keeps 0.05 points of it **[M]**. So the author measures after
  each step. A second set of the masters' leaves, for the time under a watch, kept the compiler from inlining a model's
  only caller and cost `list` 1.6 % **[M]**. So only the loop over the wake-ups and the master's own steps are there
  twice, by a constant parameter.
- **A case that nobody named.** The enumeration holds what three reads found and what follows from its axes. While it
  was built, it missed one that the seeded chips caught: a run that goes on after an access moved a slot. So those stay
  beside it.

## Mechanisms, and what goes
| Added | Replaces |
|---|---|
| the table of watches, `Lazy` | nothing; no transfer is lazy today |
| `All::BARE` and `All::SOURCE` | nothing: today nobody asks |
| a lazy master's target as a watched range | the second bit beside `Agenda::moved` of this note's earlier form, never built |
| the turn, in the agenda | nothing: today nobody looks at another's future bytes |

## Tests that decide "done"
### The enumeration
One table-driven test. Every finding of three reads was one cell of one family: something other than a plain access of
the core acting at a unit's own instant. So the test lists the family. A cell is one act at one instant, by name, such
as "another master listed before writes the stop, at unit 1, alone". It runs with the transfer lazy and eager, once
looked at only at the end and once at each half unit after the act. The axes, each written out in the test:

| Axis | Values |
|---|---|
| who acts, and its place | another master, listed before and after; one that the core starts at that instant, before and after; the lazy master's own second channel, first and last in its order; a model's wake-up; a model that the core arms at that instant; the core by the bus's calls; the core on the quick path; the core's second access of an instruction, after one that set a slot at that instant, or later; the core in a run that goes on after a slot moved; host code by the bus, by a view or the state, and by `drive`: 16 |
| what it does | reads and writes the input, and the output; reads the count, and the status; writes the stop, and the start; reads a flash input, programs its word, and programs a word whose callback changes it; moves a line whose reaction stops the transfer, starts it anew, or reads its count; reads and writes an output in a target with a model, and runs that target's read and write callback: 18 |
| when | 1 ps before, at, and 1 ps after the first, the second, and the last unit; just after the start; a unit after the last: 11 |
| what stands beside | nothing; another lazy master's transfer; one that is refused; one that reads this one's output, refused for the overlap; one of a master that isn't listed as lazy; the other master listed before and after: 9 |

**22 968 cells, and none differs [M]** ([cells.rs](spikes/watches/cells.rs)). 56 pairs of who and what can't exist, each
with its reason in the table:

| Pairs | Why there is no such cell |
|---|---|
| a model's wake-up, with anything but a line and its own target | a model makes no transfer, and its view holds its own target's bytes alone |
| the core on the quick path, with plain bytes | there plain bytes are the plain read's and write's, as in the core's other cells |
| host code by a view or the state, with a callback, a stop, a start, or a line | it runs no function |
| `drive`, with anything but a line | it sets outputs alone |

The core's load, store, fetch, and exception frame in translated code are the same cells in
[6b](watches-engine.md#tests-that-decide-done).

**Each rule has cells that only it keeps right.** The prototype leaves out one at a time **[M]**:

| Left out | Cells that differ | The simplest |
|---|---:|---|
| an access marks its instant complete | 344 | a master that the core starts there, listed before, writes the input, at unit 1, alone |
| that mark, before a flash's write callback | 30 | the core programs a word beside, which changes the flash input, at unit 1, alone |
| that mark, before a delivery | 81 | the core moves a line whose reaction stops it, at unit 1, alone |
| that mark, where it ends the run | 144 | a master that the core starts there, listed before, writes the input, at unit 1, alone |
| that mark, on the general path | 9 | the core, in a run that goes on after a slot moved, moves a line whose reaction stops it, at unit 1, alone |
| each wake-up marks its slot | 2 016 | another master listed after writes the input, at unit 1, alone |
| a catch-up goes by the turn, not always through the instant | 2 159 | another master listed before writes the input, at unit 1, alone |
| the catch-up before the master's own wake-up | 16 709 | another master listed before reads the input, just after the start, alone |
| the catch-up before a master's transfer | 3 071 | another master listed before writes the input, +1 ps of unit 1, alone |
| the watch over the master's own registers | 450 | the core reads the count, at unit 1, alone |
| the catch-up before a delivery's reactions | 630 | a model's wake-up moves a line whose reaction stops it, +1 ps of unit 1, alone |
| the catch-up before a flash's write callback, run by the core or host code | 100 | the core programs a word beside, which changes the flash input, at unit 1, alone |
| `Bus::wake` catches up | 7 536 | another master listed before reads the input, just after the start, alone |
| a target with functions is refused | 518 | its own channel, first runs a read callback that sums the output, at unit 1, alone |
| an overlap with a watch is refused | 1 298 | another master listed before reads the input, just after the start, beside one that reads its output, listed after |
| a set of a master that isn't listed is refused | 5 104 | another master listed before reads the input, just after the start, beside an unlisted master's, listed before |
| conflicts by the ranges | 63 | its own channel, first writes the input, at unit 1, alone |
| a conflict by the whole flash | 21 | its own channel, first programs a word beside, which changes the flash input, at unit 1, alone |
| a conflict by the master's own target | 126 | its own channel, first reads the count, at unit 1, alone |
| a stopped transfer moves nothing more | 126 | another master listed before writes the stop, at unit 1, alone |

### The others
- **Seeded toy chips** ([order.rs](spikes/watches/order.rs), [flash.rs](spikes/watches/flash.rs)): random operations on
  a grid of half a unit, on two lazy copiers, a third master in every place, reactions, a model, and a flash of four
  kinds, whose callback refuses a write, ignores it, stores the word, or stores another one too. 18 000 and 16 000
  chips, no difference **[M]**. The driver wakes the bus only where a run ends, as a core's loop does: one that woke it
  at each step hid a missing mark.
- **The third read's two chips:** a master that reads the count ([peek.rs](spikes/watches/peek.rs)), 9 000, and a
  channel that stops its own master ([own.rs](spikes/watches/own.rs)), 8 000: no difference **[M]**. With the count from
  the instant 130 of 4 500 differ, and without the conflict by the master's own target 1 630 of 8 000 **[M]**.
- **By hand, one for each rule:** the first and last byte of a watch and the bytes beside them, in each width; a split
  access across either edge.
- **The refusals,** each for an output and for an input, each followed by the eager transfer: a target with a read
  callback elsewhere in it, with a model, with a master, with a connection to it; an output in a flash, while an input
  there is set; an input in a flash with a connection from it; a range over two bare targets side by side; one past the
  backed bytes; the 65th watch; a view of no lazy master. And one that isn't refused: a bare target that only produces a
  signal.
- **No allocation** in a set, a release, and a catch-up once warm.

**Tests of others that change:** none. The unit test of `end_at` in `agenda.rs` (`:245` to `:251`) reads `agenda.moved`
four times; with the second bit gone it stays as it is.

## Docs that change
`agenda.md` ("Masters") gains the turn, `memory.md` the watches and the refusal, `masters.md` what a lazy master must
keep to, and `coding-guidelines.md` (the hot paths) the one test. [concept.md](concept.md#a-lazy-transfer) already says
that a count comes from the state.

## Steps
One author's work: about 250 lines of code in `sim` **[E]**, and the tests.
1. The table, `BARE` and `SOURCE`, the set and its refusals, the list with its compile-time checks, and the test master.
2. The enumeration's frame, with the cells of another master and of the lazy master's own wake-up; the turn.
3. The callbacks of the lazy master's target, reads and writes, the quick paths, and the reactions; the flash.
4. The conflicts; two lazy masters; host code.
5. The seeded chips; `./x bench`, also with a lazy master listed; the docs.

## Decisions
The human's, 2026-12-28:
- **Feature 6 is two features,** the bus and the engine. Why: the bus's part is decided by toy chips alone, and the
  engine's rests on it.
- **The family of observers is tested by enumeration,** not by a wider random test. Why: every finding was a cell of it,
  and a table is complete by inspection.
- **While a master has a lazy transfer, the framework watches its whole target,** automatically; an access there is
  caught up by the turn's rule first, and the callback answers from the state alone. It replaces the bit that sent every
  access of a target with a model to the general path while a watch stood. Why: no obligation on the model's author, and
  no special handling of a DMA's registers; and only the bus knows the turn, so a count computed from the instant is
  wrong for a master listed before.
- **A transfer with an end in a target with functions is not lazy;** nothing else is refused of it. Why: eager is always
  right there.
- **A transfer that reaches the master's own target,** or a function that stops or changes its lazy transfer, conflicts
  with it. Why: it acts between two units, in an order that only the master knows.
- **A set refuses a range in a target that has a callback, a model, or a connection to it,** and the transfer runs
  eagerly. Why: a function that an eager transfer of the same master ran at a lazy unit's instant saw that unit too
  early; eager is the reference, so a refusal is always right.
- **An input may lie in a target whose only functions are write callbacks,** a flash; an output there stays refused.
  Why: reading such a target runs none of its functions, and copies out of flash are common in firmware: Cube's
  `DMA_FLASHToRAM` for the STM32U5, a blend of two images ([study](study/hal.md)). `2d-poll`, whose icons lie in flash,
  was 2.8 times as fast as with them refused, measured before the reads' catch-up **[M]**.
- **The hidden list `Chip::LAZY` names the lazy masters,** with two compile-time checks. Why: `Master` stays as it is
  until feature 7 knows where `done` and `transform` live; it decides whether `lazy` becomes a field of `Master`, with
  `Transfer`.
- **Hidden and `pub` counts as no public API** until feature 7. Why: the tests of other crates need the items, and
  feature 7 publishes its own.

The human's, 2026-12-27:
- **Watches stay out of `Step`,** and only what stays in feature 7 is built, but for the tests' three doors. Why:
  nothing is built to be deleted.
- **A run that ends by a halt first runs the wake-ups due up to the halt's instant:** [feature 5d](stop-wakes.md).
- **A running lazy transfer may turn eager** at a conflict. Why: eager is the reference, so it is always right.
- **The watches don't shrink.** Why: while one stands the core's plain accesses take the helper anyway, so shrinking
  would save only a catch-up that finds nothing due.

The human's from before, which this rests on:
- The framework owns the watches, and `MemoryView::RANGES` stays constant (2026-12-19).
- Lazy transfers are for copies and the 2D unit, with no break-even switch; the eager path is the speed target
  (2026-12-19).
- A unit at an instant is visible to a core's access at it (2026-12-25).
