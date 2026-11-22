# Engine

Crates: `sim-engine`, `sim-ir`, `sim-isa`, `sim-isa-thumb`, `sim-machine`
Read first: [the IR](../../crates/sim-ir/README.md) and [core and machine](core-machine.md)

The engine runs guest code. It asks the front-end for blocks of IR, runs each block in the interpreter or as
code that Cranelift generates, and calls back into the machine for everything that isn't plain memory: the MMIO path,
helpers, faults, and time. The machine implements the engine's environment, `Env`; the front-end and the IR
know nothing about Cranelift. So an instruction set needs only a front-end, and a machine needs only an `Env`.

```text
 machine (sim-machine) ── Engine::run(pc, env, budget) ──► dispatcher (sim-engine)
        ▲                                                     │ lookup (pc, entry state)
        │                                                     ▼ miss
        │                      Env::translate ──► front-end (sim-isa-thumb) ──► Translation (sim-ir)
        │                                                     │
        │                                                     ▼
        │                               plan ──► interpreter program or generated code
        │                                                     │ run
        │  slow paths: Env::read, Env::write, Env::helper     │
        └─────────────────────────────────────────────────────┤
                                                              ▼
                                        exit: budget, trap, wait, fault, exit request, breakpoint
```

## Concepts
- `Engine`: owns guest RAM and flash, the page tables, the code cache, and the generated code. `Engine::run`
  executes from a PC for a cycle budget; `Engine::step` executes one instruction.
- `Env`: everything the engine needs from the machine and the front-end: the register block
  (`Env::registers`), the translation configuration (`Env::config`), the entry state (`Env::entry`),
  translation (`Env::translate`), slow-path loads and stores (`Env::read`, `Env::write`), helper calls
  (`Env::helper`), and the translation-time classification of constant addresses (`Env::resolve`).
- `BusCx`: the context of one slow-path call or translation: the access time, the exit request, and guest
  memory lent to the call.
- **Translation configuration**: the rarely changing state blocks depend on (Thumb: `EPSR.T` and the `CCR`
  trap enables). A change flushes the code cache.
- **Entry state**: the state at block entry beyond the PC that translation depends on (in Thumb, ITSTATE). Blocks
  have a cache entry per PC and entry state; the default entry state has the fastest lookup.
- **Slow path**: a call from a block into the `Env`, for an access the page tables don't allow on the fast
  path, or for a helper.
- `Exit` and `RunResult`: why a run ended, the PC, the cycles consumed, and the cycles of the instruction it
  stopped at.

## How it works
1. The machine calls `Engine::run` with the PC, its `Env`, and the cycle budget.
2. The dispatcher compares `Env::config` with the configuration of the cached code and flushes the cache on a
   change. It asks `Env::entry` before every block it enters and looks the block up by PC, entry state, and
   length.
3. On a miss it translates: `Env::translate` returns a well-formed `Translation`, the engine runs
   `sim_ir::optimize` on it and plans it, then makes an interpreter program or generated code, as the
   [engine options](execution.md#execution-modes) say.
4. The block charges its whole cost at entry and runs. Accesses to plain RAM and flash go through the page
   tables on the fast path; everything else calls the `Env`
   ([dynamic addresses](jit-memory.md#dynamic-addresses)).
5. A whole block at the default entry state enters its successor directly, without the dispatcher (block
   chaining). Other exits return to the dispatcher, which decodes them and continues or ends the run.

The generated code works on the core's register block in place, laid out by the core's `StateLayout`. The
engine asks `Env::registers` for it again after every call into the `Env`, which may move it.

### Exact budget
A run never passes an event: it ends at the first instruction boundary at or after its budget. A block runs
only if the remaining budget exceeds the cost of all its instructions but the last; otherwise the dispatcher
runs the shortest prefix of the block whose cost reaches the remaining budget, a shortened variant cached by
PC, entry state, and length. A budget of 0 or less runs nothing and returns `Exit::Budget`. The core takes interrupts
at the first instruction boundary after their event, as on silicon, also in loops without MMIO.

### Exits and the block end
- A slow path that makes work due before the run's end requests an exit (`BusCx::request_exit`): the block
  ends after the current instruction with `Exit::ExitRequested`. `Trap`, `Wait`, and fault exits of the same
  instruction take precedence. Which slow paths end a block is the machine's
  [block-end rule](core-machine.md).
- Early exits refund the instructions they skip, so the consumed cycles are the costs of the instructions whose
  `InstrStart` ran. A slow path sees `BusCx::at()`: the cycles from the run start to the start of the
  accessing instruction.
- A run that starts in the middle of a block, after a budget end, an interrupt return, an exit request, or a
  step, gets a whole block from that PC, like any other entry. After a budget end inside a block that block is a
  slice-stop suffix: its dispatch at the run's start does no background compilation work
  ([execution.md](execution.md#slice-stop-suffixes)).

## Details and edge cases
- **Code writes**: a CPU store into a page with translated code takes the slow path and invalidates the blocks
  it overlaps. A store into the running block ends it after the current instruction, which completes with the
  old code, and the dispatcher continues with a new translation. A bus master's write into the running block,
  through `BusCx::write_memory`, ends the run with `Exit::ExitRequested`. See
  [code-write detection](jit-memory.md#code-write-detection).
- **Bus masters during a run**: slow paths get guest memory lent through their `BusCx` while generated code stays
  suspended. A register handler has no bus port; a write that starts a DMA transfer arms a timer, the block
  ends by the block-end rule, and the timer handler reaches memory between blocks.
- **Breakpoints** are translate-time hooks. A translation that would contain a breakpoint after its first
  instruction ends before it, and no block starts at one, so reaching one is a cache miss that returns
  `Exit::Breakpoint`. A run or step resuming from Debug state (`Env::resumed_from_debug`) runs the instruction
  at the breakpoint once. `Engine::set_breakpoint` invalidates the blocks covering the address and those cut
  before it.
- **Stepping**: `Engine::step` runs one instruction from a single-instruction block cached under its own key,
  so stepping flushes nothing and leaves the run's blocks cached.
- At a used-up budget, `Exit::Budget` takes precedence over a breakpoint at the next block and over a fetch
  fault of its translation; the next run meets them.
- **Entry-state contract** (on `Env::entry`): the `Jump`, `Branch`, and `Indirect` exits of a whole block leave
  the default entry state if its translation says so (`Translation::leaves_default`; Thumb: false only for a
  block cut inside an IT block, by the block cap, before a breakpoint, or by a fetch failure). Chaining relies on
  it: chained blocks enter their successors without asking `Env::entry`. A block that leaves another state
  chains none of its exits; a block cut by a fetch failure never chains its fall-through; every other cut by the
  block cap chains its fall-through like a jump. The chain on and off differential tests check it.
- **Exit targets** (`Engine::with_exit_targets`): the addresses whose indirect branches leave the engine, such
  as `EXC_RETURN` values. The answer holds for the engine's lifetime; exit targets are never linked.
- **Chaining switch**: `EngineConfig::chain = false` is a test and diagnosis switch only, the oracle of the
  chain on and off equivalence tests and a way to bisect a suspected chaining bug; it isn't a supported user
  mode and gets no performance work.
- **Probes**: `Env::probe` is a default-empty method the engine calls without a branch. A profiling `Env`
  records the probes; every other `Env` compiles them away.

## Guarantees
- Interpreted, compiled, chained, and unchained blocks, and blocks with and without constant-address
  specialization, give the same guest behavior: time, faults, and state. The L1 differential vectors run
  through the evaluator, the JIT, and the interpreter; every engine configuration gives the same guest
  behavior as the reference configuration ([execution](execution.md#guarantees)).
- The checks of instruction semantics run against the L1 oracles, Unicorn and QEMU ([testing](testing.md)).
- The safe API accepts only `sim-ir` blocks, never Cranelift IR. A block is well-formed by construction and
  can't express host addresses, so any block that exists is harmless. Lowering, generated code, and its memory
  stay inside `sim-engine`; see the [`sim-engine` rustdoc](../../crates/sim-engine/README.md).
- Hooks apply at translate time: unhooked code pays nothing, whether a debugger attaches or not.

## Limits
- The code cache lives in memory only, and the engine translates blocks on demand; there is no persistent cache and
  no eager pre-translation.
- Inline code reads or writes a peripheral register only through the register image, and only a word access to a
  word with a kind; every other register access takes the slow path ([JIT memory](jit-memory.md#register-image)).
- Guest memory has no aliases (the same memory at two addresses): invalidation unlinks the entry cells of the
  written addresses only, and an alias would have to unlink the cells of every alias. The machine maps a register
  image at each site of its window, every mapping with its own kind bytes; no fast path and no host memory reader
  sees it as memory.
- Code-write detection works per page ([JIT memory](jit-memory.md#limits)), and only a whole-cache flush frees code
  memory ([execution](execution.md#limits)).
- v1 supports one instruction set, Thumb-2 for Armv8-M Mainline with DSP and FPv5 single precision.

## Decisions
- Own decoders and own IR in front of Cranelift. Why: only `sim-engine` knows Cranelift, and the backend stays
  replaceable.
- Cranelift as the backend, after comparing LLVM (slow translation, large dependency), an own code generator
  with dynasm-rs (per-host backends, own register allocation, much `unsafe`), copy-and-patch (Clang build
  tooling, per-host stencils), and an interpreter only (too slow). Why: if translation dominates, the remedy is
  a first tier, which the interpreter is.
- The safe API takes only `sim-ir` blocks. Why: a trust boundary that makes every block harmless.
- Exact budget: a run never passes an event. Why: no event is ever due inside a running block, so nothing needs
  catching up mid-block.
- Breakpoints are translate-time hooks, and steps are single-instruction blocks under their own key. Why:
  unhooked code pays nothing, and stepping needs no flush.
- Resume points are ordinary blocks. Why: one mechanism for everything the engine runs.
- Bus masters get guest memory lent through `BusCx`, and register handlers have no bus port. Why: no nested
  accesses while generated code stays suspended.
