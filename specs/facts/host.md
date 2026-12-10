# Host-side fact base (for the ground-up redesign)

Facts only, no design. Paths are relative to the repository root unless they start with `/`. "RS" means the
reactive-state scratchpad,
`<reactive-state session scratchpad>/`.
"GK" marks general knowledge, not measured in this project. Ir = callgrind instructions, x86-64 Linux, gate
profile, unless noted. Baseline file: `tools/gate/perf-baseline.json` (last changed at `b9b3060dd`).

## 1. Cost table of primitive operations

How the microbenchmark rows divide: each `dispatch/*` iteration is 10,000 block transitions of one-instruction
blocks; each `fast_path_load/*` iteration is 1,000 loop iterations of a one-block loop (N loads + ADDI + BNZ)
(`crates/sim-engine/benches/workloads/mod.rs:26-27,39-91,189-233`). The micro rows run `compile_first()`, the
`interpreted/*` rows `interpret_only()` (`specs/architecture/execution.md:273-274`).

| Operation | Cost | M/E | Source |
|---|---|---|---|
| Chained direct block transition (one `B` block: prologue, budget test+charge, frame loads, chain-cell load, tail call), flash PC | 13.0 Ir | M | perf-baseline.json:2 (130,248 / 10,000) |
| Same, RAM PC | 13.0 Ir | M | perf-baseline.json:3 |
| Chained indirect transition (`JR`: bit-0 test, chunk load, cell load, tail call) | 26.0 Ir | M | perf-baseline.json:4; mechanism crates/sim-engine/README.md:94-95 |
| Unchained transition (exit word to the Rust dispatcher, decode, cache lookup, re-enter) | 136.0 Ir | M | perf-baseline.json:5 |
| Rust dispatcher `drive`, per dispatch, depending on register allocation of equivalent code | 115-132 Ir | M | FAILED_APPROACHES.md:138 |
| A rare-path check placed inside the inlined dispatcher (never taken) | +7 Ir/dispatch (+4.6 %) | M | FAILED_APPROACHES.md:135 |
| An extra explicit test before exit decode | +4..6 Ir/dispatch | M | FAILED_APPROACHES.md:328-329 |
| Loop-region internal edge instead of a chained call (saves prologue, frame loads, epilogue, cell load, tail call) | saves 11-12 Ir | M | specs/architecture/execution.md:262-264 |
| Plain guest load through the software page table (JIT, dynamic address, RAM) | 9.0 Ir per load | M | perf-baseline.json:6-7 ((307,378-18,378)/32,000) |
| Loop overhead, 2-instruction self-chained block (ADDI+BNZ+entry) | 18.4 Ir/iter | M | perf-baseline.json:6 |
| Page test itself | 1 load + 1 compare (+ shift, add); about 3 register copies per access, 2 from Cranelift x64 | M | specs/architecture/jit-memory.md:318; FAILED_APPROACHES.md:227 |
| Baked constant-address load (RAM/flash) | no test, a load at a baked host address | M (structure) | specs/architecture/jit-memory.md:166,212,318 |
| Interpreted one-instruction block incl. its dispatch | 224 Ir | M | perf-baseline.json:8 |
| Interpreted load-loop instruction (34-instruction block, 32 loads) | about 234 Ir/instruction (7,964 Ir/iter vs 307 Ir/iter compiled, 26x) | M (derived) | perf-baseline.json:7,9 |
| Build an interpreter program / run it, per shortened variant | about 40 k Ir / 1 k Ir | M | specs/architecture/execution.md:257-258 |
| Slow-path adapter (int-only, `preserve_all`, saves 9 GPRs) | about 32 Ir per slow-path access | M | crates/sim-engine/README.md:223 |
| Load trampoline self cost on the MMIO bus path | 170-185 Ir per bus load (plus 3-4) | M | RS/p410d-prof.md:13-14 |
| A slow call from tail-convention code in the host default convention (instead of `preserve_all` adapters) | 5 callee-saved saves per block + spills; s5_matmult_int +20 % even when never taken | M | FAILED_APPROACHES.md:316-319 |
| `dyn` call (one `dyn Instance` per routed MMIO access) | no isolated number; GK: about 5-10 Ir for the indirect call itself; measured side effect: inlining/regalloc shape around it moved 16 Ir per bus load | E / M | specs/architecture/coding-guidelines.md (hot path section); specs/architecture/mmio.md:299-301; RS/p410d-prof.md:13-20 |
| Whole CPU MMIO access to a peripheral model, S2-const (all-in: guest code between accesses, trampoline, routing, model, agenda) | 856 Ir/access | M | perf-baseline.json:20 (42.49 M / 49,656); mmio.md:280 gives 924 at c0c24de3 |
| Same, through pointers, S2-ptr | 861 Ir/access | M | perf-baseline.json:22 (31.81 M / 36,925) |
| Same, GPIO bit-bang writes only, P4 | 938 Ir/access | M | perf-baseline.json:16 (32.16 M / 34,287) |
| Split of an S2-const access (later build, 45.4 M/iter): block-side handler/trampoline 335, slot register dispatch 582, models (USART 245 + GPIO 206) 451, guest memory 63, generated code 54, agenda 45 Ir | per access | M | RS/b2r-prof-head-report.md:185-207 |
| Timer status register read inside an ISR (P3 minus S3-timer, about 9 extra reads per interrupt) | about 870 Ir/read | M (derived) | perf-baseline.json:14,30; tools/bench/README.md:53,56 |
| Place-index flip (invalidation of a cached route) | 40-211 Ir per call | M | specs/architecture/memory-access.md:259-260 |
| One block end on a slow path (stop, back to the machine, re-enter) | about 2 k Ir | M | specs/architecture/core-machine.md:315-316 |
| Timer interrupt, whole (100 kHz TIM2, WFI between, short ISR) | 33.7 k Ir per interrupt; of it NVIC/exception 6.4 k, MMIO 9.2 k, dispatch loop 2.2 k, agenda 1.8 k, clock arithmetic 0.4 k, "other" 11.4 k | M | perf-baseline.json:30; RS/b2r-prof-head-report.md:396-422 |
| Skipping a touched-but-clean instant | saves 3.1 k Ir per timer event | M | specs/architecture/laziness.md:156-158 |
| Pure FP helper call (adapter + core-call bookkeeping + soft float) | 550-750 Ir; native host FP 1-5 | M / GK | specs/architecture/fp-and-stack-limit.md:176-177 |
| A helper call per guest register access (rejected design) | factor 20-80 slower | M | specs/architecture/core-machine.md:311-312 |
| Compile one block (S4: decode, IR, optimize, plan, Cranelift `opt_level=none`, install) | about 2.1 M Ir per translation; Cranelift dominates | M | specs/architecture/execution.md:250-253 |
| Compile one shortened variant | about 960 k Ir | M | specs/architecture/execution.md:257 |
| Whole S4 start-up compile-first (40 generated functions, fresh board) | 169.7 M Ir | M | perf-baseline.json:32; crates/sim-board-stm32u585/examples/machine_perf_runner.rs:296-302 |
| Break-even compile vs interpret | about 5,000-10,000 executions per block; shortened variant about 1,200 | M | specs/architecture/execution.md:252,258 |
| One value live into a cold block (spill) | about 23 k Ir compile time, mostly regalloc | M | FAILED_APPROACHES.md:298 |
| `opt_level=speed` vs `none` | +0.44 M Ir per translation, -1.8 % code, no S1 gain | M | specs/architecture/execution.md:254-256 |
| Typed check per IR op kind vs generic builder dispatch | saved 21.5 k Ir per block (generic: 12 k) | M | FAILED_APPROACHES.md:232 |
| Zeroing a 512 KiB spill area per runtime | 0.5 M Ir (callgrind counts `rep stosb` per byte) | M | FAILED_APPROACHES.md:345-346 |
| Code packing: dense vs one host page per block | dispatch over 128 blocks 23 ns -> 14 ns per block (wall clock) | M | crates/sim-engine/README.md:224-225 |

Throughput anchors (per guest cycle, 0.25 ms = 40,000 cycles per iteration, tools/bench/README.md:33,40):
S1 CoreMark 5.28 Ir/cycle (perf-baseline.json:18), of it 96.9 % generated code (RS/b2r-prof-head-report.md:152-158);
S5 crc32 3.43, matmult-int 4.57, huffbench 5.32, nbody 6.90 Ir/cycle (perf-baseline.json:35-41). Wall clock at
160 MHz: S1 real-time factor 9.78, S2 0.30-0.39, S3 1.98-2.43 (docs/benchmarks.md:76-82). Workers' figures are
near 0 in steady state; S4's worker 8.3 k Ir (perf-baseline.json:34).

Measurement cautions: inlining shifts move gate-profile rows by about 1 % in untouched code
(FAILED_APPROACHES.md:252-255); rustc's MIR inliner bails on large call graphs (`recursion_limit / 8`), which moved
p2_timebase by 2 % (RS/p410d-prof.md:3-6,27-34); `size_of` of hot enums (a lost niche) costs about 2 Ir per lookup
(FAILED_APPROACHES.md:219-221); `Step`'s layout moved the dispatch rows by 2-3.5 % (FAILED_APPROACHES.md:331-338).

## 2. The JIT's structure today

### Guest memory and the page table
- Page size: `PAGE_BITS = 12`, 4 KiB, one constant (crates/sim-engine/src/runtime/memory.rs:68-72). 1 KiB pages
  cost s3_dma +28.4 % and s4_startup +20.0 %, no row gains over 1.5 % (specs/architecture/jit-memory.md:323-328).
- Layout: one flat array of `usize` entries, the load table for all 2^20 pages followed by the store table
  (memory.rs:259-260,806-812): about 8 MiB each per machine, from fresh anonymous memory, no fill
  (jit-memory.md:303,321-322). Entry = host page base minus guest page base, OR-ed with flags in the low byte
  (jit-memory.md:179-182): `MAPPED 1, READONLY 2, CODE 4, SLOW_ACCESS 8, SLOW_STORE 16, NEXT_SLOW_LOAD 32,
  NEXT_SLOW_STORE 64, PAGE_IMAGE 128` (memory.rs:76-83). Separate tables so neither path masks the entry
  (jit-memory.md:346-347).
- How a block finds memory: frame pointer is the block's first argument; the page-table pointer and the register
  block pointer are loaded from the frame at entry and again after every slow call (crates/sim-engine/src/lower/mod.rs:252-256;
  README.md:60-61). Dynamic access: `uextend; ushr 12; ishl 3; iadd table; load entry; ireduce i8; icmp != MAPPED;
  brif` then `addr + entry` (lower/mem.rs:463-493). `- MAPPED` folds into the access offset (jit-memory.md:186-187).
- No per-access crossing test; the page before a slow page carries `NEXT_*` and a cold edge check
  (jit-memory.md:295-302). Without it, S1 ran 27.9 G instead of 10.4 G Ir (jit-memory.md:319-320).
- Guest RAM/flash: host-contiguous regions of 4 KiB units in zeroed mappings, add-only; untouched units cost no
  host memory (jit-memory.md:183-185; memory.rs:165-174).
- Constant addresses: `Env::resolve` classifies at translation; RAM/flash loads bake the host address, no test;
  literal-pool loads fold into constants and register as code (jit-memory.md:217-233).
- Peripheral register image: inline at constant addresses only, a test of a kind byte then load/masked
  store/formula (jit-memory.md:264-272); every run-time-address access to an image page takes the slow path
  (jit-memory.md:239,355-357). Kind changes invalidate nothing (jit-memory.md:286-287).

### Dispatch, chaining, cache
- Block = Cranelift function `fn(frame, word) -> exit word`, `tail` convention (README.md:57). Exit word =
  `pc | reason << 32 | payload << 40` (README.md:68-71).
- Cache key: PC, entry state, length; flash PCs at default state in direct arrays (one slot per halfword), the rest
  in one hash map (README.md:73-77). One view (page table, lookup tables, entry table) per table key (README.md:79-82).
- Chaining: entry table `pc >> 16` -> chunk of 32,768 cells; a cell holds a finalized block or the unlinked stub;
  a direct exit loads its target cell from a constant address and tail-calls it; no code is ever patched, so
  code pages stay W^X (README.md:84-97). Tail calls keep the stack flat (README.md:106-107).
- Loop regions: up to 8 blocks / 32 guest instructions as one function, formed from observed interpreted dispatches,
  compiled on a worker; -5 % to -13 % wall clock on compute rows (execution.md:167-195,261-264,351-353).
- Guest state is not carried in host registers across blocks: carrying only the budget as a tail-call argument cost
  +10 % on real firmware though chain micro rows got -15 % (execution.md:354-356; FAILED_APPROACHES.md:257-261).
  Flags as SSA within regions gained nothing, because every slow-path cold exit writes them back
  (FAILED_APPROACHES.md, "Condition flags as SSA inside loop regions").

### Time and the cycle budget
- Each instruction's cycles come from a cost table, written into its `InstrStart` at translation, so a block's cost
  is a constant; blocks have at most `max_block_instrs` = 32 instructions (specs/architecture/time-model.md:88-93).
  Instruction costs over 255 cycles and zero-cost blocks are rejected (README.md:64-65).
- The budget is an `i64` in the frame. Block entry: if budget <= cost of all but the last instruction, exit `Budget`;
  else subtract the whole block cost (lower/mod.rs:4-7,232-247). Early exits refund the skipped instructions
  (engine.md:73-75).
- Exact budget: a run ends at the first instruction boundary at or after its budget; a block that doesn't fit runs as
  a shortened variant (prefix), always interpreted, cached by PC, entry state, length (engine.md:61-66;
  execution.md:204).
- Each MMIO access knows its exact time from the cycles counted so far (`RunClock`), no 128-bit arithmetic
  (time-model.md:75-79; mmio.md:316).

### Interrupt delivery at instruction boundaries
- The run loop gives the core a budget up to the next event-queue entry; so an interrupt due at a known time ends the
  run exactly there (time-model.md:74-77; engine.md:65-66).
- An interrupt raised during a run by a model handler is a consumed output: after every slow-path call the block
  ends if a consumed output changed, a non-pure core handler or a "may make work due" helper ran, or the queue has
  an entry before the deadline (core-machine.md:137-147). The core takes it in the following `on_event`
  (core-machine.md:150-160). Exception entry/return happen in `on_event`, between runs (core-machine.md:131-132).
- Pure core-window reads and helpers that can't make work due end nothing, to avoid the ~2 k Ir stop
  (core-machine.md:143-146,315-316).
- `WFI` jumps time to the next event (time-model.md:123).

### What invalidates code
- Code writes: translating sets `CODE` on the page; a store to it is slow, writes, and invalidates overlapping
  blocks; a store into the running block ends it after the current instruction (jit-memory.md:241-247; engine.md:82-86).
  DMA, stacking, flash programming and debugger writes use the same test (jit-memory.md:244-246). Per-page only:
  a page with code and hot data sends every store slow (jit-memory.md:331-332).
- Machine bits (`SLOW_ACCESS`, `SLOW_STORE`) from taps, clock gates, map changes; a page turning slow under a baked
  load invalidates those blocks and becomes sticky (jit-memory.md:249-258,304-305).
- Translation configuration change (Thumb: `EPSR.T`, `CCR` trap enables) flushes the whole cache (engine.md:35-36).
- Breakpoints invalidate blocks covering the address (engine.md:90-94).
- Freeing: Cranelift can't free single functions; invalidated code is garbage until `garbage_limit`, then a whole
  flush and a new code generation (execution.md:197-201). A snapshot restore flushes the JIT cache and `CODE`
  flags (specs/architecture/snapshots.md:73-74).
- Invalidation writes the stub into the cells and marks the block dead; lookups check liveness
  (README.md:96; jit-memory.md:247).

### Slow paths
- Called through per-generation adapters in Cranelift's `preserve_all` convention, so blocks save no callee-saved
  registers; int-only adapters (hand-written naked asm, x86-64 System V only) save 9 GPRs (README.md:169-174,270-276).
- A stop request from a slow path: exit at the next instruction if the rest has no effect, else a cold block
  spills the needed values and returns `Resume`, finishing the instruction in the interpreter
  (README.md:109-120).
- Slow-path callbacks must not panic: a panic can't unwind through generated code (README.md:201).

### Executable memory
- Own `JITMemoryProvider` packs blocks into 256 KiB mappings; each install does `mprotect` RW, write,
  `clear_cache`, `mprotect` RX, then `pipeline_flush_mt` (crates/sim-engine/src/runtime/exec.rs:1-9,18,69,98-138).
  Uses crate `region` (`region::alloc`, `region::protect`) and `wasmtime_jit_icache_coherence`
  (exec.rs:16,124,137). No `MAP_JIT`, no BTI (exec.rs:111-112). Failures named: SELinux without `execmem`, the
  mapping-count limit (exec.rs:89,114).
- Tables and regions: `region::alloc` READ_WRITE; zero pages from anonymous mmap (Linux/macOS) or `VirtualAlloc
  MEM_COMMIT` (Windows) (crates/sim-engine/src/runtime/buf.rs:102-107).

## 3. Cranelift facts and limits (version 0.136.3, Cargo.lock:298-403)
- Settings in use: `opt_level=none`, verifier off, frame pointers kept, inline stack probes
  (README.md:221-222). Measured and dropped: `speed` (translation +36 %, S1 -0.4 % noise), `regalloc_algorithm =
  single_pass` (translation -21 %, generated code 2.5x the cycles), `unwind_info=false` (no effect),
  `preserve_frame_pointers=false` (impossible with `CallConv::Tail`) (FAILED_APPROACHES.md:212-216).
- Compile cost comes from the CLIF volume emitted, not the settings (FAILED_APPROACHES.md:216); a value used in a
  cold block costs about 23 k Ir of compile time (FAILED_APPROACHES.md:298).
- Tail calls: `CallConv::Tail`, `return_call`/`return_call_indirect`; x64 `return_call_indirect` panics at emission
  without `preserve_frame_pointers` (FAILED_APPROACHES.md:157). The Tail convention has 6 integer argument registers
  (FAILED_APPROACHES.md:264-266).
- Every framed epilogue emits `add rsp,N` + `mov rsp,rbp`; no setting removes it (FAILED_APPROACHES.md:225-226).
- x64 codegen: `shr imm` is destructive (BMI2 `shrx` would need a register amount), and `uextend` is elided only after
  some ops, not after a `load.i32` (FAILED_APPROACHES.md:227).
- Pinned register (`enable_pinned_reg`): no Ir gain, extra moves, loses r15 (FAILED_APPROACHES.md:171).
- Calling conventions: `preserve_all` exists and is used; no `preserve_most`; Cranelift can't compile a
  `preserve_all` function that saves a subset (FAILED_APPROACHES.md:318; README.md:173-174).
- No freeing of single functions in `cranelift-jit` (execution.md:198,344-345); finalize per block normally costs a
  fresh host page, hence the own provider (exec.rs:3-4).
- No in-place patching is used; chaining is by cells (README.md:96-97,287). GK: Cranelift has no API to patch
  emitted code; patching would be raw byte writes, needing W^X toggles and icache maintenance.
- GK: Cranelift has user stack maps (for GC roots) and no deoptimization or OSR support; exceptions/unwinding through
  JIT frames are not used here (slow paths must not panic, README.md:201).
- GK: x86-64 vs aarch64: aarch64 has 31 GPRs and 3-operand ops (no destructive-shift copies), but a 64-bit host
  constant (a baked host address) takes up to 4 `movz/movk` instructions, and load/store immediate offsets are
  limited, so large frame or table offsets need extra adds; x86-64 embeds 32-bit displacements and 64-bit
  immediates (`movabs`). Cranelift's aarch64 backend is mature (Wasmtime tier 1). Only x86-64 is measured in this
  project; int-only adapters and the `preserve_all` run-time check exist only on x86-64 (README.md:270-276).
- GK: Cranelift compile speed is roughly 10x faster than LLVM -O0 class back ends but about 10x slower than a
  single-pass baseline (Winch is Wasm-only). Measured here: ~2.1 M Ir per block (execution.md:250).

## 4. Host-platform constraints (GK unless cited)
- Linux x86-64: no W^X enforcement by default; SELinux `execmem` can forbid RX of anonymous memory (exec.rs:114).
  `vm.max_map_count` (default 65,530) limits mappings; per-block `mprotect` splits VMAs (exec.rs:89 names the
  limit). icache is coherent on x86; `pipeline_flush_mt` is a no-op or cheap there.
- Linux arm64: icache not coherent with dcache: after writing code, `dc cvau`/`ic ivau`/`isb` (`clear_cache`), and
  for other threads a `membarrier(PRIVATE_EXPEDITED_SYNC_CORE)` (`pipeline_flush_mt`) (exec.rs:124,137 call both).
  Host pages 4 KiB, 16 KiB, or 64 KiB depending on kernel config.
- macOS arm64: 16 KiB host pages; `mprotect` granularity 16 KiB, so a per-block protection change toggles 16 KiB.
  Hardware W^X: RWX memory only via `MAP_JIT` with `pthread_jit_write_protect_np` toggling write vs execute per
  thread (macOS 11+); hardened-runtime apps need the `com.apple.security.cs.allow-jit` entitlement (or
  `allow-unsigned-executable-memory` for plain `mprotect` to RX). The current code uses plain mmap + `mprotect`
  RW<->RX without `MAP_JIT` (exec.rs:5-9,98-138), which works for non-hardened binaries; verify on the target.
  `sys_icache_invalidate` is the icache flush. Guest 4 KiB pages are independent of the host page size, because the
  page table is software (jit-memory.md:338-339) and regions are whole host mappings of 4 KiB units (memory.rs:165-168).
- macOS x86-64: 4 KiB pages; no `MAP_JIT` requirement outside hardened runtime.
- Windows (x86-64, arm64): `VirtualAlloc`/`VirtualProtect`, `FlushInstructionCache`; no POSIX signals, only SEH /
  vectored exception handlers, so guard-page or fault-based memory tricks need a different path per OS; the design
  uses a software page table instead of host faults, "portable to every host" (jit-memory.md:338-339). `MEM_COMMIT`
  charges commit for the whole 16 MiB page table even if untouched (buf.rs:105-107 commits). Windows x64 ABI has
  callee-saved `xmm6-15` and a different argument set from System V; the int-only adapters are System V only and
  other hosts use the full adapters (README.md:270-271). ACG (Arbitrary Code Guard) processes forbid JIT entirely.
- All hosts: gate statement 1 builds/tests on x86-64 Linux and only type-checks Windows, macOS, ARM Linux, so
  platform-only bugs show when someone builds there (specs/process/README.md, gate statement 1 and Limits).
- Allocation: no allocation on named hot paths, checked by counting-allocator tests
  (specs/architecture/coding-guidelines.md, "Runtime hygiene").

## 5. Determinism and snapshot constraints that shape the engine
- One thread per machine runs cores, models, event queue, interpreter, and generated code; several boards in one
  machine share it (specs/architecture/threading.md:6-8,47-50). Guest atomics need no host atomics
  (threading.md:40-41).
- Compile workers get IR and plan, return position-independent code bytes, never touch guest memory, env, entry
  cells, or page table; the machine thread installs at the block's next dispatch (threading.md:29-34;
  execution.md:83-86,309-312). Same guest behavior with any number of workers (threading.md:44).
- Install only at dispatch means no code is replaced while it runs, so no reclamation scheme
  (execution.md:309-310).
- Every engine configuration must give the same guest behavior as `compile_first()`: exits, time, cycles, counters,
  registers, memory, blocks entered, helper calls (execution.md:232-235). Configuration-dependent counters
  (translations, interpreted blocks, chained transitions, slow-path counts, flushes) aren't compared
  (execution.md:236-239).
- Lockstep (deterministic background compilation): job `ready_at = max(clock, worker_free) + latency` in guest cycles;
  the perf gate uses latency 5,120 cycles; main thread waits for the worker (execution.md:140-165,268-272,328-332).
  Lockstep figures are repeatable, not identical (valgrind timing, randomly seeded key-map hasher)
  (execution.md:228-229). Slice-stop suffixes are never counted/compiled so split runs install as one run
  (execution.md:88-114).
- A run depends only on description, firmware, and host inputs at fixed simulated times; never on wall clock, hash
  order, thread timing, or run splitting (specs/architecture/determinism.md:61-63,84-86). Event queue ordered by
  (time, insertion/order key) (determinism.md:83; time-model.md:68-71).
- Time: `Instant` = u64 picoseconds (about 213 days); every clock an exact ratio to a 1 ps root, edges rounded up
  once (time-model.md:6-11,29-31). Target error vs hardware 5-15 %, unmeasured; no pipeline, no bus contention,
  no wait states, no busy-poll detection (time-model.md:108-120).
- Snapshots: state only, Postcard, restore in place into a machine of the same description; the JIT cache, probes,
  and host attachments stay out; restore flushes the JIT cache and `CODE` flags, re-applies breakpoints, and clears
  register-image kinds (snapshots.md:5-9,73-74,86-87,146-148). Snapshots don't cross simulator versions
  (snapshots.md:141).
- Determinism rules in models: no `HashMap` iteration, wall clock, threads, interior mutability
  (coding-guidelines.md "Determinism hygiene"); models hold only serializable data (determinism.md:93-96).

## Summary (most design-relevant facts)
1. A chained direct block transition costs 13 Ir, indirect 26 Ir, unchained via the Rust dispatcher 136 Ir; a region-internal edge saves 11-12 Ir.
2. A dynamic-address RAM load through the software page table costs about 9 Ir (entry load + low-byte compare); a baked constant-address load has no test.
3. An interpreted instruction costs about 225-235 Ir, about 26x the compiled code; compiled CPU code runs at 3.4-6.9 Ir per guest cycle (S1 5.28).
4. Compiling one block costs about 2.1 M Ir (Cranelift dominates, `opt_level=none`); break-even is 5,000-10,000 executions; each value live into a cold block adds about 23 k Ir.
5. An MMIO access to a model costs about 860-940 Ir all-in (adapter 32, trampoline about 180, routing about 580, model about 450); a block stop back to the machine costs about 2 k Ir; a timer interrupt costs about 34 k Ir all-in.
6. A slow call in the host convention taxes the hot path even when never taken (+20 %); `preserve_all` adapters avoid it; Cranelift has no `preserve_most` and the pinned register gave nothing.
7. Carrying guest state (even only the budget) in host registers across blocks cost +10 % on real firmware; the budget lives in the frame and blocks charge a translation-time constant at entry.
8. Pages are 4 KiB guest pages in two flat 8 MiB tables (load/store, flags in the low byte), with invalidation per page; code is never patched (chain cells), and code memory is freed only by whole-cache flushes.
9. Executable memory uses mprotect RW<->RX per install plus icache flush and membarrier, without `MAP_JIT`; macOS arm64 (16 KiB pages, W^X, `MAP_JIT` and entitlements) and Windows (no signals, VirtualProtect, other ABI) are only type-checked today.
10. One machine thread plus workers that only turn IR into code, with install at dispatch and lockstep for determinism; snapshots exclude and flush the JIT cache; every configuration must match `compile_first()` exactly.
