# Comparison with other frameworks

Crates: `sim-machine`, `sim-periph`, `sim-engine`, `sim-cortex-m`
Read first: [architecture](README.md)

How the simulator compares with Renode, QEMU, and SystemC- or DML-based tools: where it's better, where it's
worse by choice, where it follows the same practice, and the risk that remains. The benchmark numbers are in
[benchmarking](../../tools/bench/README.md).

## Better
- MMIO speed: native code and direct handler calls.
- Timing fidelity: instruction-accurate; see [time model](time-model.md).
- Determinism by construction; see [determinism](determinism.md).
- Snapshot ergonomics: a model's struct is its snapshot.
- Re-entrancy safety: signals wait until a later point.
- Pins as nets with resolved drives.

## Worse, accepted
- Breadth: the Renode simulator has hundreds of peripherals and platforms; this simulator models the STM32U585 only.
- ISA-semantics maturity compared with QEMU TCG.
- Snapshots across versions.

## Runtime flexibility
The gap is small. Renode's built-in models also need a rebuild; only a runtime `include` of `.cs` files, Python
peripherals, and `.repl` wiring avoid one. Here every model and every machine is Rust and needs a rebuild.

## Converged with best practice
- Exact clock ratios for time; lazy counters.
- Deferred signals, as in SystemC and DML.
- A register DSL with the get and set split of DML.
- Core and NVIC as one unit.
- A cycle budget per block run.
- Events as data.
- The core configuration as data (`CortexMSpec`).

## Residual risk
Exception-model ground truth: the Unicorn oracle is an old QEMU, and there is no hardware rig. The mitigation is
in [testing](testing.md).

## Limits
- Runtime-scriptable peripherals, for example Python through PyO3, aren't built.

## Decisions
- Code-write detection and snapshot-safety trait bounds are in v1. Why: this comparison showed them as gaps.
