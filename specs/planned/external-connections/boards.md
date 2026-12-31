# Feature 3: boards

Status: the human agreed its public API, the rewrite of the connections, the checks, and the changed tests (2026-12-31),
those of the [design review](#changes-after-the-design-review) included; done, its diff review's findings fixed

Milestone: [external-connections](README.md). Evidence: the [spike](board-report.md), whose variant L this builds, with
one type of model, one identity, and connections made from their two ends.

Oracle tests: `eff01e2df` `crates/sim-model-bench/tests/benchmarks/` `crates/sim-model-bench/tests/data/sig-traces.txt`
`bench/firmware/sigbench/`

## Goal
A chip, external models, and nets run as one machine on one bus. Done when:
- a chip of any author goes onto a board unchanged, and the compiler merges and checks the lists of both;
- a model has several targets, or none and a name, and both kinds wake, react, and start further waves;
- a connection is made from a producer's line and a consumer, inside a chip and on a board, and `Connect` is gone;
- the board under [Tests](#tests) runs;
- no benchmark's window rises over 2 %, on the chip alone and on a board with a net and an external model; and
  `./x gate` passes.

Out: pads, supplies, and pulls; two value types in one model, and a wake-up that reaches the bytes of several targets
(both feature 4).

## Public API
```rust
// sim::memory
/// A chip, external models, and nets as one machine. Every `Board` is a `Chip`, so `Bus<B>` and `CortexM<B>` run it.
pub trait Board: Sized + 'static {
    type Chip: Chip;
    type State: Clone + Debug + PartialEq + 'static;           // the chip's state, the external models, the nets
    const MODELS: &'static [Model<Self::State>];               // the external models and the nets, each with a name
    const CONNECTIONS: &'static [Connection<Self>];            // the board's own, in any order
    fn chip(state: &Self::State) -> &<Self::Chip as Chip>::State;
    fn chip_mut(state: &mut Self::State) -> &mut <Self::Chip as Chip>::State;
}

/// A model with a slot in the agenda. Its fields are private.
pub struct Model<S> { .. }
impl<S> Model<S> {
    /// The one model of the targets at `bases`: they share its slot and its outputs. Its
    /// wake-up's view holds the bytes of the first of `bases`. No base, or one of no target, doesn't compile.
    pub const fn at(bases: &'static [u32], wake: fn(&mut S, &mut View<'_>, Instant)) -> Self;
    /// A model with no target, such as an external model or a net; its views hold no bytes.
    pub const fn named(name: &'static str, wake: fn(&mut S, &mut View<'_>, Instant)) -> Self;
}

/// How an end of a connection names its model.
pub enum ModelId { Target(u32), Name(&'static str) }           // `Target`: the base of one of its targets

pub trait Producer<C: Chip> {
    type Outputs: OutputSet;                                   // as today
    const MODEL: Option<ModelId>;                              // was `BASE`; `None` where only host code sets it
    const OUTPUTS: fn(&mut C::State) -> &mut Self::Outputs;    // as today
}

/// A consumer's end of a connection, named once, as `Producer` names a producer's.
pub trait Consumer<C: Chip> {
    type Value: Value;
    /// For a `Target`, the one whose bytes the reaction's view holds; `None` for the core.
    const MODEL: Option<ModelId>;
    const INPUT: fn(&mut C::State) -> &mut Input<Self::Value>;
    const REACTION: fn(&mut C::State, &mut View<'_>, Change<Self::Value>) = |_, _, _| {};
}

impl<C: Chip> Connection<C> {
    /// From line `LINE` of the producer `P` to the consumer `K`, of one value type.
    pub const fn of<P, const LINE: usize, K>() -> Self
    where K: Consumer<C>, P: Producer<C, Outputs: OutputSet<Value = K::Value>>;
}

/// The chip's producer or consumer `T` as an end of a board's connection.
pub struct OnChip<T>(..);

// sim_model_cortex_m
/// Interrupt line `N` of the core, a consumer, in place of `Line<T>` and the trait `Interrupt`. A board names
/// it as `Line<N>`, without `OnChip`.
pub struct Line<const N: u16>;
```

A board's author so writes:
```rust
const MODELS: &'static [Model<Self>] = &[Model::named("echo", |b, view, at| ..), Model::named("net", |_, _, _| {})];
const CONNECTIONS: &'static [Connection<Self>] = &[
    Connection::of::<OnChip<PinsOut>, 0, NetPad<0>>(),         // the chip's pin into the net
    Connection::of::<NetLine, 0, EchoIn>(),                    // the net into the external model
];
```

## How it works
- **The chip's lists over the board's state.** For each entry the compiler makes a function that reaches the chip's
  state by `chip_mut` and calls the entry there, a constant, so the call folds away. A named model of the chip is lifted
  too.
- **Merging.** The compiler sorts both lists by producer; a chip's own list stays sorted by its author. The order:
  producers with no model, then those with a target, by the base of their model's first target, then the named ones in
  the order of `MODELS`. For a chip of today it is today's.
  `MAX_CONNECTIONS` and `MAX_TARGETS` bound the chip and the board together.
- **One place per model.** A model's place, by its targets or its name, leads to its slot, its marks, and its
  connections. A target that no `Model` lists is a place of its own, without a slot, as `sigbench`'s clock block; a
  model of several targets has to be listed, also where it never wakes. `Connection::of` checks a `Target` against the
  targets and a `Name` against the models, and its error names the connection. The core is the consumer with no model,
  and only its changes end a run.
- **Debug checks** of `Bus::new`, for what no type carries: one set of outputs per place, in place of per base, since
  the bus reaches a model's marks by one connection; and one connection per input, by the input's address, since a chip
  and a board could both drive one.
- **Host code** sets a producer with no model by `CortexM::drive` and reads a net in `core.bus().state()`. Each drive
  discards the translations, as today.

## Mechanisms
| New | Replaces, and deletes |
|---|---|
| `Consumer`, and `Connection::of` over both ends | `Connect`, one type per connection; `Interrupt` |
| `ModelId`, `Model::at`, `Model::named` | `Producer::BASE`, `Connect::TO`, `Model::target` |
| `Board`, `OnChip` | nothing: the first way to run a chip with models outside it |

## Tests
- The spike's board, written anew: firmware sets a pin, an external model answers through nets by its own wake-up, and
  firmware reads the answer. The instants are worked out by hand from the cycles; the result is the same however the run
  is cut and in either order of the connections; a delivery allocates nothing; an external input's change ends no run.
- One model of two targets: its slot and its marks from either target, and each reaction with its own target's bytes.
- A named model on a chip without a board, and the same chip on a board.
- Compile tests, each a new compile-time assertion or a new case of one: a name no model has, at either end; two models
  of one name, one on the chip and one on the board; one target in two models; a chip and a board with too many
  connections, or too many models, together; a `Model::at` with no base, or on a board's list.
- Debug checks: two producers at two targets of one model; two connections into one input, one the chip's, one the
  board's.
- Existing tests change in types and calls. Three expectations change, in tests of `sim`:
  `a_model_clones_and_shows_its_target` in `watched.rs` and the `Debug` text of a `Connection` in `wired.rs`, which now
  show the `ModelId`s; and
  `two_producers_of_one_base_panic`, whose message speaks of a model, not a base. `connections_out_of_order` gets a case
  of a model of two targets. The `.stderr` files that quote changed lines or names are made anew.

The author measures `./x bench` on `sigbench`'s chip on a board once, and reports it; no board joins the benchmarks.

## Risks
- **A model in a generic item**: `Model::at(&[TIM_BASE[N]], ..)` doesn't compile where `N` is a parameter. The bases
  then go into a constant of their own, as the timers of `crates/sim-model-bench/src/machine.rs` need.
- **Rewriting every connection.** 51 implementations of `Connect` in 16 files, and about 10 of `Interrupt`, become ends.
  The benchmarks' verdicts and the traces of the C model show that nothing else changed.
- **Compile time**: about 1 s more for the runner in `release` on a board, and 2.9 s in `dev` for 1 024 connections.
- **Large arrays in constants**: Clippy reported four in the spike. An exception is the human's to allow.
- **A net's slot** is never used. 120 idle models cost `sigbench` 0.03 %.

## Changes after the design review
The reviewer built the API as a toy on the pinned Rust: every part compiles, with no cycle between constants. Agreed
by the human, 2026-12-31:
- `Bus::new` checks in debug builds that a model has one set of outputs, and that an input has one connection.
- Two more compile-time checks: a `Model::at` without a base, and a `Model::at` on a board's list.
- The text of the API: which bytes a wake-up sees, and `Line<N>` without `OnChip` on a board.
- The three changed expectations under [Tests](#tests), and the unit tests off the oracle line, since their
  connections are rewritten.
