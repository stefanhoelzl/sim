# Feature 4's report: the gate and the speed of signals

Status: the author's report of [feature 4](signals.md), its [Speed](signals.md#speed) measured on an AMD Ryzen 7
7840U, the host of `bench/numbers.toml`. The toy chip that measured a change per consumer is
[spikes/signal-costs.rs](spikes/signal-costs.rs); its build and its commands are below.

## Summary
- **The gate:** `./x gate` passes on the finished tree, the earlier features' tests changed as the human agreed;
  `./x memcheck -p sim-engine` runs its 896 tests, and all pass.
- **The 59 benchmarks:** no window rises more than +0.06 % (membench-code-packets; membench-code-stream +0.04 %),
  the generated code is the same. The Rust of the CPU-only kernels rises by up to +0.31 % (embench-nbody; 0.08 % to
  0.31 % over the embench rows), over the 0.1 % within which the gate wants the file current, so `./x bench --write`
  wrote `bench/numbers.toml` anew (this feature's commit). No benchmark has a connection: a target's leaf without
  connections is today's, picked by the compiler.
- **A change per consumer** misses the note's estimate: about 52 host instructions where the value didn't change, in
  a chip of three consumers, against 10 to 20 (33 before the diff read's fixes, by another difference); about 130
  where it changed, a reaction of about 20 among them, against 40 to 80 beside the reaction's own work (about 120). Feature 7 measures them again on the kernels ([targets](README.md#targets)), beside the alternative of a
  change that only updates the consumer's state and its slot ([concept](concept.md#signals)).

## A change per consumer
The toy chip: a producer whose word's write sets its `Level` output, and four consumers of a plain word each, whose
reaction counts, sets its own output to the level it took, and stores the count into its word. Each scenario writes
the producer's word N times, at N instants; the cost of a write is the difference of the program's instructions at
N = 3 000 and at N = 1 000, divided by 2 000, which drops the start and the end.

| Scenario | Connections | Instructions per write | Before the diff read's fixes |
|---|---|---|---|
| `none` | none: the access alone | 7 | 7 |
| `one` | to one consumer, the value changed | 69 | 133 |
| `three` | to three consumers, the value changed | 395 | 374 |
| `waves` | to one consumer, whose output feeds a second in the next wave | 395 | 394 |
| `one-same` | to one consumer, the value the same | 51 | 93 |
| `three-same` | to three consumers, the value the same | 163 | 159 |

- **Per consumer where the value changed:** about 130 in the chip of three, (395 - 7) / 3, the reaction's own work
  about 20 of it (the count, the output, and the view's store); the rest is the commit's and the reaction's calls
  through their function pointers, the reaction's view, the hull of its stores, and the bit sets' loops.
- **Per consumer where it didn't:** about 52 in the chip of three, (163 - 7) / 3, a share of the delivery's fixed cost
  among it; 33 by the difference of three and one consumers before the fixes.
- **One consumer** costs less than a third of three: with one connection the compiler folds the list's one function
  pointer into direct calls and inlines them. The difference of three and one, (395 - 69) / 2 = 163 and
  (163 - 51) / 2 = 56, is therefore no cost per consumer: the inlining moves it, not the delivery.
- **A second wave:** 395 - 69, 326: one more consumer, its commit and reaction, and the wave's sets, the second
  consumer's calls not folded.

The diff read's fixes changed the delivery's code: the waves' sets take turns by a toggle in place of a counted range,
and the commit indexes the list as the reaction does. The column before them is the measurement the human's decision
3 ([signals.md](signals.md#decisions)) cites: 33 and about 120 per consumer. The first version measured 177 and 37 per
consumer; the sets as fixed arrays that take turns, their bits added by a mask per word, and each connection carrying
its consumer's bytes gave the numbers before the fixes.

## Commands
The spike's `Cargo.toml`, in a directory under `target/` with the spike as `src/main.rs`:

```toml
[package]
name = "signal-costs"
version = "0.0.0"
edition = "2024"
publish = false

[dependencies]
sim = { path = "../../crates/sim" }

[profile.release]
debug = 1
lto = "fat"
codegen-units = 1

[workspace]
```

```sh
CARGO_TARGET_DIR=target/signal-costs/target ./x cargo build --release --manifest-path target/signal-costs/Cargo.toml
for s in none one three waves one-same three-same; do
  for n in 1000 3000; do
    valgrind --tool=callgrind --callgrind-out-file=target/signal-costs/cg.$s.$n.out \
      target/signal-costs/target/release/signal-costs $s $n
  done
done
```

The totals are each output's `summary:` line.
