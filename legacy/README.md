# legacy

The previous implementation of the simulator, kept as reference while the simulator is rebuilt from first
principles. Nothing new is built on it, and no gate checks it. It goes once the rebuild has a way forward.

- `crates/`, `Cargo.toml`, `Cargo.lock`, `clippy.toml`, `deny.toml`: the Rust workspace. It still builds:
  `./x env cargo check --manifest-path legacy/Cargo.toml`.
- `specs/architecture/`, `specs/planned/`, `specs/glossary.md`: its design, including the reactive-state design in
  `specs/planned/reactive-state/`.
- `docs/`: its user docs.
- `tests/golden/`: golden outputs of its CLI.
- `tools/`: the tools only legacy uses (plan check, docs generator, competitor benchmark, legacy gate parts).
- `bench/`: the competitor benchmark's firmware, builder, and results; `./x bench --build` runs `bench/build.py`.
  Each later milestone or feature takes back the benchmark it first needs; the rest goes with `legacy/`.

Shared data stays at the root and is linked here, so the relative paths of the crates keep working:
`tests/vectors` links to `../tests/vectors`, and the `spec` directories of `sim-cortex-m`, `sim-board-stm32u585`, and
`sim-periph-stm32` link to `specs/hardware/`.
