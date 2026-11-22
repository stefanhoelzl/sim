# Spike: the pinned contract of native code (budget and guest registers in host registers)

Branch `study/rebuild-pinned` (worktree `wt-rebuild-pinned`), from `study/rebuild-backend` 82ec68799. Native backend
only (`SIM_BACKEND=native`), loop regions on (`SIM_REGIONS=on`), gate profile, main thread, Ir = callgrind
instructions per iteration as a difference of two run lengths (10 and 40), unless a row says otherwise. Result files:
`spikes/pinned-results/`. Study code; nothing merges.

## Summary
- Guest-state traffic is 22-29 % of generated code on the compute rows (16 % p1, 7.5 % s2), and more than half of it
  is stores of the four flags. The budget is 7-11 % and already at its minimum instruction count.
- (a) The register budget saves no instructions (the same 1.5 per entry). It costs +1 Ir per slow call for the
  store, +1 more for the reload after the call, and +7 Ir per unchained dispatch (the stub). It adds about 5 000
  macro-fused pairs per s1 iteration (+31 %). The +10 % lesson does not recur: s1 +0.1 %, s4_startup +0.0 %,
  s3/p3 +0.1 %, Zephyr kernel.timer +0.2 % and Cube GPIO_IOToggle +0.06 % Ir per guest ms. But nothing is gained in
  Ir either, and this noisy host did not settle whether it gains cycles.
- (b) Pinning beats a register-block load or store only when the value is computed in the pin (coalescing; without
  it, pins cost +1.4 to +2.8 %). Pins compete with the allocator for the 5 callee-saved registers, so the
  gain curve over N is flat or falls after N = 1:
  - pinning the flag N alone gives -1.1 to -2.9 % Ir on the compute rows;
  - the four flags give the same;
  - r0-r3 give -9.3 % on matmult and -6.7 % on huffbench, but +1.1 % on crc32 (+5.6 % with the budget pinned too,
    from spills).
- Correctness: the 88 oracle runs (44 images, compile-first and production, regions on) are byte-identical for every
  variant. So are six Zephyr and Cube images outside the rows (context switch, FPU sharing over 70 s).
  - The machine, GDB, board, core and harness suites show only two failures beyond the native backend's own: both are
    engine counters or profile estimates, from the unchained Cranelift fallback. Guest state is unaffected.
  - The engine jit tests (151) pass at 400 cases under (a), (b) and (a)+(b).
  - The 30 000-case fuzzers: see [Correctness](#correctness).
- Verdict for the design: P7's budget register brings no Ir and an unproven cycle gain. Pinned guest state pays only
  with coalescing and is bounded by register pressure on x86-64 System V. On this host about 2-3 % of Ir is reachable
  with one or two pins, and up to 9 % on single kernels with argument-register pins, which other rows lose.

## Question 1: what share of generated code is guest-state traffic
Method: callgrind `--dump-instr=yes --dump-line=no` on the two run lengths; a study hook in `CodeModule::define`
(`SIM_CODE_LOG`) logs every installed function's host address and bytes; `spikes/pinned/attrib.py` disassembles them
(objdump) and classifies every executed instruction: a memory operand on `r11` (the register block) is guest-state
traffic, split by the `CortexMRegisters` offset; `[rdi+0x10]` and the `jcc` right after it is the budget. Cross-check:
the classified total equals the `jit_guest` bucket of `./x profile` (s1 192 087 of 198 345 main-thread Ir; nothing
executed is left undisassembled on any row). Native, regions on, before any pin:

| Row | generated code | entries (budget tests) | guest loads | guest stores | of them flags N, Z, C, V | budget test and charge |
|---|---:|---:|---:|---:|---:|---:|
| s1_coremark | 192 087 | 9 960 | 12 166 (6.3 %, 1.22/entry) | 31 548 (16.4 %, 3.17/entry) | 18 027 (9.4 %) | 14 974 (7.8 %, 1.50/entry) |
| s5_crc32 | 126 044 | 8 891 | 7 407 (5.9 %) | 29 621 (23.5 %) | 13 330 (10.6 %) | 13 338 (10.6 %) |
| s5_matmult_int | 166 272 | 7 382 | 16 039 (9.6 %) | 31 962 (19.2 %) | 15 523 (9.3 %) | 11 074 (6.7 %) |
| s5_huffbench | 187 167 | 11 042 | 15 652 (8.4 %) | 35 723 (19.1 %) | 21 750 (11.6 %) | 16 564 (8.8 %) |
| p1_uart_tx | 1 013 462 | 53 334 | 26 681 (2.6 %) | 133 300 (13.2 %) | 79 976 (7.9 %) | 80 009 (7.9 %) |
| s2_const_mmio | 1 616 329 | 11 034 | 33 099 (2.0 %) | 88 263 (5.5 %) | 5 517 (0.3 %) | 16 552 (1.0 %) |
| s3_timer | 22 800 | 1 100 | 300 (1.3 %) | 1 500 (6.6 %) | 800 | 1 800 (7.9 %) |
| p3_isr_status | 60 613 | 3 101 | 500 (0.8 %) | 6 700 (11.1 %) | 3 300 | 4 803 (7.9 %) |
| dispatch/direct, indirect, unchained | 110 k, 240 k, 170 k | 20 001 | 0, 10 000, 0 | 0 | 0 | 1.5 per entry |

Reading:
- Guest-state traffic is 22-29 % of generated code on the compute rows, 16 % on p1, 7.5 % on s2. More than half of
  the stores are the four flags (N and Z as words, C and V as bytes): nearly every block writes them, few read them.
  Loads are 0.8-2.2 per entry; the hottest registers by row differ (r3, r0, r2, r1, r6, r4); SP and LR are below 0.3 %.
- The budget is 1.5 instructions per entry, already in its shortest Ir form (`sub [rdi+B], n; jl` or
  `cmp; jl; sub`). A register budget has the same instruction count: its gain can only be cycles (fusion, no
  read-modify-write of memory), never Ir.
- Ir ceiling of "no frame traffic" (all guest loads and stores and the budget gone, from the table, not a build): s1
  -30 %, crc32 -40 %, matmult -36 %, huffbench -36 %, p1 -24 %, s2 -9 %. An incorrect build that drops the traffic
  was not run for cycles: without the stores the guest program diverges (loops never end), so its cycles mean nothing.
  The realistic ceiling is lower: x86 is two-address, so a load of a source register becomes a register move where the
  value is then overwritten, and a store becomes a move unless the value can be computed in the pin.

## What was built
All of it is in `crates/sim-engine/src/lower/native/pin.rs`, the allocator, the selection of `GetReg`/`SetReg`, the
slow-call site, and the code module. Each part can be switched by an environment variable that is read once:
- (a) `SIM_PIN_BUDGET=1`: the budget lives in `r15`. The entry and region-head check is `sub r15, n; jl` or
  `cmp r15, n; jl; sub r15, n` (register form, fuses), and the refunds are `add r15, n`. A slow call stores it to the
  frame before the call. The trampoline reads it for the instant: `(deadline - budget - rest) * period`. It reloads
  it after the call; `SIM_PIN_RELOAD=0` turns the reload off. The "reload" variant measured is reload at the call
  site; the other option, a handler that writes back through the frame and a reload only on a non-continue status,
  needs a status kind the legacy trampolines lack and isn't built.
- (b) `SIM_PIN_REGS=off:width,...`: up to 4 register-block slots (5 without (a)) in `rbx`, `r12`, `r13`, `r14`,
  (`r15`), zero-extended, removed from the allocator.
  - A `GetReg` is aliased (it emits nothing; the value is the pin) when no write of the slot and no helper lies before
    its last use. Otherwise it emits `mov d, pin`.
  - A `SetReg` is coalesced (the value is computed in the pin) under four conditions: its def is a pure op; nothing
    between the def and the `SetReg` branches, joins, accesses memory, calls a helper, or touches the slot; no alias of
    the old value lives past the def; no write or helper comes before the value's last use. Otherwise it emits
    `mov pin, v`. `SIM_PIN_COALESCE=0` turns coalescing off.
  - The pin map is given by slot offsets in the environment variable, not yet by the ISA through the IR.
- (c) The sync points:
  - **Native entry stub** (System V): saves the taken registers, loads the pins and the budget from the frame, calls
    the block, stores them back once on return. Every exit, the dispatcher, the interpreter, `Resume`, single step,
    snapshots and the debugger see the frame, because all of them run outside `Runtime::enter`. Exits cost nothing per
    site. `CodeModule::entry` picks the stub per handle (`CodeHandle::native`).
  - **Helper calls**: every pin is stored before the call and reloaded after it, from the register block's address
    after the call, because a callback may move the block. This is conservative: a helper "may read and write any guest
    state" (`Env::helper`). MRS reads APSR and SP, MSR may write r13, FpCheck writes state.
  - **Memory slow paths** store the budget only: their handlers read the privilege (`CONTROL`, mode), not a pin
    candidate (executor.rs:876). The oracle confirms it on the 44 images.
  - **Native and Cranelift code are never chained**: a Cranelift fallback block (image formula, 17 of 4 400 blocks)
    is compiled without chaining, and `CodeModule::link` leaves the cells of Cranelift blocks unlinked. So every
    boundary goes through the dispatcher. The image formula natively (estimated at 150 lines in the backend spike) is
    not built.
  - **Resume exits**: `stop::Track` assumes a reread register still holds its value. Pinned values stay valid: there
    is no reload except at helper calls, and an alias never spans a helper. The `resume::*` tests pass.
- Study only: the `SIM_CODE_LOG` hook (address and bytes of every installed function) and allocation counters
  (`native-alloc` line of `SIM_NATIVE_STATS`).
- Lines: 408 added, 17 removed (`git diff` over `crates/`). Of them, `pin.rs` is 178 (with comments), the
  allocator's alias and coalesce pass 85, the code module 58 (40 of them the stub selection and the code log), and the
  sites 60.

## Q2: Ir per iteration, main thread, regions on (`pin2-*` profiles, final code)
F1 = N; F2 = N, Z; F3 = N, Z, C; F4 = N, Z, C, V; A4 = r0-r3. Changes are against native base.

| Row | base | a (budget) | bF1 | bF2 | bF4 | bF4, no coalescing | bA4 |
|---|---:|---:|---:|---:|---:|---:|---:|
| s1_coremark | 198 143 | +0.11 % | -1.86 % | -1.66 % | -2.05 % | +1.41 % | -3.08 % |
| s5_crc32 | 132 604 | 0.00 % | -1.12 % | -1.11 % | -1.11 % | +0.01 % | +1.12 % |
| s5_matmult_int | 173 717 | -0.01 % | -2.51 % | -2.50 % | -2.48 % | +1.96 % | -9.28 % |
| s5_huffbench | 199 928 | -0.02 % | -2.93 % | -3.16 % | -2.87 % | +2.79 % | -6.65 % |
| p1_uart_tx | 5 429 455 | +0.98 % | -0.49 % | -0.49 % | -0.48 % | +0.01 % | -0.98 % |
| s2_const_mmio | 43 302 972 | +0.23 % | -0.01 % | -0.01 % | -0.23 % | -0.22 % | -0.50 % |
| s3_timer | 3 366 452 | +0.10 % | +0.08 % | +0.17 % | +0.29 % | +0.30 % | +0.29 % |
| p3_isr_status | 4 221 741 | +0.12 % | +0.05 % | +0.11 % | +0.21 % | +0.24 % | +0.20 % |
| s4_startup (production) | 14 434 000 | 0.00 % | 0.00 % | 0.00 % | 0.00 % | 0.00 % | 0.00 % |
| s4_startup.compile | 23 780 605 | +0.32 % | +0.63 % | +0.96 % | +1.40 % | +0.52 % | +0.96 % |
| dispatch/direct, indirect (chained) | 110 273, 240 273 | 0 | 0 | 0 | 0 | 0 | 0 |
| dispatch/unchained, Ir per transition | 149.0 | +7 | +7 | +13 | +21 | +21 | +21 |
| interpreted/direct_flash | 2 320 291 | 0 | 0 | 0 | 0 | 0 | 0 |

With the budget pinned too (N = 0..4 is the sweep of item 5, from `a` to `abF4`):

| Row | abF1 | abF2 | abF3 | abF4 | abA4 |
|---|---:|---:|---:|---:|---:|
| s1_coremark | -1.76 % | -1.63 % | -1.57 % | -0.04 % | -1.92 % |
| s5_crc32 | -1.10 % | -1.12 % | -1.10 % | -1.10 % | +5.60 % |
| s5_matmult_int | -2.49 % | -2.50 % | -2.48 % | +3.55 % | -7.14 % |
| s5_huffbench | -2.87 % | -2.99 % | -2.58 % | -1.22 % | -5.15 % |
| p1_uart_tx | +0.50 % | +0.50 % | +0.50 % | +0.50 % | +0.01 % |
| s2_const_mmio | +0.22 % | +0.22 % | 0.00 % | 0.00 % | -0.27 % |
| s3_timer, p3_isr_status | +0.17, +0.16 % | +0.21, +0.19 % | +0.29, +0.25 % | +0.33, +0.28 % | +0.33, +0.28 % |
| s4_startup.compile | +0.80 % | +1.18 % | +1.42 % | +1.83 % | +1.37 % |
| unchained, Ir per transition | +13 | +15 | +21 | +23 | +23 |

Spills and pushes per N (static, every allocation over the 44 oracle images, regions on; `allocstats.txt`):

| Variant | taken callee-saved | allocations with a spill slot | callee-saved pushes per allocation | coalesced `SetReg`s | aliased `GetReg`s |
|---|---:|---:|---:|---:|---:|
| base | 0 | 1.7 % | 0.59 | - | - |
| a | 1 | 2.8 % | 0.56 | - | - |
| abF1 | 2 | 4.9 % | 0.43 | 2 581 | 6 |
| bF2 | 2 | 4.9 % | 0.42 | 2 623 | 155 |
| abF2 | 3 | 8.6 % | 0.34 | 2 572 | 146 |
| abF3, bF4 | 4 | 11.2 % | 0.21, 0.20 | 4 683, 6 715 | 135, 117 |
| bA4 | 4 | 10.6 % | 0.13 | 3 644 | 5 851 |
| abF4, abA4 | 5 | 20.2 %, 13.0 % | 0 | 7 034, 3 515 | 143, 5 597 |

Where the cycles go, from the attribution of the pinned builds (`q1-attribution-*.txt`):
- bF4 removes 18 000 flag stores per s1 iteration, but adds about 14 400 register moves. The N and Z words are
  usually the same value as the destination register, so only one of the three writes can be coalesced.
- abA4 halves the loads (s1 12 166 to 5 599) and cuts the stores by a fifth. It adds spill traffic: 5 511 on s1,
  7 401 on crc32 (where it loses), 4 648 on matmult.
- On crc32, "other" grows from 74 k to 87 k: a source register loaded into a scratch register becomes a move from the
  pin, because x86 is two-address.

## Q2: hardware counters (perf stat, user space, one core, 5 interleaved rounds, steady state 21 000 - 1 000 iterations)
| per iteration | s1 base | a | bF4 | bA4 | abA4 | matmult base | a | bF4 | bA4 | abA4 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| instructions | 200 758 | +0.1 % | -2.0 % | -2.9 % | -1.8 % | 173 231 | 0.0 % | -2.5 % | -9.3 % | -7.1 % |
| macro-fused pairs | 16 303 | **+31 %** | +0.6 % | +0.2 % | +30 % | 14 030 | **+26 %** | -0.1 % | +0.1 % | +24 % |
| backend-stall slots | 100 088 | -3 % | -12 % | -21 % | -27 % | 70 883 | -17 % | -59 % | -76 % | -62 % |
| cycles | 90 025 | -10 % | -31 % | -22 % | -11 % | 63 662 | -9 % | -17 % | -41 % | -20 % |
| SMT-contention slots | 143 233 | -63 % | -84 % | -36 % | -18 % | 140 355 | -27 % | -38 % | -65 % | -20 % |

- The load average was 20-22 during these rounds (30-44 during the first 3 rounds, `pstat-r1.tsv`). The sibling
  hyperthread of the pinned core was busy: the contention slots are of the order of the cycles and differ by variant.
  So the cycle column measures the host, not the code, and **no cycle gain is established**. One rough reading
  subtracts contention slots / 6 from the cycles: then matmult bA4 is -26 % and bF4 -5 %, and (a) is unchanged (+1 %).
- Solid: instructions, fused pairs (+1 pair per budget test of the `cmp` form) and the lower backend stalls (fewer
  register-block round trips). A quiet-host rerun is still owed: `pstat.sh`, about 10 minutes.

## Real-firmware guard (Ir of the main thread per guest ms, (150 ms - 50 ms) / 100, production)
| Image | base | a | bF4 | abF2 | abA4 |
|---|---:|---:|---:|---:|---:|
| Zephyr kernel.timer | 16 880 304 | +0.20 % | +0.50 % | +0.41 % | +0.55 % |
| Cube GPIO_IOToggle | 1 175 707 | +0.06 % | -3.59 % | -2.04 % | -3.16 % |

- kernel.timer isn't idle: 14.7 M of 16 M possible cycles run in 100 ms, at 115 Ir per guest cycle. That comes from
  3 050 helper calls and 2 000 slow loads per guest ms. Its extra cost is the conservative helper sync (8 Ir per call
  under F4, about 24 k Ir per guest ms, 0.15 %) plus the stub on unchained dispatches.
- GPIO_IOToggle is a chained polling loop at 7.4 Ir per guest cycle.
- Console and core state are identical in every variant. The run counters differ only where the real worker thread
  does under valgrind (`interpreted`, `chained`).

## The +10 % lesson (FAILED_APPROACHES.md "Cycle budget in a host register")
It does not apply here, for the reason it named. With Cranelift, the budget as a tail-call argument made every cold
exit and every slow call store it, and the entry heavier. With an own backend:
- the pin is no argument;
- exits store nothing (one store per dispatch, in the stub);
- a slow call pays 1 Ir (store) or 2 (store and reload);
- the entry has the same instruction count.

Measured: s1 +0.1 %, s4_startup +0.0 %, s4_startup.compile +0.3 %, s3 +0.1 %, p1 +1.0 % (2 Ir by 26 600 slow calls),
p1 +0.5 % without the reload, and real firmware +0.06 to +0.2 %. The other half of the lesson holds: the register
budget saves no frame load worth having in Ir, because `sub [mem], imm; jl` is already two instructions.

## Item 10: the closing reasons of 2026-10-29, against an own backend
- "The Tail convention has 6 integer argument registers": doesn't apply. Pins are callee-saved registers outside any
  convention. The limit that replaces it is register pressure: 9 allocatable registers, minus the pins. The spill
  table above shows it: from N = 3 on, spills cost more than the pins save on some rows.
- "Stores at exits and slow calls": exits store nothing; slow calls store 1 to 2 Ir. That half doesn't hold.
- "Flags SSA only inside regions": the flags were pinned across units here (F1-F4). They give -1.1 to -2.9 %, all of
  it from N. Lazy flags (compute only at the exits that read them) are not tried.
- "Promotion inside regions at best -3 %": not measured separately. Native allocates each region member alone, so the
  figures above are the cross-unit pins in singles and regions together. In-region promotion is a separate build.

## Item 9: hosts
On System V, with `rbp` kept as the frame pointer, 5 callee-saved registers remain. The budget takes one, so N <= 4.
The gain curve is flat from N = 1 (flags) and falls on some rows from N = 3 (pressure).
- **Windows x64**: rbx, rbp, rdi, rsi and r12-r15 are callee-saved, and native keeps the frame in `rdi`. That leaves
  the budget plus 5, but only 4 caller-saved registers outside rax, rcx and rdx, so pressure is worse. Expect the same
  flat curve.
- **arm64**: x19-x28 are callee-saved, x29 is the frame pointer, x18 is reserved, and 18 caller-saved registers
  remain. With the budget and two frame and block pointers there, 7 guest pins fit without pressure. The
  argument-register gain (matmult -9 %) would not be paid for by spills there. That is an estimate, not measured.

## Correctness
- Engine jit tests: 151/151 at the default 400 cases under (a), (b) with test pins (slot 0, I32, which every helper
  writes and reads; an I1 flag; an I16; an I64), and (a)+(b).
  - These include `chain::runs_split_at_every_cycle_match_one_run`, `budget::split_runs_match_one_run`,
    `chain::fuzz_programs_regions` and `resume::*`.
  - The fuzzer's helpers read every register slot, write slot 0 and move the register block on every call. That is
    the mid-block helper case of item 2 for a pinned slot.
- 30 000-case fuzzers (release), under each of (a), (b) and (a)+(b):
  - `diff::jit_matches_the_evaluator`, both `fuzz::` tests and `chain::fuzz_programs_regions` pass;
  - `chain::fuzz_programs` fails with the known minimal case ("instruction at 0x2000fff8 costs 256 cycles",
    `max_block_instrs: 2`, regions off). That is the backend spike's pre-existing defect, which Cranelift fails alike
    (`t30k-*.log`).
- Cross-backend oracle, 44 board images × compile-first and production with native regions: Cranelift, native, a,
  bF4, abF4 and abA4 are byte-identical over 88 runs. That covers registers, all of SRAM, time, cycles, counters,
  semihosting and blocks. The images have 17 Cranelift fallback blocks, so the unchained native-to-Cranelift boundary
  runs.
- Outside the rows, through `u585-full`: Zephyr arch.arm.swap.common, swap.common.fpu_sharing,
  kernel.fpu_sharing.generic.arm (70 s), arch.arm.interrupt, kernel.timer (300 ms) and Cube GPIO_IOToggle (650 ms).
  Console and stats, without the worker-timing counters, are identical for Cranelift, native, abF4 and abA4, and the
  ztest images report success. They aren't among the 44 oracle images.
- Suites `sim-machine`, `sim-gdb`, `sim-board-stm32u585`, `sim-board-armcm33`, `sim-cortex-m` and `sim-harness`
  (gate profile). They cover split runs, every engine configuration against `compile_first()`, GDB stop, register
  write and continue, single step, snapshots and the L1 vectors.
  - Native: 1 failure, `recorder_tests::prof1_11` (profile figures differ by backend, as `prof1_12`/`13` did before).
  - abF4 and abA4: that one plus two more, both consequences of the unchained fallback and of changed hot instruction
    counts, not of guest state:
    - `image_formulas::a_full_recorder_books_every_counter_read_at_its_own_pc`: the run counter `chained` is 298
      under the full recorder (all native) and 0 under the counting recorder (the formula block on Cranelift,
      unchained);
    - `profile_calibration` s3_timer: an estimated share is 7.2 pp off, over the 5 pp limit.

  Building the image formula natively removes the first; the second needs the estimate recalibrated.

## Not measured or not built, and why
- Per-helper read and write sets in the IR (item 2): not built. Every helper syncs every pin, which costs 2N Ir per
  helper call, measured as 0.15 % on kernel.timer. Declared sets would remove it for the pure FP helpers, CPS, SEV and
  StackCheck.
- Pin map from the ISA through the IR (item 6), per-unit pin sets with shuffles on chain edges, pins in caller-saved
  registers saved around cold calls, and the page-table pointer as a pin (item 5): not built, for the time box.
- Choice of registers (item 6): F (the flags) is a static ISA rule, since nearly every flag-setting instruction
  writes them. It was validated outside the rows: GPIO_IOToggle -3.6 % and the images above. A (r0-r3, the AAPCS
  argument registers) is an ABI rule; it wins on two kernels and loses on crc32. No corpus-wide count was made.
- Stall, posted and due answers, the latency word, and their tests (item 4): the legacy trampolines have no such kinds
  (as in the backend spike). The decision for the design follows from the measurement:
  - store the budget before each call (1 Ir, cold except on `Path::Slow`), instead of a fifth handler argument
    (Windows x64 has 4 register arguments);
  - reload it only on a non-continue status, which costs nothing on the hot path, once a "due" or "stall" kind exists;
  - the pin is the one source of truth between calls, and the frame word during a call and outside `enter`.
- The "no frame traffic" ceiling in cycles: an incorrect build diverges the guest, so only the Ir ceiling (from the
  attribution) is given.
- A Thumb dispatch figure: the stub cost per unchained dispatch is ISA-independent (+7 to +23 Ir, the toy row). s1 has
  9 960 entries per iteration, almost all chained; chained transitions cost nothing extra.
- The image formula natively, and in-region promotion separately (item 10): not built.
- Cycles on a quiet host: the host's load stayed at 20 or more all session.
