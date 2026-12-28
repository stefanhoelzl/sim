# Feature 6b: watches in the engine

Status: design note; three design reads' findings in, decided by the human (2026-12-28). Milestone: [dma](README.md).
Builds on [feature 6a](watches.md), which holds what both share: the watches, the refusals, the catch-ups, the turn, and
what a lazy master must keep to. Concept: [watches](concept.md#watches). Every `file:line` is at 0d44a58b7; `block.rs`
is `crates/sim/src/exec/block.rs`; `lib.rs`, `code.rs`, and `native.rs` are `crates/sim-engine/src/`'s. **[M]** marks
what the prototype measured or ran ([its results](spikes/watches/results.txt)), **[E]** an estimate, **[U]** what nobody
verified. Costs are host instructions under callgrind, but where they are cycles.

## Goal
The core's accesses meet the watches: a load, a store, a fetch, and an exception's frame. So firmware sees a lazy
transfer's bytes as an eager one's, and a program without DMA pays nothing. Done when:
- on a test chip with a lazy master, every observation equals the same chip's with the transfer eager, whole and at
  every slicing: seeded programs with accesses in, beside, and across the watched ranges, with halts in the middle, and
  with code in them;
- the bounds below hold, and the author's report gives the margin of each on the final code;
- no stored cycle, trace, or ELF changes, `./x gate` passes, and so does `./x memcheck -p sim-engine`, since `native.rs`
  gets new `unsafe` code.

| Against the tree without 6a and 6b | A chip with no lazy master: the bench machine as it is | A chip that lists one that starts nothing: a patch that isn't committed |
|---|---|---|
| the generated code of the 69 benchmarks | unchanged (**[M]** 68 of 68, `sigbench`'s mix not run) | the blocks unchanged; stepping versions and cold copies change |
| `irqbench`'s windows | up to 1 %, by [the rule for them](#decisions) (**[M]** +0.13 %, `systick-preempt`) | up to 2 %, by the same rule (**[M]** +0.38 %, the same) |
| `dmabench`'s ten kernels and its mix, `BenchDma` eager | up to 0.4 % (**[M]** below) | up to 0.4 % (**[M]** below) |
| every other window | up to 0.4 % (**[M]** 0.00 %) | up to 0.4 % (**[M]** +0.02 %, `sigbench-chain`) |
| host cycles: CoreMark, and the median of Embench's 19 | each within ±1 % (**[M]** -0.1 %, 0.0 %) | each within ±1 % (**[M]** 0.0 %, 0.0 %) |
| host cycles: the median of `dmabench`'s ten kernels, every row above 2 % named in the author's report with what was found | at most 1 % more (**[M]** -2.5 %) | at most 1 % more (**[M]** -3.2 %) |

**Which numbers are how old.** The prototype's rows for `irqbench` and `dmabench` are of the design as it is here. The
generated code, every other window, and the host cycles were measured before three changes of the bus's side: the
refusal of targets with functions, the inputs in a flash, and the reads of a lazy master's registers. None of them is on
the way of those rows but by the few tests that the rows above show; nobody measured them again **[U]**.

**The host cycles** come from `cycles.py`, 11 interleaved rounds on a quiet machine. A run counts only where the median
over the programs of the twice-run tree's own difference is at most 1 %; else it is made again. A row of `dmabench`
moves by several percent with the code's place in memory: with an idle lazy master listed, `periph` takes 2.8 % more
cycles though fewer instructions, and `message-poll` 7.7 % fewer though more **[M]**; why is **[U]**. So the median
counts. The prototype's runs had a median noise of 0.2 % on CoreMark and Embench and 0.5 % on the ten kernels **[M]**.

**The eager DMA is the milestone's speed target, so a lazy master that does nothing must not cost it.** The prototype's
rows, host instructions, `BenchDma` eager in all three trees **[M]**:

| `dmabench` | None listed | One listed that starts nothing |
|---|---:|---:|
| `copy` | -0.32 % | -0.88 % |
| `message-irq` | -0.15 % | -0.45 % |
| `message-poll` | +0.07 % | +0.33 % |
| `ring-in` | -0.17 % | -0.44 % |
| `ring-out` | +0.02 % | +0.06 % |
| `periph` | +0.17 % | -0.43 % |
| `list` | -0.15 % | -0.37 % |
| `2d-poll` | -0.24 % | +0.35 % |
| `2d-irq` | -0.18 % | +0.21 % |
| `head` | -0.07 % | -0.19 % |
| the mix | -0.08 % | -0.18 % |

The tree without the feature is feature 5's prototype with 5a2's shape of the loop and 5d's stop. The final code's
numbers will differ, so the author reports the margins again.

Out: what 6a holds; `BenchDma`'s lazy form, which is feature 7's.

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
  goes on to the helper as it is (`native.rs:730`, `:1218`) by a tail call. Inside the hull a cold function finds out by
  range, width, and direction whether the access meets a watch, has the bus catch up, and goes on the same way. So a
  block's helpers test nothing.
- **Entering it.** `Translator::run` (`lib.rs:537`) asks the bus once per run whether a watch stands, and writes the
  context's word `bias`: 2^62, or 0. A block is always entered with the word off its budget. While a watch stands the
  block's `sub r15, max ; js` (`BlockOut::begin`, `block.rs:1136`) then leads to the jump that the first stop there
  patched, or to the partial exit, where the engine compiles the version and patches it (`Engine::stepped`,
  `lib.rs:814`). Both exist, and the engine needs no other state.
- **Staying in it.** A version adds the word to the budget at its start, and takes it off before each way to another
  block (`chainable`, `:1248`; `exit_indirect`, `:1261`). So while a watch stands the next block's test fails too, and
  chains stay in the generated code. Otherwise the word is 0, and a stop costs two instructions more.
- **The budget's edge.** A run enters with at most 2^62 - 1, so a budget less the bias is always negative; and it is
  never below -2^62 - 2^24, an instruction's cost and a block's max under the least budget, far from a wrap. A run given
  more goes on in the same run: a `Step` exit ends the run only with its budget spent, as [the
  guarantee](../../architecture/exceptions.md#guarantees) says. By reading: `Engine::ended` answers `None` where time is
  left, the loop tests the time, and the next entry computes the budget and the context's end anew.
- **An exit is recognized by its reason.** `Partial`, `Unchained`, and `Miss` are the exits of a block's failed test and
  of a version's ways to another block: they always leave with the word off, and no other exit does. `Engine::exited`
  (`lib.rs:985`) gives it back in their arm, so no other exit pays a test.
- **The cycles stay exact.** Inside a version the budget is the true one, so its deadline checks (`BlockOut::step`,
  `:1189`), an access's cycle, and every other exit are as they are. A block under a watch runs nothing but its test.
- **A run that starts inside a block** enters by the cache or the table of boundaries, as today (`code_of`,
  `lib.rs:899`). A boundary's entry takes no bias off, since the budget there is a version's.
- **A cold copy** serves both kinds of run, and starts with the budget its block left with.

### Fetches and the code tracking
A catch-up before a fetch from a watched output isn't enough: the translator reads a block ahead of its instant, and a
later unit changes the code while it runs without any access. So **a fetch from a watched output makes the chip's lazy
transfers eager**:
1. `Fetching::fetch` (`code.rs:308`) finds that the bytes lie in a watched output, and notes it in the code tracking.
2. The run ends before the block runs, at the boundary where the core stands: the engine asks where it compiled one, and
   leaves the run no time (`run_with`, `lib.rs:872`). A run that compiles nothing asks nothing.
3. `TrackedBus::wake` (`lib.rs:243`) wakes what is due, then `Bus::make_eager` catches up, drops the watches, and calls
   `Lazy::eager`, where the master sets the slot of its next unit; the code gets a fresh key. It does so on a path of
   its own, taken while a watch stands; where the wake-ups released the last one, its output counted as stored, so what
   was translated from it is gone already.
4. The next run translates the block from the bytes of its instant. From there on each unit is a master's store, which
   the tracking tests as it does today, by the stores of each wake-up.

**So a catch-up never changes translated code:** what the output held was discarded at the set, and what is fetched from
it later runs only once no watch stands. A catch-up's stores need no test against the code's ranges, and a load needs no
exit. `Bus::READS_CHANGE` stays as [5a2 leaves it](eager-engine.md#reads_change), also on a chip with a lazy master, and
no load's code grows.

### Host code after a run
`CortexM::run_until` (`crates/sim-model-cortex-m/src/lib.rs:333`) catches up through the core's now before both of its
returns after the wake-ups, the deadline's (`:349`) and a stop's (`:346`), which [5d](stop-wakes.md) sends through them.
So host code sees every unit due at the core's now; after a stop that is the stop's instant, which may lie before or
after the instant returned.
- **A call on a core that has stopped already** (`:335`) wakes nothing and catches nothing up
  ([5d](stop-wakes.md#limits)). Host code that then reads a lazy transfer's buffer sees the units due at the stop's
  instant and no more, however late the instant it asked for: as with an eager transfer, which stands still with the
  chip. The next units come with the first run after the resume.

## Interfaces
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

**The crates' own,** `#[doc(hidden)]`, beside [6a's](watches.md#interfaces):

```rust
pub struct Lazy<S> {
    // ... as in 6a, and:
    /// The master's lazy transfers are caught up and their watches gone: it goes on eagerly, and sets its slot, through
    /// the view, after the instant.
    pub eager: fn(&mut S, &mut View<'_>, Instant),
}

impl<C: Chip> Bus<C> {
    /// Whether an access of at most a word at `addr`, aligned or not, may touch a watch.
    pub const fn is_near(&self, addr: u32) -> bool;
    /// The catch-up through `at`, after which every lazy transfer goes on eagerly ([`Lazy::eager`]).
    pub fn make_eager(&mut self, at: Instant);
}
```

Of `sim-engine`, for a core's loop: `TrackedBus::catch_up(&mut self, at: Instant)`. `sim::memory::Code`, which only
`Bus` implements, gains `fn fetch_meets(&self, addr: u32, width: Width) -> bool`. The prototype has these interfaces,
but for `Slow`, a pair there, and `catch_up`'s name **[M]**.

**This feature's user** is the test master in the tests of `sim-engine` and `sim-model-cortex-m`. `BenchDma` stays eager
until feature 7.

**Feature 7 owns a target for the 2D kernels.** With `BenchDma`'s lazy stand-in, `2d-poll` and `2d-irq` take 72 and 85 %
less than eager. But against the same lazy transfers with nothing watched they took 9 and 35 % more, nearly all of it
the stand-in's own move of the pixels; that was measured in the second round of this design and not again **[M]**. The
stand-in makes the other kernels up to 3.8 % slower than eager, and [a poll of a running lazy
transfer](watches.md#what-a-poll-costs) doubles `2d-poll` **[M]**. All of it is outside this feature's bounds.

## Invariants
- **`watch-between-runs`** is [6a's](watches.md#invariants). What the engine adds: no run has both a site that skips the
  watches and a watch with a unit that comes due in it. What the instruction that set one still accesses runs in the
  cold copy, whose accesses test the watches. The one access without a copy is an exception frame's ([limits](#limits)).
  Exit: stale bytes. Tests: the random programs; a start inside an `STM`.
- **`no-block-under-a-watch`**, new: while a watch stands, a block runs no code past its test of the budget: every way
  into one takes the bias off, and no budget less the bias reaches 0. No type carries it: a number in a register. Exit:
  stale bytes. Tests: the random programs; budgets around 2^60, 2^62, 2^63, and `u64::MAX`.
- **`inline-behind-the-bias`**, new: every memory that a stepping version takes inline comes after
  `BlockOut::unless_watched`. No type carries it: the emitter's calls. Exit: stale bytes. Tests: the random programs;
  without the jump 228 of 500 random programs change with their slicing **[M]**.
- **`bias-by-reason`**, new: an exit leaves with the bias off exactly where its reason is `Partial`, `Unchained`, or
  `Miss`. No type carries it: machine code. Exit: a wrong count of cycles. Tests: the same.
- **`no-code-under-a-watch`**, new: no code that runs was translated from a watched output. Exit: stale code runs.
  Tests: the programs that a master rewrites.

**The unsafe code:** the ten helpers and their one cold function make their references by `entered` (`native.rs:700`)
and drop them before the tail call, as `read` (`:730`) does.

## Limits
- **Every instruction checks the deadline** while a watch stands, and stores its flags.
- **An access of an exception's frame that wakes a master** has no copy, so the run goes on to its old end, as
  [today](../../architecture/agenda.md#limits), and it goes on in blocks: a watch set there is met from the next run on.
  Only a stack pointer in a peripheral's window gets there: a frame in RAM runs no callback and wakes nothing.
- **Two cores on one bus:** each core's run asks the bus, so both meet a watch.
- **A lazy transfer into code that runs** is as slow as an eager one.

## Risks
- **Stepping gets slower on a chip with a lazy master,** by the bias's test before each inline access:
  `irqbench-systick-preempt` +0.4 % in all **[M]**.
- **The run loop's shape.** 5a2 keeps `TrackedBus::wake` out of the loop's line and shares `woken` with `wake_asleep`.
  In the line, the same few tests cost up to 15 instructions a turn more, by the registers they took **[M]**. So the
  turn to eager goes into `wake` alone, after `woken`, on a cold path taken while a watch stands: one test. A second
  caller of the engine's run, tried for the runs under a watch, kept it from being inlined and cost `systick-wfi` 3 %
  **[M]**. `wake_asleep` needs none: a sleeping core fetches nothing, and the flag of a met fetch is taken at the first
  `wake` after the run that set it. The run after a sleep picks the slow code as every run does, in `Translator::run`.
- **A start and a fetch at once.** Making transfers eager sets the master's slot. An early prototype did it before the
  wake-ups due, and lost a start that waited in the slot: 34 of 3 000 programs differed **[M]**. After them, none does.
- **A new way out of a version** to another block that forgets the bias would run that block's sites. There are two,
  both in `BlockOut`.

## Mechanisms, and what goes
| Added | Replaces |
|---|---|
| the bias in the context | nothing: a watch uses the budget's test and the stepping version |
| the ten helpers that test the watches | the helpers that slow code calls, on a chip with a lazy master |
| the end of a run at a fetch from a watched output | nothing; it stands in place of `READS_CHANGE` on chips with a lazy master, which was planned |

## Tests that decide "done"
- **[6a's enumeration](watches.md#the-enumeration), its cells for the core,** with a load, a store, a fetch, and an
  exception's frame of a real program in place of the bus's calls, at the same instants and with the same transfers
  beside. By hand, on the smallest program that reaches each. The prototype has the bus's calls, 6a's cells, and the
  random programs **[M]**, not these four in a table **[U]**.
- **Random programs,** lazy against eager, each whole and in random slices, with registers, cycles, lines, and memory
  compared at every slice and at every halt: loads and stores of each width, unaligned ones, `LDM`, `STM`, `LDRD`,
  starts, stops, conflicts, and a `BKPT` in the middle, past which the host resumes. The prototype, on `BenchDma`: 3 000
  programs, 33 614 hits, 14 550 halts, no difference. So do 3 000 more, whose stores and transfers go into the flash,
  too. Its halts wake by 5d's own loop. With no watch in the code they differ, so the test can fail **[M]**
  ([rndwatch.rs](spikes/watches/rndwatch.rs)).
- **Programs that a master rewrites** while they run, from instructions in a RAM: 3 000, 54 950 sets, 31 228 transfers
  made eager, no difference **[M]**.
- **A small RAM,** 1 KiB, which the routines serve, under a watch: loads, stores, `LDM`, `STM`, and unaligned loads
  after 0 to 79 NOPs, whole and cut at every cycle and every seventh: 2 400 runs, half with the source in the flash, no
  difference **[M]**; with the routines left in slow code, 578 differ **[M]** ([small.rs](spikes/watches/small.rs)).
- **The budget's edge:** a start, an access, and a halt at 34 cycles, at the budgets of `bias-by-reason`: 34 cycles each
  **[M]**. That a `Step` exit with time left goes on holds [by reading](#the-slow-version): no test spends 2^62 cycles.
- **Halts** 0 to 23 instructions after a start, and `SVC` frames in and beside a running output, 60 programs, whole and
  in slices of 3 cycles: equal **[M]** ([rd.rs](spikes/watches/rd.rs), the design read's).
- **By hand, on a toy chip:** a store whose next instruction reads the first unit; an `STM` whose first word starts the
  transfer and whose later words lie in its source and its output; an access that hits and also ends the run; a hit in a
  cold copy; a read of a source, which runs no catch-up; a watch set while the core sleeps, and the first run after it.
- **The versions:** a watch set where the run stands inside a block, at a block that has a version and one that has
  none; out of a version by a chained, an indirect, and a raising exit, each into a loop whose every round reads the
  running output: each read hits, by the bus's count of catch-ups, and gives the eager value; a release, after which the
  count stands still and the values stay right.
- **Two cores on one bus,** each with its translator: one starts the transfer, the other reads its output.
- **No allocation** in a hit and in a run under a watch once warm.
- **The benchmarks:** `./x bench` against the commit before 6a, `dmabench`'s rows among them, then with a lazy master
  listed in the bench machine by a patch that isn't committed; both ways of [the goal's table](#goal), and `cycles.py`.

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
| `Engine::compile` (`lib.rs:774`), "its host address, where a version's first boundary is" | "its host address, where a version starts: on a chip with a lazy master the code that gives the bias back, then its first boundary" |
| `Engine::stepped` (`lib.rs:810`), "writes a jump to its first boundary" | "writes a jump to its start" |
| `ExitReason::Partial` (`block.rs:193`), "a jump to the version's first boundary" | "a jump to the version's start" |
| `access-site.md`, `access-in-run` | after "a side exit that leaves the budget negative fails the next block's check, so no access runs there": "While a watch stands every block's check fails, by the bias, and a version's accesses run with the bias given back." "The budget is a host register of generated code" stays |
| `access-site.md`, "The site" and "The routines" | "On a chip with a lazy master a stepping version tests the context's bias before the site, and calls a helper that tests the watches where one stands; a cold copy calls it for each access; neither has the routines." |
| `Engine::place` (`lib.rs:852`), the skip's reason "a copy's access 81 bytes" | the least measured again on a chip with a lazy master, whose copies have no inline access. On the bench machine an `STM` of 12 words has a copy of 2 112 bytes, 176 an access **[M]**, still past the 64 that an entry has |

`translator.md` ("The budget") and `coding-guidelines.md` (the hot paths) gain what this note adds.

## Steps
One author's work: about 250 lines of code in `sim`, `sim-engine`, and `sim-arch-armv8m` **[E]**, and the tests.
1. The slow version with its bias and its helpers, on a chip with a lazy master; `./x bench` with one listed.
2. The core's hits; the enumeration's cells for a load, a store, and an exception's frame; the random programs and the
   budgets.
3. Fetches: the run's end, `make_eager`, their cells, and the programs that a master rewrites.
4. Host code after a run; `./x memcheck`, the bench and the host cycles, the docs.

## Decisions
The human's, 2026-12-28:
- **Feature 6 is two features,** the bus and the engine: [6a's decisions](watches.md#decisions) hold here, too.
- **`irqbench`'s bound:** 1 % on a chip with no lazy master and 2 % on one that lists one are a trigger. A row above it
  passes only if the author shows, by function, that the instructions this feature adds per turn of `run_until` stay
  **under 16 with none listed and under 32 with one**. They are counted against the tree before 6a: the sum of the
  functions that rose, over the turns, with no function that fell taken off. A row that got faster is no margin either.
  Why these numbers: a turn of `systick-wfi`, the cheapest, is 1 631 instructions, so 16 and 32 are its 1 and 2 %, so a
  rise of that row past the trigger with fewer instructions than that comes from the compiler's layout. The prototype's
  worst row, `systick-preempt`, added 14 and 26, `systick-wfi` 3 and 12, before the reads' catch-up **[M]**: 2 and 6
  instructions of room, a register's spill or two. The author states the final code's own numbers.
- **Host time:** without DMA, CoreMark and Embench's median within ±1 %, from interleaved rounds of `cycles.py` on a
  quiet machine, valid only where the median of the twice-run tree's noise is at most 1 %. The eager DMA: the median of
  the ten kernels at most 1 % more, and every row above 2 % named in the author's report with what was found. Why: a
  single kernel moves by several percent with the code's place in memory.
- **`BlockOut::unless_watched`** joins the architecture's interface, its exact text at the diff read. Why: the stepping
  version keeps its inline access where no watch stands ([interfaces](#interfaces)).

The human's, 2026-12-27:
- **The single slow version is the mechanism.** On a chip with a lazy master, a block's stepping version takes every
  access through a helper that tests the watches while one stands, and it alone runs then, entered through the block's
  budget check. Why: it reuses the stepping version, it adds the least, no access of a block costs more where no watch
  stands, and its cost in host time without DMA doesn't show. [What was measured and rejected](#the-design-in-short),
  with its numbers: the limit read from the context, the second engine, the flush, the flag and the hull, and the
  patched immediates.
- **The bounds, against the tree before 6a,** are [the goal's](#goal): with the generated blocks unchanged, `irqbench`'s
  rows up to 1 % on a chip with no lazy master and up to 2 % on one that lists one, every other row, `dmabench`'s too,
  up to 0.4 %. Why: the engine's code around each run is one for every chip.
- **A running lazy transfer turns eager at a fetch from its output.** Why: a catch-up alone isn't enough there, since
  later units change code that is translated already; and eager is the reference, so it is always right.
- **A chip with a lazy master doesn't set `READS_CHANGE`.** Why: with the turn to eager a catch-up never changes
  translated code, so no load needs an exit.
