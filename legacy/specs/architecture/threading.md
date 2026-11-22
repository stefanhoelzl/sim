# Threading

Crates: `sim-machine`, `sim-engine`
Read first: [determinism](determinism.md)

A machine runs on one thread. That thread runs the cores, the models, the event queue, and the generated code;
the engine's compile workers only turn planned blocks into code. Because no other thread touches machine state,
a run is deterministic by construction.

```text
 ┌─ machine thread ──────────────────────────────┐
 │ cores, models in slots, event queue, run loop │
 │ interpreter and generated code                │
 │                                               │
 │ plan a block ──────┐     install at dispatch ◄┼──┐
 └────────────────────┼──────────────────────────┘  │
                      ▼                             │
              ┌─ compile workers (0 to n) ─┐        │
              │ IR and plan ► code bytes   ├────────┘
              └────────────────────────────┘
```

## Concepts
- **Machine thread**: the thread that runs the machine. It alone owns guest memory, the models, the environment,
  the entry cells, and the page table.
- **Compile worker**: a background thread of the engine. The `count` of `Compiler::Workers` sets how many;
  `EngineConfig::production()` has one.

## How it works
1. The machine thread queues a block for compilation and builds its plan: the path of every memory access and
   the constants the code needs.
2. A worker takes the IR and the plan and returns position-independent code bytes.
3. The machine thread installs the code when the dispatcher reaches the block again, before it runs; until then the block
   runs interpreted. See [Hybrid](execution.md#background-compilation).

## Details and edge cases
- No worker thread exists in the `Interpret` mode, with `Compile { warmup: None }`, or with the `MainThread`
  compiler. With the `MainThread` compiler, the machine thread compiles a block that reached its threshold at the
  block's next dispatch.
- Guest atomics need no host atomics: the exclusive monitor is a field of the core state, and only the machine
  thread runs guest code.

## Guarantees
- The guest behaves the same with any number of workers.
- The engine reports a worker panic; the engine never falls back to interpreting without saying so.

## Limits
- No thread per core and no thread per peripheral.
- One simulation isn't distributed across threads, processes, or hosts. Several boards in one machine share one
  scheduler and one thread.

## Decisions
- One thread per machine. Why: determinism by construction.
- Workers never access machine state, and the machine thread installs their results. Why: the guest behaves the
  same in every configuration.
