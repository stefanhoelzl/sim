# Execution

Crates: `sim-engine`, `sim-ir`, `sim-machine`
Read first: [engine](engine.md), [Threading](threading.md)

How the engine runs a block. A block runs interpreted from its IR, or as code that Cranelift generates from the
same IR. Compiling a block costs far more host work than interpreting it a few times, and most blocks of a boot run
only a few times, so a block can run interpreted first while a compile worker turns it into code in the background.
The execution mode decides this: interpret only, or compile, either with or without a warm-up in the interpreter
first and, with a warm-up, a compiler (the main thread or workers, possibly in lockstep). Every mode gives the same
guest behavior. How a block reaches guest memory, through the page table and the register image, is in
[JIT memory](jit-memory.md).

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
```

## Concepts
- **Interpreter program**: a flat array of precompiled operations per block (`interp::Program`), with value
  slots, register offsets, masks, slow-path information, and branch targets resolved when the
  front end builds the block's IR.
- **Plan**: what the main thread decides for a block before it runs (`plan::Plan`): validation,
  instruction costs, and the path of every memory access at a constant address. The interpreter and the
  lowering use the same plan.
- **Job**: a block queued for compilation, with its IR, its plan, its identity, and its chain cells.
- **Shortened variant**: a prefix of a block that ends a run exactly at its budget (see
  [Engine](engine.md#exact-budget)).
- **Execution mode** (`Execution`): how blocks get code. `Interpret`: every block stays interpreted.
  `Compile { warmup }`: generated code runs the blocks. With `warmup: None`, every whole block and every step
  compiles before its first run (no interpreter, no thread). With `warmup: Some(..)`, blocks run interpreted
  first and compile later.
- **Warm-up** (`Warmup`): `threshold`, the execution count K at which an interpreted block enters the queue for
  compilation (at least 1), and `compiler`, who compiles it.
- **Compiler** (`Compiler`): `MainThread` compiles at the block's next dispatch after the threshold;
  `Workers { count, lockstep }` has `count` (at least 1) background compile threads.
- **Lockstep** (`Lockstep`): background compilation as one virtual serial worker would do it, `latency`
  guest cycles per job. Only `Workers` has it.
- **Loop region**: a loop of whole blocks compiled as one function and entered at its entry block. Its internal
  edges are jumps inside the function instead of chained calls. `EngineConfig::regions` switches regions on and
  off.
- `EngineConfig`: all engine options: the execution mode and the switches `specialize` (constant-address
  specialization), `max_block_instrs` (the block cap), `garbage_limit`, `chain` (block chaining; off only as a
  test and diagnosis switch), and `regions` (loop regions). The fields are private. A named
  default ([Execution modes](#execution-modes)) is the start, `with_execution` and one `with_*` method per switch
  change it, and getters of the option names read it.
- **Code hooks**: what the engine asks while it compiles, given at construction (`Arc<dyn CodeHooks>`); they add
  code at the sites of generated code, such as the counting of chained blocks ([Profiling](profiling.md#code-hooks)).

## How it works
### Interpreted and compiled blocks
1. The dispatcher misses a block and translates it: the front-end builds the IR, the engine runs
   `sim_ir::optimize` on it and builds its plan.
2. In the modes with an interpreter (`Interpret`, a warm-up), the block gets an interpreter program and runs
   interpreted. With `Compile { warmup: None }`, the block compiles before its first run.
3. The interpreter charges the block's cost at entry, runs the program, and returns the same exit word as
   generated code would.

The interpreter shares with generated code, as code: the plan, the page test of the fast path, the slow paths
with their access times, and the exit decoding. A stop request ends the block after the current instruction,
and the rest of that instruction does its accesses through the slow path, as in generated code.

### Background compilation
With a warm-up with threshold K, the engine compiles executed blocks in the background:
1. At the K-th execution of a whole block, the main thread queues its job. The queue is a
   `Mutex<BinaryHeap>` ordered by execution count; a block goes in again whenever its count reaches a power
   of two over K.
2. A compile worker takes the job, lowers it, compiles it, and leaves position-independent code bytes in the
   job. `Job::take` lets exactly one worker compile a job.
3. When the dispatcher reaches the block again and its job finished, the main thread installs the code before
   the block runs, links the block into the entry table if it's linkable, and drops the block's IR. Until
   then the block keeps running interpreted.

With the `MainThread` compiler, nothing enters the queue: the K-th execution marks the job due, and the main thread compiles it at
the block's next dispatch and installs it before the block runs. A worker never touches guest memory, the
environment, entry cells, or the page table: everything that depends on machine state is in the job when the
main thread builds it.

### Slice-stop suffixes
A run ends exactly at its budget ([Engine](engine.md#exact-budget)), so it often stops inside a block: the whole
block didn't fit, its shortened variant ran, and the next run starts at the instruction after it with a whole
block from there, a **slice-stop suffix**. Such a block exists only because a slice ended there; the next slice
stop is at another instruction. Counted as executions of their own, these blocks would get compile jobs that
release or install only when a slice stops at the same instruction again, a trickle of compile work that never
ends (measured: nbody and huffbench kept 61 k and 9 k worker Ir per iteration). The rule:
- An execution starts at a block's entry. A whole interpreted block that the budget refuses with budget left (its
  shortened variant runs instead) counts at that dispatch, at its entry time: count, promotion, and in lockstep the
  schedule on the virtual worker, as one run counts the whole block. It isn't observed for loop regions.
- The engine keeps the PC at which the last run stopped at its budget inside a block (the engine's `cut`: a shortened
  variant ran, then the budget ended the run). A run that starts at exactly that PC begins with a slice-stop suffix:
  its first dispatch does no background work, whatever block is there (no install, no count, no promotion, no
  release to the virtual worker, no observation). The block runs in its current form: interpreted, or its code if it has some.
  Every later dispatch of the run, and every dispatch of the same block in another context, is an ordinary one.
- A run that starts elsewhere drops the PC: after an exception entry the core resumes the cut block by an exception
  return, which is an ordinary dispatch (an exception at a slice stop is guest behavior at that instant, the same
  however the runs split). A run without budget runs nothing and keeps the PC if it starts there. A run that
  ends at a block boundary, by an exit request, a trap, a fault or a breakpoint keeps none: those stops are where
  the guest program puts them, in any split.
- Deterministic: the PC depends only on the run budgets (the machine's event schedule) and the guest program, never
  on host timing. Split-run invariant: a run split at any budget (inside blocks too) counts every execution at the
  same guest time as one run, so it schedules, releases, and installs exactly as one run, and no suffix block is
  ever compiled (`hybrid::tests::suffix`).
- The production path: the same rule with real workers (a suffix is never queued). The suffix dispatch takes its name from
  its number (the engine's dispatch counter at the run's first dispatch, set before the run); only the interpreted
  path of a block with background work compares it, so compiled dispatches and chaining pay nothing.

### Execution modes
The types allow only meaningful modes: there is no interpreter-less mode that never compiles, and a lockstep
exists only with workers. `Engine::new` takes any `EngineConfig` and rejects none.

| `Execution` | What the engine does |
|---|---|
| `Interpret` | Every block stays interpreted; no thread exists. |
| `Compile { warmup: None }` | Every whole block and every step compiles before its first run; no thread exists. Shortened variants stay interpreted. |
| `Compile { warmup: Some(K, MainThread) }` | Interpreted until the K-th execution, then main-thread compile at the block's next dispatch (see [background compilation](#background-compilation)). |
| `Compile { warmup: Some(K, Workers { count: n, lockstep: None }) }` | Queued at count K and at every power of two over K; a pool of n threads compiles. |
| `Compile { warmup: Some(K, Workers { count: n, lockstep: Some(L) }) }` | As with workers, with the compile as the virtual serial worker of [Lockstep](#lockstep) would do it. |

Named defaults, the constructors of `EngineConfig`:

| Name | `Execution` |
|---|---|
| `production()` | `Compile { warmup: Some(Warmup { threshold: 1, compiler: Workers { count: 1, lockstep: None } }) }` |
| `compile_first()` | `Compile { warmup: None }` |
| `interpret_only()` | `Interpret` |

All three share the defaults of the other options, loop regions on among them (the setting acts only where
background compilation exists, so only `production()` forms regions). `EngineConfig::default()` is `compile_first()`, the
deterministic default for tests and embedders.

### Lockstep
- The clock is guest time in core cycles, read at the dispatch: the core's cycles at the run's start plus the
  budget the run has spent. Before each run the machine sets the start to its CPU position, sleep included
  (`Engine::set_guest_time`), so the worker runs on while the core sleeps or takes an exception. Without the call
  (an engine on its own) the start is the cycles of the engine's earlier runs; a run that fails still moves it
  on by its cycles. Chained blocks advance the clock as much as dispatched ones, so how often the dispatcher runs
  doesn't stretch a job.
- An execution is a block that began: a block refused at a run's end without budget doesn't count, one refused
  with budget left counts as its shortened variant starts, and the rest of it in the next run is a
  [slice-stop suffix](#slice-stop-suffixes) that doesn't count, so runs split anywhere schedule and install as one
  run.
- At the K-th execution of a block, the main thread schedules its job on the virtual worker:
  `ready_at = max(clock, worker_free) + latency`, with the clock at the block's entry, and
  `worker_free = ready_at`. A backlog delays later jobs as
  one production worker would. Nothing enters the queue then.
- At the first dispatch of the block with the clock at or after `ready_at`, the main thread queues the job,
  waits until the pool has compiled it, canceled it, or failed (`JitError::CompileWorker`), and installs the
  result before the block runs.
- Which dispatch installs a block then depends only on the guest program (with the machine's time of its sleeps
  and exceptions) and the latency, and the worker compiles exactly the jobs that get installed.
- `Engine::lockstep_idle_at` is the guest time from which the worker is idle (`worker_free`); the machine reports
  it as `Machine::jit_lockstep_backlog`, the cycles left from its CPU position, and the perf runner's quiet
  window starts only with the worker idle.
- Lockstep needs no cargo feature: its test sits in the cold interpreted dispatch, and the clock comes from the
  budget that generated code keeps anyway (no counter in generated code or chain sites), so the gate measures
  the production binary.

### Loop regions
Loop regions build on background compilation, so only a warm-up forms them. The machine thread finds the loops
from what the dispatcher sees; a compile worker compiles them.

```text
 interpreted dispatch of a whole block ──► note its predecessor and the back-edge bit
        │ 2nd interpreted execution, back-edge bit set
        ▼
 former (machine thread): walk the translated blocks ──► region: entry, members, edges
        │ the region's job replaces the entry's own job
        ▼
 compile worker: one function ──► install at the entry's dispatch, link it at the entry's cell,
                                  unlink the members' cells
```

1. Each interpreted dispatch of a whole block notes the block that ran just before it, if that one
   ran interpreted too, and sets the block's back-edge bit when that predecessor starts at or over the block's PC.
   Compiled predecessors and run starts note nothing.
2. At its second interpreted execution, a block with the back-edge bit triggers the former. The former walks only
   blocks that are already translated and still interpreted with a live job, follows constant exits and calls that
   return to their call site, and keeps the natural loop of the trigger within 8 blocks and 32 guest instructions.
   It translates nothing.
3. The region's job holds the members' own compile inputs and replaces and cancels the entry's job. The
   entry keeps running interpreted, and the other members install their own code as usual.
4. A compile worker lowers the members into one function. At the entry's next dispatch the main thread installs
   it, links it at the entry's cell, and unlinks the members' cells.

The formation rules, the call-return pairs, rotated loops, and the lowering are in the
[`sim-engine` rustdoc](../../crates/sim-engine/README.md#loop-regions).

### Freeing code memory
Cranelift can't free single functions, so invalidated blocks become garbage. When the invalidated code
exceeds `EngineConfig::garbage_limit` bytes, the whole code cache flushes, a new code generation starts, and
blocks still needed get a new translation on demand. The `flushes` counter of a recorder counts the flushes
(`EngineProbe::Flushed`).

## Details and edge cases
- Only whole blocks enter the queue. Shortened variants run interpreted with every execution mode.
  `Engine::step`'s single instructions compile only with `Compile { warmup: None }`.
- A run that starts in the middle of a block (after a budget end, an interrupt return, an exit request, or a
  step) gets a whole block from that PC, treated like every other block.
- Stale queue entries (invalidated or already taken) don't run. An invalidation cancels the block's job,
  including a page under one of the plan's baked loads that turns slow. A code reset drops every block with its
  job, so stale code never runs.
- A result whose block is never dispatched again is never installed; it's dropped with the job.
- Dropping the engine cancels the queue without draining it; each worker finishes at most the block it's
  compiling.
- A compiled block with a `Resume` exit keeps its interpreter program and its table of `Resume` exits (see the
  [`sim-engine` rustdoc](../../crates/sim-engine/README.md)); install drops other programs.
- A panic of a worker, or of the main thread's compile without workers, is a failure: every later
  interpreted dispatch catches it and reports it as `JitError::CompileWorker`.
- Loop regions are on in every named default; `--regions=off` of the command lines and `with_regions(false)`
  switch them off. `compile_first()` and `interpret_only()` have no warm-up and form no regions.
- A region has a registration under every member's range. A code write into a member, a breakpoint on a member, or a
  baked page of a member that turns slow cancels the region's queued job or unlinks the installed region at the
  entry's cell. No region forms while a breakpoint exists.
- An entry into a member from outside the region runs that member's own compiled block, which chains to the
  entry's cell and so into the region.
- In lockstep, a region's job takes the latency once per block of the region on the virtual worker.
- The lockstep clock runs on while blocks chain: a change that removes dispatches (more chaining) doesn't delay
  compiled code in guest time.
- Lockstep figures are repeatable, not identical: under valgrind the worker may finish before the main thread
  waits, and the cache's key map uses a randomly seeded hasher. The gate requires a small spread, not equality.

## Guarantees
- Every engine configuration gives the same guest behavior as the reference configuration,
  `compile_first()`, on every test firmware: the same exits, time, cycles, machine counters, registers, memory,
  blocks entered, and helper calls. Equivalence tests cover the named defaults, the worker counts 0 and 2, thresholds
  over 1, and lockstep latencies 0, 1, and 1024 guest cycles.
- The counters that depend on the configuration (translations, interpreted blocks, chained transitions,
  slow-path loads and stores, flushes) aren't compared; `blocks` of a counting recorder, which counts chained
  blocks too, doesn't depend on it. In lockstep they're repeatable: the same run twice gives the same
  translations, interpreted executions, and flushes.
- A worker failure in lockstep wakes the waiting main thread, which reports it.
- `sim_ir::eval` stays an independent oracle: tests run the interpreter against it, like the lowering.
- Loop regions on and off give the same guest behavior in every configuration
  (`crates/sim-machine/tests/machine/regions.rs`, `crates/sim-board-stm32u585/tests/modes_regions.rs`).
- In lockstep, the regions formed depend only on the guest program and the latency: formation reads only state of
  the machine thread, written on interpreted dispatches, whose times lockstep fixes. Free-running workers may form
  other regions, with the same guest behavior.
- The main thread never compiles a region, and the former translates nothing (the engine tests assert it).

## Performance
- The S4 workload (about 2,600 functions, each run once) made 2,793 translations at about 2.1 M host
  instructions each for about 118 k guest cycles; Cranelift itself dominates a translation. The break-even of
  compiling against interpreting is about 5,000 to 10,000 executions per block
  (measurements: `specs/archive/reviews/2026-10-21-tiering-measurements.md` at `922dd838`).
- Cranelift compiles at `opt_level` `none` with every combination of options. `speed` cost 0.44 M more host instructions per
  translation for 1.8 % smaller code, and gave no measurable gain on the S1 steady state
  (code expansion: `specs/archive/reviews/2026-10-25-code-expansion.md` at `922dd838`).
- Compiling a shortened variant costs about 960 k host instructions; building and interpreting its program
  about 40 k plus 1 k. Compiling pays off only after about 1,200 reuses of one key.
- A machine built off adds no code at chained transitions: counting them costs a linked-cell
  check and one memory read-modify-write per chained block.
- Loop regions, `production()` against `with_regions(false)`, wall clock on a quiet host: `s1_coremark` -5.1 %,
  `s5_matmult_int` -12.4 %, `s5_crc32` -13.4 %, and huffbench -9.5 %, with the peak RSS unchanged. An internal edge
  saves the prologue, the frame loads, the epilogue, the chain-cell load, and the tail call: about 11 to 12 host
  instructions.
- The worker compiles every member twice: first as its own block, then inside the region. On the main thread a
  region costs only the observation on interpreted dispatches and one walk of at most 8 blocks per trigger.

### The speed check
- Machine workloads run with `production()` in lockstep at latency 5120 guest cycles and report a main-thread figure and a
  worker figure (the sum of every other thread). With release on demand the worker never compiles a block that
  runs once, so the worker figure covers re-executed blocks only; one startup workload also runs with
  `compile_first()` as the translation-cost guard.
- The `sim-engine` microbenchmarks (`perf_runner`: `dispatch/*`, `fast_path_load/*`) run with
  `compile_first()`, and `interpreted/*` with `interpret_only()`, each on one thread.
- The workloads, the limit, and the worker floor are in [the speed check](../../tools/bench/README.md).

## Invariants not enforced by types
- **`fp-round-operand`**: the rounding of a floating-point result gets a non-zero significand, and with the
  sticky bit one of at least 32 significant bits (`debug_assert!` in `fp_round_base`, `sim-isa-thumb`
  `fp.rs`). A non-zero integer type would carry the first half only where the callers test for zero already (sum,
  fixed-point conversion, rounding to an integer); for the product, the quotient and the square root it would add
  a branch to every operation. The second half follows from the arithmetic of the callers (a quotient or a square
  root of at least `2^40`, the alignment of a sum), not from a type. `sig.ilog2()` panics on a zero significand
  in every build.
- **`bitset-in-range`**: a member of a `BitSet` (`sim-types`) is below its range (`assert!` in
  `BitSet::insert`). An index type made by the set (`BitSet::index(i) -> Option<BitIndex>`) would give each caller
  of the machine's hot sets (the cache's keyed and touched sets, the system's and the host's sets, the timer's) a
  `None` arm that no caller reaches, as their indices are slots and ports below the sizes of the sets. The check
  costs one compare per insert, and it panics in every build on an index beyond the range.
- **`thumb-own-ids`**: the trap, wait, and helper ids of a translated block are ones the Thumb front-end produced
  (`panic!` in `Trap::of_own_id`, `Wait::of_own_id` and `Thumb::helper`, `sim-isa-thumb`). The ids are plain
  numbers of `sim-ir` (`TrapId`, `WaitKind`, `HelperId`), shared by every front-end, and the `InstructionSet`
  seam maps them back to the front-end's own types (`InstructionSet::trap`, `InstructionSet::helper`). The
  engine hands them back unchanged from blocks this front-end translated, so another id is a bug of the
  front-end; a type would need the id types of `sim-ir` as associated types of each front-end.

## Limits
- `production()` has one worker; more workers work and pass the tests, but not measured as a default.
- Lockstep is slower than free-running background compilation: the main thread waits for the worker.
- Freeing is whole-cache only; there is no per-block code allocator.
- Loop regions keep guest registers and flags in the register block, and each member stores the budget in the
  frame at its head: slow paths read both there.
- A loop whose entry block compiles before its trigger's second interpreted execution forms no region; the
  former counts these as `LoopRegionStats::missed_headers` and `entry_compiled` (the counters
  `region_missed_headers` and `region_entry_compiled`, sent with `EngineProbe::Formed`).

## Decisions
- Interpret first, compile in the background. Why: most blocks run too few times to pay back a compile.
- Install at the block's own next dispatch, on the main thread. Why: no generated code gets replaced while it
  runs, so no reclamation scheme is necessary, and stale code never runs.
- Workers get IR and plan and return code bytes. Why: machine state stays on the machine thread, which keeps
  every configuration deterministic.
- One `opt_level`, `none`. Why: `speed` costs translation time without a measured gain.
- Shortened variants are always interpreted. Why: compiling one pays off only after far more reuses than a key
  gets.
- Resume points are ordinary blocks. Why: one mechanism for everything the engine runs; a resume PC rarely
  reaches the threshold.
- The interpreter lives in `sim-engine`, and `sim_ir::eval` stays test-only. Why: the evaluator stays an
  independent oracle.
- The execution mode is a type (`Execution`, `Warmup`, `Compiler`), not four independent options. Why: the
  options had contradictions to reject (no interpreter and no later compile) and settings that other options made
  irrelevant (workers without a warm-up, lockstep without workers); the types don't allow them, so
  no check runs at run time.
- `EngineConfig` has private fields, named defaults, and `with_*` methods. Why: one way to build a
  configuration, and a field can change its representation without touching callers.
- `EngineConfig::default()` is `compile_first()`. Why: tests and embedders get a deterministic default; a
  caller that wants background compilation selects `production()` explicitly.
- The perf gate measures `production()` in lockstep with latency 5120 guest cycles. Why: about one compile on
  the worker, with main-thread and worker figures that repeat from run to run. 5120 is the former 1024
  dispatches at about 5 cycles each (interpreted, unchained blocks waiting for the worker: 4.2 to 4.7 cycles per
  dispatch on S3); the median install delay of the perf workloads stays at the dispatch clock's (geometric mean
  of the ratios 1.17).
- The lockstep clock is guest time, not dispatches. Why: a change that removed dispatches (chaining cap-cut
  blocks, S1 dispatches -90 %) made a latency of 1024 dispatches last about 10 times longer in guest time; the
  speed check showed S1 +5.5 % while free-running S1 was -4.9 %.
- The lockstep clock is the machine's core cycles, sleep included. Why: with the engine's cycles alone the
  clock stood still while the core slept, so on a sleeping workload (S3 `s3_timdma`) the start-up backlog never
  drained and the perf runner was never quiet. The latency keeps 5120: on a core that doesn't sleep the two
  clocks differ only by the exception entries, so it's the same guest time per job.
- Release on demand in lockstep. Why: install timing depends only on the guest program and the latency.
- The microbenchmarks keep `compile_first()`. Why: they isolate generated code.
- The compile-first startup figure must exist. Why: compiling on the worker hides translation cost from the
  main figure.
- Flush the whole code cache over a garbage limit. Why: the Cranelift backend can't free single functions, and
  retranslation on demand is deterministic.
- Loop regions form on the machine thread from observed interpreted dispatches and compile on a worker. Why: a
  former that decoded ahead cost the main thread more than regions save, and the observation costs a few host
  instructions per interpreted dispatch.
- The warm-up threshold stays 1, so the worker compiles a region's members twice. Why: compile work stays off the
  main thread.
- A region holds at most 8 blocks and 32 guest instructions. Why: on CoreMark this cap already makes 44 % of block
  entries internal edges.
- Loop regions are on in every named default. Why: the wall-clock A/B on four compute workloads gained 5 to 13 %.
- Guest state isn't carried in host registers across chained blocks. Why: carrying even the budget alone in
  tail-call arguments cost 10 % more host instructions, because stores at every exit and slow call outweigh the
  loads saved.
