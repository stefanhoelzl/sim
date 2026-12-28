# Feature 5e: what a call without an output costs

Status: design note, drafted from a prototype; its design read is next. Milestone: [dma](README.md). Builds on
[feature 5b](bench-dma-model.md) and [feature 5d](stop-wakes.md). Every `file:line` is at de57d1f19. `memory.rs`,
`master.rs`, and `signal.rs` are `crates/sim/src/memory.rs`, `crates/sim/src/memory/master.rs`, and
`crates/sim/src/signal.rs`; `dma.rs` is `crates/sim-model-bench/src/board/dma.rs`. **[M]** marks what was measured or
run on the prototype ([results](spikes/master-outputs/results.txt)), **[E]** an estimate, **[U]** what nobody verified.

## Goal
After each call of a master the bus asks every connection from the master's target whether the call set its output.
`BenchDma` has 12, a beat has three calls, and most calls set none. The bus finds that out for half the instructions,
and the three measured kernels of `dmabench` get under their targets. The order stays: an output that a call set is
delivered before the transfer that the call returned.

Done when:
- a unit costs at most 2 000 host instructions in `periph`, 2 800 in `message-irq`, and 3 900 in `message-poll`,
  measured [as below](#how-its-measured);
- the generated code of every benchmark is unchanged, and no window of `./x bench` rises by over 0.1 %;
- every test of others passes unedited, `an_output_is_delivered_before_the_transfer_its_call_returned`
  (`crates/sim/tests/unit/masters.rs:486`) among them, and so does [the new one](#tests).

## What the bus does today
```text
 call of the master ──► set_of: every connection of the range, one bit each ──► 0? ──► the Step
                                                                                └────► deliver, in waves ──► the Step
```

- **How a set shows.** `Output::set` adds 1 to the output's own count (`signal.rs:127`, `:152`), and an input keeps the
  count that it saw at its last commit (`signal.rs:198`, `:260`). `pending` compares the two (`memory.rs:817`). There is
  no mark for a model's outputs together: an output knows only itself, and `Connect::OUTPUT` reaches it by a shared
  reference (`memory.rs:720`).
- **After a master's call**, `called` runs `set_of` over the range of the master's target (`master.rs:272-273`).
  `set_of` (`memory.rs:1454`) asks every connection and builds a word with a bit for each. `delivered`
  (`memory.rs:1636`) returns at once where the word is 0.
- **The cost:** for the 12 connections of `BenchDma`, 70 host instructions a call, a load, a compare, a `setne`, a
  shift, and an `or` for each **[M]**, so 210 of a beat's 2 067.
- **The same mechanism serves the other operations:**

| Operation | Where | Form |
|---|---|---|
| a master's call | `master.rs:273` | `set_of` |
| a reaction | `react`, `memory.rs:838` | `set_of` over the consumer's own connections, all 12 for a request into the DMA |
| a model's wake-up | `wake_model`, `memory.rs:1911` | `set_of` |
| a callback on the general path, a master's transfer among them | `watched_general`, `memory.rs:2783` | `set_of` |
| a callback of a watched leaf | `is_left` and `ending_wired`, `memory.rs:2439`, `:2639` | `any_set`, a compare and a jump each; where one is set, `delivering` runs `set_of` (`:2656`) |

## The candidates
Host instructions a unit, all **[M]**. "Rule" is whether the order holds.

| Candidate | `periph` | `message-irq` | `message-poll` | Rule | Why, or why not |
|---|---:|---:|---:|---|---|
| target | 2 000 | 2 800 | 3 900 | | |
| today | 2 067 | 2 885 | 4 007 | yes | |
| no test where the call returned a transfer | 1 933 | 2 750 | 3 872 | **no** | the bound that the diff read of 5b measured |
| (a) the model counts its sets in one word | 1 878 | 2 684 | 3 807 | yes | the cheapest, and public API: [below](#why-no-mark) |
| (b) a mask of outputs per function of a `Master` | | | | yes | saves nothing here, not built: `wake` and `answer` of `BenchDma` can each set all 12 |
| (c) one compare of the added-up counts with those before the call, masters alone | 1 960 | 2 794 | 3 917 | yes | misses `message-poll` |
| (c) with `any_set` first in every `set_of` | 1 937 | 2 737 | 3 859 | yes | a second way to tell a set, for what (d) reaches without it |
| the counts' differences joined by `or`, then one test | 2 085 | 2 934 | 4 056 | yes | the compiler's code for it is slower than today's |
| (d) stop asking for bits until one is set: `any_set`, then `set_of`, after a master's call alone | 1 986 | 2 816 | 3 939 | yes | misses two targets |
| the same after a reaction and a wake-up, too | 1 968 | 2 756 | 3 876 | yes | asks an input twice where one is set, so three tests of `waves.rs` fail |
| the one pass below, in every `set_of` | 1 962 | 2 851 | 3 973 | yes | a source of requests sets an output at most wake-ups and pays the second function each time |
| **the one pass below, after a master's call and a reaction** | **1 944** | **2 723** | **3 842** | yes | recommended |

- **On (a):** the prototype puts one count into `BenchDma` and a function that reads it into `Master`. It has the
  `any_set` form after reactions, so it is a bound for the form, not the form itself.
- **On (b):** both functions end in `go_on` (`dma.rs:328`). From there `fail` and `stop` reach a channel's line and a
  counter's `listens` (`:462`, `:456`, `:445`), and `show_unit` the 2D unit's line (`:675`).
- **On (c):** the counts of the 12 outputs lie side by side, the inputs' in the core's `Lines` and three counters. So
  only the outputs' side can be a snapshot.

### Why no mark
A mark needs a place that `Output::set` can reach. `set` gets the output alone, not the view, so the word would lie in a
type of the framework's that holds a model's outputs, or `set` would take the view. Either is a new way to write a
peripheral, visible to each author, for 35 to 66 instructions a unit under the recommended form. A set of the same value
would mark in it, as it counts today; the commit finds no change and delivers nothing.

## The mechanism
One function in `memory.rs` beside `set_of`, and one that it calls; both answer what `set_of` answers.

```text
 set_after: k = first ──► set? ──no──► k + 1 ... past ──► 0, a load, a compare, and a jump each
                           │yes
                           ▼
 set_from, out of line: bit k, then every later connection asked by the chip's table ──► the word
```

```rust
/// [`set_of`] after an operation that seldom sets one of many outputs, a call of a master or a reaction.
#[inline(always)]
fn set_after<C: Chip>(state: &mut C::State, (first, past): (u16, u16)) -> u64;

/// The bits of [`set_of`] of the range `first` to `past`, whose first set output is the connection `at`'s.
#[cold]
#[inline(never)]
fn set_from<C: Chip>(state: &mut C::State, (first, past): (u16, u16), at: u16) -> u64;
```

- **Two callers:** `called` (`master.rs:273`) and `react` (`memory.rs:838`) call `set_after` in place of `set_of`.
  Nothing else changes ([the patch](spikes/master-outputs/change.patch)).
- **The cost of a call that sets none:** 36 host instructions for the 12 connections, where it was 70 **[M]**. In
  `periph` that is 102 a beat in the master's wake-up and 22 in the reactions. In `message-irq` it is 88 and 77.
- **A call that sets one** pays the second function, whose range isn't a constant, so that it calls each `pending`
  through the table. `BenchDma` sets a line at a block's end or a flag, not at each beat.
- **Each connection is asked once,** as today, so the counts of `waves.rs` (`:250-263`, `:320`) and of `memory.rs`'s own
  tests hold, and so does the debug check in `pending`.

### Which operation takes which form
A model's wake-up and a callback keep what they have. No mark exists, so `set_of` keeps its users:
- `wake_model`: a model wakes because something happens at its instant, and the sources of requests mostly set a line
  there. The early exit made the wake-ups of the two FIFOs' windows dearer, 91 to 93 and 86 to 89 a unit **[M]**.
- `watched_general` and `delivering`: the first has short ranges here, and the second runs only where one is set.
- `any_set` stays for the leaves: they want a jump and no word.

[5a1's waves](eager.md#as-built) and the shared bit of connections 64 apart stay as they are: `set_from` puts
connection `k` at bit `(k - first) % 64`, as `set_of` does.

## How it's measured
The gate's runner, `sim-model-bench`'s example `profile`, runs each kernel's ELF under callgrind as `./x bench` does,
and the self-check of its output passes. The window's instructions, over the units of a call times the calls of the
gate's build ([the counts](dmabench-report.md#a-call-of-each-kernel), `build.DMABENCH`): 1 499 x 42, 8 544 x 8, and
3 928 x 31. [measure.py](spikes/master-outputs/measure.py) does it. Once [feature 5c](dmabench-list.md) lists the
kernels, their rows of `./x bench` show the same.

- **The other benchmarks:** the generated code is the same in all 69. The six of `sigbench` move, by at most
  -0.005 %; no window rises **[M]**.
- **All ten kernels of `dmabench`** fall, by 2.2 % (`ring-out`) to 7.4 % (`copy`) **[M]**.
- **The margins** are 56, 77, and 58 instructions a unit, 1.5 % at the least. A new toolchain can move them **[U]**.

## Public and crate API
None changes. `Master`, `Step`, `Output`, `Input`, `View`, `Connect`, and their texts stay word for word, and no
`#[doc(hidden)]` interface moves. `set_after` and `set_from` are private to `sim::memory`.

## Invariants
- **`output-changes-by-set`** ([signals.md](../../architecture/signals.md#invariants-not-enforced-by-types)) holds as
  it is, with the same reach and the same debug check.
- **The rule of [4b](masters.md)** holds by construction: `called` still finds and delivers the call's outputs before it
  returns the step, for each call.

## Mechanisms, and what goes
| Added | Replaces |
|---|---|
| `set_after` with `set_from` | `set_of` after a master's call and a reaction |

Nothing is deleted. It is one mechanism, the counts of sets, asked in three forms: a word where an operation mostly sets
an output, a word with an early exit where it seldom does, and a yes or no in a leaf.

## Tests
- **New,** in `crates/sim/tests/unit/masters.rs`, with an act `Keep` that sets the line to the value it holds:
  `an_output_that_a_call_leaves_at_its_value_delivers_nothing`. In `wake`, in an `answer` that returns a transfer, and in
  the last, a line set to its value, or set and set back, runs no reaction and wakes no model. It passes on today's code,
  too **[M]**, and holds the rule for a later mark ([patch](spikes/master-outputs/tests.patch)).
- **There already:** an output set in `wake` and one in `answer`, each delivered before the returned transfer
  (`masters.rs:486`); an output that arms its own master (`:592`, `:600`); each line of a range alone and with the next,
  in one word, across words, and past the 64th (`waves.rs`, `each_line_alone`).
- **Tests of others that change:** none **[M]**. The unit tests of `sim`, `sim-engine`, `sim-arch-armv8m`,
  `sim-model-cortex-m`, and `sim-model-bench` pass, with 5b's cases, traces, and slicings and the contended test DMA, and
  so do `sim`'s compile tests with their snapshots. The benchmark tests and the full gate weren't run **[U]**.
- **What they catch [M]:** the test left out where a call returned a transfer fails 4b's test. `set_from` that stops at
  the first set output, or leaves it out, fails 8 and 18 tests.

## Risks
- **A DMA with more outputs** pays 3 instructions for each at every call. A model of 16 channels in one master would pay
  about 50 a call **[E]**. That is the point at which (a) is worth its API.
- **A DMA that sets a line at each beat** pays `set_from` each time; no kernel does. Its cost isn't measured **[U]**.
- **The two forms look alike:** a later author may take the wrong one. The rustdoc of each says when, and the result is
  the same.

## Steps
1. The new test, then the change; the three kernels and `./x bench --write`.
2. `signals.md`, "The delivery in waves" and its "Decisions": which operation takes which form.

## What would change the recommendation
- **Form (a),** with its API for the human, if `message-poll` leaves its target again (58 instructions are left), or a
  chip's DMA has several times as many outputs.
- **`set_after` in `wake_model`, too,** if a model with many outputs and wake-ups that seldom set one comes.

## Decisions
The human's, 2026-12-28:
- The cut is a feature of its own after 5b, in a form that keeps the order. Why: skipping the test where a call
  returned a transfer reaches the targets but breaks 4b's rule and its test.
- 4b's public signatures stay unless a note shows that they can't. This one needs no change of them.
