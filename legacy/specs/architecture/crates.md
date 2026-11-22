# Crates

Crates: every crate of the workspace
Read first: [architecture](README.md)

The simulator is one Cargo workspace of small crates in layers. A crate depends only on crates in its own or a
lower layer, and only along the edges that `tools/layers/layers.toml` allows; the layer check of the gate
enforces both. The layers keep the models free of the core, the JIT, and the machine, and keep the only `unsafe`
code in one module of the engine.

`./x docs-gen` generates the crate list and the layer diagram from `tools/layers/layers.toml` and each crate's description.

<!-- BEGIN GENERATED (tools/docs/gen.py layers) -->
```text
layer 9 │ oracle-unicorn
layer 8 │ sim-docs-tests  sim-harness
layer 7 │ sim-board-armcm33  sim-board-stm32u585
layer 6 │ sim-board
layer 5 │ sim-cortex-m  sim-gdb  sim-periph-generic  sim-periph-stm32
layer 4 │ sim-armv8m-bus  sim-iface  sim-machine
layer 3 │ sim-isa-thumb  sim-periph
layer 2 │ sim-cli  sim-engine  sim-isa
layer 1 │ sim-ir  sim-loader  sim-profile  sim-semihost  sim-time  sim-trace
layer 0 │ sim-host  sim-l1-format  sim-machine-macro  sim-regs-macro  sim-svd  sim-types
```

| Crate | Layer | May depend on | Description |
|---|---|---|---|
| `oracle-unicorn` | 9 | `sim-harness`, `sim-loader`, `sim-semihost`, `sim-types` | Unicorn-based instruction oracle for the harness (GPLv2; never a product dependency). |
| `sim-armv8m-bus` | 4 | `sim-periph`, `sim-types` | The Armv8-M memory system on AHB5 (`Armv8mAhb5`): the attributes and errors of an Armv8-M access. |
| `sim-board` | 6 | `sim-armv8m-bus`, `sim-cortex-m`, `sim-gdb`, `sim-loader`, `sim-machine`, `sim-periph`, `sim-periph-generic`, `sim-profile`, `sim-semihost`, `sim-types` | Board-independent parts of the board crates: `Assembly`, `Board`, the command line and its GDB socket. |
| `sim-board-armcm33` | 7 | `sim-armv8m-bus`, `sim-board`, `sim-cortex-m`, `sim-loader`, `sim-machine`, `sim-periph`, `sim-periph-generic`, `sim-semihost`, `sim-types` | The generic ARMCM33 reference machine (CMSIS CoreValidation target) and its board binary. |
| `sim-board-stm32u585` | 7 | `sim-armv8m-bus`, `sim-board`, `sim-cortex-m`, `sim-gdb`, `sim-iface`, `sim-loader`, `sim-machine`, `sim-periph`, `sim-periph-generic`, `sim-periph-stm32`, `sim-profile`, `sim-semihost`, `sim-trace`, `sim-types` | STM32U585 SoC/board definition and board binary. |
| `sim-cli` | 2 | `sim-profile`, `sim-types` | The `sim` command line: `sim profile show`. |
| `sim-cortex-m` | 5 | `sim-armv8m-bus`, `sim-ir`, `sim-isa`, `sim-isa-thumb`, `sim-machine`, `sim-periph`, `sim-regs-macro`, `sim-time`, `sim-types` | Cortex-M core model: `CortexMSpec`, the register block, the exception model and halting debug, and the processor-internal registers (NVIC, SCB, SysTick, MPU, DWT, DCB, FPB, and others) of the core's window. |
| `sim-docs-tests` | 8 | `sim-armv8m-bus`, `sim-board`, `sim-board-stm32u585`, `sim-cortex-m`, `sim-iface`, `sim-machine`, `sim-periph`, `sim-periph-generic`, `sim-periph-stm32`, `sim-regs-macro`, `sim-types` | The Rust examples of specs/ and docs/ as doctests (writing-style.md); no library code. |
| `sim-engine` | 2 | `sim-ir`, `sim-types` | IR to Cranelift lowering, block cache and invalidation, and the runtime (the only unsafe code): executable memory, entering generated code, trampolines, guest memory arena. |
| `sim-gdb` | 5 | `sim-machine`, `sim-types` | GDB server adapter. |
| `sim-harness` | 8 | `sim-board-stm32u585`, `sim-cortex-m`, `sim-engine`, `sim-ir`, `sim-isa`, `sim-isa-thumb`, `sim-l1-format`, `sim-loader`, `sim-machine`, `sim-periph`, `sim-trace`, `sim-types` | Development test harness (layers L0-L5, oracle port, golden compare, corpus runner). |
| `sim-host` | 0 | none | Host platform ports (layer 0): the profiler's cycle counter, the CPU's name. |
| `sim-iface` | 4 | `sim-periph`, `sim-time`, `sim-types` | Value types of the signed-off external interfaces that v1 models carry on their ports (uart.md). |
| `sim-ir` | 1 | `sim-types` | Intermediate representation shared by all ISA front-ends and the JIT. |
| `sim-isa` | 2 | `sim-ir`, `sim-types` | The instruction-set seam: the InstructionSet trait (translate, typed traps and helpers), translation errors and cycle cost tables. |
| `sim-isa-thumb` | 3 | `sim-ir`, `sim-isa`, `sim-l1-format`, `sim-types` | Thumb/Thumb-2/DSP/FP decoders lowering to the IR. |
| `sim-l1-format` | 0 | none | The L1 vector format (tests/vectors/README.md): state, vectors, loader, and comparison shared by the generator and the simulator's own tests. |
| `sim-loader` | 1 | `sim-types` | Firmware image loading (ELF). |
| `sim-machine` | 4 | `sim-engine`, `sim-host`, `sim-ir`, `sim-isa`, `sim-machine-macro`, `sim-periph`, `sim-profile`, `sim-time`, `sim-types` | Machine descriptions, builder, slots, bus/memory map, executors, and run loop. |
| `sim-machine-macro` | 0 | none | Proc-macro of machine descriptions: #[derive(Composite)]. |
| `sim-periph` | 3 | `sim-ir`, `sim-isa`, `sim-time`, `sim-types` | Peripheral API: the `Peripheral` trait, models as plain structs (inputs, outputs, timers), signal path, register-field runtime, test harness. |
| `sim-periph-generic` | 5 | `sim-machine`, `sim-periph`, `sim-regs-macro`, `sim-time`, `sim-types` | Generic product models that belong to no one SoC: supply, reset controller, fixed clock source; outside sim-periph because the `#[model]` macro emits `sim_periph::` paths. |
| `sim-periph-stm32` | 5 | `sim-armv8m-bus`, `sim-iface`, `sim-machine`, `sim-periph`, `sim-regs-macro`, `sim-time`, `sim-types` | STM32 peripheral IP models, organized by IP version. |
| `sim-profile` | 1 | `sim-types` | Profiling data model: stack keys, the aggregate, and the pprof writer and reader. |
| `sim-regs-macro` | 0 | none | Proc-macro implementing the register DSL. |
| `sim-semihost` | 1 | `sim-types` | Arm semihosting host side. |
| `sim-svd` | 0 | none | Build-time SVD to register-definition generator. |
| `sim-time` | 1 | `sim-types` | Exact rational edge grids: the arithmetic under the clock forms. |
| `sim-trace` | 1 | `sim-types` | Trace sinks and Tarmac writer. |
| `sim-types` | 0 | none | Foundation newtypes: `Instant` (ps), `Ticks`, `Cycles`, `Addr`, `IrqNum`, `Hz`. |
<!-- END GENERATED -->

## How it works
The layer check (`tools/layers/check.py`, a stage of the gate) reads `cargo metadata` and fails on:
- a crate missing from `tools/layers/layers.toml`;
- a normal or build dependency on a workspace crate that isn't an allowed edge;
- a product crate that depends on `sim-harness`, `oracle-unicorn` or `sim-docs-tests`;
- a crate other than `sim-engine` without `#![forbid(unsafe_code)]` in `src/lib.rs`;
- a `.rs` file (tests and comments count) that names `__private` in a crate outside `private_allowed`:
  models reach the hidden module of `sim-periph` only through generated code ([ports](ports.md#guarantees));
- a crate in `private_allowed` that isn't a workspace crate.

The main rules the allowed edges encode:
- Peripheral models (`sim-periph-stm32`) depend only on `sim-types`, `sim-time`, `sim-periph`, `sim-regs-macro`,
  and `sim-iface`; never on the core, the ISA, the JIT, the machine, or a board, but for their L3 tests, which take
  `sim-machine` as a dev-dependency for `Harness`.
- `sim-cortex-m` may use the ISA abstraction (`sim-ir`, `sim-isa`) and its own front-end (`sim-isa-thumb`), but
  never the JIT or the machine. The machine drives the core through the `Cpu` trait of `sim-periph`.
- The public API of `sim-engine` accepts only `sim-ir` blocks; Cranelift IR, the frame, and the page table never
  leave the crate. See [engine](engine.md).
- Host platform code (host clock, CPU name, and per-OS calls) lives only in `sim-host`.

The only `unsafe` code is in the private `runtime` module of `sim-engine`; every other module of `sim-engine`
has `#![forbid(unsafe_code)]`.

## Details and edge cases
- `sim-board-armcm33` holds the generic `ARMCM33` machine that firmware built for the CMSIS `ARMCM33` device
  expects, such as CMSIS-6 `CoreValidation`; the U585 map doesn't provide it, because its code isn't at 0. It
  shares `Assembly`, `Board`, and the command line with the U585 boards through `sim-board`.
- `sim-trace` has no code: no trace sink and no Tarmac writer exist.
- The hosts are Linux, Windows, and macOS, each on x86-64 and AArch64; `deny.toml` checks the dependency graph for all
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
  generic machine until a revisit of the crate structure.
