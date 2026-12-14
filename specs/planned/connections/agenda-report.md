# Feature 5's report: the agenda's costs, and a reaction against a slot update

Status: measured 2026-12-14 on `connections-feature-5` for [feature 5's note](agenda.md#speed), in host instructions
under callgrind. The spike's numbers, the windows of the 59 benchmarks and of a chip with a slot, are in
[spikes/agenda-end-bit.md](spikes/agenda-end-bit.md). The study is [spikes/agenda-costs.rs](spikes/agenda-costs.rs);
its build and its commands are below. The human decides between R and S
([A reaction against a slot update](#a-reaction-against-a-slot-update)).

## Short answer
- **The 59 benchmarks:** generated code identical, every block; windows +0.5 % at most, all 59 together +0.1 %.
- **A chip with a slot:** CoreMark +1.7 %, membench's plain windows +1.9 % at most; a callback of a target with a slot
  +13 to +18 host instructions on `membench-registers`' windows, within the budget of 20
  ([Decisions](agenda.md#decisions), 18 and 19).
- **The agenda's operations:** a slot set through a callback 111 host instructions with 6 models, 204 with 64; a
  wake-up 68; a run ended early 718; `Edges::at` about 50 and `Edges::change` about 220.
- **R against S:** the work at the wake-up its reaction sets the slot for costs 390 to 665 host instructions more per
  change than the work in the reaction: per kernel call, K4 +45.6 k, K5 +45.4 k, K6 +2.7 k.

## The agenda's operations
Each row is N operations of its scenario in the study's `measured`, at N = 1 000 and 3 000, the difference over
2 000.

| Operation | per operation | beside it |
|---|---|---|
| A write whose callback moves its model's slot, earlier and later in turn, 6 models | 142 | 31 for a write that moves none: 111 for the set |
| The same, 64 models | 235 | 31: 204 |
| A slot set in a tree of `Option`s, 6 and 64 slots | 131, 227 | the loop's own work, the same in each row |
| A slot set in a tree of sentinels, 6 and 64 | 97, 163 | |
| A slot set in an array scanned for its head, 6 and 64 | 98, 591 | |
| A wake-up that rearms 100 ps on | 139 | 71 for a `Bus::wake` with none due: 68 |
| A loop whose store ends the run, its copy warm | 796 | 78 for the loop whose store ends none: 718 per run ended early |
| `Edges::at` at 48 MHz | 52 | with the loop |
| `Edges::change`, 48 MHz and 120 MHz in turn | 223 | with the loop |

- **The tree against a scan** ([Decisions](agenda.md#decisions), 4): at 6 slots the scan costs what the tree of
  `Option`s does less a quarter; at 64, 2.6 times the tree's.
- **`Option` against the sentinel:** the sentinel tree costs about 70 % of the `Option` tree's set. The note keeps
  `Option<Instant>` ("Agenda keys as a bare (Instant, u64) with a sentinel" found the reverse in legacy); a slot set is
  no hot path of the measured windows, so the choice is the human's.
- **A slot set through a callback** costs more than the note's estimate of 15 to 40: beside the tree's walk, the leaf's
  view holds the slot, `wake_at` tests it against the run's end, and the leaf folds the flag into the answer.
- **A run ended early**, 718, is the end's path out of the block, the engine's entry of the copy, the copy's exit, and
  a turn of `CortexM::run_until`'s loop with its `Core::wake`, against the note's estimate of 500 to 600.

## A reaction against a slot update
Toy chips of the kernels' connections, each driven by its producer's update every 8 000 cycles through `Bus::wake`:
K4's update into the converter, which starts a conversion; K5's update into a timer, which starts and at its match
flips its output into a capture; K6's update into the clock block, which switches its clock into two timers, which
count across it, and the core. R does the work in the reaction; S's reaction records the change and sets its slot to
the change's instant, and the work runs at that wake-up.

| Kernel | R per change | S per change | S - R | events per call | S - R per call |
|---|---|---|---|---|---|
| K4 | 913 | 1 303 | +390 | 117 | +45.6 k |
| K5 | 1 449 | 1 922 | +473 | 96 | +45.4 k |
| K6 | 2 701 | 3 366 | +665 | 4 | +2.7 k |

The events per call are the kernels' ([sigbench-competitors-report.md](sigbench-competitors-report.md#feature-2b)).
S's cost is a wake-up of its own per change beside the reaction, and the slot's set and empty: about the 68 of a
wake-up and two sets. `FAILED_APPROACHES.md`'s +32.7 % ("Waking a noted input's model for every change") was the cost
of legacy's machinery; here R is cheaper in every kernel.

## Commands
The study's `Cargo.toml`, in `target/agenda-costs/` with the study as `src/main.rs`:

```toml
[package]
name = "agenda-costs"
version = "0.0.0"
edition = "2024"
publish = false

[dependencies]
sim = { path = "../../crates/sim" }
sim-engine = { path = "../../crates/sim-engine" }
sim-model-cortex-m = { path = "../../crates/sim-model-cortex-m" }
sim-model-bench = { path = "../../crates/sim-model-bench" }

[profile.release]
debug = 1
lto = "fat"
codegen-units = 1

[workspace]
```

```sh
CARGO_TARGET_DIR=target/agenda-costs/target ./x cargo build --release --manifest-path target/agenda-costs/Cargo.toml
for s in set6 nop6 set64 nop64 tree6 tree64 sentinel6 sentinel64 scan6 scan64 wake nowake edges-at edges-change \
    k4r k4s k5r k5s k6r k6s ended kept; do
  for n in 1000 3000; do
    valgrind -q --tool=callgrind --toggle-collect='*measured*' --callgrind-out-file=target/agenda-costs/cg/$s.$n.out \
      target/agenda-costs/target/release/agenda-costs $s $n
  done
done
```

The totals are each output's `totals:` line.
