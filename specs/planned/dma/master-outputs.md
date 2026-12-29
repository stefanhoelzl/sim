# Feature 5e: what a call without an output costs

Status: design note; design read's findings in, decided by the human (2026-12-28). Milestone: [dma](README.md). Builds
on [feature 5b](bench-dma-model.md) and [feature 5d](stop-wakes.md). Every `file:line` is at de57d1f19. `memory.rs`,
`master.rs`, and `signal.rs` are `crates/sim/src/memory.rs`, `crates/sim/src/memory/master.rs`, and
`crates/sim/src/signal.rs`; `dma.rs` is `crates/sim-model-bench/src/board/dma.rs`. **[M]** marks what was measured or
run ([results](spikes/master-outputs/results.txt)), **[E]** an estimate, **[U]** what nobody verified.

## Goal
After each call of a master the bus asks every connection from the master's target whether the call set its output.
`BenchDma` has 12, a beat has three calls, and most calls set none. The bus finds that out for fewer instructions, and
the three measured kernels of `dmabench` get under their targets. The order stays: an output that a call set is
delivered before the transfer that the call returned.

Done when:
- a unit costs under 2 000 host instructions in `periph`, 2 800 in `message-irq`, and 3 900 in `message-poll`,
  measured [as below](#how-its-measured);
- the generated code of every benchmark is unchanged, and no window of `./x bench` rises by over 0.1 %;
- every test passes unedited, [those that decide this change](#tests) among them.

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
- **The same function serves the other operations:** a reaction (`react`, `memory.rs:838`), a model's wake-up
  (`wake_model`, `:1911`), a callback on the general path (`watched_general`, `:2783`), and `delivering` of a watched
  leaf (`:2656`), which runs it only where `any_set` said yes (`:2439`, `:2639`).

## The candidates
Host instructions a unit, all **[M]**. "Rule" is whether the order holds.

| Candidate | `periph` | `message-irq` | `message-poll` | Rule | Why, or why not |
|---|---:|---:|---:|---|---|
| target | 2 000 | 2 800 | 3 900 | | |
| today | 2 067 | 2 885 | 4 007 | yes | |
| **a cold branch for each bit, in `set_of` itself** | **1 958** | **2 732** | **3 853** | yes | the human's choice: no function and no caller more |
| the same branch without `cold_path` | 2 026 | 2 827 | 3 949 | yes | misses the three targets |
| the same with `any_set` folded into `set_of` | | | 21 more | yes | a leaf wants a jump and no word |
| no test where the call returned a transfer | 1 933 | 2 750 | 3 872 | **no** | the bound that the diff read of 5b measured |
| (a) the model counts its sets in one word | 1 878 | 2 684 | 3 807 | yes | the cheapest, and public API: [below](#why-no-mark) |
| (b) a mask of outputs per function of a `Master` | | | | yes | saves nothing here, not built: `wake` and `answer` of `BenchDma` can each set all 12 |
| (c) one compare of the added-up counts with those before the call, masters alone | 1 960 | 2 794 | 3 917 | yes | misses `message-poll` |
| (c) with `any_set` first in every `set_of` | 1 937 | 2 737 | 3 859 | yes | a second way to tell a set |
| the counts' differences joined by `or`, then one test | 2 085 | 2 934 | 4 056 | yes | the compiler's code for it is slower than today's |
| (d) `any_set`, then `set_of`, after a master's call alone | 1 986 | 2 816 | 3 939 | yes | misses two targets |
| the same after a reaction and a wake-up, too | 1 968 | 2 756 | 3 876 | yes | asks an input twice where one is set, so three tests of `waves.rs` fail |
| one pass that ends out of line at the first set output, in every `set_of` | 1 962 | 2 851 | 3 973 | yes | misses two targets |
| that pass after a master's call and a reaction alone | 1 944 | 2 723 | 3 842 | yes | the draft's form: two functions beside `set_of`, and a choice at each caller, for 9 to 14 instructions |

- **On (a):** the prototype puts one count into `BenchDma` and a function that reads it into `Master`. It has the
  `any_set` form after reactions, so it is a bound for the form, not the form itself.
- **On (b):** both functions end in `go_on` (`dma.rs:328`). From there `fail` and `stop` reach a channel's line and a
  counter's `listens` (`:462`, `:456`, `:445`), and `show_unit` the 2D unit's line (`:675`).
- **On (c):** the counts of the 12 outputs lie side by side, the inputs' in the core's `Lines` and three counters. So
  only the outputs' side can be a snapshot.

### Why no mark
A mark needs a place that `Output::set` can reach. `set` gets the output alone, not the view, so the word would lie in a
type of the framework's that holds a model's outputs, or `set` would take the view. Either is a new way to write a
peripheral, visible to each author, for 47 to 80 instructions a unit under the chosen form.

## The mechanism
`set_of` keeps its name, its signature, its callers, and its answer. Its loop's body changes:

```rust
if (C::CONNECTIONS[usize::from(k)].pending)(state) {
    core::hint::cold_path();
    set |= 1 << ((k - first) % 64);
}
```

- **An operation that sets no output** costs a load, a compare, and a jump for each connection: 36 host instructions
  for the 12 of `BenchDma` in the listing of `wake_master`, where it was 70 **[M]**.
- **An operation that sets one** jumps to a cold copy out of line, which sets the bit, asks the next connection, and
  jumps back.
- **Why the hint:** without it a unit of `periph` costs 68 host instructions more **[M]**.
- **Each connection is asked once,** as today, so the counts of `waves.rs` (`:250-263`, `:320`) and of `memory.rs`'s own
  tests hold, and so does the debug check in `pending`.
- **`any_set` stays** for the leaves, which want a jump and no word.

## How it's measured
From the root of the tree, `OUT` a directory for the runs:

```text
./x cargo build --release -p sim-model-bench --example profile
uv run --no-project python -I specs/planned/dma/spikes/master-outputs/measure.py \
    target/native/release/examples/profile OUT
```

[measure.py](spikes/master-outputs/measure.py) runs each kernel's ELF under callgrind as `./x bench` does, and the
self-check of its output passes. The cost is the window's instructions over the units of a call times the calls of the
gate's build ([the counts](dmabench-report.md#a-call-of-each-kernel), `build.DMABENCH`). [Feature 5c](dmabench-list.md)
lists the kernels: their rows of `./x bench` guard the windows, but they print no figure per unit, which comes from
these commands.

- **All ten kernels of `dmabench`** fall, by 2.0 % (`ring-out`) to 6.4 % (`copy`), with the same generated code **[M]**.
- **The other benchmarks:** the generated code is the same in all 69. The six windows of `sigbench` fall, by 0.0012 % to
  0.012 %. Eight of `membench` rise by 8 to 24 instructions, 0.0001 % at most: the linker puts the data elsewhere, and
  glibc's `memcmp` takes another path at another alignment. The 55 others are the same **[M]**.
- **The margins** to the targets are 42, 68, and 47 instructions a unit, 1.2 % at the least. A new toolchain can move
  them **[U]**.

## Public and crate API
None changes. `Master`, `Step`, `Output`, `Input`, `View`, `Connect`, and their texts stay word for word, and no
`#[doc(hidden)]` interface moves. `set_of` is private to `sim::memory`.

## Invariants
- **`output-changes-by-set`** ([signals.md](../../architecture/signals.md#invariants-not-enforced-by-types)) holds as
  it is, with the same reach and the same debug check.
- **The rule of [4b](masters.md)** holds by construction: `called` still finds and delivers the call's outputs before it
  returns the step, for each call.

## Mechanisms, and what goes
No mechanism is added. The branch replaces the shift and the `or` of every connection in `set_of`.

## Tests
No test is new, and none changes. These decide "done":
- **`called`:** `an_output_is_delivered_before_the_transfer_its_call_returned` (`crates/sim/tests/unit/masters.rs:486`),
  an output set in `wake`, in `answer`, and in the last call.
- **The set** (`crates/sim/tests/unit/waves.rs`): each line of a target alone and with the next, in one word, across
  words, and past the 64th (`each_line_of_a_target_*`, three tests); the first and the last line and several at once
  (`a_wave_of_one_word_*` and `a_wave_of_more_words_holds_the_connections_whose_output_was_set`); two lines 64 apart
  (`a_line_that_shares_its_bit_with_one_that_was_set_does_not_change`).

Each wrong form, made by hand, fails some of them **[M]**. The numbers are over the 580 unit tests of `sim`:

| Wrong form | Fails | Among them |
|---|---:|---|
| the bit one position too high | 74 | the order test and the six of `waves.rs` above |
| `first` ignored in the position | 33 | the six of `waves.rs` above |
| the first connection skipped | 68 | the order test and the six of `waves.rs` above |
| the loop ends before the last connection | 51 | the order test and five of `waves.rs`, without the two lines 64 apart |
| the loop ends at the first set output | 21 | the six of `waves.rs` above |
| the loop ends after 64 connections | 2 | the lines of a target of more than 64, and the two lines 64 apart |

## Risks
- **A DMA with more outputs** pays 3 instructions for each at every call. A model of 16 channels in one master
  would pay about 50 instructions a call **[E]**.
- **A DMA that sets a line at each beat** pays two jumps for it each time; no kernel does, and the cost isn't measured
  **[U]**.

## Steps
The change with its comment, the three kernels, and `./x bench --write`.

## What would change the recommendation
A later miss of a target is reported with its profile. The fallback is outputs that mark themselves, form (a). It is
public API, so it needs a decision of its own by the human.

## Decisions
The human's, 2026-12-28:
- The cut is a feature of its own after 5b, in a form that keeps the order. Why: skipping the test where a call
  returned a transfer reaches the targets but breaks 4b's rule and its test.
- 4b's public signatures stay unless a note shows that they can't. This one needs no change of them.
- No window of `./x bench` rises by over 0.1 %, where the draft said that none rises: eight `membench` windows rise
  by 8 to 24 host instructions, by where the linker puts the data. Why: it is the gate's own bound, and feature 5a1's.
- One form: `set_of`'s own body changes, for every caller, in place of the draft's two functions beside it. Why: one
  mechanism per concept: replace, don't add alongside. It meets the three targets, and no caller has to choose a form.
- `any_set` stays for the leaves. Why: folding it into `set_of` costs 21 instructions a unit in `message-poll`.
- The draft's new test, `an_output_that_a_call_leaves_at_its_value_delivers_nothing`, is dropped. Why: it holds the
  compare in `Input::take`, which this feature doesn't touch, and no mutation of this change fails it.
- The targets per unit are this feature's, not [5c](dmabench-list.md)'s. Why: this feature moves the cost, and
  `./x bench` prints no figure per unit.
