# Spike: from the core's clock to a peripheral's without the instant

Status: a spike before feature 3a of [dma](../README.md) sets its speed target ([the note](../membench-guest-time.md)).
Study code and every result: [clock-translation/](clock-translation/), patches against 21fbbfa6d. Nothing in `crates/`,
`tools/`, or `bench/` changed.

## Short answer
- **It works, and on the core's own clock it is free.** `membench-registers`' mix on guest time costs 0.6 % fewer host
  instructions than today's access count, where the instant costs 27 % more, and 26 % with the reciprocal.
- **The conversion was the smaller part.** Forming the instant costs a poll 26 instructions, about 14 of them a frame of
  six pushed registers in the engine's helper. The frame goes when no path on the access needs the instant.
- **A clock that isn't the core's** costs 9 % on the mix, about 10 instructions per access, where the constants can't
  overflow, and 24 % with a 128-bit path beside them, whose call brings the frame back.
- **Exact:** `sigbench`'s 56 traces replay, and today's result is met at every cycle under a condition that every clock
  of the bench board meets.
- **One question for every clock,** answered 1 to 1 at run time where the clock is the core's, costs 4 % on the mix.
- **For 3a:** direct translation by that one question, as a feature of its own before 3a, and 5 % as 3a's target.

## Setup
- **Variants:** a, today's access count; b, guest time with the division; c, b with the reciprocal of [3a's
  note](../membench-guest-time.md#the-conversion-in-simtime); d, direct translation; e, d with both peripherals behind
  a general relation of two clocks; f, e without its test for 2^64; g, d with c's reciprocal; h, f with a test at run
  time for two equal clocks, which then returns the cycle. In d the model knows at compile time that its clock is the
  core's.
- **ELFs:** a runs today's, the others the kernels retuned as 3a has them (`kernels.patch`), which make the same
  accesses, within 0.2 %. So a small negative rise is the kernels' lost poll counters, not the mechanism's.
- **Host instructions:** `count.py`, by `bench.measure_one`, as `./x bench` counts a window. A division counts as one.
- **Time:** `wall.py`, user time of whole runs of 100 times the gate build's calls, pinned to a core, interleaved, 9
  rounds, on a Ryzen 7 7840U under a load of 1.7 to 2.3 of 16 threads, so not a quiet machine.

## The rises
Host instructions against a, measured with `count.py` ([results.txt](clock-translation/results.txt)):

| Benchmark | b, division | c, reciprocal | d, direct | e, general | f, general, no test |
|---|---:|---:|---:|---:|---:|
| the mix | +26.8 % | +25.9 % | -0.6 % | +23.8 % | +9.1 % |
| `poll-short` | +30.3 % | +30.3 % | -0.2 % | +28.6 % | +11.0 % |
| `poll-long` | +30.9 % | +30.9 % | -0.0 % | +29.8 % | +11.5 % |
| `timebase` | +49.3 % | +34.2 % | -0.6 % | +23.9 % | +8.9 % |
| `status` | +24.3 % | +24.3 % | -1.7 % | +22.4 % | +8.4 % |
| `items`, `writes`, `config` | -0.7 to -1.5 % | the same | the same | the same | the same |
| `sigbench`'s five kernels | 0.0 % | -2.8 to -5.9 % | -2.9 to -9.4 % | as d | -3.6 to -10.8 % |
| `coremark`, `membench-system` | 0.0 % | 0.0 % | +0.3 % | +0.3 % | +0.3 % |

Time against a, medians, measured with `wall.py`:

| Benchmark | b | c | d | e | f |
|---|---:|---:|---:|---:|---:|
| the mix | +14 % | +14 % | -5 % | +11 % | 0 % |
| `poll-short` | +18 % | +17 % | -5 % | +13 % | +1 % |
| `timebase` | +40 % | +30 % | +2 % | +22 % | +10 % |
| `status` | +23 % | +23 % | -4 % | +21 % | +6 % |
| `items` | -1 % | 0 % | 0 % | 0 % | 0 % |

- **What d still costs:** a load of the cycle at which the budget ends, an addition, and a subtraction, in place of the
  count's load, addition, and store. The poll's hot path has 41 instructions in a and in d, and 68 in b.
- **What the general case costs:** a multiplication, an addition, a multiply-high, and a correction by one, about 10
  instructions (f). The test for 2^64 with its call takes 15 more (e), the frame among them.
- **One question for both** (h): the mix +4.4 %, `poll-short` +5.4 %, `poll-long` +5.7 %, `timebase` +5.1 %, `status`
  +3.8 %. The constants' load and the test cost about 5 instructions per access.
- **The reciprocal beside d** (g) saves nothing in instructions: the divisions left are the wake-ups'. On `sigbench`'s
  mix it may save time, 9 % against 6 % for d, but the ranges of 5 rounds overlap.
- **The 0.3 %** on code that reaches no bench peripheral is unexplained: the access grew by a word.

## What the prototype changed
- **`sim::time`:** `Moment`, an instant with a cycle of the core's clock; `Relation`, the constants P, O, and Q of two
  clocks with the reciprocal of Q.
- **`sim::memory`:** the closure that gives an access's instant gives a `Moment`; `Access::cycle` beside
  `Access::instant`. The compiler drops the half that no target reads.
- **`sim::signal`:** `Edges::count_by`, a count at a cycle of the core through a `Relation`.
- **`sim-engine`:** the context holds its `end` a second time, on the core's own numbering; `Budget` gained the core's
  cycle at the run's start, which `CortexM::run_until` already has (`crates/sim-model-cortex-m/src/lib.rs:342`).
- **The bench models:** `BenchFlag` and `BenchCounter` read `Access::cycle`; the timers count by a `Relation` made at
  a start and at a switch of the bus clock. Wake-ups and reactions keep their instants.
- **Honest limits:** the relation of a timer is made against a constant 160 MHz, not the core's clock input. The other
  crates' tests build a `Budget` and weren't compiled.

## The API it needs
A model asks "how many ticks of my clock are there now". The shape, for the design note to settle:

| Item | Side | What |
|---|---|---|
| a count at an access, `Edges::count` taking the access, or a function beside it | public API | the model's one question; P, O, and Q stay inside `Edges` |
| `Access::instant` | public API, kept | for a model that needs an instant after all; only such a target pays for it |
| `Access::cycle` | crate interface | the core's cycle; public, it would tempt a model to take the core's clock for its own |
| `Edges::new`, `Edges::change` | public API, the same | they take a clock; the constants are made there |
| the moment in place of the instant in `Bus::read` and `Bus::write` | crate interface | the engine and the tests pass it |
| `Budget`'s first cycle | crate interface | the core's numbering across runs |
| the relation of two clocks | private to `sim` | tests for 1 to 1 at run time (h) |

- **Which clock a model is on:** its `Edges` knows, as today. A model on several clocks holds one per clock.
- **When the model's clock changes:** `Edges::change`, in the reaction, as today; one division there.
- **When the core's clock changes:** every relation is stale, and no model hears of it today. The core switches at a
  run's start (`run_until`, `clock != self.clock`), so the framework can number its segments, and an `Edges` whose
  number differs from the access's makes its constants anew, one comparison per access. The alternative, a connection
  from the core's clock to every model, puts the burden on each chip. Neither is built.
- **Wake-ups and the agenda stay on instants.** A model's next event is an edge, `Edges::at`, and the agenda orders
  models of many clocks, which only instants do. A wake-up counts by its instant, as today.

## Exactness
- **The formula:** with the core's period Nc / Dc ps and the peripheral's Nb / Db, both from exact anchors, P / Q is
  Nc Db / (Nb Dc), reduced, and O the difference of the anchors in the same unit. The count at cycle n is
  floor((n P + O) / Q), one rounding down of an exact value.
- **Against today:** today rounds the core's edge up to a whole picosecond first. The two differ only where an edge of
  the peripheral lies between the core's exact edge and its rounded instant. - The core's edges on whole picoseconds,
  as at 160 MHz: never, for any other clock. - Two clocks from one anchor whose frequencies have a least common
  multiple up to 10^12 Hz: never, since their edges are then equal or a picosecond apart at least. - Else rarely, by
  one tick: 61 of 200 000 cycles picked beside an edge, for 120 MHz and 999 999 937 Hz (`exact.py`).
- **So the framework must keep one rule:** a wake-up at an instant and a count at a cycle would otherwise disagree on
  such a pair. The relation exists only where one of the two conditions holds; every other pair counts by the instant.
- **2^64:** n P + O passes it after 228 years at 160 MHz to 32.768 kHz (P 16) and 1 200 years to 48 MHz (P 3), but after
  minutes for frequencies without a common factor (P near 10^8). A test per access costs the frame (e). Making the
  constants anew at a run's start, by one comparison there against the earliest limit of the chip, keeps f's cost. That
  isn't built.
- **A change in the middle of a run:** the peripheral's clock changes in a reaction, at an instant, and
  `Edges::change` counts the old clock up to it; `sigbench-clocks` and the traces cover it. A change of the core's
  clock ends the run after the access that made it, and its cycles and constants hold until then, so no access sees
  half a change. Reasoned, not run.
- **Checks passed on d:** the 55 tests of the `sig` models, the traces among them, and the 12 benchmark tests, whose
  runs in slices and without the fast path end alike.

## The hosts' C model
Nothing changes. It already translates directly: floor(n × cycles / instructions) (`sig_peripherals.c:131-134`), O
being 0. Its clocks then count from the bench cycle (`:36`). The two floors must stay two: one floor of the product of
the ratios is another value, and sim's bench cycle is a whole one too. Its 128-bit division per access is small beside
a competitor's exit from its translated code; unmeasured.

## Recommendation for 3a
- **Variant h,** direct translation behind one question for every clock, and a target of 5 % for the mix; measured, it
  is 4.4 %, with the two comparisons of CT-Q3 still to come. d's -0.6 % needs models that take the core's cycle for
  their own clock's, which is wrong as soon as the core's clock changes. The 10 % target of 3a's note holds even for
  f.
- **A feature of its own, before 3a:** it changes the bus's closure, `Budget`, the engine's context, and public API
  that the human agrees word for word, and its test is another: every value, line, and cycle unchanged, `sigbench`
  faster. Its users exist: `sigbench`'s timers for the general case, and its converter for the core's clock. 3a then
  only asks for the count.
- **The reciprocal leaves 3a.** Beside d it moves no instruction count (g). It stays a candidate for wake-ups, to be
  decided by a time measurement on a quiet machine.
- **Later,** with the first chip whose core changes its clock under a running peripheral: nothing. The segment's number
  belongs in the first feature, since a wrong count after a switch would be silent.

## Open points
- CT-Q1: the form of the public count, and whether a model on the core's clock asks the same question.
- CT-Q2: the 0.3 % on `coremark` and `membench-system`.
- CT-Q3: the cost of the segment's comparison per access and of the limit's comparison per run; both unmeasured. The
  first may use up what is left of the 5 %.
