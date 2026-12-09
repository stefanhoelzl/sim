# Spike E2: the cost of a slow-path call from generated code

Branch `study/rebuild-e2-slowpath` (worktree `wt-rebuild-e2`), base 3b90b4008. Ir = callgrind instructions,
x86-64 Linux, gate profile, Cranelift 0.136.3 with the engine's flags (`opt_level` none, frame pointers, `tail`
blocks chained through a cell). Every figure is a difference of two run lengths (setup and compile cancel).

- Micro harness: `spikes/e2/` (standalone crate). `spike-e2 check` runs every variant against E2b on every
  shape (registers, float registers, model state, exits, instants, clobber sums): ALL OK.
- Suites: `spikes/e2/suites/{main,answers,items}.txt`. Raw results:
  `target/spike-e2/results/*.tsv` and `*.parts.tsv` (split by handler, adapter, generated code, rest);
  callgrind files beside them.
- Engine guard: legacy `sim-engine` with `SIM_E2=base|e2a|e2b|e2c` (lowering reads it once),
  `target/profile/guard-*/report.md`. The engine's jit tests pass under all four (150/150).

## What the micro block is
A `tail` function like a toy-bench block: budget test and charge, L live guest values loaded into SSA values
(host registers) at entry and stored back at the end, 16 instructions with one access each (or the case's
shape), chain through the cell. Each access: instant `(deadline - budget - rest) * period` from the frame,
the call with `(model, frame, addr, data, instant, info)` (info packs size, write, lanes, master, privilege,
remaining cost, cycle offset), the answer as one `u64` (value | kind << 32 | latency << 40), on the hot path
one shift and branch, all other kinds in cold blocks: posted (continue), stall (budget -= latency, stop if
past the deadline, else continue; later instants move with it), bus fault and other fault (exit at the
instruction, refund the rest), due event and stop (complete the instruction, exit at the next one, returned,
never chained). Run-time addresses go through a page table (fast inline access for RAM, else the page's
descriptor: callee and model, an indirect call). The kind byte has 7 of 256 codes in use.

The handler is the same Rust function for every variant and the interpreter: a 64-register model with lanes,
masks, an answer schedule, and the last two instants recorded. Its own cost is 60 Ir per access (System V),
so the tables give the handler and the mechanism apart. `handler_const` (returns a constant) gives the floor.

## 1. Baseline reproduced (legacy engine, this commit)
| Figure | Measured | Known |
|---|---:|---:|
| plain RAM load, page-table fast path (`fast_path_load`, (32 - 0 loads) / 32) | 9.0 | 9 |
| slow page, `Env::read` returns a constant (new toy workload `slow_path_load`) | 86.0: generated 28, adapter 22, trampoline 36 | 92 (42/22/19) |
| slow page store (`slow_path_store`) | 93.0 | - |
| E2b in the engine, rows without slow calls | +2.5 to +9.0 % (section 4) | +20 % on `s5_matmult_int` |

## 2. Ir per access, by variant and case (micro, x86-64 System V)
Mechanism = everything but the handler's 60 Ir. Value path, 16 accesses per block, all answer cases present
in the code, net of the block's own overhead (`sites=0` control). 8-, 16-, and 32-bit accesses measured
separately: identical to the decimal in every variant (the width only changes the `info` constant; the
handler does the lanes), so one column stands for all three.

| Variant | read const L0 | L4 | L12 | read run-time L0 | L4 | L12 | write const L4 | write run-time L4 | mechanism, read const L4 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| E2a asm adapter | 98.2 | 99.3 | 101.2 | 104.6 | 106.6 | 109.5 | 101.2 | 105.8 | 39: adapter 20, block 19 |
| E2b host call | 81.6 | 82.2 | 85.1 | 87.7 | 90.2 | 95.2 | 82.2 | 88.8 | 22 |
| E2c Cranelift thunk | 140.5 | 141.2 | 142.8 | 146.9 | 147.9 | 150.1 | 141.4 | 147.7 | 81: thunk 63, block 19 |
| E2d hand-emitted | 76.0 | 75.0 | 91.0 | 85.0 | 84.0 | 101.0 | 75.0 | 84.0 | 15 |
| interpreter (same handler) | - | 86.4 | - | - | - | - | 87.4 | - | 26 (no fetch or decode) |

Floor with `handler_const` (live 0, const read, net per access): E2a 40.2, E2b 23.6, E2c 82.5, E2d 18.0.

Answers, live 4, constant address (all-in per access, so block entry and the harness's exit handling are
included; same block shape within a row group):

| Case | E2a | E2b | E2c | E2d | interp | what the extra is |
|---|---:|---:|---:|---:|---:|---|
| value, 1-access block (reference) | 135 | 115 | 177 | 90 | 95 | |
| value + event due, exit at next instruction | 177 | 158 | 218 | 145 | 118 | handler's `answer()` +13, exit, harness re-entry 12, stub |
| bus fault, exit at instruction, refund | 187 | 168 | 228 | 153 | 114 | as above, plus the refund; 22 in the harness |
| other fault kind | 187 | 168 | 228 | 155 | 114 | same path |
| stop (store into the running block) | 178 | 159 | 219 | 146 | 119 | as due |
| value, 16-access block (reference) | 99.3 | 82.2 | 141.2 | 75.0 | 86.4 | |
| stall (latency 2), every access, no exit | about 125 | about 109 | about 167 | about 101 | about 108 | about +25: handler +16, cold block about +10 |
| posted write, every access | 119.6 | 100.6 | 159.7 | 94.9 | 106.6 | handler +14, generated +2 |

### The common path with all cases present
| | E2a | E2b | E2c | E2d |
|---|---:|---:|---:|---:|
| value path, all answer kinds in the code, live 4 | 99.3 | 82.2 | 141.2 | 75.0 |
| value path, no answer test at all (`minimal`) | 92.2 | 73.2 | 136.0 | 72.0 |
| tax of the answer cases on the hot path | +7.1 | +9.0 | +5.2 | +3.0 |
| same at live 12 | +7.8 | +10.3 | +5.6 | +3.0 |

E2d's +3 is the test itself (mov, shr, jnz). In Cranelift the cold blocks cost another 2 to 7 Ir per access on
the hot path (register moves around values the cold blocks use).

## 3. The added cases (coordinator's list), micro, live 4
| # | Case | E2a | E2b | E2c | Finding |
|---|---|---:|---:|---:|---|
| 1 | LDM 4 beats from a peripheral, value, deferred flag | 102.6 | 85.6 | 144.5 | per beat; flag test at the instruction end |
| 1 | same, `Resume` exit with spill (legacy shape) | 101.2 | 84.9 | 142.1 | the deferred flag costs about 5 Ir per LDM on the hot path; `Resume` costs +9 % compile (801 k against 734 k per site, E2a) |
| 1 | LDM with due at beat 2 | 122.7 | 105.5 | 165.0 | all-in per access, exit each 4th access |
| 1 | LDM with bus fault at beat 2 | 121.5 | 104.5 | 163.5 | |
| 1 | POP {r4-r7,pc} from a slow page (5 beats, indirect exit) | 116.6 | 98.6 | 156.6 | all-in per beat |
| 2 | unaligned word over two registers (2 calls, lanes) | 99.8 | 82.4 | 140.8 | per call: no extra beyond the second call and an or/shift |
| 2 | word over the RAM-to-peripheral edge (inline RAM half + 1 call) | 113.8 | 96.8 | 154.3 | all-in per instruction |
| 2 | same, the peripheral half faults every time | 193.0 | 175.0 | 232.0 | |
| 2 | STRB to an APB register (lanes in `info`) | 103.5 | 84.5 | 145.8 | as any write |
| 3 | 4 slow sites in a block | 102.0 | 85.5 | 144.0 | per access, no interaction between sites |
| 3 | loop region with one site against a chained 1-site block | 117 vs 135 | 94 vs 115 | 155 vs 177 | per iteration; the chain costs 18-22 |
| 3 | fault in a region, rest refunded | 140.3 | 118.0 | 177.0 | refund is a constant in the exit word |
| 4 | answer through the frame instead of rax | 100.2 (+0.9) | n/a | is E2c's only working shape | see surprise 1 |
| 4 | Windows x64 handler ABI, const read, L0/L4/L12 | 128.2/129.3/131.2 | 109.1/109.6/112.4 | 151.5/152.2/153.8 | the Win64 handler itself costs 88, not 60 (its prologue saves rsi, rdi, xmm6-15 it uses) |
| 4 | Windows x64, run-time address, L4 | 136.6 | 115.8 | 158.9 | E2d: 107.0 (L4 const), 117.0 (L12), 116.0 (rt) |
| 5 | 4 live f64 values, System V (E2a needs the full adapter) | 132.3 (+33) | 86.5 (+4) | 141.9 (+1) | E2d +11 (saves 4 xmm per call) |
| 5 | 4 live f64 values, Windows x64 (xmm6-15 callee-saved) | 142.3 (+13) | 110.6 (+1) | 152.9 (+1) | E2d +1 (values in xmm6-9) |
| 6 | no reload of state and table pointers after the call | +0.7 | -1.9 | -1.2 | the reloads cost at most 2 Ir per call |
| 7 | handler writes RAM the block read before the call | correct | correct | correct | no forwarding across the call in any variant; extra Ir are the test's own loads |
| 8 | run-time site alternating between two handlers | 107.6 | 90.9 | 147.8 | +1 Ir; callgrind's indirect predictor mispredicts every call (0.94-1.0 per access); same-target run-time site: 0 |
| 8 | alternating RAM and peripheral | 60.2 net | 51.4 net | 79.3 net | per access, half of them RAM fast path |
| 9 | stop answer exits are returned, not chained | yes | yes | yes | the cold exit `return`s; the dispatcher decides |
| 10 | two stalls in a block: second instant includes the first latency | correct (3 cycles apart) | correct | correct | instant from the frame each access; a variable updated by the stall path saves 1-3 Ir: E2a 97.2, E2b 78.7, E2c 140.1 |
| 11 | peek tested in every handler (a mode bit in `info`) | +2.0 | +2.0 | +2.0 | a second entry costs 0 on the normal path |
| 12 | handler panics | abort | abort | abort | Rust aborts inside the handler ("panic in a function that cannot unwind"), before any adapter frame; adapters and thunk need no landing pad or `catch_unwind` (E2d too) |

## 4. Guard: the variant wired into the engine's real slow paths
Legacy engine, every load, store, and helper slow call of every block. `base` = unchanged lowering (frame
slot, int-only asm adapter); E2a = int-only adapter address baked; E2b = trampoline called in the host
convention, result stored to the frame for `Resume`; E2c = the generation's Cranelift `preserve_all`
adapters for every block (save all 9 GPRs and 16 xmm). All four from one binary; `base` equals the untouched
base commit within 0.01 % on every main-thread row (`target/profile/base`).

| Row (main thread, Ir/iter) | base | E2a | E2b | E2c |
|---|---:|---:|---:|---:|
| s1_coremark | 210 930 | 210 906 (-0.01 %) | 227 296 (+7.76 %) | 211 032 (+0.05 %) |
| s5_matmult_int | 182 642 | 182 650 (+0.00 %) | 198 991 (+8.95 %) | 182 649 (+0.00 %) |
| s5_crc32 | 137 052 | 137 048 (-0.00 %) | 141 556 (+3.29 %) | 137 066 (+0.01 %) |
| s5_huffbench | 212 516 | 212 236 (-0.13 %) | 224 994 (+5.87 %) | 212 487 (-0.01 %) |
| s5_nbody | 275 641 | 275 747 (+0.04 %) | 282 571 (+2.51 %) | 275 665 (+0.01 %) |
| p1_uart_tx (MMIO) | 6 095 799 | 6 095 816 (+0.00 %) | 5 616 358 (-7.87 %) | 7 188 607 (+17.93 %) |
| s2_const_mmio (MMIO) | 44 224 219 | 44 224 218 (-0.00 %) | 43 314 016 (-2.06 %) | 46 204 609 (+4.48 %) |
| s4_startup.compile (total, compile-first) | 174 306 816 | 173 905 228 (-0.23 %) | 186 574 564 (+7.04 %) | 174 307 760 (+0.00 %) |
| toy slow-page load, per access | 86.0 | 86.0 | 66.2 | 127.0 |

- E2b's tax on rows that never take a slow call is +2.5 to +9.0 % (`s5_matmult_int` +9.0 % on this commit;
  +20 % recorded earlier). It saves 20 Ir per slow call (no adapter), so MMIO-heavy rows get faster.
- E2c costs nothing where no slow call runs, and +41 Ir per slow call (the 16 xmm saves).
- E2a in the engine changes only how the adapter address is found (constant instead of a frame load), so it
  equals base; the trampoline (36 Ir) stays, because the legacy engine routes in the trampoline. The micro
  table is where E2a's direct handler call is measured.
- The base column is the modified binary with `SIM_E2` unset; the untouched base commit gives the same
  figures within 0.01 % (s4_startup.compile 173.17 M: the study's three extra signature imports per block
  cost +0.66 % compile).

## 5. Compile cost per block (worker side)
Micro block of 16 one-access instructions, live 4, constant address, `Context::compile` only:

| | E2a | E2b | E2c | E2d |
|---|---:|---:|---:|---:|
| per block, all answer cases | 10.86 M | 11.18 M | 10.51 M | 0.052 M |
| per access site | 660 k | 681 k | 639 k | 3.0 k |
| per site, live 12 | 1.38 M | 1.31 M | 1.31 M | 4.4 k |
| per site, no answer test (`minimal`) | 178 k | 171 k | 185 k | 0.9 k |
| per site, run-time address | 943 k | 916 k | 871 k | 3.4 k |

The cold answer blocks are three quarters of the compile cost: each site has its own fault and stop exits,
each storing the live values (the lessons' "about 23 k per value in a cold block"). Shared exit blocks would cut
this; not measured. Engine compile row (`s4_startup.compile`, compile-first start-up) is in section 4.

## 6. What each variant needs per host ABI
| | System V x86-64 | Windows x64 | AAPCS64 |
|---|---|---|---|
| E2a | asm adapter per handler (or per handler group): push 8 GPRs (rcx rdx rsi rdi r8-r11; rax is the answer), full: + xmm0-15 (32 moves); measured 20 / 52 Ir | push 6 GPRs (rsi, rdi callee-saved), argument shuffle into rcx rdx r8 r9 plus 2 stack arguments and 32 bytes of shadow space; full: + xmm0-5; measured 22 / 34 Ir. Built as a library for `x86_64-pc-windows-msvc` and run on Linux through `extern "win64"`; not linked (no `link.exe`); naked functions carry no SEH unwind info | x1-x17 plus the frame record (x18 left alone: platform register on macOS and Windows); full: all 32 q registers (the callee keeps only the low halves of v8-v15). Built for `aarch64-unknown-linux-gnu`, `-apple-darwin`, `-pc-windows-msvc`; run on Unicorn's aarch64 core with a clobbering handler: answer in x0, all other registers kept, full keeps v0-v31 (`crates/oracle-unicorn/tests/e2_a64_adapter.rs`, 2 tests pass). Not measured |
| E2b | nothing; blocks save callee-saved registers in their prologues | nothing; Cranelift calls `WindowsFastcall` from `tail` code; f64 values sit in xmm6-15 across the call for free | nothing (Cranelift `AppleAarch64`/`SystemV`); low halves of v8-v15 survive |
| E2c | nothing hand-written; thunk saves 9 GPRs + 16 xmm (63 Ir) | thunk saves rax rcx rdx r8-r11 + xmm0-5 only (Cranelift saves what the callee's convention clobbers) | Cranelift 0.136 compiles `preserve_all` on aarch64 (caller and callee); the thunk saves x0-x17, fp/lr, and all 32 q registers one by one (84 memory instructions per call, by Cranelift's listing) |
| E2d | a backend per host | same backend, other register assignment | a second backend |

## 7. Not measured, and why
- arm64 speed: no arm64 machine; the AAPCS64 adapters are only run on Unicorn (correctness).
- Windows x64 as a real process: no MSVC linker in the environment; the Win64 convention is measured on Linux
  through `extern "win64"` (same instructions; no SEH, no Windows stack probes, no CFG checks).
- E2d for multi-access, split, region, clobber, and alternating sites: they are sequences of the same call
  site; E2d's register assignment is simple (live values in callee-saved registers first, the rest pushed
  around each call), so at 12 live values it loses to Cranelift's spill slots (91.0 against E2b 85.1); a real
  backend would spill too. E2d is a lower bound for the call site, not for a backend's compute code.
- E2d in the engine: Cranelift cannot emit it.
- Wall clock and branch mispredictions on real hardware: callgrind's predictor is a last-target predictor, so
  the alternating-handler row overstates mispredictions on a CPU with indirect-branch history.
- Guard rows not rerun for E2b and E2c: the toy fast-path loads (the first E2b/E2c guard run died when the
  host disk filled up; the rerun took the rows above).
- Raw callgrind files of the `answers` and `items` suites are gone (lost while freeing disk space); their
  TSVs and per-part splits stay in `target/spike-e2/results/`, and the suites rerun with
  `spike-e2 measure spikes/e2/suites/<suite>.txt OUT`.
- Stalls that cross the deadline, stalls of unknown length, DMA during a stall, posted writes settled by DSB
  (out of this spike by the brief); the kind byte has room.

## 8. Surprises
1. Cranelift 0.136 miscompiles a `preserve_all` function that returns a value: its epilogue restores the
   return register it saved at entry (x86-64 `mov rax, [rsp]` after the call; aarch64 `ldp x0, x1` after
   `blr`), so the caller gets its own rax/x0 back. Silent: no verifier error. E2c must return through the
   frame (legacy's comment "preserve_all functions return nothing" is this). A `preserve_all` *call* with a
   result works (E2a returns in rax).
2. E2b is cheaper than E2a per call in the micro block (82 against 99): the adapter's 8 pushes and pops cost
   more than Cranelift's callee-saved saves amortized over 16 calls. Its cost moves to the hot path of blocks
   that never call (section 4).
3. E2c's thunk costs 63 Ir, three times E2a's adapter: Cranelift cannot save a subset, so every call saves 16
   xmm registers with `movdqu`.
4. On Windows x64 the handler itself gets dearer (88 against 60 Ir for the same Rust body): its own prologue
   saves rsi, rdi, and xmm6-15. Any handler pays this on a Windows host, whatever the variant.
5. The answer cases cost Cranelift 5-9 Ir per access on the hot path though never taken; hand-emitted, 3.
6. Compile cost is dominated by the cold answer blocks (about 480 k of 660 k Ir per site).
7. The legacy slow page is 86 Ir on this commit (92 recorded): the same split, slightly smaller trampoline.
8. E2b's hot-path tax on this commit is +9.0 % on `s5_matmult_int` and +7.8 % on CoreMark, not +20 %; the
   direction holds, and the start-up compile grows 7 %.
9. Cranelift's `preserve_all` on aarch64 exists in 0.136 and has the same return-value defect as on x86-64.

## Commits not kept
The commit this note names that neither main nor memory-access holds (3b90b4008) was a prototype, spike, baseline, or
state before a rebase; it wasn't kept, and the numbers here stand.
