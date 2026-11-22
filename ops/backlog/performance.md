# Milestone: performance
Goal: run firmware fast: JIT, memory-path and framework speedups, each measured on the bench rows and the firmware suite.

## Topic: jit-perf
- `A-deferred-flags-design`: design study: compute condition flags only at the exits that read them (LF3-like), so flag computations inside a region die; ceiling measured S1 -7.8 %, matmult -15.1 % (no write-back); base branch archive/impl/a-region-flags (SSA-flag plumbing, StateSlot::region_ssa); lesson in FAILED_APPROACHES.md (human 2026-11-02 region-flags close)
- `A-pgo-bolt`: measurement: release build as release, release+PGO (cargo-pgo, llvm-profdata) and release+PGO+BOLT, trained on other workloads than the measured ones; report every bench row, the build time per variant and the Rust vs generated-code split from profiling mode; the gate perf stage stays without PGO; adopting it is the human's decision; it waited for A-profiling-mode (done) (human 2026-10-30 pgo-bolt)
- `A-fp-P4`: A-fp P4, the native FP fast path with a QEMU-hardfloat-style guard, only on measured need
- `A-hybrid-false-sharing`: layout-review #15: pad the `failed` flag in the hybrid Shared struct (CachePadded, hybrid.rs:210) and measure an interleaved ./x bench S4 A/B; the 2026-11-02 quiet window skipped it because no variant existed (from config.quiet_host_queue)
- `A-interp-after-exception`: in machine/p2_timebase every SysTick return lands mid-loop and runs about two interpreted blocks (14 to 18 a slice at 10 kHz), so a busy loop that a timer interrupts never runs only compiled code; why the return target is not entered as compiled code, and what it costs (from reactive-state, implementation of the pattern workloads)
- `A-generic-slow-path-outlier`: in the corpus image kernel.fpu_sharing.generic.arm (70 s simulated) the generic MMIO slow path averaged 55 us per call (272 calls, 15 ms), against about 250 ns in the short runs; find the calls that cost that (from reactive-state, calibration with --profile)
- `A-other-host-time`: the same run puts 64 % of its host time (10.5 s of 16.3 s) in the profile row "other", with 204 M helper calls; attribute it (from reactive-state, calibration with --profile)

## Topic: reactive-state
Make the MMIO path cheap for what firmware repeats. The pattern workloads P1-P4 (tools/bench/README.md) measure the
patterns; the access-site analysis of 15 open-source firmware projects and the datasheet dependency graph of the U585
ranked them (the reports are not in the repository: a workspace that takes the topic recreates what it needs).
Measured on the baseline: a P2 time-base read costs about 1 180 Ir, a P1 status poll about 460 Ir, a P3 status read in
a handler about 490 Ir, a P4 GPIO write about 610 Ir.

- `A-read-time-values`: design and build "values computed at the read": a status flag, counter or ready flag whose
  value follows from its last change, its configuration and the time (USART TXE and TC, SysTick CVR and COUNTFLAG,
  TIM CNT, ready and busy flags with a stated delay) is computed when the CPU reads it, with no event scheduled and no
  model call; measured on P1-P3 and checked on firmware that is not a pattern image (the benchmark rule); signals and
  dependency tracking are not assumed (human 2026-11-06)
- `A-reactive-state` (hold: needs-design): framework-wide dependency tracking: every derived thing (model outputs and #[derived] values, engine access-cache entries, routes, clock lines and timers) records the state it read and is recomputed or invalidated only when that state changes; the case to solve is the per-slot generation drop of M4 (a GPDMA1 clock change slows all pages: s4 about +8 %, s3_dma about +4 %), the baseline to beat is per-(slot, role) generations, sticky pages stay; also removes the announce/collect of a described output on every consumed access (about 100 Ir per access, L4 made s2_const_mmio/s2_ptr_mmio +8 %) (human 2026-10-30 d5 (a), l4-perf); parked while A-read-time-values is measured; its concept rev 2.2 (signals, transfers) was not merged (human 2026-11-06)
- `A-reactive-state-measure`: measurement for `A-reactive-state`, at 37c01862: in s3_dma every CPU route entry is kept and dropped by the two GPDMA grant bumps per block (route learning about 1.7 M Ir per iteration), the stack page slows on each of them, and s4's 708 slow pages come from the GPDMA1 clock enable bumping slot 6, on which every memory page depends as a deferred writer (access-path-fixes)
- `A-memo-alloc-board`: counting-allocator tests of the steady state of a USART poll loop and of a TIM interrupt
  loop on the board (reactive-state phase 1 part 5 listed them for `sim-machine` `tests/machine/alloc.rs`, which can't
  use the STM32 models); `sim-board-stm32u585` needs `allocation-counter` as a dev-dependency; covered meanwhile by
  `sim-periph` `a_warmed_recompute_of_outputs_and_read_hooks_allocates_nothing` and the busy-program run-loop tests
- `A-poll-fast-forward` (hold: concept): a poll loop that re-reads an unchanged field jumps to the instant the field changes (P1: about 2 400 reads per character); depends on A-read-time-values
- `A-record-at-value-creation`: register reads record their word cell when the register value is created, not at
  each field getter (about 4 Ir per field read with nothing watching; human 2026-11-09, not decided) (from
  reactive-state phase 1)
- `A-formula-fractional-grid` (hold: no measured row needs it): a counter on a fractional-picosecond grid (a 48 MHz
  kernel clock, 62 500/3 ps edges) gets no formula record and reads through its model, because the record is 64-bit
  integer arithmetic over whole-picosecond grids (`register-dsl.md` "Limits"); a 128-bit form or a reduction to
  processor cycles would cover it (from reactive-state phase 1b)
- `A-field-present-by-value`: `FieldMut::present` (crates/sim-periph/src/model/cells.rs) takes and returns the
  field handle by value, about 0.7 M Ir/iter on `p4_gpio_bitbang`; with the phase-4 store path (from reactive-state
  phase 3, FP4)
- `A-tim-dma-evaluations`: on `s3_timdma`, TIM's `upd_dma` request evaluates directly and `commit_anchors`
  recomputes its latches, about 5.7 k Ir per transfer; with phase 5's speed work (from reactive-state phase 3, FREF)
- `A-open-instant-cost`: `System::open_instant` costs about 850 Ir self per instant on `p4_gpio_bitbang`, outside
  the work it opens (from reactive-state phase 3, FGPIO)
- `A-crossing-place-pages`: a place teaches only the JIT page of its access's address (`learn_place_page`, crates/sim-machine/src/system.rs), so after a tap leaves, the page a crossing load runs into stays slow until an access starting on it comes (`sim-machine` `tests/machine/taps.rs` `sticky` shows the rule on the first load for that reason); teach every page the place serves whole (from reactive-state phase 4, part 4.15a review)

## Topic: hybrid-n2
Depends on: firmware-suite:A-firmware-suite
- `A-hybrid-n2`: queue a block for the compile thread at its N-th execution and pick N among 2, 3, 4 on a realistic firmware with startup code; the job is rebuilt from guest bytes (no retained IR), guards: host-backed pages only, code written between executions, code reset before install; measured so far on S4 only (-29 % main thread); also the cheaper job representation (human 2026-10-28)

## Topic: guard-arena
Result so far: concept only (human 2026-10-28), not a signed-off design:
archive/reviews/2026-10-28-guard-arena-design-rev2.md at 922dd838 (with its review and rev 1); its Q1-Q10 stay open until a
real design round. The design touches the JIT memory-access emission that A-memory-access M4 changed.

- `A-guard-arena-design` (hold: concept): guard-region arena for guest RAM: loads and stores without the 5-instruction address check, backpatch on fault, SLOW_ACCESS out of host page protection; a wall-clock A/B prototype is the go rule; input archive/reviews/2026-10-28-guard-arena-study.md at 90eaeae2 (human 2026-10-28 guard-arena-next (a))
- `A-guard-arena-g0-2`: finish the G0 measurement (no product code): Ir with the arena S1 -20.6 %, crc32 -11.1 %, matmult -22.3 %, huff -15.7 %, S4 -2.1 % (90eaeae2, archive/reviews/2026-10-28-guard-arena-g0.md at 90eaeae2); the quiet-host cycles A/B it waited for ran in the 2026-11-02 quiet window (run 2b); left: a disassembly diff for the gap to the study estimates and a negative test for rule 5
- `A-guard-arena-page-edge`: measured in reactive-state phase 1b (study branch study/reactive-state-1b-pagesize 85cb00b88): the `NEXT_SLOW_*` edge flag of the last RAM page below an unmapped page sends every access in that page through the cold edge check; Cortex-M puts the initial SP at the RAM end, so hot stack frames pay it (s5_huffbench: 1.5 % at 4 KiB pages, +18 % at 8 and 16 KiB). A guard unit after each region with a fault handler for crossing accesses removes the flag; with it, 16 KiB pages would beat 4 KiB (s3_dma -14.2 %, s4_startup -4.7 %, huffbench -1.6 % against phase 2), so the page size gets re-measured with this work (human 2026-11-12: backlog, keep 4 KiB)

## Topic: benchmarks
- `A-bench-s2-bitbang`: software UART TX over GPIO (later SPI, I2C and UART RX with a pin partner) as a bench scenario for all simulators, edges validated through the pin view; comes with the pin interfaces (machine-interfaces topic pins-and-interfaces)
- `A-bench-portable` (hold: parked): tools/bench/bench.py keeps its precise Linux mode and gets a portable mode elsewhere (wall and process CPU time, peak RSS via psutil, the mode marked in results, competitors only where installed), ./x bench without podman on Windows and macOS, tests with the mode forced on Linux, benchmarking.md; parked: bench stays Linux-only until multi-platform CI exists (human 2026-10-29, 2026-10-30)
