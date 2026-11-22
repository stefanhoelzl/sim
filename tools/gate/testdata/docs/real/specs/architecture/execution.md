# Execution

Crates: `sim-engine`, `sim-ir`, `sim-machine`
Read first: [Engine](engine.md), [Threading](threading.md), [memory access](memory-access.md)

How the engine runs a block and how the block reaches guest memory. A block runs interpreted from its IR, or
as code that Cranelift generates from the same IR. Compiling a block costs far more host work than
interpreting it a few times, and most blocks of a boot run only a few times, so a block can run interpreted
first while a compile worker turns it into code in the background. Four engine options decide this: the
interpreter on or off, the compile threshold, the number of compile workers, and lockstep. Plain RAM and flash
are host memory that a block reads and writes directly after one page-table test; everything else goes to the
machine through a slow path. Every combination of options gives the same guest behavior.

```text
                    ┌─────────────────────── machine thread ───────────────────────┐
 Env::translate ───►│ IR (optimized) + plan ──► interpreter program ──► interpret   │
                    │        │                                             │       │
                    │        │ K-th execution: queue the job               │       │
                    │        ▼                                             ▼       │
                    │   Job (IR, plan, chain cells)          next dispatch: install │
                    └────────┼─────────────────────────────────────────────▲───────┘
                             ▼                                             │
                   ┌─ compile workers ──────────────────┐                  │
                   │ lower + compile ► code bytes       ├──────────────────┘
                   └────────────────────────────────────┘

 load or store at addr
   │
   ├─ constant address, Memory, page fast at translation ──► baked host address (no test)
   │
   └─ e = table[addr >> 12]   (load table or store table)
        │
        ├─ low byte == MAPPED ──────────────────► host access at addr + e - MAPPED
        ├─ MAPPED | NEXT_* only ── stays in page ► host access
        │                         └ crosses ─────► slow path
        └─ otherwise ───────────────────────────► slow path: Env::read / Env::write ──► machine
```

## Concepts
Execution and options:
- **Interpreter program**: a flat array of precompiled operations per block (`interp::Program`), with value
  slots, register offsets, masks, slow-path information, and branch targets resolved when the block's IR is
  built.
- **Plan**: what the main thread decides for a block before it runs (`plan::Plan`): validation,
  instruction costs, and the path of every memory access at a constant address. The interpreter and the
  lowering use the same plan.
- **Job**: a block queued for compilation, with its IR, its plan, its identity, and its chain cells.
- **Shortened variant**: a prefix of a block that ends a run exactly at its budget (see
  [Engine](engine.md#exact-budget)).
- **Interpreter option**: on, blocks run interpreted until they get code; off, every whole block and every
  step is compiled before its first run.
- **Compile threshold** (`Threshold`): `After(K)`, the execution count at which an interpreted block is queued
  for compilation, or `Never`.
- **Compile workers**: the number of background compile threads; with 0 the main thread compiles.
- **Lockstep** (`Lockstep`): background compilation as one virtual serial worker would do it, `latency`
  dispatches per job.
- `EngineConfig`: all engine options: `tiering`, the struct `Tiering` that groups the four options above (its
  fields are private; `with_threshold`, `with_workers`, and `with_lockstep` change a named default),
  `specialize` (constant-address specialization), `max_block_instrs` (the block cap), `garbage_limit`, `chain`
  (block chaining; off only as a test and diagnosis switch), `block_stats`, and `regions` (loop regions).
- `BlockStats`: `Dispatched` counts only the blocks the dispatcher entered; `Exact` also counts chained ones.

Memory:
- **Page table**: two flat tables of one entry per 4 KiB guest page, one for loads and one for stores, owned by
  `GuestMemory`. An entry is the host address of the page minus its guest address, OR-ed with flag bits of its
  access kind.
- **Fast path**: the entry's low byte is exactly `MAPPED`; the host address is `addr + entry - MAPPED`, with
  the `- MAPPED` folded into the access offset.
- **JIT flags**: `READONLY` (flash: stores slow) and `CODE` (translated code on the page: stores slow), in the
  store table only.
- **Machine bits**: `SLOW_ACCESS` (every access slow, instruction fetches included) and `SLOW_STORE` (stores
  slow), set by the machine as `PageBits` through `Engine::set_page_bits` or `BusCx::set_page_bits`.
- **`NEXT_*` flags**: `NEXT_SLOW_LOAD` and `NEXT_SLOW_STORE` mark a page whose next page an access of that
  kind must not reach directly.
- `ConstTarget`: how an access at an address known at translation time is compiled: `Memory`, `Bus`, `Mmio`, or
  `Unmapped`.
- **Baked load**: a load at a constant address whose host address is part of the code, with no run-time test.
- **Sticky set**: pages whose machine bits turned slow under a baked load; the lowering never bakes a load on
  them again.

## How it works
### Interpreted and compiled blocks
1. The dispatcher misses a block and translates it: the front-end builds the IR, the engine runs
   `sim_ir::optimize` on it and builds its plan.
2. With the interpreter on, the block gets an interpreter program and runs interpreted. With the interpreter
   off, the block is compiled before its first run.
3. The interpreter charges the block's cost at entry, runs the program, and returns the same exit word as
   generated code would.

The interpreter shares with generated code, as code: the plan, the page test of the fast path, the slow paths
with their access times, and the exit decoding. A stop request ends the block after the current instruction,
and the rest of that instruction does its accesses through the slow path, as in generated code.

### Background compilation
With the interpreter on and a threshold K, the engine compiles executed blocks in the background:
1. At the K-th execution of a whole block, the main thread queues its job. The queue is a
   `Mutex<BinaryHeap>` ordered by execution count; a block is pushed again whenever its count reaches a power
   of two above K.
2. A compile worker takes the job, lowers and compiles it, and leaves position-independent code bytes in the
   job. `Job::take` lets exactly one worker compile a job.
3. When the dispatcher reaches the block again and its job is done, the main thread installs the code before
   the block runs, links the block into the entry table if it is linkable, and drops the block's IR. Until
   then the block keeps running interpreted.

With no workers, nothing is queued: the K-th execution marks the job due, and the main thread compiles it at
the block's next dispatch and installs it before the block runs. A worker never touches guest memory, the
environment, entry cells, or the page table: everything that depends on machine state is in the job when the
main thread builds it.

### Combinations of the options
`Engine::new` calls `Tiering::check()`. Only contradictions are rejected; an option the others make irrelevant
is ignored, so a default such as one worker never forces other settings.

| Options | What the engine does |
|---|---|
| interpreter off | Every whole block and every step is compiled before its first run; threshold, workers, and lockstep are ignored, and no thread exists. Shortened variants stay interpreted. |
| interpreter off, threshold `Never` | rejected with `ConfigError::NothingRuns`: nothing could run whole blocks |
| interpreter on, threshold `Never` | Every block stays interpreted; workers are ignored, and no thread exists. |
| interpreter on, `After(K)`, 0 workers | Main-thread compile at the block's next dispatch after K executions (see [background compilation](#background-compilation)). |
| interpreter on, `After(K)`, n ≥ 1 workers | Queued at count K and at every power of two above K; a pool of n threads compiles. |
| lockstep | Applies with the interpreter on, `After(K)`, and at least one worker; otherwise ignored. |

Named defaults of `Tiering`:

| Name | Interpreter | Threshold | Workers | Lockstep |
|---|---|---|---|---|
| `production()` | on | `After(1)` | 1 | none |
| `compile_first()` | off | (ignored) | (ignored) | none |
| `interpret_only()` | on | `Never` | (ignored) | none |

`EngineConfig::default()` uses `compile_first()`, the deterministic default for tests and embedders.

### Lockstep
- The clock is the dispatch counter, `Stats::blocks` with `BlockStats::Dispatched`: main-thread dispatcher
  entries.
- At the K-th execution of a block, the main thread schedules its job on the virtual worker:
  `ready_at = max(clock, worker_free) + latency`, and `worker_free = ready_at`. A backlog delays later jobs as
  one production worker would. Nothing is queued then.
- At the first dispatch of the block with the clock at or after `ready_at`, the main thread queues the job,
  waits until the pool has compiled it, canceled it, or failed (`JitError::CompileWorker`), and installs the
  result before the block runs.
- Which dispatch installs a block then depends only on the guest program and the latency, and the worker
  compiles exactly the jobs that get installed.
- Lockstep needs no cargo feature: its test sits in the cold interpreted dispatch, so the gate measures the
  production binary.

### Constant addresses
The front-end tracks constants within a block, such as literal-pool loads and MOVW and MOVT. At translation,
`Env::resolve` classifies each access at a constant address:
- `Memory` (RAM or flash): the code bakes the host address of the guest page. The block is indexed under the
  page of the load and, for a load crossing into the next page, under that page too.
- `Bus`: no specialization; the access takes the page-table path. The machine answers `Bus` for everything but
  guest memory, so every peripheral register access takes the slow path and the
  [engine cache](memory-access.md).
- `Mmio` (a direct slow-path call) and `Unmapped(fault)` (a fault without a bus call) exist in the interface;
  the machine does not answer them.

The engine also folds literal-pool loads from flash into constants (`sim_ir::optimize_reading`); the block
registers the folded bytes like code, so a write to them invalidates it. Stores at constant addresses test the
entry at run time and need no index. Nothing element-specific is baked: not a register address, a handler, or
a gate; only the host offset of guest memory, and only while the page stays fast.

### Dynamic addresses
Generated code and the interpreter load the entry of the access's page from the table of its kind and test its
low byte. All flags fit in the low byte, so one compare decides. A store test covers every store flag; a load
test ignores `READONLY` and `CODE`, which are absent from the load table.

### Code-write detection
- Translating a block from a page sets `CODE` on it. A store to such a page takes the slow path, performs the
  write, and invalidates every block overlapping the written range. Loads stay on the fast path.
- The same check covers DMA, core stacking, flash programming, and debugger writes. The machine's direct
  memory path for bus masters stores with `Engine::fast_store` or `BusCx::fast_store`, the same page test,
  which fails on `CODE` pages and sends the write to the generic path.
- Invalidated blocks are marked dead and unlinked; lookups check liveness.

### Machine bits
- The machine recomputes the bits of every page its taps and layers reach, aliases included, and hands them to
  `Engine::set_page_bits` between runs, or to `BusCx::set_page_bits` from a slow path. A change from a slow
  path also requests an exit, so no later access of the running block uses the old bits.
- A page that gets `SLOW_ACCESS` invalidates exactly the blocks with a baked or folded load on it and joins the
  sticky set. The sticky set survives code resets.
- A slow path accesses host memory itself only if no page it touches has a machine bit of its kind
  (`GuestMemory::machine_sees`); otherwise the access goes to `Env::read` or `Env::write`.
- Translation fetches instructions from `SLOW_ACCESS` pages through the machine's bus.

### Lent memory
Every slow-path call and every translation gets guest memory through its `BusCx`: `memory()` to read, and
`write_memory` to write RAM or flash, which invalidates overlapping blocks like `Engine::write_memory`. If the
running block is hit, the exit is requested and the block ends after the current instruction.

### Freeing code memory
Cranelift cannot free single functions, so invalidated blocks become garbage. When the invalidated code
exceeds `EngineConfig::garbage_limit` bytes, the whole code cache is flushed, a new code generation starts, and
blocks still needed are translated again on demand. `Stats::flushes` counts the flushes.

## Details and edge cases
- Only whole blocks are queued. Shortened variants are interpreted with every combination of options.
  `Engine::step`'s single instructions are compiled only with the interpreter off.
- A run that starts in the middle of a block (after a budget end, an interrupt return, an exit request, or a
  step) gets a whole block from that PC, which is handled like every other block.
- Stale queue entries (invalidated or already taken) are skipped. An invalidation cancels the block's job,
  including a page under one of the plan's baked loads that turns slow. A code reset drops every block with its
  job, so stale code never runs.
- A result whose block is never dispatched again is never installed; it is dropped with the job.
- Dropping the engine cancels the queue without draining it; each worker finishes at most the block it is
  compiling.
- A compiled block with a `Resume` exit keeps its interpreter program and its table of `Resume` exits (see the
  [`sim-engine` rustdoc](../../crates/sim-engine/README.md)); other programs are dropped at install.
- A panic of a worker, or of the main thread's compile without workers, is caught and reported by every later
  interpreted dispatch as `JitError::CompileWorker`.
- Loop regions (`EngineConfig::regions`, off by default) build on the same background compilation: a region is
  compiled as one function and installed at its entry; see [joint JIT design](jit-joint-design.md).
- The lockstep clock stands still while blocks chain, so the latency is in interpreted dispatches, where
  lockstep matters.
- Lockstep figures are repeatable, not identical: under valgrind the worker may finish before the main thread
  waits, and the cache's key map uses a randomly seeded hasher. The gate requires a small spread, not equality.
- **Page crossing**: no access tests for crossing. Regions are host-contiguous, so an access running into the
  next page of the same region is a correct host access. A page whose next page needs the slow path for an
  access kind (no host memory, `SLOW_ACCESS`, flash or `CODE` or `SLOW_STORE` for stores, another base, or the
  end of the address space) carries that kind's `NEXT_*` flag.
- A page with a `NEXT_*` flag sends halfword and word accesses to a cold edge check: with only `MAPPED` and the
  flag set and the access inside its page, the access stays on the fast path; otherwise it takes the slow path.
  Byte loads ignore `NEXT_SLOW_LOAD`. Every change of a page's flags or base recomputes the `NEXT_*` flags of
  the page before it.
- A page without host memory has a zero entry. The tables come from fresh anonymous memory and need no fill.
- Changes of the memory map or of path elements at run time (a tap, a clock gate, a deferred writer's grant)
  change the machine bits of the pages they reach and invalidate through the same mechanism.

## Guarantees
- Every engine configuration gives the same guest behavior as the reference configuration,
  `compile_first()`, on every test firmware: the same exits, time, cycles, machine counters, registers, memory,
  blocks entered, and helper calls. Equivalence tests cover the named defaults, 0 and 2 workers, thresholds
  above 1, and lockstep latencies 0, 1, and 1024.
- The counters that depend on the configuration (translations, interpreted blocks, chained transitions,
  slow-path loads and stores, flushes) are not compared; `Stats::blocks` with `BlockStats::Exact` does not
  depend on it. In lockstep they are repeatable: the same run twice gives the same translations, interpreted
  executions, and flushes.
- A worker failure in lockstep wakes the waiting main thread and is reported.
- `sim_ir::eval` stays an independent oracle: the interpreter is tested against it, like the lowering.
- Constant-address specialization behaves exactly like the generic path, in time and faults. Disabling it
  (`EngineConfig::specialize`) must not change behavior; `sim-engine`'s differential tests and
  `sim-machine`'s core tests run both ways.
- A fast-path access never reaches a byte of another page that its kind must not touch directly.
- Stale code never runs after a code write: the write invalidates the blocks before any of them is entered
  again.
- A `GuestMemory` property test compares every page's host address with the one derived from its region; the
  JIT fuzz test verifies every lowered block (`Engine::inspect`).

## Performance
- The S4 workload (about 2,600 functions, each run once) made 2,793 translations at about 2.1 M host
  instructions each for about 118 k guest cycles; Cranelift itself dominates a translation. The break-even of
  compiling against interpreting is about 5,000 to 10,000 executions per block
  ([measurements](../archive/reviews/2026-10-21-tiering-measurements.md)).
- Cranelift compiles at `opt_level` `none` with every combination of options. `speed` cost 0.44 M more host instructions per
  translation for 1.8 % smaller code, and gave no measurable gain on the S1 steady state
  ([code expansion](../archive/reviews/2026-10-25-code-expansion.md)).
- Compiling a shortened variant costs about 960 k host instructions; building and interpreting its program
  about 40 k plus 1 k. Compiling pays off only after about 1,200 reuses of one key.
- `BlockStats::Dispatched` saves one memory read-modify-write per chained block.
- The page test is one load and one compare per access; a baked load has no test.
- Without the `NEXT_*` edge check, every access to the last page of a region would be slow: on S1, the stack
  top of the firmware made 23 M slow loads and 20 M slow stores, 27.9 G instead of 10.4 G host instructions.
- The two page tables take about 8 MiB each per machine; with separate load and store tables, both access
  kinds use `addr + entry` without masking the entry.

### Perf gate
- Machine workloads run with `production()` in lockstep at latency 1024 and report a main-thread figure and a
  worker figure (the sum of every other thread). With release on demand the worker never compiles a block that
  runs once, so the worker figure covers re-executed blocks only; one startup workload also runs with
  `compile_first()` as the translation-cost guard.
- The `sim-engine` microbenchmarks (`perf_runner`: `dispatch/*`, `fast_path_load/*`) run with
  `compile_first()`, and `interpreted/*` with `interpret_only()`, each on one thread.
- The workloads, the ratchet, and the worker floor are in [gates](../process/gates.md).

## Limits
- `production()` has one worker; more workers are accepted and tested, but not measured as a default.
- Lockstep is slower than free-running background compilation: the main thread waits for the worker.
- Code-write detection works per 4 KiB page. A page with both code and hot data sends every store to it to the
  slow path.
- Peripheral registers are never accessed inline: every register access takes the slow path.
- Freeing is whole-cache only; there is no per-block code allocator.

## Decisions
- Interpret first, compile in the background. Why: most blocks run too few times to pay back a compile.
- Install at the block's own next dispatch, on the main thread. Why: no generated code is replaced while it
  runs, so no reclamation scheme is needed, and stale code never runs.
- Workers get IR and plan and return code bytes. Why: machine state stays on the machine thread, which keeps
  every configuration deterministic.
- One `opt_level`, `none`. Why: `speed` costs translation time without a measured gain.
- Shortened variants are always interpreted. Why: compiling one pays off only after far more reuses than a key
  gets.
- Resume points are ordinary blocks. Why: one mechanism for everything the engine runs; a resume PC rarely
  reaches the threshold.
- The interpreter lives in `sim-engine`, and `sim_ir::eval` stays test-only. Why: the evaluator stays an
  independent oracle.
- Four independent options with named defaults, not execution modes. Why: the modes were points in one space
  of settings.
- Reject only contradictions. Why: a default such as one worker never forces other settings.
- `EngineConfig::default()` is `compile_first()`. Why: tests and embedders get a deterministic default; a
  caller that wants background compilation selects `production()` explicitly.
- The perf gate measures `production()` in lockstep with latency 1024. Why: about one compile on the worker,
  with main-thread and worker figures that repeat from run to run.
- Release on demand in lockstep. Why: install timing depends only on the guest program and the latency.
- The microbenchmarks keep `compile_first()`. Why: they isolate generated code.
- The compile-first startup figure is required. Why: compiling on the worker hides translation cost from the
  main figure.
- A software page table, not host page faults. Why: portable to every host, little `unsafe`, deterministic,
  and no microsecond fault cost for accesses that go to MMIO.
- Separate load and store tables. Why: each entry is clean for its access kind, so neither path masks the entry;
  8 MiB more per machine is accepted.
- No per-access crossing test; `NEXT_*` flags on the page before. Why: the test cost every access, and a plain
  region-end flag put every stack top on the slow path.
- Only the host offset of guest memory is baked. Why: which element answers a register can change at run time.
- Pages under baked loads that turn slow become sticky. Why: a page whose bits change repeatedly costs one
  invalidation.
- Flush the whole code cache above a garbage limit. Why: Cranelift cannot free single functions, and
  retranslation on demand is deterministic.
