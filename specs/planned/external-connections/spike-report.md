# Spike: digital signals

Status: report of feature 0 of the [milestone](README.md#features), throwaway code, base `3be01db3d`. The commits it
names are the patches of [spikes/variants.patch](spikes/variants.patch), each under its commit's hash; no branch holds
them. Read first: [the concept](concept.md)

`Digital` can replace `Level`, `Pulses`, and `Clock`. Done plainly, it costs `sigbench` 4.8 %. With marks on the set
outputs and a level read in place, `sigbench` is 2.4 % below the base. The core takes a clock that stops and lines that
move by themselves. One bit-banged edge costs about three times its reference.

## The numbers
Each variant contains the ones above it. The percentages are the change of the window's host instructions against the
base; the generated code changes by 0.00 % in every variant. All numbers are in [spikes/numbers.md](spikes/numbers.md).

| Variant | Commit | `sigbench` | Worst kernel | `all` |
|---|---|---|---|---|
| base2: `Digital` exists, nothing uses it | `9930354d1` | +0.00 % | +0.00 % | +0.00 % |
| A: in place of `Level` | `33900be70` | +4.80 % | +5.89 % | +4.03 % |
| B: in place of `Clock` too | `a9aae1b35` | +4.80 % | +5.91 % | +4.03 % |
| C: in place of `Pulses` too | `e2131a700` | +4.82 % | +5.93 % | +4.04 % |
| D: a commit compares counts of sets before values | `22c0aca7d` | +4.79 % | +5.89 % | +4.02 % |
| M: a mark per set output | `164bdcb60` | +1.50 % | +3.21 % | +1.27 % |
| E: a level in a `Digital` is copied as a level | `ee0b2d379` | +1.50 % | +3.21 % | +1.27 % |
| F: an input keeps its past as a level | `1e994c939` | +1.51 % | +3.22 % | +1.28 % |
| G: a model reads its input's level in place | `5321fce04` | -2.40 % | -1.59 % | -2.00 % |

| Size in bytes | Value | `Output` | `Input` |
|---|---|---|---|
| `Level` | 1 | 8 | 24 |
| `Digital`, A to E | 64 | 72 | 208 |
| `Digital`, F and G | 64 | 72 | 144 |

## 1. The cost of `Digital` everywhere
**Over the 2 % limit when done plainly, under the base with M and G.**
- `Level` causes the whole rise. `Clock` and `Pulses` add at most 0.02 points.
- A profile of `sigbench-chain` at F puts the rest of the rise in register reads, not in deliveries: `Timer::read` asks
  its gate input for a level at every poll, which copied 64 bytes and called a function. G reads it in place.
- D, E, and F don't move the benchmarks. E lowers a marked edge from 973.5 to 855 instructions, but raises the toy of
  300 unmarked connections from 9 313 to 14 932; the cause isn't examined. F saves 64 bytes per input.
- G below the base doesn't mean that `Digital` is faster than `Level`. The marks would speed up `Level` too, and
  `Level` with marks isn't measured on the benchmarks. From the steps D to M, `Digital` itself costs an estimated 1 %.
- No benchmark has an interrupt line. The toy `core-line` changes one line per wake-up. Its cost over `core-wake` is 188
  instructions at base2 and 325 at G. The 480 lines of `Lines` take about 68 KB at F, against 11.5 KB.
- A clock change into the core costs 200 instructions at base2 and 626 at G (`core-clock` over `core-wake`).

## 2. The core
**Yes, for a `Hold`, an endless `Clock`, and a `Clock` that ends. No, for `Bits` as the clock.** The changes are in
`50b939581` and before:
- **`CortexM::run_until`**: where the clock has no edge left, the core stands still and the run goes on with the
  agenda and the models up to its end. A clock's change starts a new segment, and the next cycle is its first edge.
- **`Budget`**: unchanged. The run loop limits its cycles to the edges left in the clock.
- **`Lines`**: keeps the next edge of each line and the earliest of them. A run ends there as at a change.
- **The agenda**: unchanged. The core is a consumer with no target, so it has no slot, and the run loop takes the
  earlier of the agenda's end and the lines' next edge.
- **Why not `Bits`**: its rises have no single period, and `Budget` holds one periodic clock. The same reason makes a
  bit-banged core clock, a `Hold` per edge, not work: a rise from `Hold` to `Hold` gives the core no cycle.

| Proof, in `crates/sim-model-cortex-m/tests/unit/` | Test |
|---|---|
| a stopped clock, started again | `a_level_stops_the_core_and_a_clock_starts_it_again` |
| a clock that ends with no change | `a_clock_that_ends_stops_the_core_with_no_change` |
| a store that stops its own core's clock, a model that starts it | `a_store_that_stops_its_core_s_clock_waits_for_the_model_that_starts_it` |
| a line that rises by itself, awake and in `WFI` | `a_line_published_ahead_is_taken_as_one_that_a_wake_up_moves` |
| eight pulses published once | `a_train_of_pulses_published_once_is_taken_at_each_rise`, which checks only 2 to 8 handlers, not each rise |

A reset of a core on a `Hold` has no test.

## 3. Semantics
**`sigbench` gives the results it gives today.** At G, the 12 benchmark tests pass: each
benchmark gives its verdict at its stored cycles, in one run and in slices. No expected value changed in any test of
`sim-model-bench` or `sim-model-cortex-m`; their tests changed in types and in the call of `Lines::hand_over`.

`Pulses` counted what a level can't, in these places. All are in the tests of `sim`, which still use `Pulses`:
- `two_pulses_of_one_write_are_one_change_and_none_is_lost` expects 2 pulses of one write. With `Digital` it is 1, so
  its expected value would have to change.
- `a_count_across_the_wrap_gives_the_pulses_between` tests the count itself and would go.
- The test consumers that add `change.pulses()` count several pulses per change.

No model of `sigbench` reads the count.

## 4. Only the outputs that were set
**A mark per output, set with the value, and const tables from a mark to its connections.** The model holds its outputs
as `Outputs<T, N>`, an array with a bit per line. `Connect::LINE` names a connection's line, `Chip::MARKS` names the
producers with marks, and the wiring's tables chain each line's connections. It uses no allocation, no `unsafe`, and no
`dyn`. A producer without marks delivers as today, so a chip chooses per producer.

| Host instructions per operation, at G | `Level`, today's way | `Level`, marks | `Digital`, today's way | `Digital`, marks |
|---|---|---|---|---|
| 1 connection, its output changes | 115 | 225 | 248 | 281 |
| 16 connections, one output changes | 593 | 339 | 1 116 | 397 |
| 300 connections, one output changes | 6 206 | 477 | 15 534 | 535 |
| 16 connections, nothing set | 195 | 71 | 199 | 75 |
| 300 connections, nothing set | 3 674 | 71 | 3 679 | 75 |

- At base2, before D, the change of one output of 300 costs 7 202 for `Level` and 20 176 for `Digital`.
- With one connection, marks cost more than they save.
- On the benchmarks, marks take `sigbench` from +4.79 % to +1.50 % (D to M).
- The outputs of one `Outputs` have one value type. That fits only where `Digital` is the one type.

## 5. One bit-banged edge
**867 host instructions at G with marks**, 652 for `Level`. The toy is a register write that sets one of 16 pins, a net
model per pin in one target, and two readers. An operation that sets nothing costs 48, so each of the three changed
inputs costs about 273, against the reference of about 85. Without marks the edge costs 3 966 at G and 5 016.5 at
base2. The toy has no pads, supplies, or pulls, so the real edge costs more.

## What the concept has to change
1. **The edge at a change of clocks.** The concept counts the difference between the old level at `t` and the new one
   from `t` on. For a switch from one clock to another this counts a rise that no clock has. Today a consumer counts
   only the new clock's edges. With the literal rule in the timer, `the_c_model_s_traces_replay_exactly` fails at
   `clocks 3, line 7534` (22 against 19). The spike keeps today's rule. The concept has to say how a consumer tells a
   switch of clocks from a bit-banged rise, or that a producer switches only without a glitch.
2. **A bit-banged clock.** "Counts the edges of a bit-banged pin in one way" isn't true for the core, and the spike's
   timers take only an endless `Clock` or a `Hold`.
3. **A change isn't an edge.** A `Clock` that ended and a `Hold(Low)` are different values of one level. A reaction has
   to ask for the edge, and a consumer of a signal with edges ahead has to wake itself.
4. **Ticks at twice the clock.** `active` and `rest` are at least 1, so a clock's `ticks` run at twice its frequency.
   A consumer that counts rises converts back with 128-bit divisions, which the cost of a clock change shows.
5. **Delivery.** "Only what changed" needs outputs numbered per producer and declared in the wiring.
6. **The target of 85 per pin** isn't met by this delivery, for `Level` either.

## How to reproduce
- A variant: on a branch at `3be01db3d`, `git am` the patches up to the variant's.
- Benchmarks: at the variant, run `./x bench`, which compares with the committed numbers of the base.
- Toys: `./x cargo build --release -p sim-model-bench --example spike --example spike_core`, then
  `specs/planned/external-connections/spikes/toys.sh medge mfan16 core-line`.
- Tests: `./x cargo test -p sim -p sim-model-cortex-m -p sim-model-bench`, all passing at G.

## Not done
- `./x check`, `./x gate`, and wall-clock time.
- `Level` with marks on the benchmarks, and G without marks.
- `Bits` in any model: only its two questions are tested, against a list of every tick.
