# Feature 3: exact clocks

Status: design note, drafted by the lead (2026-12-10); its four decisions (the rounding of 2026-12-11) and its
public texts' changes the human's ([Decisions](#decisions)); the design read's ten findings folded
([Changes after the design read](#changes-after-the-design-read)). Milestone: [connections](README.md). Concept:
[concept.md](concept.md#clocks). It builds on the exceptions milestone's run interface
([run-interface.md](../exceptions/run-interface.md)), at 13d528abd (memory-access, with exceptions done). The
backlog item it takes: `A-clock-definitions`.

Oracle tests: 13d528abd `tests/vectors/thumb/` `crates/sim-isa-armv8m/tests/isa/main.rs`
`crates/sim-model-cortex-m/tests/benchmarks/` `crates/sim-model-bench/tests/benchmarks/`
`bench/firmware/coremark-port/expected.txt` `bench/firmware/membench/expected.txt`
`bench/firmware/irqbench/expected.txt` `crates/sim-engine/tests/unit/instants.rs`

## Goal
A clock in sim is exact for every frequency: its edges fall at an exact rational period from an anchor, each edge
is at its instant, its exact value rounded up to a picosecond once, and every comparison is between instants; every
conversion between an instant and an edge, the framework's and a model's, is a function of
`sim::time`. A core runs at 48 MHz and 120 MHz, which `Clock` refuses today (`time.rs:276-287`). A run's `Budget`
carries the core's clock with its edge 0 at the run's first cycle, so an access's instant is an edge of the anchored
clock, rounded once. Done when:
- `sim::time::Clock` is the anchored clock of [Public API](#public-api), its texts word for word as the human agrees
  them; `PeriodNotWhole` is gone;
- `Budget` holds the clock and the cycles, no `start`; the engine's access instant is the clock's edge of the cycles
  before the access's instruction (`native.rs:483-498`), with no division per access
  ([How a clock is exact](#how-a-clock-is-exact));
- `CortexM::new` takes any frequency and returns the core, no error; `CortexM` keeps its clock, anchored at instant 0,
  and its cycle count, and builds each run's clock from them;
- the [tests](#tests-that-decide-done) pass: the time arithmetic against an exact reference, a core at 48 MHz and
  120 MHz, the oracle tests with their data and assertions unedited (only the [drafted lines](#tests-that-change)
  change, as the human approves them);
- the [speed](#speed) target holds, a denominator above 1 is measured, and `./x bench --write` wrote
  `bench/numbers.toml` anew if a window moved;
- `./x gate` passes, and the engine's tests pass under `./x memcheck`, since `native.rs` changes.

Out: gating, which stays design: no `sigbench` kernel gates a clock's edges, and a timer whose clock-enable bit is
clear keeps counting ([sigbench-competitors.md](sigbench-competitors.md#the-timers)); `edges_before`, the count of the
edges before an instant, feature 4's ([below](#how-a-clock-is-exact)); a change of the core's clock during a run
(feature 5, the core as a consumer of its clock); a multiplied clock (a PLL), which no `sigbench` kernel uses; any
signal, model, or bench block.

## How a clock is exact
- **The period** of a frequency `f` in hertz is `10^12 / f` ps, a fraction reduced by `gcd(10^12, f)`: 160 MHz is
  6 250 / 1, 48 MHz 62 500 / 3, 120 MHz 25 000 / 3, 32.768 kHz 244 140 625 / 8.
- **Edge `n`**, from 0, falls exactly at `anchor + n × period`, a rational number of picoseconds.
- **An edge is at its instant**: its exact value rounded up to a whole picosecond, once, never a rounded edge plus a
  rounded period. Every comparison of an instant with an edge compares instants, on one integer time line:
  `first_at_or_after(t)` is the first edge whose instant is at or after `t` (a run's end), `edges_through(t)` the edges
  after edge 0 whose instants are at or before `t` (the bench rule's count). So the functions agree with each other: an
  edge's instant leads back to the edge (`first_at_or_after(edge(n))` is `n`, `edges_through(edge(n))` is `n`), and
  nothing scheduled on an edge happens before it has fallen. The cost is a comparison off by less than a picosecond
  from the exact edge, which no firmware observes: counted at or before `t`, rounding up is exact (`ceil(e) <= t`
  exactly where `e <= t`, `t` whole); at or after `t` and strictly before `t`, an edge between two picoseconds counts
  at its instant, up to a picosecond after it falls. 48 MHz from 0, in ps:

| Edge `n` | 0 | 1 | 2 | 3 |
|---|---|---|---|---|
| falls at | 0 | 20 833 + 1/3 | 41 666 + 2/3 | 62 500 |
| `edge(n)` | 0 | 20 834 | 41 667 | 62 500 |

| `t` | 20 833 | 20 834 | 41 666 | 41 667 | 62 499 | 62 500 |
|---|---|---|---|---|---|---|
| `first_at_or_after(t)` | 1 | 1 | 2 | 2 | 3 | 3 |
| `edges_through(t)` | 0 | 1 | 1 | 2 | 2 | 3 |

- **The edges before `t`**, strictly, those whose instants lie before `t`, are what a sample at `t` sees:
  `edges_before(t)`. The concept's sample is a waveform's, so feature 4 adds `edges_before` with the clock form, its
  user, under this rule and into this note's arithmetic test, its text agreed in feature 4's note; this feature has no
  user of it. It stays design (the human, 2026-12-13): no feature of this milestone has a user of it
  ([agenda.md](agenda.md#decisions), 9).
- **A divided clock** keeps its source's grid: its edge `m` is its source's edge `phase + m × k`, the same exact
  fraction, so a divider started at any edge stays on the source's phase (`FAILED_APPROACHES.md`, "A clock mux over
  unanchored helper forms").
- **Renumbering** a clock from its edge `j` gives the same edges with `j` as 0, exactly: with edge `j` at
  `q + r / den` (`q` whole picoseconds, `r < den`), the renumbered clock's anchor is `q` and its offset `r / den`, so
  its numbers stay small however far `j` lies. This is how a run's clock starts at the run's first cycle.
  `renumbered(j).edge(m)` is `edge(j + m)` wherever `j + m` doesn't pass `u64::MAX`. From an edge past the last
  instant, which `CortexM`'s cycles reach and `instants.rs:272-279` and `:299` start runs at, the renumbered clock has
  no edge with an instant: `edge` is `None` for every edge, `first_at_or_after` is edge 0, `edges_through` is 0.
- **Widths and the fraction.** The anchor is an `Instant`; the offset lies below the denominator; the denominator is at
  most 10^12, below 2^40; the numerator is a `u128`, since `divided` multiplies it by `k`, to below 2^104 from a clock
  of `Clock::new`. `divided` reduces numerator, denominator, and offset by their gcd, and `renumbered` keeps them
  reduced (a divisor of numerator and denominator divides the new offset where it divided the old), so equal edges
  with equal numbering are equal fields, which the derived `PartialEq` and `Hash` compare. A product past `u128`
  (`m × k × num`, or a divided clock divided again) lies past 2^88 ps, the denominator being below 2^40: it is `None`
  for an edge, and a period past the range for a divided clock, exactly.
- **No division per access.** At denominator 1, as every benchmark's 160 MHz (`cpu_only.rs:32-36`), an edge's instant
  is today's multiplication and addition, after one comparison of the denominator. At another, the clock holds a
  reciprocal of its denominator, computed where the denominator is made (`Clock::new`, and `divided` where it
  reduces) and kept by `renumbered`: the instant is a multiplication, a multiply-high by the reciprocal, one
  correction, and the rounding up, exact. A 128-bit division remains only where `r + n × num` passes 2^64: at
  48 MHz, past edge 295 147 905 179 352 from the clock's edge 0, 71 days of guest time into one run, since a run's
  clock starts at the run's first cycle. The author spikes the path (it may split the period into whole picoseconds
  and a remainder below the denominator, so that only the remainder's product is divided), and the arithmetic test
  checks it against the exact reference. `first_at_or_after` and `edges_through` divide by the numerator once per
  call (a run's end, a model's wake-up), never per access (`FAILED_APPROACHES.md`, "A u128 division per clock
  conversion").
- **The arithmetic** lives only in `sim::time`, integer, the same on every host.
- **Saturation:** as today, an edge past the last instant is `None`, and the operators of `Instant` and `CycleAt`
  saturate.

## Public API
Each text below is a draft for the human, word for word, with the changes of decision C. The examples are doctests;
the author makes them compile without changing their claims.

**`Clock`**, in place of today's (`time.rs:255-310`):

```rust
/// A clock: its edges in world time, an exact rational period apart.
///
/// Edge `n`, from 0, falls exactly at edge 0 plus `n` periods; edge 0 of [`Clock::new`] falls at its anchor. An edge
/// is at its instant, its exact value rounded up to a whole picosecond, and every comparison of an instant with an
/// edge compares instants: an edge's instant leads back to the edge, and nothing scheduled on an edge happens before
/// the edge has fallen. The period of a
/// frequency `f` is `10^12 / f` picoseconds as an exact fraction: 48 MHz has a period of 62 500 / 3 ps, so its edge 1
/// falls at 20 833 + 1/3 ps and its instant is 20 834 ps. A divided clock keeps its source's grid: its edges are every
/// `k`-th edge of the source. Two clocks are equal where their edges and their numbering are. Every conversion
/// between an instant and an edge goes through a clock.
///
/// ```
/// use core::num::NonZeroU64;
/// use sim::time::{Clock, CycleAt, CycleCount, Freq, Instant};
///
/// let clock = Clock::new(Freq::from_hz(48_000_000)?, Instant::from_ps(0));
/// assert_eq!(clock.edge(CycleAt::new(1)), Some(Instant::from_ps(20_834)));
/// assert_eq!(clock.edge(CycleAt::new(3)), Some(Instant::from_ps(62_500)));
/// // Edge 1 falls at 20 833 + 1/3 ps, and is at its instant, 20 834 ps.
/// assert_eq!(clock.first_at_or_after(Instant::from_ps(20_834)), CycleAt::new(1));
/// assert_eq!(clock.first_at_or_after(Instant::from_ps(20_835)), CycleAt::new(2));
/// assert_eq!(clock.edges_through(Instant::from_ps(62_499)), CycleCount::new(2));
/// assert_eq!(clock.edges_through(Instant::from_ps(62_500)), CycleCount::new(3));
/// let half = clock.divided(NonZeroU64::new(2).ok_or("2 is not 0")?, CycleAt::new(1));
/// assert_eq!(half.edge(CycleAt::new(1)), clock.edge(CycleAt::new(3)));
/// let run = clock.renumbered(CycleAt::new(3));
/// assert_eq!(run.edge(CycleAt::new(1)), clock.edge(CycleAt::new(4)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Clock { /* private */ }

impl Clock {
    /// The clock of frequency `freq` whose edge 0 falls at `anchor`.
    #[must_use]
    pub const fn new(freq: Freq, anchor: Instant) -> Self;

    /// The instant of edge `n`: edge 0 plus `n` periods, exactly, rounded up to a whole picosecond; `None` past the
    /// last instant.
    #[must_use]
    pub fn edge(self, n: CycleAt) -> Option<Instant>;

    /// The first edge whose instant is at or after `t`: edge 0 for an instant at or before edge 0's.
    #[must_use]
    pub fn first_at_or_after(self, t: Instant) -> CycleAt;

    /// The edges after edge 0 whose instants are at or before `t`: the clock's cycles up to `t`.
    #[must_use]
    pub fn edges_through(self, t: Instant) -> CycleCount;

    /// The clock of every `k`-th edge of this one from its edge `phase`: its edge `m` is this one's edge
    /// `phase + m × k`.
    #[must_use]
    pub fn divided(self, k: NonZeroU64, phase: CycleAt) -> Self;

    /// The same edges, numbered from edge `n` as edge 0.
    #[must_use]
    pub fn renumbered(self, n: CycleAt) -> Self;
}
```

`Clock::after` and `Clock::cycle_at_or_after` go, for `edge` and `first_at_or_after`; `PeriodNotWhole` goes. The
module doc (`time.rs:1-15`; its lines 4-5 stay) and the docs of `CycleAt` and `CycleCount` (`time.rs:31-37`,
`:74-89`) speak of a clock's edges:

```rust
//! Time: world instants and durations in picoseconds, frequencies, and clocks: their edges, the cycles between them,
//! and every conversion between an instant and an edge.
//!
//! ```
//! use sim::time::{Clock, CycleAt, CycleCount, Freq, Instant};
//!
//! let start = CycleAt::new(10);
//! assert_eq!(start + CycleCount::new(5) - start, CycleCount::new(5));
//! let clock = Clock::new(Freq::from_hz(4).expect("4 Hz is a frequency"), Instant::from_ps(0));
//! assert_eq!(clock.edge(CycleAt::new(1)), Some(Instant::from_ps(250_000_000_000)));
//! assert_eq!(clock.first_at_or_after(Instant::from_ps(1)), CycleAt::new(1));
//! ```

/// An edge of a clock, by its number: edge `n` is `n` cycles after the clock's edge 0.
pub struct CycleAt(u64);

/// An amount of a clock's cycles, from one of its edges to a later one.
pub struct CycleCount(u64);

impl CycleAt {
    /// A clock's edge 0.
    pub const ZERO: Self = Self(0);

    /// The edge `cycles` cycles after edge 0.
    pub const fn new(cycles: u64) -> Self;

    /// The cycles from edge 0 to this edge: its number.
    pub const fn get(self) -> u64;
}
```

**`Budget`** (`budget.rs:6-16`), `start` gone:

```rust
/// What a run of a core may spend: its cycles at its clock. The clock serves only the instants of its accesses: the
/// run's cycle `n` is the clock's edge `n`, edge 0 the run's first cycle; the run counts its cycles from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Budget {
    /// The core's clock, constant within the run, numbered from the run's first cycle.
    pub clock: Clock,
    /// The cycles the run may spend: an instruction starts only before they are spent, and always finishes.
    pub cycles: CycleCount,
}
```

**`CortexM::new`** (`sim-model-cortex-m/src/lib.rs:138-176`): returns `Self`; its `# Errors` paragraph goes, its
`# Panics` stays. Its example (`:109`) loses the `?` on `new`:

```rust
/// let mut core = CortexM::new(config, bus, Translator::new()?);
```

**The run's texts** in `sim-engine`: the crate doc (`lib.rs:20-21`) and the sentence of `Translator::run` on an
access's instant (`:395-396`):

```rust
//! A run takes a [`sim::Budget`], the core's clock numbered from the run's first cycle and the cycles it may spend,
//! counts its own cycles from 0, and gives its [`sim::Progress`]: the cycles it spent and the core's state after it
```

```rust
    /// Each access gets the instant of its instruction's first cycle, the budget's clock's edge of the cycles the run
    /// spent before it.
```

**The crate examples** of `sim-engine` (`lib.rs:63-71`, its import at `:37` with `CycleAt`) and of `sim-isa-armv8m`
(`lib.rs:35-36`):

```rust
//! let mut translator = Translator::new()?;
//! let clock = Clock::new(Freq::from_hz(160_000_000)?, Instant::from_ps(0));
//! let budget = |clock, cycles| Budget { clock, cycles: CycleCount::new(cycles) };
//! // Two cycles from the machine's start: MOVS and ADDS.
//! let first = translator.run(&mut core, budget(clock, 2));
//! assert_eq!(first, Progress { cycles: CycleCount::new(2), core: CoreState::Running });
//! // The next run's clock is the same, numbered from those cycles; it stops at the BKPT, halted.
//! let halted = CoreState::Stopped { stop: Stop::Halted, pc: 12 };
//! let second = translator.run(&mut core, budget(clock.renumbered(CycleAt::ZERO + first.cycles), 100));
//! assert_eq!(second, Progress { cycles: CycleCount::new(1), core: halted });
```

```rust
//! let clock = Clock::new(Freq::from_hz(160_000_000)?, Instant::from_ps(0));
//! let budget = Budget { clock, cycles: CycleCount::new(100) };
```

## Crate interfaces
- The engine's context (`native.rs:80-127`): `clock` holds the run's clock, `start` goes (`:123-124`, `:220`); `edge`
  (`native.rs:490-498`) is `clock.edge(cycles)` with the cycles before the access's instruction, as today,
  `Instant::MAX` where it is `None`. `Engine::run` (`lib.rs:1039`) sets the clock alone. `NO_CLOCK`
  (`native.rs:41-46`) is `Clock::new(Freq::MAX, Instant::from_ps(0))`, with no compile-time check.
- `CortexM` (`lib.rs:115-123`, `:178-200`, `:248-253`): it keeps `clock` (its frequency's clock anchored at instant 0)
  and `cycles`; a run's budget is `clock.renumbered(cycles)` and `clock.first_at_or_after(t) - cycles`; `now` is
  `clock.edge(cycles)`, the last instant where it is `None`.
- The test machines (`sim-model-bench`'s `cpu_only`, `cpu_only.rs:138-178`): a function of the core's frequency,
  `machine_with_clock(elf, translator, clock)` (the name the author's), builds the test machine; `machine_on` is it at
  160 MHz, and `machine` calls `machine_on` as today. The 48 MHz and 120 MHz benchmark test uses it.

## Tests that decide done
- **The arithmetic** (`crates/sim/tests/unit/time.rs` or a file of its own, the author's): `edge`,
  `first_at_or_after`, `edges_through`, `divided`, and `renumbered` against an exact reference in `u128` rationals
  written in the test, its values checked against [the worked values](clocks-extremes.md), for 1 Hz, 32.768 kHz,
  48 MHz, 120 MHz, 160 MHz, 999 999 999 999 Hz, and 10^12 Hz, at anchors 0 and odd, on edges around 0, 2^32, 2^63, the
  last edge with an instant, and `u64::MAX`; the cases of the ranges: `renumbered` past the last instant, `divided`
  with `k × num` near 2^104 and with `m × k × num` past `u128`, a divided clock divided again, and equal clocks of
  equal edges after `divided` and `renumbered`; the laws that bind them: `first_at_or_after(edge(n))` and
  `edges_through(edge(n))` are `n` for every edge with an instant, `edges_through(t)` equals the count of the edges
  `1..=n` whose exact values are at or before `t`, `renumbered(j).edge(m) == edge(j + m)` where `j + m` doesn't pass
  `u64::MAX`, a divided clock's edges are its
  source's, and the reciprocal path gives the 128-bit division's quotient on every edge the test takes.
- **The bench rule** ([sigbench-competitors.md](sigbench-competitors.md#time-and-clocks)): for 32.768 kHz, 48 MHz,
  and 120 MHz anchored at 0, `edges_through` at every bench-clock instant `t` (a multiple of 6 250 ps) over a whole
  common period equals the bench rule's count `floor(t_b × p / q)`, so feature 7's models and the C model count alike.
- **A core at 48 MHz and 120 MHz**, in test files of the author's with their own exact reference, since the oracle's
  `check_extremes` computes its `want` from a whole period (`instants.rs:288-293`) and `machine_on` fixes 160 MHz
  (`cpu_only.rs:159-176`):
  - the engine's, beside `instants.rs`: the accesses of a program like `BRANCHED` from the same extreme starts, for
    each clock's last edge, in slices of 1, 3, and 200 cycles and in one to the line's end, each at its cycle's edge
    from the reference, the last instant past the range;
  - CoreMark's, in `crates/sim-model-cortex-m/tests/benchmarks/`, on machines of `machine_with_clock` at 48 MHz and
    120 MHz: the cycles at its triggers and at its end the stored ones of 160 MHz (`cycles.rs`), its expected lines,
    and each halt's `Stop::at` the edge of its cycles from the reference;
  - `machine.rs`'s test of a core at 48 MHz and 120 MHz ([below](#tests-that-change)).
- The oracle tests above pass unedited but for the [lines below](#tests-that-change).

### Tests that change
Each is a test of an earlier feature, drafted by the author uncommitted, taken over by the lead, agreed by the human
([process](../../process/README.md#a-feature)); no value or assertion changes unless the line says so:
- `crates/sim/tests/unit/time.rs:82-257`: `after` and `cycle_at_or_after` become `edge` and `first_at_or_after` of a
  clock anchored at the test's start (`:206-257`'s starts become anchors); the comment at `:145` ("Clock::new refuses
  another") goes; every clock there is whole, so the values hold.
- `crates/sim/tests/unit/clock.rs`: its module doc (`:1-2`) and its test that a period not whole is refused
  (`:30-42`) go, the claim reversed (the arithmetic test checks those clocks); the other two name `edge` and
  `first_at_or_after`.
- `crates/sim-model-cortex-m/tests/unit/machine.rs`: its module doc (`:1-2`) and import (`:6`);
  `a_core_clock_whose_period_isn_t_whole_picoseconds_is_refused` (`:40-58`) becomes a test that the core at 48 MHz
  and 120 MHz runs to the edge of its cycles.
- `crates/sim-engine/src/native.rs:1078-1097`: the context's clock anchored at 0; `:1121-1130`: the table's offset
  (224) and the context's size (65 760), and the doc's numbers, change by the clock's growth less `start`'s 8 bytes.
- `crates/sim-isa-armv8m/tests/isa/main.rs:989-997` (an oracle file): `budget` without `start`, its clock anchored at 0.
- The test cores' runs: `crates/sim-isa-armv8m/tests/exceptions/main.rs:214-226`,
  `crates/sim-isa-armv8m/src/translate/runs/mod.rs:160-161` and `:199-206`,
  `crates/sim-isa-armv8m/tests/unit/main.rs:232-233` and `:271-278`, `crates/sim-engine/tests/unit/main.rs:281-284`
  and `:452-472`, `crates/sim-engine/tests/cuts/cases.rs:470-471` and `:492-507`: each run's clock is the test's
  clock `renumbered` at its cycles.
- The budgets from instant 0 or a start: `crates/sim-isa-armv8m/src/translate/tests/flag_words.rs:352-357`,
  `crates/sim-engine/src/lib.rs:1116-1124`, `crates/sim-engine/tests/unit/runs.rs:16-23`,
  `crates/sim-engine/tests/unit/instants.rs:287` and `:332-353`, and
  `crates/sim-engine/tests/compile/fail/core_of_another_chip.rs:5` and `:32-33` (in the same lines, so that its
  `.stderr`'s line 34 holds); `crates/sim-vectors/src/plan/limits/tests.rs:309-314` and
  `crates/sim-vectors/src/rules/reads.rs:609-614`, the second product code (the vectors' runner).
- The `.expect`s on `CortexM::new`: `crates/sim-model-cortex-m/src/breakpoints.rs:99-104`,
  `crates/sim-model-cortex-m/tests/unit/run.rs:295-300` and `:351-356`,
  `crates/sim-model-cortex-m/tests/unit/main.rs:199-204`, and `crates/sim-model-bench/src/cpu_only.rs:172-176`.
- The `mod` lines of the new test files, in `crates/sim-engine/tests/unit/main.rs:24-43` and
  `crates/sim-model-cortex-m/tests/benchmarks/main.rs:22-25`.

Beside them, the docs that name `start` or a whole period change: `crates/sim/src/time.rs:1-2`,
`crates/sim/src/budget.rs:6-7`, `crates/sim-engine/src/lib.rs:20-21` and `:395-396` ([Public API](#public-api)),
`crates/sim-engine/src/native.rs:108-111`, `:123`, and `:483-491`, `crates/sim-model-cortex-m/src/lib.rs:118-120`.

## Speed
- Today an access's instant, computed for each access that runs a callback (`crates/sim/src/memory.rs:936`), is a
  multiplication and an addition (`native.rs:492-498`).
- Every benchmark runs at 160 MHz (`cpu_only.rs:32-36`), denominator 1: there the instant stays that multiplication and
  addition, after one comparison of the denominator, and a run's `first_at_or_after` stays one 64-bit division.
  **Target:** the 59 benchmarks of `bench/numbers.toml` within 2 % of their windows, as the gate's speed check reports;
  `membench-registers`, every peripheral access of which runs a callback, is the one that can move. A miss is a design
  finding, not a tuning loop ([principles](../../architecture/principles.md#measured-not-assumed)).
- A denominator above 1 adds a multiply-high, a multiplication, a comparison, and the rounding up per instant asked:
  estimate, not measured, 5 to 10 host instructions. The speed check counts callgrind instructions
  (`bench/numbers.toml:1-3`), in which a hardware division counts as one (`FAILED_APPROACHES.md`, "Measuring speed"),
  so it can't tell the reciprocal from a division; the wall time can. The author measures `membench-registers` at
  48 MHz, the test machines' `CLOCK` at 48 MHz in its worktree and not committed (the bench models count accesses,
  not instants, so the guest's work is the same: `sim-model-bench/src/peripherals/tests.rs:489`): its callgrind
  instructions beside 160 MHz's, and an interleaved wall-time A/B of the two on a quiet host; it reports both.
- **Measured** in [clocks-report.md](clocks-report.md): the 59 windows, membench-registers at 48 MHz in instructions
  and in wall time, and an instant's cost at a denominator above 1.

## Risks
- The bench rule test checks that this note's comparisons and the C model's count alike.
- A clock with a large denominator and a long run: the product past 64 bits takes the 128-bit path; the arithmetic test
  covers the edges near `u64::MAX` and both sides of the switch between the paths.
- A larger `Clock` in the engine's context moves the fields after it (`native.rs:108-126`); those the code reaches
  (`word`, `exit`, the table) lie past byte 127 already, at 32-bit displacements (`native.rs:262-270`), so no block's
  code grows.
- The change touches 25 files, each line mechanically, 12 in `src/` and 13 in `tests/`:
  `git ls-files 'crates/*.rs' | xargs grep -lE 'Clock::new|Budget \{|PeriodNotWhole|cycle_at_or_after|CortexM::new\('`.

## Mechanisms added, each with what it replaces
The anchored clock with its reciprocal replaces the period-only clock and `PeriodNotWhole`; `Budget`'s clock numbered
from the run's start replaces its `start` and the engine's `start`; `machine_with_clock` replaces the one frequency of
`machine_on`. Nothing else.

## What it deletes
`PeriodNotWhole`, `Clock::after`, `Clock::cycle_at_or_after`, `Budget.start`, the engine context's `start`
(`native.rs:123-124`, `:220`), `CortexM::new`'s error and the `.expect`s on it, `NO_CLOCK`'s compile-time check
(`native.rs:41-46`), the invariant `cpu-only-clock` (`cpu_only.rs:146`, `:172-176`; its entry
`specs/planned/memory-access/models.md:189`), and the `# Panics` texts of `machine` and `machine_on`
(`cpu_only.rs:145-146`, `:157-158`).

## Changes after the design read
The design read's ten findings, folded with the human's answers (2026-12-10):
1. No division per access: the reciprocal, kept by `renumbered`, the author's spike, and the exactness law
   ([How a clock is exact](#how-a-clock-is-exact)).
2. Speed: the path at denominator 1 stated; 48 MHz measured with a wall-time A/B; 59 benchmarks, not 55
   ([Speed](#speed)).
3. Ranges: `renumbered` past the last instant, the widths, the reduced fraction, the law's saturation, and their cases
   in the arithmetic test.
4. Rounding: the earlier text called rounding up the concept's sampling rule; it isn't: rounding up agrees with the
   exact edge only for the edges at or before an instant, and the concept's sample is strict. The human's first
   answer, exact comparisons (2026-12-10), broke the round trip (`first_at_or_after(edge(n))` was `n + 1` for an edge
   between two picoseconds); the second, one integer time line (2026-12-11), is in [Decisions](#decisions).
5. Tests that change: every line, each path and line checked ([Tests that change](#tests-that-change)).
6. 48 MHz and 120 MHz: test files of their own with an exact reference, and `machine_with_clock`.
7. What it deletes: `cpu-only-clock`, the machines' `# Panics` texts, and `NO_CLOCK`'s check.
8. The public API: decision C ([Public API](#public-api)).
9. The files: 25, not 24, with the command that lists them ([Risks](#risks)).
10. Worked values at the extremes ([clocks-extremes.md](clocks-extremes.md)).

## Decisions
The human's, 2026-12-10 and 2026-12-11:
- An edge is at its instant, its exact value rounded up to a whole picosecond, and every comparison is between
  instants (2026-12-11, in place of exact comparisons). Why: one integer time line, whose functions agree with each
  other; nothing scheduled on an edge happens before it has fallen, and the error is under a picosecond.
- No gating in this milestone; it stays design. Why: no `sigbench` kernel gates a clock's edges.
- The public texts change: `renumbered` for `from_edge`, `divided(k: NonZeroU64, phase: CycleAt) -> Self`, the derives,
  `#[must_use]`, and the docs of `CycleAt` and `CycleCount` on a clock's edges. Why: Rust's naming (C-CONV: `from_`
  names a constructor), a divider that can't fail, and edges that are any clock's, not only a core's.
- `Budget` holds the core's clock numbered from the run's first cycle, and no `start`. Why: the run's start is the
  clock's edge 0, one fact in one place.

The human's, 2026-12-11, on the author's questions:
- `Budget`'s doc has a paragraph break after "its cycles at its clock.", its words unchanged. Why: the denied lint
  `too_long_first_doc_paragraph`.
- Two clocks are equal where their exact edges and numbering are; a clock whose period passes 2^64 ps, which the fields
  can't hold exactly, keeps only its edge 0's instant, so it equals another such clock of the same edge-0 instant.
  Clocks whose later edges lie past the range but whose periods differ stay unequal
  (`Clock::new(1 Hz, Instant::MAX) != Clock::new(4 Hz, Instant::MAX)`). Why: equality by exact edges needs no
  normalization; the saturated clock holds no more than its edge 0.
- An instant at a denominator above 1 costs 19 host instructions more than at 1 (the estimate was 5 to 10), accepted
  now and measured again in feature 7, whose bench models read instants and whose clock kernel runs the core at 48 and
  120 MHz. Why: no model reads an instant yet, so no benchmark shows it.
- The other features' test lines of [Tests that change](#tests-that-change), as drafted, with four more the build
  needed: a `mod` line, an import, an unused import gone, and `Clocked::instant` moved to `programs.rs`, its only user.
