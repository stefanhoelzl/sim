# Spike: how the flags N, Z, C, V are represented between and within compiled units

Branch `study/rebuild-flags` (worktree `wt-rebuild-flags`), from `study/rebuild-pinned` 8adac8823. Native backend
(`SIM_BACKEND=native`), loop regions on, gate profile, main thread, Ir = callgrind instructions per iteration as the
difference of two run lengths (10 and 40), as in the pinned spike. Commits 7a81402a4 and 8bd8825a4 (code and
scripts; base, lazy, sink, ceiling and N-pin columns built from the first, lazy2 from the second, which differs
only under `SIM_FLAG_LAZY=2`). Result files: `spikes/flags-results/`. Study code; nothing merges. The reviewer's
added cases are folded in where the time box held them; [Not built](#not-built-and-why) lists the rest.

## Summary
- **Flags almost never cross a unit.** On every integer row, 0 flag loads execute in generated code; 95-100 % of
  the flag stores are live-out stores at unit ends, and every one of them is overwritten by a later unit before
  anything reads it (17 134 of 17 138 per iteration on CoreMark). Only s5_nbody reads flags across units
  (VMRS APSR_nzcv, 1 693 per iteration, 9 %); s3_timer and p3 hand them to the runtime (WFI, interrupts).
- **Ceiling of that deadness** (an unsound build that stores no live-out flag): -8.7 % Ir on CoreMark, -7.8 %
  crc32, -8.5 % matmult, -10.4 % huffbench, -1.5 % p1. That is the whole prize of any cross-unit scheme.
- **A sound cross-unit scheme reaches only part of it.** A successor may leave (budget exit at its entry, a fault or
  stop at an access, an IT branch) before it overwrites the flags, and those exits need them (xPSR stacking, split
  runs). Only 36 % (CoreMark), 0 % (crc32), 5 % (matmult), 40 % (huffbench) of the dead stores are killed before
  the successor's first access, helper or branch, after a direct edge. Liveness hints were not built.
- **Within the unit, conditions from operands pay more than any storage form:** "lazy conditions" (a condition
  after CMP/SUBS reads the subtraction's operands, one fused compare) gives -1.7 % CoreMark, -4.1 % huffbench,
  -2.9 % nbody, 0 to +0.25 % crc32/matmult, with the state contract unchanged. With the N pin: -3.9 %, -7.2 %,
  -5.4 %. With the IT skip as an inverse compare too (`SIM_FLAG_LAZY=2`): -2.1 %, -6.1 %, -3.5 %, and with the
  N pin -4.6 %, -9.2 %, -6.0 %.
- **Sinking in-unit flag stores into the cold slow paths:** only 0-22 % of the stores are in-unit; -0.2 % CoreMark,
  -1.1 % crc32, and +2.6 % compile (the study's quadratic window scan).
- **Packed and the lazy operand record were priced on paper, not built** (results below): both change the cost of
  stores that are dead anyway. Packed pays on arm64 (2 instructions for a full write, 3 for any reader); on x86-64
  it saves 0-1 instructions per full write (the C and V values stay, the conditions read them) and loses 4-5 per
  NZ or NZC write (crc32 has 67 % of those, p1 100 %). The operand record stores as many words as today and
  cannot hold a partial update.
- Correctness: 151/151 engine jit tests and the 30 000-case fuzzers under the sink (after one fix); 88 oracle runs
  byte-identical for native, lazy, lazy2, sink, both, and the lazy front end under Cranelift; five Zephyr and Cube
  images identical; the machine, GDB, board, core and harness suites show only the native backend's known failure.

- Verdict for the design: keep the representation (N, Z result words, C, V bytes; one canonical state for every
  reader) and spend the effort where the measurement points: conditions from the operands within the unit
  (front end, no contract change), the N pin, and then a sound cross-unit kill hint whose reach is 0-40 % of the
  dead stores. Packed NZCV is an arm64 question, not an x86-64 one; the QEMU-style operand record loses here.
- Guard: GPIO_IOToggle -2.4 % (lazy2) to -3.6 % (lazy2+sink) Ir per guest ms, kernel.timer -0.05 %.

## What was built
All switchable, each read once from the environment:
- `SIM_FLAG_TRACE=1` (measurement): every emitted flag store and load in native code updates counters and a shadow
  word per flag (`lower/native/flags.rs`). A store with no unconditional overwrite later in its unit is live-out;
  the next store of the flag counts it dead across units, a load counts it read, a helper call or the return of
  `Runtime::enter` (dispatcher, interpreter, exceptions, debugger) counts it as reaching the runtime. The flag slots
  are the Thumb layout's N, Z, C, V (offsets 216, 220, 226, 227; `SIM_FLAG_SLOTS` for the fuzzers' slots).
- `SIM_FLAG_SINK=1` (lazy within the unit, the store side): a flag store that the dead pass keeps only because
  memory accesses lie before its overwrite (`sim-ir/src/passes.rs:219-221`) is not emitted where it stands; each
  access in that window stores it in its cold slow path before the call, and a constant-fault exit before its
  jump. Not sunk: a window with a hot slow call (`Path::Slow`, a helper), a branch or label, or a read of the slot,
  and a pinned slot. The value stays live up to the window's last access (register pressure is real, not modeled).
- `SIM_FLAG_LAZY=1` (lazy within the unit, the read side, in the Thumb front end): after CMP/SUBS/RSBS (and
  `CMP Rn, #0`), the emitter keeps the subtraction's operands and the four values it put into N, Z, C, V. A
  condition other than MI, PL, VS, VC becomes one compare of the operands (EQ `a == b`, HI `a >u b`, GE
  `a >=s b`, ...) while the cache still holds exactly those four values; the record needs no invalidation of its
  own (an IT region, a helper, or any flag write breaks the identity). The flag stores stay as they are, so every
  reader of the state sees the same values: the IR and the state contract do not change.
- `SIM_FLAG_LAZY=2`: also the skip branch of an IT region as the inverse compare, instead of `NOT` of the
  condition, so the backend fuses it into `cmp; jcc`.
- `SIM_FLAG_CEIL=direct|all` (not correct, measurement only): no live-out flag store in blocks that end in a direct
  edge (`direct`) or in all blocks; the ceiling of perfect cross-unit hints.
- Lines: 479 added, 4 removed over `crates/` (`git diff 8adac8823..`): flags.rs about 290 with comments, backend
  sites 60, front end 120, the fuzzers' regression seeds 3.

## Q3: where the flag stores go (trace, per iteration)
| Row | unit entries | flag stores | per entry | live-out | in-unit, kept by an access | dead across units (of live-out) | read by a later unit | reach the runtime | flag loads |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| s1_coremark | 5 013 | 18 027 | 3.60 | 17 138 (95 %) | 889 (5 %) | 17 134 (100 %) | 0 | 4 | 0 |
| s5_crc32 | 4 445 | 13 330 | 3.00 | 10 370 (78 %) | 2 960 (22 %) | 10 366 (100 %) | 0 | 3 | 0 |
| s5_matmult_int | 3 691 | 15 523 | 4.21 | 14 756 (95 %) | 767 (5 %) | 14 752 (100 %) | 0 | 4 | 0 |
| s5_huffbench | 5 521 | 21 749 | 3.94 | 20 663 (95 %) | 1 087 (5 %) | 20 659 (100 %) | 0 | 4 | 0 |
| s5_nbody | 4 527 | 19 530 | 4.31 | 19 530 (100 %) | 0 | 17 833 (91 %) | 1 693 (9 %) | 3 | 1 749 |
| p1_uart_tx | 26 659 | 79 987 | 3.00 | 79 987 (100 %) | 0 | 79 938 (100 %) | 0 | 49 | 0 |
| s2_const_mmio | 5 516 | 22 066 | 4.00 | 22 066 (100 %) | 0 | 22 062 (100 %) | 0 | 4 | 0 |
| s3_timer | 600 | 800 | 1.33 | 800 (100 %) | 0 | 0 | 0 | 400 (50 %) | 0 |
| p3_isr_status | 1 600 | 3 500 | 2.19 | 3 500 (100 %) | 0 | 2 400 (69 %) | 0 | 1 100 (31 %) | 0 |
| p4_gpio_bitbang | 11 428 | 45 711 | 4.00 | 45 711 (100 %) | 0 | 45 707 (100 %) | 0 | 4 | 0 |

The flag stores of the pinned spike's attribution (s1 18 027, crc32 13 330, matmult 15 523, huffbench 21 750)
match these counts. "In-unit" stores are all sinkable by the rule above.

Which dead stores a sound hint could remove (`trace.md`, second table):

| Row | dead across units | predecessor ended indirectly | killed before any exit of the successor | of them after a direct edge (hint candidates) |
|---|---:|---:|---:|---:|
| s1_coremark | 17 134 | 227 (1 %) | 6 244 (36 %) | 6 140 (36 %) |
| s5_crc32 | 10 366 | 4 439 (43 %) | 2 968 (29 %) | 9 (0 %) |
| s5_matmult_int | 14 752 | 0 | 796 (5 %) | 796 (5 %) |
| s5_huffbench | 20 659 | 0 | 8 169 (40 %) | 8 169 (40 %) |
| p1_uart_tx | 79 938 | 0 | 0 | 0 |
| p4_gpio_bitbang | 45 707 | 0 | 45 707 (100 %) | 45 707 (100 %) |

"Before any exit" means before the successor's first access, helper, branch or label; it ignores the budget check
at the successor's entry, which is an exit too (see [Hints](#q4-liveness-hints-across-chained-units)).

### Which flags each instruction's surviving stores write (dynamic, % of flag-storing instructions)
| Row | executed | NZ | NZC | NZCV | other (C, V, CV) |
|---|---:|---:|---:|---:|---:|
| s1_coremark | 4 669 | 5.2 | 2.4 | 92.0 | 0.5 |
| s5_crc32 | 4 443 | 33.3 | 33.3 | 33.3 | 0 |
| s5_matmult_int | 3 945 | 3.2 | 0 | 96.8 | 0 |
| s5_huffbench | 5 935 | 10.6 | 3.1 | 83.2 | 3.2 |
| s5_nbody | 5 865 | 16.2 | 24.2 | 55.9 | 3.7 |
| p1_uart_tx | 26 659 | 0 | 100 | 0 | 0 |
| p3_isr_status | 1 100 | 0 | 81.8 | 18.2 | 0 |
| s2, s3, p4 | | 0 | 0 | 100 | 0 |

This is the set after the dead pass (what storage pays for), not the instruction's architectural write set; the
pre-pass mix by instruction class was not counted. Partial writes (NZ, NZC) are a third of crc32, 40 % of nbody
and all of p1.

## Ir per iteration (main thread; `ir-batch1.md`, `ir-batch2.md`)
bF1 = the pinned spike's N pin; ceild/ceila = the unsound ceiling (direct edges / all blocks).

| Row | base | bF1 | lazy | sink | lazy+sink | lazy+bF1 | ceild | ceila | lazy+ceila |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| s1_coremark | 198 210 | -1.87 % | -1.74 % | -0.21 % | -2.06 % | -3.87 % | -8.50 % | -8.72 % | -10.45 % |
| s5_crc32 | 132 598 | -1.13 % | +0.02 % | -1.12 % | -1.10 % | -1.11 % | -4.46 % | -7.81 % | -7.81 % |
| s5_matmult_int | 173 659 | -2.45 % | +0.25 % | -0.16 % | -0.05 % | -2.31 % | -8.47 % | -8.47 % | -8.27 % |
| s5_huffbench | 199 886 | -2.98 % | -4.05 % | -0.16 % | -4.48 % | -7.20 % | -10.35 % | -10.38 % | -14.40 % |
| s5_nbody | 264 913 | -2.32 % | -2.90 % | +0.03 % | -2.89 % | -5.37 % | invalid | invalid | invalid |
| p1_uart_tx | 5 429 567 | -0.49 % | 0.00 % | 0.00 % | 0.00 % | -0.49 % | -1.47 % | -1.47 % | -1.47 % |
| s2_const_mmio | 43 302 986 | -0.01 % | 0.00 % | 0.00 % | 0.00 % | -0.01 % | -0.05 % | -0.05 % | -0.05 % |
| s3_timer | 3 369 262 | +0.08 % | 0.00 % | 0.00 % | 0.00 % | +0.08 % | -0.01 % | -0.02 % | -0.02 % |
| p3_isr_status | 4 224 542 | +0.05 % | 0.00 % | 0.00 % | 0.00 % | +0.05 % | -0.08 % | -0.08 % | -0.08 % |
| p4_gpio_bitbang | 42 458 155 | -0.08 % | 0.00 % | 0.00 % | 0.00 % | -0.08 % | -0.11 % | -0.11 % | -0.11 % |
| s4_startup.compile | 23 837 561 | +0.76 % | -0.03 % | +2.57 % | +2.20 % | +0.51 % | +2.22 % | +2.17 % | +1.91 % |

- The ceiling runs of nbody diverge (it reads flags across units: 637 translations become 165); every other ceiling
  row runs the same translations and interpreted instructions as base, so its Ir is meaningful. It is a ceiling,
  not a design: its state at exits is wrong.
- Compile cost: the sink and ceiling columns pay the study's flag analysis (a forward scan per flag store and six
  vectors per block, +2.2-2.6 %); a design would compute the windows in the dead pass, linearly. Lazy costs
  nothing at compile (-0.03 %).
- Code bytes (`code-bytes.txt`): lazy -0.37 % on CoreMark (996 831 against 1 000 557), sink +0.07 %, ceiling
  -0.74 %.
- Per unit entry on CoreMark: 3.60 flag stores, 0 flag loads today; lazy changes neither (the stores stay);
  the ceiling removes 3.42.

Why lazy costs on matmult (+0.25 %): the subtraction's operand stays live up to the condition, so the C value
moves
to a callee-saved register (a push and pop per unit, seen in the dump of block 0x0800065e), and the IT-region skip
stays `setbe; movzx; xor; test; jne` because it reads `NOT cond`; `SIM_FLAG_LAZY=2` removes the latter.

### Lazy 2: the IT skip as an inverse compare
| Row | lazy | lazy2 | lazy2+sink | lazy2+bF1 | lazy2+ceila |
|---|---:|---:|---:|---:|---:|
| s1_coremark | -1.74 % | -2.07 % | -2.60 % | -4.56 % | -10.84 % |
| s5_crc32 | +0.02 % | +0.01 % | -1.10 % | -1.11 % | -7.81 % |
| s5_matmult_int | +0.25 % | +0.26 % | -0.03 % | -2.31 % | -8.23 % |
| s5_huffbench | -4.05 % | -6.05 % | -6.56 % | -9.24 % | -16.47 % |
| s5_nbody | -2.90 % | -3.49 % | -3.46 % | -6.00 % | invalid |
| p1, s2, s3, p3, p4 | 0.00 % | 0.00 % | 0.00 % | as bF1 | as ceila |
| s4_startup.compile | -0.03 % | -0.04 % | +2.19 % | +0.50 % | +1.90 % |

The three mechanisms add up: lazy2 and the N pin are independent (-4.6 % CoreMark, -9.2 % huffbench, -6.0 %
nbody); lazy2 with the ceiling is -10.8 % and -16.5 %. lazy2 code bytes on CoreMark: `code-bytes.txt`.

## Q4: liveness hints across chained units
Not built: item 3's measurement doesn't support it. A sound hint needs the successor to overwrite all four flags
before any exit, and its entry has one: the budget check (an interrupt taken there stacks xPSR,
`sim-cortex-m/src/exception.rs:478`, and a split run must see the state). A design that keeps it sound:
- the hinted predecessor runs the successor's budget test itself and jumps past the successor's own check (a
  second entry per block, or the check moved to the edge), its cold path storing the flags and exiting;
- the hint is derived statically when the cell is linked, from the linked successor's IR summary (kills NZCV
  before its first access, helper, branch or label), and registered as a dependency: unlinking or invalidating
  the successor (a rewritten block, another `ItState` in the key) drops the hint, either by recompiling the
  predecessor or by a second cell that only hinted edges read;
- a `Branch` terminator needs both successors to kill; indirect exits get no hint.

Its measured reach is the "hint candidates" column: 36 % of CoreMark's dead stores (about a third of the -8.5 %
ceiling, so about -3 %), 40 % of huffbench's, 5 % of matmult's, and none of crc32's or p1's. Tests it would need:
a rewritten successor, a budget exit at the successor's entry, split at every cycle.

## Packed and lazy operands, priced per host (`paper.md`)
Not built: both make the live-out stores cheaper, and the trace shows those stores are dead; the ceiling (-8 to
-10 %) bounds every storage scheme from above, and packing reaches only part of it.

x86-64 (CF after SUB/CMP is the inverted borrow), instructions after the ALU op for one live-out write:

| write | today: N, Z words, C, V bytes | packed AX image (`lahf`, `seto`, Arm carry) | lazy operand record |
|---|---|---|---|
| CMP/SUBS, all four | 8 (`seto`, `cmp`, `setae`, `movzx`, 4 stores) | 4 (`cmc`, `lahf`, `seto al`, one store; `rax` free, flags still live) | 4 stores (kind, a, b, res) |
| ADDS/CMN, all four | 8 | 3 | 4 |
| NZ only (MOVS, ANDS, MULS) | 2 | 7 (`test`, `lahf`, read-modify-write of C) | materialize C, V of the old record (5-10), then 2 |
| NZC (shifter carry) | 3 | 7-8 | as NZ |
| reader EQ/NE | 2 | 2 (`test byte`, `jcc`) | 4-10 (branch on kind or materialize) |
| reader GE/LT/GT/LE | 5-6 | 4 (`add al, 0x7f`, `sahf`, `jcc`) | 6-10 |

arm64 (NZCV is the APSR layout, Arm carry polarity): a full write is `subs; mrs x, nzcv; str` (2 after the op,
today 6); an NZ write a read-modify-write (4, today 2); any reader `ldr; msr nzcv; b.cond` (3).

The "today" column counts the C and V materialization, but the measurement says it stays: the ceiling removes
17 300 Ir per CoreMark iteration for 17 138 live-out stores, 1.0 Ir per store, because the conditions inside the
unit read the same C and V values. So the real flag-only cost today is the 4 stores of a full write, and x86-64
packed (3-4 instructions) saves 0-1 per full write and loses 4-5 per partial write: CoreMark about -2 000 Ir
(-1 %: 4 300 full writes, 360 partial), crc32 about +12 000 (+9 %: 2 960 of its 4 440 writes are NZ or NZC), p1
about +120 000 (+2 %, all NZC). On arm64
packed saves 4 per full write and loses 2 per partial one. These are paper figures on stores the ceiling removes
for nothing.

The operand record ("lazy" as the brief defines it):
- it stores as many words as today (kind, two operands, the result) and saves only the `setcc` work;
- it cannot hold N, Z from one operation and C from another: each NZ or NZC write materializes the old record's C
  and V first, which is a third of crc32 and all of p1;
- N and Z in one result word lose `N = Z = 1`, which MSR, exception return and the debugger reach
  (`FAILED_APPROACHES.md:229`); the record needs a kind for explicit flags, and every reader branches on it.

It must materialize at: helper calls (MRS reads APSR, `translate/ctrl.rs:60-72`; MSR writes it; VMRS APSR_nzcv
writes NZCV, `translate/fp.rs:183-198`), exception entry and return (`xpsr()` and `set_xpsr_flags`,
`registers.rs:281-305`), every exit to the dispatcher (the interpreter, `Resume` finishing a conditional
instruction, Cranelift fallback blocks on the same frame), GDB, snapshots (one canonical form), and the L5
comparison. Measured cost of those points today: 0-49 flag values per iteration reach the runtime on the integer
rows, 1 693 cross-unit reads on nbody.

## Q, GE and FPSCR
Q and GE stay out of any packed NZCV word: Q is sticky (`Q |= q`, a read-modify-write by nature,
`translate/alu.rs:85-87`), GE is written by SIMD and read by SEL, and MRS assembles the APSR in a helper, which is
cold. Packing them in would turn every NZCV write into a read-modify-write that keeps Q and GE. FPSCR's NZCV stays
in FPSCR; VMRS APSR_nzcv copies it into the four flags (nbody's cross-unit reads). No DSP row exists among the
perf workloads, so this is not measured.

## Correctness
- Engine jit tests: 151/151 under the sink with the fuzzers' slots as flag slots (`SIM_FLAG_SLOTS=0,64,104,112`).
- 30 000-case fuzzers (release) under the sink: the first run failed `diff::jit_matches_the_evaluator` and
  `fuzz::accepted_raw_sequences_match_the_evaluator`: a sunk store's scratch register (`rax`) held the access's
  address in the generic path (`addr_reg`). Fix (the one fix round): the cold store uses `rdx`. After it, both,
  `fuzz::generated_code_stays_in_guest_memory` and `chain::fuzz_programs_regions` pass; `chain::fuzz_programs`
  fails with the known minimal case, not counted. The fuzzers' failing seeds stay in the regression files.
- Cross-backend oracle, 44 board images, compile-first and production, regions on: Cranelift, native, lazy, lazy2,
  sink, lazy+sink, lazy2+sink, lazy+sink+N pin, and the lazy front end under Cranelift (lazy, lazy2) are
  byte-identical (registers with xPSR, all of SRAM, time, cycles, counters, semihosting, blocks, helper calls).
  This compares the lazy front end with the unchanged one on real sequences; the oracle missed the sink's bug,
  which only the fuzzers found.
- Zephyr arch.arm.swap.common, swap.common.fpu_sharing (context switches, xPSR stacked per switch),
  arch.arm.interrupt, kernel.timer and Cube GPIO_IOToggle: console and stats identical for all those variants;
  the ztest suites pass.
- Suites `sim-machine`, `sim-gdb`, `sim-board-stm32u585`, `sim-board-armcm33`, `sim-cortex-m`, `sim-harness`
  (split runs at every cycle, every configuration against `compile_first()`, GDB single step, snapshots, the L1
  vectors, the Thumb chain programs whole and in slices) and `sim-isa-thumb`: native, lazy, sink, lazy+sink and
  lazy2+sink show only `recorder_tests::prof1_11` (the native backend's known profile difference) and, in the gate
  profile, `fp::tests::rounding_a_short_inexact_significand_is_a_bug` (a should-panic test that fails on base
  too). The first sink run also failed four CLI tests that require an empty stderr: the study's report line; it
  now prints only under the trace.
- Not run: a Thumb sequence differential against Unicorn (partial updates, IT blocks with conditional
  flag-setting instructions, ADC/SBC chains across units). The L1 vectors are one instruction per block, so the
  lazy conditions are checked against an independent front end only by the oracle and the firmware.

## Real-firmware guard (Ir of the main thread per guest ms, (150 ms - 50 ms) / 100, production, regions on)
| Image | base | lazy2 | lazy2+sink | bF1 | lazy2+bF1 |
|---|---:|---:|---:|---:|---:|
| Zephyr kernel.timer | 16 901 469 | -0.05 % | -0.05 % | +0.11 % | +0.05 % |
| Cube GPIO_IOToggle | 1 177 349 | -2.41 % | -3.63 % | -1.58 % | -2.97 % |

Console and stats are identical in every variant (`guard.txt`). kernel.timer is dominated by helper calls and slow
loads, where the flags play no part; GPIO_IOToggle is a chained polling loop, where lazy2 and the sink both pay.
A Zephyr context-switch image under callgrind (xPSR stacked per switch) was not measured for Ir; its output is
identical in the oracle runs.

## Not built and why
- Packed NZCV and the lazy operand record: priced on paper above; the stores they shrink are dead, and the
  ceiling bounds them. Building packed at the IR and state-layout level (one state contract for the interpreter,
  `sim_ir::eval`, Resume, Cranelift, the core model, GDB, snapshots) is a design change of its own.
- Liveness hints: the measured reach (0-40 % of the dead stores, after a direct edge, before any exit) and the
  budget exit at the successor's entry make them a two-entry-point design with link-time dependencies; designed
  above, not built.
- The sink's windows in the dead pass (linear) instead of the study's scan: the compile figures above are the
  study's, not a design's.
- The Unicorn sequence differential, an IT-heavy row and a DSP row (Q, GE): not in the time box; no such perf
  workload exists.
- Store-to-load forwarding: Ir alone may not decide. Packed byte and word stores read back as a word stall on
  x86-64; no cycle measurement was made on this loaded host (load average 35-85 during the session).
- arm64 and Windows x64: paper only.
