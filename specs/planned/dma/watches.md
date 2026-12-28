# Feature 6: watches

Status: design note; design read's fourteen findings in, decided by the human (2026-12-27); a second read of its changed
parts is next. Milestone: [dma](README.md). Builds on [feature 5a2](eager-engine.md), [feature 4c](faulted-load.md), and
[feature 5d](stop-wakes.md). Concept: [watches](concept.md#watches). Every `file:line` is at d9c5a44e6; `memory.rs` is
`crates/sim/src/memory.rs`, `block.rs` is `crates/sim/src/exec/block.rs`; `lib.rs`, `code.rs`, and `native.rs` are
`crates/sim-engine/src/`'s. **[M]** marks what the prototype measured or ran ([its
results](spikes/watches/results.txt)), **[E]** an estimate, **[U]** what nobody verified. Costs are host instructions
under callgrind, but where they are cycles.

## Goal
A lazy transfer leaves its units undone until something looks. A **watch** is a range of plain bytes whose accesses
first run a **catch-up**, which moves every unit due by then. So the core, another master, a model, and host code see
the bytes that an eager transfer would have left at that instant. Done when:
- on a test chip with a lazy master, every observation equals the same chip's with the transfer eager, whole and at
  every slicing: seeded programs with accesses in, beside, and across the watched ranges, with halts in the middle, and
  with code in them;
- the bounds below hold against 5a2's commit, and the author's report gives the margin of each on the final code, by
  `./x bench` and by host time (`cycles.py` of the evidence, for CoreMark and Embench);
- no stored cycle, trace, or ELF changes, `./x gate` passes, and so does `./x memcheck -p sim-engine`, since `native.rs`
  gets new `unsafe` code.

| Against 5a2's commit | A chip with no lazy master: the bench machine as it is | A chip that lists one that starts nothing: a patch that isn't committed |
|---|---|---|
| the generated code | unchanged, 69 of 69 | the blocks unchanged; stepping versions and cold copies change |
| `irqbench`'s windows | up to 1 % (**[M]** at most 0.0 %, `systick-poll` and `svc-call`) | up to 2 % (**[M]** +0.7 %, `systick-preempt`) |
| every other window | up to 0.4 % (**[M]** +0.12 %, `membench-arrays-cipher`) | up to 0.4 % (**[M]** +0.16 %, the same) |
| host cycles, CoreMark and Embench | | within the noise of two runs of one build (**[M]** CoreMark +0.2 %, Embench's median -0.7 %, on a loaded machine whose own noise was 1 to 8 %; the instructions are the same to 0.1 %) |

**The cost on a chip with no lazy master is in the engine's Rust around each run,** not in generated code: the engine
doesn't know the chip's type. The percentages are of the prototype against its own tree before this feature; its engine
is feature 5's prototype, so they say what to expect, not what the final code gives. `systick-wfi` and `pendsv-switch`
got 3 to 5 % faster there, most likely by how the compiler lays out the run loop **[U]**, so nobody may count on it; one
change earlier the same design had `systick-wfi` at +1.5 and +3.0 % ([risks](#risks)). The draft before the design read
gave +1.1 % for a listed master against its own tree with none, and 1.94 % against the tree before the feature, 0.06
points below the bound.

Out: the transfer's description, `Progress`, the bulk move, and `BenchDma`'s lazy form, which are feature 7's.

## The design in short
The engine has two versions of a block already: the block, and its [stepping
version](../../architecture/exceptions.md#the-stepping-version), compiled where a block's most expensive exit doesn't
fit the budget. A block's first instructions test the budget and lead there. **While a watch stands, that test fails for
every block, so the core runs on stepping versions alone. And a stepping version takes no memory inline: every access
goes through the helper, which tests the watches.** One fast version, one slow one, no third.

```text
 no watch                                    a watch stands: a block's budget is the bias less
 block: sub r15, max ; js ──► goes on        block: sub r15, max ; js ──taken──► the patched jump
        │ accesses inline                                                              ▼
        ▼                                                        its stepping version: add r15, [bias]
 next block                                                      each instruction: its check of the deadline
        │ the deadline falls inside                              each access: the helper ─► near a watch?
        ▼                                                                                      │ yes: catch-up
 its stepping version, as today                                  sub r15, [bias] ─► next block, whose test fails
```

**Why this form.** Three were measured in full ([the forms](spikes/watches/forms.md)), more in part:

| Form | Programs without DMA | `copy`, whose transfers are lazy | Verdict |
|---|---|---|---|
| the slow version | blocks unchanged; host cycles in the noise **[M]** | +1 to +3 % **[M]** | chosen |
| the site's limit read from the context, set to 0 by a watch | under 1 % in instructions, but 2.4 % more host cycles in Embench's median, 3.1 % in CoreMark, up to 10.3 % **[M]**: the compare and its jump no longer fuse, and there is one load more, which is what made the limits immediates | +8.6 % **[M]** | costs every program, for good |
| a second engine with no fast path | as the slow version **[M]** | +5.4 % **[M]** | a second arena, tables, and entry for what the stepping version has |
| a flush at each change | none | 26 times as long **[M]** | grows with the firmware's code |
| a flag, or the watches' hull, tested at each site | CoreMark +9.6 and +18.9 % **[M]** | +8.8 and +6.5 % **[M]** | costs every program |
| the immediates patched in place | none | 11 000 to 37 000 a change **[E]** | grows with the code |

**With the design read's fixes** in the prototype, against the same bound in an older tree, `copy` is at -0.7 % and the
seven eager kernels at -2.3 to 0.0 %. `2d-poll` and `2d-irq` are at +9 and +35 %, where the form alone had +2 and +23 %:
that is the stand-in's own move of the pixels, but for about 19 instructions more at a hit; the generated code and the
helpers cost the same **[M]**.

## How it works
### Setting and releasing
- **The bus holds the watches,** in a table that is allocated only where the chip has a lazy master. A transfer's
  watches are its output's and its inputs', set together or not at all, and dropped together at its end.
- **A set is refused** where a range isn't wholly in one target's plain bytes, plain for reads for an input, such as
  flash, and for writes for an output; where a range overlaps a standing watch and either is an output; and past the
  table's 64. The master then runs the transfer eagerly.
- **An output counts as stored** when it is set: it goes to the function that takes each store of a wake-up
  (`Bus::wake_each`, `memory.rs:2908`), so translated code that it overlaps is discarded (`Code::stored`,
  `code.rs:143`).
- **Watches change between runs,** or inside an access that ends its run, so no running code has to be left. The store
  that starts a transfer sets the master's slot at its own instant and so ends the run ([a
  start](masters.md#a-start-at-the-writes-instant)); the wake-up sets the watches; the next run begins with them. An end
  is a wake-up, too.

### The slow version
- **It takes no memory inline** on a chip with a lazy master. While `BlockOut` writes a stepping version or a cold copy
  there, `BlockOut::map` answers no memory and `BlockOut::routines` no routine. So the emitter writes the helper's call
  alone, for an access, for the small plain ranges that [the routines](../../architecture/access-site.md#the-routines)
  serve, and for an exception's frame, with no change of its own. On any other chip versions stay as they are.
- **Its helpers are a second table of ten.** Each compares the address with the hull of the watches, 4 instructions, and
  goes on to the helper as it is (`native.rs:728`, `:1115`) by a tail call. Inside the hull a cold function finds out by
  range, width, and direction whether the access meets a watch, has the bus catch up, and goes on the same way. So a
  block's helpers test nothing.
- **Entering it.** `Translator::run` (`lib.rs:502`) asks the bus once per run whether a watch stands, and writes the
  context's word `bias`: 2^63 - 2^23, or 0. A block is always entered with the word off its budget. While a watch stands
  the block's `sub r15, max ; js` (`BlockOut::begin`, `block.rs:1135`) then leads to the jump that the first stop there
  patched, or to the partial exit, where the engine compiles the version and patches it (`Engine::stepped`,
  `lib.rs:779`). Both exist, and the engine needs no other state.
- **Staying in it.** A version adds the word to the budget at its start, and takes it off before each way to another
  block (`chainable`, `:1247`; `exit_indirect`, `:1260`). So while a watch stands the next block's test fails too, and
  chains stay in the generated code. Otherwise the word is 0, and a stop costs two instructions more.
- **The budget's edge.** The bias is the most that any budget less any block's max still carries without a wrap, and the
  most a run enters with is one less. So a block's test fails at every budget. A run given more goes on in the same run:
  a `Step` exit ends the run only with its budget spent (`Engine::ended`), as [the
  guarantee](../../architecture/exceptions.md#guarantees) says.
- **An exit is recognized by its reason.** `Partial`, `Unchained`, and `Miss` are the exits of a block's failed test and
  of a version's ways to another block: they always leave with the word off, and no other exit does. `Engine::exited`
  gives it back in their arm, so no other exit pays a test.
- **The cycles stay exact.** Inside a version the budget is the true one, so its deadline checks (`BlockOut::step`,
  `:1188`), an access's cycle, and every other exit are as they are. A block under a watch runs nothing but its test.
- **A run that starts inside a block** enters by the cache or the table of boundaries, as today (`code_of`,
  `lib.rs:864`). A boundary's entry takes no bias off, since the budget there is a version's.
- **A cold copy** has no inline access either, so it serves both kinds of run, and starts with the budget its block left
  with.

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

**Who moves the last units.** The bus catches a lazy master up through `s` before each operation at `s` that may change
that master's state: its wake-up, a callback of its own target (but a read on the quick path, which changes nothing that
the mover reads), and a reaction on it. So the state still describes the transfer as it ran up to `s`. After it the
master may stop the transfer, count its end, or turn it eager, and drop its watches in the same call; no unit due by `s`
is left. A master that stops a transfer in a write's callback drops the watches in the wake-up that it sets at that
instant.

### Who looks, and how far
A unit moved at `s` is visible to a core's access at `s`. At one instant the models wake first, then the masters in the
list's order, then the core ([agenda](../../architecture/agenda.md#masters)). So something that looks while the wake-ups
of `s` run must not see a unit that an eager run would move after it. **The bus keeps how far the wake-ups are:** the
latest instant at which something woke or the core accessed, and the last slot that woke at it, or that all have. A
catch-up for something at `s` goes:
- **through `s`** where the lazy master has had its turn at `s`: the wake-ups of `s` are complete, or a slot at or past
  the master's own has woken at `s`;
- **up to before `s`,** 1 ps less, else.

So a master that a core's store starts at `s` sees the lazy unit of `s`, since that store came after every wake-up of
`s`; and so do a model whose slot a reaction sets at `s` in the store's delivery, and a master that the lazy one's own
transfer arms again at `s`. The list's order alone would get these wrong. An access marks its instant complete before
its callback looks, and where it delivers or ends a run, always on a cold path or behind the test that a watch stands.

| Who meets the watch | Where | Moves units due |
|---|---|---|
| the core's load and store; an exception's frame | the slow versions' helpers | at or before `s` **[M]** |
| the core's fetch | [below](#fetches-and-the-code-tracking) | at or before `s` **[M]** |
| host code after `CortexM::run_until` | before each return of a run, a halt's too, which [5d](stop-wakes.md) sends through the loop's wake-ups (`crates/sim-model-cortex-m/src/lib.rs:330`) | at or before the return **[M]** |
| host code after `Bus::wake(t)` | in it, after the wake-ups (`memory.rs:2899`); the run loop calls `wake_each`, which doesn't | at or before `t` **[M]** |
| a callback that an access runs, on a target that backs bytes | before the callback: `watched_general` (`memory.rs:2572`), `read_watched` (`:2403`), `write_watched` (`:2424`), and the plain leaves of a range with callbacks | by the rule **[M]** |
| a model's wake-up or reaction, on a target that backs bytes | `wake_instant` (`:1900`), `react_wave` (`:1704`) | by the rule **[M]** |
| another master's transfer | its leaf, `StepLeaf` (`crates/sim/src/memory/master.rs:310`) | by the rule **[M]** |
| the lazy master's own wake-up, callback, or reaction | before it: `wake` of `master.rs`, the leaves, `react_wave` | at or before `s` **[M]** |
| a transfer of the same master | the master's own order at `s` can't be known by the bus | [conflicts](#transfers-in-conflict) **[M]** |

- **Host code between runs** may use `Bus::view`, `fetch`, `==`, a clone, `drive`, and `Bus::read` and `Bus::write` at
  instants up to the last `run_until`'s or `Bus::wake`'s: nothing more is due there. A `Bus::read` at a later instant
  with no `Bus::wake` before it sees neither later wake-ups, as today, nor later lazy units.
- **A model's `View` reaches its own target's bytes alone,** so the test is whether the target's bytes overlap a watch,
  not which byte the callback takes. For a target of no bytes, as every bench peripheral, it folds away.

### Transfers in conflict
Two transfers of one master conflict where one writes what the other reads or writes. **Both then run eagerly,** from
the instant at which the second starts. The master finds the conflict, since it knows its eager transfers' ranges too,
and makes its own standing one eager; the bus's refusal is what a second master's transfer meets. Why: at an instant at
which both move a unit, their order is the master's, which a catch-up of one of them can't keep. No firmware of the
study has such a pair.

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

**The architecture-facing interface of `sim`,** agreed by the human (2026-12-27):

```rust
pub struct Layout {
    // ... as today, and:
    /// On a chip with a lazy master ([`Bus::LAZY`](crate::memory::Bus::LAZY)): the addresses of the engine's access of
    /// each form that a stepping version and a cold copy call, which have no other access there, and the offset of the
    /// `u64` bias, what a stepping version's budget has more than a block's: 0 while no watch stands. `None` on every
    /// other chip, whose versions access memory as the blocks do.
    pub slow: Option<(AccessTable, i32)>,
}

impl BlockOut {
    /// Starts the stepping version of a block whose most expensive exit costs `max`. A run enters it with the block's
    /// max, or the rest of it, taken off the budget already, and its first boundary ([`BlockOut::step`]) checks the
    /// deadline. Where the layout has slow accesses ([`Layout::slow`]), its first code gives the bias back to the
    /// budget, which each way to another block takes off again, and its accesses call them. Clobbers the host flags.
    pub fn begin_stepping(&mut self, max: BlockCycles);

    /// Starts the cold copy of an instruction of a block whose most expensive exit costs `max`: no code, since the copy
    /// is entered with the budget its block left with. Its accesses are a stepping version's.
    pub const fn begin_copy(&mut self, max: BlockCycles);

    /// The chip's memories, in the order the code tests them ([`Layout::map`]); none while the code written has slow
    /// accesses alone ([`Layout::slow`]).
    pub fn map(&self) -> &[MapRange];

    /// The context's words of the routines of the chip's small plain ranges, none where it has none, and none while the
    /// code written has slow accesses alone.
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

**The tests' doors,** three, `#[doc(hidden)]`, since the test masters live in three crates' tests. A test master calls
the first two on its own view, from its `wake` and `answer` alone, as it sets its slot; so no model reads another's
state, and no `Step` is made for it:

```rust
impl View<'_> {
    /// A lazy transfer of the view's master starts: the watches of its `output` and its `inputs`, all or none. Its
    /// number; `None` where the bus refuses them: the master then runs the transfer eagerly.
    pub fn watch(&mut self, output: Range<u64>, inputs: &[Range<u64>]) -> Option<u8>;
    /// The transfer `id` of the view's master ended: its watches go.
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

**This feature's user** is a test master in the tests of `sim`, `sim-engine`, and `sim-model-cortex-m`: a copier of
words, lazy or eager by a field of its state, one unit every few cycles. `BenchDma` stays eager until feature 7.

The prototype has these interfaces, but for `catch_up`'s name **[M]**.

## Invariants
- **`watch-between-runs`**, new: no run has both a site that skips the watches and a watch with a unit that comes due in
  it. Only a master's wake-up sets or releases one. It runs between two runs, or inside an access that finds a slot due
  (`wake_through`, `memory.rs:1799`), and that access ends the run (`:2572`). What its instruction still accesses runs
  in the cold copy, whose accesses test the watches, also those set in this instruction: so a unit due at the start's
  own instant is seen too. The one access without a copy is an exception frame's ([limits](#limits)). No type carries
  it. Exit: stale bytes. Tests: the random programs; a start inside an `STM`.
- **`no-block-under-a-watch`**, new: while a watch stands, a block runs no code past its test of the budget: every way
  into one takes the bias off, and no budget less the bias reaches 0. No type carries it: a number in a register. Exit:
  stale bytes. Tests: the random programs; budgets around 2^61, 2^62, 2^63 - 2^23, 2^63, and `u64::MAX`.
- **`bias-by-reason`**, new: an exit leaves with the bias off exactly where its reason is `Partial`, `Unchained`, or
  `Miss`. No type carries it: machine code. Exit: a wrong count of cycles. Tests: the same.
- **`mover-is-silent`**, new: a mover sets no output and no slot, and changes no byte but an output's and nothing
  observable of its master. No type carries it, since it gets the state. Exit: a run that goes on past an event. Tests:
  lazy against eager.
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
- **At one instant a master's lazy units come before its eager ones.** A model that an eager transfer of the master arms
  at `s`, and whose own bytes a lazy transfer of the same master writes, sees the unit of `s`, whatever the master's own
  order. No other observer can tell: a transfer's own reads and writes meet the [conflicts](#transfers-in-conflict).
- **Two cores on one bus:** each core's run asks the bus, so both meet a watch. An access at an instant before the last
  catch-up sees the later bytes, as it does after an eager unit.
- **A lazy transfer into code that runs** is as slow as an eager one.

## Risks
- **Stepping gets slower on a chip with a lazy master,** since its accesses take the helper: +1.4 % against the same
  tree with none listed on `irqbench-systick-preempt`, whose runs end inside blocks **[M]**.
- **The run loop's inlining.** The windows of `irqbench` move by several percent with the shape of three functions
  **[M]**. A second call of `TrackedBus::wake` in `run_until` took it out of the loop's line; moving it to a function of
  its own, marked cold, took `systick-wfi` from +2.3 to +1.5 %, with two smaller changes. It stood in for 5d there; 5d
  itself adds no call, since its stop goes back to the loop's top. Dropping a second state beside the bias word, and the
  test of it at every exit, took it to -5.4 %. So the author looks at these windows first.
- **A start and a fetch at once.** Making transfers eager sets the master's slot. An early prototype did it before the
  wake-ups due, and lost a start that waited in the slot: 34 of 3 000 programs differed **[M]**. After them, none does.
- **A new way to look at the bus** that forgets the catch-up shows stale bytes; a debugger will be one more.
- **A new way out of a version** to another block that forgets the bias would run that block's sites. There are two,
  both in `BlockOut`.

## Mechanisms, and what goes
| Added | Replaces |
|---|---|
| the table of watches, `Lazy` | nothing; no transfer is lazy today |
| how far the wake-ups of an instant are, in the agenda | nothing: today nobody looks at another's future bytes |
| the bias in the context | nothing: a watch uses the budget's test and the stepping version |
| the ten helpers that test the watches | the inline accesses of stepping versions and cold copies, on a chip with a lazy master |
| the end of a run at a fetch from a watched output | nothing; it stands in place of `READS_CHANGE` on chips with a lazy master, which was planned |

## Tests that decide "done"
- **Random programs,** lazy against eager, each whole and in random slices, with registers, cycles, lines, and memory
  compared at every slice and at every halt: loads and stores of each width, unaligned ones, `LDM`, `STM`, `LDRD`,
  starts, stops, conflicts, and a `BKPT` in the middle, past which the host resumes. The prototype, on `BenchDma`: 3 000
  programs, 34 547 hits, 14 550 halts, no difference. Its halts wake by the stand-in for 5d, not by 5d's own change.
  With no watch in the code they differ, so the test can fail **[M]** ([rndwatch.rs](spikes/watches/rndwatch.rs)).
- **Programs that a master rewrites** while they run: 3 000, no difference **[M]**.
- **Who looks at the very instant:** random operations on a toy chip with no core, a copier, another master listed
  before and after it, and a model woken by its slot, by a reaction, and run by callbacks, whose bytes the copier
  writes. The driver wakes the bus only where a run ends, as a core's loop does: one that woke it at each step hid a
  missing mark. The prototype: 2 000 seeds in both orders, no difference **[M]**; with every catch-up through `s` 157 of
  1 000 chips differ, with the list's order alone 150, and with no catch-up before the master's own wake-up the first
  one fails **[M]** ([order.rs](spikes/watches/order.rs)).
- **A small RAM,** 1 KiB, which the routines serve, under a watch: loads, stores, `LDM`, `STM`, and unaligned loads
  after 0 to 79 NOPs, whole and cut at every cycle and every seventh: 1 200 runs, no difference **[M]**; with the
  routines left in slow code, 289 differ **[M]** ([small.rs](spikes/watches/small.rs)).
- **The budget's edge:** a start, an access, and a halt at 34 cycles, at the budgets of `bias-by-reason`: 34 cycles each
  **[M]**. That a `Step` exit with time left goes on is **[U]**: no test spends 2^63 cycles.
- **Halts** 0 to 23 instructions after a start, and `SVC` frames in and beside a running output, 60 programs, whole and
  in slices of 3 cycles: equal **[M]** ([rd.rs](spikes/watches/rd.rs), the design read's).
- **By hand, on a toy chip:** the first and last byte of a watch and the bytes beside them, in each width; a split
  access across either edge; a unit due at the access's instant and one 1 ps later; a store whose next instruction reads
  the first unit; an `STM` whose first word starts the transfer and whose later words lie in its source and its output;
  an access that hits and also ends the run; a hit in a cold copy; a read of a source, which runs no catch-up; a watch
  set while the core sleeps.
- **The versions:** a watch set where the run stands inside a block, at a block that has a version and one that has
  none; out of a version by a chained, an indirect, and a raising exit, each into a loop whose every round reads the
  running output: each read hits, by the bus's count of catch-ups, and gives the eager value; a release, after which the
  count stands still and the values stay right.
- **The refusals:** a range that leaves its target, one over a callback range, an output in flash, a conflict of each
  kind, the 65th.
- **Two cores on one bus,** each with its translator: one starts the transfer, the other reads its output.
- **No allocation** in a set, a release, a hit, and a run under a watch once warm.
- **The benchmarks:** `./x bench` against 5a2's commit, then with a lazy master listed in the bench machine by a patch
  that isn't committed; both ways of [the goal's table](#goal), and `cycles.py`.

**Tests of others that change,** for the human's approval: three literals of `Layout` gain `slow: None`, in `block.rs`'s
own tests, and in `sim-arch-armv8m`'s `translate/tests.rs` and `translate/tests/site.rs`. No expected value changes.
With them the unit and documentation tests of `sim`, `sim-engine`, `sim-arch-armv8m`, and `sim-model-cortex-m` pass on
the prototype with no lazy master **[M]**.

## Texts that become false
| Where | Its new text |
|---|---|
| `exceptions.md`, "writes a `jmp` to the version's first boundary" | "writes a `jmp` to the version's start" |
| `exceptions.md`, "**No check at its start.**" | "**No check at its start.** Both ways in, the patched NOP and a boundary's entry, find the budget the block's, but for the bias: on a chip with a lazy master the version's first instruction, before its first boundary, gives back what a watch took off a block's budget, 0 while none stands. A boundary's entry comes after it. Its max is the block's." |
| `exceptions.md`, "leaves by `ExitReason::Step`, which ends the run with its budget spent" | "leaves by `ExitReason::Step`, which ends the run where its budget is spent; a budget past the most a run's code counts at once goes on" |
| `BlockOut::begin_stepping`, rustdoc | [above](#interfaces) |
| `Engine::compile` (`lib.rs:737`), "its host address, where a version's first boundary is" | "its host address, where a version starts: on a chip with a lazy master the code that gives the bias back, then its first boundary" |
| `Engine::stepped` (`lib.rs:774`), "writes a jump to its first boundary" | "writes a jump to its start" |
| `ExitReason::Partial` (`block.rs:193`), "a jump to the version's first boundary" | "a jump to the version's start" |
| `access-site.md`, `access-in-run` | after "a side exit that leaves the budget negative fails the next block's check, so no access runs there": "While a watch stands every block's check fails, by the bias, and a version's accesses run with the bias given back." "The budget is a host register of generated code" stays |
| `access-site.md`, "The site" and "The routines" | "A stepping version and a cold copy of a chip with a lazy master have neither: each access calls a helper that tests the watches." |
| `Engine::place` (`lib.rs:817`), the skip's reason "a copy's access 81 bytes" | the least measured again on a chip with a lazy master, whose copies have no inline access. On the bench machine an `STM` of 12 words has a copy of 2 112 bytes, 176 an access **[M]**, still past the 64 that an entry has |

`translator.md` ("The budget"), `memory.md`, `agenda.md` ("Masters", the turn), and `coding-guidelines.md` (the hot
paths) gain what this note adds.

## Steps
One author's work: about 450 lines of code in `sim`, `sim-engine`, and `sim-arch-armv8m` **[E]**, and the tests.
1. The table, its set and its refusals, the list with its compile-time checks, and the test master, in `sim`.
2. The slow version with its helpers, on a chip with a lazy master; `./x bench` with one listed.
3. The bias; hits by the core; the random programs and the budgets.
4. Fetches: the run's end, `make_eager`, and the programs that a master rewrites.
5. The turn, the other writers, and host code; `./x memcheck`, the docs.

## Decisions
The human's, 2026-12-27:
- **The single slow version is the mechanism.** On a chip with a lazy master, a block's stepping version takes every
  access through a helper that tests the watches, and it runs while a watch stands, entered through the block's budget
  check. Why: it reuses the stepping version, it adds the least, no access of a block costs more where no watch stands,
  and its cost in host time without DMA doesn't show. [What was measured and rejected](#the-design-in-short), with its
  numbers: the limit read from the context, the second engine, the flush, the flag and the hull, and the patched
  immediates.
- **The bounds, against 5a2's commit,** are [the goal's](#goal): with the generated blocks unchanged, `irqbench`'s rows
  up to 1 % on a chip with no lazy master and up to 2 % on one that lists one, every other row up to 0.4 %. Why: the
  engine's code around each run is one for every chip.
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
