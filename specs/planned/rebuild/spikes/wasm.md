# Spike: wasm as the IR's target, Wasmtime as the executor (Winch, Cranelift, Pulley)

Study only; nothing merges. Worktree branch `worktree-agent-aac8eca57eac2cfb4`, based on `re-write` 8c36df883.
Wasmtime 51.0.0 (Cranelift 0.138), `wasm-encoder`/`wasmparser` 0.263, rustc 1.99.0, x86-64 Linux (Zen 4).
Ir = callgrind instructions of the benchmark window (BKPT #1 to BKPT #2, `--toggle-collect=*window*`), release
profile, one thread (no parallel compilation: Wasmtime's `parallel-compilation` feature is off). The interpreter
column is the same binary (`SIM_WASM=interp`). Result files: `spikes/wasm-results/` (TSVs, scripts, outputs).

## Short answer
- **Code speed roughly holds; compile cost does not.** Without compile, Cranelift's code runs the clean compute
  kernels at 5-6.5 Ir per guest cycle (matmult 5.1, nettle-aes 6.2, edn 6.3, sha256 6.5; 4.9-5.5 with per-site
  exits), the legacy JIT's 5.3; the other rows at 8-30 (soft float, IT blocks, short units: every chained transfer
  is about 30 host instructions, see "Where it hurts"). Winch's code is 3.5-5x slower than Cranelift's (23-103),
  Pulley's 10-16x (82-449); the interpreter runs at 144-336. Our own backend was not run on this branch (it lives on
  the study branches with another frame), so the comparison with it is through the legacy figure only.
- **Compile cost is 30-120x our own backend's.** A unit (coremark: 293 units, 9.8 guest instructions on average)
  costs 1.6 M Ir under Winch and 6.9 M under Cranelift in modules of 64 units, 2.6 M and 7.6 M at one unit per
  module (our translation to wasm: 0.1 M of it). Our backend: 57 k; the interpreter's program build: 4-6 k. Much of
  Wasmtime's cost is fixed per function: each unit sits in the funcref table, so it "escapes", and Wasmtime compiles
  an array-to-wasm trampoline for it **with Cranelift even under Winch** (850 k Ir each, 40 % of Winch's cost).
- **Break-even moves from about 70 executions to about 900 (Winch) and 3 000 (Cranelift).** On coremark's gate
  build the window is 98 % compile under Cranelift (257 Ir per cycle against the interpreter's 212); Winch first
  halves it (118). Start-up and short runs get slower than today's interpreter unless a much later tier-up keeps
  them interpreted (startup.md: 56-100 % of start-up instructions are in blocks run fewer than 70 times).
- **The model call is the strong part.** A timer's register write written in plain Rust, compiled to wasm32 and
  merged into the guest's module, is inlined by Wasmtime's Cranelift inliner (`Inlining::Yes`, intra-module): an
  acting write (it schedules the next update) costs 33 Ir over the loop, a plain write 0 (folded to the store);
  called without inlining 65 and 30. The native route's floor is 92 Ir per call and the mmio spike's acting write
  291, its storage write 254. Inlining needs guest and model in one compiled module (or one component); a model
  imported from another instance is a plain call (the same 65/30).
- **Size:** the wasm route's own code is about 1.6 k lines (translation 1.1 k, executor 0.55 k) for every host
  Wasmtime supports, against R29's 2.5 k built plus 1.0-1.6 k for x86-64, and 2-2.5 k more per host (arm64).
  Wasmtime adds 127 crates; `cargo deny` passes the licenses and rejects two duplicate crates (`object`,
  `hashbrown`).
- **For the human:** the trade is not "a few percent of code speed": the code speed is there on clean kernels, but
  start-up and every new unit cost 30-120x more, and an interpreter first tier with a far higher threshold (or
  compile-ahead on a worker) becomes mandatory, not optional. See "Decisions for the human".

## What was built
`crates/sim-engine-wasm/` (spike crate; no workspace lints), three accessors in `sim` (`CycleBudget::deadline`,
`AddressSpace::spike_regions`/`spike_writable`, `CoreState::spike_words_mut`) and `CortexM::executor`.

- **Executor** (`src/lib.rs`, behind the existing `Executor` trait: it fits). Each run copies the read-write regions
  and the state into the wasm memory and back (the product would let the address space own the memory, e.g. by
  Wasmtime's `MemoryCreator`); 3 runs per benchmark, so the copies are not in the numbers that matter. A run calls
  `enter(left, pc)`, which tail-calls into the table; a unit returns `(left, code)` to the host only on a miss, a
  sync, a fault, the budget, or a key it can't chain. Units are translated on first execution (no tiers, no worker).
- **Translation** (`src/translate.rs`): one wasm function per `sim::ir::Unit`, signature
  `(left: i64, pc: i32) -> (i64, i32)`.
  - IR temps are wasm locals; the core's slots live in wasm memory (a free 64 KiB corner of the guest map); the slots a
    unit uses are loaded into locals at entry, the written ones stored at every exit (`mem` variant: every `Get`/`Set`
    is a load/store).
  - Guest address = wasm address: the memory is one wasm32 memory up to the highest region (8 204 pages for flash
    plus SRAM; 4 GiB for the conformance suite's map). Wasmtime's own bounds checks vanish (4 GiB reservation); each
    access checks its region and alignment (2-3 host instructions per region tried, writable regions first), a
    constant address in a region needs no check, and a constant load from flash folds to its value.
  - The budget: `left = deadline - now` is a parameter passed along the chain (so it stays in a register); one check
    per straight run (entry, branch targets, after a dynamic charge) against the run's static cost; if it can't pass,
    the unit exits at that instruction and the host runs a "careful" variant (a check per instruction). Exact: same
    cycles and state as the interpreter at every slicing of the conformance suite.
  - Intra-unit branches as structured `block`/`loop` nests (a `br_table` dispatch loop when they don't nest: never
    happened on the 20 benchmarks).
  - Exits: by default all exits of a unit branch to one shared exit block (one flush); `noshare` emits the flush at
    each exit site.
  - Chaining: `return_call_indirect` through one shared funcref table indexed by `rotr(pc - flash, 1)` (1 M entries,
    each a `miss` stub until its unit is installed). Units entered under another key (ITSTATE nonzero: every
    instruction of an IT block) chain through a 4 096-entry key cache in the same table, tagged with (pc, ITSTATE) in
    wasm memory. **Winch, Cranelift and Pulley all support tail calls in Wasmtime 51**; `loop` mode (units return the
    next pc to a `call_indirect` loop in `enter`) was measured as the alternative.
- **Wasmtime configurations:** Winch (`Strategy::Winch`; needs `table_lazy_init`), Cranelift (`OptLevel::Speed`),
  Pulley (`target("pulley64")`, Cranelift into Pulley bytecode); `typed` uses a `(ref null $unit)` table (no
  signature check at `call_indirect`, needs the `gc` feature).
- **Correctness:** the executor conformance suite (`tests/conformance.rs`: every case, one run and every-cycle
  slicing) passes under Cranelift, Winch, Pulley, and Cranelift with loop chaining, slot memory, per-instruction
  budget and no folding; a mutation of the budget check fails all four. CoreMark and the 19 Embench kernels of the
  gate build pass their self-checks under interp, Winch, Cranelift, Pulley, and
  `cranelift,loop,mem,perinsn,noshare,nofold`, with the same stop, window and total cycles, r0, output, state digest
  and memory digest as the interpreter: 100 of 100 runs (`correct.txt`). Faults are covered by the suite only (no
  benchmark faults).
- **Model call** (`model/`, `examples/model_call.rs`): a timer in plain Rust (`#![no_std]`, `cdylib` for
  wasm32-unknown-unknown, 0.8 kB), `timer_write(t, offset, value, now)`: CR1, DIER, SR, CNT, PSC, ARR; enabling
  the counter with UIE set computes the next update (a u64 remainder) and calls the framework's `schedule`, either a
  Rust queue in the same module or a host import. The example appends synthetic guest loops (store to CR1, store to
  ARR, no store) to the model's module (`wasm-encoder` reencoding) or links them as a separate module.
- **Measurement drivers:** `examples/wbench.rs` (the benchmark protocol of `bench.rs` without FIFOs, the window in its
  own function), `examples/compile_cost.rs` (records every unit of a run, then compiles them by size bucket and in
  batches of 1, 8, 64), `examples/dump_unit.rs` (one unit's wasm, IR and compiled code for `objdump`).

## Numbers

### Steady state: Ir per guest cycle (window), and without install (translation + compile + instantiate)
| Benchmark | interp | Winch all | Winch -x | Cranelift all | Cranelift -x | Pulley all | Pulley -x |
|---|---:|---:|---:|---:|---:|---:|---:|
| coremark | 211.8 | 118.3 | 36.8 | 256.8 | 8.2 | 361.3 | 125.9 |
| aha-mont64 | 336.3 | 56.9 | 53.9 | 18.5 | 10.1 | 140.4 | 132.7 |
| crc32 | 167.9 | 46.1 | 44.4 | 13.0 | 10.9 | 154.7 | 152.6 |
| cubic | 280.9 | 90.6 | 88.4 | 27.8 | 24.2 | 372.0 | 368.4 |
| edn | 209.6 | 27.3 | 25.1 | 9.8 | 6.3 | 104.0 | 100.3 |
| huffbench | 222.8 | 58.7 | 56.3 | 18.8 | 14.9 | 229.7 | 225.7 |
| matmult-int | 193.6 | 25.2 | 23.4 | 8.2 | 5.1 | 85.4 | 82.3 |
| minver | 265.6 | 102.5 | 100.2 | 33.1 | 29.5 | 453.0 | 449.2 |
| nbody | 286.8 | 84.1 | 82.3 | 24.3 | 21.9 | 330.0 | 327.6 |
| nettle-aes | 212.0 | 33.5 | 30.9 | 10.7 | 6.2 | 107.4 | 102.9 |
| nettle-sha256 | 214.1 | 34.8 | 32.0 | 11.1 | 6.5 | 108.8 | 104.2 |
| nsichneu | 225.1 | 45.3 | 42.0 | 24.6 | 11.5 | 190.9 | 179.4 |
| picojpeg | 236.9 | 50.6 | 48.4 | 15.1 | 11.4 | 188.7 | 184.9 |
| qrduino | 256.1 | 53.6 | 51.0 | 16.4 | 12.0 | 186.2 | 181.7 |
| sglib-combined | 214.6 | 45.5 | 43.5 | 13.1 | 10.5 | 163.5 | 161.0 |
| slre | 237.1 | 55.4 | 53.3 | 16.0 | 13.2 | 206.1 | 203.4 |
| st | 309.7 | 106.0 | 103.4 | 33.7 | 28.8 | 448.9 | 444.0 |
| statemate | 144.0 | 41.7 | 38.4 | 16.2 | 10.7 | 177.3 | 171.7 |
| ud | 212.4 | 49.3 | 47.5 | 15.3 | 12.7 | 193.9 | 191.3 |
| wikisort | 255.8 | 79.8 | 76.7 | 27.0 | 21.6 | 346.7 | 341.2 |

(Round 2, `v2/`: key cache, shared exits, all 36 slots declared as locals. Winch with only the used slots as locals
changed it by -0 to -4 %: `v3/winch.tsv`.)

- "-x" = window Ir minus the inclusive Ir of `install`, per guest cycle: the code plus dispatch and host exits.
- The legacy Cranelift JIT measured 5.3 (callgrind); our own backend about 9 Ir per guest *instruction* with the
  frame of that time (startup.md section 2).
- Rows with IT blocks (soft float: cubic, minver, nbody, st, wikisort; huffbench, picojpeg, qrduino, ud) were 76-354
  Ir per cycle before the key cache (every IT-block instruction a host round trip, about 400 Ir); `v1/` holds that
  round (also without shared exits).
- The gate build's windows are short (2.6-5.7 M guest cycles), so compile dominates the "all" column whenever a
  benchmark has many units: coremark 293 units, 98 % of its Cranelift window.

### Variants (Cranelift unless named; Ir per guest cycle without install, five rows)
| Mode | coremark | crc32 | matmult-int | huffbench | nettle-aes | cubic |
|---|---:|---:|---:|---:|---:|---:|
| cranelift (tail chaining, slot locals, shared exits, checkpoints) | 8.2 | 10.9 | 5.1 | 14.9 | 6.2 | 24.2 |
| `noshare`: flush and exit at each exit site | 7.3 | 8.5 | 4.9 | 12.2 | 5.5 | 17.6 |
| `typed`: `(ref null $unit)` table, no signature check | 8.1 | 10.4 | 5.1 | 14.4 | 6.2 | 23.2 |
| `mem`: slots as memory loads and stores | 8.8 | 10.0 | 7.0 | 14.5 | 6.9 | 22.9 |
| `perinsn`: a budget check per instruction | 10.3 | 12.9 | 7.1 | 16.6 | 9.6 | 26.3 |
| `loop`: `call_indirect` loop in `enter`, no key cache | 20.5 | 11.4 | 5.4 | 112.0 | 6.3 | 353.6 |
| winch | 36.8 | 44.4 | 23.4 | 56.3 | 30.9 | 88.4 |
| winch, `mem` | 43.7 | 42.2 | 37.2 | 56.9 | 41.2 | 84.6 |

- Shared exits cost 4-37 % code speed (Cranelift's register allocator moves every live slot into place at the join and
  spills), per-site exits cost 24-38 % more compile (table below). Neither is right: the product would want shared
  exits for cold paths (faults, budget) and per-site chained exits.
- The loop chaining is 2-6 % slower than tail calls on rows without IT blocks; its large numbers are the missing key
  cache (each IT-block instruction a host round trip), not the loop.

### Compile cost per unit (coremark's 293 units, 2 863 guest instructions; `compile_cost`, inclusive Ir)
Shared exits (the default), Ir per unit: our translation to wasm (`xlate`) plus Wasmtime's `Module::new` plus
`Instance::new` (instantiation is about 5 k of it).

| Units, one per module | units | Winch | Cranelift | Pulley |
|---|---:|---:|---:|---:|
| 1-2 instructions | 64 | 1.97 M | 2.94 M | 2.95 M |
| 3-5 | 81 | 2.15 M | 4.28 M | 4.22 M |
| 6-10 | 64 | 2.45 M | 6.32 M | 6.22 M |
| 11-20 | 49 | 2.96 M | 10.7 M | 10.1 M |
| 21-64 (35.4 on average) | 35 | 4.21 M | 21.7 M | 19.4 M |
| **all, 1 per module** | 293 | **2.56 M** | **7.58 M** | 7.17 M |
| all, 8 per module | 293 | 1.75 M | 6.96 M | 6.53 M |
| all, 64 per module | 293 | 1.65 M | 6.87 M | 6.44 M |
| of it our translation IR -> wasm | 293 | 0.105 M | 0.105 M | 0.105 M |
| per-site exits (`noshare`), 1 / 64 per module | 293 | 3.18 M / 2.27 M | 10.1 M / 9.39 M | |

- Fixed cost per unit about 1.9 M (Winch) and 2.1 M (Cranelift); the slope about 65 k (Winch) and 550 k (Cranelift)
  per guest instruction.
- Under Winch, 40 % of the Ir is Cranelift compiling the array-to-wasm trampoline of each unit (995 M of 2.49 G in
  the Winch run, about 850 k per trampoline); 6 % compiles builtins per module; `memcpy` 15 %.
- References: our backend 57 k per block on the execution thread (s1, startup.md), the interpreter's program build
  4-6 k, Cranelift in legacy 1.07 M per block (backend.md).

### Break-even executions per unit
Executions N at which a unit's compile is paid back: N = compile / (saving per guest cycle x cycles per execution).
Priced for coremark's average unit (9.8 instructions, taken as 12 guest cycles), with its measured Ir per cycle:
interpreter 212, Winch 36.8, Cranelift 8.2 (without install), our backend about 9 per instruction (startup.md).

| From -> to | compile per unit | saving per execution | break-even executions |
|---|---:|---:|---:|
| interpreter -> our backend (startup.md, measured median) | 57 k | about 2 400 | 41-94 |
| interpreter -> Winch, 1 per module / 64 per module | 2.56 M / 1.65 M | 2 100 | 1 220 / 790 |
| interpreter -> Cranelift, 1 / 64 per module | 7.58 M / 6.87 M | 2 440 | 3 100 / 2 800 |
| Winch -> Cranelift (both 64 per module) | +5.2 M | 340 | about 15 000 |

- With startup.md's distributions (s1: 1 190 of 4 579 static instructions in blocks run 1 000 times or more; hello:
  none), a threshold of about 3 000 leaves start-up and most non-loop code interpreted, which is right for start-up
  but costs the steady state of warm code with 100-3 000 executions (each at about 25x the compiled cost).
- Winch as a middle tier pays only for units run between about 800 and 15 000 times.

### The model call (Ir per loop iteration, 100 000 iterations, `model.tsv`)
| Variant | schedule | acting write (CR1) | plain write (ARR) | loop alone |
|---|---|---:|---:|---:|
| merged, Cranelift, inlining off | Rust, same module | 73 | 38 | 8 |
| merged, Cranelift, inlining off | host import | 111 | 38 | 8 |
| **merged, Cranelift, `Inlining::Yes`** | Rust, same module | **40** | **7** | 7 |
| merged, Cranelift, `Inlining::Yes` | host import | 77 | 7 | 7 |
| merged, Winch | Rust / host | 176 / 191 | 59 | 14 |
| merged, Pulley | Rust / host | 1 063 / 1 631 | 404 | 125 |
| split (model its own instance, guest imports `timer_write` and the memory) | Rust / host | 73 / 111 | 38 | 8 |

- Inlined (disassembly in "Holes"): the guest loop calls nothing; `timer_write`'s match on the constant offset is gone,
  the queue update is inline, the u64 remainder is one `div`. An acting write is 33 Ir over the loop, a plain write
  0 (the store itself). Called: 65 and 30, including the switch. A host import adds 37-38 Ir per call (the
  wasm-to-host trampoline).
- Against the native route: the floor of a call into model code was 92 Ir (e2-slowpath.md), the mmio spike's acting
  write 291 and storage write 254 (mmio.md). This model is smaller than the mmio spike's (no watch marks, no observed
  bits), so the comparison is of the call and dispatch overhead, which wasm removes entirely when inlined.
- Where the inliner works: Wasmtime 51's `Config::compiler_inlining(Inlining::Yes)` inlines within one module
  (`InterModuleAndIntraGc`, the default when enabled, does it only for GC modules) and across the core modules of one
  component (compiled together). It can't inline across separately compiled modules: a call through an import is a
  plain indirect call (the split row). The callee limit is `wasmtime_inlining_small_callee_size` (50, settable through
  `cranelift_flag_set`); `timer_write` fit at the default. Winch and Pulley don't inline.

## Where it hurts (what wasm forces that our own backend avoided)
| Item | What wasm forces | Measured or estimated cost |
|---|---|---|
| Compile cost per unit | Wasmtime's pipeline per module (validation, environ, Cranelift or Winch per function, a Cranelift-compiled array-to-wasm trampoline per escaping function, builtins per module, linking, instantiation) | 1.6-7.6 M Ir per unit against 57 k: the dominant cost (table above) |
| Chained transfer | `return_call_indirect`: table bounds check, funcref load, signature check, then the callee's frame: stack-limit check, saving and restoring the 5 callee-saved registers Cranelift's tail convention keeps | about 30-35 host instructions per transfer (disassembly of crc32's loop unit) against 2-5 for a patched direct jump; the typed table saves the signature check (0-4 %) |
| Pinned budget register | no pinned registers in wasm; `left` as a parameter of every unit keeps it in a register through tail calls | 0: the parameter is the pin; the check per straight run is 1-2 instructions; one check per instruction instead costs +9 to +55 % (`perinsn`) |
| Guest registers across units | no pinned registers; slots are loaded at entry and stored at exit | locals against a load/store per access: -27 % matmult, -10 % aes, -7 % coremark, but +9 % crc32 and +3-6 % huffbench, cubic (spills at the shared exit); passing r0-r3 as tail-call parameters (wasm can) not tried |
| Flags | none (the IR's 0/1 flag slots are the same work as in our backend) | same as native: 9-12 % of generated code (pinned.md) |
| Memory bounds | wasm memory has no holes and no permissions: unmapped and read-only ranges need explicit checks | 3 instructions per access in the first region tried, 6 in the second (flash after SRAM); our backend's page-table test was comparable |
| Exits | one exit block per unit (shared flush) makes Cranelift's register allocator shuffle and spill at the join | shared exits cost +4 to +37 % code speed but save 20-30 % of compile and halve the wasm size |
| IT blocks | a key the table can't index | solved in wasm by the key cache (no cost to measure on clean rows); without it 76-354 Ir per cycle |
| Winch locals | Winch zero-initializes every declared local at entry and keeps locals in stack slots | round 2 declared all 36 slots as locals (about 40 zeroing stores per entry); declaring only the used ones (round 3) changed Winch by -0 to -4 % code and -0.5 % compile: the temps and the stack-slot traffic dominate |

## Lines of own code
| Part | wasm route (this spike, code lines) | R29 own backend (backend.md) |
|---|---:|---:|
| translation IR -> target | 1 092 (`translate.rs`, rustfmt) | 2 491 built (encoder, allocator, selection, glue) + 1.0-1.6 k to complete x86-64 |
| executor, chaining, install, key cache | 552 (`lib.rs`, rustfmt) | engine wiring, chain cells, executable memory (not counted there either) |
| per further host | 0 (Wasmtime: x86-64, arm64, s390x, riscv64; Pulley elsewhere) | arm64 2.0-2.5 k, Windows x64 0.2-0.4 k |
| FP | wasm f32/f64 ops plus the Arm semantics (1.5-2.5 k either way) | SSE selection 0.6-0.9 k + allocation 0.15 k + the Arm semantics |
| tests | the conformance suite and the fuzzers apply as they are | 2-3 k test lines for coverage of an own encoder and allocator |

Not counted: Wasmtime itself (127 crates in the tree), a product-quality translation (tiers, worker, faults with
MMIO, FP) and the spike's measurement examples (about 600 lines).

## Holes found
- **Compile cost is Wasmtime's fixed cost per function and module**, not our translation (0.1 M of 2.6 M per unit
  under Winch). Batching 64 units per module saves 36 % under Winch and 9 % under Cranelift; units still escape (they
  must be in the table), so each keeps its Cranelift-compiled trampoline. Fewer, larger functions (a region or a
  whole hot loop per function, or one function per module with an internal entry switch) would cut the per-function
  part; not built.
- **`cargo deny`**: licenses pass (Apache-2.0 WITH LLVM-exception, MIT, BSD, Zlib, Unicode-3.0); `bans` fails on two
  duplicates: `object` (sim pins 0.39, Wasmtime 51 needs 0.40: a version bump on our side) and `hashbrown` (0.16 via
  `gimli` and 0.17 via `cranelift-codegen`, both inside Wasmtime: a skip entry the human must approve).
- **Tier-up needs counting in wasm or by the host**: Wasmtime offers no profile; a counter per unit entry in wasm
  memory (2-3 instructions, startup.md priced +4-7 %) or Winch-to-Cranelift on a host-side miss count (host sees
  only misses, not chained entries). Not built.
- **Compile on a worker:** Wasmtime's `Engine` and `Module` are `Send + Sync`; a worker can compile and the main
  thread instantiate and set the table entry (5-10 k Ir). Not built; startup.md's finding that waiting at a fixed
  point is needed for determinism still holds.
- **Interpreter roles** (startup.md: region former, shortened variants, `Resume`, single step) are unchanged by this
  route: the interpreter stays as the first tier and the reference.
- **Callgrind on Wasmtime** works without `--smc-check` (modules are never freed in the spike); the measured digests
  under valgrind equal the native runs.
- Wasmtime's trampolines and `Module::new` allocate and copy a lot (`memcpy` 15 % of compile Ir); the fault path
  clones the address space to classify a write fault (spike shortcut).

## Not tried, and why
- Tiers wired together (interpreter -> Winch -> Cranelift with counters), compile on a worker, compile-ahead: time
  box; priced from the per-unit numbers instead.
- Guest registers as tail-call parameters, regions (loops across units in one function), per-site exits with fewer
  flushes: each a translation change; the variants show the size of the effects.
- Components (the other place the inliner works): building a component binary by hand was out of the time box; the
  intra-module merge shows the same inlining.
- MMIO through the model from translated units (a store to a peripheral region calling the merged model): the
  synthetic loop answers the inlining question; wiring it into the executor needs the model in every unit's module
  (or batched modules), which multiplies the compile cost above.
- FP (the IR has none yet), arm64, wall clock (Ir only; the host was shared).
- Declaring only used slot locals (Winch zeroing), the `wasmtime_inlining_*` limits.

## Decisions for the human
1. Is a 30-120x compile cost per unit acceptable, given that it forces a much later tier-up (hundreds to thousands
   of executions) and keeps start-up interpreted? If not, the wasm route needs larger compilation units (regions or
   whole hot loops per function) before it can compete, and that is translation work we would own either way.
2. If yes: Winch is not a cheap baseline here (1.6-2.6 M per unit, 4-5x slower code than Cranelift), so the tier
   list would be interpreter -> Cranelift, with Winch only where its compile-to-code-speed fits (not measured to pay
   anywhere in this spike).
3. Model code in Rust inlined into guest code works and is much cheaper per acting write than any native call (33
   against 291 Ir); it requires the model in the guest's module. Worth keeping as a goal independent of the backend
   choice? (Our own backend could call wasm-compiled model code only through Wasmtime, without inlining.)
4. `cargo deny`: a `hashbrown` skip for Wasmtime's internal duplicate, and `object` 0.40 in `sim`.
