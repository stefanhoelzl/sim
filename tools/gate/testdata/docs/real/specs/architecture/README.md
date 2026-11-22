# Architecture

The design of the simulator as built on main, where it spans crates: one file per theme, each with its decisions
and the reasons for them. Design that concerns one crate is in that crate's rustdoc; designs not built yet are in
[../planned/](../planned/README.md).

## Reading order
Start with the rules every part follows, then the machine, the peripherals, memory access, and the JIT. The goals
of v1 and v1.1 are in [the planned scope](../planned/scope.md).

## Files
Rules:
- [laziness.md](laziness.md): nothing is computed or scheduled unless something can observe it at that time;
  lazy reconciliation: touched slots, skipped instants, consumed outputs, and inputs exact by type
- [determinism.md](determinism.md): the same firmware and inputs give an identical run
- [threading.md](threading.md): one thread per machine, compile workers that never touch machine state
- [crates.md](crates.md): the layer rule, the gate's layer check, and the one module with `unsafe` code
- [coding-guidelines.md](coding-guidelines.md): tests and coverage, ports and adapters, type-driven design,
  errors, `unsafe`, and determinism hygiene
- [dependencies.md](dependencies.md): the reuse policy, harness-only crates, and the decisions per crate

Machine and time:
- [core-machine.md](core-machine.md): the CPU core, its processor-internal blocks, the JIT, and the run loop as
  one picture
- [machine-description.md](machine-description.md): descriptions and instances, composites, address spaces, path
  elements, executors, and the typed builder
- [builder-and-ports.md](builder-and-ports.md): the machine builder, port kinds, wiring, and nets
- [time-model.md](time-model.md): clock-domain ticks, global time, the event queue, IRQ delivery, WFI, and
  instruction costs
- [clock-one-source.md](clock-one-source.md): one owner per clock line
- [time-functions.md](time-functions.md): time functions and output descriptions instead of timers

Cores and peripherals:
- [core-model.md](core-model.md): `CortexMSpec` and the Cortex-M core as one memory-mapped peripheral
- [fp-and-stack-limit.md](fp-and-stack-limit.md): FPv5-SP execution, NOCP, lazy FP, and stack-limit checks
- [peripheral-model.md](peripheral-model.md): slots, models as plain structs, signals, and the default `Stub`
- [register-dsl.md](register-dsl.md): the register DSL for peripheral models
- [dma-batch.md](dma-batch.md): GPDMA beat batching as closed-form state and one bulk copy

Memory access:
- [memory-access.md](memory-access.md): element stacks per placement and the learned engine cache
- [mmio.md](mmio.md): the MMIO path: route cache, generic and routed paths, register-policy layer,
  `MappedMemory`, and `Instance<H>`

JIT:
- [engine.md](engine.md): decoders, IR, Cranelift JIT, code cache, code-write detection, and hooks
- [execution.md](execution.md): the interpreter and background compilation, the engine configuration and
  lockstep, the perf gate, and JIT memory access
- [jit-joint-design.md](jit-joint-design.md): suffix interpretation, tail-less stop, loop regions, and
  region-local lazy flags

Interfaces, tools, and validation:
- [external-interfaces.md](external-interfaces.md): the shared types `BitTime` and `BusDrive`, the v1 interface
  types, and DMA acknowledge
- [profiling.md](profiling.md): profiling for model authors and the framework
- [testing.md](testing.md): the test concept: layers L0 to L5, oracles, exception-model risks, and golden captures
- [comparison.md](comparison.md): compared with Renode, QEMU, and others

Crate design in rustdoc:
- [sim-ir](../../crates/sim-ir/README.md): the intermediate representation, its rules, and its passes
- [sim-isa-thumb](../../crates/sim-isa-thumb/README.md): the Thumb front end, FP decode, and stack-limit emission
- [sim-engine](../../crates/sim-engine/README.md): the runtime, exits, the translation cache, chaining, and
  executable memory
- [sim-cortex-m](../../crates/sim-cortex-m/README.md): the core state, stacking and vector-fetch rules, and the
  sealed FP and stack-limit state
