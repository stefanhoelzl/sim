# sim-engine

Read first: [Engine](../../specs/architecture/engine.md),
[Execution](../../specs/architecture/execution.md)

The execution engine: the dispatcher and code cache, the interpreter, the lowering of `sim-ir` blocks to
Cranelift, background compilation, and the runtime that runs generated code. The machine (`sim-machine`)
drives an [`Engine`] through its [`Env`]; the front-ends deliver blocks through [`Env::translate`]. This crate
is the only one that knows Cranelift, and its private `runtime` module holds the only `unsafe` code of the
simulator.

```text
 Engine::run ──► jit (dispatcher) ──► cache (lookup by pc, entry state, length)
                    │                    │ miss: Env::translate ──► plan
                    │                    ▼
                    │       interp (Program) ◄──┬──► lower (Cranelift function)
                    │                           │         │
                    │       hybrid (jobs, pool) ┘         ▼
                    ▼                               runtime (code module, guest memory, frame,
               exit decoding ◄──── exit word ────── entry table, adapters, trampolines)
                                                          │ slow paths
                                                          ▼
                                                   Env::read, Env::write, Env::helper
```

## Concepts
- [`Engine`]: owns guest RAM and flash ([`GuestMemory`]), the code cache, and the generated code.
- [`EngineConfig`] and [`Tiering`]: when blocks get code, and the engine options.
- [`Env`]: what the engine needs from the machine and the front-end; [`BusCx`]: the context of a slow-path
  call or translation.
- [`Exit`], [`RunResult`], [`JitError`]: how a run ends.
- [`Stats`]: counters for metrics and tests; [`BlockStats`] says what the block counters count.
- [`PageBits`] and [`ConstTarget`]: the machine's view of a page and of a constant address.
- Modules: `jit` (the dispatcher), `cache`, `plan` (what the main thread decides for a block), `interp`,
  `lower`, `hybrid` (background compilation), and `runtime`.

## How it works
[`Engine::run`] looks the block up by PC and entry state ([`Env::entry`]), flushes the cache when the
translation configuration changes ([`Env::config`]), translates misses through [`Env::translate`], enters the
generated code or interprets the block, and decodes its exit. The interpreter and the lowering work from the
same well-formed, optimized IR and the same plan, and share the slow paths, the page test of the fast path,
and the exit decoding.

### Generated functions
- A block is a Cranelift function `fn(frame, word) -> exit word` in the `tail` convention.
- Entry: unless the budget exceeds the cost of all instructions but the last, the block exits `Budget`
  without running; otherwise it subtracts its whole cost.
- `GetReg` and `SetReg` load and store the register's slot in the register block in place. The block's address
  is loaded from the frame at entry and again after every slow-path call.
- The block's cache index is a constant of its code: every slow-path call passes it (code-write detection),
  and the `Budget` and `ConstFault` exit words carry it.
- The plan validated the block (cost, registers, helper arguments), so lowering cannot fail. Blocks of cost 0
  are rejected with `JitError::ZeroCost`, instructions over 255 cycles with `JitError::InstrCost`.

### Exit words
An exit word is `pc | reason << 32 | payload << 40`. For `Trap`, `Fault`, `ConstFault`, and `Indirect` the
payload's low byte is the cost of the instruction the run stopped at ([`RunResult::stop_cycles`]). `Budget`,
`ConstFault`, and `Resume` carry the block's cache index in the PC field; `Resume` carries the index of its
entry in the block's table of `Resume` exits in the payload.

### Translation cache
One table keyed by PC, entry state, and length. Whole blocks at the default entry state on halfword-aligned
flash PCs sit in direct arrays, one slot per halfword per flash region; every other block (RAM, other entry
states, steps, shortened variants) is in one hash map. The length is one `u32`: 0 for a whole block,
`u32::MAX` for a step, anything else a prefix length. Every block is cached.

### Block chaining
- The entry table maps `pc >> 16` to a chunk of 32768 cells, one per halfword, created where code is
  translated or jumped to. A cell holds the entry of a finalized block of the current code generation, or the
  generation's unlinked stub, a `tail` function that returns the exit word it is passed.
- A whole block at the default entry state is linked at its PC unless the PC is odd or an exit target
  ([`Engine::with_exit_targets`], fixed for the engine's lifetime). No block starts at a breakpoint, so a
  breakpoint's cell keeps the stub.
- Chaining relies on the entry-state contract of [`Env::entry`]: the `Jump`, `Branch`, and `Indirect` exits of
  a whole block leave the default entry state, except blocks cut by the cap, before a breakpoint, or by a fetch
  failure. [`EngineConfig::chain`] off is a test and diagnosis switch only.
- A direct exit loads its target's cell from a constant address and tail-calls it with the exit word it would
  return. An indirect exit checks bit 0, loads the chunk (a missing chunk returns the word), then the cell.
- Invalidation writes the stub into the cells; every code reset empties all cells. No generated code is ever
  patched, so host code pages stay W^X.
- A block cut by the block cap or by a fetch failure does not chain its fall-through: it may end inside an IT
  block, in an entry state other than the default.
- With [`BlockStats::Exact`] every chain site that enters a block increments the frame's `chained` counter, so
  [`Stats::blocks`] counts every block entered.
- Tail calls replace the caller's frame, so chained runs do not grow the stack; Cranelift's tail calls need
  `preserve_frame_pointers`.

### Tail-less stop
A slow path that returns `Stop` (an exit request, or a store into the running block) ends the block after the
current instruction. The fast path never tests for it:
- If the rest of the instruction has no effect (no register write, access, or helper call), the site exits
  with `Stop` at the next instruction, or after the last instruction with the terminator's word if it is
  constant (a jump, trap, or wait), returned, not chained.
- Otherwise the site's one cold block spills the values the rest uses that the interpreter cannot re-read (an
  earlier load's result, a register value the instruction overwrote) into the runtime's spill area and returns
  `Resume`. The dispatcher re-reads the other values (registers that still hold them, constants, pure ops),
  completes the slow op with the result its slow path left in the frame, and runs the rest in the block's
  interpreter program with every access on the slow path.
- A compiled block with a `Resume` exit keeps its interpreter program and its table of `Resume` exits.

### Slow-path adapters
Blocks call slow paths in Cranelift's `preserve_all` convention through adapters, so a block saves no
callee-saved registers. Each code generation has adapters that save every register the host call clobbers,
`xmm0` to `xmm15` included. A block that holds no float or vector value calls the int-only adapters instead,
which save only the 9 caller-saved general-purpose registers. They are assembly in `runtime/int_adapters.rs`,
once per process, because Cranelift cannot compile a `preserve_all` function that saves a subset.

### Executable memory
Each block is finalized on its own through an own `JITMemoryProvider` (`runtime/exec.rs`) that packs blocks
densely into 256 KiB mappings. An allocation makes its pages writable again and `finalize` makes them
executable; that is sound because installing code and running it both need the runtime exclusively. Code
memory is freed on a code reset and when the engine is dropped.

## Details and edge cases
- The runtime hands out neither the code module nor the guest memory by `&mut`, so neither can be swapped
  between runtimes while code holds pointers into them. Guest memory regions are add-only.
- A slow-path callback gets `&mut` to the whole environment and may move the register block; generated code is
  suspended then and holds no Rust reference, and every trampoline derives the register pointer again after
  its callback returns.
- Slow-path methods must not panic: a panic cannot unwind through generated code and aborts the process.
- A failed protection change is an install error and resets the code module; its earlier handles are rejected.
  Code generations are unique per process, so handles of other or dropped modules are rejected too.
- Slow-path loads and stores leave the registers unchanged, enforced by types: `RunEnv::access` in
  `sim-machine` passes only the instance, not the core.

## Guarantees
- The public API accepts only `sim-ir` blocks. `Runtime::install` is the one crate-visible way to hand
  machine code to the runtime, and only the lowering calls it.
- Every module but `runtime` has `#![forbid(unsafe_code)]`, and every `SAFETY` argument in `runtime` relies
  only on items private to it.
- The product checks no invariants of its own at run time. Tests check them through read-only seams: the
  JIT fuzz test runs Cranelift's verifier on every block it lowers through `Engine::inspect`, and a `GuestMemory` property test compares every page's host address with its region.

### Trust boundary
Residual trust lies in the `sim_ir::Builder`'s checks, the passes, the lowering, and Cranelift itself. The L1
differential vectors (evaluator, JIT, and interpreter) and a fuzz test that feeds raw op sequences through the
builder and every accepted block through the lowering cover it.

## Performance
- Cranelift runs at `opt_level` `none` with its verifier off; frame pointers are kept for tail calls, and stack
  probes are inline.
- An int-only adapter costs about 32 host instructions per slow-path access.
- Dense code packing: a 13-byte block needs 16 bytes instead of a 4 KiB page; dispatch over 128 blocks went
  from 23 to 14 ns per block.
- [`BlockStats::Dispatched`] saves one memory read-modify-write per chained block.

## Limits
- The int-only adapters exist on x86-64 System V hosts only; elsewhere the int-only slots hold the
  generation's full adapters. No gate target builds that fallback.
- The int-only adapters are `#[unsafe(naked)]` and carry no CFI: a native backtrace through a slow-path call
  stops at the adapter. Profiles of guest code are unaffected.
- The test `the_int_only_adapter_loses_a_float_value` relies on `opt_level` `none` keeping a float value in an
  `xmm` register across the call.
- The `preserve_all` convention of the generation's adapters is verified at run time on x86-64 Linux only.
- Code that keeps floating-point state in vector registers across blocks must use the full adapters.
- No memory aliases: invalidation unlinks the cells of the written addresses only; an alias of the same memory
  would have to unlink the cells of every alias.
- Code-write detection is per 4 KiB page, and code memory is freed only by a whole-cache flush; there are no
  finer code pages and no per-block code allocator.

## Decisions
- `unsafe` only in the private `runtime` module. Why: a small soundness boundary that safe code cannot break.
- No Cranelift verifier in the product, also not in debug builds. Why: the IR rules hold by construction, and
  the fuzz test verifies the lowering.
- Block chaining through an entry table of cells, never by patching code. Why: host code pages stay W^X.
- A stop request leaves the rest of the instruction to the interpreter. Why: the fast path tests for nothing,
  and each value in a cold block costs about 23 k host instructions of compile time.
- Int-only adapters for blocks without float values. Why: most slow paths need only the general-purpose
  registers saved.
- An own memory provider packs blocks densely. Why: one host page per block wasted memory and slowed dispatch.
