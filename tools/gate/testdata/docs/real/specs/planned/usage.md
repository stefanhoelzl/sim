# Usage model and distribution

Status: signed off, not built
Item: `A-usage-model`
Crates: `sim-cli`, `sim-machine`, `sim-board`
Read first: [machine description](../architecture/machine-description.md),
[external interfaces](external-interfaces.md), [v1 scope](scope.md)

How people use the simulator once the machine description file, the control API, and the distribution are built (v2
and v3). The `sim` binary exists with `sim profile show` only (crate `sim-cli`). This design adds `sim run`, the
machine description file with board files, the bindings for other languages, the user-peripheral workflow, and the
[host bridges](host-bridges.md) that connect a machine to real host tools.

```text
 Rust user ─────────────► crates (cargo, own toolchain) ──────────────────────┐
 Python / JS / CLI user ─► sim build (pinned cargo, rustc, zig) ──► module ───┤
                                                                              ▼
 machine description file (TOML or JSON) ──► registry of components ──► machine ◄── control API
                                                                              ▲   (typed bindings,
                                                          host bridges ───────┘    JSON-RPC in v3)
```

## Concepts
- Component registry: every component type that may be instantiated from outside registers a name and a serde
  config. Examples: boards (`nucleo-u585`) and partners (`tcp-uart`, `uart-recorder`).
- Machine description file: the text form of a machine description. Hand-written TOML or generated JSON, one schema.
  It lists registered types, their parameters, and connections by name.
- Board: a composite with named connectors. A machine description file composes registered boards.
- Control API: the Rust API that defines every operation; front ends are thin layers on it.
- User peripheral: a model that a user writes in a cargo project and registers with `sim::register![..]`.
- Host bridge: a Rust component that connects a simulated interface to a host mechanism; see
  [host bridges](host-bridges.md).

## What users see
### Workflows
| Priority | Workflow | Who | Entry point |
|---|---|---|---|
| 1 | firmware tests in CI | firmware developer | Rust test, Python (pytest), JS |
| 2 | interactive debugging | firmware developer | CLI and GDB, IDE |
| 3 | building boards and models | model and board developer | Rust |
| 4 | running against real host tools (HIL-like) | firmware or system developer | CLI, Python, JS; v3 host bridges |
| 5 | benchmarks and comparison | project-internal | `./x bench` |

Several boards in one machine give multi-node setups ([v1 scope](scope.md)). Fuzzing is not a
goal.

### Connect by name
All components are written in Rust. From any language, a component connects by name:

```python,ignore
m.connect("board.vcp", sim.component("tcp-uart", port=4000))
```

The machine description file is the saved form of the build and connect commands, and the CLI reads the same file:

```text,ignore
sim run --machine my.toml fw.elf
```

### User peripherals
A Rust user publishes crates normally and builds them from source with their own toolchain. A user of pip, npm, or a
binary download writes peripherals in a normal cargo project:

```text,ignore
sim new <name>      # creates the project from a template
sim build           # builds the CLI binary, Python extension module, or Node module
sim vendor          # fetches the dependencies into the project for offline builds
sim toolchain clean # removes the cached toolchain
```

`sim new` creates a `Cargo.toml` with `sim` as a crates.io dependency plus any other crates, and a `src/lib.rs` with a
generated registration list `sim::register![..]`. The list uses no `inventory` crate and no unsafe code. A Rust user builds the same project with `cargo build`.

## How it works
### Who defines what
1. Machine setup (descriptions, composites, boards) is Rust only. New composites are defined in Rust; the machine
   description file composes registered types.
2. All components (models, partners, host bridges) are Rust. Language-native Python or JS components are not planned.
3. Components connect and disconnect by name at run time. A connect or disconnect is a host input at a
   synchronization point and is logged for replay.
   - A point-to-point link accepts only an open interface (an unconnected connector or port), like plugging in a
     cable.
   - On a multi-party net (I2C, CAN, Ethernet), a component may join the existing net at run time with `join`.
   - These are the attach and detach of [attach and detach](external-interfaces.md#attach-and-detach-while-running);
     the [detach guarantee](interface-nets.md#guarantees) applies unchanged.
   - The port and connector table and the net parameters (bit rate, bus speed) for connect by name are specified with
     the first implementation item.
4. Run-time topology is machine state. `connect` creates the component's slot through the builder path under a
   run-time root (`machine.attached.<name>`) and wires it like a build-time connection. The attached set (registry
   type, config, connections) is part of the snapshot. Restore rebuilds those components from the registry and then
   restores their state. Reset keeps run-time connections, and each attached component reacts to its own reset.
   Restore sets the connections to the snapshot's.

### Text as the interface
The Rust API is the definition of the control API ([tool side](external-interfaces.md#tool-side)). In-process front
ends are typed bindings on it: Python through PyO3, JS through napi-rs (Node) and wasm-bindgen (browser), and the
CLI. Out-of-process clients (a socket server, other languages) speak JSON-RPC 2.0 with an OpenRPC document generated
from the Rust API (serde types and a schema emitter; commands, results, and notifications as events). The JSON-RPC
server is part of v3. The machine description file and the JSON messages use the same serde types. Rust parses and
validates the file: types, names, and interface compatibility.

### Distribution
Cargo resolves the simulator's crates and the user's dependencies together, so there are no prebuilt rlibs and no
duplicate-crate problem. The first build compiles the simulator's crates, Cranelift included, which takes minutes;
later builds are incremental. There is no plugin boundary: user models are called like built-in ones (the
`dyn Instance` call per access). In the browser, the whole build is compiled to wasm.

The CLI needs nothing installed. It fetches the pinned `rustc` and `rust-std` (host), `cargo`, and `zig` as the linker
driver (`zig cc`, the cargo-zigbuild technique: no system C toolchain on Linux, macOS, or Windows) as official
tarballs into its cache directory, checksum-verified and recorded. It changes no `PATH` and installs nothing with
rustup.

On Windows, the target is `x86_64-pc-windows-gnu` with the self-contained mingw linker and C runtime of `rustc`.
Zig does not cover Windows, and MSVC would need the Visual Studio Build Tools. Python modules use PyO3
`generate-import-lib`.

## Limits
- The expected size of the toolchain cache is about 150 MB downloaded and about 600 MB unpacked; both are to be
  measured.
- A prototype in v3 has to verify two things. On Linux only cross-linking is checkable; loading needs the target OS.
  - A napi-rs Node module on windows-gnu. The fallback for Windows JS is the binary or the server route.
  - Zig-linked macOS builds without Xcode, which need only `libSystem`.
- The glibc floor of zig-linked Python and Node modules against the interpreter is open.
- JSON-RPC is v3; v2 has the typed in-process bindings only.

## Steps
1. Machine description file with board files and the component registry (v2): moves to
   [machine description](../architecture/machine-description.md).
2. Control API bindings for Python and JS (v2): move to the rustdoc of the binding crates and to `docs/`.
3. `sim build`, `sim new`, `sim vendor`, and the portable toolchain (v3): move to the `sim-cli` rustdoc and `docs/`.
4. Host bridges and the JSON-RPC server (v3): see [host bridges](host-bridges.md).

## Decisions
- The Rust API defines the control API; JSON-RPC is generated from it and comes in v3. Why: out-of-process
  JSON-RPC clients are deferred to v3; the Rust API is the definition.
- User peripherals are compiled with the simulator's crates in one cargo project. Why: no versioned ABI, no
  duplicate-crate problem, and no plugin boundary.
- Wasm components for user peripherals are rejected. Why: the sandbox boundary on each access costs as much as in
  Renode.
- Native plugins through `abi_stable`, `stabby`, or a C ABI at the `Instance` seam stay a later option. Why: they
  need a versioned ABI, and they are worth it only if compiled third-party peripherals must load without a rebuild.
- Rust dylibs built with the same compiler are rejected. Why: they are fragile.
- Run-time topology is machine state and part of the snapshot. Why: restore must reproduce the attached components.
