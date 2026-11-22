# Spike: a copy-and-patch backend (`Backend::Stencil`) against the native one

Branch `study/rebuild-cnp` (worktree `wt-rebuild-cnp`), based on `study/rebuild-backend` 82ec68799; final commit
077c3ed57 (fix round). Ir = callgrind instructions, x86-64 Linux, gate profile (no LTO), main thread, production with
the lockstep worker, Ir per iteration as the difference of 10 and 40 iterations (`./x profile`). Both columns come
from the same binary of this branch (`SIM_BACKEND=native` or `SIM_BACKEND=stencil`, `SIM_E2=e2a`), so the frame
change of this spike is in both. Result files: `spikes/stencil-results/`.

Short answer: copy and patch, built from Rust stencils, generates code 26-60 % slower than native on the compute
rows (6 % and 1.4 % on the two MMIO rows), and compiles a block no faster (backend 55.6 k Ir against 56.8 k).
Copy and patch has no compile-speed edge to win here. Native already has no regalloc2 or VCode, and
copying a stencil and patching its holes costs about as much as encoding the instructions directly.

## What was built
`crates/sim-engine/build.rs`, `crates/sim-engine/stencils/` (generator, extraction) and
`crates/sim-engine/src/lower/stencil/` (backend), wired into the two compile sites of `jit.rs` before native: a
block the stencil backend refuses goes to native, and from there to Cranelift. Selection: `SIM_BACKEND=stencil`;
`SIM_STENCIL_REGIONS=off` sends regions to native; `SIM_STENCIL_STATS=1` prints each block and fallback;
`SIM_DUMP_DIR` dumps code.

### Feasibility in stable Rust (brief item 1)
It works on stable Rust 1.99 without clang and without unstable features:
- A stencil is `#[unsafe(no_mangle)] pub unsafe extern "sysv64" fn sNNN(f, s, a, b, c, d) -> u64`, ending in a
  call of `extern "sysv64" { fn NEXT(..) -> u64; }` in tail position. LLVM's sibling-call optimization turns it into
  `jmp NEXT` (`R_X86_64_PLT32`). The extractor strips a final `jmp NEXT` (60 244 of 64 067 stencils), and an
  interior one becomes a rel32 to the next stencil. A branch to a label is a tail call of `TARGET`; LLVM emits
  it as a conditional tail call (`jl TARGET`), and the probe showed this directly.
- Holes: the addresses of `extern "C" { static H0..H7: u8 }` for 32-bit immediates and frame or slot offsets
  (`R_X86_64_32` and `R_X86_64_32S`, the patcher checks the range and refuses on overflow), and the values of
  `static P0..P5: u64` for 64-bit constants. These are read rip-relative (`R_X86_64_PC32`) from a constant pool
  after the block's cold section.
- rustc flags: `--emit=obj --crate-type=lib --target x86_64-unknown-linux-gnu -C opt-level=3 -C panic=abort
  -C relocation-model=static -C code-model=small -C target-feature=+lzcnt -C debuginfo=0
  -C force-unwind-tables=no`, `#![no_std]`, and a `#[panic_handler]` that loops. There are no stack probes:
  `__rust_probestack` would show as an unknown symbol, and none did.
- Stable Rust guarantees no tail call. The extractor makes it a checked property: a stencil whose continuation
  isn't a jump keeps a `call` relocation, which is refused. Rust has no `preserve_none` and no `ghccc`, so the
  convention is System V with six argument registers.
- Two traps found and fixed. (1) LLVM takes the address of a static as nonzero. A carry-in hole of 0 made
  `x - x - H` fold to borrow = 1, and a jit test found it. Fix: an immediate hole is read as
  `(&H as usize as u32 as u64)`; the truncation hides the nonzero fact, and division divisors and saturation
  widths also go through an empty `asm!` barrier. (2) LLVM selected between the addresses of two pool holes; the
  extractor refused the absolute relocation. Fix: both values are read (volatile) before the select.
- No `unsafe` outside sim-engine is needed: the stencil source is a separate crate compiled by the build script,
  and only `include_bytes!` of the blob reaches the engine. The generated crate itself is all `unsafe` (raw frame
  pointers). It sits outside every lint and coverage run.
- A clang route (C stencils with `musttail` and `preserve_none`, as CPython uses) would give about 12 carriers
  instead of 4. It would add a pinned LLVM/clang to the image and its licenses (gate statement 10). It also
  gives no evidence on the human's idea of reusing compiled Rust framework code. This spike does reuse Rust code:
  the stencils of rare ops are `sim_ir::semantics` itself, included into the stencil crate. Not built.

### Value model and calling convention (brief item 2)
- Registers: `rdi` frame, `rsi` register block, and four carriers `a`-`d` = `rdx`, `rcx`, `r8`, `r9`: the six System
  V argument registers. Values live in carriers or in frame slots (`Frame::cnp`, 63 slots and 8 helper arguments,
  at `rdi + 144 + 8k`). Constants are immediate holes. Inside a stencil LLVM uses `rax`, `r10`, `r11` freely and
  saves any callee-saved register it touches itself, so a block's prologue pushes only `rbp`.
- The allocation is native's linear scan (no splitting), onto 4 carriers instead of 9 registers. Host registers
  can't be holes, so the stencil library has one variant per operand location. There are 6 operand shapes (A-D,
  slot, immediate), 5 destination shapes, and 11 address shapes (6, plus a carrier or slot base with an immediate
  offset: address + load/store fusion).
- Flags don't survive a stencil boundary. Native's compare + branch fusion became a compare-and-branch family
  (`brcmp`, 1 800 stencils): a compare whose only use is the next `BranchIf` or the terminator `Branch` is folded
  into it. Compare + `Select` isn't fused, because the family would need 6^4 x 5 shapes per op.
- An op lowered as several stencils (add or subtract with carry and overflow, three stencils that each recompute
  the sum) keeps its operands live past itself. Native computes all three in one `add`/`seto`/`setc`.

Stencil library (final commit; generated source 16.5 MB, object 14.5 MB, blob 2.94 MB embedded in sim-engine,
of it 1.71 MB code; one rustc compile of 219-246 s with one codegen unit, on a loaded host; 1.2 s per 1 000
stencils):

| Family | Dimensions | Stencils | Code bytes |
|---|---|---:|---:|
| bin | 36 ops (rare ones at I32/I64 only) x 5 widths x a 6 x b 6 x d 5 | 16 740 | 550 350 |
| carry | add/sub x {res, carry, overflow} x I8-I64 x a 6 x b 6 x cin 6 x d 5 | 25 920 | 622 781 |
| cmp | 10 x 5 widths x 6 x 6 x 5 | 9 000 | 144 852 |
| brcmp (fused compare and branch) | 10 x 5 x 6 x 6 | 1 800 | 25 872 |
| shimm (fix round: shift or rotate by constant) | 4 x 32 amounts x a 5 x d 5 | 3 200 | 24 645 |
| un | 10 ops x from x to x 6 x 5 (valid pairs) | 1 890 | 49 540 |
| select | 2 widths x c 5 x t 6 x f 6 x d 5 | 1 800 | 28 038 |
| loadg / storeg (page walk, edge check) | 17 load forms x 11 address shapes x 5 / 3 sizes x 11 x 6 | 935 / 198 | 63 329 / 14 543 |
| loadd, stored, loadp, storep, loadi, storei (planned paths) | | 555 | 21 319 |
| slowload / slowstore / helper (live-carrier masks) | 11 x 16 x 5 / 11 x 6 x 16 / 16 x 6 | 528 / 1 056 / 64 | 51 009 / 102 712 / 6 634 |
| glue and the rest (entry, budget, actions, refund, ret, chain, indirect, spill, getreg, setreg, ext, mask, harg) | | 381 | 3 600 |
| **total** | | **64 067** | **1 709 172** |

### Size (lines; code = without blank and comment lines)
| Part | File | Lines | Code |
|---|---|---:|---:|
| generator (stencil source per family) | `build.rs` (about 430 of it) | | |
| extraction and checks (ELF, relocations, tails, blob) | `build.rs` (about 120 of it) | 592 | 552 |
| families, keys, frame offsets (shared) | `stencils/key.rs` | 165 | 139 |
| stencil prelude (IR types, holes, page constants) | `stencils/prelude.rs` | 177 | 155 |
| allocator (native's, 4 carriers, fusions) | `alloc.rs` | 171 | 151 |
| copy and patch, labels, pool | `buf.rs` | 188 | 159 |
| ops, exits, chaining, stops, hooks | `mod.rs` | 827 | 736 |
| memory paths and slow-call sites | `mem.rs` | 300 | 272 |
| regions | `region.rs` | 131 | 114 |
| **stencil total** | | **2 551** | **2 278** |
| engine wiring (`jit.rs`, `frame.rs`, `lower/mod.rs`, adapter test fixture) | | about 45 | |
| reused, not counted: `sim_ir::semantics` (included into the stencils), `stop::Track`, `interp::Resume`, the plan | | | |

Native for comparison: 2 777 lines (2 491 code) plus region.rs 239. The forms end up the same size. Stencil has
no encoder, but it has a generator and an extractor instead.

### The contract (brief item 4)
Everything in backend.md:24-32 and 313-318, as Native builds it:
- Entry: budget test and charge (an `entry` stencil before the frame returns the `Budget` word directly), then
  `push rbp; mov rbp, rsp; sub rsp, 8` (raw glue: Rust can't express the frame; the `sub` keeps the stack at
  8 mod 16, as a stencil's code expects).
- Exits shared by (word, refund) in the cold section: refund stencil, `EarlyExit` actions, `leave`, `ret` stencil.
- Chaining: direct (`chain1` loads the cell into carrier A, the `Chained` test with actions, `leave`, `chain2`
  tail-jumps with the stub word in `rsi`); indirect (odd target and empty chunk return, two-level table). The
  unlinked stub works through the same cells.
- Page-table fast path with the edge check, every planned `Path` (`Generic`, `Direct`, `Paged`, `Image` kind byte
  and masked store, `Slow`, `Fault`). Only the image formula path is missing, as in native.
- Slow calls call the trampolines directly through the frame slot. Fault / stop / continue are tested from the
  frame status; the result goes to `VALUE` on the not-ok branch. A tail-less stop uses `Resume` with the spill area
  (`spill` stencils) and `stop::Track`.
- Code hooks: `BlockEntry`, `FastAccess` (after the access stencil, on the fast path only), `SlowCall`,
  `EarlyExit`, `Chained` with the linked-cell test, `MemberEntry`, with their pinned cells.
- Regions: one frame, each member allocated on its own, at each head the `MemberEntry` site and the in-frame budget
  stencil (its `Budget` exit names the member), internal edges as a `Chained` site plus a jump, or the branch
  itself to the head when the site has no actions, guarded returns as a compare with the site's PC.

Fallback census (stencil blocks / to native, with the reason):
- perf rows (s1, s5 x4, p1, s2), regions off: 680 + 14 + 34 + 204 + 10 + 6 functions, **0 fallback**; regions on:
  100 regions and 842 singles, **0 fallback**;
- 44 board images in two modes (the oracle): 4 653 stencil, 17 fallback (all `image formula`, native has 18);
  regions on: 4 533 and 61 regions, 17 fallback;
- engine jit tests: 13 278 stencil, 48 fallback (`bin op width` 31: rare ops at I8/I16; `slots` 12: blocks with
  more than 63 spilled values; `image formula` 5);
- L1 vectors: 14 312, 0 fallback;
- fuzzers at 30 000 cases: 363 446 blocks and 6 670 regions, 1 045 fallback (`bin op width`, synthetic I8/I16
  division and saturation).

## Correctness (brief item 6)
- Engine lib tests 299/301 under stencil: the two failures, `prof1_12` and `prof1_13`, read Cranelift's CLIF log,
  as under native. One test fixture changed: `adapter_tests::FakeFrame` grew from 64 to 128 words because
  `Frame` grew by the slot area. The test still checks that `Frame` fits.
- jit tests 151/151, L1 vectors 8/8, and the four fuzzers at 30 000 cases (`diff::jit_matches_the_evaluator`,
  `fuzz::accepted_raw_sequences_match_the_evaluator`, `fuzz::generated_code_stays_in_guest_memory`,
  `chain::fuzz_programs_regions`) pass. That holds before and after the fix round.
- Cross-backend oracle (`backend_oracle`, 44 images x 2 modes): the native and stencil files are byte-identical
  with regions off and on (88 runs each).
- Gate statement 3 parts under `SIM_BACKEND=stencil` (`verify.py`, production with regions on): CoreMark's own validation and all 19 Embench kernels' `verify_benchmark` on the CPU-only machine pass (20/20); the 13 L4 corpus cases pass (13/13). The harness captures the runners' stderr, so the per-block census of these runs isn't visible; the backend comes in through the inherited environment, as in the native spike.
- Build-time checks of the extractor: a relocation type or a symbol other than `NEXT`, `TARGET`, `H0-H7` and
  `P0-P5` fails the build. That covers GOT and PLT references to anything else, `memcpy`, `__rust_probestack`,
  panics, and `.rodata` section symbols. It caught `__divti3` (signed 64-bit division, which the reference
  semantics does in i128) and the absolute pool address above. Two unit tests check that the frame offsets and
  page constants the stencils hard-code match the runtime's.
- Bugs found: the nonzero-hole fold (a jit test). Nothing else failed.

## 1. Ir per iteration (main thread)
"first" is before the one fix round, "stencil" after it.

| Row | native, regions off | stencil first | **stencil** | delta | native, regions on | stencil first, on | **stencil, on** | delta |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| s1_coremark | 225 641 | 384 224 | **307 760** | **+36.4 %** | 198 153 | 356 999 | **280 519** | **+41.6 %** |
| s5_crc32 | 187 280 | 301 319 | **236 182** | **+26.1 %** | 132 603 | 254 015 | **187 371** | **+41.3 %** |
| s5_matmult_int | 209 626 | 389 930 | **306 984** | **+46.4 %** | 173 658 | 359 152 | **276 261** | **+59.1 %** |
| s5_huffbench | 237 829 | 450 802 | **357 498** | **+50.3 %** | 199 750 | 412 919 | **319 911** | **+60.2 %** |
| p1_uart_tx | 5 642 312 | 6 362 016 | **6 015 613** | **+6.6 %** | 5 429 315 | 6 122 413 | **5 775 990** | **+6.4 %** |
| s2_const_mmio | 43 369 157 | 44 102 847 | **43 959 414** | **+1.4 %** | 43 302 968 | 44 053 206 | **43 909 770** | **+1.4 %** |

- Native in this binary matches backend.md's follow-up within 0.2 % (s1 225 189 there).
- Against Cranelift (backend.md section 1, regions off, a different binary): stencil is 27 % slower on s1 and 38 %
  slower on matmult. On p1 it is 5.8 % faster than Cranelift E2a, because the slow-call site still beats the
  adapter.
- Generated code alone (`jit_guest`, regions off): s1 219 228 to 301 703 (+38 %), matmult 202 176 to 299 553
  (+48 %), huffbench 225 312 to 344 789 (+53 %), crc32 180 726 to 229 614 (+27 %).
- Regions help stencil a little less than native in relative terms. Both gain about the same absolute amount from
  internal edges (s1 27 k each; matmult 36 k native, 31 k stencil), but the stencil base is larger.

### Slow-call sites (brief item 3)
- s2 per MMIO access: +11.9 Ir against native ((43 959 414 - 43 369 157) / 49 656, all in generated code). On the
  E2 scale that is about 27 Ir per access against E2d's 15, still below E2a's 39. p1: +373 k per iteration.
- What the 11.9 is: the stencil call site doesn't know which carriers are live. It gets that from the live mask
  (16 variants per site shape): dead carriers are passed as 0 (one `xor` each), and LLVM saves the live ones in
  callee-saved registers (a `push` and `pop` pair plus a `mov` there and back per live carrier, and `rdi`/`rsi`
  always), not with E2d's push of exactly the live registers. Then come the status test, the state reload, and a
  separate `ext` stencil for narrow or signed loads.
- No tax on the compute rows: the saves are inside the slow stencils (cold or slow path), and a block's prologue
  pushes only `rbp`. That is the E2d property, and it holds without E2b's prologue saves. The handler-entry shape
  (one entry per register word and access kind, at most 4 flat arguments, the answer in one register) isn't built
  in the engine for any backend (E2 isn't merged). Stencil calls the legacy trampolines with the same arguments as
  native, so the column is fair; with that shape the stencil site would shrink by the same argument setup as
  native's.

## 2. Where stencil loses (from the generated code)
The matmult inner block `0x08000670` (dumps in `stencil-results/dis-*-matmult-0670*.txt`), instructions up to the first chain jump: native 58,
stencil 132 before the fix and 106 after. The 48 left over (counted by hand, about):

| Difference | Instructions here | Class |
|---|---:|---|
| `add`/`sub`/`cmp` with flags, as 3 stencils that each recompute (SUBS: result, borrow, overflow) | +15 (19 against 4) | form: flags don't survive a boundary, multi-result stencils explode (5^3 destination shapes) |
| an immediate hole is materialized (`mov $H, %eax; add %eax, %r8d`); LLVM doesn't fold a global address into an ALU immediate | +1 per immediate operand, here 6 | form (Rust/LLVM); clang has the same |
| budget test and charge as load, compare, branch, `mov $total`, `sub`, store | +3 | form: a hole can't be the immediate of `sub [mem], imm`; same class as above |
| `sub rsp, 8` for the stencils' stack alignment | +1 per block | form (a function's entry alignment) |
| page-table pointer reloaded from the frame at each generic access | +1 per access, here 3 | carriers: 4 instead of 9; a pinned table costs a carrier |
| `mov %edx, %edx` zero-extension of the address in the walk | +1 per access, here 3 | LLVM's view of a `u64` carrier holding a `u32` |
| `x << 2` then `add` (native: one `lea` with a scaled index) | +1 | fusion missing (a `lea` family would add 4 x 3 x 6 x 5 shapes) |
| compare with 0 materializes the 0 | +1 | as immediates |
| register moves between LLVM's chosen scratch and the carrier (`xor; setae; mov %rax, %rcx`) | about +6 | form: LLVM allocates within the stencil only |

Fix round (one, by the rule): a shift or rotate by a constant got a stencil per amount, because a hole can't be
an `imm8` shift count; before that LLVM emitted a variable shift with its range check, about 6 instructions.
Carry and overflow are computed in 64-bit arithmetic instead of the reference semantics' i128, which
cost about 20 instructions and a `push rbx` per overflow stencil. 32-bit compares are done in 32-bit
arithmetic. A fused address with offset 0 is no longer fused. The round cut the compute rows by 20-22 % (s1 384 k to
308 k). What is left is the form itself; no further round was run.

Macro-fusion (perf, user space, `ex_ret_fused_instr` per iteration, regions off, medians of 3): s1 native 16 553,
stencil 21 975; matmult 13 921 and 19 846. Stencil retires more fused pairs, because each stencil ends its own
tests in `cmp`/`test` + `jcc`, but it also retires 34-47 % more instructions.

## 3. Hardware counters and wall clock (brief item 3, perf stat, wall)
Host load average 20-77 during the runs (other workspaces), so single rounds scatter by up to 50 %. The medians
are the figures.

perf stat, user space, steady state (21 000 - 1 000 iterations), regions off, median of 3 interleaved rounds, per
iteration (`pstat.tsv`):

| Row | cycles native | cycles stencil | instructions native | instructions stencil |
|---|---:|---:|---:|---:|
| s1_coremark | 65 728 | 110 833 (+69 %) | 230 691 | 309 024 (+34 %) |
| s5_matmult_int | 76 591 | 95 378 (+25 %) | 209 870 | 308 154 (+47 %) |

Wall clock, gate profile, 7 interleaved rounds, median ms (`wall.tsv`). Steady state = N2 - N1 iterations (s5 and s1
20 000, p1 600, s2 80); end to end = one run of N1 iterations, compile included:

| Row | steady off: native | stencil | on: native | stencil | end to end off: native | stencil | on: native | stencil |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| s1_coremark | 711 | 807 (+14 %) | 691 | 811 (+17 %) | 374 | 405 | 341 | 366 |
| s5_crc32 | 471 | 505 (+7 %) | 333 | 411 (+23 %) | 42 | 44 | 37 | 48 |
| s5_matmult_int | 526 | 706 (+34 %) | 447 | 594 (+33 %) | 63 | 68 | 60 | 70 |
| s5_huffbench | 703 | 873 (+24 %) | 591 | 779 (+32 %) | 132 | 127 | 108 | 125 |
| p1_uart_tx | 425 | 479 (+13 %) | 440 | 450 (+2 %) | 185 | 219 | 188 | 197 |
| s2_const_mmio | 430 | 500 (+16 %) | 418 | 456 (+9 %) | 1 058 | 1 065 | 1 069 | 1 008 |

End to end gains nothing from stencil: its compile is no cheaper (section 4), and its code is slower.

## 4. Compile cost per block (brief item 5; S4 start-up, compile-first, main thread, 149 blocks)
Inclusive Ir of each stage, (40 - 10 iterations) / 30 / 149:

| Part, Ir per block | native | stencil |
|---|---:|---:|
| front end (`sim_isa_thumb::translate`) | 17.5 k | 17.4 k |
| passes (`optimize_reading`) | 8.7 k | 8.7 k |
| plan (`plan_with`) | 11.5 k | 11.5 k |
| backend (`native::compile` / `stencil::compile`) | **56.8 k** | **55.6 k** |
| of it: allocation | 15.6 k (4.4 k of it the free-list sorts) | 10.6 k |
| of it: stencil copy and patch (`Buf::emit`, with `memcpy`) / layout (`finish`) | - | 12.1 k / 2.2 k |
| of it: the stop paths of the slow sites (`not_ok`: `Track`, `Resume`, spills) | (in selection) | 11.4 k |
| install (`install_compiled`) | 10.6 k | 10.6 k |
| **whole start-up per block (`s4_startup.compile`)** | **156.2 k (23.27 M)** | **155.2 k (23.13 M)** |

- The ceiling: the stages around the backend cost 48.2 k per block, the whole translation 156 k. A free backend
  would save at most 36 %, and stencil saves 0.6 %.
- Native's floor with the cheap allocator fix (no sort of the free lists at every def, a bit set as in the stencil
  allocator): about 52 k per block, below stencil's 55.6 k. Estimated from the two sort functions' 4.4 k, not built.
- Compile plus install against an interpreter program build (about 40 k per brief): stencil 66 k (1.65 times),
  native 67 k.
- Why copy and patch doesn't win here: its classic win is against an optimizing backend's selection and
  allocation. Native has neither regalloc2 nor VCode; its encoder writes bytes directly at about the rate a stencil
  copy plus its patches does (a stencil is 27 bytes and 2-3 holes on average). Stencil's allocator is cheaper (a
  bit set of 4 carriers), but its blocks hold more pieces (three stencils per flag-setting op), and the shared
  glue (exits, stops, hooks) is the same code in both.

## 5. Code size (bytes per guest instruction, all compiled functions of a run, regions off)
| Row | native | stencil |
|---|---:|---:|
| s1_coremark (680 functions) | 62.8 | 85.8 (+37 %) |
| s5_crc32 | 71.0 | 99.6 |
| s5_matmult_int | 124.1 | 173.2 |
| s5_huffbench | 100.1 | 141.0 |
| p1_uart_tx | 97.4 | 132.0 |
| s2_const_mmio | 99.0 | 134.7 |

Stencil's figure includes its constant pool (8 bytes per distinct 64-bit constant).

## 6. Gate and guideline fit (brief item 7): costs of the form
- Toolchain coupling: the stencils are LLVM's output for this rustc. A toolchain update changes the generated
  code, so the speed baseline needs a recapture each time (statement 5), as for any code. The checked properties
  (tail call, holes, no symbols) can break with a new LLVM, and the build then fails.
- Other platforms (statement 1 type-checks Windows, macOS, ARM Linux): the build script runs on the host and
  compiles x86-64 ELF stencils. For an arm64 or Windows host it would need its own stencil target and an extractor
  for COFF and Mach-O relocations (`object` reads all three). The alternative is committed tables, compared with
  their generator by statement 6, which needs the generator to run for every target in the gate.
- Build time: 64 k stencils add 3.5-4 minutes of one-core compile to every clean build of sim-engine, and again
  for each Cargo profile (release, gate, test). A split into several crates or codegen units would spread it over
  cores, and a smaller library (fewer shapes) would make it less. A new workspace starts with an empty
  `target/`, so every workspace pays it.
- Coverage (statement 4): the stencil source has no coverage data; it isn't compiled into the host test build. Its
  correctness rests on the fuzzers and the oracle, as native's encodings do. The 100 % region rule would need a
  named exception for generated stencil source.
- Lints and `unsafe`: the generated crate is all `unsafe` and outside clippy. The engine side needs no `unsafe`
  (the blob is data). Hole statics never exist at run time.
- Binary size: +2.94 MB of blob in every binary that links sim-engine.
- Human decisions this would need: (1) a second codegen toolchain dependency on LLVM's tail-call behavior with no
  language guarantee; (2) a coverage exception for generated stencil source; (3) build-time cost in every profile
  and workspace, or committed tables; (4) per-host stencil libraries and extractors (or committed tables) for the
  type-checked platforms; (5) whether `sim_ir::semantics` may compile into machine code the engine runs (it does
  here, for the rare ops).

## 7. arm64 and Windows estimate (brief item 8), per host
| Item | arm64 (Linux, macOS) | Windows x64 |
|---|---|---|
| stencil convention | AAPCS64: 8 argument registers (x0-x7), so frame, state and 6 carriers; `x18` reserved (macOS, Windows), no change | Microsoft x64: 4 argument registers (rcx, rdx, r8, r9): frame, state and only 2 carriers; `rsi`/`rdi` and `xmm6`-`xmm15` callee-saved (LLVM saves them in a stencil that uses them); 32-byte shadow space at every call in a slow stencil; tail calls hold (LLVM sibcall) |
| relocations to patch | `R_AARCH64_CALL26`/`JUMP26` (continuations; ±128 MB, fine within a block), `CONDBR19` (±1 MB: a cold section further away needs a veneer), `ADR_PREL_PG_HI21` + `ADD_ABS_LO12_NC`/`LDST64_ABS_LO12_NC` (ADRP pairs for pool loads), `MOVW_UABS_G0..G3` (immediates as MOVZ/MOVK sequences: a 32-bit hole is 2 instructions, a 64-bit one 4). In small code model LLVM uses ADRP + ADD for a symbol address, which is page-relative and needs a patcher that knows the block's address. So the stencil code can't be position-independent unless holes go through the pool. About 7 relocation kinds | COFF `IMAGE_REL_AMD64_REL32` (continuations, pool) and `ADDR32NB`/`ADDR64` (holes; COFF has no plain absolute 32-bit relocation for small-model immediates, so holes would go through the pool or `ADDR32NB` with an image base of 0): about 3 kinds |
| extractor | ELF and Mach-O AArch64 relocation tables, Mach-O's `ARM64_RELOC_PAGE21`/`PAGEOFF12`/`BRANCH26` pairs: about 150 lines | COFF: about 80 lines |
| patcher | instruction-field patching (imm26, imm19, ADRP page delta, imm12 scaled, MOVK fields): about 150 lines, and the block's address at patch time (or install-time patching) | as x86-64 SysV, the relocation kinds renamed: about 30 lines |
| stencil variants | 6 carriers: operand shapes 8, destination 7. Bin grows from 180 to 448 shapes per op, so the library grows about 2.5x (about 160 k stencils, 9 minutes of compile) unless shapes are cut | 2 carriers: smaller library (shapes 4/3), worse code (more slots) |
| contract | frame pointer `x29`/`x30` pair, budget as above, W^X: MAP_JIT and `pthread_jit_write_protect_np` on macOS for the copy (the engine already has executable memory adapters), I-cache flush after the copy | `rsi`/`rdi` callee-saved in the block contract (the frame and state registers change), SEH unwind info not registered (parity with today) |

Per host, roughly: arm64 is 400-500 lines plus a library of 2.5x the size; Windows x64 is 150-250 lines and gets
worse code. Each also needs its own clean build of the stencils.

## 8. Coupling with the pinned spike (brief item 9)
Stencils can carry pinned state only in argument registers: Rust has no global register variables, and
`preserve_none` and `ghccc` aren't on stable. With `rdi` the frame and `rsi` the register block, a pinned budget
register or pinned guest registers each take one of the four carriers: a budget pin leaves 3 carriers, and a
budget plus two guest registers leaves 1. A pinned guest register is then a carrier that every stencil passes
through (no cost) and that the allocator never assigns. A GetReg of it would be a copy stencil, a SetReg a write of
that carrier. Stencil can express those pins, but only by giving up carriers, and the code on the compute rows gets
worse as values move to slots. Native and Cranelift can pin without that trade (9 and 15 allocatable registers).
For a fair verdict: if the pinned spike shows a gain from a budget register, stencil can get it only with 3
carriers. That was not measured.

## Not measured, and why
- The clang route (`preserve_none`, about 12 carriers, `musttail`): it needs an image change and a license review;
  it is a separate finding (above).
- Compare + `Select` fusion and an `lea` family: they would add 6 480 and 360 stencils per width. Not built; they
  close at most 2 of the 48 instructions in the matmult block.
- Native's allocator fix: estimated from its sort functions' cost, not built.
- arm64 and Windows: out of scope, estimated only.
- Release (fat LTO) builds and `./x bench`: not run, to keep `target/` small.
- A quiet host for perf stat and wall clock: the host stayed loaded (load average 20-77); the medians scatter, and
  the s1 cycle figure (+69 %) is above its instruction gap, which a quiet rerun would confirm or not.
- Code-hook overhead against native (profiler on): the hooks are correct (oracle with the counting recorder), but no
  profiling row was measured.

## Surprises
1. Copy and patch didn't compile faster: the backend is 2 % cheaper than native's, and the whole translation
   0.6 %. Against Cranelift (1.07 M per block) it would be 19x cheaper, the same as native.
2. Stable Rust can make stencils: a sibling call is a stripped jump, holes are extern statics, and the checks make
   the property safe. The one real hazard was LLVM taking a static's address as nonzero (a carry-in of 0 folded to a
   borrow of 1), and a jit test caught it.
3. The reference semantics (`sim_ir::semantics`) compiled into stencils is exact but slow for carry and overflow
   (i128 arithmetic, about 20 instructions and a `push rbx`). Hand-written 64-bit formulas cut 20-22 % of the
   compute rows.
4. 64 067 stencils, 1.7 MB of code: carry with flags alone is 26 k stencils, because a multi-result op multiplies
   the shapes.
