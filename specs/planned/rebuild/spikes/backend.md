# Spike: a hand-written x86-64 backend (`Backend::Native`) against Cranelift

Branch `study/rebuild-backend` (worktree `wt-rebuild-backend`), based on the E2 spike (690566231). Ir = callgrind
instructions, x86-64 Linux, gate profile (no LTO), main thread, production with the lockstep worker unless the row
says otherwise. Every figure is a difference of two run lengths (10 and 40 iterations; set-up and compile cancel).
Cranelift 0.136.3 with the engine's flags (`opt_level` none unless a column says otherwise, frame pointers, `tail`
blocks chained through cells). Scope by the human's change: x86-64 System V on Linux only; arm64 and Windows x64
are not built or measured.

Reproduction on the final commit: Cranelift s1 243 025, matmult 222 783, p1 6 388 719; native s1 230 600, matmult
217 225, p1 5 642 308 (within 0.06 % of the tables). Result files: `spikes/backend-results/` (profile reports per
column, wall-clock rounds, code sizes, coverage, fuzz, the scripts).

Selection: `SIM_BACKEND=native` (read once, like `SIM_E2`); `SIM_REGIONS=on|off` for the perf runner;
`SIM_CL_OPT=speed|speed_and_size` for Cranelift; `SIM_NATIVE_STATS`, `SIM_NATIVE_COUNT`, `SIM_DUMP_DIR` for
inspection runs only. The Cranelift column uses `SIM_E2=e2a` (baked int-only adapter), as the brief asks.

## What was built
`crates/sim-engine/src/lower/native/` (study code, lints relaxed), wired into the two compile sites of `jit.rs`
(main thread and worker): a single block goes native; a region (more than one member) and a block with an op the
backend doesn't support go to Cranelift. The output is a `Compiled` (bytes, no relocations), installed like
Cranelift's.

- **Contract, identical to the Cranelift blocks**: Cranelift's `tail` convention (frame in `rdi`, the unlinked stub's
  word in `rsi`, result in `rax`, `rbx`, `rbp`, `r12`-`r15` callee-saved, so native and Cranelift blocks chain into
  each other and the Cranelift entry stub calls native blocks); budget test and charge at entry; guest registers read
  and written in place in the register block (as the Cranelift lowering does: no caching across ops); the exit words;
  chaining by tail jump through the entry cells, direct and indirect (two-level table, odd and empty-chunk returns);
  page-table fast path with the edge check; all `Path`s of the plan: `Generic`, `Direct`, `Paged`, `Image` (kind
  byte, masked store), `Slow`, `Fault`; helper calls; `Fault`/`Stop`/refund exits; tail-less stop with `Resume` exits
  and their spill area and `interp::Resume` table (reusing `lower::stop::Track`); code-hook actions at every site
  (`BlockEntry`, `FastAccess`, `SlowCall`, `EarlyExit`, `Chained` with the linked-cell test) with their pinned cells.
- **Slow paths, E2d style**: the trampoline is called directly in System V through its frame slot (`call [rdi+off]`);
  only the caller-saved registers that hold live values (and `rdi`) are pushed and popped, in the cold path; the
  status the trampoline leaves in the frame is tested after the call (continue / fault / stop); the stack is aligned
  only at the call site. The answer kinds are those the engine's trampolines have today (continue, fault, stop with
  inert exit or `Resume`); the E2 kinds stall, posted and due don't exist in the legacy trampolines, so neither
  backend tests them.
- **Register allocator** (`alloc.rs`): linear scan over the op list without interval splitting (Poletto and
  Sarkar): each value has one location for its whole interval (register, stack slot, immediate, host flags, or a
  folded scaled index). Joins at `Label` after `BranchIf` (IT blocks, conditional execution) need no moves, because a
  location never changes; a value dying at op `p` frees its register for the defs of `p`. Spill: the interval ending
  last goes to a stack slot for its whole life. Registers: `rax`, `rcx`, `rdx` scratch; `rdi` frame, `r11` register
  block (reloaded after every call); allocatable `rsi`, `r8`-`r10` (caller-saved, preferred), then `rbx`, `r12`-`r15`
  (pushed in the prologue only when used). The page-table pointer is a pseudo-value live to the last generic access.
- **Selection** (`sel.rs`, `mem.rs`): values kept zero-extended in 64-bit registers; narrow types computed in 32
  bits and masked; immediates folded; compare fused into the next `BranchIf`/`Select`/terminator branch (cmp + jcc /
  cmov); carry arithmetic on x86 flags (`adc`/`sbb`, `setc`/`seto`, `bt` for a variable carry in); `lea` for adds and
  for `x << k` (k 1..3) feeding an add; division with all `DivByZero` kinds and the `MIN / -1` wrap; `lzcnt` when the
  host has it (as Cranelift's native ISA flags), else `bsr`.
- **Encoder** (`enc.rs`): my own, two sections (hot, cold laid out after), rel32 labels, no branch relaxation.

### Size (lines; code = without blank and comment lines)
| Part | File | Lines | Code |
|---|---|---:|---:|
| encoder (with a 15-line unit test) | `enc.rs` | 551 | 501 |
| register allocator (with compare fusion and scaled-index folding) | `alloc.rs` | 220 | 179 |
| selection, pure ops | `sel.rs` | 687 | 651 |
| selection, memory, helpers, slow-call sites | `mem.rs` | 483 | 433 |
| glue: prologue, exits, chaining, stops, hooks, checks, study counters | `mod.rs` | 836 | 727 |
| **native total** | | **2 777** | **2 491** |
| engine wiring (`jit.rs`, `runtime/code.rs`, `lower/mod.rs`) | | about 60 | |
| reused, not counted: `stop::Track` (resume carry), `info`, the plan | | | |
| legacy Cranelift lowering, non-test (`adapters arith chain info mem mod region stop`) | `lower/` | 2 510 | 2 001 |

The legacy figure includes regions (about 160 code lines) and the formula path (about 150), which native lacks;
native includes its encoder and allocator, which Cranelift brings itself.

IR ops covered: every `Op` and terminator; every `BinOp` at `I32`/`I64` (and the ALU, shift, rotate, compare and
carry ops at all widths), every `UnOp` (`BitReverse` at `I32` only, added after the measurements; it touches no
perf row); `MulHi` only at `I32`/`I64` (signed-unsigned at `I32`),
division only at `I32`/`I64` with `DivOverflow::Wrap`, the saturating ops only at `I32`; every memory `Path` except
the image formula (`KIND_FORMULA`/`KIND_PLACED`). Fallback census:
- perf workloads (s1, s5 x5, p1, s2, s4, regions off): **0 fallback blocks**;
- 44 board test images in two modes (the oracle run): 4 644 native, 18 fallback, all `image formula`;
- engine jit tests: 13 274 native, 79 fallback (synthetic blocks: `mulhi width` 23, `div width/semantics` 25,
  `bitreverse` 13, `saturating width` 11, `image formula` 5, `sat width` 2);
- L1 vectors: 14 310 native, 0 fallback (before `BitReverse`: 26 `bitreverse`);
- Zephyr images: before `BitReverse` 7 fallback blocks each, all `bitreverse` (RBIT); after it 0 (helloworld 578, arch.arm.interrupt 1 207, kernel.fpu_sharing 1 383, arch.arm.swap.common 1 042 native blocks); Cube images: none.

## Correctness
- Engine tests under native: lib 297/299 (the two failures, `prof1_12` and `prof1_13`, read Cranelift's CLIF log,
  which native code doesn't produce), jit 150/150, props 2/2.
- L1 vectors replayed through native (`crates/sim-harness/tests/l1_jit.rs`): 8/8 tests.
- The differential fuzzers (random IR programs with pressure, labels, helpers that fault or request a stop, MMIO;
  raw op edits; addresses at region and page edges) at 30 000 cases each instead of 400: `diff::jit_matches_the_evaluator`,
  `fuzz::accepted_raw_sequences_match_the_evaluator`, `fuzz::generated_code_stays_in_guest_memory` pass. Bugs they and
  the jit tests found, all fixed: (1) `I1` signed compares (an `I1` is 0 or -1 in the signed order; found by the jit
  test `comparisons_differ_in_signed_and_unsigned_order` at 400 cases); (2) a signed halfword load into an `I16`
  value was left sign-extended to 32 bits (found only at 30 000 cases). `chain::fuzz_programs` fails at 30 000 cases
  with the same minimal case under Cranelift ("instruction at 0x2000fff8 costs 256 cycles"): a pre-existing defect of
  the harness or engine, not of either backend (backlog).
- Engine oracle across backends: a new test `crates/sim-board-stm32u585/tests/backend_oracle.rs` writes, for every
  board test image (44, among them s1-coremark, s5 x4, p1, s2, s4) under compile-first and production with regions
  off, the full observation of `modes_common` (exits, time, CPU cycles, machine counters, semihosting output, core
  registers, all of SRAM, blocks entered, helper calls). Cranelift and native files are byte-identical (88 runs),
  with 4 644 native blocks (code hooks native, so the counting recorder doesn't push blocks to Cranelift).
- Gate statement 3 parts under native: CoreMark's own validation and all 19 Embench kernels' `verify_benchmark`
  on the CPU-only machine pass (20/20); the 13 L4 corpus cases (Zephyr console, Cube pins and clock, CMSIS
  CoreValidation x4) pass (13/13). These run production with regions on: singles native, regions Cranelift.
- Not covered: a native backend has no verifier like the one the Cranelift fuzz test runs on every lowered
  function; L1 vectors test one instruction per block, so multi-instruction allocation is covered only by the
  engine tests, the fuzzers, the oracle and the firmware.

## Fairness notes
- Mechanisms that aren't backend-specific are the same in both columns: the legacy trampoline (routing in the
  trampoline, 36 Ir in E2 section 4) is called by both; the E2 handler-direct call isn't built for either. Shared
  cold exit blocks exist in both: the Cranelift lowering already keys its exit blocks by (word, refund), and native
  does the same. The Cranelift column bakes the adapter address (E2a); native calls through the trampoline's frame
  slot (`call [rdi + off]`): one instruction where a baked address is two (`movabs`, `call`).
- Position independence: native code holds no relocation; tables, cells and record addresses are `movabs`
  immediates, calls go through the frame (`call [rdi + off]`), branches are relative inside the function. E2d's 15 Ir
  call site used `movabs rax, handler; call rax` (an absolute address in a register, not rel32), so its figure needs
  no re-measurement.
- Compare-and-branch fusion is no differentiator: Cranelift fuses `icmp` with `brif` and `select` too (the dumps show
  `test`/`cmp` + `jcc` in both), so no gain is attributed to it.

## 1. Ir per guest cycle, compute rows (40 000 guest cycles per iteration)
Native "first" is the backend before the one round of fixes (section 6); "native" is the final one.

| Row | Cranelift, regions off | native first | **native** | delta | Cranelift `speed`, off | Cranelift, regions on | Cranelift `speed`, on | native singles + Cranelift regions |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| s1_coremark | 243 162 (6.08) | 245 602 | **230 504 (5.76)** | **-5.2 %** | 248 964 | 211 085 (5.28) | 212 512 | 202 876 (5.07) |
| s5_crc32 | 196 181 (4.90) | 196 158 | **190 242 (4.76)** | **-3.0 %** | 203 567 | 137 065 (3.43) | 134 121 | 137 045 |
| s5_matmult_int | 222 783 (5.57) | 239 505 | **217 225 (5.43)** | **-2.5 %** | 242 166 | 182 649 (4.57) | 185 707 | 182 588 |
| s5_huffbench | 261 349 (6.53) | 260 714 | **245 584 (6.14)** | **-6.0 %** | 259 227 | 212 479 (5.31) | 209 914 | 212 179 |
| s5_nbody (FP as helpers in both; not compared) | 282 508 | 289 155 | 275 556 | -2.5 % | - | 275 690 | - | 265 986 |

- Generated code alone (the `jit_guest` bucket): s1 237 005 to 224 526 (-5.3 %), crc32 189 624 to 183 689 (-3.1 %),
  matmult 215 371 to 209 810 (-2.6 %), huffbench 248 657 to 232 909 (-6.3 %). Everything else is the same function
  code in both runs.
- Native coverage of the executed cycles on these rows with regions off: 100 % of the compiled blocks (no fallback);
  the blend column is native singles plus Cranelift regions.
- `speed_and_size` (regions off) equals `speed` within 0.01 % on every row: s1 249 031, crc32 203 572, matmult
  242 158, huffbench 259 214.

## 2. Block transitions (dispatch micro rows, toy ISA, Ir per transition)
| Row | Cranelift | native |
|---|---:|---:|
| dispatch/direct_flash | 13.0 | 11.0 |
| dispatch/indirect_flash | 26.0 | 24.0 |

The 2 Ir: the budget test and charge as `cmp [rdi+B], n; jl; sub [rdi+B], total` (or `sub; jl` when the last
instruction costs 1 cycle, the exit adds it back) against Cranelift's load, compare, add, store; and no
`mov rsp, rbp` before the tail jump.

## 3. Slow paths in the engine (regions off)
| Row (Ir/iter) | Cranelift E2a (asm adapter) | Cranelift E2b (trampoline called directly) | Cranelift `speed` (E2a) | native (E2d sites) |
|---|---:|---:|---:|---:|
| p1_uart_tx | 6 388 719 | 5 962 380 (-6.7 %) | 6 415 377 | **5 642 304 (-11.7 %)** |
| s2_const_mmio (49 656 MMIO accesses) | 44 329 033 | 43 440 893 (-2.0 %) | 44 362 132 | **43 380 183 (-2.1 %)** |
| s1_coremark (tax of the variant) | 243 162 | 271 566 (+11.7 %) | | 230 504 |
| s5_matmult_int (tax of the variant) | 222 783 | 270 882 (+21.6 %) | | 217 225 |

- s2 per MMIO access: native saves 19.1 Ir against E2a and 1.2 Ir against E2b. The trampoline (legacy routing,
  36 Ir in E2 section 4) stays in all three columns; the handler-direct call of E2 isn't built in the engine for
  either backend.
- Where p1 saves: the adapter (bucket `other`, 777 k to 191 k, -586 k) and generated code (-160 k); the trampoline
  and handlers are unchanged. In s2 native's generated code is +88 k (the pushes and pops of live registers are
  generated code now), the adapter -1.04 M.
- E2b gets most of the MMIO gain with stock Cranelift but taxes every compute row (callee-saved registers saved in
  the prologue of every block); native gets it without the tax.

## 4. Compile cost per block (S4 start-up, compile-first, main thread, 149 blocks per start-up)
| Part, Ir per block | Cranelift `none` | Cranelift `speed` | native |
|---|---:|---:|---:|
| front end (`sim_isa_thumb::translate`) | 19 k | | 17 k |
| passes (`optimize_reading`) | 8.7 k | | 8.7 k |
| plan (`plan_with`) | 11.5 k | | 11.5 k |
| backend: lowering to CLIF | 123 k | | - |
| backend: `Context::compile` (regalloc2 482 k of it) | 949 k | | - |
| backend: native (allocator 16.7 k, selection and encoding 42.5 k) | - | | 59.2 k |
| install (`install_compiled`) | 9.9 k | | 10.6 k |
| **whole start-up per block (`s4_startup.compile`)** | **1.167 M (173.9 M)** | **1.595 M (237.6 M)** | **158 k (23.6 M)** |

- The backend alone: 1.07 M against 59 k, 18x; the whole translation 7.4x; with native, the backend is 37 % of a
  translation and the front end, passes, plan and install are the rest.
- S4 is synchronous compile on the execution thread; code after an invalidation is compiled the same way (the same
  per-block figure applies). Lockstep's fixed virtual latency hides compile speed on the production rows: their
  main-thread figures don't move with compile cost.
- Shortened variants: the engine interprets them because a Cranelift compile costs about 27 times an interpreter
  program build (about 40 k Ir); a native compile plus install is about 70 k, 1.75 times a build. Not built or
  measured as a configuration.
- The native allocator isn't tuned (it sorts its free lists at every def); no attempt was made.

## 5. Code size (bytes per guest instruction, all compiled functions of a run, regions off)
| Row | Cranelift | native |
|---|---:|---:|
| s1_coremark (680 functions) | 69.3 | 63.0 |
| s5_crc32 | 78.1 | 71.5 |
| s5_matmult_int | 140.2 | 125.3 |
| s5_huffbench | 111.8 | 100.8 |
| p1_uart_tx | 104.7 | 97.4 |
| s2_const_mmio | 114.1 | 99.5 |

Native uses rel32 for every branch (no relaxation) and full `movabs` for constants, so its figure has room; most
bytes in both are the cold slow paths and exits.

## 6. The one round of fixes (native first to native final)
From the disassembly of the matmult inner block (`0x08000670`, both backends dumped with `SIM_DUMP_DIR`): a
16-byte alignment pad on the hot prologue (`sub/add rsp, 8`), carry arithmetic computed through `rax` and moved,
`shl` + `add` where Cranelift uses `lea`, and `add r, 0`. Fixed once: alignment only at call sites (cold), `lea` for
adds and scaled-index adds, `+0` skipped, carry arithmetic in its destination and flag-less carry as a plain add.
Result in table 1 (matmult +7.5 % to -2.5 %). After the fixes the matmult inner block has the same hot path in both
backends (60 instructions); its differences cancel: native saves 2 in the budget and 1 in the epilogue, loses 2 for
`push/pop rbx` (the page-table pointer occupies one of its four caller-saved registers) and 2 for `setcc` into a
scratch register plus `movzx` where Cranelift sets the byte register it stores.

## 7. Wall clock (gate profile, interleaved A/B, 7 rounds, ms, median)
Steady state: the time of N2 iterations minus N1 iterations of the perf runner (production, lockstep, regions
off), so start-up, warm-up and compilation cancel. End to end: one run of N iterations, compile included. The host
was not otherwise idle (other workspaces), so single rounds scatter by 10-40 %; the medians are the figures.

| Row | steady state: Cranelift | native | delta | end to end: Cranelift | native | delta |
|---|---:|---:|---:|---:|---:|---:|
| s1_coremark (20 000 iterations; end to end 6 000) | 1 069 | 921 | -14 % | 1 007 | 660 | -34 % |
| s5_crc32 | 599 | 593 | -1 % | 182 | 186 | +2 % |
| s5_matmult_int | 687 | 734 | **+7 %** | 236 | 221 | -6 % |
| s5_huffbench | 456 | 419 | -8 % | - | - | |
| p1_uart_tx (600 iterations; end to end 400) | 266 | 233 | -12 % | 581 | 522 | -10 % |
| s2_const_mmio (80 iterations; end to end 60) | 264 | 247 | -6 % | 910 | 903 | -1 % |

Wall clock follows Ir except on matmult, where native retires 2.5 % fewer instructions and runs 7 % longer; not
investigated (no hardware counters were read; candidates are the byte `setcc`/`movzx` pairs and the 8-bit compares
on `cl` in the page walk). End to end, CoreMark's 1 264 translations dominate: the compile cost is visible in wall
time even with the worker (an inference: lockstep installs each job at a fixed guest time, so the execution thread
waits whenever the worker is slower).
Raw rounds: `backend-results/wall.tsv`, `wall2.tsv`.

## Where native wins or loses, and what it would take for Cranelift (the fork question)
(a) achievable in the IR or the engine with stock Cranelift (counts for both); (b) achievable inside Cranelift,
named; (c) only with an own backend. Ir from the measurements above; per-site figures from the dumped blocks.

| Difference | Where | Ir | Class |
|---|---|---:|---|
| budget test and charge on memory (`cmp`/`sub [mem], imm`, refund in the exit) | every block entry | 2 per entry (dispatch rows) | (b) ISA lowering (ISLE; the dumped Cranelift blocks show these shapes are not matched today): fold a load into `cmp mem, imm` when the load has a second use, and read-modify-write `sub [mem], imm` for `store(iadd(load))`; partly (a): the lowering could emit `isub` first and branch on its sign, saving one |
| no `mov rsp, rbp` before a tail jump or return of a frameless body | every block exit | about 1 per exit (in the 2 above) | (b) ABI code (x64 epilogue with forced frame pointers and `return_call`) |
| the slow-call adapter (E2a's 20 Ir) without E2b's hot-path tax | every slow call; the tax on every block | p1 -746 k/iter, s2 -19 Ir per MMIO access; E2b tax +11.7 % to +21.6 % | (b) ABI plus regalloc2: a convention that clobbers everything but places the saves at the call (cold block) instead of the prologue (shrink-wrapping), or a call convention "preserves exactly this set" chosen per call; E2's fixed `preserve_all` return value (surprise 1 of E2) is the smaller form of it |
| compile cost per block (1.07 M to 59 k backend) | every translation | S4 173.9 M to 23.6 M | (c) in this size: regalloc2 alone is 482 k per block; a Cranelift fast path (single-pass allocator, no VCode) is a backend of its own inside Cranelift (Winch is Wasmtime's for this reason) |
| compare fusion through host flags (N/Z as words, C/V as `I1`) | conditions | no difference: Cranelift fuses `icmp` + `brif`/`select` too | neither |
| `lea` folding | address arithmetic | Cranelift has it; native needed the fix | neither |
| `push/pop rbx` under pressure | blocks with more than 4 live values | native loses 2 per such block | native could pin the table elsewhere or allocate `rcx`/`rdx`; Cranelift avoids it because the adapters preserve everything |
| `setcc` + `movzx` before a byte store | flag writes | native loses 1 per flag | native peephole |

What the rows' remaining compute gain (s1 -5.3 %, huffbench -6.3 % of generated code) is made of wasn't split per
instruction: the profiles have no per-instruction counts of generated code (`--dump-instr` isn't on in
`./x profile`). The block-entry and exit savings (2 to 3 Ir per transition) account for a share proportional to the
transitions; the rest is fewer register copies (regalloc2's moves around `uextend` and the `lea esi, [rcx]` copies
visible in the dump), most likely class (b), ISLE peepholes and regalloc2's move coalescing; not verified per
instruction.

`opt_level = speed`: worse than `none` on three of four compute rows with regions off (+2.4 % s1, +3.8 % crc32, +8.7 %
matmult, -0.8 % huffbench), mixed with regions on (+0.7 %, -2.1 %, +1.7 %, -1.2 %), no change on MMIO (+0.4 %,
+0.1 %), and +37 % compile (1.595 M per block). It counts for the Cranelift side and doesn't change the comparison.

## Parity table (x86-64 Linux)
| Item | Cranelift today | native | Note |
|---|---|---|---|
| Windows x64 call sites (shadow space, `rsi`/`rdi` callee-saved, `xmm6`-`xmm15`) | Cranelift's `WindowsFastcall` | not built (out of scope) | native pins the frame in `rdi`, callee-saved on Windows: another register assignment |
| stack probes | inline probes for frames over a page | none: frames are a few slots | a block with a frame over a page would need a probe or a fallback |
| unwind info (CFI, SEH) | not registered (blocks installed as raw bytes) | none | parity |
| perf map, jitdump | none | none | parity |
| verifier in the fuzz test | yes | none | test burden, below |
| code hooks (profiler sites) | yes | yes | |
| regions | yes | no (Cranelift) | |
| executable memory, per-block freeing, breakpoints (one-instruction blocks), snapshots, lockstep, chain cells | engine | engine | credited to neither |

## What a complete backend needs beyond the spike (x86-64), estimates
| Item | Lines (product) | Why |
|---|---:|---|
| the missing op widths and semantics (`MulHi` 8/16, signed-unsigned 64, `Div` 8/16 and `Saturate`, saturating ops 8/16, `BitReverse`) | 150 | straightforward sequences, each needs its fuzz |
| image formula path (`KIND_FORMULA`, `KIND_PLACED`, 64-bit `udiv`/`urem` on the run times) | 150 | the Cranelift version is 150 lines |
| regions (members, internal edges, guarded returns, budget per head) | 250 | the Cranelift lowering keeps no guest values across members either, so the allocator stays per member; edges are jumps |
| regions with allocation across members (values in registers across a loop) | 800-1 200 | liveness over a CFG with back edges, edge moves (parallel moves), spill decisions per loop; not built by Cranelift's lowering today either |
| FP natively | SSE selection 600-900, xmm allocation 150 | Arm FP semantics (FPSCR cumulative flags, default NaN, flush-to-zero, rounding modes) are the same code for both backends, 1 500-2 500 lines either way; native adds selection and allocation, Cranelift adds CLIF ops |
| allocator and selection quality (pin the table, `setcc` into byte registers, rel8 branches) | 200 | the losses listed above |
| tests to 100 % region coverage | 2 000-3 000 test lines | each encoding form, each location case of each op (register, slot, immediate, aliasing with the destination), each path; the fuzzers don't count for coverage |
| arm64 (not built, by scope) | encoder 500-700, selection 1 500-1 800 | fixed 32-bit encodings, logical-immediate encoding, `movz/movk` for baked addresses (up to 4 instructions where x86 has one `movabs`), `b.cond` range of 1 MB (the cold section is in range), `x18` reserved, `v8`-`v15` low halves preserved; three-address and NZCV map well onto Thumb; same allocator with other register sets |
| Windows x64 (not built, by scope) | 200-400 | call-site shadow space, argument registers, other pinned registers, `xmm6`-`xmm15` |

Total for x86-64 System V at product quality: about 2.5 k built plus 1.0-1.6 k (without cross-member allocation
and FP), plus 2-3 k test lines; against the legacy lowering's 2.0 k code lines on top of Cranelift.

## Not measured, and why
- Per-instruction attribution of the generated code over a whole row: `./x profile` runs callgrind without
  `--dump-instr`; only two blocks were compared by hand.
- Ir per guest cycle split into native-only and blend on the compute rows with regions off: there is no blend there
  (no fallback); with regions on, the blend column is the figure. Native's share of executed cycles on corpus images
  (`SIM_NATIVE_COUNT`, compile-first, regions off): Cube GPIO_IOToggle, Templates_LL, RCC_ClockConfig, CRYP_AES_GCM
  99.98-100 %; Zephyr `kernel.fpu_sharing.generic.arm` 100 %; the other Zephyr images spend almost all their CPU
  cycles idle (WFI), so their share isn't meaningful; with `BitReverse` they have no fallback block (before it: 7 each, all `BitReverse`).
- An IT-heavy row of its own: none of the perf workloads is one; joins cost nothing by construction (single
  location per value), and the fuzzers cover labels at random.
- arm64 and Windows x64: out of scope by the human's change.
- Release (fat LTO) builds and `./x bench`: not run, to keep `target/` small.
- The E2 handler-direct call in the engine: not built for either backend; the trampoline stays in both columns.

## Surprises
1. After one round of obvious fixes, a 2.5 k-line backend generates code 2.5-6 % faster than Cranelift `none` on
   every compute row and compiles a block 18 times cheaper; before the round it was 7.5 % slower on matmult.
2. Cranelift `opt_level = speed` makes the generated code slower on three of four compute rows with regions off
   (matmult +8.7 %).
3. `chain::fuzz_programs` fails at 30 000 cases under both backends (backlog).
4. The fuzzers at their default 400 cases didn't find the signed-halfword bug; 30 000 did.
5. With code hooks native, the counting recorder no longer forces blocks to Cranelift; before that, the oracle run
   compared Cranelift with itself for 97 % of the blocks.

## Follow-up: regions and matmult
Commit 82ec68799 on `study/rebuild-backend`. `SIM_BACKEND=native` now compiles loop regions natively too
(`SIM_NATIVE_REGIONS=off` gives back the blend). Result files: `spikes/backend-results/followup/`.

### What was built
`lower/native/region.rs`, with the contract of `lower/region.rs`: one function and one frame (the union of the
members' callee-saved registers, the largest member's slots), `r11` loaded once and after each slow call; each member
allocated on its own, with no allocation across members; at each head the `MemberEntry` site, the budget check and
charge in the frame (its `Budget` exit names the member), and the page-table pointer reloaded into that member's
location; internal edges as `Chained` sites plus a jump; a guarded return as a compare with the site's PC; exits
shared by (word, refund) across members. Lines: region.rs 204 code lines (about 160 for regions, 25 for the fix
round), mod.rs/sel.rs about 80 (refactor of the prologue, stats, toggles), jit.rs 30 (wiring, two callgrind anchors).

### Correctness (final code, native regions on)
- Engine lib tests 297/299 (the same two CLIF-reading tests, `prof1_12`/`prof1_13`); the hybrid region tests ran 93
  native regions. jit tests 151/151, L1 vectors 8/8.
- A new study fuzzer, `chain::fuzz_programs_regions`: random toy programs under lockstep background compilation
  with regions on, compared with the interpreter. A host error must be the same error in both runs; this lets the case
  of the known `fuzz_programs` defect (the 256-cycle cost) through without hiding it. At 30 000 cases it passes on
  both backends, with 7 911 native regions compiled. `diff::jit_matches_the_evaluator` and the two `fuzz::` tests pass
  at 30 000 cases under native.
- Cross-backend oracle with `SIM_ORACLE_REGIONS=on`, which runs production with regions: the Cranelift and native
  files are byte-identical over 88 runs. The run compiled 127 native regions, and 1 region fell back (image formula).

### Ir per iteration, main thread, regions on
| Row | Cranelift regions | native regions, first | **native regions, after fix** | delta | blend (native singles + Cranelift regions, section 1) |
|---|---:|---:|---:|---:|---:|
| s1_coremark | 210 942 | 206 669 | **198 134** | **-6.1 %** | 202 876 |
| s5_crc32 | 137 060 | 137 028 | **132 582** | **-3.3 %** | 137 045 |
| s5_matmult_int | 182 648 | 184 753 | **173 699** | **-4.9 %** | 182 588 |
| s5_huffbench | 212 471 | 211 130 | **199 865** | **-5.9 %** | 212 179 |
| p1_uart_tx | 6 095 802 | 5 455 937 | **5 429 305** | **-10.9 %** | - |
| s2_const_mmio | 44 224 222 | 43 319 517 | **43 302 977** | **-2.1 %** | - |

Native singles with regions off, after the fix: s1 225 189, crc32 187 276, matmult 209 554, huffbench 238 157 (the
byte-flag fix alone takes 2.3-3.5 % off the section 1 figures).

### Compile cost per job (worker thread, inclusive Ir of the job's anchor, 10 iterations)
| Row | regions | Cranelift per region | native per region | Cranelift per single | native per single |
|---|---:|---:|---:|---:|---:|
| s1_coremark | 58 | 1.544 M | 82 k | 1.519 M | 81 k |
| s5_matmult_int | 6 | 1.770 M | 84 k | 1.629 M | 74 k |
| s5_huffbench | 30 | 2.242 M | 109 k | 1.271 M | 60 k |
| s5_crc32 | 2 | 2.230 M | 113 k | 0.661 M | 33 k |

A region costs native 14-21 times less than Cranelift, the same ratio as a single block.

### The gap before the fix, and its class
Before the fix, native regions fell short of Cranelift regions on s1 and matmult. They were 1.2 % worse on matmult and
1.9 % worse than the blend on s1. I compared the dumped code of the hottest region, matmult `0x08000670` (a
self-loop), on both backends. Per iteration, native had about 3 Ir more:
1. **Edges (native lowering):** the back edge was `jne` to a `jmp head`, two jumps. Fixed: an internal edge without
   `Chained` actions is now the conditional branch itself.
2. **Missed fold (selection):** `setcc` + `movzx` for each flag that is only stored as a byte, twice per block (in
   singles too). Fixed: an `I1` used only by byte `SetReg`s, with no memory op or helper between its def and its last
   use, takes no zero-extension, and a carry or overflow flag goes straight into its own register.
3. **Allocation across members (not fixed, by the brief's rule):** each member head reloads the page-table pointer.
   Cranelift keeps it in a register across the loop. The budget is a memory read-modify-write at each head, where
   Cranelift keeps it in a register. That is equal in Ir and costs one lost macro-fusion per head (below).

After the fix, native regions beat Cranelift regions on every row (table above).

### Question 2: matmult wall clock
Hardware counters (`perf stat`, user space, steady state = 21 000 minus 1 000 iterations, median of 3 interleaved
rounds, regions off; `pstat-pre.tsv`, `pstat-post.tsv`):

| per iteration | Cranelift | native before the fix | native after the fix |
|---|---:|---:|---:|
| cycles | 43 295 (42 480 in the post run) | 43 408 (+0.3 %) | 44 693 (+5.2 %) |
| instructions | 222 513 | 216 866 | 209 221 |
| macro-fused pairs retired | 17 737 | 14 020 | 14 043 |
| backend-stall dispatch slots | 38 522 | 39 639 | 54 847 |
| SMT-contention slots | 459 | 2 322 | 704 |
| STLF hits / STLF failures | 4 751 / 2 506 | 5 211 / 2 391 | 5 059 / 2 457 |
| op-cache accesses / misses, branch misses | 25 123 / 355, 15 | 21 254 / 340, 15 | 21 294 / 318, 15 |

- **Cause of the 7 % wall-clock gap:** the cycles don't show it. Before the fix, native ran in the same cycles as
  Cranelift (+0.3 %), with 2.5 % fewer instructions, and the same branch misses, front-end stalls, op-cache misses and
  store-to-load forwarding. The 7 % came from the shared host: in that native run, the SMT-contention slots were 5
  times Cranelift's.
- **Why fewer instructions don't give fewer cycles:** native loses one macro-fusion per block entry, about 3 700 per
  iteration, one per block. `cmp qword [rdi+B], imm; jl` (displacement plus immediate) doesn't fuse on Zen 4, and
  Cranelift's `cmp rax, imm; jl` does. Native's instructions are wider, so the gain in instructions doesn't reach the
  cycles. The loop is bound by the backend, at about 5 IPC.
- **Candidates:** the 8-bit compares on `cl` in the page walk are in both backends' code (`cmp r8b, 1` in Cranelift),
  so they explain no difference. Alignment: both start functions at 16 bytes, and the op-cache and I-cache misses are
  the same. The `setcc`/`movzx` pairs: removing them (the fix round) cut 3.5 % of instructions, but in the first
  measurement it **raised** cycles by 5 % and backend stalls by 40 %. A likely explanation is a merge dependency of
  `setcc bl` on the full `rbx`, which a load wrote, but I have not verified it. Cranelift writes the same byte forms
  without the stall, so the exact chain isn't settled. I built a toggle that isolates the two peepholes
  (`SIM_NATIVE_BYTEFIX`: 0 off, 1 compares, 2 carry/overflow, 3 both). Its run (`pvar-matmult.tsv`) ran at load
  average 46: every variant and Cranelift came out at 72-74 k cycles, within noise, so it decides nothing.
- **Not done, because I ran out of time:** the variant run on a quiet host, and the interleaved wall-clock rerun on
  matmult and CoreMark (`wall3.sh` is ready: Cranelift, pre-fix native in `target/spike/mpr-pre`, post-fix native).
  Until it runs, the byte-flag fix is an Ir gain whose cycle effect is open. Possibly it costs cycles; if so, keep the
  compare half or bring back the zero-extension, as the toggle decides. The fix for the fusion is a budget test in a
  register, as Cranelift does it: one more instruction, one fused pair. It isn't built.
