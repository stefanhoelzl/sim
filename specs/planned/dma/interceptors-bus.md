# Feature 9: interceptors in the bus

Status: built; the human's answers, the design read's findings, and the diff read's are in [Decisions](#decisions).
Milestone: [dma](README.md). Concept, scope, and decisions: [interceptors.md](interceptors.md). It replaces [feature
6a](watches.md), whose rules it keeps where [the table](#what-carries-over-from-6a) says so. Every `file:line` is at
5716cdd18; `memory.rs` is `crates/sim/src/memory.rs`, `master.rs`, `table.rs`, and `agenda.rs` lie in
`crates/sim/src/memory/`, `native.rs` in `crates/sim-engine/src/`. **[M]** marks what the prototype measured or ran
([its results](spikes/interceptors/configured-results.txt)), **[E]** an estimate, **[U]** what nobody verified. Costs
are host instructions under callgrind.

## Goal
A model on the way of the chip's accesses configures ranges at run time, and an access to one first calls it. A model
with lazy state writes one catch-up, which the framework calls. Done when:
- the enumeration's [cells of this feature](#tests-that-decide-done) and the seeded chips are equal with the test DMA
  lazy and eager, in every byte, value read, line, and instant;
- two interceptors of one range run in the chip's order, whichever master makes the access;
- on a chip that lists none the generated code is the same, no stored cycle or trace changes, and no window of
  `./x bench` moves by more than 0.25 %;
- the costs hold that [the spike](#the-spike-a-configured-page) sets as targets, and `./x gate` passes.

**The user** is a test DMA in `sim`'s tests, a copier of words, lazy or eager by a field of its state, with a second,
eager channel; and the same one beside a core. **A translator of a chip that lists an interceptor gets no map in this
feature** (`native::chipset`'s `map`, `lib.rs:521` of `sim-engine`), so every access of the core takes the helper.
Feature 10 deletes that condition.

Out: the limit in the context (10); the transfer's description, the choice between lazy and eager, translated code in
an output, and `BenchDma`'s lazy form (11).

## The public API
In `sim::memory`, agreed by the human word for word (2026-12-30). As `Master` and `Model`, temporary until the API for
building machines. It has what a DMA needs: no callback beside the catch-up, no window, and no master of an access;
the interceptor that needs one adds it ([interceptors.md](interceptors.md#what-this-milestone-builds)).

```rust
pub trait Chip {
    /// The chip's interceptors, none by default, in the order in which an access meets them. One whose `target` isn't
    /// the target of a master, and two of one target, don't compile.
    const INTERCEPTORS: &'static [Interceptor<Self::State>] = &[];
}

/// A master of a chip that stands in the way of accesses: it configures ranges at run time
/// ([`View::intercept`]), and before an access that touches one the bus calls its catch-up. The access then passes. A
/// master's own transfers don't call its interceptor.
pub struct Interceptor<S> {
    /// The base of its master's target in [`Chip::TARGETS`], whose views configure its ranges.
    pub target: u32,
    /// Brings the model's lazy state up to an instant: does everything due at or before it, nothing later. The model
    /// never calls it. While the master has a range, the framework does: before each of its callbacks and reactions,
    /// but not while its own wake-up runs; before its wake-up; before an access that touches one of its ranges; and
    /// where `Bus::wake` and `CortexM::run_until` return to host code. The instant may lie
    /// before the last one's; then nothing is due. It sets no output, and what firmware can see beside bytes and
    /// registers, such as a flag or a line, stays in the wake-ups. A read callback of the model answers from its state,
    /// never from the access's instant.
    pub catch_up: fn(&mut S, &mut Bytes<'_>, Instant),
}

/// A range that an interceptor configures, addresses `start` to `end`, and the accesses that call it.
pub struct AddressRange {
    pub start: u64,
    pub end: u64,
    pub read: bool,
    pub write: bool,
}

impl View<'_> {
    /// Adds `range` to those of the view's interceptor. It holds from the core's next instruction on, and for every
    /// other master from its next access. A debug build panics where the view's target has no interceptor or the range
    /// is empty; a release build then adds nothing.
    pub fn intercept(&mut self, range: AddressRange);
    /// Takes one range equal to `range` away; nothing where the interceptor has none.
    pub fn release(&mut self, range: AddressRange);
    /// Whether an access of the kinds of `range` to one of its bytes would call an interceptor, its own included. It
    /// answers no for the master's own registers, and for a view of a target with neither a model nor a master.
    pub fn is_intercepted(&self, range: AddressRange) -> bool;
}

/// The chip's bytes by address, as a catch-up reaches them: they run no callback and call no interceptor.
pub struct Bytes<'a> { /* private */ }

impl Bytes<'_> {
    /// The value of `width` at `addr`. A [`BusFault`] where a read there runs a callback or finds no bytes.
    pub fn load(&self, addr: u32, width: Width) -> Result<u32, BusFault>;
    /// Writes the low bytes of `value`, of `width`, at `addr`. A [`BusFault`] where a write there runs a callback
    /// or finds no bytes.
    pub fn store(&mut self, addr: u32, width: Width, value: u32) -> Result<(), BusFault>;
}
```

`AddressRange` derives `Clone`, `Copy`, `Debug`, `PartialEq`, and `Eq`. A DMA's output is a range of reads and writes,
its input one of writes. `intercept`'s "from the core's next instruction" and `Bytes` without a copy of a range are
[questions 4 and 3](#questions-for-the-human).

| Choice | Rejected | Why |
|---|---|---|
| a struct of functions in a list | a trait | the form of `Master` and `Model`; one way to describe a chip |
| the target is required, a master's | an interceptor with no slot; a plain model's | a view reaches the bus through its slot (`view.rs:206`); an MPU lifts this |
| ranges added and released by value | a handle; the whole list at once | no number to keep; a channel needn't know the others' ranges |
| "how far" is one instant, inclusive | an instant and a flag; whose turn it is | one comparison; before `s` is `s` less 1 ps |
| no view in either function | `&mut View` | neither can set a slot, which ends a run, or change what is being walked |
| ranges have no limit in number and none is refused | 64, and a refusal | decided; the list grows, and allocates nothing once warm |

## How it works
```text
 core's helper, Bus::read, a master's step
   │ route's entry                       marked?  no ──► as today
   ▼                                       │ yes
 the general path ──► walk: for each interceptor of the list, a range touched? ──► catch-up, as far as the turn says
   ▼
 the target's leaf ──► is it a lazy model's own, with a range? ──► catch-up ──► the model's callback
```

### The mark and the bus's own table
- **The mark** is one bit of the entry above the ten of a route: an entry has 16 bits, and a `const` assertion holds
  `ROUTES` within them (`table.rs:38`). One bit serves any number of interceptors, so five stay spare. `table::find`
  masks the entry already (`table.rs:230`). `TargetId::holding` (`memory.rs:205`) asks the type's table, which has no
  marks.
- **One place for the table:** today the bus holds it (`memory.rs:3024`), passes it by value to the wake-ups, and
  `wake_through` takes the type's (`:1823`). It moves into the agenda, which every leaf and every view with a slot
  reaches. A master's transfer reads it there each time (`made`, `master.rs:284`), so a change made by the call before
  counts.
- **A bus's own table is an anonymous mapping that the bus owns,** made through `memmap2` as the type's is
  (`table.rs:21`); the type's stays `&'static` and shared. At its first range the bus maps its own and writes the
  pages its windows touch, so the host backs only those; it's freed with the bus. It has one owner, since a clone
  builds its own, so no `Arc`. A zeroed allocation of the heap is a dead end: the allocator clears reused blocks by
  writing them (`FAILED_APPROACHES.md`, the zeroed table), and `bytemuck`'s shared allocation writes all 8 MB.
  **A chip that lists an interceptor compares the table's length at each access,** three host instructions with the
  mark's test where one was the target: what `memmap2` gives an owner has its length at run time, and one pointer
  needs a table never freed, `unsafe`, or a dependency ([the author's spikes](spikes/interceptors/author-spikes.md)).
  A chip that lists none keeps its one load.
- **A clone** builds its own at once where the original has ranges. **`==`** compares the ranges, kept sorted, and not
  the table, which follows from them (`memory.rs:3565`).
- **A release** clears the marks of the range's pages, then marks again those that another range touches.

### The walk, once
**The quick path never serves a marked page.** The helper's `read` and `write` test the entry they load
(`native.rs:743`, `:1227`) and leave for `read_general` and `write_general` (`:1084`, `:1333`), which make the access
from its start; `Bus::read_quick` and `write_quick` answer `General::Whole`. So only `Bus::read` and `Bus::write`
(`memory.rs:3228`, `:3254`) and a master's `made` walk, each transfer of a split access once, and no path needs to know
that another walked.

- The walk compares the access's bytes with the ranges, so an access beside a range on its page calls nothing.
- **While a master's wake-up runs, nothing calls its catch-up:** not its own transfers, not a reaction on it from the
  transfer's delivery, and not one from a model due before the transfer (`master.rs:242` to `:274`). The master was
  caught up through `s` before its wake-up, so nothing is missed, and it may be in the middle of a unit. One test in
  the one function that calls a catch-up, cleared at the wake-up's end. A form that called it moved the last beat of a
  block twice: `dmabench-copy` took 1 824 cycles less **[M]**.
- **At a target with wake-ups due before the access,** those run first, then the walk, so that a master woken at an
  earlier instant sees no unit from after it (`watched_general`, `memory.rs:2778`).
- **A range set by a reaction or a model's wake-up** counts for the same round of wake-ups: the loop of wake-ups tests
  for a range after each round, the models' too, not only after a master's.
- A walk never nests: `Bytes` reaches no callback and no interceptor.
- A page of no target can be marked: the walk runs, then the access is a bus fault.

### The catch-up's three triggers
| Trigger | Where | How far |
|---|---|---|
| a callback of the model's target | the leaf, by a constant of the target: the quick forms leave for the general path (`memory.rs:2413`, `:2462`), `read_watched`, `write_watched`, and `watched_general` call it (`:2591`, `:2612`, `:2761`) | through `s` for the core and host code; the turn for a master; none for its own transfer |
| its wake-up | `wake_master` after it emptied the slot (`master.rs:228`), `wake_model` (`memory.rs:1902`) | through `s` |
| its reaction | before the call (`memory.rs:1729`) | the turn |
| a range | the walk | through `s` for the core and host code, the turn for a master |
| host code goes on | the end of `Bus::wake` (`:3087`) and both returns of `CortexM::run_until` (`lib.rs:346`, `:349` of `sim-model-cortex-m`), by a crate interface of `Bus` and `TrackedBus` that keeps the translated code, not through `bus_mut` | through the instant reached |

**The turn** is [6a's](watches.md#who-acts-and-how-far-a-catch-up-goes), with its reason. It's kept while a model with
a catch-up has a range: each wake-up marks its slot (`wakes`, `memory.rs:1792`), and an access of the core marks the
instant complete in the walk, `watched_general`, `ending` (`:2668`), and `delivering` (`:2654`).

### What carries over from 6a
| Part of [watches.md](watches.md) | Here |
|---|---|
| the turn; what a lazy master must keep to; host code's rules; transfers in conflict | unchanged; the conflicts stay the master's to find, the test DMA's here |
| who acts | changes: before a master's transfer only the interceptors that it touches, before a delivery only the model whose reaction runs; 6a caught up every lazy master |
| a flash's write callback, `write_plain`'s place | goes: the DMA configures writes of the whole flash for an input there, and the walk does it |
| the master's registers as a watched range | goes: the test before the model's own callbacks |
| `BARE`, `SOURCE`, the refusals, the 64 | go; feature 11 decides lazy or eager, where the two constants may come back as its own |
| `Lazy`, `Mover`, `Watch`, `Bus::meet`, the hull | go |
| an output counts as stored; a transfer turned eager | to feature 11 |

**From the stopped author's branch** (`worktree-agent-a764c9792844123d3`, unreviewed) feature 9's author can take:
- **code:** the turn in `agenda.rs` whole; the two loops of wake-ups, `wakes_any` and `wakes_watched`; the catch-up in
  `wake_master`. `watch.rs`, `by_turn`, and the hook in `write_plain` go;
- **tests:** `toy.rs`, `cells.rs`, and `seeds/` with the new names, and with the refusal replaced by the test DMA's own
  choice. Of `sets.rs` the bytes at a range's edges, the numbers of wake-ups beside a sleeping core, the clone, and the
  allocations; its tests of refusals, of the 64, of the numbers, and of the hull go. Both compile tests change their
  message.

## The spike: a configured page
Feature 6's prototype, its watches replaced by this design, with a lazy stand-in of `BenchDma`. It has no callback
beside the catch-up, no window, and no master in an access. The enumeration's 22 968 cells, 25 500 seeded chips, and
1 200 random programs equal their eager runs, and the three kernels take the eager run's cycles **[M]**.

| One access of the core by the helper **[M]** | Read | Write | Target |
|---|---:|---:|---:|
| SRAM on a chip that lists none, the loop's share included | 51 | 57 | the same |
| one listed, nothing on the page | +1 | +1 | +3, with the length's compare |
| on a range's page, beside it: the general path and the walk | +120 | +140 | 140 a read, 165 a write |
| in the range, the catch-up empty | +134 | +155 | 150 a read, 175 a write |
| a second interceptor: listed; met too | +24; +99 | +25; +99 | |
| the model's own register: no range; a range | +3; +183 | | 5; 200 |

| A change **[M]** | Instructions | Target |
|---|---:|---:|
| a range set, one of up to 16 KB | 300 to 310 | 350 |
| a page more | 0.6; 210 for 256 KB in all | 1 |
| `copy`: a transfer's two ranges set; released | 649; 320 | 750; 400 |
| the first range of a bus: its table | 4 370 on the bench machine, by `unsafe` code that `sim` can't use | |

**What it adds to the kernels.** The windows are the prototype's with features 9 to 11 in some form **[M]**:

| Kernel | Eager | Lazy | Ranges set and released | The walk and the general path | The model's own registers |
|---|---:|---:|---:|---:|---:|
| `copy`, 570 transfers | 1 202 M | 11.8 M | 0.55 M, 4.7 % | 0.59 M, 5.0 % | |
| `2d-poll`, 250 operations | 2 085 M | 782 M | 0.45 M, 0.1 % | 0.01 M | 628 250 polls, 115 M, 14.7 % **[E]** |
| `2d-irq`, 100 operations | 1 244 M | 287 M | 0.11 M, 0.0 % | 1.54 M, 0.5 % | |

- **Proposed for feature 10:** the plain stores of `2d-irq` that its limits send to the helper cost 8.9 M, 3.1 %
  **[M]**; its other costs are [6b's](watches-engine.md#goal). **For feature 11:** `copy` at most 13 M, `2d-poll`
  800 M, `2d-irq` 300 M **[E]**; the stand-in makes a pixel in about 180, which feature 11 can lower.
- **Listed and idle [M]:** `membench-registers` +1.0 %, its kernels up to 1.5 %; `membench-code`, whose stores take the
  helper, +1.1 %; `sigbench` up to 0.9 %; `irqbench` up to 0.8 %; `dmabench` -1.2 to +0.8 %, which holds the linker's
  placement. The generated code changes with feature 10 only.

## The author's first spikes
Three mechanisms no code has built, measured before the code ([the report](spikes/interceptors/author-spikes.md)).
- **One load for either table** fails: an owned mapping costs three instructions an access and a branch **[M]**; the
  human accepts them ([Decisions](#decisions)). `membench-registers` then rises 2.97 % with an interceptor listed and
  nothing marked, its worst kernel 4.46 % **[M]**.
- **`Bytes`:** it finds an address by the bus's route and reaches the target's bytes in the region, a bus fault where
  the direction has a callback or no bytes. The cost of a `load` and a `store` for each unit isn't in the kernels'
  rows above, whose stand-in took the raw region. Measured: 42 a `load`, 36 a `store`, 71 a word copied **[M]**.
- **The table's move into the agenda,** alone, on `main`'s `BenchDma`. With nothing listed the prototype differs from
  its base: `copy` +1.87 %, `list` +0.75 %, `config` +0.75 %, `message-irq` +0.69 %, `ring-in` +0.68 % **[M]**, over
  the 0.25 % of ["done when"](#goal). The move alone holds it: 80 benchmarks from -0.235 % to 0 %, the generated code
  equal **[M]**; the prototype's rises have another cause, unknown.

## Tests that decide "done"
- **The enumeration:** 16 actors and the 14 touches that don't lie in a target with functions, 180 pairs, each at 11
  instants beside 7 others: 13 860 of the 22 968 cells. The 5 104 beside an unlisted master go, since no such state
  exists. The 52 pairs on an output in a target with a model go to feature 11, whose rule they test.
- **New cells:** the same with the copier's last unit an eager transfer inside its own ranges. The 22 968 don't see a
  master that calls its own catch-up **[M]**; only `copy` did.
- **Each rule left out** makes cells differ, from 18 to 16 709 **[M]**, but for the one above, and the mark before a
  model's own callback: 0 cells, so it isn't built.
- **Cells of the design read:** the last eager unit's wake-up, or a model due at its instant, moves a line into the
  master; a line's reaction starts the lazy transfer inside a longer `Bus::wake`; a range's page over a target with a
  wake-up due before the access. The leave-outs run anew on the kept and the new cells, each rule with a cell.
- **Two interceptors** whose ranges overlap: their order in the list and reversed, for the core, a master, and host
  code; a split access calls each once per transfer; the first and last byte of a range in each width.
- **The table:** no own table before the first range; a clone, and a release on a page that two ranges share; a range
  set by a master's `wake` that its next transfer meets; no allocation once warm.
- **A core** on a chip with the test DMA: seeded programs, lazy against eager, at every slicing, no code in an output.
- **A chip that lists none:** the generated code of every benchmark compared with `main`'s, and `./x bench`.
- **Compile tests:** each condition of `Chip::INTERCEPTORS`.

## Questions for the human
The human took each recommendation (2026-12-30).

1. **Two lazy models whose ranges overlap.** Units that a catch-up moves pass no interceptor. (a) The second model asks
   `is_intercepted` and runs eagerly; its units then pass the first one's ranges at their instants, which is exact
   **[M]**. (b) Moved units call the other's catch-up: each unit alone, the two calling each other, and no bulk copy.
   (c) No rule: one reads bytes that the other hasn't written. **Recommended: (a).**
2. **How a bus gets its table.** The human decided a build with no copy. Safe standard Rust has no zeroed `Arc` of 8 MB
   that isn't written. (a) The crate `bytemuck` allocates it **[U]**, for the type's table too, so that `memmap2`
   leaves `sim`: 4 370 instructions, pages used as needed. (b) `Arc::make_mut` copies the table, for a clone too: one
   call, no dependency, about 0.9 M instructions and 8 MB of memory for each bus with a range; the enumeration takes
   17.9 s in place of 8.1 **[M]**. **Recommended: (a).**
3. **The bulk move.** (a) `Bytes::load` and `store` here, a copy of a range with feature 11, which has its user and
   measures it. (b) All here. **Recommended: (a).**
4. **From when a range holds.** (a) From the core's next instruction, as the text says: feature 10 may then write its
   limits where a run starts. A later word of the `STM` that starts a DMA may miss the range, and nothing is due by
   then. (b) From the very next access: feature 10 writes the limits inside the helper too. **Recommended: (a).**
5. **An access's result** isn't given to an interceptor. The code tracking stays the engine's, after the write.
   **Recommended:** nothing until a model needs it.
6. **A fetch and translated code.** `Bus::fetch` calls nothing: it has no instant, and for host code everything due has
   moved. Code translated from a range that a catch-up writes goes stale. (a) A stated limit here; feature 11 discards
   and turns eager, and decides what an author's own lazy model gets. (b) Here. **Recommended: (a).**
7. **Two cores on one bus:** a core that is behind sees lazy units moved for the one ahead, as 8 of 160 runs show
   **[M]**, and eager units show to it early today. **Recommended:** the limit [6a](watches.md#limits) names stays.

**Host code** needs no decision: after `Bus::wake` or `run_until` returns, `view`, `state`, `fetch`, `==`, and a clone
see every unit due. `Bus::read` and `write` are accesses and walk. Two returns to host code settle nothing, so host
code calls `Bus::wake` after them before it reads bytes by a view: `Translator::run` without a `CortexM`, and a
`Bus::read` or `write` whose access woke masters that were due.

## Against the decisions
- "Before an access to a range it configured" can't hold for a master's own transfers, as [the walk](#the-walk-once)
  says.
- "With no copy" holds by a mapping of the bus's own, not by a dependency.
- "Every write into a flash that a transfer reads": the DMA's model must configure the whole flash, whose window it
  doesn't know. The test DMA knows its chip; in feature 11 the framework finds it by the route.

## Invariants
[6a's](watches.md#invariants) hold with the new names, but for `watch-between-runs` and `no-view-of-a-watch`:
- **`marks-are-the-ranges`**, new: a page is marked exactly where a range touches it. `View::intercept` and `release`
  alone write both. Exit: an access that misses its catch-up, stale bytes. Tests: the shared page, the clone.
- **`intercept-has-an-interceptor`**, new: a view whose target has no interceptor sets no range. A debug build
  panics. Exit: a release build's lazy model whose chip doesn't list it, stale bytes. Tests: the panic, and the
  release build's nothing.
- **`ranges-in-plain-bytes`**, new, the author's: no function of the chip sees the bytes that a lazy model moves late,
  but through an access. Exit: a function that sees a unit too late. Feature 11 checks it for the framework's
  transfers.

## Risks and limits
- **A new way to the bus's bytes** that skips the walk shows stale ones: a debugger will be one more.
- **The eager unit's cost** hangs on the shape of `made` and of the loop of wake-ups ([6b's
  goal](watches-engine.md#goal)), so the author measures `periph` and `message-irq` after each step.
- **A poll of a lazy model's register** costs 237 in place of 57 while a range stands **[M]**.
- **A view made for a model's unit test** (`View::with_wake`) has no interceptor, so a callback that sets a range
  panics there in a debug build, as the API says. Feature 11 decides it again with `BenchDma`'s unit tests in hand.
- **The API's doc examples,** which the coding guidelines ask for, are added to the agreed text, which stays.
- **`View::is_intercepted`** answers no for a lazy model's own registers, though an access there calls its catch-up.
- **`Agenda`'s `Debug`** is written by hand once it holds the table, which `Bus` prints (`agenda.rs:83`).
- **An exception's frame** goes on in a run after a slot moved; what it can miss is [6b's
  limit](watches-engine.md#limits).

## Mechanisms, and what goes
**Added:** the list, the ranges, and the walk, which replace nothing on `main`; the mark and a bus's own table, in
place of one table per chip type for every bus; the turn, which replaces nothing.

**Deleted:** `Bus::table`, the table passed through `wakes` and `wake_master`, `Table::of` in `wake_through`, and
nothing of the type's mapping, which stays.

**Tests of others that change:** `table.rs`'s two that compare `table.top` by address (`:391`, `:406`) reach it through
the agenda, their assertions unchanged; approved by the human (2026-12-30). `agenda.rs`'s five unit tests pass the
table to `Agenda::new`, their assertions unchanged; approved too, in place of a constructor kept for tests alone. **Docs that change:** `route.md` (one table per chip type), `memory.md`, `agenda.md`
(the turn).

## Decisions
The human's are in [interceptors.md](interceptors.md#decisions) and, for the order at one instant,
[watches.md](watches.md#decisions). This note's proposals become decisions once agreed.
- The seven [questions](#questions-for-the-human) as recommended (the human, 2026-12-30): an overlapping lazy model
  runs eagerly; the route's table by `bytemuck`, replaced below; `Bytes` has `load` and `store`,
  a range's copy comes with feature 11; a range holds from the core's next instruction; an interceptor gets no result
  of an access; translated code in a range that a catch-up writes is a limit until feature 11; two cores keep 6a's
  limit.
- A bus's own route table is an anonymous mapping that the bus owns, through `memmap2`, which stays; no `bytemuck`
  (the human, 2026-12-30, on the design read). Why: `bytemuck`'s shared allocation writes all 8 MB, and a zeroed heap
  allocation is a recorded dead end.
- An interceptor is a master's in this milestone (the human, 2026-12-30, on the design read). Why: the turn is wrong
  for a lazy model that is no master, which no test has and no DMA needs; an interceptor without a catch-up, such as
  an MPU, lifts it with its own work.
- The targets of a write on a range's page, in a range, and of the master's own register are the built code's: +163,
  +173, and +5, where the prototype gave 150, 170, and 4 (the human, 2026-12-30, on the diff read). Why: the general
  path makes an access again from its start, so a write reads the route twice, and the length's compare came after
  the targets.
- "Moves" in "done when" means rises.
- The public text as built (the human, 2026-12-30, on the diff read): the catch-up's and `is_intercepted`'s sentences
  above say what the code does; the fields' docs, the `# Errors` and `# Panics` sections, `#[must_use]`, the examples,
  the derives of `Interceptor` and `Bytes`, the sentences on `Bus::wake` and `CortexM::run_until`, and
  `TrackedBus::settle` as a crate interface.
- A range's end isn't bounded: "The address past the last. No access reaches 2^32, so what lies past it calls
  nothing." And the text of `specs/architecture/` as built: "Interceptors" in `memory.md`, "The turn" in `agenda.md`,
  "A bus's own table" in `route.md`, the hot path's line in `coding-guidelines.md` (the human, 2026-12-30).
- The two cases of `a_master_due_before_an_access_in_a_range` in the enumeration's cells are split into smaller
  tests, their cases and assertions unchanged (the human, 2026-12-31): under coverage one took 310 ms of the
  watchdog's 300. Feature 11's author does it.
- The length's compare is accepted (the human, 2026-12-30, on the author's spike): three host instructions an access
  on a chip that lists an interceptor, not one; the bus owns its table and frees it, with no `unsafe` and no
  dependency. Not taken: a pool of tables never freed, the crate `yoke`, a type of `sim`'s own with `unsafe`.
- The public API is the smaller one (the human, 2026-12-30): an interceptor's target and catch-up, ranges through the
  view, and `Bytes`; no callback beside the catch-up, no window, no master of an access. Why: a DMA needs only
  these, and telling the core from host code would need a second way into `Bus::read`.
