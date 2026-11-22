# Crates

Crates: every crate of the workspace
Read first: [Architecture](README.md)

The simulator is one Cargo workspace of small crates in layers. A crate depends only on crates in its own or a
lower layer, and only along the edges that `tools/layers/layers.toml` allows; the layer check of the gate
enforces both. The layers keep the models free of the core, the JIT, and the machine, and keep the only `unsafe`
code in one module of the engine.

The crate list and the layer diagram are generated from `tools/layers/layers.toml` and each crate's description
(docs tooling).

## How it works
The layer check (`tools/layers/check.py`, a stage of the gate) reads `cargo metadata` and fails on:
- a crate missing from `tools/layers/layers.toml`;
- a normal or build dependency on a workspace crate that is not an allowed edge;
- a product crate that depends on `sim-harness` or `oracle-unicorn`;
- a crate other than `sim-engine` without `#![forbid(unsafe_code)]` in `src/lib.rs`.

The main rules the allowed edges encode:
- Peripheral models (`sim-periph-stm32`) depend only on `sim-types`, `sim-time`, `sim-periph`, `sim-regs-macro`,
  and `sim-iface`; never on the core, the ISA, the JIT, the machine, or a board.
- `sim-cortex-m` may use the ISA abstraction (`sim-ir`, `sim-isa`) and its own front-end (`sim-isa-thumb`), but
  never the JIT or the machine. The machine drives the core through the `Cpu` trait of `sim-periph`.
- The public API of `sim-engine` accepts only `sim-ir` blocks; Cranelift IR, the frame, and the page table never
  leave the crate. See [engine](engine.md).
- Host platform code (host clock, CPU name, and per-OS calls) lives only in `sim-host`.

The only `unsafe` code is in the private `runtime` module of `sim-engine`; every other module of `sim-engine`
has `#![forbid(unsafe_code)]`.

## Details and edge cases
- `sim-board-armcm33` holds the generic `ARMCM33` machine that firmware built for the CMSIS `ARMCM33` device
  expects, such as CMSIS-6 `CoreValidation`; the U585 map does not provide it, because its code is not at 0. It
  shares `Assembly`, `Board`, and the command line with the U585 boards through `sim-board`.
- `sim-trace` has no code: no trace sink and no Tarmac writer exist.
- Hosts: Linux, Windows, and macOS, each on x86-64 and AArch64; `deny.toml` checks the dependency graph for all
  six targets.
- Workspace settings: `rust-toolchain.toml` pins Rust 1.99.0. `[workspace.lints]` makes clippy's `all` group an
  error and `pedantic` a warning, and denies `unsafe_code`. `clippy.toml` disallows `HashMap`, `HashSet`,
  `Instant`, `SystemTime`, and `std::thread::spawn` for determinism. `deny.toml` holds the license allowlist and
  the ban on duplicate versions; see [dependencies](dependencies.md). `.cargo/config.toml` links with mold on
  x86-64 Linux.

## Decisions
- Layers with an explicit list of allowed edges, checked by the gate.
- The only `unsafe` code is in the `runtime` module of `sim-engine`.
- Own platform code goes into the layer-0 crate `sim-host`, as ports over mature crates. Why: no per-OS code and
  no `unsafe` elsewhere.
- `sim-board-armcm33` is a board crate of its own, with `sim-cortex-m` as a peripheral crate. Why: a home for the
  generic machine until the crate structure is revisited.
