# Spike: MMIO read and write paths (served register pages)

Branch `study/rebuild-mmio` (worktree `wt-rebuild-mmio`), from `study/rebuild-pinned` 8adac8823, last commit
c6f09d535. Native backend, budget in `r15`, loop regions on, warm-up with compile on the main thread, gate profile.
Ir = callgrind instructions of the whole process, as the difference of 8 and 24 iterations of one phase (the phase
is selected by `SELECT`), divided by the phase's MMIO accesses. Result files: `spikes/mmio-results/`. Study code;
nothing merges.

Scope as the coordinator changed it: ideas 1 and 3 and S-2b, S-3b, S-6 are built and measured; acting writes call
their handler entry directly; idea 2 is measured only (polled words forced into the deadline); the effect queue
(idea 5) and inline write forms (idea 4) are not built.

## Summary
- The served read itself meets its target. By the generated code:
  - a constant-form read behind an S-6 guard is 9 instructions;
  - a RAM load at a run-time address is 6;
  - the generic served path without S-6 is 17;
  - a linear-form read is 19 behind a guard and 17 at a constant site;
  - with the expiry in the deadline (idea 2), a constant read is 5.
- Measured per poll iteration (A): 38.6 Ir served with S-6, 36 Ir for the same loop polling RAM, 46.0 without S-6,
  249 with no memoization. About 30 of the 38.6 Ir are the guest loop itself: frame, flags, chaining.
- GCC keeps every peripheral base in a register: no hot "constant-address" site exists in the compiled images. So
  S-6 is the main read path, not an option.
- The handler-call paths miss their targets because of the spike's framework bookkeeping, not because of the call:
  - an acting write (E) costs 291 Ir against a target of 150, and a storage write (E') 254 against 10. Write forms
    were not built;
  - a timer interrupt costs 10.5 to 13.4 k Ir against 5 k;
  - the call site is about 15 instructions; the entry, view, and `after()` cost about 200.
- Correctness:
  - 15 switch configurations × 3 images give the same observation hash, 1-cycle slices included;
  - the engine jit tests pass 151/151;
  - 4 of the 5 fuzzers pass at 30 000 cases; `chain::fuzz_programs` fails with its known case;
  - the oracle found 3 real bugs: a fixed-point off-by-one, a wrong "interest", and idea 2 with read effects.
- Design holes found:
  - interest needs a per-producer "rose since t" answer, and must not depend on the current level;
  - idea 2 cannot force a word whose read effect depends on state;
  - S-6 must learn where the word never expires (in the interpreter);
  - flash code cannot be invalidated per site.

## What was built (lines)
| Part | Where | Lines |
|---|---|---:|
| served pages: `add_served_page`, load entry `MAPPED|IMAGE` (`SERVED_BYTE`), store entry 0, Rust readers refuse it | `runtime/memory.rs`, `jit.rs` | 45 |
| frame words `deadline`, `stop`; the dispatch takes `stop` | `runtime/frame.rs`, `runtime/mod.rs`, `jit.rs` | 30 |
| shapes: `ConstTarget::Served`, `Path::Served`, `Path::Guarded` (S-6, 2 entries), `Env::guards`, `Env::served_records`, `LinearRecord` | `env.rs`, `plan.rs` | 150 |
| native code: constant checked and unchecked, linear inline, the served edge of the walk (expiry, then the form word), guards, the handler-entry call site | `lower/native/served.rs`, `mem.rs` | 420 |
| sites in the slow path's `info` (PC), interpreter and native | `lower/info.rs`, `handler.rs`, `interp.rs` | 35 |
| Cranelift and interpreter take the call path or the generic path for the new shapes | `lower/mem.rs`, `interp.rs` | 10 |
| framework: planes, forms (constant, linear `Ramp` to `LinearRecord`), declared deps as field masks, marks with the "does anyone care" test, catch-up before the view, peek, epoch rebase | `spike-mmio/src/mmio.rs` | 490 |
| board: core (NVIC, SCB, exception entry and return, WFI, MRS, MSR, CPS), entries `read_entry<S, R>` / `write_entry<S, R>` (one per word and kind, `extern "C"`, 3 flat args, the answer in `rax`), APB and AHB lane rules, interest, events, S-6 profile, snapshot, poke, gate, reset, alias | `board.rs` | 1 500 |
| bench peripherals (`BenchMarker`, `BenchFlag`, `BenchCounter` ×3, `BenchFifo`, `BenchPort`) | `bench.rs` | 490 |
| throwaway real models: SysTick, TIM3 (PSC, ARR preload, UIFREMAP, kernel clock), USART1 (TX and RX loopback, about 20 ISR flags), GPIO A/B (A's pins to B's IDR, 1 cycle late), a GPDMA channel's BNDT | `real.rs` | 840 |
| firmware: `reads` (14 phases), `writes` (5), `interrupts` (10), platform layer | `spikes/mmio/fw/` | 740 |

Each mechanism has a switch: `--mode direct` turns memoization off (every read calls its entry), `--no-s6`,
`--no-spec` (no constant-address shapes), `--eager` (interest off), `--mode deadline --forced ..`, `--interp`,
Cranelift (`SIM_BACKEND` unset), `--slice N`.

## Correctness
- **On/off oracle** (`spikes/mmio/oracle.sh`; `oracle-r1-with-slice1.txt`, `oracle-r2.txt`).
  - The observation hash covers registers, PC, APSR, time, IPSR and PRIMASK, all of SRAM, every device's state,
    the NVIC (enabled, pending, active, level), pin edges, exception count, and the phase marks with their checks.
  - It is the same across 15 configurations for all three images: direct, eager, no S-6, no specialization,
    deadline, interpreter, Cranelift, budget in the frame, regions off, direct+eager+no-S-6, slices of 97, 1 000,
    and 7 (interpreted), compile-first.
  - Slices of 1 cycle give the same hash too, served and direct+eager, on all three images (iters 1).
  - Every phase's self-check reports 0xC0DE.
- **Bugs the oracle found** (all fixed):
  1. The linear form at rate 1: `ceil(2^64 n/d)` = 2^64 does not fit, and clamping it read one count low. Fix:
     mult = phase = 2^64 - 1. The unit test now covers the full span for prescalers 1, 7, and 65 536, an LSE ratio,
     and nonzero phases.
  2. Interest: a lazy line that rose and fell while nobody observed it never pended, but on the chip it pends. The
     fix samples `rose_since(t, now)` per producer before every operation.
  3. Idea 2 with Counter STATUS (a read effect while WRAP is set): the plain load read a stale value.
- **Engine.**
  - `--test jit` passes 151/151 (native, budget in `r15`).
  - Fuzzers at 30 000 cases: `diff::jit_matches_the_evaluator`, both `fuzz::` tests and
    `chain::fuzz_programs_regions` pass. `chain::fuzz_programs` fails with the known minimal case (instruction at
    0x2000fff8 costs 256 cycles), as before the spike.
  - Lib tests: 2 failures from the spike under Cranelift.
    - `prof1_13` compares golden CLIF, which the new frame fields shift.
    - `an_entry_with_every_flag...` checks the page-flag rule the served byte changes on purpose: `MAPPED|IMAGE` no
      longer passes.
    - With the native backend and the budget pin, 3 more fail: `prof1_12`, plus two entry-cell tests of the runtime
      under the native entry stub. These were not checked against the base.
- **Spike unit tests**: the linear record against the exact edge grid and re-anchoring; peek (COUNTFLAG stays,
  RDR doesn't pop, an expired word peeks its new value); snapshot mid-run, run on, restore, end equal to the
  uninterrupted run (3 images × served/direct).

## Per pattern against target
Per access the generated code is counted from the listing (`spikes/mmio/hot.sh`); "measured" is Ir per MMIO
access of the phase, everything included: guest loop, handlers, events.

| Pattern | Target | Access (listing) | Measured served | No S-6 | Direct (no memo) | Met? |
|---|---|---:|---:|---:|---:|---|
| A flag poll (GCC: base in a register, so S-6 guard) | ≤10, ptr ≤30 | 9 (RAM 6) | 38.6 per iteration (RAM loop 36) | 46.0 | 249 | access yes; +2.6 Ir over RAM per iteration |
| A ptr (HAL handle) | ≤30 or ≈ const with S-6 | 9 | 38.6 | 46.0 | 249 | yes |
| B counter triple (VALUE linear, STATUS const, UP linear) | ≤25 const, ≤45 ptr | linear 19, const 9 | 44.3 per read (4-read loop) | 58.8 | 263 | yes (19 ≤ 25) |
| B on SysTick (CVR, CSR, CVR) | as B | 19 / 9 | 44.0 | 57.7 | 249 | yes |
| C eight status reads | as A | 9 | 18.7 per read | 25.7 | 229 | yes |
| D FIFO pop | ≤150 | call site 15 + entry ≈200 | 138 per access (6.7 k per pop, mostly the run exit per item: FIFO stays eager) | 158 | 343 | no |
| TIM3 CNT and SR poll (alias page too) | as B | 19 / 9 | 54.8 | 67.9 | 434 | yes |
| E acting write (SETCLR, pins observed) | ≤150 | call site ≈15 | 291 | 531 (slow path) | 291 | no: `after()` and the entry |
| E' storage write | ≤10 | call | 254 | 494 | 254 | no: write forms not built |
| a window copy (6 writes, 6 reads per loop, one pointer) | (S-6 many targets) | stays generic | 1 294 per access | 1 130 | 1 153 | memoization loses: every write expires the read words |
| interrupt T, whole | ≤5 k | | 13.4 k (eager 10.5 k) | | 13.4 k | no: run exit, dispatch, entry in Rust |

The interrupt targets miss in the spike's run loop. `Machine::run` and the device scan for the deadline cost 4 to
5 k per interrupt, stacking through `write_memory` with code-write checks about 1 k, and one run exit per
interrupt plus one per wrap. None of it is the served path.

## Generated code of the hot shapes (from `hot.sh`)
```text
S-6 guard + constant form (A, C, STATUS):        RAM at a run-time address:
  cmp r8d, 0x4000100c ; jne generic                mov ecx,r8d ; shr ecx,12
  mov ecx, <shadow>   ; mov edx,[rcx]              mov rcx,[rsi+rcx*8]
  lea rdx,[rdx+r15+rest] ; cmp rdx,[rdi+DEADLINE]  cmp cl,1 ; jne edge
  jle miss            ; mov esi,[rcx-0x1000]       mov esi,[r8+rcx-1]
  jmp join            (9)                          (6)
S-6 guard + linear form (VALUE, CVR, CNT, BNDT): guard 2, now 3 (deadline - r15 - rest), record 1,
  expiry 2, dt 2, mul, add/adc 2, imul step, add base, and mask, or overlay, mov, jmp (19)
Generic served (no S-6): the walk 5, edge cmp/je 2, lea, test/jne alignment, the expiry check 4, load, jmp (17)
```
- The expiry check is the 4 instructions from `mov edx,[shadow]` to `jle`. Idea 2 removes exactly those.
- "Now" needs no frame load beyond the deadline word, because the budget is in `r15`. Latency is charged to the
  budget, the one source of truth: `sub r15, L` after a served access with wait states. Only the inline part is
  built; see Not built.
- Code size: the B block (4 reads) is 2 322 bytes with S-6 against 1 542 generic and 2 063 with guarded calls
  (direct). The whole `reads` image stays within ±5 %.

## Idea 2 (measure only): forced words in the deadline
| Phase | Served (inline check) | Forced into the deadline | Run exits per guest ms |
|---|---:|---:|---:|
| A poll, per iteration | 38.6 | 37.2 | 0 → 24 |
| C eight reads, per read | 18.7 | 14.7 | 0 → 0 |

- The read saves 4 Ir.
- Each acting write that marks a forced word costs one run exit (a unit exit and a re-derivation, about 3 to 5 k
  Ir). In A that is 3 per episode, so idea 2 gains only 1.4 Ir per poll there.
- Forcing a word whose read has an effect in some states, such as `BenchCounter.STATUS` with WRAP or SysTick CSR
  with COUNTFLAG, gives wrong results, because the plain load cannot see "effect now". The oracle failed on it.

## Memoization (served values) and tracking (marks)
1. **No memoization** (`--mode direct`: every read calls the word's entry, the final handler shape).
   - Served values beat it 6 to 12 times on the polls: A 38.6 against 249; B 44 against 263; C 18.7 against 229;
     TIM 55 against 434.
   - On USART polling, where values change often, it is 422 against 629.
   - The direct call costs about 213 Ir per read: generated call site about 15, `read_entry` (catch-up, view,
     rise sampling) 82, `Board::after` (marks, lines, next event against the deadline) 97, device calls 23. The
     bookkeeping, not the call, is the cost.
2. **The weak point** (a value read once per change, USART ISR in an interrupt-driven HAL loop).
   - Served 14.4 k against direct 14.6 k Ir per interrupt, or 3.59 k against 3.66 k per ISR read. Memoization
     neither helps nor hurts there.
   - Where every read follows a watched write (GPIO A writes BSRR, then the read of B's IDR, one cycle late),
     memoization loses: 762 against 534 Ir per access.
3. **Marks** (`--bench-marks`, Ir per iteration with the loop).
   - A field store's mark nobody depends on costs 13 Ir: OR the mask, then load and test the watched mask
     (`mmio.mark`).
   - A watched mark costs 221 Ir in the spike, a scan of the device's 8 words for the dependents.
   - Expiring one word directly (per-word marks) costs 25 Ir, and re-serving costs 73.
   - Per-field marks with a scan cost about 9× per-word expiry. A precomputed field-to-words list would bring the
     watched mark to about 25 per dependent word (not built).
4. **First read after an expiry** (catch-up, view, serve): about the direct call plus the serve, 213 + 73 ≈
   290 Ir, against 213 for the direct call.
   - It pays where reads per change exceed about 1.4: every poll, TIM, B.
   - It loses at 1 read per change: GPIO follow, the window copy.
5. **Interest** (outputs with an observed bit; a lazy producer otherwise).

   | Phase | Mode | Model runs / ms | Events / ms | Ir |
   |---|---|---:|---:|---:|
   | NVIC off, IE on, flag polled | interest | 36 | 0 | 36.8 k per read |
   | NVIC off, IE on, flag polled | eager | 136 | 100 | 47.2 k per read (−22 % with interest) |
   | T3, one line enabled | interest | 200 | 100 | 13.6 k per interrupt |
   | T3, one line enabled | eager | 256 | 156 | 11.4 k per interrupt |
   | T | interest | | | 13.4 k per interrupt |
   | T | eager | | | 10.5 k per interrupt |

   - Interest removes the events nobody observes, but in the spike each decision costs more than it saves. The
     spike's decisions are a scan of 16 devices per deadline, each with a capability call and an observed loop:
     +2.9 k per interrupt (`Board::next_event` +0.9 k, `Machine::run` +1.1 k).
   - The decision itself is a load and a test of the NVIC enable bit; the scan needs an agenda instead.
   - Design findings, both found by the oracle:
     - an observed producer must schedule its next change whatever its current level. Conditioning on "line low"
       cost one run exit per clear;
     - a lazy producer must answer `rose_since(t, now)`, because a rise and fall nobody saw still pends on the
       chip.
   - `BenchFlag`, `BenchCounter` and TIM3 answer `rose_since`. The FIFO, USART and DMA don't, so they stay eager.
   - The enable-write sweep over 40 cycle offsets around a flag change (`interrupts` phase 7) matches eager.

## Cache misses (cachegrind, 8 against 24 iterations)
Shadow and value planes add no misses in steady state: the D1 and LLd miss differences are within ±16 across 0.1
to 4.4 M data references per phase. The planes are 3 × 4 KiB per page; a constant read touches 2 lines (value and
expiry), a linear read 1 record line. The container refuses `setarch -R` (personality), so plain valgrind was used.

## Guard on the legacy machine (spike engine, budget pin)
| Row | Pinned "a" | Spike | Change |
|---|---:|---:|---:|
| s1_coremark | 198 364 | 200 229 | +0.94 % (generated code +1.0 %, not attributed: cold edge code changes the layout) |
| s5_crc32 | 132 604 | 132 624 | +0.02 % |
| s3_timer | 3 369 879 | 3 372 377 | +0.07 % |
| s2_const_mmio | 43 402 269 | 43 705 741 | +0.70 % (about +6 Ir per legacy slow-path access: the served check and site in `Handler`, +2 in the walk's edge) |
| Zephyr kernel.timer, Ir per guest ms | 16 914 298 | 16 967 895 | +0.32 % |
| Cube GPIO_IOToggle, Ir per guest ms | 1 176 411 | 1 214 091 | +3.2 % (not attributed; console identical) |

## Not built or not measured
- Effect queue (idea 5), write forms (idea 4): per the scope change. E' (target 10) needs the storage write form.
- Wait states:
  - the latency field and the inline budget charge are built;
  - the charge in the slow path and the interpreter is not, because `BusCx` cannot charge the budget;
  - so no SRAM_WS or FLASH_WS phase and no "expiry inside a block's latency" case.
  - Decision taken: latency is charged to the budget, not kept in a latency word.
- DMA:
  - the copy lands at the end, with no per-beat memory;
  - not built: progress paced by USART RX, two channels sharing arbitration, a DMA reading `CNT`, DMA writes to
    peripherals.
- Indirect jump for the form dispatch: with one non-constant form the generic path compares the form word; an
  indirect call per form was not measured.
- Per-site recompiles:
  - the engine cannot invalidate flash code (no code pages there), so a learned site flushes the whole cache;
  - recompiles are limited to 3 per site, and guard chains to 2 entries.
- S-6 learned only at misses at first, which never happens for words that don't expire (UP). Fixed by carrying
  sites from the interpreter.
- Eager re-derivation of USART ISR at a CR1 write: only the lazy expiry is built.
- A word whose form changes with the mode: no case needed it (a stopped counter is the constant form, a running
  one linear; a counter keeps its form).
- Snapshots don't store the planes: a restore expires every word, and the views serve again from the restored
  state.
- The debugger write (`poke`) goes through the entry and is tested only in the peek test.
- Wall clock and cycles: not measured; the host load was 25 to 140.
- Compile Ir per shape: only code bytes were measured.

## Surprises
- Compiled firmware has no hot constant-address MMIO sites: GCC hoists the base. S-6 carries the design.
- The loop around a poll costs 30 of its 38 Ir: flags as words and bytes, frame push and pop, chaining. The served
  access is only 9.
- The fixed-point form at rate 1 needs 2^64, which doesn't fit in a u64. Only the oracle saw the off-by-one.
- Interest needs history (`rose_since`) and must not depend on the current level; either mistake changes results
  or costs a run exit per clear.
- The handler framework's bookkeeping per operation costs 10 times the call site, so the targets for D, E, and
  interrupts are decided by the framework's design (an agenda, precomputed dependents), not by the calling
  convention.

## Commits not kept
The commits this note names that neither main nor memory-access holds (8adac8823 and c6f09d535) were prototypes, spikes,
baselines, or states before a rebase; they weren't kept, and the numbers here stand.
