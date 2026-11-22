# sim-engine

Read first: [Engine](../../specs/architecture/engine.md),
[Execution](../../specs/architecture/execution.md), [JIT memory](../../specs/architecture/jit-memory.md)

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
- [`EngineConfig`]: the execution mode ([`Execution`], with its named defaults) and the other engine options.
- [`Env`]: what the engine needs from the machine and the front-end; [`BusCx`]: the context of a slow-path
  call or translation.
- [`Exit`], [`RunResult`], [`JitError`]: how a run ends.
- [`CodeHooks`]: what the engine asks while it compiles: the actions ([`Action`] on a [`Cell`]) at each [`Site`] of
  the code; [`NoHooks`] adds none. The engine keeps no statistics, only its dispatch clock for background
  compilation: it sends [`EngineProbe`]s (runs, translations, flushes, slow calls, interpreted blocks, and the
  former's [`LoopRegionStats`]) to [`Env::probe`].
- [`PageBits`] and [`ConstTarget`]: the machine's view of a page and of a constant address.
- [`PAGE_BITS`]: the one page size of the engine and the machine (4 KiB pages), a constant, so every page
  computation is a shift by a literal.
- Image mappings ([`Engine::add_image`], [`MappingId`]): a register block's register image mapped at a window
  site with its `MappedLayout`, with a kind byte per slot ([`Engine::set_word_kind`], [`BusCx::set_word_kind`]) and
  a formula record per counter register ([`Engine::set_formula`], which alone sets `KIND_FORMULA`, with a
  `FormulaRecord` whose period and cycle length are nonzero, and `KIND_PLACED` beside it for a record with a place,
  whose count goes in a field); the slow path serves an image word and sends
  [`EngineProbe::ImageServed`] with its [`ImageKind`]
  ([Register image](../../specs/architecture/jit-memory.md#register-image)).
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

The engine keeps one view per table key ([`TableKey`]): a page table, its lookup tables (above), and an entry table.
A block is found only under the key it was compiled under, since its loads at constant addresses read that key's
page table. [`Engine::switch_table`] swaps the current view with a parked one by pointer, and
[`Engine::evict_table`] drops a key's view with its blocks.

### Block chaining
- The entry table of each view maps `pc >> 16` to a chunk of 32768 cells, one per halfword, created where code is
  translated or jumped to. A cell holds the entry of a finalized block of the current code generation, or the
  generation's unlinked stub, a `tail` function that returns the exit word it is passed.
- A whole block at the default entry state is linked at its PC unless the PC is odd or an exit target
  ([`Engine::with_exit_targets`], fixed for the engine's lifetime). No block starts at a breakpoint, so a
  breakpoint's cell keeps the stub.
- Chaining relies on the entry-state contract of [`Env::entry`]: the `Jump`, `Branch`, and `Indirect` exits of
  a whole block leave the default entry state if its translation says so (`Translation::leaves_default`).
  [`EngineConfig::chain`] off is a test and diagnosis switch only.
- A direct exit loads its target's cell from a constant address and tail-calls it with the exit word it would
  return. An indirect exit checks bit 0, loads the chunk (a missing chunk returns the word), then the cell.
- Invalidation writes the stub into the cells; every code reset empties all cells. No generated code is ever
  patched, so host code pages stay W^X.
- A block cut inside a construct that spans instructions (Thumb: an IT block, by the block cap, before a
  breakpoint, or by a fetch failure) leaves an entry state other than the default: the front end says so
  (`leaves_default` false) and none of its exits chains. Every other cut by the block cap chains its
  fall-through like a jump; one before a breakpoint chains to the breakpoint's cell, which keeps the stub. A
  block cut by a fetch failure never chains its fall-through.
- Every chain site that enters a block is a [`Site::Chained`]: with hooks that act there (a counting recorder),
  it adds to the chained count after the linked-cell check, so the blocks entered are the dispatched ones plus the
  chained ones; with hooks that add nothing, the site emits no code.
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

### Loop regions
A loop region is a loop of whole blocks compiled as one function; how it is formed and installed is in
[Loop regions](../../specs/architecture/execution.md#loop-regions). The module `hybrid::former` holds the
observation and the former, `lower::region` the lowering, and [`LoopRegionStats`] what one attempt of the former
counted, sent as [`EngineProbe::Formed`].

```text
 trigger B (2nd interpreted execution, back-edge bit set)
   │ walk, breadth first: translated, interpreted blocks only
   ▼
 visited blocks ──► natural loop L of B ──► entry H: B, or the one member entered from outside L
   │                  │                       │
   │ calls: callee    │ cut: members with     ▼
   │ copies, guarded  │ outside predecessors  region: H first, the members, the edges
   ▼ returns          ▼                       (constant exits and guarded returns)
```

- **Observation.** A block keeps up to two predecessors (cache indexes) or "many", and the back-edge bit: a
  predecessor at or above the block's PC that left through a constant exit. Only a block's first 16 interpreted
  executions note its own entry; every execution is noted as the next block's predecessor.
- **Trigger.** The second interpreted execution of a whole block at the default entry state, in no region, with
  the back-edge bit. Each block attempts once.
- **Walk.** It visits blocks that are translated and interpreted with a live job, within 8 blocks and 32 guest
  instructions. It ends, as a chained exit, at any other block: one not translated or already compiled, a member of
  another region, or one with the back-edge bit (an inner header), so inner loops form first.
- **Calls.** A block C whose single constant exit goes to E, not to the block T after C, is a call when one of
  T's predecessors left through an indirect exit. The walk enters E as a callee copy in T's context, and the copy's
  indirect exit to T becomes a guarded edge. Copies count against the cap but join no region and are never cut. A
  call inside a copy, a call to the trigger, and a call to a compiled callee end the walk.
- **Rotated loops.** If exactly one member M other than the trigger B is entered from outside the loop, the region
  is the loop entered at M, without a cut. The back-edge bit follows address order, so it can mark a block below the
  loop's real entry, as in a list walk whose test sits below its body.
- **Latch exception.** The first block X with the back-edge bit, in no region, with a constant exit to B, joins the
  walk as a tentative member. X is dropped if a block of the loop at or above X exits to it (X is an inner header)
  or if the loop with X exceeds the cap; X is kept only as the region's entry.
- **Cut.** Otherwise the region is entered at B, without every member other than B that has a predecessor outside
  the region or "many". A region needs an edge back to its entry; a self-loop is a region of one block.
- **Lowering.** Each member is lowered as its own block would be, into its own head block, and keeps its identity
  in every exit word and slow-path call, so the dispatcher decodes `Budget`, `ConstFault`, and `Resume` unchanged.
  Every member checks and charges the budget at its head and stores it in the frame there. A constant exit to a
  member is a jump to its head. A guarded edge compares the indirect target with the return site's PC; a mismatch
  is the member's ordinary indirect exit. The function's entry block jumps to the entry member's head, so nothing
  assumes the entry is the lowest PC.
- **Install.** The region's job holds the members' jobs, so their IR outlives the members' own installs.
  `Cache::adopt` replaces the entry's job and registers the region under every member's range
  ([invariants not enforced by types](#invariants-not-enforced-by-types)).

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
- Image mappings are add-only like the regions. A mapping holds its own share of the image (`Arc<[ImagePage]>`),
  its kind bytes, and its formula records in allocations that never move, and the run times live in the guest
  memory, so the host addresses that generated code bakes for an image word, its kind byte, a record, and the run
  times stay valid as long as the memory: the `SAFETY` argument of every image access relies only on these
  private items. The words and records are relaxed atomics, written by the machine only while generated code is
  suspended.
- An image page's entries hold the first mapping's index above the flag bits and never `PAGE_MAPPED`, so every
  fast path and every Rust reader of host memory sees no host memory there. `PAGE_IMAGE`, set in a table while a
  mapping on the page has a word of that table's kind, is a hint for the slow path alone: it tests the image only
  on such a page. A page several windows share chains their mappings, and only an access that the first mapping
  doesn't map walks the chain.
- A kind byte changes by a plain write and invalidates no block: generated code at a constant address tests it at
  every access, and the slow path reads it.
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
- Hooks that add nothing at [`Site::Chained`] save a linked-cell check and one memory read-modify-write per chained
  block.

## Invariants not enforced by types
- **`region-entry-job`**: a region's entry has a job when the region is adopted (`Cache::adopt`, `expect` on
  `Body::upgrade_mut`). The former's walk finds every block of the region as an interpreted whole block with a
  job (`Cache::node`), and the region carries what the job needs of each (its `Unit`, `former::RegionBlock`), so
  the engine looks nothing up again. Only the entry's body is looked up a second time, by index, to replace its
  job: the walk borrows the cache mutably (`Lookup::at` goes through the dispatch lookup, which takes
  `&mut self`), and the region's install mutates the cache, so the region cannot hold a reference to the entry's
  `Upgrade`. Nothing runs between the walk and the adoption (both in `after_interpret` of the JIT, no
  translation, no invalidation), so the body cannot have changed.
- **`jit-fault-stored`**: a `Fault` exit word comes with a stored fault (`expect` in `jit::fault`). Generated
  code returns `Fault` only after a slow path's callback stored the environment's fault in the run and replied
  with the fault status. The callback and the code that tests its status are two sides of the `extern "C"` frame,
  so the fault cannot travel in the exit word: the word carries 64 bits, the fault is the environment's type.
- **`host-resources`**: the host gives the engine what it needs to start and to install code (`expect` in
  `RawBuf::zeroed`, `Pool::spawn`, `first_module`, `replica`, `CodeModule::runtime_functions` and
  `CodeMemory::finalize`): address space for the zeroed tables and regions, a thread per compile worker, a
  Cranelift code generator for the host with the engine's constant flags, and instruction-cache maintenance on its
  own mappings.
  Each fails only when the host is out of resources (as a failed allocation of `Box` aborts) or the host is not
  supported (no gate target lacks a code generator), so no caller has a way to go on; a `Result` would be an error
  path no test can reach.
- **`code-handle-generation`**: a code handle is entered or linked only in the generation it was installed in
  (`panic!` in `CodeModule::check`, which also hands out the generation's entry stub). Handles are plain `Copy`
  values the cache keeps across a reset of the code module (it forgets them at the next dispatch), and the module
  makes a new generation, unique in the process, at each reset. A handle whose generation is gone would enter freed
  code, so the check stays; a handle branded with the generation's lifetime would have to borrow the module for as
  long as the cache holds it.

- **`image-store-slot`**: the word a mapped access reaches lies below its mapping's extent (`word <
  extent_words()`), so its stored word's slot converts to a `u16` (`u16::try_from` in `GuestMemory::serve_store`
  and `GuestMemory::image_target`, its failure folded into the store kind's and the allowance's test). The load
  table has one entry per word of the `u16` extent (`ImageMapping::new`), and `ImageMapping::word` answers only
  for an index inside it. No type carries it at no cost: the word stays the `usize` index of the load table, as the
  chain of mappings on a page tests one per mapping in the slow path's image test. A load-table entry holding the
  word's `u16` slot beside its load slot costs, in callgrind instructions per iteration against a load table of
  `u16` load slots plus one (which could not map slot 65 535): 6 bytes, `p1_uart_tx` +1.29 %; aligned to 8 bytes, `p1_uart_tx` +0.004 % and `s4_startup` +0.11 %; this
  form, `p1_uart_tx` -0.43 % and `s4_startup` -0.02 %. Exit: none planned. Guard: `runtime/image_tests.rs`
  `the_last_u16_slot_is_a_view_slot_a_load_reads` and `a_store_kind_writes_under_the_store_mask`, and
  `sim-regs-macro` `a_register_image_has_at_most_65_536_slots`.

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
- Code-write detection is per page, and code memory is freed only by a whole-cache flush; there are no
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
- The former walks only blocks that are already translated. Why: no front-end pass runs on the main thread.
- A callee in a loop is a copy, not an owned member. Why: a callee shared by two hot loops can be copied into
  each, and its own compiled block keeps serving its other call sites.
- A late entry into a member runs the member's own compiled block. Why: it chains to the entry's cell, so the
  region needs no entry selector.
