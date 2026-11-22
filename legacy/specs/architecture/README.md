# Architecture

The design of the simulator as built on main, where it spans crates: one file per theme, each with its decisions
and the reasons for them. Design that concerns one crate is in that crate's rustdoc; designs not built yet are in
[../planned/](../planned/README.md).

## Reading order
Start with the rules every part follows, then the machine, the peripherals, memory access, and the JIT. The goals
of v1 and v1.1 are in [the planned scope](../planned/scope.md).

## Files
Rules:
- [laziness.md](laziness.md): nothing gets computed or scheduled unless something can observe it at that time;
  lazy reconciliation: touched slots, skipped instants, consumed outputs, and inputs exact by type
- [determinism.md](determinism.md): the same firmware and inputs give an identical run
- [threading.md](threading.md): one thread per machine, compile workers that never access machine state
- [crates.md](crates.md): the layer rule, the gate's layer check, and the one module with `unsafe` code
- [coding-guidelines.md](coding-guidelines.md): coverage and tests, the ports-and-adapters pattern, type-driven design,
  errors, `unsafe`, and determinism hygiene
- [dependencies.md](dependencies.md): the reuse policy, harness-only crates, and the decisions per crate

Machine and time:
- [core-machine.md](core-machine.md): the CPU core, its processor-internal blocks, the JIT, and the run loop as
  one picture
- [snapshots.md](snapshots.md): snapshots at quiet points, restore, derived state, and replay from the host-input
  log
- [debug.md](debug.md): debug probes, debug events and their routing, run control, and breakpoints
- [machine-description.md](machine-description.md): descriptions and instances, composites, interconnects, master
  ports, executors, and the typed builder
- [ports.md](ports.md): the ports of a `#[model]`, wiring, delivery, joining, the start, cycles, and clock ports
- [instants.md](instants.md): instants in one pass, the commit, self-wires, pin nets, and the start
- [power-and-reset.md](power-and-reset.md): power and reset as inputs, reset kinds, and a model's generated
  reset
- [time-model.md](time-model.md): the root clock, exact edge grids, global time, the event queue, IRQ delivery,
  WFI, and instruction costs
- [timelines.md](timelines.md): timelines, anchored clocks and counters, triggers on timelines, stamps, latches,
  and the one source of each clock

Cores and peripherals:
- [core-model.md](core-model.md): `CortexMSpec` and the Cortex-M core as one `#[model(core)]`
- [fp-and-stack-limit.md](fp-and-stack-limit.md): the FPv5-SP execution, NOCP, lazy FP, and stack-limit checks
- [peripheral-model.md](peripheral-model.md): the `#[model]` module, slots, cells, memos, reset, and the Default Stubs
- [register-dsl.md](register-dsl.md): the register DSL for peripheral models
- [dma-batch.md](dma-batch.md): the GPDMA beat batching as closed-form state and one bulk copy

Memory access:
- [memory-access.md](memory-access.md): interconnects, the chains, their places, and the learned engine cache
- [mmio.md](mmio.md): the MMIO path: place index, generic and routed paths, register-policy layer,
  the register table, and `Instance<H>`

JIT:
- [engine.md](engine.md): decoders, IR, Cranelift JIT, code cache, code-write detection, and hooks
- [execution.md](execution.md): the interpreter and background compilation, the engine configuration and
  lockstep, loop regions, and the perf gate
- [jit-memory.md](jit-memory.md): how a block reaches guest memory: the page table and its flags, constant
  addresses, code-write detection, the machine's page bits, and the register image's kind bytes

Interfaces, tools, and validation:
- [external-interfaces.md](external-interfaces.md): the shared types `BitTime` and `BusDrive`, the v1 interface
  types, and DMA acknowledge
- [profiling.md](profiling.md): profiling for model authors and the framework
- [testing.md](testing.md): the test concept: layers L0 to L5, oracles, exception-model risks, and golden captures
- [comparison.md](comparison.md): compared with Renode, QEMU, and others

Crate design in rustdoc:
- [sim-ir](../../crates/sim-ir/README.md): the intermediate representation, its rules, and its passes
- [sim-isa-thumb](../../crates/sim-isa-thumb/README.md): the Thumb front end, FP decode, and stack-limit emission
- [sim-engine](../../crates/sim-engine/README.md): the runtime, exits, the translation cache, chaining, tail-less
  stop, loop regions, and executable memory
- [sim-cortex-m](../../crates/sim-cortex-m/README.md): the core state, stacking and vector-fetch rules, and the
  sealed FP and stack-limit state
- [sim-periph](../../crates/sim-periph/README.md): the peripheral API and the framework side of a model
- [sim-machine](../../crates/sim-machine/README.md): building and running a machine, the control API, stopping a
  run, and the warning log
- [sim-time](../../crates/sim-time/README.md): clock domains with epochs, the run clock, and the event queue
