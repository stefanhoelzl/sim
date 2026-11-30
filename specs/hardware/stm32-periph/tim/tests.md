# TIM2/TIM3/TIM4 model test plan

The reconciled test plan of the [TIM2/TIM3/TIM4 requirements](spec.md): one entry per test, with its origin, tags,
stimulus, and expectation.

The plan maps 1:1 onto `sim_machine::Harness` calls (`access` with `Request::write`/`Request::read`, `advance_to`, `drive`, `clock`, `push`,
`partner`, `output`, `history`, `warnings`, `same_instant`), as the [USART](../usart/tests.md) and
[GPIO](../gpio/tests.md) plans do. It merges `extraction-a/tests.md` and `extraction-b/tests.md` onto the reconciled
IDs, re-times A's tests to the resolved counter start (TIM-022-cen-start-instant: `E0 = t_w + 1 k`,
CONFLICT-TIM-01), applies the ESC-1 acknowledge and the gap decisions, and fills gaps. Expected values come from
RM0456 r7, the SVD, and the decisions in [conflicts](conflicts.md) only. Origin: [A] / [B] / [A+B] / [R]. Target:
`crates/sim-periph-stm32/tests/tim/` and `crates/sim-periph-stm32/tests/tim_gaps.rs` (the `[machine]` tests:
`crates/sim-board-stm32u585/tests/tim_dma.rs`).
Tags: `[stub]` (plan only, P5), `[machine]` (needs the machine builder), `[derived]` (asserts a gap decision of
[conflicts "Gap decisions"](conflicts.md#gap-decisions-derived-in-specmd-for-specshardwarecapture-queuemd-human-may-veto);
hardware-capture candidate).

## Fixture
- `Harness::of(Tim::default())` at offset 0 unless stated, with no gate in front of it. A test marked (x3) states its
  requirement for TIM2, TIM3, and TIM4: the three are one model without parameters, with the same register file
  and behavior (TIM-006-counter-width), so the test runs once on `Tim::default()`; what tells the instances apart
  (base, interrupt line, GPDMA1 request) is the board's wiring, tested by the `[machine]` tests. `clock(kernel_clock, 4 MHz)` at t = 0: k = 250 ns; "@n" = instant n·k. Every access is on a k edge
  unless stated. `reset` released; a reset line is taken 1 ps after it changes (spec.md "Input sampling").
- `w(R, v)@t`, `r(R)@t`: 32-bit accesses after `advance_to(t)` (the model's events due at t are applied first, so a
  read at a UEV instant sees UIF = 1, CNT = 0). Several accesses at one instant run in the listed order.
- `irq`, `dma` = `history(irq)`, `history(upd_dma)` as (instant, level) lists; `dack@t` = `push` of an `Ack` on
  the output half of `partner(upd_dma)` at t (after `advance_to(t)`), which the TIM takes noted (`DV3-ack-noted`).
- `run(arr, psc, c, dier)` = `w(CR1, c)@0; w(PSC, psc)@0; w(ARR, arr)@0; w(EGR, 1)@1; w(SR, 0)@2; w(DIER, dier)@3;
  w(CR1, c | 1)@10` (bench order with the HAL's CR1 pre-load). With UDIS = 0 in `c`: the UG at @1 loads PSC/ARR and
  clears CNT and the prescaler (UIF set at @1 if URS = 0, cleared at @2); `E0 = @11`; CNT = j at `@11 + j·P`;
  `UEV_m = @11 + m·(arr + 1)·P`.
- `ack@t` = `w(SR, 0xFFFF_FFFE)@t` (bench ISR `SR = ~1u`).
- Fails on the unimplemented model (reads 0, no output activity): every test has a non-zero read (ARR reset value,
  read-back, CNT, UIF), an `irq`/`dma` edge or a warning; "shall not" tests carry a positive part.

## Instances, layout, access
- tim_001_bases [machine][A+B]: TIM2/3/4 `r(ARR)` = 0xFFFF_FFFF at 0x4000_0000/0400/0800 + 0x2C and at the 0x5000_xxxx
  aliases; `w(ARR, 0x1234)` to TIM3 leaves TIM2 and TIM4 at 0xFFFF_FFFF.
- tim_001_instances (x3)[B]: `w(ARR, 0x1234)@5`; `r(ARR)@6` = 0x1234.
- tim_002_irq_numbers [machine][A+B]: UIE = 1 and UG on each instance set NVIC pending 45/46/47, only its own.
- tim_002_irq_output (x3)[B]: `run(39, 0, 0, 1)`: `irq` = [(@51, 1)].
- tim_003_dma_mapping [machine][A+B]: with UDE and the timer running, the request of GPDMA1 `req[60]`/`[65]`/`[71]` goes
  high at the first UEV of TIM2/TIM3/TIM4 respectively and no other request changes.
- tim_004_offsets [A+B]: stopped; write CR2 0x0200_0050, SMCR 0x0000_0100, DIER 0x0000_0100, CCMR1 0x0000_0A0A, CCMR2
  0x0000_0B0B, CCER 0x0000_0011, CNT 0x0BAD_F00D, PSC 0x1234, ARR 0xDEAD_BEEF, CCR1..CCR4 0x1111_1111..0x4444_4444, ECR
  0x0000_0001, TISEL 0x0102_0304, AF1 0x0003_C000, AF2 0x0007_0000, DCR 0x000F_1F1F, CR1 0x80, each at its offset;
  then read all back (each its own value; SR = 0, EGR = 0).
- tim_005_reserved_offsets [A]: `w(o, 0xFFFF_FFFF)` for o in {0x30, 0x44, 0x48, 0x4C, 0x50, 0x54, 0x68, 0x6C, 0x100,
  0x3D8, 0x3E4, 0x3FC}: every `r(o)` = 0; anchor `r(ARR)` = 0xFFFF_FFFF and `r(PSC)` = 0 unchanged.
- tim_006_widths (x3)[A+B]: `r(ARR)` = 0xFFFF_FFFF; `w(PSC, 0xFFFF_FFFF)` → 0x0000_FFFF; `w(CNT, 0x8000_0001)` → 0x8000_0001;
  `w(ARR, 0xFFFF_FFFE)` → 0xFFFF_FFFE; `w(CCR4, 0xFFFF_FFFF)` → 0xFFFF_FFFF.

## Reset
- tim_010_reset_values [A+B]: fresh: every register of TIM-004-register-offsets reads 0 except ARR 0xFFFF_FFFF.
- tim_011_reset_input [A+B+R]: `run(39, 0, 0, 0x101)`, no ack/dack: `irq` and `dma` rise at @51 (precondition);
  `reset` asserted @60, released @61 (each taken 1 ps later): `irq` and `dma` fall at @60 + 1 ps; at @62 CR1 = DIER =
  SR = CNT = PSC = 0, ARR = 0xFFFF_FFFF; no edge on `irq`/`dma` up to @400 and CNT = 0; `w(CR1, 1)@400`: CNT @401 = 0,
  @402 = 1.
- tim_012_power_on [A]: `irq`, `dma` low with empty history through @1000; `r(CR1)` = 0, `r(ARR)` = 0xFFFF_FFFF.

## Register storage and access
- tim_013_cr1_mask [A+B]: `w(CR1, 0xFFFF_FFFE)` → 0x0000_1BFE; each of bits 1, 2, 3, 4, 7, 8, 9, 11, 12 alone and the
  pair 0x60 read back alone; reserved bits 10, 13, 14, 15, 16, 31 read 0; `w(CR1, 1)` → 1; `w(CR1, 0)` → 0.
- tim_014_dier_mask [A+B]: `w(DIER, 0xFFFF_FFFF)` → 0x00F0_5F5F; every single enable bit reads back alone; `irq` and
  `dma` stay low.
- tim_015_storage_masks [A+B]: for each (register, mask) of TIM-015-storage-registers: `w(R, 0xFFFF_FFFF)` → mask, `w(R, 0)` → 0; CR1
  stays 0, `irq`/`dma` unchanged.
- tim_016_psc_arr_cnt [A+B]: `w(PSC, 0x5A5A)` → 0x5A5A; `w(ARR, 0xA5A5_5A5A)` → same; `w(CNT, 0xA5A5_5A5A)` → same;
  preload read while running: `run(39, 0, 0x80, 0)`, `w(ARR, 19)@20`, `w(PSC, 3)@20`: `r(ARR)@20` = 19, `r(PSC)@20` = 3
  while CNT still counts to 39 with P = 1 (CNT @50 = 39).
- tim_017_sr_rc_w0 [A+B]: `w(ARR, 5)`, `w(EGR, 1)` (URS 0): `r(SR)` = 0x0000_0001 exactly; `w(SR, 0xFFFF_FFFF)` → 1 (a 1
  never clears); `w(SR, 0xFFFF_FFFE)` → 0 at the write instant; `w(SR, 0xFFFF_FFFF)` → 0 (a write never sets);
  UG again; `w(SR, 0)` → 0.
- tim_018_sr_read [B]: `w(DIER, 1)@4`, `w(EGR, 1)@5` (UIF = 1, `irq` rises @5): ten `r(SR)` at @60..@69 all read 1, `irq`
  = [(5,1)] unchanged.
- tim_019_egr_reads_zero [A+B]: `w(EGR, 1)@4`: `r(EGR)@4` (`same_instant`) = 0 and `r(EGR)@5` = 0; positive part
  `r(SR)@5` = 1; `w(EGR, 0x5F)`; `r(EGR)` = 0.
- tim_020_dmar_window [R][derived]: `w(DCR, 0x0B)` (DBA 11 = ARR): `w(DMAR, 0x1234)` → `r(ARR)` = 0x1234 and
  `r(DMAR)` = 0x1234; `w(DCR, 0x0A)` (PSC): `w(DMAR, 0x0005_0007)` → `r(PSC)` = 0x0007; `w(DCR, 0x0C)` (0x30, reserved):
  `r(DMAR)` = 0, `w(DMAR, 0xFFFF_FFFF)` changes nothing (ARR still 0x1234); `w(DCR, 0x05)` (EGR): `w(DMAR, 1)` →
  `r(SR)` = 1 (UG via DMAR).

## Counting
- tim_021_cen0_holds [A]: `w(ARR, 9)`, UG, `w(SR, 0)`, `w(DIER, 1)`, `w(CNT, 5)` (CEN = 0); to @1000: `r(CNT)` = 5,
  `r(SR)` = 0, `irq` empty; positive part: `w(CR1, 1)@1000` → CNT @1002 = 6.
- tim_022_cen_enable [B]: `run(39, 0, 0, 0)`: CNT = 0 at @10 and @11; @12 = 1; @13 = 2 (enabled at @10 would read 2 at
  @12; counting at E0 would read 1 at @11).
- tim_022_count_p4 [B][derived]: `run(0xFFFF_FFFF, 3, 0, 0)`: CNT @14 = 0, @15 = 1, @18 = 1, @19 = 2, @111 = 25.
- tim_023_prescaler_ratios [A+B]: for psc in {0, 1, 7, 255, 0xFFFF}: `run(3, psc, 0, 1)` with `ack` at each rise + 2:
  rises at `@11 + 4·(psc + 1)·m` for m = 1..4; and `run(0xFFFF_FFFF, 0xFFFF, 0, 0)`: CNT @(11 + 65535) = 0,
  @(11 + 65536) = 1.
- tim_024_count_sequence [A+B]: `run(3, 3, 0, 0)`: CNT at `@11 + 4n + 2` for n = 1..8 = 1, 2, 3, 0, 1, 2, 3, 0 (and the same
  at `+1` and `+3`); `r(SR)` = 0 at @25, 1 at @29. `run(1, 0, 0, 1)` (fresh): CNT @12 = 1, @13 = 0, @14 = 1, @15 = 0;
  `irq` first rises at @13.
- tim_025_period_exact [A+B]: for arr in {39, 99, 249}: `run(arr, 0, 0, 1)` with `ack` at each rise + 2: rise m at
  `@11 + (arr + 1)·m` for m = 1..40, each fall 2 k later, no other change.
- tim_025_multitimer [A+B]: three harnesses, each a `Tim::default()` standing for TIM2, TIM3, and TIM4, run
  `run(39, ..)`, `run(99, ..)`, and `run(249, ..)` on one time axis, `ack` at rise + 2: rises in [@11, @10011]: 250,
  100, 40, at the instants above; one model's edges do not move when another runs.
- tim_026_wrap32 [B]: fresh, `w(CNT, 0xFFFF_FFFE)@4`, `w(CR1, 1)@10`: CNT @11 = 0xFFFF_FFFE, @12 = 0xFFFF_FFFF, @13 = 0;
  `r(SR)` = 0 at @12, 1 at @13.
- tim_027_arr_zero [A+B][derived]: `run(0, 0, 0, 1)`: CNT = 0 and SR = 0 at @12, @100, @1000, `irq` empty; `w(ARR, 4)@1000`
  (ARPE 0, ARR_act 4 at @1001): CNT @1002 = 1, @1005 = 4, @1006 = 0 with `irq` rising at @1006.
- tim_028_cnt_read [B]: `run(0xFFFF_FFFF, 0, 0, 0)`: CNT @11 = 0, @12 = 1, @100 = 89, @1000 = 989.
- tim_029_cnt_write [A+B][derived]: stopped `w(CNT, 0xDEAD_BEEF)@4`: reads @4, @5, @4000 = 0xDEAD_BEEF. Running, P = 1:
  `run(0xFFFF_FFFF, 0, 0, 0)`, `w(CNT, 0x100)@50`: `r(CNT)@50` = 0x100, @51 = 0x101, @52 = 0x102. Running, P = 2:
  `run(0xFFFF_FFFF, 1, 0, 0)` (ticks at odd instants), `w(CNT, 0x100)@50`: @51 = 0x101, @52 = 0x101, @53 = 0x102.
- tim_030_cen_clear [A+B][derived]: `run(39, 0, 0, 0)`, `w(CR1, 0)@30` (CNT 19): CNT @31 = 20, @40 = 20, @5000 = 20; `r(SR)`
  = 0 at @60. Positive part: the same run without the clear has SR = 1 at @51. P = 4: `run(0xFFFF_FFFF, 3, 0, 0)`,
  `w(CR1, 0)@22`: CNT @23 = 3 (tick at t_w + 1 k happens), @30 = 3, @100 = 3.
- tim_031_cen_restart [A+B][derived]: after tim_030 (P = 1): `w(CR1, 1)@100`: CNT @101 = 20, @102 = 21, @103 = 22.
  Prescaler phase: `run(0xFFFF_FFFF, 3, 0, 0)`, `w(CR1, 0)@21` (ticks @15, @19; stops at @22 with 3 prescaler edges
  counted): CNT @40 = 2; `w(CR1, 1)@50`: CNT @51 = 2, @52 = 3, @56 = 4.
- tim_032_clock_stop [A+B]: `run(39, 0, 0, 1)`; kernel clock off at @20 (CNT 9), on again at @120: CNT = 9 and no `irq`
  edge in [@20, @120]; CNT @121 = 10; `irq` rises at @151; registers answer while the clock is off (`r(ARR)@60` = 39).
- tim_033_clock_change [A+B]: `run(39, 0, 0, 1)`; at 5 µs (@20) the kernel clock becomes 8 MHz: CNT = 39 at 8.75 µs, 0 at
  8.875 µs, `irq` = [(8.875 µs, 1)]. Kernel 1 MHz with the bus at 4 MHz, accesses on 1 µs edges, run order:
  `w(ARR, 9)` at 0, `w(EGR, 1)` (UG) at 1 µs, `w(SR, 0)` at 2 µs (clears UIF from the UG), `w(DIER, 1)` at 3 µs,
  `w(CR1, 1)` at 10 µs: E0 = 11 µs, `irq` rises at 21 µs (E0 + 10 µs).
- tim_034_wrap_past_arr [R][derived]: `run(39, 0, 0, 1)`; `w(CNT, 0xFFFF_FFF0)@30`: CNT @45 = 0xFFFF_FFFF, @46 = 0 with no
  `irq` edge and SR = 0 (no UEV, the UEV due at @51 is gone), @85 = 39, @86 = 0 and `irq` rises at @86.

## Prescaler and auto-reload buffering
- tim_040_psc_buffered [A+B]: `run(9, 1, 0, 1)` (P 2, period 20); `w(PSC, 4)@20`; `r(PSC)@20` = 4; CNT @30 = 9, @31 = 0
  (old ratio, UEV_1 @31); CNT @36 = 1; `ack@40`; UEV_2 at @81: `irq` = [(31,1),(40,0),(81,1)].
- tim_041_arpe0_immediate [A+B]: `run(39, 0, 0, 1)`; `w(ARR, 19)@20`: CNT @30 = 19, @31 = 0, `irq` rises @31; `ack@40`;
  rise @51.
- tim_041_udis_suppresses_arr_transfer [derived] (TIM-041-arr-immediate, G-TIM-11; `tests/tim_gaps.rs`): `run(39, 0, 0, 1)` with UDIS = 1; `w(ARR, 19)@20`:
  `r(ARR)` = 19, CNT @30 = 19, @50 = 39 (`ARR_act` stays 39), @51 = 0, SR @51 and @500 = 0, `irq` empty. Anchor, UDIS = 0:
  CNT @31 = 0, `irq` rises @31.
- tim_041_udis_sampled_at_transfer [derived] (TIM-041-arr-immediate, G-TIM-11; `tests/tim_gaps.rs`): UDIS sampled at the transfer instant @21: UDIS 1
  cleared in the same instant as `w(ARR, 19)@20` gives CNT @31 = 0, `irq` @31; UDIS 0 set in that instant gives old period
  (CNT @50 = 39, @51 = 0), `irq` empty; UDIS cleared by a write @22, one cycle after the transfer: the transfer saw
  UDIS = 1: old period, `irq` rises @51 (a write at the transfer's own instant is the machine's order, not testable
  on the harness).
- tim_041_udis_release_keeps_arr_act [derived] (TIM-041-arr-immediate, G-TIM-12; `tests/tim_gaps.rs`): UDIS 1 -> 0 at @30 with ARR = 19 pending:
  `ARR_act` = 39 until UEV @51 (`irq` rises), `ack@60`, CNT @70 = 19, @71 = 0, `irq` rises @71.
- tim_041_arpe_release_keeps_arr_act [derived] (TIM-041-arr-immediate, G-TIM-12; `tests/tim_gaps.rs`): ARPE 1 -> 0 at @30 with ARR = 19 pending:
  `r(ARR)` = 19, `ARR_act` = 39 until UEV @51, then 19 (CNT @70 = 19, @71 = 0), `irq` as the previous test.
- tim_042_arpe1_deferred [A+B]: `run(39, 0, 0x80, 1)`; `w(ARR, 19)@20`; `r(ARR)@20` = 19; CNT @50 = 39, @51 = 0 (UEV_1);
  `ack@60`; CNT @70 = 19, @71 = 0 (UEV_2 @71).
- tim_043_uev_loads [A+B]: `run(39, 3, 0, 0)`: UEV @171; CNT @174 = 0, @175 = 1 (prescaler restarted). `run(9, 0, 0x80, 1)`
  (fresh); `w(PSC, 3)@14`; `w(ARR, 19)@15`: UEV_1 @21; `ack@23`; UEV_2 @101 (both loaded at UEV_1; CNT @24 = 0, @25 = 1).

## Update generation, URS, UDIS
- tim_044_ug_clears [A+B]: `run(0xFFFF_FFFF, 0, 0, 0)`: `r(CNT)@20` = 9; `w(EGR, 1)@20`; CNT @20 = 0, @21 = 1, @22 = 2.
  `run(0xFFFF_FFFF, 3, 0, 0)` (fresh): `w(EGR, 1)@21`: CNT @21 = 0, @24 = 0, @25 = 1.
- tim_044_ug_slow_kernel [A]: kernel 1 MHz: `w(ARR, 5)`; `w(EGR, 1)` at 10.25 µs (between kernel edges): `r(SR)` = 1 and
  `r(CNT)` = 0 at 10.25 µs; `w(SR, 0)` at 10.5 µs; `r(SR)` = 0 at 10.75 µs, 11 µs, 20 µs (no late UIF).
- tim_045_ug_loads [A+B]: `run(0xFFFF_FFFF, 0, 0x80, 0)`; `w(ARR, 7)@20`; `w(PSC, 1)@20`; `w(EGR, 1)@21`; `w(SR, 0)@22`:
  CNT @21 = 0, @23 = 1, @35 = 7, @37 = 0; SR @36 = 0, @37 = 1. With URS: `run(0xFFFF_FFFF, 0, 0x84, 0x101)`, the same
  writes: CNT @23 = 1, wrap at @37; `r(SR)@21` = 0 and `irq`/`dma` empty before @37; rise of both at @37.
- tim_046_ug_sets_uif [A+B]: stopped, `w(DIER, 0x101)@4`, `w(EGR, 1)@5`: `r(SR)@5` = 1, `irq` = [(5,1)], `dma` = [(5,1)];
  `w(SR, 0)@6`: `irq` falls @6; `w(EGR, 1)@8`: `irq` rises @8 (`dma` stays high: not acknowledged).
- tim_047_ug_urs [A+B]: `w(CR1, 0x04)@2`, `w(DIER, 0x101)@4`, `w(CNT, 0xFF)@4`, `w(PSC, 3)@4`, `w(ARR, 9)@4`, `w(EGR, 1)@5`:
  CNT @5 = 0, `r(SR)@5` = 0, `irq`/`dma` empty; `w(CR1, 0x05)@10`: CNT @14 = 0, @15 = 1 (PSC loaded); first `irq`
  and `dma` rise at @51 (ARR 9 loaded: @11 + 40).
- tim_048_ug_udis [A+B]: `w(CR1, 0x02)@2`, `w(DIER, 0x101)@3`, `w(CNT, 0xFF)@4`, `w(PSC, 3)@4`, `w(ARR, 5)@4`, `w(EGR, 1)@5`:
  CNT @5 = 0, SR = 0, `irq`/`dma` empty; `w(CR1, 0x03)@10`: CNT @12 = 1, @13 = 2 (P still 1), @100 = 89 (ARR_act still
  0xFFFF_FFFF).
- tim_049_udis_overflow [A+B]: `run(39, 0, 0x80, 0x101)` but the last write is `w(CR1, 0x83)@10`: CNT @50 = 39, @51 = 0,
  SR = 0 at @51 and @500, `irq`/`dma` empty; `w(ARR, 19)@60`: CNT @70 = 19, @91 = 0 (no UEV, period still 40);
  positive part: `w(CR1, 0x81)@100`: UEV at @131 (UIF, `irq` = [(131,1)], `dma` rises), new ARR from it: CNT @150 = 19,
  @151 = 0.
- tim_049_udis_write_before_overflow [R]: two runs of `prep(39, 0, 0x80)`, `w(SR, 0)@2`, `w(DIER, 0x001)@3`, overflows
  every 40 k from @51, `ack@60`, `w(ARR, 19)@60`. Clear: `w(CR1, 0x83)@10`, `w(CR1, 0x81)@90`, one cycle before the
  second overflow: SR 0 at @90, UEV at @91 (UIF 1 at @91, `irq` = [(91,1)]), ARR 19 loaded: CNT @110 = 19, @111 = 0.
  Set: `w(CR1, 0x81)@10`, `w(CR1, 0x83)@90`: no UEV at @91 (SR 0 at @91, `irq` = [(51,1),(60,0)]), ARR 19 not loaded:
  CNT @110 = 19, @130 = 39, @131 = 0. The write at the overflow's own instant is the machine's order (instants.md
  "The order of actions in one instant"), covered by board and firmware runs, not by the harness.
- tim_050_urs1_overflow [B]: `run(39, 0, 0x84, 0x101)`: `r(SR)@1` = 0 (UG with URS); at @51 UIF = 1, `irq` = [(51,1)],
  `dma` = [(51,1)].

## Update flag and interrupt
- tim_051_uif_set_sticky [A+B]: `run(39, 0, 0, 1)`: `r(SR)@50` = 0; `r(SR)@51` = 1 and `r(CNT)@51` = 0; UEV_2 @91 with UIF
  still 1: `irq` = [(51,1)]; `ack@100`: `r(SR)@100` = 0; UEV_3 @131 sets it: `irq` = [(51,1),(100,0),(131,1)].
- tim_052_uif_without_enables [B]: `run(39, 0, 0, 0)`: `r(SR)` = 1 at @51; `ack@60`; 1 at @91; `irq`, `dma` empty.
- tim_053_bench_ack [A+B]: `run(39, 0, 0, 1)`, `ack` at each rise + 2 for 5 UEVs: `irq` = [(51,1),(53,0),(91,1),(93,0),
  (131,1),(133,0),(171,1),(173,0),(211,1)]; with `ack` at rise + 1 over 10 UEVs: each fall 1 k after its rise; `ack@51`,
  at the rise's own instant: UIF 1 at @51, `irq` = [(51,1)]; then `ack@52`: `irq` = [(51,1),(52,0)].
- tim_054_irq_line [A+B]: stopped, `w(EGR, 1)@4` (UIF 1), UIE 0: `irq` low; `w(DIER, 1)@10` rises @10; `w(DIER, 0)@12`
  falls @12 (UIF still 1); `w(DIER, 1)@14` rises @14; `w(SR, 0)@16` falls @16; `w(EGR, 1)@18` rises @18;
  `w(DIER, 0x100)@20` falls @20; `irq` = exactly these six changes.
- tim_055_other_sources [B]: `run(39, 0, 0, 0)` with `w(DIER, 0x00F0_5E5E)@4`: `irq` empty to @300, SR bits other than 0 read
  0; positive part `w(DIER, 0x00F0_5E5F)@400`: `irq` rises @400.

## Update DMA request
- tim_060_dma_held [R]: `run(39, 0, 0, 0x100)`, no acknowledge, two runs. Run 1 (no CEN clear): `dma` = [(51,1)] up to @200
  (UEVs @91, @131, @171 change nothing), no acknowledge. Run 2 (`w(CR1, 0)@150`, so only the UEVs @91 and @131
  occur): `dma` = [(51,1)], still high at @200; `dack@210`: falls @210.
- tim_061_ack [R][derived]: `run(39, 0, 0, 0x100)`: `dack@52` → falls @52; rise @91; `dack@91` (after the UEV at @91) →
  stays high (`dma` has no change at @91 other than the rise, level 1 at @92); `dack@95` → falls @95; `dack@100` (line low)
  → no change; rise @131.
- tim_061_ack_with_ug [R][derived]: `run(39, 0, 0, 0x100)`, then at @60 both `w(EGR, 1)` (a DMA-requesting UEV,
  TIM-046-ug-sets-uif) and `dack@60`, placed three ways: in one instant (`same_instant`), `dma` = [(51,1)]; as two
  calls, UG first, `dma` = [(51,1)]; as two calls, `dack` first, `dma` = [(51,1),(60,0),(60,1)] (each call is an
  instant of its own: the acknowledge's instant commits the drop, the UG's the new request). In each: level 1 at
  @61; `dack@70` → falls @70.
- tim_062_one_request [R]: `run(39, 0, 0, 0x100)`, `dack@200`: `dma` = [(51,1),(200,0)] at @210 (the UEVs @91..@171
  left no second request); rise @211.
- tim_063_independent_of_uif [A+B]: `run(39, 0, 0, 0x100)`, `dack` at each rise + 1, SR never written: rises at @51, @91,
  @131, @171, @211; `r(SR)` = 1 from @51. With DIER 0x101: `irq` = [(51,1)] only, `dma` rises at the same five instants.
- tim_064_ude [A+B]: `run(39, 0, 0, 0)`: no `dma` edge at @51; `w(DIER, 0x100)@60`: no rise at @60; rise @91;
  `w(DIER, 0)@100`: falls @100; `w(DIER, 0x100)@110`: no rise at @110; rise @131.
- tim_064_ude_write_before_overflow [R]: `run(39, 0, 0, 0x100)`: rise @51, held; `w(DIER, 0)@90`, one cycle before the
  overflow: falls @90, no request for the UEV at @91; `w(DIER, 0x100)@130`: no rise at @130, rises @131;
  `dma` = [(51,1),(90,0),(131,1)]. The write at the overflow's own instant is the machine's order, covered by board
  and firmware runs, not by the harness.

## Wiring, clocks, warnings
- tim_070_board [machine][A+B+R]: board build: TIM2 `upd_dma` drives the request of GPDMA1 `req[60]`, an acknowledge of `req[60]` lowers it
  (with a GPDMA1 channel on REQSEL 60: after the channel's BSRR write the line is low again); TIM3/TIM4 likewise on
  65/71; `irq` on NVIC 45/46/47.
- tim_070_s3_timdma [machine][B]: bench S3-timdma: GPIOA BSRR receives table word k at the instants GPDMA-122-s3-configurations gives, exactly
  1000 transfers per block, no update lost across the TC-ISR re-arm.
- tim_071_bus_off [machine][A]: TIM2EN = 0: `r(ARR)` = 0, `w(ARR, 5)` ignored, no warning; 2 pclk1 cycles after TIM2EN = 1
  `r(ARR)` = 0xFFFF_FFFF.
- tim_072_stub_warning [R]: `w(CR1, 0x10)@4` (DIR): 1 warning, CR1 reads 0x10; `w(SMCR, 1)@5`: 2; `w(EGR, 0x40)@6`
  (TG): 3 and `r(SR)` = 0; `w(CR1, 0x90)@7` (DIR still 1, ARPE): 4; `w(DIER, 0x101)@8`, `w(ARR, 0xFF)@8`,
  `w(EGR, 1)@8`, `w(SR, 0)@8`: no warning; `w(CR1, 0x91)@10` (DIR still 1): 5; CNT @12 = 1, @13 = 2 (counts up).
  Exactly 5 warnings.

## Stub behavior (planned only, P5)
- tim_080_down_count [stub][A]: DIR = 1: UG loads ARR into CNT; CNT 9, 8, .., 0, 9; UEV at the underflow.
- tim_081_center_aligned [stub][A]: CMS = 01: up to ARR − 1, down to 1, UEV at each end, DIR reads the direction.
- tim_082_one_pulse [stub][A+B]: OPM = 1: CEN reads 0 after the first UEV, counter holds.
- tim_083_slave_modes [stub][A+B]: SMS/ECE/TS combinations, XOR input.
- tim_084_capture_compare [stub][A+B]: CCxG sets CCxIF; compare match at CNT = CCR1; CCxDE request; capture on an edge.
- tim_085_trgo [stub][A+B]: MMS = 010: `trgo` pulse per UEV; TG sets TIF; TDE request.
- tim_086_encoder [stub][A]: SMS 001..011 count on TI1/TI2 edges; IDXF/DIRF/IERRF/TERRF.
- tim_087_uifremap [stub][A+B]: UIFREMAP = 1: CNT bit 31 reads UIF.
- tim_088_dithering [stub][A]: DITHEN = 1 changes the ARR[3:0] handling.
- tim_089_dma_burst [stub][A]: DBL = 2, DBA = CCR2: three requests per UEV, DMAR accesses CCR2..CCR4.
- tim_090_debug_freeze [stub][A+B]: DBGMCU freeze stops the counter while the core is halted.
- tim_091_stop_mode [stub][A+B]: Stop keeps registers, no counting; Standby clears.
- tim_092_input_selection [stub][A]: TISEL/AF1/AF2 routing, CKD filter clock.

## Coverage
Requirements: 68 (`in` 55: TIM-001-register-windows..TIM-006-counter-width, TIM-010-reset-values..TIM-034-cnt-above-arr, TIM-040-psc-preload..TIM-055-other-flags-never-set, TIM-060-dma-request-raise..TIM-064-ude-gating, TIM-070-board-mapping..TIM-072-stub-control-warning; `stub` 13: TIM-080-down-counting..TIM-092-input-selection). Tests: 80
named (67 for `in` requirements, 13 `[stub]`); `[machine]` 6 (TIM-003-update-dma-requests, TIM-070-board-mapping, TIM-071-bus-clock-off are machine-only; TIM-001-register-windows, TIM-002-interrupt-lines also
have model tests); `[derived]` 8 (gap decisions). Checked by script: 0 uncovered, 0 orphans, 0 duplicate names, no `[stub]`
test on an `in` requirement. Every model test fails on the unimplemented model (Fixture). Renode transcriptions: none
(Renode sources not in the cache).
