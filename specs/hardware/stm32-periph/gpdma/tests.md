# GPDMA1 model test plan

The model tests of the [GPDMA1 requirements](spec.md): each test maps 1:1 onto `Harness` calls plus the test
memory the GPDMA masters (`Memory::new`: byte memory; a hole, `unmap(start, end)`, for bus errors; `h.accesses(..)` =
(instant, master, address, size, written value or read)). The plan merges the two planners' test plans
(`archive/extractions/gpdma/` at `922dd838`) onto the reconciled IDs, re-times
them to the resolved rules (DREQ = 1 prefetch, suspension at the next slot, level request sampling with `ack`), and
fills gaps. Expected values come from RM0456 r7, the SVD, and the decisions in [conflicts.md](conflicts.md) only.
Origin: [A] / [B] / [A+B] / [R].
Target: [`tests/gpdma/`](../../../../legacy/crates/sim-periph-stm32/tests/gpdma/) (the `[machine]` tests:
[`crates/sim-board-stm32u585/tests/tim_dma.rs`](../../../../legacy/crates/sim-board-stm32u585/tests/tim_dma.rs)). Tags: `[stub]`
(plan only, P5), `[machine]`, `[derived]` (asserts a gap decision of [conflicts.md](conflicts.md); hardware-capture
candidate).

## Fixture
- `Gpdma::default()` at 0 in a `Harness`, test memory at 0x2000_0000..0x2002_0000 (the sources and destinations), the
  USART1 page and the GPIOA page; `h.clock(clock, 4 MHz)` at t = 0: c = 250 ns; "@n" = n·c (every @n is a slot).
  `reset` released, every request of `req[n]` low. The harness is built at the test's first access, drive or reading;
  the holes (`unmap`) are named before it and are gaps between the placed memories.
- `w(R, v)@t`, `r(R)@t`: 32-bit accesses by the test core after `advance_to(t)` (the GPDMA's own slot at t runs
  first). `Cx.R` = channel register at 0x50 + 0x80·x + offset. `req(n, level)@t` = the requester (the partner of
  `Gpdma::req(n)`) drives its request after `advance_to(t)`.
- `acc` = `h.accesses(..)` of the GPDMA's master (the test core's accesses left out) as (instant, R/W, address,
  value); `ack(n)` = the instants of the acknowledges the partner of `req(n)` takes; `irq(x)` = `history(irq(x))`.
  Memory: `S` = 0x2000_0000 holding word i = 0xA000_0000 + i (bytes little endian), written by the test core at t = 0;
  `D` = 0x2000_1000.
- `m2m(x, n, t)`: `w(Cx.TR1, 0x000A_000A)`, `w(Cx.TR2, 0x200)`, `w(Cx.BR1, 4n)`, `w(Cx.SAR, S)`, `w(Cx.DAR, D)`,
  `w(Cx.LLR, 0)` at @1..@6, then `w(Cx.CR, 0x101)@t` (the bench `plat_dma_m2m_start`, n words).
- `tdma(x, n, t)`: `w(Cx.TR1, 0x0002_000A)`, `w(Cx.TR2, 0x43C)`, `w(Cx.DAR, 0x4202_0018)`, `w(Cx.LLR, 0)`,
  `w(Cx.BR1, 4n)`, `w(Cx.SAR, S)` at @1..@6, `w(Cx.CR, 0x101)@t` (the bench `plat_timdma_start`, REQSEL 60, DREQ).
- The test plays the requester: `ackdrop(n)` = whenever line n is acknowledged at t, `req(n, low)@t` (a TIM
  whose `upd_dma` takes the acknowledge); `droponread(n, addr)` = `req(n, low)` at each read of `addr` by the GPDMA
  (a USART whose data access cleared its flag).
- Fails on the unimplemented model (no access, reads 0): every test asserts a bus access, a non-zero register value
  (CxSR reset 0x1 is the anchor), an `irq`/`ack` edge or a warning.

## Layout, access, reset
- gpdma_001_window [machine][A+B]: `r(0x4002_0060)` = 1 and `r(0x5002_0060)` = 1 (C0SR through both windows); a write of
  C0SAR through the alias reads back through 0x4002_009C.
- gpdma_002_irq_numbers [machine][A+B]: a completed transfer with TCIE on channel 0, 7, 8, 15 sets NVIC pending 29, 36,
  80, 87 respectively.
- gpdma_002_irq_per_channel [R]: `m2m(x, 1, 10)` for x = 0, 7, 8, 15 (separate harnesses): only `irq(x)` rises, at @12.
- gpdma_003_global_offsets [A+B]: `w(0x04, 0xA5A5)` → `r(0x04)` = 0xA5A5; after `m2m(0, 1, 10)` `r(0x0C)` = 1 at @12;
  `r(0x00)`, `r(0x08)`, `r(0x10)` = 0.
- gpdma_004_channel_offsets [A+B]: for x = 0..15: `r(0x60 + 0x80x)` = 1; LBAR, TR1, TR2, BR1, SAR, DAR, LLR of x written with
  values unique per (x, register) inside their masks read back at 0x50/0x90/0x94/0x98/0x9C/0xA0/0xCC + 0x80x; C12TR3 at
  0x6A4 and C12BR2 at 0x6A8 read back; no other register changed.
- gpdma_005_masks [A+B]: `w(R, 0xFFFF_FFFF)` → C0LBAR 0xFFFF_0000, C0TR1 0x4FFB_7BFB, C0TR2 0xC33F_CE7F, C0BR1 0x0000_FFFF,
  C12BR1 0xF7FF_FFFF, C0SAR/C0DAR 0xFFFF_FFFF, C12TR3 0x1FFF_1FFF, C12BR2 0xFFFF_FFFF, C0LLR 0xF801_FFFC, C12LLR
  0xFE01_FFFC, PRIVCFGR 0x0000_FFFF; `w(C0CR, 0xFFFF_FFFC)` (all ones except RESET and EN) → 0x00C3_7F04 (mask 0x00C3_7F05 without EN); reserved offsets 0x14, 0x4C, 0x54, 0x58,
  0xA4, 0xA8 (C0 TR3/BR2), 0x60C (C11 block gap), 0x850, 0xFFC: write 0xFFFF_FFFF, read 0; C0SR still 1.
- gpdma_006_subword [A+B]: `w8(0x9D, 0xAB)` → C0SAR = 0x0000_AB00; `w16(0x9E, 0x1234)` → 0x1234_AB00; `r8(0x9F)` = 0x12;
  `r16(0x9C)` = 0xAB00; each access completes without a bus error; no trace warning.
- gpdma_007_readonly_writeonly [A+B]: `w(C0FCR, 0x7F00)` → `r(C0FCR)` = 0; `w(C0SR, 0)` → C0SR = 1; after `m2m(0, 1, 10)`
  `w(C0SR, 0)@20` leaves 0x301; `w(MISR, 0)` leaves MISR = 1.
- gpdma_008_reset_values [A+B]: every channel register of every channel and the global registers read 0, CxSR 1.
- gpdma_009_reset_input [A+B]: `m2m(0, 8, 10)` with TCIE; `reset` asserted at @13 + 125 ns, released at @20: `acc` ends with
  the read at @13; registers at @20 = reset values (C0SR 1, C0BR1 0); no access up to @100; `irq(0)` empty.
- gpdma_010_clock [A+B]: `m2m(0, 4, 10)`; clock off at @12 (after W@12), on at @50: next accesses R@51, W@52, R@53, W@54,
  R@55, W@56 (TCF @56); nothing in [@13, @50]. Rate change: `m2m(0, 4, 10)` fresh, clock 8 MHz from @12: the remaining 6
  accesses at 3.125, 3.25, .., 3.75 µs.
- gpdma_011_request_index [A+B]: channel 3 with `w(C3.TR2, 24)`, bytes, `w(C3.BR1, 1)`, enabled @10: `req(25, high)@20`
  gives no access to @40; `req(24, high)@40`: read @41. Channel 4 with REQSEL 125: `req(125, high)@20` → read @21.
- gpdma_012_bus_clock_off [machine][B]: GPDMA1EN = 0: `r(C0SR)` = 0, writes ignored, no warning, also for a DMA access by
  another master; after enable + 2 hclk C0SR = 1.

## Global registers
- gpdma_013_seccfgr [A]: `w(SECCFGR, 0xFFFF)` → 0; anchor `w(PRIVCFGR, 1)` → 1.
- gpdma_014_privcfgr [A+B+R]: `w(PRIVCFGR, 0xA5A5)@7` → 0xA5A5; channel 0 enabled waiting (`tdma(0, 2, 10)`, no request;
  the enable raises no warning: PRIV0 = 1 is no stubbed feature, GPDMA-117-stub-feature-use): `w(PRIVCFGR, 0xA5A4)@20` → still
  0xA5A5 and 1 new warning from this access (total 1); `w(PRIVCFGR, 0xA5A7)@21` → 0xA5A7, no new warning (total 1).
- `channel_attributes_reach_the_middleware` (GPDMA-018-privileged-channels, GPDMA-019-nonsecure-transfers; unit test
  in `crates/sim-periph-stm32/src/gpdma/tests/port_tests.rs`, a harness with both master ports and a spy middleware):
  PRIV1 = 1, PRIV0 = 0, channels 0 and 1 copy one word each into the spy's memory: channel 0's write unprivileged
  and nonsecure, channel 1's privileged and nonsecure; the spy refuses unprivileged accesses, so channel 0 ends with
  DTEF and channel 1 with TCF. To add: each channel also copies one word out of the spy's memory, and the spy sees
  channel 0's source read unprivileged and channel 1's privileged, both nonsecure.
- `gpdma_in_a_harness_issues_on_its_port` (GPDMA-019-nonsecure-transfers; `port_tests.rs`): channel 0, PRIV0 = 0,
  two word writes into the spy's memory, each on port 0, unprivileged and nonsecure; TCF.
- gpdma_015_rcfglockr [A]: `w(RCFGLOCKR, 0xFFFF)` → 0; anchor C0SR = 1.
- gpdma_016_misr [A+B]: `m2m(0, 1, 10)` and channel 9 `m2m(9, 1, 20)`: MISR = 1 at @12, 0x201 at @22; `w(C0FCR, 0x100)@30`
  → 0x200 at @30; with TCIE = 0 on channel 2, a TC sets C2SR.TCF but MISR bit 2 stays 0.
- gpdma_017_smisr [A+B]: in gpdma_016, `r(SMISR)` = 0 at @12 and @22 while MISR != 0.

## Channel registers
- gpdma_020_lbar [A+B]: `w(C0LBAR, 0xFFFF_FFFF)` → 0xFFFF_0000.
- gpdma_021_cr_fields [A+B]: `w(C0CR, 0x00C3_7F04)` → 0x00C3_7F04; `w(C0CR, 0x00C3_7F06)` (RESET) → 0x00C3_7F00 (RESET reads 0,
  SUSP cleared).
- gpdma_022_prio_locked [A+B]: `w(C0CR, 0x0040_0000)`; `tdma(0, 2, 10)` with CR 0x0040_0101 (waiting); `w(C0CR, 0x00C0_0101)`
  → PRIO still 01, 1 warning; `w(C0CR, 0x0040_0301)` → HTIE stored, no warning.
- gpdma_023_readonly_while_enabled [A+B]: waiting channel 0 (`tdma(0, 2, 10)`): one changing write each to LBAR, TR1, TR2, BR1,
  SAR, DAR, LLR: all unchanged, 7 warnings; `w(C0.SAR, S)` (same value): no warning; channel 12 enabled: TR3/BR2 changing
  writes ignored with a warning each. Positive: after a completed `m2m(1, 1, 10)` (EN 0) a TR1 write is accepted.
- gpdma_024_ie_writable [A+B]: waiting channel 0: `w(C0CR, 0x0000_7F01)` → all enables stored, EN 1; `w(C0CR, 0x101)` single
  write from idle (bench) stores TCIE and starts the transfer (TC raises `irq(0)`).
- gpdma_025_tr1 [A]: `w(C0TR1, 0xFFFF_FFFF)` → 0x4FFB_7BFB (SSEC, DSEC read 0).
- gpdma_026_tr2 [A+B]: `w(C0TR2, 0xFFFF_FFFF)` → 0xC33F_CE7F (bit 22 reads 0).
- gpdma_027_br1_tr3_br2 [A+B]: C0BR1 → 0x0000_FFFF; C12BR1 → 0xF7FF_FFFF; C12TR3 → 0x1FFF_1FFF; C12BR2 → 0xFFFF_FFFF.
- gpdma_028_llr [A+B]: C0LLR → 0xF801_FFFC; C12LLR → 0xFE01_FFFC.
- gpdma_029_sar_dar [A+B]: C0SAR, C0DAR: 0x1234_5678 and 0xFFFF_FFFF read back.
- gpdma_030_sr_fifol [R]: `tdma(1, 3, 10)`, `ackdrop(60)`, `req(60, high)@20`: `r(C1SR)@30` = 0x0001_0000 (one prefetched
  item, IDLEF 0); byte prefetch of gpdma_051: FIFOL = 4 at @30.
- gpdma_031_fcr [A+B]: after `m2m(0, 1, 10)` with TCIE|HTIE (CR 0x301): SR @12 = 0x301; `w(C0FCR, 0)@13` → 0x301;
  `w(C0FCR, 0x100)@14` → 0x201, `irq(0)` stays high (HTF·HTIE); `w(C0FCR, 0x7F00)@15` → 0x001, `irq(0)` falls @15.

## Enable and user setting errors
- gpdma_040_enable_instant [A+B]: `m2m(0, 4, 10)`: in the write instant (`same_instant` after the write) C0CR.EN = 1 and
  C0SR.IDLEF = 0; no access at @10.
- gpdma_041_en0_ignored [A+B]: `m2m(0, 4, 10)`; `w(C0CR, 0x100)@13`: EN still 1; accesses as gpdma_052 to the TC at @18.
- gpdma_042_reenable [B]: `m2m(0, 4, 10)`; `w(C0CR, 0x101)@13`: `acc` identical to gpdma_052 (no restart, SAR not reloaded).
- gpdma_043_usef [A+B]: `w(C0TR1, 0x3)` (SDW 11), BR1 4, CR 0x1001 (USEIE|EN)@10: C0SR @10 = 0x1001, EN 0, `irq(0)` rises @10;
  `acc` empty up to @100.
- gpdma_044_usef_causes [A+B]: from the valid word config, each change alone → USEF at the enabling write, no access:
  SDW_LOG2 11; DDW_LOG2 11; BNDT 0; BNDT 6 (not multiple of 4); SAR S + 2; DAR D + 2; BNDT 0 with LLR.UB1 = 1. Positive:
  the unchanged config runs (read @11).

## Data transfer
- gpdma_050_slots [A+B][derived]: channels 0 and 1 `m2m(.., 4, 10)` enabled in one `same_instant` at @10: every access is
  at a multiple of c and no two accesses share an instant (16 accesses at @11..@26).
- gpdma_051_fifo_rule [R][derived]: channel 2, `w(C2.TR1, 0x0000_0008)` (bytes, SINC), `w(C2.TR2, 0x419)` (DREQ, REQSEL 25),
  BR1 8, SAR S, DAR 0x4001_3828, enable @10, `ackdrop(25)`; `req(25, high)` at @20 and at @40 + 20j (j = 0..6): reads at
  @21, @23, @24, @25, @26, @42, @62, @82; writes at @22, @41, @61, .., @161; `ack(25)` at the write instants; TCF @161;
  no read at @27. SWREQ bytes: channel 0 with TR1 0x0008_0008, TR2 0x200, BR1 4, enable @10: R@11, W@12, R@13, W@14, ..,
  W@18 (write before read).
- gpdma_052_m2m_timing [A+B]: `m2m(0, 4, 10)`: `acc` = (11 R S), (12 W D 0xA000_0000), (13 R S+4), (14 W D+4 0xA000_0001),
  .., (18 W D+12 0xA000_0003); `r(C0SR)@17` TCF 0; @18: TCF, EN 0, IDLEF, `irq(0)` rises @18. The same with TR2 = 0x200 |
  0x43C (REQSEL/DREQ ignored). S3-dma size: `m2m(0, 1024, 10)`: last write and TCF at @2058.
- gpdma_053_increments [A+B]: SINC 0 / DINC 1: every read at S; SINC 1 / DINC 0: every write at D; half-words (TR1
  0x0009_0009): addresses step 2.
- gpdma_054_data [A+B]: bytes, half-words, words with equal widths: destination bytes equal source bytes for BNDT 12; no
  write at or beyond D + 12.
- gpdma_055_conversions [A]: byte → word PAM 00: source 0x80 → write 0x0000_0080; PAM 01 → 0xFFFF_FF80; word → byte PAM 00:
  0x1234_5678 → 0x78; PAM 01 → 0x12; half-word → byte PAM 01: 0xBEEF → 0xBE; DAR steps by dw, SAR by sw.
- gpdma_056_running_values [A+B]: `m2m(0, 4, 10)`: C0BR1 @11 = 12, @12 = 12, @13 = 8; C0SAR @11 = S+4; C0DAR @11 = D, @12 = D+4.
- gpdma_057_completion [A+B]: after gpdma_052: C0BR1 0, C0SAR S+16, C0DAR D+16, TR1/TR2/LLR unchanged, C0CR 0x100, C0SR 0x301.
- gpdma_058_htf [A+B]: `m2m(0, 4, 10)` with HTIE: HTF set @14 (not @12), `irq(0)` rises @14; BNDT 12: HTF @14; one word:
  HTF and TCF @12.
- gpdma_059_tcem [A+B]: TCEM 00, 01, 10, 11 (TR2 0x0000_0200 | TCEM<<30): HTF @14 and TCF @18 in each.
- gpdma_060_max_block [B]: BNDT 0xFFFC words: last write @(10 + 32766); BNDT 0xFFFF bytes (TR1 0x0008_0008): last write
  @(10 + 131070).
- gpdma_061_ch12 [B]: `m2m(12, 4, 10)` gives the gpdma_052 accesses and `irq(12)`; the byte DREQ case of gpdma_051 on channel
  12 prefetches 8 bytes (reads @21, @23..@29) before the second request.
- gpdma_062_reuse [A+B][derived]: after gpdma_052 (TCF @18): `w(C0.BR1, 8)@30`, `w(C0.SAR, S)@31`, `w(C0.DAR, D + 0x100)@32`,
  `w(C0.CR, 0x101)@33`: R@34 S, W@35 D+0x100, R@36 S+4, W@37 D+0x104, TCF @37. After the DTEF of gpdma_095 (@15, no
  RESET; S+8..S+12 stays unmapped): `w(C0.BR1, 8)@30`, `w(C0.SAR, S + 16)@31`, `w(C0.DAR, D)@32`, `w(C0.CR, 0x101)@33`:
  R@34 S+16, W@35 D, R@36 S+20, W@37 D+4, TCF @37.
- gpdma_064_equivalence [B]: `m2m(0, 64, 10)` with a CPU read of C0BR1, C0SAR, C0DAR, C0SR and of destination word k at every
  slot instant @10..@140: each value equals the beat-by-beat value of GPDMA-052-software-request, GPDMA-056-bndt-countdown at that instant.
  Also tested at board level: `crates/sim-board-stm32u585/tests/deferred_writers.rs` (the core reads destinations
  mid-transfer and sees the values instant-exact transfers give; see
  [decisions](decisions.md#a-board-test-of-gpdma-064-2026-11-16)).

## Hardware requests and acknowledge
- gpdma_070_reqsel [A+B]: TR2 REQSEL 126 (0x7E), SWREQ 0, enable @10, all 126 request lines high from @5: no access to
  @200; positive: REQSEL 60 in another harness gives a read at @11.
- gpdma_072_sampling [R]: `tdma(1, 3, 10)`, `ackdrop(60)`: `req(60, high)@20` → read @21 (not @20); a line high before the
  enable (`req(60, high)@5`, enable @10) → read @11; after the write at @22 and the drop at @22 the next slot @23 makes the
  prefetch read only (no write without a new request).
- gpdma_073_dreq0 [A+B]: channel 0, TR1 0x0008_0000 (bytes, DINC), TR2 0x18 (REQSEL 24), SAR 0x4001_3824, DAR D, BR1 3,
  enable @10; requester drops its line at each read (RDR read): `req(24, high)` at @20, @40, @60, dropped at @21, @41,
  @61: reads @21, @41, @61, writes @22, @42, @62, `ack(24)` at @22, @42, @62, TCF @62. Held line (FIFO with data):
  `req(24, high)@20` kept high: R@21, W@22, R@23, W@24, R@25, W@26.
- gpdma_074_dreq1_prefetch [A]: `tdma(1, 3, 10)`, `ackdrop(60)`, `req(60, high)` at @20, @40, @60: no access before @21;
  R@21 S, W@22 (BSRR, 0xA000_0000), R@23 S+4, W@41, R@42 S+8, W@61; `ack(60)` at @22, @41, @61; TCF @61; 3 reads.
- gpdma_075_ack [R]: SWREQ `m2m(0, 4, 10)`: no `ack` on any line; DREQ 0 (gpdma_073): `ack` at the write instants, not the
  reads; a failed write (gpdma_096 DREQ variant): no `ack`.
- gpdma_076_disabled_keeps_request [A+B]: `req(60, high)@5` held, channel 1 configured but enabled only @30 (`tdma(1, 1, 30)`):
  no access before @31; R@31, W@32, `ack(60)` @32. Suspended: `tdma(1, 3, 10)`, `ackdrop(60)`, request @20 (W@22), SUSP
  @25 (suspended @26), `req(60, high)@30`, resume @50: W@51 (`ack` @51), R@52.

## Arbitration
- gpdma_080_one_grant [A+B][derived]: channels 0 and 1 `m2m(.., 2, 10)` enabled in one `same_instant` @10, PRIO 00: @11 c0 R,
  @12 c1 R, @13 c0 W, @14 c1 W, @15 c0 R, @16 c1 R, @17 c0 W (TCF c0), @18 c1 W (TCF c1). A waiting DREQ channel 2
  (no request) changes nothing.
- gpdma_081_prio3 [A+B]: c0 PRIO 00, c1 PRIO 11, `m2m(.., 2, 10)` both @10: c1 at @11..@14 (TCF @14), c0 at @15..@18.
- gpdma_082_round_robin [A+B][derived]: c0, c1, c2 PRIO 11, one word each @10: @11 c0 R, @12 c1 R, @13 c2 R, @14 c0 W,
  @15 c1 W, @16 c2 W.
- gpdma_083_weighted [A+B][derived]: every channel `m2m(.., 400, 10)` (800 accesses each, so all channels offer during
  the whole window), enabled in one `same_instant` @10. c0 PRIO 00, c1 PRIO 01: grants @11..@18 = c0, c1, c1, c1, c0, c1,
  c1, c1; over @11..@410: c0 100, c1 300. c0 PRIO 00, c1 PRIO 10 (fresh): over @11..@610 c0 100, c1 500 (1 of every 6).
  c0 00, c1 01, c2 10 (fresh): over @11..@190 (180 slots) c0 20, c1 50, c2 110.
- `a_channel_sap_picks_the_port` (GPDMA-084-master-ports; `port_tests.rs`, both master ports attached): channel 0
  with SAP = 1, DAP = 0 and channel 1 with SAP = 0, DAP = 1, two words each: channel 0's two reads on port 1 and two
  writes on port 0, channel 1's two reads on port 0 and two writes on port 1; the two ports differ.

## Flags and interrupts
- gpdma_090_sticky [A+B]: `m2m(0, 1, 10)` (TCIE): TCF @12; second transfer without FCR: `w(C0.BR1, 4)@20`, `w(C0.SAR, S)@21`,
  `w(C0.DAR, D)@22`, `w(C0.CR, 0x101)@23` → TC @25, TCF stays, `irq(0)` = [(12,1)] only; `w(C0FCR, 0x300)@30` → `irq(0)`
  falls @30; third transfer (same writes @31..@33, enable @34) sets TCF and raises `irq(0)` @36.
- gpdma_091_irq_line [A+B]: per pair, a fresh harness, enables 0 at the event, then `w(C0CR, IE)@20` and `w(C0FCR, F)@22`:
  TCF/TCIE: `m2m(0, 1, 10)` with CR 0x001: TCF @12, `irq(0)` low; `w(C0CR, 0x100)@20` rises @20; `w(C0FCR, 0x100)@22` falls
  @22. HTF/HTIE: same transfer; `w(C0CR, 0x200)@20` rises @20; `w(C0FCR, 0x200)@22` falls @22 (TCF still set, TCIE 0).
  DTEF/DTEIE: `unmap(S, S + 4)`, `m2m(0, 1, 10)` with CR 0x001: DTEF @11; `w(C0CR, 0x400)@20` rises; `w(C0FCR, 0x400)@22`
  falls. USEF/USEIE: TR1 0x3, BR1 4, `w(C0CR, 0x001)@10`: USEF @10; `w(C0CR, 0x1000)@20` rises; `w(C0FCR, 0x1000)@22`
  falls. SUSPF/SUSPIE: `m2m(0, 4, 10)`, `w(C0CR, 0x005)@13`: SUSPF @14; `w(C0CR, 0x2005)@20` rises; `w(C0FCR, 0x2000)@22`
  falls. Independence: `m2m(1, 1, 30)` with TCIE in the TCF/TCIE harness: `irq(1)` rises @32, `irq(0)` has no change
  after @22.
- gpdma_092_no_ulef_tof [B]: transfers with LLR 0x0000_0100 and with TRIGPOL 01 complete (TCF) with ULEF = TOF = 0.

## Errors
- gpdma_095_read_error [A+B][derived]: `unmap(S + 8, S + 12)`, `m2m(0, 4, 10)` with DTEIE: R@11, W@12, R@13, W@14, failed R@15:
  C0SR @15 = DTEF | HTF | IDLEF (0x601; 8 of 16 bytes written by @14, GPDMA-058-half-transfer), EN 0, `irq(0)` rises @15, BR1 = 8, SAR = S + 8; no access after @15.
- gpdma_096_write_error [A+B][derived]: `unmap(D + 4, D + 8)`: failed W@14: DTEF @14, DAR = D + 4, BR1 = 8, SAR = S + 8; no
  access after @14. DREQ variant (`tdma` with DAR unmapped): no `ack(60)`.
- gpdma_096_write_error_fifo_cleared_m2m [derived] (GPDMA-096-destination-bus-error, G-GPDMA-12; `tests/gpdma_gaps.rs`): `unmap(D + 4, D + 8)`,
  `m2m(0, 4, 10)` with CR 0x401: C0SR @13 = 0x0001_0000 (one prefetched item); @14 DTEF | IDLEF set and FIFOL = 0
  (C0SR = 0x401); @100 FIFOL still 0, DTEF still set.
- gpdma_096_write_error_fifo_cleared_dreq [derived] (GPDMA-096-destination-bus-error, G-GPDMA-12; `tests/gpdma_gaps.rs`): BSRR unmapped,
  `tdma(1, 3, 10)`, `req(60)@20`: C1SR @21 = 0x0001_0000; @22 DTEF | IDLEF set, FIFOL = 0; no `ack(60)`.

## Suspend, resume, reset
- gpdma_100_suspend [A+B]: `m2m(0, 4, 10)`; `w(C0CR, 0x2105)@13` (SUSPIE|TCIE|SUSP|EN) after R@13: `r(C0CR)@13` has SUSP;
  C0SR @13 = 0x0001_0000 (FIFOL 1 after R@13, GPDMA-030-sr-flags); @14 = 0x0001_2001 (FIFOL 1, SUSPF, IDLEF), `irq(0)` rises @14; no access in [@14, @40]; BR1 8, SAR S+8,
  DAR D+4; EN 1.
- gpdma_101_resume [A+B]: continue: `w(C0CR, 0x101)@40`: IDLEF 0 at @40; W@41 (D+4, 0xA000_0001), R@42, W@43, R@44, W@45,
  TCF @45; SUSPF still set until `w(C0FCR, 0x2000)`.
- gpdma_102_reset [A+B]: suspended as gpdma_100; `w(C0CR, 0x2107)@20` (RESET): C0CR = 0x2100, C0SR = 0x2001 (SUSPF kept,
  FIFOL 0), BR1 8, SAR S+8, DAR D+4, TR1/TR2 unchanged; no access to @100. HAL_DMA_Init on an idle channel:
  `w(C0CR, 0x6)` → C0CR 0, C0SR 1. HAL_DMA_Abort: SUSP, poll SUSPF, RESET, `w(FCR, 0x7F00)` → C0SR 0x1, `irq(0)` low.
- gpdma_103_reset_active [A+B][derived]: `m2m(0, 4, 10)`; `w(C0CR, 0x103)@12`: accesses as gpdma_052, TCF @18, C0CR 0x100.
  Fresh: `w(C0CR, 0x107)@12` (SUSP|RESET): `r(C0CR)@12` = 0x105; @13 suspension and reset: C0CR 0x100, IDLEF, SUSPF set,
  no access after @12.

## Stubbed features
- gpdma_117_stub_warning [A+B]: valid enables, each in a fresh harness: LLR 0x0000_0100 → 1 warning, accesses and TCF as
  gpdma_052; SBL_1 = 3 → 1 warning, singles as gpdma_052; TRIGPOL 01 → 1 warning, no wait for a trigger; PAM 10 with byte →
  word → 1 warning, data zero-extended as PAM 00; the bench configs (`m2m`, `tdma`) → no warning.
- gpdma_117_built_no_warning [R]: valid enables of `m2m(0, 4, 10)`, each in a fresh harness: with SAP = 1 and
  DAP = 1 in C0TR1 → no warning, accesses (on port 1) at the instants, addresses and values of gpdma_052 and TCF as
  there; with `w(PRIVCFGR, 1)` first → no warning, accesses
  and TCF as gpdma_052; with LAP = 1 in C0CR (LLR = 0) → no warning, accesses and TCF as gpdma_052.
- gpdma_045_usef_other [stub][A]: packing with BNDT not a multiple of dw; unaligned SAO on channel 12 → USEF.
- gpdma_071_shared_reqsel [stub][A+B]: two channels on REQSEL 60: served by arbitration order.
- gpdma_077_block_request [stub][A+B]: BREQ = 1: one request moves the whole block.
- gpdma_085_port_arbitration [stub][A+B]: channel 0 with SAP = DAP = 0 and channel 1 with SAP = DAP = 1, both PRIO 00,
  enabled @10: the two ports each grant on their own, so accesses on port 0 and port 1 overlap in time.
- gpdma_086_link_port [stub][R]: LAP = 1, PRIV0 = 1, LLR ≠ 0: each 32-bit read of the next LLI on port 1, privileged,
  nonsecure.
- gpdma_097_link_error [stub][A]: LLI load from unmapped memory → ULEF, EN 0, IDLEF 1.
- gpdma_104_susp_idle [stub][A]: SUSP = 1 on an idle channel: SUSPF behavior.
- gpdma_110_linked_list [stub][A+B]: LLR ≠ 0 with UT1..ULL: next LLI loaded after the block; LSM = 1 stops after one LLI.
- gpdma_111_2d [stub][A+B]: channel 12 with SAO/DAO, BRC: addresses jump per burst and per block.
- gpdma_112_bursts [stub][A+B]: SBL_1 = 3: one 4-beat AHB burst per request.
- gpdma_113_triggers [stub][A+B]: TRIGPOL 01, TRIGM 00: block waits for the trigger edge; `gpdma_chx_tc` 1-cycle pulse; TOF.
- gpdma_114_packing [stub][A+B]: PAM 10 byte → word packs 4 bytes per write; SBX/DBX/DHX exchange.
- gpdma_115_low_power [stub][A]: clock request to the RCC; Stop 0/1; DBGMCU suspend.

## Register privilege protection
Target: `tests/gpdma/privilege.rs`. `wu`/`ru` are the fixture's word accesses by unprivileged software. The values V
are LBAR 0x2000_0000, TR1 0x000A_000A, TR2 0x200, BR1 16, SAR `S`, DAR `D`, LLR 0x0000_0100, and on channels 12 and 13
also TR3 0x0001_0001 and BR2 0x1234_5678. Every V is inside its writable mask (GPDMA-005-reserved-writable-masks).
- gpdma_118_privileged_reads [R]: `w(PRIVCFGR, 0x1001)` (channels 0 and 12 privileged), V written by privileged
  software to channels 0, 1, 12 and 13, CR = 0x100. For each register: `r` of channel 0 or 12 → V, `ru` of it → 0, and
  `ru` of channel 1 or 13 → V. `ru(C0CR)` → 0 and `ru(C1CR)` → 0x100; `ru(C0SR)` → 0 and `ru(C1SR)` → 1.
  `ru(PRIVCFGR)` → 0x1001 (readable unprivileged). MISR, fresh: `w(PRIVCFGR, 1)`, one-word copies with TCIE on
  channels 0 and 9 enabled @10; @20: `r(MISR)` → 0x201, `ru(MISR)` → 0x200 (MIS0 of the privileged channel 0 reads
  0); `ru(C0SR)` → 0, `r(C0SR)` → 0x301, `ru(C9SR)` → 0x301.
- gpdma_119_privileged_writes [R]: `w(PRIVCFGR, 0x1001)`; V written by unprivileged software to channels 0, 1, 12 and
  13: channel 0's and 12's registers read their reset value 0, channel 1's and 13's read V. `wu(C0CR, 0x100)` → C0CR
  0; `wu(C1CR, 0x100)` → C1CR 0x100. Enable: channel 0 configured by privileged software (`m2m_cfg(0, 4)`),
  `wu(C0CR, 0x101)@10` → no access to @20, C0CR 0, C0SR 1. `w(C0CR, 0x101)@30` → the accesses of gpdma_052 moved by
  20 slots (`m2m_acc(31, 4, S, D)`). While it runs, @32: `wu(C0TR1, 0x0002_0002)` and `wu(C0CR, 0x105)` (SUSP)
  change nothing: C0TR1 still 0x000A_000A, all four words copied by @38, C0SR 0x301. @40: `wu(C0FCR, 0x7F00)` →
  C0SR still 0x301; `w(C0FCR, 0x7F00)` → C0SR 1. No warning in the whole test: the locked-field write of C0TR1 never
  reached the field.
- gpdma_124_privcfgr_unprivileged_write [R]: `w(PRIVCFGR, 1)`: `wu(PRIVCFGR, 0)` → 1 (the privileged channel 0
  kept); `wu(PRIVCFGR, 3)` → 1 (PRIV1 of the unprivileged channel 1 not set); `wu(PRIVCFGR, 0xFFFF)` → 1. Channel 0
  enabled (`m2m(0, 4, 10)`), @12: `wu(PRIVCFGR, 0)` → 1 and no warning (GPDMA-014-privcfgr-storage's warning does
  not apply); then, after the block, `w(PRIVCFGR, 2)@20` → 2 (privileged software still writes it).

## Machine wiring
- gpdma_120_board [machine][A+B+R]: board build: `irq(0)` → NVIC 29, `req[24]`/`[25]` ← USART1, `req[60]` paired with TIM2
  `upd_dma`: the request in, the acknowledges back to TIM2 (TIM2 line low again after the beat); the acknowledges of
  `req[25]` unused.
- gpdma_121_machine_bus [machine][A+B]: a channel writing a byte to an APB register (USART1 TDR) arrives as a 32-bit write
  with the byte duplicated; a write into a gated window is ignored without DTEF (STM32 policy); an access into an
  unmapped address gives DTEF; a write into translated code invalidates the block.
- gpdma_122_s3_dma [machine][B]: bench S3-dma: each block's TC at `t_w(EN) + 2048 c`, destination verified.
- gpdma_122_s3_timdma [machine][A+B]: S3-timdma configuration with TIM2 (board test: `tim-dma-rearm` image, 4 MHz, 40
  cycles per update; bench image at 160 MHz): BSRR writes at `next(t_UEV)`, the first of a block at
  `next(max(t_UEV, t_w(EN))) + c`, one per update, none lost across the re-arm; 3 blocks in the board test, 100 in the
  bench.

## Coverage
Requirements: 90 active, 2 retired (116, 123) (`in` 77: GPDMA-001-register-window..GPDMA-019-nonsecure-transfers, GPDMA-020-lbar-storage..GPDMA-031-fcr-clear-flags, GPDMA-040-enable-start..GPDMA-044-invalid-config-rules, GPDMA-050-bus-slots..GPDMA-062-restart-after-end, GPDMA-064-instant-timing, 070, 072..076, 080..084, 090..092, 095, 096,
100..103, 117..119, 120..122, 124; `stub` 13: 045, 071, 077, 085, 086, 097, 104, 110..115). Tests: 92 named in
this plan's model-test form (79 for `in` requirements, 13 `[stub]`) and 3 unit tests of `src/gpdma/tests/port_tests.rs` named by
their requirements (GPDMA-018-privileged-channels, GPDMA-019-nonsecure-transfers, GPDMA-084-master-ports); `[machine]` 7 (GPDMA-012-hclk-gating, GPDMA-120-board-mapping..GPDMA-122-s3-configurations machine-only; GPDMA-001-register-window/GPDMA-002-channel-interrupts also model tests); `[derived]` 9.
Checked by script: 0 uncovered, 0 orphans, 0 duplicate names, no `[stub]` test on an `in` requirement. Every model test
fails on the unimplemented model (Fixture). Renode transcriptions: none (Renode sources not in the cache).
