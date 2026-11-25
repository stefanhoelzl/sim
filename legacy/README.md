# legacy

The previous implementation of the simulator, kept as reference while the simulator is rebuilt from first
principles. Nothing new is built on it, and no gate checks it. It goes once the rebuild has a way forward.

- `crates/`, `Cargo.toml`, `Cargo.lock`, `clippy.toml`, `deny.toml`: the Rust workspace. It doesn't build: its
  remaining crates depend on the deleted ones below.
- `specs/architecture/`, `specs/planned/`, `specs/glossary.md`: its design, including the reactive-state design in
  `specs/planned/reactive-state/`.
- `docs/`: its user docs.
- `tests/golden/`: golden outputs of its CLI.
- `tools/`: the tools only legacy uses (plan check, docs generator, competitor benchmark, legacy gate parts).
- `bench/`: the benchmark scenarios (`firmware/scenarios/`) with their `common/` and `targets/{u585,stm32}/` layers, and
  the results. Each later milestone or feature takes back the benchmark it first needs; the rest goes with `legacy/`.

## What went
The milestone cortex-m-core replaced these, and its last feature deleted them; the tag `legacy-final` (crates) and
the commit `13e771fc7` (all of them, at these paths) still hold them.
- `crates/sim-ir/`, `crates/sim-engine/`, `crates/sim-isa/`: now `sim::ir`, the interpreter
  (`sim-engine-interpreter`), and `sim::Isa`; the Cranelift backend is out (R29).
- `crates/sim-loader/`: now `sim::elf`.
- `bench/build.py`, `bench/renode/`, `bench/firmware/coremark-port/`, `embench-port/`, and
  `targets/{qemu-an505,renode-l552,unicorn}/`: now `bench/firmware/` and `tools/bench/` at the root.

Shared data stays at the root and is linked here, so the relative paths of the crates keep working:
`tests/vectors` links to `../tests/vectors`, and the `spec` directories of `sim-cortex-m`, `sim-board-stm32u585`, and
`sim-periph-stm32` link to `specs/hardware/`.
