# Spike: the board

Status: report of the spike of feature 3 of the [milestone](README.md#features), throwaway code. The
commits it names are the patches of [spikes/board.patch](spikes/board.patch), each under its commit's hash; no branch
holds them. They apply to the code of feature 1. `file:line` is at `eaced40fa`; `memory.rs`, `board.rs`, and `signal.rs`
are `sim`'s. Read first: [the concept](concept.md#boards)

A board works, and the chip's author writes nothing twice. The compiler makes the board's lists from the chip's. No
benchmark rises over 0.73 %, on a board or without one. A delivery to a model with no target costs what one to a model
with a target costs.

## The numbers
`./x bench`, the change of the window's host instructions against the base. "Largest rise" is over all benchmarks.

| Variant | Runner on | `sigbench` | `sigbench-chain` | `all` | Largest rise |
|---|---|---|---|---|---|
| F `5b4ea6712`: models with no target, models of several targets | the chip | +0.00 % | +0.00 % | +0.00 % | +0.01 % |
| L `f67233582`: the board's lists made from the chip's | a board, nothing added | +0.00 % | +0.01 % | -0.18 % | +0.56 %, `irqbench-systick-wfi` |
| | a board, a net and a model on `TIM1`'s output | +0.02 % | +0.54 % | -0.17 % | +0.56 %, `irqbench-systick-wfi` |
| S `42d9d9f8d`: the chip's lists generic over the state | a board, nothing added | +0.00 % | +0.00 % | +0.00 % | +0.01 % |
| | a board, a net and a model on `TIM1`'s output | +0.02 % | +0.54 % | +0.02 % | +0.54 %, `sigbench-chain` |
| T `eaced40fa`: L, fitted arrays, two value types | the chip | +0.00 % | +0.01 % | +0.00 % | +0.11 %, `irqbench-systick-wfi` |
| | a board, a net and a model on `TIM1`'s output | +0.02 % | +0.54 % | -0.17 % | +0.73 %, `irqbench-systick-wfi` |
| | a board, 120 models that do nothing | +0.03 % | +0.13 % | -0.16 % | +0.73 %, `irqbench-systick-wfi` |

On a board of L, seven of the eight `membench-registers` windows fall by 1.5 % to 5.7 %. S on a board doesn't show it,
so it isn't a gain of boards. The cause isn't examined.

| Host instructions, `spikes/board-toys.sh`, at T | |
|---|---|
| a write that sets no line, the loop included | 211 |
| a write whose line changes the input of a model with a target | 552 |
| the same for a model with no target, in the same list | 552 |
| one exchange: write, net, echo, its wake-up, net, model of the chip; four changed inputs | 1 854 |

| Rebuild of `sim-model-bench` and its runner, CPU seconds, about 5 % noise | `dev` | `release` | Runner's size |
|---|---|---|---|
| base | 3.1 to 3.4 | 11.1 to 11.8 | 3.29 MB |
| F, the chip | 2.9 to 3.2 | 11.3 to 11.8 | 3.29 MB |
| L, a board | 3.0 to 3.3 | 13.1 to 14.7 | 3.70 MB |
| L with fitted arrays, a board (`4002697ae`) | 3.0 | 12.0 to 12.3 | 3.39 MB |
| S, a board | 2.8 to 3.0 | 10.9 to 11.5 | 3.31 MB |
| 500 targets, 512 connections, the chip alone | 3.4 to 3.5 | 8.2 to 9.6 | |
| the same on a board of L that adds 512 | 6.3 to 6.4 | 12.6 to 13.7 | |

## 1. The chip's lists over the board's state
**L: a `Board` is a `Chip` by a blanket implementation** (`board.rs:19`, `board.rs:323`). Each function over the board's
state is one generic over the board and the place in the chip's list, 32 times `H` plus `L` (`board.rs:89`). It reaches
the chip's state and calls the entry there, a constant, so the call folds away. `CortexMChip` follows by a second
blanket implementation (`sim-model-cortex-m` `lib.rs:72`).

```rust
// The chip's author: as today, plus each pin's two ends, named once.
impl Producer<Mcu> for PinsOut { .. }
impl<const P: usize> Consumer<Mcu> for PinIn<P> { .. }        // new: Connect's consumer half
// The board's author:
impl Board for MyBoard {
    type Chip = Mcu;
    type State = Self;
    const PARTS: &'static [External<Self>] = &[External { name: "echo", wake: .. }, External { name: "net", wake: .. }];
    const WIRES: &'static [Connection<Self>] = &[             // in any order
        Connection::of::<Wire<OnChip<PinsOut>, 0, Pad>>(),
        Connection::of::<Wire<Line, 0, OnChip<PinIn<0>>>>(),
    ];
    fn chip(state: &Self) -> &Mcu { &state.mcu }
    fn chip_mut(state: &mut Self) -> &mut Mcu { &mut state.mcu }
}
let bus = Bus::<MyBoard>::new(..);                            // and CortexM<MyBoard>
```

| Way | Chip's author | Board's author | Errors |
|---|---|---|---|
| L | nothing | `Board` | a forgotten `OnChip` or `chip()` is an error at its line; a wrong name is a panic of the wiring that doesn't name the connection |
| S | every list, target, and closure over `S: Holds<Mcu>`: 142 of the 632 lines of `machine.rs` replaced, the lists' lengths by hand | `Holds`, `Chip`, `CortexMChip`, and the merged list with its length | a forgotten `held_mut()` is "no field `sig` on type `&mut <C as Chip>::State`" |

**What fails** on the pinned Rust 1.99, each tried alone:
- a function pointer as a const generic parameter is forbidden;
- a closure that captures the chip's function is no `fn`;
- a loop's index is no const generic argument, so L writes its 32 by 32 places out in two macros;
- an array can't have the length `A::LIST.len() + B::LIST.len()` of two traits' constants, so L's lists come from arrays
  of 16, 64, 256, or the bound's entries (`board.rs:297`).

A bus that reads both lists side by side isn't built: L costs nothing there, and it would change every leaf.

## 2. The benchmarks
**No.** The numbers are above. A chip with no board has the base's window within 0.01 % on `sigbench` and 0.11 % on any
benchmark.

## 3. Merging
**The compiler sorts the merged list by producer** (`board.rs:273`), so the board's author keeps no order. Sorting is
needed only because a target's connections are one range. A rebuild of a board of 1 024 connections takes 2.9 s more in
`dev`. A chip and a board with more than `MAX_CONNECTIONS` together don't compile. A `Connection` grows to 104 bytes,
from 64 by its fields.

## 4. A model with no target
**It has a name, a string** (`memory.rs:414`), which a producer and a consumer give in place of a base
(`memory.rs:560`). Types can't identify it: comparing two `TypeId`s in a constant isn't stable.
- **The core** is the consumer with neither a base nor a name, so only its changed inputs end a run (`memory.rs:1652`,
  `memory.rs:1904`). Host code is the producer with neither.
- **Places.** Each producer has a place: a target's index, or 512 plus the index of a model with no target
  (`memory.rs:878`). `commit_wave`, `react_wave`, and `wake_instant` go by the place, not by the target, so both kinds
  start waves.
- **The slot** follows the chip's models in the agenda. A net gets one too and never uses it. 120 idle ones cost
  `sigbench` 0.03 %.

## 5. One model of several targets
**The targets name their model's first one** (`Chip::OWNED`, `memory.rs:409`). All share its place, so its slot, its
marks, and its connections, and a callback of any of them delivers. A reaction gets the view of the target that its
connection names, so a pin's change reaches its own port's bytes. The built form keeps today's `Model`; a list
`Model::targets` in place of `target` says the same in one place.

**Open:** a wake-up gets the bytes of the first target alone. A GPIO model that stores `IDR` of several ports at its
wake-up needs a view of all of them.

## 6. Two value types
**Yes.** `Producer::SET` numbers a model's outputs (`memory.rs:565`), and each word of marks names a connection that
reaches it (`memory.rs:1322`). The test `one_model_delivers_its_outputs_of_two_value_types` (`board.rs:440`) has a
second type. Beside L it adds at most 0.22 points to a benchmark.

## 7. Host code
**`CortexM::drive` sets an output that a net listens to, and `core.bus().state()` reads the net.** The output is a
producer with no base and no name, or an external model's own. The change is at the core's now. Each drive discards
every translation, as today.

## The proof
In `crates/sim-model-cortex-m/tests/unit/board.rs`: firmware sets a pin of a model of two ports; a net gives it to an
echo and back to the pin; the echo answers 1 000 001 ps later by its own wake-up through a second net, and firmware
polls the answer.

| Claim | Test |
|---|---|
| exact instants, worked out by hand from the cycles | `the_exchange_s_instants_are_exact` |
| equal in runs of 1 ps, 1 cycle, 9 999 ps, and 250 001 ps, and with the wires reversed | `neither_the_cuts_of_a_run_nor_the_order_of_the_wires_change_a_result` |
| no allocation in more than 200 changes | `deliveries_through_nets_allocate_nothing` |
| an external input's change ends no run | `a_change_of_an_external_model_s_input_ends_no_run` |

The unit tests, doctests, and benchmark tests of `sim`, `sim-engine`, `sim-model-cortex-m`, and `sim-model-bench` pass
at T, unedited. **`compile_rules` of `sim` fails**: 18 of its cases give the same errors, but their stored text quotes
lines of `memory.rs` that changed. The feature writes them anew.

## What the concept has to change
1. **Host code** can't use `Bus::drive` where a core runs: it has `CortexM::drive`, with the cost under 7.
2. **"It only has no target"** isn't all that an external model lacks: it has no identity either, and needs a name.
3. **Merging** is no obstacle. The chip's functions over its own state were the one that needed a mechanism.
4. **A model's targets**: one view per operation is enough for a callback and a reaction, not for a wake-up.
5. **Two value types** in one model need the numbered outputs of 6, which the concept doesn't mention.

## Not done
- `./x check`, `./x gate`, and wall-clock time. Clippy reports four large arrays in constants of `board.rs`.
- A chip that has models with no target itself: a board refuses it.
- A check of a connection's names in `Connection::of`, whose error would name the connection, as `LINE`'s does.
