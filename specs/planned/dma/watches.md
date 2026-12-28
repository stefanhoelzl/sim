# Feature 6: watches

Status: design note; two design reads' findings in, decided by the human (2026-12-28); a last read of what the refusal
and the flash inputs changed is next. Milestone: [dma](README.md). Builds on [feature 5a2](eager-engine.md), [feature
4c](faulted-load.md), and [feature 5d](stop-wakes.md). Concept: [watches](concept.md#watches). Every `file:line` is at
d9c5a44e6; `memory.rs` is `crates/sim/src/memory.rs`, `block.rs` is `crates/sim/src/exec/block.rs`; `lib.rs`, `code.rs`,
and `native.rs` are `crates/sim-engine/src/`'s. **[M]** marks what the prototype measured or ran ([its
results](spikes/watches/results.txt)), **[E]** an estimate, **[U]** what nobody verified. Costs are host instructions
under callgrind, but where they are cycles.

## Goal
A lazy transfer leaves its units undone until something looks. A **watch** is a range of plain bytes whose accesses
first run a **catch-up**, which moves every unit due by then. So the core, another master, and host code see the bytes
that an eager transfer would have left at that instant. Done when:
- on a test chip with a lazy master, every observation equals the same chip's with the transfer eager, whole and at
  every slicing: seeded programs with accesses in, beside, and across the watched ranges, with halts in the middle, and
  with code in them;
- the bounds below hold, and the author's report gives the margin of each on the final code, by `./x bench` and by host
  time;
- no stored cycle, trace, or ELF changes, `./x gate` passes, and so does `./x memcheck -p sim-engine`, since `native.rs`
  gets new `unsafe` code.

| Against the same tree without this feature | A chip with no lazy master: the bench machine as it is | A chip that lists one that starts nothing: a patch that isn't committed |
|---|---|---|
| the generated code of the 69 benchmarks | unchanged (**[M]** 68 of 68, `sigbench`'s mix not run) | the blocks unchanged; stepping versions and cold copies change |
| `irqbench`'s windows | up to 1 %, by [the rule for them](#decisions) (**[M]** +0.13 %, `systick-preempt`) | up to 2 %, by the same rule (**[M]** +0.38 %, the same) |
| `dmabench`'s ten kernels and its mix, `BenchDma` eager | up to 0.4 % (**[M]** below) | up to 0.4 % (**[M]** below) |
| every other window | up to 0.4 % (**[M]** 0.00 %) | up to 0.4 % (**[M]** +0.02 %, `sigbench-chain`) |
| host cycles: CoreMark, and the median of Embench's 19 | each within ±1 % (**[M]** -0.1 %, 0.0 %) | each within ±1 % (**[M]** 0.0 %, 0.0 %) |
| host cycles: the median of `dmabench`'s ten kernels, every row above 2 % named in the author's report with what was found | at most 1 % more (**[M]** -2.5 %) | at most 1 % more (**[M]** -3.2 %) |

**The host cycles** come from `cycles.py`, 11 interleaved rounds on a quiet machine. A run counts only where the median
over the programs of the twice-run tree's own difference is at most 1 %; else it is made again. A row of `dmabench`
moves by several percent with the code's place in memory: with an idle lazy master listed, `periph` takes 2.8 % more
cycles though fewer instructions, and `message-poll` 7.7 % fewer though more instructions **[M]**; why is **[U]**. So
the median counts. The prototype's runs had a median noise of 0.2 % on CoreMark and Embench and 0.5 % on the ten kernels
**[M]**.

**The eager DMA is the milestone's speed target, so a lazy master that does nothing must not cost it.** The prototype's
rows, host instructions, `BenchDma` eager in all three trees **[M]**:

| `dmabench` | None listed | One listed that starts nothing |
|---|---:|---:|
| `copy` | -0.64 % | -1.20 % |
| `message-irq` | -0.26 % | -0.55 % |
| `message-poll` | -0.01 % | +0.25 % |
| `ring-in` | -0.27 % | -0.54 % |
| `ring-out` | -0.02 % | +0.02 % |
| `periph` | -0.35 % | -0.62 % |
| `list` | -0.24 % | -0.46 % |
| `2d-poll` | -0.48 % | +0.30 % |
| `2d-irq` | -0.39 % | 0.00 % |
| `head` | -0.21 % | -0.13 % |
| the mix | -0.19 % | -0.25 % |

- **What the comparison is.** The tree without the feature is feature 5's prototype with 5a2's shape of the loop,
  `TrackedBus::wake` out of its line, and 5d's stop. The final code's numbers will differ, so the author reports the
  margins again.
- **What got there.** The draft before this one cost `periph` 4.07 %: it kept the order of the wake-ups of an instant at
  every wake-up, and looked before every model and reaction. Now that is kept [only while a watch
  stands](#who-looks-and-how-far), no model looks, since [a set refuses](#setting-and-releasing) a target with a model,
  and a chip with none that stands pays one test of a byte: at the start and the end of a run of wake-ups, after each
  master's own wake-up, at the start of a delivery, at a callback of the lazy master's target, and at a run of the core.
- **On a chip with no lazy master** the cost is in the engine's Rust around each run, since the engine doesn't know the
  chip's type.

Out: the transfer's description, `Progress`, the bulk move, and `BenchDma`'s lazy form, which are feature 7's.

## The design in short
The engine has two versions of a block already: the block, and its [stepping
version](../../architecture/exceptions.md#the-stepping-version), compiled where a block's most expensive exit doesn't
fit the budget. A block's first instructions test the budget and lead there. **While a watch stands, that test fails for
every block, so the core runs on stepping versions alone. And a stepping version takes a memory inline only where no
watch stands, which it tests at each access: else the access goes through the helper, which tests the watches.** One
fast version, one slow one, no third.

```text
 no watch                                    a watch stands: a block's budget is the bias less
 block: sub r15, max ; js ──► goes on        block: sub r15, max ; js ──taken──► the patched jump
        │ accesses inline                                                              ▼
        ▼                                                        its stepping version: add r15, [bias]
 next block                                                      each instruction: its check of the deadline
        │ the deadline falls inside                              each access: bias set? the helper ─► near a watch?
        ▼                                                                                      │ yes: catch-up
 its stepping version, as today                                  sub r15, [bias] ─► next block, whose test fails
```

**Why this form.** It reuses what exists, and no block's access pays for it. The others were measured, too ([the
forms](spikes/watches/forms.md)):
- the site's limit in the context, set to 0 by a watch: 2.4 % more host cycles in Embench's median, 3.1 % in CoreMark,
  up to 10.3 %, in every program for good **[M]**;
- a flag or the watches' hull tested at each site: CoreMark +9.6 and +18.9 % **[M]**;
- a second engine with no inline access: a second arena, tables, and entry for what the stepping version has;
- a flush at each change: `copy` takes 26 times as long **[M]**; patching the immediates in place grows with the code,
  too.

**Behind the bias, the stepping version keeps its inline access.** The first form of the slow version had none. Then
every run that ends inside a block, as an eager DMA makes them, paid a helper's call per access also where no watch
stands: `2d-irq` was at +1.28 %, `ring-out` at +0.44 %. One `cmp` with the context's bias and its jump take them to 0.0
% and +0.1 % **[M]**. It costs a store beside a watch two instructions.

## How it works
### Setting and releasing
- **The bus holds the watches,** in a table that is allocated only where the chip has a lazy master. A transfer's
  watches are its output's and its inputs', set together or not at all, and dropped together at its end.
- **An output lies in a bare target alone, an input in a bare one or in a flash.** Two constants of the chip per target
  say so, new and private to `sim::memory`, computed by the compiler from the shape's `RANGES`, `MODELS.of_target`, and
  `WIRING`. The leaf's constants don't: `WATCHED` (`memory.rs:1968` at ac2ae08ac) leaves out callbacks, and `WIRED` says
  only that a target produces a signal.
- **`All::<C>::BARE: [bool; MAX_TARGETS]`:** no function of the chip gets a view of the target's bytes. It has no
  callback, no model, no master, and no reaction.
- **`All::<C>::SOURCE: [bool; MAX_TARGETS]`:** the bare targets, and those whose only functions are write callbacks, as
  a flash's, which refuses a write or programs the bytes. Reading such a target runs none of its functions, so nothing
  sees whether a unit is read at its instant or later. Its conditions, beside a write callback:

| Condition | Why |
|---|---|
| no read callback | a unit's read would run it, at the unit's instant |
| no model, no master | its wake-up gets a view of the bytes, and may change them with no write |
| no reaction, so no connection to it | the same, at another target's instant |
| no connection from it | its writes then deliver nothing and end no run, so its leaf is never a watched one, and the core's write has one place for the catch-up |

- **A set is refused** where the output isn't wholly in one target of `BARE`, or an input isn't wholly in one of
  `SOURCE`: a range that spans two targets, one that lies partly or wholly in any other target, one past the backed
  bytes. Also where a range overlaps a standing watch and either is an output, and past the table's 64. `Bus::new` fills
  the table's list of targets from the two constants, so the set asks nothing more than today's test of the ranges.
- **A refused set** answers `None` and sets nothing, no watch of the transfer's other ranges either. The master then
  runs the whole transfer eagerly, from its first unit. That is always right, since eager is the reference.
- **An output counts as stored** when it is set: it goes to the function that takes each store of a wake-up
  (`Bus::wake_each`, `memory.rs:2908`), so translated code that it overlaps is discarded (`Code::stored`,
  `code.rs:143`).
- **Watches change between runs,** or inside an access that ends its run, so no running code has to be left. The store
  that starts a transfer sets the master's slot at its own instant and so ends the run ([a
  start](masters.md#a-start-at-the-writes-instant)); the wake-up sets the watches; the next run begins with them. An end
  is a wake-up, too.

### The slow version
- **A stepping version takes a memory inline behind the bias,** on a chip with a lazy master: before each inline site
  the emitter calls `BlockOut::unless_watched`, which writes `cmp dword [rsp + bias + 4], 0 ; jne`, to the site's call
  of the helper. There are three such places in Armv8-M's emitter, an access's and the two of an exception's frame. [The
  routines](../../architecture/access-site.md#the-routines) of small plain ranges would come before the helper, so
  `BlockOut::routines` answers none while slow code is written.
- **A cold copy takes none inline:** `BlockOut::map` answers no memory there. It runs behind an access that ended its
  run, so it is rare, and a watch may have been set in its own instruction, after the run took its bias.
- **On any other chip** both stay as they are.
- **Its helpers are a second table of ten.** Each compares the address with the hull of the watches, 4 instructions, and
  goes on to the helper as it is (`native.rs:728`, `:1115`) by a tail call. Inside the hull a cold function finds out by
  range, width, and direction whether the access meets a watch, has the bus catch up, and goes on the same way. So a
  block's helpers test nothing.
- **Entering it.** `Translator::run` (`lib.rs:502`) asks the bus once per run whether a watch stands, and writes the
  context's word `bias`: 2^62, or 0. A block is always entered with the word off its budget. While a watch stands the
  block's `sub r15, max ; js` (`BlockOut::begin`, `block.rs:1135`) then leads to the jump that the first stop there
  patched, or to the partial exit, where the engine compiles the version and patches it (`Engine::stepped`,
  `lib.rs:779`). Both exist, and the engine needs no other state.
- **Staying in it.** A version adds the word to the budget at its start, and takes it off before each way to another
  block (`chainable`, `:1247`; `exit_indirect`, `:1260`). So while a watch stands the next block's test fails too, and
  chains stay in the generated code. Otherwise the word is 0, and a stop costs two instructions more.
- **The budget's edge.** A run enters with at most 2^62 - 1, so a budget less the bias is always negative; and it is
  never below -2^62 - 2^24, an instruction's cost and a block's max under the least budget, far from a wrap. A run given
  more goes on in the same run: a `Step` exit ends the run only with its budget spent, as [the
  guarantee](../../architecture/exceptions.md#guarantees) says. By reading: `Engine::ended` answers `None` where time is
  left, the loop tests the time, and the next entry computes the budget and the context's end anew.
- **An exit is recognized by its reason.** `Partial`, `Unchained`, and `Miss` are the exits of a block's failed test and
  of a version's ways to another block: they always leave with the word off, and no other exit does. `Engine::exited`
  gives it back in their arm, so no other exit pays a test.
- **The cycles stay exact.** Inside a version the budget is the true one, so its deadline checks (`BlockOut::step`,
  `:1188`), an access's cycle, and every other exit are as they are. A block under a watch runs nothing but its test.
- **A run that starts inside a block** enters by the cache or the table of boundaries, as today (`code_of`,
  `lib.rs:864`). A boundary's entry takes no bias off, since the budget there is a version's.
- **A cold copy** serves both kinds of run, and starts with the budget its block left with.

### The catch-up
The framework calls the lazy master's **mover** with the chip's state, the region of the chip's bytes, the master's
standing watches, each with the place of its range in the region, and an instant. It moves every unit of the master due
at or before the instant. In this feature the mover is the test's; in feature 7 the framework's, which asks the model's
`done` and moves by the transfer's transform. The call keeps its shape.
- **It sets no output and no slot,** so it ends no run. What firmware can see besides the bytes (flags, lines, the half,
  the end) stays in the master's wake-ups.
- **The instant may lie before the last one's,** by up to 1 ps ([below](#who-looks-and-how-far)): then nothing is due.
- **A watch stands whole until its transfer ends.** A hit on bytes already moved finds nothing due and lands.
- **One instruction, one instant.** All accesses of an `LDM`, an `STM`, or a split access carry their instruction's
  first cycle, so after the first one's catch-up nothing is due for the others.
- **A hit that faults or is refused** has moved only what was due: nobody can tell.

**Who moves the last units.** Two rules, since only the master's own turn completes its instant:
- **Before the lazy master's own wake-up at `s`** the bus catches it up through `s`: an eager run would move the unit of
  `s` in this very wake-up.
- **Before a callback of its target and before a reaction on it,** which may stop, change, or start a transfer, the bus
  catches it up [by the turn's rule](#who-looks-and-how-far). A master listed earlier that stops it at `s` acts before
  the unit of `s` would move, so that unit must not move, then or later.

**The contract of a lazy master:** a callback or a reaction that stops or changes a transfer leaves a state in which the
mover moves nothing more of it. The watches still stand then, until the wake-up that the stop sets at its instant drops
them, and that wake-up catches up first. With a mover that goes on after a recorded stop, 99 of 1 500 toy chips differ;
with one that doesn't, none of 6 000 **[M]**. In a wake-up the master may count a transfer's end, stop it, or turn it
eager, and drop its watches in the same call: no unit due is left.

**And of a set:** the units due at or before the set's instant are done before it. So nothing is due in the rest of that
wake-up, and the looks need to begin only after it.

### Who looks, and how far
A unit moved at `s` is visible to a core's access at `s`. At one instant the models wake first, then the masters in the
list's order, then the core ([agenda](../../architecture/agenda.md#masters)). So something that looks while the wake-ups
of `s` run must not see a unit that an eager run would move after it. **While a watch stands the bus keeps the turn:**
the latest instant at which something woke or the core accessed, and the last slot that woke at it, or that all have. It
says nothing true before the first set, and needn't: nothing is due at a set's instant. A catch-up for something at `s`
goes:
- **through `s`** where the lazy master has had its turn at `s`: the wake-ups of `s` are complete, or a slot at or past
  the master's own has woken at `s`;
- **up to before `s`,** 1 ps less, else.

So a master that a core's store starts at `s` sees the lazy unit of `s`, since that store came after every wake-up of
`s`; and so does a master that the lazy one's own transfer arms again at `s`. The list's order alone would get these
wrong. An access marks its instant complete before its callback, and where it delivers or ends a run, each behind the
test that a watch stands.

**A catch-up by this rule is right at any time,** also where nothing looks, since nobody can tell that it ran. So while
a watch stands, the bus runs one before each delivery's reactions, without asking whether one of them is the lazy
master's.

| Who meets the watch | Where | Moves units due |
|---|---|---|
| the core's load and store; an exception's frame | the slow versions' helpers | at or before `s` **[M]** |
| the core's fetch | [below](#fetches-and-the-code-tracking) | at or before `s` **[M]** |
| host code after `CortexM::run_until` | before each return of a run, a halt's too, which [5d](stop-wakes.md) sends through the loop's wake-ups (`crates/sim-model-cortex-m/src/lib.rs:330`) | at or before the core's now; after a stop that is the stop's instant, which may lie before or after the instant returned **[M]** |
| host code after `Bus::wake(t)` | in it, after the wake-ups (`memory.rs:2899`); the run loop calls `wake_each`, which doesn't | at or before `t` **[M]** |
| a callback of the lazy master's own target | before the callback: `watched_general` (`memory.rs:2572`), `write_watched` (`:2424`) | by the rule **[M]** |
| the write callback of a flash, run by a core's store or a master's transfer | before the callback: `write_plain` (`memory.rs:2362`) for the core, `watched_general` for a master | by the rule **[M]** |
| a reaction on the lazy master | before a delivery's reactions: `waves` (`:1657`) | by the rule **[M]** |
| another master's transfer | before its leaf: `made` (`crates/sim/src/memory/master.rs:284`) | by the rule **[M]** |
| the lazy master's own wake-up | before it: `wake` of `master.rs` | at or before `s` **[M]** |
| a transfer of the same master | the master's own order at `s` can't be known by the bus | [conflicts](#transfers-in-conflict) **[M]** |

- **Before a flash's write callback** every lazy master is caught up by the rule: for a core's store at `s` through `s`,
  for another master's transfer as far as the turn says. Needed are the lazy transfers whose input lies in that target;
  the others may come along, since a catch-up can't be observed. So a unit that an eager run read before the write has
  the old bytes, and a later one the new, also where the callback changes bytes beside the written ones. A write into
  the watched input itself meets the watch as every write does; the catch-up is for the rest of the flash. Without it 93
  of 1 000 toy chips differ with a callback that stores another word too, and none with one that refuses the write,
  ignores it, or stores the word alone **[M]**.
- **No other function of the chip looks.** A `View` reaches the bytes of its own target alone, and a watch lies in no
  target with a read callback, a model, a master, or a reaction.
- **A call of `run_until` on a stopped core** wakes nothing and catches nothing up ([5d](stop-wakes.md#limits)). Host
  code that then reads a lazy transfer's buffer sees the units due at the stop's instant and no more, however late the
  instant it asked for: as an eager transfer, which stands still with the chip. The next units come with the first run
  after the resume.
- **Host code between runs** may use `Bus::view`, `fetch`, `==`, a clone, `drive`, and `Bus::read` and `Bus::write` at
  instants up to the core's now, or the last `Bus::wake`'s: nothing more is due there. At a later instant, such as the
  one that `run_until` returned after an earlier halt, `Bus::wake` comes first. Without it a read of plain bytes misses
  the later wake-ups, as today, and the later lazy units; and one that runs a callback takes its instant for complete
  and moves lazy units that an eager run hasn't moved.
- **A quick-path read** of the lazy master's registers runs no catch-up, so its callback changes nothing that the mover
  reads ([`quick-read-is-silent`](#invariants)).

### Transfers in conflict
Two transfers of one master conflict where one writes what the other reads or writes. **Both then run eagerly,** from
the instant at which the second starts: the master makes its own standing one eager, and sets no watch for the second.
Why: at an instant at which both move a unit, their order is the master's, which a catch-up of one of them can't keep.
No firmware of the study has such a pair.
- **What is compared is the ranges, but for a write into a flash the whole target.** Its callback may change any of the
  target's bytes. So a master that writes into a flash and reads the same flash lazily, anywhere in it, has a conflict.
- **The master finds it,** since it knows its eager transfers' ranges, too. In this feature that is the test's master,
  which knows its chip. In feature 7 it is the framework, which follows each start's ranges through the route and so
  knows the targets.
- **Transfers of two masters** need no conflict rule for a flash. The other master's write runs the callback after a
  [catch-up by the turn's rule](#who-looks-and-how-far), which knows both masters' order. Where the second master's
  range overlaps a watch, the bus refuses its set.

### Fetches and the code tracking
A catch-up before a fetch from a watched output isn't enough: the translator reads a block ahead of its instant, and a
later unit changes the code while it runs without any access. So **a fetch from a watched output makes the chip's lazy
transfers eager**:
1. `Fetching::fetch` (`code.rs:308`) finds that the bytes lie in a watched output, and notes it in the code tracking.
2. The run ends before the block runs, at the boundary where the core stands: the engine asks where it compiled one, and
   leaves the run no time (`run_with`, `lib.rs:837`). A run that compiles nothing asks nothing.
3. `TrackedBus::wake` (`lib.rs:226`) wakes what is due, then `Bus::make_eager` catches up, drops the watches, and calls
   `Lazy::eager`, where the master sets the slot of its next unit; the code gets a fresh key.
4. The next run translates the block from the bytes of its instant. From there on each unit is a master's store, which
   the tracking tests as it does today, by the stores of each wake-up.

**So a catch-up never changes translated code:** what the output held was discarded at the set, and what is fetched from
it later runs only once no watch stands. A catch-up's stores need no test against the code's ranges, and a load needs no
exit. `Bus::READS_CHANGE` stays as [5a2 leaves it](eager-engine.md#reads_change), also on a chip with a lazy master, and
no load's code grows.

## Interfaces
No item is for a peripheral's author: the API that starts a lazy transfer is feature 7's `Transfer`, from which the
framework sets the watches. `Step` doesn't change. What follows is the architecture's interface and the crates' own, the
latter `#[doc(hidden)]`.

**The architecture-facing interface of `sim`,** agreed by the human (2026-12-27; `unless_watched` 2026-12-28, its text
at the diff read). A stepping version needs `unless_watched` to keep its inline access where no watch stands: without it
an idle lazy master cost `2d-irq` 1.28 % and `ring-out` 0.44 % **[M]**:

```rust
pub struct Layout {
    // ... as today, and:
    /// What a stepping version and a cold copy have more on a chip with a lazy master
    /// ([`Bus::LAZY`](crate::memory::Bus::LAZY)); `None` on every other chip.
    pub slow: Option<Slow>,
}

/// The slow code of a chip with a lazy master: a stepping version's and a cold copy's.
#[derive(Clone, Debug)]
pub struct Slow {
    /// The addresses of the engine's access of each form that slow code calls, which finds out whether the access meets
    /// a watch.
    pub access: AccessTable,
    /// The offset from the context's base of the `u64` bias, what a stepping version's budget has more than a block's:
    /// 2^62 while a watch stands, else 0.
    pub bias: i32,
}

impl BlockOut {
    /// Starts the stepping version of a block whose most expensive exit costs `max`. A run enters it with the block's
    /// max, or the rest of it, taken off the budget already, and its first boundary ([`BlockOut::step`]) checks the
    /// deadline. Where the layout has slow accesses ([`Layout::slow`]), its first code gives the bias back to the
    /// budget, which each way to another block takes off again, and its accesses call them. Clobbers the host flags.
    pub fn begin_stepping(&mut self, max: BlockCycles);

    /// Starts the cold copy of an instruction of a block whose most expensive exit costs `max`: no code, since the copy
    /// is entered with the budget its block left with. Where the layout has slow accesses, its accesses call them.
    pub const fn begin_copy(&mut self, max: BlockCycles);

    /// Before a memory of [`BlockOut::map`] taken inline: in a stepping version of a chip with a lazy master, a jump to
    /// `to`, which calls the engine's access, while a watch stands; no code elsewhere. Clobbers the host flags.
    pub fn unless_watched(&mut self, to: DynamicLabel);

    /// The chip's memories, in the order the code tests them ([`Layout::map`]); none in a cold copy of a chip with a
    /// lazy master. Each inline access comes after [`BlockOut::unless_watched`].
    pub fn map(&self) -> &[MapRange];

    /// The context's words of the routines of the chip's small plain ranges, none where it has none, and none in
    /// slow code ([`Layout::slow`]).
    pub const fn routines(&self) -> Option<RoutineSlots>;
}
```

**What stays in feature 7,** of `sim::memory`:

```rust
/// A lazy master of a chip: one of [`Chip::MASTERS`] that leaves units undone until something looks.
pub struct Lazy<S> {
    /// The base of the master's target.
    pub master: u32,
    /// The master's lazy transfers are caught up and their watches gone: it goes on eagerly, and sets its slot, through
    /// the view, after the instant.
    pub eager: fn(&mut S, &mut View<'_>, Instant),
    /// What moves the master's units: the tests' door, below.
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
    /// The chip's lazy masters, none by default. A chip that lists none keeps its generated code. An entry that names no
    /// master of [`Chip::MASTERS`], or one that another names, doesn't compile.
    const LAZY: &'static [Lazy<Self::State>] = &[];
}

impl<C: Chip> Bus<C> {
    /// Whether the chip has a lazy master.
    pub const LAZY: bool;
    /// Whether a watch stands.
    pub const fn is_watched(&self) -> bool;
    /// Whether an access of at most a word at `addr`, aligned or not, may touch a watch.
    pub const fn is_near(&self, addr: u32) -> bool;
    /// The catch-up of a core's access of `width` at `addr`, where it meets a watch.
    pub fn meet(&mut self, addr: u32, width: Width, write: bool, at: Instant);
    /// The catch-up of every lazy master through `at`, for host code that looks at the bus between runs.
    pub fn catch_up(&mut self, at: Instant);
    /// The catch-up through `at`, after which every lazy transfer goes on eagerly ([`Lazy::eager`]).
    pub fn make_eager(&mut self, at: Instant);
}
```

Of `sim-engine`, for a core's loop: `TrackedBus::catch_up(&mut self, at: Instant)`. `sim::memory::Code`, which only
`Bus` implements, gains `fn fetch_meets(&self, addr: u32, width: Width) -> bool`.

**The tests' doors,** three, `#[doc(hidden)]`, since the test masters live in three crates' tests. The first two are on
the type that every callback gets, so the bus refuses a set on any view but a lazy master's, whose watches somebody
catches up. That a master calls them from its `wake` and `answer` alone has no type behind it
([`watch-between-runs`](#invariants)). No model reads another's state, and no `Step` is made for them:

```rust
impl View<'_> {
    /// A lazy transfer of the view's master starts, its units due by now done: the watches of its `output` and its
    /// `inputs`, all or none. Its number; `None` where the bus refuses them, such as a range in a target with a
    /// callback, a model, or a reaction, and on the view of any target but a lazy master's: the transfer then runs
    /// eagerly.
    #[doc(hidden)]
    pub fn watch(&mut self, output: Range<u64>, inputs: &[Range<u64>]) -> Option<u8>;
    /// The transfer `id` of the view's master ended: its watches go.
    #[doc(hidden)]
    pub fn release(&mut self, id: u8);
}
```

| Door | What feature 7 has in its place |
|---|---|
| `View::watch` | the framework's own call of the same set, with the output and the inputs of the `Transfer` that a master starts |
| `View::release` | the same at the transfer's end, by the framework |
| `Lazy::mover` | `done` and `transform`, the model's; the framework's mover, one function with `Mover`'s arguments, calls them |

Nothing else goes: the table, its set and its release, the catch-up's calls and their places, the rule of the turn, and
the slow version are what feature 7 starts from.

**Feature 7 also owns a target for the 2D kernels.** With `BenchDma`'s lazy stand-in, `2d-poll` and `2d-irq` take 86 and
85 % less than eager. But against the same lazy transfers with nothing watched they took 9 and 35 % more, nearly all of
it the stand-in's own move of the pixels **[M]**. The stand-in's other costs are for feature 7 too: a poll of its count
takes 51 instructions more than the eager `BenchDma`'s, which makes `message-poll` 8 % and `head` 10 % slower **[M]**.
They are outside this feature's bounds, since `BenchDma` stays eager here.

**This feature's user** is a test master in the tests of `sim`, `sim-engine`, and `sim-model-cortex-m`: a copier of
words, lazy or eager by a field of its state, one unit every few cycles. `BenchDma` stays eager until feature 7.

The prototype has these interfaces, but for `Slow`, a pair there, and `catch_up`'s name **[M]**.

## Invariants
- **`watch-between-runs`**, new: no run has both a site that skips the watches and a watch with a unit that comes due in
  it. Only a master's wake-up sets or releases one. It runs between two runs, or inside an access that finds a slot due
  (`wake_through`, `memory.rs:1799`), and that access ends the run (`:2572`). What its instruction still accesses runs
  in the cold copy, whose accesses test the watches, also those set in this instruction. The one access without a copy
  is an exception frame's ([limits](#limits)). No type carries it, nor that a master sets and releases from its `wake`
  and `answer` alone: both doors are on every view. The bus refuses a set on a view that isn't a lazy master's; a set
  from a lazy master's callback or reaction would stand in the run that goes on. Exit: stale bytes. Tests: the random
  programs; a start inside an `STM`.
- **`no-block-under-a-watch`**, new: while a watch stands, a block runs no code past its test of the budget: every way
  into one takes the bias off, and no budget less the bias reaches 0. No type carries it: a number in a register. Exit:
  stale bytes. Tests: the random programs; budgets around 2^60, 2^62, 2^63, and `u64::MAX`.
- **`inline-behind-the-bias`**, new: every memory that a stepping version takes inline comes after
  `BlockOut::unless_watched`. No type carries it: the emitter's calls. Exit: stale bytes. Tests: the random programs;
  without the jump 265 of 500 random programs change with their slicing **[M]**.
- **`bias-by-reason`**, new: an exit leaves with the bias off exactly where its reason is `Partial`, `Unchained`, or
  `Miss`. No type carries it: machine code. Exit: a wrong count of cycles. Tests: the same.
- **`mover-is-silent`**, new: a mover sets no output and no slot, and changes no byte but an output's and nothing
  observable of its master. No type carries it, since it gets the state. Exit: a run that goes on past an event. Tests:
  lazy against eager.
- **`no-view-of-a-watch`**, new: no function of the chip gets a view of a watched byte, but a flash's write callback,
  before which the bus catches up. `View` carries half of it, since it holds its own target's bytes alone; `BARE` and
  `SOURCE`, computed by the compiler from the chip's lists, the other half. Exit: a function that sees a unit too early
  or too late. Tests: a set in a target of each kind; the random chips.
- **`quick-read-is-silent`**, new: a read of the lazy master's registers on the quick path changes nothing that its
  mover reads. No type carries it, since a callback gets the state. Exit: units moved at the wrong instant. Tests: a
  poll of the count during a transfer, lazy against eager.
- **`stopped-moves-nothing`**, new: after a callback or a reaction that stops or changes a transfer, the mover moves
  nothing more of it. No type carries it: the test master's in this feature, the framework's mover from feature 7 on,
  which asks `done`. Exit: a unit too many. Tests: another master, and a reaction, that stop the transfer at a unit's
  instant.
- **`set-after-the-due`**, new: a master sets a watch when no unit of its transfer is due. No type carries it. Exit: a
  unit seen too late. Tests: the random chips.
- **`no-code-under-a-watch`**, new: no code that runs was translated from a watched output. Exit: stale code runs.
  Tests: the programs that a master rewrites.
- **A lazy master is one of the chip's masters,** and listed once: a compile-time check in `All`, as the lists of
  models, masters, and counts have, with a compile test for each message: "a lazy master is one of the chip's masters",
  "a master is listed as lazy at most once".

**The unsafe code:** the ten helpers and their one cold function make their references by `entered` (`native.rs:698`)
and drop them before the tail call, as `read` does.

## Limits
- **64 watches a bus.** `dmabench` needs at most 3 at once, a blend's **[M]**. `BenchDma`'s eight channels and its 2D
  unit need 19 at most, a DMA of 16 channels with a list each beside a 2D unit 51 **[E]**. Their number costs the code
  nothing. One past the room is refused, and its transfer runs eagerly, with the same observations.
- **A 2D area** is one range from its first byte to its last, the skipped bytes included. An access there catches up for
  nothing.
- **Every instruction checks the deadline** while a watch stands, and stores its flags.
- **An access of an exception's frame that wakes a master** has no copy, so the run goes on to its old end, as
  [today](../../architecture/agenda.md#limits), and it goes on in blocks: a watch set there is met from the next run on.
  Frames go to RAM, which runs no callback and so wakes nothing.
- **A transfer into or out of a target with functions** is eager, but for one out of a flash: a message RAM.
- **Two cores on one bus:** each core's run asks the bus, so both meet a watch. An access at an instant before the last
  catch-up sees the later bytes, as it does after an eager unit.
- **A lazy transfer into code that runs** is as slow as an eager one.

## Risks
- **Stepping gets slower on a chip with a lazy master,** by the bias's test before each inline access:
  `irqbench-systick-preempt` +0.4 % in all **[M]**.
- **The run loop's shape.** 5a2 keeps `TrackedBus::wake` out of the loop's line and shares `woken` with `wake_asleep`.
  In the line, the same few tests cost up to 15 instructions a turn more, by the registers they took **[M]**. So the
  turn to eager goes into `wake` alone, after `woken`, behind a test of the code tracking's flag. `wake_asleep` needs
  none: a sleeping core fetches nothing, and the flag is taken at the first `wake` after the run that set it. The run
  after a sleep picks the slow code as every run does, in `Translator::run`.
- **One set of the masters' and the models' leaves.** A second one, for the time under a watch, kept the compiler from
  inlining a model's only caller and cost `list` 1.6 % **[M]**. Only the loop over the wake-ups and the master's own
  steps are there twice, by a constant parameter.
- **A start and a fetch at once.** Making transfers eager sets the master's slot. An early prototype did it before the
  wake-ups due, and lost a start that waited in the slot: 34 of 3 000 programs differed **[M]**. After them, none does.
- **A new way to look at the bus** that forgets the catch-up shows stale bytes; a debugger will be one more.
- **A new way out of a version** to another block that forgets the bias would run that block's sites. There are two,
  both in `BlockOut`.

## Mechanisms, and what goes
| Added | Replaces |
|---|---|
| the table of watches, `Lazy` | nothing; no transfer is lazy today |
| `All::BARE` and `All::SOURCE`, the targets that may hold an output and an input | nothing: today nobody asks |
| how far the wake-ups of an instant are, in the agenda | nothing: today nobody looks at another's future bytes |
| the bias in the context | nothing: a watch uses the budget's test and the stepping version |
| the ten helpers that test the watches | the inline accesses of stepping versions and cold copies, on a chip with a lazy master |
| the end of a run at a fetch from a watched output | nothing; it stands in place of `READS_CHANGE` on chips with a lazy master, which was planned |

## Tests that decide "done"
- **Random programs,** lazy against eager, each whole and in random slices, with registers, cycles, lines, and memory
  compared at every slice and at every halt: loads and stores of each width, unaligned ones, `LDM`, `STM`, `LDRD`,
  starts, stops, conflicts, and a `BKPT` in the middle, past which the host resumes. The prototype, on `BenchDma`: 3 000
  programs, 33 614 hits, 14 550 halts, no difference. So do 3 000 more, whose stores and transfers go into the flash,
  too. Its halts wake by 5d's own loop. With no watch in the code they differ, so the test can fail **[M]**
  ([rndwatch.rs](spikes/watches/rndwatch.rs)).
- **Programs that a master rewrites** while they run, from instructions in a RAM: 3 000, 54 950 sets, 31 228 transfers
  made eager, no difference **[M]**.
- **Who looks at the very instant:** random operations on a toy chip with no core, a grid of half a unit: two lazy
  copiers, each with a slot of its own; a third master in every place of the list, which reads and writes watched bytes
  and also writes a copier's register, a start or a stop, at a unit's instant; a reaction on a copier that starts or
  stops it. Sources and destinations also lie in a target with a callback, a model, and a reaction: refused, eager,
  equal. Sources also lie in a flash whose write callback stores the word and another one, which the third master and
  the core write. The driver wakes the bus only where a run ends, as a core's loop does: one that woke it at each step
  hid a missing mark. The prototype: 2 000 seeds in three orders of the masters, 96 473 sets and 184 711 refused, no
  difference **[M]** ([order.rs](spikes/watches/order.rs)). Of 1 500 chips differ **[M]**: 175 with every catch-up
  through `s`; 343 with the list's order alone, no access marking its instant; 680 with no catch-up before a delivery's
  reactions; 99 with a mover that goes on after a recorded stop; 155 with no refusal of a target with functions. With no
  catch-up before the master's own wake-up the first one fails.
- **Writes into a flash that a lazy transfer reads:** a toy master of two channels, one that copies out of the flash,
  lazy, and one that copies into it, eager, on one grid of instants and in either order of the channels; another master,
  listed before and after, and the core write into the flash, too. Four flashes: one whose callback refuses a write, one
  that ignores it, one that stores the word, one that stores it and another one beside it. The prototype: 2 000 chips
  each, no difference **[M]** ([flash.rs](spikes/watches/flash.rs)). With conflicts found by the ranges alone 48 differ,
  all of the last kind; with none found, 348 and 646 of the two that store.
- **A small RAM,** 1 KiB, which the routines serve, under a watch: loads, stores, `LDM`, `STM`, and unaligned loads
  after 0 to 79 NOPs, whole and cut at every cycle and every seventh: 2 400 runs, half with the source in the flash, no
  difference **[M]**; with the routines left in slow code, 578 differ **[M]** ([small.rs](spikes/watches/small.rs)).
- **The budget's edge:** a start, an access, and a halt at 34 cycles, at the budgets of `bias-by-reason`: 34 cycles each
  **[M]**. That a `Step` exit with time left goes on holds [by reading](#the-slow-version): no test spends 2^62 cycles.
- **Halts** 0 to 23 instructions after a start, and `SVC` frames in and beside a running output, 60 programs, whole and
  in slices of 3 cycles: equal **[M]** ([rd.rs](spikes/watches/rd.rs), the design read's).
- **By hand, on a toy chip:** the first and last byte of a watch and the bytes beside them, in each width; a split
  access across either edge; a unit due at the access's instant and one 1 ps later; a store whose next instruction reads
  the first unit; an `STM` whose first word starts the transfer and whose later words lie in its source and its output;
  an access that hits and also ends the run; a hit in a cold copy; a read of a source, which runs no catch-up; a set on
  a view that isn't a lazy master's, refused; a watch set while the core sleeps, and the first run after it.
- **The versions:** a watch set where the run stands inside a block, at a block that has a version and one that has
  none; out of a version by a chained, an indirect, and a raising exit, each into a loop whose every round reads the
  running output: each read hits, by the bus's count of catch-ups, and gives the eager value; a release, after which the
  count stands still and the values stay right.
- **The refusals,** each for an output and for an input, each followed by the eager transfer: a target with a callback
  elsewhere in it, with a model, with a reaction, with the master's own slot; an output in a flash, while an input there
  is set; an input in a flash that also has a read callback, a model, or a connection from or to it; a range over two
  bare targets side by side; one that begins in a bare target and ends in one with functions; one past the backed bytes;
  a conflict of each kind; the 65th. And one that isn't refused: a target that only produces a signal.
- **Two cores on one bus,** each with its translator: one starts the transfer, the other reads its output.
- **No allocation** in a set, a release, a hit, and a run under a watch once warm.
- **The benchmarks:** `./x bench` against the commit before this feature, `dmabench`'s rows among them, then with a lazy
  master listed in the bench machine by a patch that isn't committed; both ways of [the goal's table](#goal), and
  `cycles.py`.

**Tests of others that change,** approved by the human (2026-12-28): three literals of `Layout` gain `slow: None`, in
`block.rs`'s own tests, and in `sim-arch-armv8m`'s `translate/tests.rs` and `translate/tests/site.rs`. No expected value
changes. With them the unit and documentation tests of `sim`, `sim-engine`, `sim-arch-armv8m`, and `sim-model-cortex-m`
pass on the prototype with no lazy master **[M]**.

## Texts that become false
| Where | Its new text |
|---|---|
| `exceptions.md`, "writes a `jmp` to the version's first boundary" | "writes a `jmp` to the version's start" |
| `exceptions.md`, "**No check at its start.**" | "**No check at its start.** Both ways in, the patched NOP and a boundary's entry, find the budget the block's, but for the bias: on a chip with a lazy master the version's first instruction, before its first boundary, gives back what a watch took off a block's budget, 0 while none stands. A boundary's entry comes after it. Its max is the block's." |
| `exceptions.md`, "leaves by `ExitReason::Step`, which ends the run with its budget spent" | "leaves by `ExitReason::Step`, which ends the run where its budget is spent; a budget past the most a run's code counts at once goes on" |
| `BlockOut::begin_stepping`, rustdoc | [above](#interfaces) |
| `gamma::skip` on a cold copy's end exits (`exit_raise` of `emitter.rs`; `translate_copy` of `translate/mod.rs`), "no test can observe the difference" | the skips go. On a chip with a lazy master a copy that left by its raise exit, which is chainable, would get back a bias that nobody took off: a wrong count of cycles, which the test of a hit in a cold copy sees |
| `Engine::compile` (`lib.rs:737`), "its host address, where a version's first boundary is" | "its host address, where a version starts: on a chip with a lazy master the code that gives the bias back, then its first boundary" |
| `Engine::stepped` (`lib.rs:774`), "writes a jump to its first boundary" | "writes a jump to its start" |
| `ExitReason::Partial` (`block.rs:193`), "a jump to the version's first boundary" | "a jump to the version's start" |
| `access-site.md`, `access-in-run` | after "a side exit that leaves the budget negative fails the next block's check, so no access runs there": "While a watch stands every block's check fails, by the bias, and a version's accesses run with the bias given back." "The budget is a host register of generated code" stays |
| `access-site.md`, "The site" and "The routines" | "On a chip with a lazy master a stepping version tests the context's bias before the site, and calls a helper that tests the watches where one stands; a cold copy calls it for each access; neither has the routines." |
| `Engine::place` (`lib.rs:817`), the skip's reason "a copy's access 81 bytes" | the least measured again on a chip with a lazy master, whose copies have no inline access. On the bench machine an `STM` of 12 words has a copy of 2 112 bytes, 176 an access **[M]**, still past the 64 that an entry has |

`translator.md` ("The budget"), `memory.md`, `agenda.md` ("Masters", the turn), and `coding-guidelines.md` (the hot
paths) gain what this note adds.

## Steps
One author's work: about 450 lines of code in `sim`, `sim-engine`, and `sim-arch-armv8m` **[E]**, and the tests.
1. The table, its set and its refusals, the list with its compile-time checks, and the test master, in `sim`.
2. The slow version with its helpers, on a chip with a lazy master; `./x bench` with one listed.
3. The bias; hits by the core; the random programs and the budgets.
4. Fetches: the run's end, `make_eager`, and the programs that a master rewrites.
5. The turn, the other writers, two lazy masters, and host code; `./x memcheck`, the docs.

## Decisions
The human's, 2026-12-28:
- **A set refuses a range, the output or an input, in a target that has a callback, a model, or a reaction,** and the
  transfer runs eagerly. Lazy transfers exist only between plain bytes with nothing attached. Why: a function that an
  eager transfer of the same master ran at a lazy unit's instant saw that unit too early; that limit goes, and with it
  the catch-ups before a model's functions. Eager is the reference, so a refusal is always right.
- **An input may lie in a target whose only functions are write callbacks,** a flash; an output there stays refused.
  Why: reading such a target runs none of its functions, so nothing can observe the difference, and copies out of flash
  are common in firmware: Cube's `DMA_FLASHToRAM` for the STM32U5, a blend of two images ([study](study/hal.md)).
  `2d-poll`, whose icons lie in flash, takes 86 % less than eager and not 61 %: 2.8 times as fast **[M]**. It adds a
  [second constant](#setting-and-releasing), a [catch-up before such a callback](#who-looks-and-how-far), and a
  [conflict by the whole target](#transfers-in-conflict); no limit comes back.
- **The hidden list `Chip::LAZY` names the lazy masters,** with two compile-time checks: each is one of the chip's
  masters, and listed once. Why: `Master` stays as it is until feature 7 knows where `done` and `transform` live; it
  decides whether `lazy` becomes a field of `Master`, with `Transfer`.
- **`irqbench`'s bound:** 1 % on a chip with no lazy master and 2 % on one that lists one are a trigger. A row above it
  passes only if the author shows, by function, that the instructions this feature adds per turn of `run_until` stay
  **under 16 with none listed and under 32 with one**. They are counted against the tree before the feature: the sum of
  the functions that rose, over the turns, with no function that fell taken off. A row that got faster is no margin
  either. Why these numbers: a turn of `systick-wfi`, the cheapest, is 1 631 instructions, so 16 and 32 are its 1 and 2
  %, so a rise of that row past the trigger with fewer instructions than that comes from the compiler's layout. The
  prototype's worst row, `systick-preempt`, adds 14 and 26, `systick-wfi` 3 and 12 **[M]**: 2 and 6 instructions of
  room, a register's spill or two. The author states the final code's own numbers.
- **Host time:** without DMA, CoreMark and Embench's median within ±1 %, from interleaved rounds of `cycles.py` on a
  quiet machine, valid only where the median of the twice-run tree's noise is at most 1 %. The eager DMA: the median of
  the ten kernels at most 1 % more, and every row above 2 % named in the author's report with what was found. Why: a
  single kernel moves by several percent with the code's place in memory.
- **Hidden and `pub` counts as no public API** until feature 7: `Chip::LAZY`, `Lazy`, `Watch`, `Mover`, and the doors
  `View::watch` and `View::release`. Why: the tests of other crates need them, and feature 7 publishes its own.
- **`BlockOut::unless_watched`** joins the architecture's interface, its exact text at the diff read. Why: the stepping
  version keeps its inline access where no watch stands ([interfaces](#interfaces)).

The human's, 2026-12-27:
- **The single slow version is the mechanism.** On a chip with a lazy master, a block's stepping version takes every
  access through a helper that tests the watches while one stands, and it alone runs then, entered through the block's
  budget check. Why: it reuses the stepping version, it adds the least, no access of a block costs more where no watch
  stands, and its cost in host time without DMA doesn't show. [What was measured and rejected](#the-design-in-short),
  with its numbers: the limit read from the context, the second engine, the flush, the flag and the hull, and the
  patched immediates.
- **The bounds, against the tree before this feature,** are [the goal's](#goal): with the generated blocks unchanged,
  `irqbench`'s rows up to 1 % on a chip with no lazy master and up to 2 % on one that lists one, every other row,
  `dmabench`'s too, up to 0.4 %. Why: the engine's code around each run is one for every chip.
- **No public API for a peripheral's author.** The field of `Layout` and the start of a version and of a copy are the
  architecture's interface and agreed as [listed](#interfaces). Why: feature 7's `Transfer` says once what a transfer
  is, and the framework derives the watches from it.
- **Watches stay out of `Step`,** and this feature builds only what stays in feature 7, but for the tests' three doors.
  Why: nothing is built to be deleted.
- **A run that ends by a halt first runs the wake-ups due up to the halt's instant,** for eager and lazy alike. It is
  [feature 5d](stop-wakes.md), before this one. Why: on hardware a DMA doesn't stop at the core's breakpoint. Without it
  an eager run lacks the units that came due in the halting instruction, and a lazy one shows them.
- **A running lazy transfer may turn eager,** at a fetch from its output and at a conflict with another transfer. Why: a
  catch-up alone isn't enough at a fetch, since later units change code that is translated already; and eager is the
  reference, so it is always right.
- **The watches don't shrink.** Why: while one stands every access takes the helper anyway, so shrinking would save only
  a catch-up that finds nothing due.
- **A chip with a lazy master doesn't set `READS_CHANGE`.** Why: with the turn to eager a catch-up never changes
  translated code, so no load needs an exit.
- **Built after features 5a2 and 5d.** Why: 5a2 changes the helpers and `TrackedBus::wake` too, and 5d the end of a run.

The human's from before, which this rests on:
- The framework owns the watches, and `MemoryView::RANGES` stays constant (2026-12-19).
- Lazy transfers are for copies and the 2D unit, with no break-even switch; the eager path is the speed target
  (2026-12-19).
- A unit at an instant is visible to a core's access at it (2026-12-25).
