# Feature 3a: clock to clock

Status: design note; design read done, its findings and the human's answers in (2026-12-25). Milestone:
[dma](README.md). Builds on [the spike](spikes/clock-translation.md), cited as (spike). **[M]** marks what the
prototype showed: `x-lazy-instant.patch`, its tests `x-lazy-instant-tests.patch`, and its results `x-lazy-instant.txt`
in [spikes/clock-translation/](spikes/clock-translation/). **[U]** marks what nobody verified. Public API: [the
instant of an access](#the-public-api).

## Goal
A model asks for its own clock's count at an access as it does today, `self.edges.count(access.instant())`, and the
framework answers from the core's cycle: the count forms no instant. Through the instant a count costs
`membench-registers`' mix 27 % once its peripherals have a clock (spike). Done when:
- `Access::instant` gives an instant that is computed only where it is used as one, and `Edges::count` takes it as it
  takes an `Instant`, as [the public API](#the-public-api) has it;
- `count` at an access equals `count` at its `Instant` for every pair of clocks, at every cycle from the last change
  on whose edge has an instant;
- that holds across a change of the model's clock and of the core's, also in the middle of a run, with a test of each
  through the bus;
- no expected value, trace, stored cycle, or ELF changes;
- against the commit before this feature, `./x bench` shows no benchmark over 2 %, and `sigbench`'s kernels cheaper.
  The prototype has them 1.5 to 5.1 % down **[M]**; the code as built, 1.8 to 6.7 % ([measured](#measured));
- `./x gate` passes.

Out: `membench`'s peripherals and the check on the quick path, both [3b's](membench-guest-time.md#the-quick-path);
wake-ups, reactions, and the agenda, which stay on instants.

## The public API
Agreed by the human word for word. In `sim::memory` and `sim::time`:

```rust
impl<'a> Access<'a> {
    /// The instant the access reaches its target, computed where it is used as one.
    pub const fn instant(&self) -> AccessInstant<'a>;
}

/// The instant of an access, not computed yet: the core's cycle at which the access is made, on the core's clock.
///
/// A count takes it as it is, [`Edges::count`](crate::signal::Edges::count), and answers from the cycle. It becomes an
/// [`Instant`] by `Instant::from`, or by adding a duration to it, as for a wake-up; each computes it anew, so a model
/// that needs it twice keeps the [`Instant`].
#[derive(Clone, Copy, Debug)]
pub struct AccessInstant<'a> { /* private */ }

impl AccessInstant<'_> {
    /// The ticks since the machine started.
    pub fn as_ps(self) -> u64;
}

impl From<AccessInstant<'_>> for Instant;
impl From<Instant> for AccessInstant<'_>;       // host code outside a run has an instant and no core's cycle
impl Add<SimDuration> for AccessInstant<'_>;    // Output = Instant
impl PartialEq<Instant> for AccessInstant<'_>;
impl PartialEq for AccessInstant<'_>;           // equal instants, so that `Access` keeps its equality
impl Eq for AccessInstant<'_>;
```

In `sim::signal`:

```rust
impl Edges {
    /// The edges counted whose instants lie at or before `t`, a `t` at or after the last change: the count keeps no
    /// edge from before it. A debug build panics for a `t` before it.
    ///
    /// In a callback `t` is the access's instant as it is, `edges.count(access.instant())`.
    pub fn count(&self, t: impl When) -> u64;
}

/// When a count is asked for: an [`Instant`], or an access's, [`AccessInstant`]. No other type is one.
pub trait When: sealed::When {}
```

| Item | What happens to it |
|---|---|
| `Access`, public | becomes `Access<'a>`, since it refers to the core's clock: 24 bytes, today 16. `Access::new` stays `const` and takes an `Instant`, as a cycle of a clock of 1 ps |
| `Edges::new`, `at`, `every`, `change`, public | the same; `Edges` equals and hashes by its counting alone, as `Input` does without its sets (`signal.rs:195`) |
| `CoreClock`, `CoreClock::new`, crate interface | the core's clock since its last change, by its value: compares and hashes by edge 0's exact instant and the exact period |
| `AccessInstant::new(&CoreClock, CycleAt)`, crate interface | what the engine makes, and tests of a count without a core |
| `Edges::follow(&mut self, &CoreClock)`, crate interface | makes the constants: the bus calls it, and the random test, which has no bus |
| `Budget`, crate interface (`budget.rs:11`) | `clock` becomes the `CoreClock`, and the core's cycle on it at the run's first cycle comes in; it keeps `PartialEq`, `Eq`, and `Hash` |
| the closure of `Bus::read` and `Bus::write`, crate interface | gives an `AccessInstant`; an `Instant` converts into it |
| `Chip::COUNTS`, crate interface | [the list of counts](#the-list-of-counts) |

- **Why a trait:** each use compiles to its own code, so a count at an `Instant` is today's. An enum would test at run
  time.
- **What doesn't compile unchanged:** the signatures of callbacks do. Code that passes or stores `access.instant()` as
  an `Instant` gets `.into()`, and a record of an `Access` keeps its parts: about 40 lines of tests, and two calls in
  the bodies of `sigbench`'s timer and converter.

## How it works
```text
 CortexM::run_until ── the clock input changed? ──► CoreClock, the clock from its first edge at or after now
      │ Budget: CoreClock, the core's cycle at the run's start
      ▼
 helper ──► Access { cycle n, &CoreClock }
      │
      ▼
 bus: the target's listed count, made for a stretch from another picosecond? ──► its constants, out of line
      │
      ▼
 callback ──► edges.count(access.instant())
                │ made for this CoreClock, by its value?
                ├─ yes ──► base + n where 1 to 1, else out of line: base + floor((n P + R) / Q)
                └─ no ───► out of line: the count at the Instant
```
- **The constants.** With the core's period Nc / Dc ps and the clock's Nb / Db, P / Q is Nc Db / (Nb Dc), reduced. The
  distance O of the two edges 0, in Q-ths of an edge, has a sign and any size: its whole edges, floor(O / Q), go into
  `base`, modulo 2^64, and R is the rest, from 0 to below Q.
- **The divisor's reciprocal.** `Edges` stores floor((2^64 - 1) / Q), the pair's, by which the count divides as
  `Clock::quotient` does (`time.rs:522-525`). `sigbench`'s timers on 48 MHz, 120 MHz, and 32.768 kHz use it. It isn't
  the reciprocal of a clock's period in `sim::time`, which was tried and dropped (spike, variant c).
- **Who makes them.** `count` takes `&self`, so it can't. The bus makes them before the callback, for the target's
  listed count, where edge 0's picoseconds differ. A count that isn't listed, or that this callback has just started, goes by
  the `Instant`: right, and slower.
- **Not before the clock's edge 0.** `count` is 0 there, which the ratio doesn't know. A clock has
  constants only where its edge 0 lies at or before the core's stretch's.
- **The identity by value.** The constants hold for a stretch of the core on one clock and depend on its value alone,
  edge 0's exact instant and the exact period, so the value is the identity. No counter, no atomic, no `static`.
  - The bus compares one word, edge 0's picoseconds. Where that word alone matches, the constants stay another
    stretch's, and `count` goes by the `Instant`: right, and slower.
  - `count` compares the whole value. Where the period and edge 0 are both whole picoseconds, as at 160 MHz, two words
    are the value, edge 0's picoseconds and the period's; `CoreClock` keeps the second, 0 for any other clock, whose comparison of
    every field is out of line.
  - For the constants to depend on the value alone they must hold at every access of the stretch, also a second core's
    behind the first, so only a clock whose edge 0 lies at or before the stretch's has any. **The limit:** a count whose
    clock starts in the middle of a stretch goes by the `Instant` until the core's clock next changes; on a chip that
    starts a peripheral's clock source after the core's last change, that is for good. No chip in the repository does.
    The way out is one comparison per access, "before the clock's edge 0: 0", measured when the first chip needs it.
  - An `Instant`, a cycle of the 1 ps clock, gets no constants, so that host code's access before a run doesn't keep
    them from a core that starts at instant 0.
- **What the general path still computes:** `watched_general` takes the access's `Instant` for the wake-ups and the
  delivery (`memory.rs:2172`), and every timer of `sigbench` goes by it. This feature saves their count's conversion,
  not that instant.

### The list of counts
```rust
/// The counts that the callbacks of the chip's targets ask at an access, at most one per target, none by default. A
/// base that no target has, or two entries of one target, don't compile.
const COUNTS: &'static [Counted<Self::State>] = &[];

pub struct Counted<S> { pub target: u32, pub edges: fn(&mut S) -> &mut Edges }
```
- **As `Chip::MODELS`:** the compiler checks it and turns it into a table per target, from which each leaf takes its
  entry as a constant, as `Leaf::MODEL` (`memory.rs:1240-1282`, `:1651`). The prototype matched target indices in one
  function instead.
- **Not a field of `Target`:** every description would name it, for the few targets with a clock.
- **One count per target:** a callback on two clocks lists the one it asks often; the other goes by the `Instant`.
- **The check here** is on the general read path alone, `read_general` through `read_wired`: `sigbench`'s four timers
  have a slot and connections, and they are all this feature lists. The write side and the other leaves come with
  their first user, in 3b.

### When a clock changes
- **The core's clock** changes at a run's start alone (`sim-model-cortex-m`, `lib.rs:339`, `:432`): a new stretch, its
  cycles from 0, its edge 0 later than that of any stretch before it that made an access, also after a switch away and
  back. The bus finds the other picosecond at the next access.
- **In the middle of a run,** the access that changes the clock input ends the run at the boundary after its
  instruction (`signals.md:125-128`). The instruction's other accesses keep the old stretch and its cycles, which
  still hold.
- **The model's clock:** `Edges::change`, as today, drops the constants.

### The pairs that keep the instant
Today an edge is at its exact value rounded up to a picosecond, the core's too; the ratio compares exact values. The
two differ only where an edge of the model's clock lies after the core's exact edge and at or before its rounded one.
Making the constants decides it, once per pair:
- the core's edges lie on whole picoseconds, as at 160 MHz: never, so the ratio holds;
- else the distances from the core's edges to the clock's repeat in steps of the greatest common divisor of the
  periods: the ratio holds where the smallest distance above 0 is 1 ps or more, for clocks from one anchor a least
  common multiple of the frequencies up to 10^12 Hz (spike);
- else, and where P or Q reduced passes 64 bits, the count goes by the `Instant`. 120 MHz against 999 999 937 Hz is
  such a pair; no chip of the repository has one.

n P + R past 2^64 takes the 128-bit product, out of line. Past the last instant, 2^64 ps or 213 days, `count` at an
`Instant` stands still and the ratio counts on; no run gets there.

### `sigbench`'s timers
- **`CNT`** counts by the source's `Edges` they have. Their read passes the access's instant on, and `CMPOK` computes
  the bench cycle only where a compare is pending (`timer.rs:338-350`). Writes, wake-ups, reactions, and the converter
  keep `BenchCycle::of`.
- **The condition of "no result changes":** `BenchCycle::of` rounds up to the next bench edge (`sig.rs:119-122`), so
  leaving it out before `CNT` is equal only while the core runs on the bench clock. Every ELF that reaches a timer
  does (`cpu_only.rs`, `CLOCK`). On another core clock `CNT` then counts to the access itself. `sig.rs`, "The bench
  grid", says so.

## Measured
Whole windows by `./x bench`, every one that moves by more than 0.25 %; `membench-registers` and its kernels stay.

| Window | Against 095c0e1ca, before the feature |
|---|---:|
| `sigbench-periodic` | -6.74 % |
| `sigbench-deadline` | -3.21 % |
| `sigbench-sampling` | -1.81 % |
| `sigbench-chain` | -4.31 % |
| `sigbench-clocks` | -5.14 % |
| `sigbench` | -5.92 % |
| `irqbench-systick-wfi` | -2.12 % |
| `irqbench-systick-preempt` | -0.78 % |
| `irqbench-pendsv-switch` | +0.33 % |

The identity by value takes 0.15 to 1.22 % off `sigbench`'s windows against one by a counter; the forms tried are in
[identity.txt](spikes/clock-translation/identity.txt).

## Risks
- **A forgotten entry** in `Chip::COUNTS` is slow in silence, never wrong.
- **The invariant `count-after-change`** gets a second exit: a debug build panics for an earlier `t` on both paths; a
  release build saturates at an `Instant` and gives a wrong count at an access. An access before the last change would
  break `changes-in-order` first (`signals.md:157`).
- **The context's layout.** The `CoreClock` lies after the indirect table, whose offset becomes 208, still a multiple
  of an entry's 16 bytes; a test holds 256 (`native.rs:1749`).
- **`Access` goes by a pointer** where a call isn't inlined, no longer in two registers. No benchmark measured shows
  it **[M]**.

## Mechanisms, and what goes
| Added | Replaces |
|---|---|
| the constants in `Edges`, and `count` by them | `BenchCycle::of(access.instant())` before a count (`timer.rs:524`) |
| `Chip::COUNTS` and the bus's check | nothing |
| `CoreClock` in `Budget` and in the engine's context | `Budget.clock`, read at one place (`sim-engine/src/lib.rs:1229`), and the core's renumbering of its segment at every run (`sim-model-cortex-m`, `lib.rs:344`) |
| the cycle in an `Access` | the instant in it, and the optimizer's task of dropping it (`native.rs:529-534`) |

The own registers' `read_own` keeps the run's cycle. The access still carries nothing that can panic or call, as
`FAILED_APPROACHES.md`, "An access's instant the optimizer can't drop", asks.

## Steps
Each passes `./x check`:
1. `CoreClock`, `Budget`, the context, `Access<'a>`, and `AccessInstant`; `count` takes both and goes by the `Instant`.
2. The constants, `Chip::COUNTS`, and the check on the general read path, with the tests.
3. `sigbench`'s timers listed; `./x bench` against the commit before, and `bench/numbers.toml` anew.
4. The docs: `signals.md` ("The core's clock"), `agenda.md` ("The timed filters", `count-after-change`),
   `access-site.md` ("The instant"), `exceptions.md` ("The run"), `interrupts.md` ("The cycle of an access",
   `:117-118`), the rustdoc of `Budget`, `sig.rs` ("The bench grid"), and `time.rs` ("Decisions": every comparison is
   between instants).

**Tests of others that change:** 20 literals of `Budget`; about 40 lines with `.into()` or an access's parts; the
table's offset and the context's size (`native.rs:1749-1750`);
`an_access_gives_what_it_was_made_of_and_fits_two_registers`, renamed with its size. No expected value changes. The
prototype's edits are `x-lazy-instant-tests.patch`, 30 files; the human approves the list. The doctests of
`sim-engine` and `sim-arch-armv8m` that build a `Budget` change too and weren't run **[U]**.

## Tests that decide "done"
- **Against the instant:** random pairs of clocks, anchors, dividers, and phases, a clock with a later anchor and one
  with its edge 0 after the access among them, at random cycles and beside an edge; pairs that keep the instant;
  products past 2^64. The prototype passes over 700 000 comparisons, without the later anchors **[M]**. The feature's
  test also compares with the `u128` reference of `filters.rs`.
- **Through the bus:** a toy chip with a listed count on the general read path and one that isn't listed. Its store
  switches the core from 160 to 48 MHz and back in the middle of a run; one instruction has accesses on both sides of
  a change; the chip's state moves to another core with another clock; the run is cut at every boundary. The
  prototype's test made the constants by hand, so it shows the arithmetic, not the bus's check **[M]**.
- **`sigbench`:** the 56 traces, the hand-worked cases, the lines, and the stored cycles, untouched. The prototype
  passes them **[M]**. Of its 27 failing tests, run with `--lib --tests`, 26 are of `membench`'s access count, which
  changes in 3b and not here; the other is the table's offset.

## Decisions
The human's, 2026-12-25.
- Direct translation behind today's `count(access.instant())`, no second method. Why: one way to ask one thing; it
  costs the same.
- `AccessInstant` and `Instant` are two types. Why: the one is valid in its callback, the other is what a model keeps.
- `AccessInstant` from an `Instant`, and equality; no ordering, no automatic conversion. Why: host code outside a run
  has no core's cycle, `Access` keeps its equality, and every other use shows its cost.
- The identity of a stretch of the core is its clock's value, not a number from a counter of the process. The bus
  compares one word of it, the count the whole. Why: a clock has no state of its own, so the identity derives from it,
  the same in every run and in a copied machine, and the determinism guideline needs no exception. A core's id and an
  instant were the alternative; no machine has the id, and without it two cores from one instant count wrong in
  silence.
- Constants only for a clock whose edge 0 lies at or before the stretch's (the human, 2026-12-25). Why: made at any
  access after the clock's edge 0, they gave a wrong count to a second core of an equal clock still before it; a count
  whose clock starts within a stretch goes by the instant, which no chip in the repository has.
- The reciprocal of the pair's divisor stays. Why: `sigbench`'s timers divide by it at each `CNT`.
- `Edges` equals and hashes by its counting alone, the cached constants of the translation left out (the human,
  2026-12-25). Why: the constants are derived, and where runs split may change nothing that a comparison of two
  machines sees.
