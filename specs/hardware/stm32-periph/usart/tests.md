# USART model test plan

The model tests of the [USART requirements](spec.md): each test maps onto `Harness` calls
(`sim_machine::Harness`: `access` with `Request::write`/`Request::read`, narrow by `with_size`, on another port by `on`, `advance`, `advance_to`, `drive`, `clock`, `push`, `output`,
`history`, `partner`, `warnings`, `same_instant`) on the USART's port handles, as in the [RCC test plan](../rcc/tests.md). The plan merges both planners' test sets
(`archive/extractions/usart/` at `922dd838`) aligned to the reconciled IDs and
applies the decisions listed in [spec.md](spec.md) (C1-C4, P1-P18, errata, timing convention, uart.md line
interface). Expected values come from RM0456 r7, ES0499 r12, the SVD, and the signed-off
[uart.md](../../../../legacy/docs/reference/interfaces/uart.md) only. Origin: [A] / [B] / [A+B] / [R] (reconciler). Target:
[`tests/usart/`](../../../../legacy/crates/sim-periph-stm32/tests/usart/) and the `usart_*.rs` files of [tests/](../../../../legacy/crates/sim-periph-stm32/tests/).
Tags: `[stub]` = the requirement is v1: stub; planned only, written as code on promotion (P5 as revised).
`[machine]` = needs the machine builder (wiring, several instances, aliases), not the single-model harness.
`[deferred: <key>]` = waits for a missing piece (section [Deferred](#deferred)). `bounded(T11)` = the RM gives no
instant (0.5 stop bit, USART-065-rdr-load); the test asserts the two bounds only. No test carries an `[OPEN-xx]` tag.
Tests asserting a flag effect "in the write/read instant" follow timing convention item 1a.
Bus accesses: the sub-word test puts `ApbBridge`'s middleware in front of the USART in its harness
(USART-118-sub-word-access), as the machine has it in front of the APB bus; the other tests make word accesses.
No test carries a `[UNRESOLVED C-0n]` tag (C1-C4 are decided) or a `bounded(T1..T8)` tag (the convention decides them).

## Fixture
The common fixture of every test.

- `Harness::of(Usart::usart().build())` (USART1..3; `Usart::uart().build()` for UART4/5) unless stated (base
  0x4001_3800), the errata parameters at their default `Feature::Present`. `reset` released.
  `clock(kernel_clock, 16 MHz)` at t = 0 (the model has no bus-clock input), PRESC=0 → kc = 62.5 ns. BRR=0x00A0, OVER8=0 → Tbit = 160 kc = 10 µs, S = 10 kc. M=00, PCE=0,
  STOP=00 → F=10, frame = 1600 kc. Every access is made on a kc boundary, so "next kc" = t_w + 1 kc.
- `w(REG,v)`, `r(REG)`: 32-bit privileged CPU accesses; `w8/w16/r8/r16`: sub-word. `wd`/`rd`: the same access with
  GPDMA1 as its master, port 1 of the test core (`h.on(TestPort::P1).access(..)`). `adv(n)`: advance n kc; "at t" = after `advance_to(t)`; "in the
  write instant" = a read in the same instant right after the write (`same_instant`).
- `setup(bits)`: with UE=0 write BRR=0x00A0, CR2=0, CR3=0, then CR1 = bits|UE at t0.
- `ready` = t0 + 1760 kc (the idle frame of USART-039-te-idle-frame runs t0+1 .. t0+1601).
- Line (uart.md types): `fmt` = `Format { bit_time: 10 µs, data_bits: 8, parity: None, stop: One }` (matches the
  receiver). `ch(data, [parity_bit], [stop_ok], [fmt])` = `Symbol::Char`. `rx(t_r, symbol)` = `push(rx,
  UartRx::Symbol(symbol))` at t_r + ½·bit_time (t_r + 80 kc for `fmt`): the start edge is t_r; the USART takes the
  item 1 ps after the push (spec.md "Input sampling"). `rx_break(t_r, bits)` = `Symbol::Break { bits, bit_time: 10 µs }`
  delivered at t_r + 80 kc. `cut(t, bits_sent, line)` = `push(rx, UartRx::Truncated(Truncated {..}))` at t. `tx()` =
  `history(tx)`: list of (time, `Start(symbol)` | `Abort`); `t_S` = time of a `Start`. `irq` = `output(irq)`. The DMA
  requests are `output` of the GPDMA1 end of `dma_tx` and `dma_rx` (`partner`). `warn()` = `warnings()`.
- A reaction to a sampled input (`reset`, `kernel_clock`, `rx`) runs 1 ps after the source changes; a read after the
  run to that instant sees its effects.
- Fail on the unimplemented model (a skeleton that reads 0, ignores writes, emits nothing): each test asserts a non-zero
  read, an emitted `Start`/`Abort`, an `irq` level 1 or a flag set. A "shall not" test has a positive part.
- Instants are exact. Assertion blocks name the requirement and print expected vs actual plus `tx()` and the last
  `warn()` entries.

## Instances, layout, reset
- usart_001_bases [A+B]: per instance (the fixture's description of each of the five instances): with UE=0 `w(BRR, 0x1234)` → 0x1234 at
  the instance's base (`UsartInstance::base()` = 0x4001_3800, 0x4000_4400, 0x4000_4800, 0x4000_4C00, 0x4000_5000).
- usart_001_bases_machine [A+B] [machine]: U585 machine: the other instances' BRR still read 0; the secure alias
  base + 0x1000_0000 reads the same 0x1234. USART2..UART5 parts: [deferred: MACHINE-INST].
- usart_002_irq_output [B]: per instance: setup(TE), TCIE=1, TDR=0x00 at ready: `irq` = 0 at t_S + 1599, 1 at
  t_S + 1600.
- usart_002_irq_numbers [B] [machine]: per instance the NVIC line 61/62/63/64/65 goes high, the other four stay low.
  USART2..UART5 parts: [deferred: MACHINE-INST].
- usart_003_dma_mapping [A] [machine]: per instance, DMAR=1 + one received char → GPDMA1 request
  input 24/26/28/30/32 high; DMAT=1 → 25/27/29/31/33 high. USART2..UART5 parts: [deferred: MACHINE-INST].
- usart_004_register_offsets [B]: with UE=0 write CR2=0x0000_0010, CR3=0x0000_0001, BRR=0x0123, GTPR=0x0201, RTOR=0x05,
  PRESC=0x2, AUTOCR=0x0000_0007; read each back at its offset → same values.
- usart_004_writable_masks [B] (P2): with UE=0 write 0xFFFF_FFFF to CR2, CR3, BRR, GTPR, RTOR, PRESC; read back the SVD
  writable masks: CR2 0xFFFF_FF79, CR3 0xFF8E_FFFF (CR3.WUS/WUFIE bits 22:20 read 0), BRR 0x0000_FFFF, GTPR
  0x0000_FFFF, RTOR 0xFFFF_FFFF, PRESC 0x0000_000F.
- usart_005_ro_wo [A+B] (P7): setup(TE|RE); at ready `w(ISR, 0)`, `w(RDR, 0x55)`: ISR still has TXE=1, TC=1, TEACK=1,
  REACK=1; `r(RDR) & 0x1FF` == 0; `r(RQR)` == 0 and `r(ICR)` == 0 after `w(RQR, 0)` and `w(ICR, 0)` (anchor: TC=1).
- usart_006_reset_values [A+B]: with UE=0 write CR1=0x2000_960C, CR2=0x0008_3000, CR3=0xA000_1800, BRR=0x0681,
  GTPR=0x0201, RTOR=0x05, PRESC=1, AUTOCR=0x0004_0003; read back (precondition); `reset` asserted at t_x, released at
  t_x + 1 kc: CR1, CR2, CR3, BRR, GTPR, RTOR, PRESC, TDR, RDR == 0, AUTOCR == 0x8000_0000, ISR == 0x0280_00C0.
- usart_006_teclren [R] (P15): `w(AUTOCR, 0)` → reads 0 and one new warning; `w(AUTOCR, 0x8000_0000)` → reads
  0x8000_0000 and no new warning.
- usart_007_isr_reset_full [A+B]: USART1, USART2, USART3 fresh: ISR == 0x0280_00C0.
- usart_008_isr_reset_basic [A+B] (C1): UART4, UART5 fresh: ISR == 0x0080_00C0.
- usart_009_basic_no_sync [A] (P3): UART4, UE=0: `w(CR2, 0x0000_0800)` (CLKEN) → CR2 reads 0; BRR=0x00A0;
  `w(CR1, TE|UE)` at t0; TDR=0x55 at ready → `tx()` = [(ready + 1, Start(ch(0x55)))].
- usart_009_basic_no_smartcard [A] (P3): UART4, UE=0: `w(CR3, 0x20)` (SCEN) → CR3 reads 0; M=01, PCE=1, PS=0, STOP=10;
  `w(CR1, M0|PCE|TE|UE)` and TDR=0x55 at t0: the idle frame is sent (no smartcard 1-bit delay): first t_S =
  t0 + 1 + 12·160, symbol `ch(0x55, Some(false), true, {10 µs, 8, Even, Two})`.
- usart_009_basic_reserved_masks [R] (P3): with UE=0 write CR2, CR3 and GTPR = 0xFFFF_FFFF and CR1 = 0x0800_0000
  (EOBIE): UART4 and UART5 read CR2 0xFFFF_F070, CR3 0xFE80_FFCF, GTPR 0x0000_00FF, CR1 0; USART1 reads 0xFFFF_FF79,
  0xFF8E_FFFF, 0x0000_FFFF, 0x0800_0000.
- usart_010_bit_aliases [B]: FIFOEN=0: TDR=0x00 at ready, TDR=0x11 at t_S + 100 → ISR bit 7 reads 0 in that write
  instant. FIFOEN=1: the same two writes → bit 7 still reads 1.
- usart_011_fifo_bits_zero [B]: FIFOEN=0, setup(TE|RE), rx(ready, ch(0x5A)): at RXNE=1 ISR bits 27, 26, 24 read 0.
- usart_011_txfe_nofifo [R] (P14): FIFOEN=0, setup(TE): bit 23 = 1 at ready; TDR=0x00 at ready (moves at ready + 1),
  TDR=0x11 at ready + 100 (held): bit 23 = 0 at ready + 100 and at t_S1 + 1599, 1 at t_S1 + 1600 (moved); bit 23
  equals TXE throughout.

## Register access rules
- usart_012_protected_ue0 [A]: reset; with UE=0 write CR1=0x2000_9600, CR2=0x0008_3000, CR3=0xA000_1800, BRR=0x0681,
  PRESC=1, GTPR=0x0201, AUTOCR=0x0004_0003; read back the same values.
- usart_012_protected_ue1 [R] (P1): setup(TE) (CR1=0x0009); `w(CR1, 0x0000_104D)` (M0 protected, TCIE free) → CR1
  reads 0x0000_004D and one new warning; `w(BRR, 0x0140)` → BRR reads 0x00A0 and one new warning; a following TDR=0x00
  gives bit_time 10 µs and data_bits 8.
- usart_013_same_write_ue [A+B]: reset; BRR=0x00A0; one write CR1 = UE|TE|FIFOEN|M0|PCE|PS|OVER8 (0x2000_9609) at t0:
  CR1 reads 0x2000_9609; TDR=0x00 at t0 → first `Start` at t0 + 1 + 11·80 with `ch(0x00, Some(true), true, {5 µs, 8,
  Odd, One})` (OVER8: Tbit 80 kc); a second TDR write during that frame leaves bit 7 = 1 (TXFNF).
- usart_014_icr_clear_each [A+B]: one sub-case per flag, produced by its own stimulus (PE, FE, ORE, IDLE, TC, CMF,
  RTOF, TXFE in FIFO mode). Write ICR=0 → flag still 1; write only its xxCF bit → flag 0 in the write instant, all
  other ISR bits unchanged. NE: [deferred: v2 pin view]. CTSIF, LBDF, EOBF, UDR, TCBGT: in their [stub] tests.
- usart_014_icr_reserved_ignored [A]: TC=1 and IDLE=1; `w(ICR, 0xFFFC_0400)` (reserved bits only) → ISR unchanged.
- usart_015_errors_sticky [B]: M=00, PCE=1, PS=0 (receiver format {10 µs, 7, Even, One}): rx of `ch(0x35, Some(true),
  false)` (bad parity, broken stop): after RXNE=1, `r(RDR)`: PE and FE still 1; `w(ICR, PECF|FECF)` → both 0.
- usart_016_rqr_zero_bits [A]: FIFOEN=1, one char received (RXFNE=1), TX idle: `w(RQR, 0)` → RXFNE still 1, `tx()`
  empty, SBKF=0. Then `w(RQR, 0x08)` → RXFNE=0 in the write instant (positive part).
- usart_017_ue_off_stops_tx [A+B]: setup(TE), TDR=0x00 at ready (t_S = ready + 1); at t_S + 480 `w(CR1, TE)` (UE=0):
  `tx()` = [(t_S, Start), (t_S + 480, Abort)] and nothing more over 3200 kc; CR2/CR3/BRR/PRESC/RTOR/GTPR read back
  unchanged.
- usart_017_ue_off_keeps_config [A]: CR2=0x2000, CR3=0x1000, BRR=0x200, then UE 1→0: all read back.
- usart_018_ue_off_resets_isr [A+B] (C2): setup(TE|RE); rx two chars without reading (RXNE=1, ORE=1), wait for IDLE=1;
  `w(CR1, TE|RE)` (UE=0) at t_w: ISR == 0x0280_00C0 in the write instant (TXE, TC, TXFE, TCBGT set; PE..BUSY, TEACK,
  REACK clear). UART4 variant: 0x0080_00C0. FIFOEN=1 variant with 3 entries in the TXFIFO: 0x0280_00C0.
- usart_019_ue_off_drops_dma [A+B]: DMAT=1, DMAR=1, one char received: both requests high; write
  UE=0 → both low in the write instant.
- usart_020_regs_without_kerck [A]: `kernel_clock` never driven (off), UE=0: write/read BRR=0x1234 and CR2=0x2000.

## Clocks and baud rate
- usart_021_presc_all_codes [A+B]: for PRESCALER p in 0..11, BRR=0x0010, TDR=0x01: the symbol's `bit_time` ==
  16·div(p) cycles of 16 MHz, div = [1,2,4,6,8,10,12,16,32,64,128,256]; TC at t_S + 10·16·div(p) kernel cycles.
- usart_021_presc_reserved [A+B]: p = 12, 13, 14, 15: `bit_time` == 16·256 kernel cycles.
- usart_022_over16 [A+B]: BRR=0x0341: `bit_time` 833 kc, TC=0 at t_S + 8329, 1 at t_S + 8330; BRR=0x008B: 139 kc,
  TC at t_S + 1390; BRR=0x0010 (boundary): 16 kc.
- usart_022_tx_rx_same_rate [B]: BRR=0x0341 (S = 52.0625 kc); rx(t_r, ch(0x3C) with bit_time 833 kc): RXNE=0 at
  t_r + 8017, RXNE=1 and RDR=0x3C, PE=FE=0 at t_r + 8018 (= ceil(9·833 + 10·52.0625), spec.md "Timing").
- usart_023_over8 [A+B]: OVER8=1, BRR=0x0681 → `bit_time` 833 kc, TC at t_S + 8330; BRR=0x0064 → 52 kc; BRR=0x00A0
  → 80 kc.
- usart_023_over8_brr3 [R] (P9): OVER8=1, BRR=0x00A8 → `bit_time` 80 kc and one warning; BRR=0x0007 (USARTDIV<16)
  → 7 kc and one warning.
- usart_024_over8_rx [B]: OVER8=1, BRR=0x00A0; rx(t_r, ch(0x5A) with bit_time 80 kc): RXNE=0 at t_r + 779, RXNE=1 and
  RDR=0x5A at t_r + 9·80 + 6·10 = t_r + 780.
- usart_024_sample_count [R] [deferred: v2 pin view]: OVER8=1, ONEBIT=0: frame 0x00 with bit 3 high during its sample 4 only
  ([3·S, 4·S)): NE=1; the same pulse at sample 1 → NE=0.
- usart_025_brr_rewrite [B]: send 0x01 (`bit_time` 160 kc); UE=0, BRR=0x0140, UE=1; send 0x01: `bit_time` 320 kc.
- usart_126_kernel_clock [R]: `drive_clock(kernel_clock, 8 MHz)`: BRR=0x00A0 → `bit_time` 20 µs, TC at t_S + 200 µs.
  `drive_clock(kernel_clock, off)` at t_x (TX idle, TE=1), TDR=0x00 at t_x + 10 µs: no `Start` up to t_x + 1 ms;
  `drive_clock(kernel_clock, 8 MHz)` at t_y = t_x + 1 ms: `Start` at t_y + 1 cycle (125 ns).

## Character format
TX symbols; `tx()` after one TDR write at ready unless stated.

- usart_026_frame_8n1 [A+B]: TDR=0xA5: `tx()` = [(ready + 1, Start(ch(0xA5, None, true, fmt)))]; TC=0 at t_S + 1599,
  1 at t_S + 1600.
- usart_027_m_9bit [A+B]: M=01, TDR=0x1A5: `ch(0x1A5)` with data_bits 9; TC at t_S + 11·160.
- usart_027_m_7bit [A+B]: M=10, TDR=0x7F → data 0x7F, data_bits 7; TDR=0x80 → data 0x00; TC at t_S + 9·160.
- usart_027_m11 [R] (P10): CR1 with M1=M0=1: TDR=0x1A5 → data 0xA5, data_bits 8 (as M=00); one warning.
- usart_028_stop2 [A+B]: STOP=10, two TDR writes: format stop Two; second t_S = first t_S + 11·160; TC at first
  t_S + 22·160.
- usart_028_stop1_boundary [A]: STOP=00: TC=0 at t_S + 1599, 1 at t_S + 1600.
- usart_028_stop_half [R]: STOP=01, two writes: format stop Half; second t_S = first t_S + 1520 kc (9.5·Tbit).
- usart_028_stop_one_half [R]: STOP=11, two writes: format stop OneAndHalf; second t_S = first t_S + 1680.
- usart_029_lsb_first [B]: TDR=0x01 → data 0x01.
- usart_029_msb_first [A+B]: MSBFIRST=1, TDR=0x01 → data 0x80 (line order); M=01 TDR=0x100 → data 0x001;
  M=10 TDR=0x40 → data 0x01.
- usart_030_parity_even_8 [A]: M=00, PCE=1, PS=0, TDR=0x35: `ch(0x35, Some(false))`, data_bits 7, Even; TDR=0xB5 →
  the same symbol.
- usart_030_parity_odd [A+B]: M=00, PCE=1, PS=1: TDR=0xFF → `ch(0x7F, Some(false))`; TDR=0x80 → `ch(0x00, Some(true))`.
- usart_030_parity_9bit [A+B]: M=01, PCE=1, PS=0: TDR=0x0B → `ch(0x0B, Some(true))`, data_bits 8; TDR=0x03 →
  `ch(0x03, Some(false))`.
- usart_030_parity_7bit [B]: M=10, PCE=1, PS=0, TDR=0x01 → `ch(0x01, Some(true))` with data_bits 6, Even; TDR=0x41 →
  `ch(0x01, Some(true))` (bit 6 replaced by parity); TC at t_S + 9·160.
- usart_031_rx_parity_in_rdr [A+B]: M=00, PCE=1, PS=0 (format {10 µs, 7, Even, One}): rx `ch(0x35, Some(false))` →
  RDR=0x35, PE=0; rx `ch(0x35, Some(true))` → RDR=0xB5, PE=1.
- usart_032_tdr_mask [A]: M=00, TDR=0x1AA → data 0xAA; TC at t_S + 1600.
- usart_033_datainv_tx [A+B]: DATAINV=1, TDR=0x0F → data 0xF0. M=01, PCE=1, PS=0, TDR=0x01 → data 0xFE,
  parity_bit Some(false) (parity 1, inverted).
- usart_033_datainv_rx [B]: DATAINV=1: rx `ch(0xF0)` → RDR=0x0F.
- usart_034_txinv [A+B] [deferred: v2 pin view]: TXINV=1: idle TX low; TDR=0x00: start high, data high, stop low.
- usart_034_v1_deviation [R]: TXINV=1 (UE=0), setup(TE), TDR=0x0F at ready: `Start(ch(0x0F))` unchanged at ready + 1
  and at least one new warning by then.
- usart_035_rxinv [A+B] [deferred: v2 pin view]: RXINV=1, RX idle low, inverted frame of 0xA5 → RDR=0xA5, FE=0.
- usart_035_v1_deviation [R]: RXINV=1 (UE=0), setup(RE), rx `ch(0xA5)`: RDR=0xA5, FE=0 at t_r + 1540, and at least one
  new warning by then.
- usart_036_swap [A+B] [machine] [deferred: v2 pin view]: SWAP=1: TDR=0x55 appears on the RX pin, TX pin not driven; frame 0x3C
  on the TX pin → RDR=0x3C.
- usart_036_v1_deviation [R]: SWAP=1 (UE=0), setup(TE|RE), TDR=0x55 at ready: `Start(ch(0x55))` unchanged at ready + 1,
  rx `ch(0x3C)` → RDR=0x3C, and at least one new warning.

## Transmitter
- usart_037_tx_idle [A+B]: setup(TE): `tx()` empty from t0 to ready + 8000; then TDR=0x00 → `Start` at the next kc.
- usart_038_v1_idle [R]: setup(0) (UE=1, TE=0), TDR=0x42 at t0: `tx()` empty (no `Start`, no `Abort`) up to t0 + 3200;
  `w(CR1, UE|TE)` at t1: `Start(ch(0x42))` at t1 + 1601 (the line was idle before).
- usart_038_tx_released [A+B] [deferred: v2 pin view]: setup(0): TX not driven by the USART; set TE: driven high; clear UE:
  not driven (P4; v1 deviation U7).
- usart_039_idle_preamble [A+B]: setup(TE) and TDR=0x00 at t0 (same instant): `tx()` = [(t0 + 1601, Start(ch(0x00)))]
  exactly.
- usart_040_idledis [A+B]: AUTOCR.IDLEDIS=1 (UE=0); setup(TE) and TDR=0x00 at t0: `Start` at t0 + 1.
- usart_041_te_pulse [B]: TDR=0x00 at ready (t_S1); at t_S1 + 160 `w(CR1, UE)`: TEACK=0 in the write instant; at
  t_S1 + 320 `w(CR1, UE|TE)` and TDR=0x00: second `Start` at t_S1 + 3200 (frame, then one idle frame); `tx()` holds no
  `Abort` (the first character completes, USART-041-te-toggle-idle-frame).
- usart_041_te_cleared_holds_queue [R] (coverage addition 2026-10-21): setup(TE); TDR=0x01 at ready (t_S1 = ready + 1),
  TDR=0x02 at t_S1 + 100 (held, TXE=0); `w(CR1, UE)` (TE=0) at t_S1 + 480: `tx()` = [(t_S1, Start(ch(0x01)))] through
  t1 = t_S1 + 4800 (the first character completes, no `Abort`, USART-041-te-toggle-idle-frame, USART-123-line-drive-cut; no new `Start` while TE=0, USART-119-tdr-write-te-off),
  TXE=0 at t_S1 + 1600 and at t1 (0x02 held); `w(CR1, UE|TE)` at t1: `Start(ch(0x02))` at t1 + 1601 (idle frame
  t1 + 1 .. t1 + 1601, USART-039-te-idle-frame, USART-119-tdr-write-te-off), TXE=0 at t1 + 1600, 1 at t1 + 1601.
- usart_042_teack [A+B]: `w(CR1, UE|TE)` at t0: TEACK=1 in the write instant; `w(CR1, UE)` at t1: TEACK=0 in the write
  instant.
- usart_043_reack [A+B]: the same with RE and REACK.
- usart_044_tdr_clears_txe [A+B]: TDR=0x00 at ready (t_S1 = ready + 1); TDR=0x11 at t_S1 + 100: TXE=0 in the write
  instant and at t_S1 + 1599, TXE=1 at t_S1 + 1600.
- usart_045_txe_set_on_move [A+B] (R6, T1): TDR=0x55 at t_w = ready: TXE=0 in the write instant; `Start` at t_w + 1;
  TXE=1 and TC=0 at t_w + 1.
- usart_046_back_to_back [A+B]: TDR=0x01 at ready, TDR=0x02 at t_S1 + 1 (TXE=1): t_S2 = t_S1 + 1600 exactly; TXE=0 in
  [t_S1 + 1, t_S2), 1 at t_S2; symbol 2 data 0x02.
- usart_046_held_during_idle [B]: setup(TE) and TDR=0x00 at t0; TDR=0x11 at t_S1 = t0 + 1601 (TXE=1): `Start`s at
  t_S1 and t_S1 + 1600.
- usart_047_tc_after_frame [A+B]: ICR=TCCF, TDR=0x55: TC=0 at t_S + 1599, TC=1 at t_S + 1600.
- usart_047_tc_stop2 [A]: STOP=10: TC=0 at t_S + 1759, 1 at t_S + 1760.
- usart_047_tc_fifo [B]: FIFOEN=1, three bytes queued: TC=0 at t_S1 + 1600 and t_S2 + 1600, TC=1 at t_S3 + 1600.
- usart_048_tc_not_between [A+B]: two back-to-back frames: TC=0 at t_S1 + 1600; TC=1 at t_S2 + 1600.
- usart_048_tc_not_after_idle [A]: reset, ICR=TCCF, setup(TE): TC stays 0 for 3200 kc; then TDR=0x00 → TC=1 at
  t_S + 1600 (positive part).
- usart_049_tc_clear_tdr [A+B]: TC=1 after a frame; `w(TDR, 0x00)` → TC=0 in the write instant.
- usart_049_tc_clear_icr [A]: TC=1; `w(ICR, 0x40)` → TC=0 in the write instant; `tx()` unchanged.
- usart_050_sbkf_set [A+B]: `w(RQR, 0x02)` at ready → SBKF=1 in the write instant.
- usart_051_break_m8 [A+B]: SBKRQ at t_w = ready: `Start(Break { bits: 10, bit_time: 10 µs })` at t_B = t_w + 1; TDR
  written at t_B + 100 → its `Start` at t_B + 12·160.
- usart_051_break_m9_m7 [A+B]: M=01 → bits 11; M=10 → bits 9.
- usart_051_break_lin [A+B]: LINEN=1, M=00 → bits 13; a TDR written during the break starts at t_B + 15·160.
- usart_051_break_after_current [A+B]: TDR=0x55, SBKRQ during that frame: t_B = t_S + 1600.
- usart_052_sbkf_clear [A+B] (T3): SBKF=1 at t_B + 10·160 - 1; SBKF=0 at t_B + 10·160.
- usart_053_break_priority_fifo [A+B]: FIFOEN=1: during the idle frame write 8 bytes, then SBKRQ: the `Break` starts
  at the end of the frame in progress, before the next queued byte.
- usart_119_tdr_before_te [R] (P11): UE=1, TE=0: TDR=0x42 at t0 → TXE=0, `tx()` empty for 3200 kc; `w(CR1, UE|TE)` at
  t1 → `Start(ch(0x42))` at t1 + 1601 and TXE=1 from then.
- usart_120_tdr_full [R] (P12): FIFOEN=0: TDR=0x01 at ready, TDR=0x02 and TDR=0x03 at ready + 100 and + 200: symbol 2
  data 0x03, no third symbol, one new warning. FIFOEN=1: TDR=0x00 at ready, 8 writes 0x01..0x08 at ready + 100..,
  then TDR=0xEE (TXFNF=0): 9 symbols 0x00..0x08, none 0xEE, one new warning.

## Transmit FIFO
With FIFOEN=1.

- usart_054_fifo_order [A+B]: during the idle frame write 0x01..0x08: 8 `Start`s back to back, t_Sk = t_S1 +
  (k-1)·1600, data k.
- usart_055_txfnf_full [A+B]: write 0x00, wait until t_S1 + 1, write 8 more: TXFNF=1 after writes 1..7, 0 after the
  8th; TXFNF=1 at t_S1 + 1600.
- usart_056_txfe [A+B]: TXFE=1 before writes; 0 after one write while busy; 1 from the t_S of the last queued frame;
  TC=1 one frame later.
- usart_056_txfecf_event [R] (P13): TXFIFO empty (TXFE=1): `w(ICR, TXFECF)` → TXFE=0 and still 0 at +3200 kc; TDR=0x00
  at t_w (free transmitter) → TXFE=0 in the write instant, 1 at t_w + 1 (moved, FIFO empty again).
- usart_057_txft_thresholds [A+B]: for TXFTCFG 000..101 (thr 1,2,4,6,7,8): with TX busy fill k entries; TXFT=1 iff
  8-k ≥ thr. Discriminating case: TXFTCFG=000, k=7 → TXFT=1; TXFTCFG=101, k=0 → 1.
- usart_058_txfrq_flush [A+B]: queue 5 entries; `w(RQR, 0x10)`: TXFE=1 and TXFNF=1 in the write instant; no `Start`
  after the current frame.
- usart_059_txfrq_nofifo [A]: FIFOEN=0: TDR=0x55 (moves), TDR=0xAA (TXE=0); `w(RQR, 0x10)` → TXE=1 in the write
  instant; only 0x55 in `tx()`.

## Receiver
setup(TE|RE) or setup(RE); rx after ready.

- usart_060_re_gating [A+B]: setup(TE) (RE=0): rx(t_r, ch(0x55)) → RXNE, BUSY, FE stay 0 over 3200 kc; with RE=1 the
  same symbol sets RXNE and RDR=0x55.
- usart_061_glitch_rejected [A+B] [deferred: v2 pin view]: RX low for 2·S then high: no flag, BUSY never 1; then a frame
  0x5A → RDR=0x5A, NE=0.
- usart_062_majority [A+B] [deferred: v2 pin view]: frame 0x00 with bit 3 high only during its sample 9: RDR=0x00.
- usart_063_noise_ne [A+B] [deferred: v2 pin view]: same stimulus: NE=1 with RXNE; clean frame → NE=0.
- usart_063_start_noise [R] [deferred: v2 pin view]: start bit with sample 5 high: character received, NE=1.
- usart_064_onebit [A+B] [deferred: v2 pin view]: ONEBIT=1, glitch at sample 8 of bit 3: NE=0, RXNE=1, RDR bits other than 3
  are 0.
- usart_064_onebit_start_noise [R] [deferred: v2 pin view] (erratum 2.21.7): ONEBIT=1 with the usart_063_start_noise stimulus:
  NE=1 and RXNE=1; with `erratum_2_21_7(Feature::Absent)`: NE=0.
- usart_065_rxne_1stop [A+B] (T4): rx(t_r, ch(0xA5)): RXNE=0 at t_r + 1539; RXNE=1 and RDR=0xA5 at t_r + 1540.
- usart_065_rxne_2stop [A+B]: STOP=10, rx `ch(0x81)` with stop Two: RXNE=0 at t_r + 1599; RXNE=1 at t_r + 1600.
- usart_065_rxne_1_5stop [R]: STOP=11, rx `ch(0x81)` with stop OneAndHalf: RXNE=0 at t_r + 1679; 1 at t_r + 1680.
- usart_065_rxne_half_stop [R] bounded(T11): STOP=01, rx `ch(0x81)` with stop Half: RXNE=0 at t_r + 8·160 + 10·10 - 1
  (t_r + 1379, before the last data bit's center samples end); RXNE=1 and RDR=0x81 at t_r + 1520 (end of the
  character); rx `ch(0x81, None, false)` → FE=0 (no stop-bit sampling, p.2774).
- usart_066_rdr_read [A+B]: after RXNE=1: `r(RDR)` = 0xA5, RXNE=0 in the read instant.
- usart_066_rdr_unused_bits [R] (P18): M=01: rx `ch(0x1FF)`, read; UE=0, M=00, UE=1; rx `ch(0x00)`: RXNE=1 and
  `r(RDR)` = 0x000 (bit 8 not stale); M=10 after rx `ch(0x7F)`: `r(RDR)` = 0x07F.
- usart_067_rxfrq [A+B]: RXNE=1: `w(RQR, 0x08)` → RXNE=0 in the write instant; next frame 0x42 → RDR=0x42, ORE=0.
- usart_067_rxfrq_fifo [A+B]: FIFOEN=1, 4 chars held: RXFRQ → RXFNE=0; the next char is the next RDR value.
- usart_068_fe [A+B]: rx `ch(0x55, None, false)`: at t_r + 1540 FE=1, RXNE=1, RDR=0x55.
- usart_069_second_stop_unchecked [B]: STOP=10 (format stop Two): `ch(0x55)` → FE=0, RXNE=1; `ch(0x55, None, false)` →
  FE=1. Part "stop1 = 1, stop2 = 0 → FE=0": [deferred: U10, met by construction].
- usart_070_break_rx [A+B]: rx_break(t_r, 10): at t_r + 1540 FE=1, RXNE=1, RDR=0x00.
- usart_071_pe [A+B]: M=01, PCE=1, PS=1 (format {10 µs, 8, Odd, One}): `ch(0x03, Some(false))` → PE=1 once RXNE=1;
  after PECF `ch(0x03, Some(true))` → PE=0.
- usart_072_ore [A+B]: 0x11 at t_r1, 0x22 at t_r2 = t_r1 + 1600, unread: ORE=0 at t_r2 + 1539, ORE=1 at t_r2 + 1540;
  RDR=0x11; after the read and ORECF, rx 0x33 → RDR=0x33 (0x22 lost).
- usart_072_no_ore_when_read [A]: read RDR between the frames: ORE=0, RDR=0x22.
- usart_073_ovrdis [A+B]: OVRDIS=1: 0x11, 0x22 unread → ORE=0, RDR=0x22, RXNE=1. FIFOEN=1 variant: one RDR read →
  RXNE=0 (RXFIFO bypassed).
- usart_074_idle [A+B] (T5): rx(t_r, ch(0x11)), t_e = t_r + 1600: IDLE=0 at t_e + 1599; IDLE=1 at t_e + 1600.
- usart_074_idle_after_enable [A+B] (C4): setup(RE) at t0, no char: IDLE=0 at t0 + 1600, IDLE=1 at
  t0 + 1601.
- usart_075_idle_once [A+B]: after IDLECF, no symbol for 5 frames: IDLE stays 0; one char + idle → IDLE=1 again.
- usart_076_busy [A+B]: BUSY=0 at t_r + 99; 1 at t_r + 100; 1 at t_r + 1539; 0 at t_r + 1540.
- usart_076_busy_over8 [R] (correction 2026-10-21): OVER8=1. BRR=0x00A0 (Tbit 80 kc), rx `ch(0x5A)` with bit_time
  80 kc: BUSY=0 at t_r + 49; 1 at t_r + 50 (10/16·80); 1 at t_r + 779; 0 at t_r + 780 (RXNE, usart_024_over8_rx).
  BRR=0x0064 (Tbit 52 kc): BUSY=0 at t_r + 32; 1 at t_r + 33 (ceil(10/16·52 = 32.5), T14).
- usart_077_rto [A+B]: RTOEN=1, RTO=20: char ends at t_e: RTOF=0 at t_e + 20·160; RTOF=1 at t_e + 20·160 + 1
  (USART-077-receiver-timeout) and still 1 at the RM bound t_e + 20·160 + 2·10 + 1.
- usart_077_rto_restart [A]: second char with start edge at t_e + 15·160: RTOF stays 0 through t_e + 25·160.
- usart_077_rto_stop_variants [A+B]: STOP=01: the count starts at the start of the stop bit (t_e = t_r + 9·160);
  STOP=10: at the end of the 2nd stop bit (t_e = t_r + 11·160); same instants as above from that point.
- usart_077_rtoen_cleared [R] (correction 2026-10-21): RTOEN=1, RTO=20, char ends at t_e; `w(CR2, 0)` (RTOEN=0) at
  t_e + 10·160: RTOF=0 at t_e + 20·160 + 1 and at t_e + 50·160; positive part: `w(CR2, RTOEN)` at t1 = t_e + 50·160 →
  RTOF=0 in the write instant, 1 at t1 + 1 (the count kept running).
- usart_077_rtoen_set_late [R] (correction 2026-10-21): RTOEN=0, RTO=20, char ends at t_e. (a) `w(CR2, RTOEN)` at
  t_w = t_e + 25·160 (elapsed) → RTOF=0 in the write instant, 1 at t_w + 1. (b) fresh: `w(CR2, RTOEN)` at t_e + 10·160
  (not elapsed) → RTOF=0 at t_e + 20·160, 1 at t_e + 20·160 + 1 (counted from t_e, not from the write).
- usart_078_rtor_onfly [A+B]: RTO=1000; at t_w = t_e + 50·160 `w(RTOR, 10)` → RTOF=1 at t_w + 1.
- usart_079_rto_re0 [A+B]: RTO=5; char received; clear RE at t_e; RTOF=0 at t_e + 10·160; set RE at t1 → RTOF=1 at
  t1 + 1.
- usart_080_cmf [A+B]: ADD=0x0A (UE=0): rx `ch(0x0A)` → CMF=1 at the RXNE instant; after CMCF rx `ch(0x0B)` → CMF=0.
- usart_080_cmf_7bit [R] (P16): M=10 (format data_bits 7): ADD=0x8A, rx `ch(0x0A)` → CMF=0; ADD=0x0A → CMF=1.

## Line interface
The [UART interface](../../../../legacy/docs/reference/interfaces/uart.md).

- usart_121_symbol_fields [R]: M=01, PCE=1, PS=1, STOP=10: TDR=0x0B and TDR=0x0C after the idle frame (F·Tbit,
  F = 12: t0 + 1 + 12·160, as usart_009_basic_no_smartcard; at ready the second write would replace the held first,
  P12), the second once the first has moved: symbols
  `ch(0x0B, Some(false), true, {10 µs, 8, Odd, Two})` at t_S1 and `ch(0x0C, Some(true), ..)` at t_S1 + 12·160 (not
  earlier: uart.md rule 7).
- usart_122_break_symbol [R]: M=00: `Start(Break { bits: 10, bit_time: 10 µs })` at t_B; a queued char at exactly
  t_B + 12·160.
- usart_123_abort [R]: (a) UE=0 at t_S + 480 mid-char → `Abort` at t_S + 480 (as usart_017). (b) UE=0 at t_B + 800
  mid-break → `Abort` at t_B + 800. (c) UE=0 while idle (TE=1, nothing queued) → no `Abort` (after (a) in the same
  test: `tx()` gains nothing).
- usart_123_abort_reset [R] (USART-117-reset-input): `reset` asserted at t_S + 480 → `Abort` at t_S + 480 + 1 ps (the
  reset reaction), read at t_S + 480 + 2 ps.
- usart_124_rx_t0 [R]: rx delivered at t_r + 80 (½ of the sender's 10 µs): RXNE=0 at t_r + 1539, 1 at t_r + 1540,
  RDR=0xC3; with UE=1, RE=0 the same delivery leaves RXNE=0 (USART-060-start-bit-search). Mismatched format (`decode`): the sender sends
  `ch(0x7F)` with data_bits 7 to the 8N1 receiver: at t_r + 1540 RXNE=1, RDR=0xFF (data bit 7 sampled in the sender's
  stop bit), FE=0 (stop bit sampled on the idle line).
- usart_125_truncated_high [R]: rx(t_r, ch(0x00)); `cut(t_r + 560, 3, High)` (abort at t_r + 3.2 bit, bits_sent 3):
  RXNE=0 at t_r + 1539, at t_r + 1540 RXNE=1, RDR=0xFC, FE=0.
- usart_125_truncated_low [R]: the same with `cut(t_r + 560, 3, Low)`: at t_r + 1540 RXNE=1, FE=1, RDR=0x00 (decode:
  break).

## Receive FIFO
With FIFOEN=1.

- usart_081_rxfifo_order [A+B]: receive 0x01..0x05 unread: RXFNE=1; reads return 0x01..0x05; RXFNE=0 after the last.
- usart_082_head_errors [A+B] (T6): frames 0x10 ok, 0x20 with stop_ok false, 0x30 ok, all received: FE=0 while 0x10
  is the head; `r(RDR)` = 0x10 → FE=1 in the read instant (0x20 now head); FECF; `r(RDR)` = 0x20 → FE=0.
- usart_083_rxff [A+B]: 8 chars → RXFF=0; 9th → RXFF=1, ORE=0; one RDR read → RXFF=0, and a 10th char is stored
  without ORE.
- usart_084_ore_fifo [A+B]: 10 chars unread: ORE=1 at the 10th RXNE instant; 9 reads return chars 1..9.
- usart_085_rxft_thresholds [A+B]: for RXFTCFG 000..101 (thr 1,2,4,6,7,8): RXFT=0 after thr-1 chars, 1 after thr.

## Interrupt line
`irq`; T7: same instant as the flag or enable change.

- usart_086_txe [A+B]: TXEIE=1 written at ready → `irq` 1 in the write instant; clear TXEIE → 0 in that instant.
- usart_086_tc_level [A+B]: TCIE=1: `irq` 0 at t_S + 1599, 1 at t_S + 1600; clear TCIE while TC=1 → 0; ICR.TCCF with
  TCIE=1 → 0.
- usart_086_rxne [A+B]: RXNEIE=1: `irq` rises at t_r + 1540; falls in the RDR read instant.
- usart_086_ore [A+B]: RXNEIE=1, EIE=0: overrun; after the RDR read `irq` stays 1 until ORECF. RXNEIE=0, EIE=1:
  ORE → 1.
- usart_086_eie [A+B]: EIE=1 only: FE → 1 until FECF. NE part: [deferred: v2 pin view].
- usart_086_fe_ne_masked [B]: all enables 0: FE frame → `irq` stays 0; then EIE=1 → `irq` 1.
- usart_086_pe [A+B]: PEIE=1: PE → 1, PECF → 0; PEIE=0: PE → 0.
- usart_086_idle_cmf_rtof [A+B]: IDLEIE / CMIE / RTOIE each gate their flag (1 with the enable, 0 without).
- usart_086_fifo [A+B]: FIFOEN=1: TXFEIE (TXFE), TXFTIE with TXFTCFG=101, RXFFIE at char 9, RXFTIE with RXFTCFG=001 at
  char 2, RXFNEIE: each gates its flag.
- usart_086_stub_sources [A+B] [stub]: CTSIE/CTSIF, LBDIE/LBDF, TCBGTIE/TCBGT, EOBIE/EOBF, EIE/UDR each gate their flag.
- usart_086_none_masked [A]: flags TC, TXE, IDLE, PE set with all enables 0 → `irq` 0; set TCIE → `irq` 1.

## DMA
The `dma_tx` / `dma_rx` request as GPDMA1 takes it (`output` of its `partner` end); `wd`/`rd` = `h.on(TestPort::P1).access(..)`, the access of GPDMA1.

- usart_087_tx_req [A+B]: DMAT=1 at ready: tx request 1; `wd(TDR, 0x55)` while idle → stays 1 after the move;
  `wd(TDR, 0xAA)` → 0 until t_S2, then 1.
- usart_087_tx_req_te0 [R] (R4): TE=0, UE=1, DMAT=1, TXE=1 → tx request 1.
- usart_087_tx_req_fifo [A+B]: FIFOEN=1, DMAT=1: request stays 1 until 8 entries are queued, then 0.
- usart_088_rx_req [A+B]: DMAR=1: request rises with RXNE; `rd(RDR)` → 0. FIFOEN=1: 3 chars → stays 1 across 2 reads,
  0 after the 3rd.
- usart_089_dma_access [A+B]: DMA sequence of 3 TDR writes: each drops the request until the next TXE; TC=1 at
  t_S3 + 1600; `wd(TDR)` with TC=1 clears TC.
- usart_090_ddre1 [A+B]: DMAR=1, DDRE=1, PCE=1: frame with bad parity → PE=1, RXNE=1, rx request 0; PECF → request 1.
- usart_091_ddre0 [B] (C3): DMAR=1, DDRE=0, PCE=1: good 0x01, bad parity, good 0x03, DMA services each request: the
  DMA reads 0x81 (parity bit in RDR bit 7, USART-031-rx-parity-in-data; RM0456 r7 Table 681 note p.2782, §66.8.13 p.2840) and 0x03, PE=1,
  RXNE stays 0 for the bad character.
- usart_116_dmat_relock [R] (erratum 2.21.2): UE=1, TXE=1: DMAT=1 (request 1), DMAT=0, DMAT=1 → request stays 0 and
  one warning; with `Usart::usart().erratum_2_21_2(Feature::Absent)` → request 1.
- usart_116_ue_rearm [R]: after the relock, UE 1→0→1, then DMAT=1 → request 1.

## Flow control and RS485
All tests of this section are `[stub]`.

- usart_092_rts [A+B] [stub]: RTSE=1: `line_rts` = true while RXNE=0; one char unread → false at t_r + 1540 (T8); RDR
  read → true. FIFOEN=1: stays true after 8 chars, false when 9 are held. RTSE=0: `line_rts` = true with RDR full.
- usart_093_cts_block [A+B] [stub]: CTSE=1, `line_cts` = false: TDR=0x55 → no `Start` for 5 frames; `line_cts` = true
  at t_c → `Start` at t_c + 1.
- usart_093_cts_midframe [A] [stub]: `line_cts` = false at t_S + 480: the frame completes (no `Abort`), the queued
  second byte does not start.
- usart_094_ctsif [A+B] [stub]: CTSE=1, `line_cts` true: ISR.CTS=1, CTSIF=0; true→false → CTSIF=1, ISR.CTS=0. CTSE=0:
  toggling leaves CTSIF=0 while ISR.CTS tracks.
- usart_095_de [A+B] [stub]: DEM=1, DEP=0, DEAT=8, DEDT=4: DE rises at t_S - 8·S, falls at t_S + 1600 + 4·S; DEP=1
  inverts the levels (needs a DE pin port at promotion).

## Lower-detail features
All tests of this section are `[stub]`.

- usart_096_mute_enter [A+B] [stub]: MME=1, WAKE=0, MMRQ during a reception → RWU=1.
- usart_097_mute_blocks [A+B] [stub]: in mute mode a frame → RXNE=0, IDLE=0, no `irq` with RXNEIE=1.
- usart_098_idle_wakes [A+B] [stub]: WAKE=0: an idle frame → RWU=0, IDLE=0; the next char sets RXNE.
- usart_099_address_mark [A+B] [stub]: WAKE=1, ADDM7=0, ADD=1: 0x82 → RWU=1, RXNE=0; 0x81 → RWU=0, RXNE=1, RDR=0x81.
  M=10 variant: 6-bit address ADD[5:0].
- usart_100_lin_break_detect [A+B] [stub]: LINEN=1, LBDL=0: rx_break(t_r, 10) + delimiter → LBDF=1; LBDL=1 with 10
  bits → 0.
- usart_101_sync_ck [A+B] [stub]: CLKEN=1, CPOL=0, CPHA=0: LBCL=1 → 8 CK pulses; LBCL=0 → 7 pulses; none on start/stop.
- usart_102_spi_slave_udr [B] [stub]: SLVEN=1, DIS_NSS=1, CK pulses with TDR empty → UDR=1.
- usart_103_halfduplex [A+B] [stub]: HDSEL=1: TDR=0x55 → frame on TX and RDR=0x55; RX pin ignored.
- usart_104_smartcard_gt [A+B] [stub]: SCEN=1, M=01, PCE=1, STOP=11, GT=16: TCBGT at frame end; TC at frame end +
  16·Tbit.
- usart_105_smartcard_te [B] [stub]: SCEN=1, TE set: no idle frame; first start bit 1·Tbit after TE is taken into
  account.
- usart_106_irda [A+B] [stub]: IREN=1, PSC=1, TDR=0x00: each 0 bit is a 3/16·Tbit high pulse; idle low.
- usart_107_over8_forced [R] [stub]: OVER8=1 and LINEN=1 written with UE=0, BRR=0x00A0: Tbit = 160 kc (OVER8 treated
  as 0).
- usart_108_abr_mode0 [A+B] [stub]: ABREN=1, ABRMOD=00, BRR=0x0100: rx 0x81 at Tbit 160 → ABRF=1, RXNE=1, BRR=0x00A0.
- usart_109_abr_error [B] [stub]: ABRMOD=11, rx 0x7F → ABRE=1, ABRF=1, FE=1.
- usart_110_abrrq [A+B] [stub]: after ABRF=1: ABRRQ → ABRF=0, ABRE=0, and the next frame is measured again.
- usart_111_eobf [B] [stub]: BLEN=0, 4 chars → EOBF=1; RE=0 resets the count.
- usart_112_autocr_trigger [A+B] [stub]: TRIGEN=1, TRIGSEL=0, TDN=2, TE=0: trigger edge → TE=1, 2 frames, TE=0, TC=1.
  TRIGSEL=11: the trigger is the RTC wakeup-timer interrupt (erratum 2.2.4).
- usart_113_tdn_tc [B] [stub]: TDN=3 with 2 queued → TC stays 0; third write → TC=1 after frame 3.
- usart_114_uesm_wakeup [B] [stub]: UESM=1, Stop mode, RXNEIE=1: a frame wakes the device; IDLEIE=1 alone → no wake;
  autonomous mode, FIFOEN=0, CMIE=1: a matching char does not wake (erratum 2.21.3).
- usart_115_no_ne_irda [R] [stub]: IREN=1, decoded frame with a center-sample disagreement → NE=0.

## Reset and access size
- usart_117_reset_input [R]: FIFOEN=1, setup(TE|RE); one char received (RXFNE=1), 3 entries queued while a char is in
  flight (t_S); `reset` asserted at t_S + 480 and released at t_S + 481: `tx()` gains `Abort` at t_S + 480 + 1 ps; all
  registers read their reset values (ISR 0x0280_00C0, CR1 0); `w(CR1, TE|UE)` at t1 then no `Start` up to t1 + 3200
  (queued data dropped); `r(RDR)` = 0.
- usart_118_subword [R] (P8, `ApbBridge`): every access below answers without a bus error and raises no new warning.
  UE=0, `w(BRR, 0x1234)`; `w8(0x0D, 0x56)` → BRR 0x5656 (0x5656_5656 under the mask); `w16(0x0C, 0xABCD)` → BRR
  0xABCD; `w8(0x07, 0x12)` → CR2 0x1212_1210 (0x1212_1212 under the mask 0xFFFF_FF79); `r8(0x0D)` = 0xAB;
  `r16(0x0C)` = 0xABCD. setup(RE), rx `ch(0xA5)`: `r8(0x25)` = 0x00 (lane 1) and RXNE=0 in the read instant (a full
  RDR read popped the character).

## Kernel clock change
Code in [`tests/usart_clock_change.rs`](../../../../legacy/crates/sim-periph-stm32/tests/usart_clock_change.rs).

Same fixture. u = one 16 MHz cycle (62.5 ns); new clocks 32 MHz (kc = 31 250 ps, Tbit = 5 us) and 8 MHz (kc = 125 ns,
Tbit = 20 us); "x + 1 ps" is the instant the USART takes a change of x (its reaction to the root-sampled
`kernel_clock` or to a received item, spec.md "Input sampling"): a cut's `Abort` carries it, and a read after the run
to it sees the change's effects. "x + 2 ps" reads 1 ps after such a reaction. `sending(d)`: setup(TE), TDR = d at ready,
t_S = ready + 1. `legal` = no `Start` inside the character in flight and none in the instant of an own `Abort` (uart.md
rule 7), checked on `tx()`. Expected values come from the [decision](decisions.md#kernel-clock-change-mid-character) and the timing rules
only. On the model before the change every test failed (reasons in the commit body).
- usart_127_tx_cut_on_change [R]: sending(0x55); 16 -> 32 MHz at t_S + 480: `Abort` at exactly t_S + 480 + 1 ps, one
  `Start`, legal. usart_127_tx_cut_on_change_slower: 16 -> 8 MHz at t_S + 1200: `Abort` at t_S + 1200 + 1 ps.
- usart_128_tx_break_cut_on_change [R]: SBKRQ at ready, `Start(Break { 10 })`; 16 -> 32 MHz at t_B + 480: `Abort` 1 ps
  later.
- usart_129_tx_complete_at_end_instant [R]: sending(0x55); at E = t_S + 1600: TC = 0 at E - 1, 1 at E; 16 -> 32 MHz at E:
  no `Abort`; TDR = 0x66 at E + 100 -> `Start` #2 at E + 100 u + 31 250 ps, `ch(0x66)` at 5 us. Control: a second run
  with the change at E - 1 gives an `Abort` at E - 1 + 1 ps.
- usart_130_tx_start_in_change_instant [R]: sending(0x55), TDR = 0x66 at t_S + 100; at E: `Start(0x66)` at E; 16 -> 32
  MHz at E; `tx()` = [Start 0x55 at t_S, Start 0x66 at E, Abort at E + 1 ps]; TC = 1 at E + 1 ps; no further `Start`.
- usart_131_tx_tc_after_cut [R]: sending(0x55); TC = 0 at t_c - 1; 16 -> 32 MHz at t_c = t_S + 480; TC = 1 at t_c + 1 ps.
- usart_132_tx_next_character_after_cut [R]: sending(0x11), TDR = 0x22 at t_S + 100; 16 -> 32 MHz at t_c = t_S + 480:
  legal at t_c + 700; `Abort` at t_c + 1 ps; `Start` #2 at t_c + 31 250 ps with `chr(0x22)` at bit time 5 us; TC = 0 one new kc
  before, 1 exactly 1600 new kc after that `Start`; two `Start`s in total.
- usart_133_tx_free_after_cut [R]: sending(0x55); 16 -> 32 MHz at t_c = t_S + 480; TDR = 0x66 at t_c + 100: `Start` #2 at
  t_c + 100 u + 31 250 ps, 5 us; one `Abort` (t_c + 1 ps).
- usart_134_tx_cut_on_stop [R]: sending(0x55); kernel clock off at t_o = t_S + 480: `Abort` at t_o + 1 ps; still one
  `Abort` at t_o + 50 000 u.
- usart_135_tx_resume_ends_character [R]: as 134; TC = 0 and one `Start` until t_o + 20 000 - 1; clock back on (16 MHz)
  at t_u = t_o + 20 000: TC = 1 at t_u + 1 ps; one `Start`, the only `Abort` is t_o's (at t_o + 1 ps).
- usart_136_tx_next_character_after_resume [R]: sending(0x11), TDR = 0x22 at t_S + 100; off at t_o = t_S + 480; one
  `Start` until t_u - 1; clock on at 32 MHz at t_u = t_o + 20 000: `Start` #2 at t_u + 31 250 ps, `chr(0x22)` at 5 us.
- usart_137_tx_stop_then_reset [R]: as 134; reset asserted at t_x = t_o + 1000 (clock off), released one u later: the only
  `Abort` is t_o's (at t_o + 1 ps); clock on (16 MHz) at t_x + 2000: ISR = 0x0280_00C0 and no new `Start`; then setup(TE) and TDR = 0x77
  at ready: `Start` #2 = `ch(0x77)`.
- usart_138_rx_corrupted_on_change [R]: setup(RE); `rx(ready, ch(0x55))` (and `brk(10)`); at t_c = t_r + 480: RXNE = 0,
  FE = 0, BUSY = 1 at t_c - 1; 16 -> 8 MHz at t_c; at t_c + 1 ps RXNE = 1, FE = 1, BUSY = 0.
- usart_138_rx_change_in_start_bit [R]: setup(RE); 16 -> 8 MHz at t_c in the start bit of `ch(0x55)` sent from t_r =
  ready, delivered at t_r + 80 (the start-bit middle): for t_c = t_r + 40 and t_c = t_r, RXNE = 0, FE = 0, BUSY = 0 at
  t_r + 79; RXNE = 1, FE = 1, BUSY = 0 at t_r + 80 + 1 ps. Control: the change at t_r - 2 (one new kc before the start
  edge) and the partner at 20 us: RXNE = 0, BUSY = 1 at t_r + 3078, RXNE = 1, FE = 0 at t_r + 3080, RDR = 0x3C.
- usart_139_rx_complete_at_end_instant [R]: `rx(ready, ch(0x55))`; D = t_r + 1540: RXNE = 0 at D - 1; 16 -> 8 MHz at D;
  at D + 1 ps RXNE = 1, FE = 0, BUSY = 0, RDR = 0x55. Control: a second run with the change at D - 1 gives FE = 1.
- usart_140_rx_free_after_change [R]: as 138 (character); 16 -> 8 MHz at t_c = t_r + 480; BUSY = 0 at t_c + 1 ps; read RDR,
  ICR.FECF; the partner sends `chr(0x3C)` at 20 us from t_r2 = t_r + 1600 (its end instant): RXNE = 0 and BUSY = 1 at
  t_r2 + 3078, RXNE = 1, FE = 0, BUSY = 0 at t_r2 + 3080 (= 1540 kc of 8 MHz); RDR = 0x3C.
- usart_141_rx_resume_ends_character [R]: `rx(ready, ch(0x55))`; clock off at t_o = t_r + 480; RXNE = 0, FE = 0, BUSY = 1 at
  t_o + 20 000 - 1; clock on (16 MHz) at t_u = t_o + 20 000: RXNE = 1, FE = 1, BUSY = 0 at t_u + 1 ps.
- usart_141_rx_stop_in_start_bit [R]: setup(RE); clock off at t_o = t_r + 40 and t_o = t_r, `ch(0x55)` from t_r =
  ready delivered at t_r + 80: RXNE = 0, FE = 0, BUSY = 0 at t_r + 19 999; clock on (16 MHz) at t_u = t_r + 20 000:
  RXNE = 1, FE = 1, BUSY = 0 at t_u + 1 ps. Off at t_r + 20 and on at t_r + 40: all 0 at t_r + 79, RXNE = 1, FE = 1,
  BUSY = 0 at t_r + 80 + 1 ps.
- usart_141_rx_resume_in_start_bit [R]: the clock never driven, setup(RE), first start (16 MHz) at t_r + 40 and at
  t_r; and the clock off at t_r - 100, on at t_r + 40 and at t_r; `ch(0x55)` from t_r = ready: RXNE = 0, FE = 0,
  BUSY = 0 at t_r + 1599; then `ch(0x3C)` from t_r + 1600: BUSY = 1 at + 1539, RXNE = 1, FE = 0 at + 1540, RDR =
  0x3C. Control: first start at t_r - 1: RXNE = 0, BUSY = 1 at t_r + 1539, RXNE = 1, FE = 0 at t_r + 1540, RDR = 0x55.
- usart_141_rx_toggles_in_start_bit [R]: the limit. (a) setup(RE); clock off at t_r - 100, on at t_r + 20, off at
  t_r + 40, on at t_r + 60; `ch(0x55)` from t_r = ready: all 0 at t_r + 79; one warning from the delivery's reaction
  (t_r + 80 + 1 ps); RXNE = 1, FE = 1, BUSY = 0, both read at t_r + 80 + 2 ps. (b) clock on, off at t_r + 20, on at
  t_r + 40, off at t_r + 60; `ch(0x55)` from t_r: one warning at t_r + 80 + 2 ps; clock on at t_u = t_r + 1000: all 0 at t_u + 1 ps and at t_r + 1599; then
  `ch(0x3C)` from t_r + 1600 intact (as usart_141_rx_resume_in_start_bit). Control: off at t_r - 100, on at
  t_r + 20 only: no warning at t_r + 80 + 2 ps, the symbol unseen, `ch(0x3C)` intact.
- usart_142_unchanged_clock_is_no_change [R]: TX: sending(0x55), 16 MHz delivered again at t_S + 400: TC = 0 at t_S + 1599,
  1 at t_S + 1600, no `Abort`; control: TDR = 0x66, a real change to 32 MHz at t_S2 + 480 gives the only `Abort`,
  at t_S2 + 480 + 1 ps.
  RX: the same for `rx(ready, ch(0x55))` (RXNE = 1, FE = 0, RDR = 0x55 at t_r + 1540), control: 16 -> 8 MHz in the next
  character gives FE = 1, RXNE = 1.
- usart_143_partner_view_of_cut_character [R]: as 127; bits whose middle is at or before the `Abort` = 3 (computed from
  `Start` and `Abort` times); `decode(Start symbol, fmt, Truncated { 3, Low })` = `Char { 0x01, no PE, FE }`.
No test for the RX counterpart of USART-137-reset-while-cut (it cannot fail on today's model, decisions.md O5).

## Deferred
Planned, not written as code until the missing piece exists; by reason key.

- MACHINE-INST: the machine wires USART1 only until the RCC model adds the clock and reset
  lines of USART2..UART5; the USART2..UART5 parts of usart_001_bases_machine, usart_002_irq_numbers and
  usart_003_dma_mapping wait for them. (The DMA tests are not deferred: v1 uses `Level` request outputs,
  [DMA request acknowledge](../../../../legacy/specs/architecture/external-interfaces.md#dma-request-and-acknowledge); only the v2 internal DMA interface is postponed.)
- v2 pin view (the v1 deviations of the [UART limits](../../../../legacy/docs/reference/interfaces/uart.md#limits)): sub-bit stimulus and noise (P6, U9: `Symbol`
  carries no noise, NE unreachable in v1), TX pin release (P4, U7: the line stays idle with TE=0), TXINV/RXINV/SWAP (U4:
  symbols unchanged, trace warning). Tests: usart_024_sample_count, usart_061_glitch_rejected, usart_062_majority,
  usart_063_noise_ne, usart_063_start_noise, usart_064_onebit, usart_064_onebit_start_noise, usart_034_txinv,
  usart_035_rxinv, usart_036_swap (also `[machine]`), usart_038_tx_released; parts: usart_014_icr_clear_each (NE),
  usart_086_eie (NE). The v1 deviation behavior itself is tested (usart_034/035/036_v1_deviation, usart_038_v1_idle).
- Line interface (U10, met by construction): usart_069_second_stop_unchecked part "stop2 only" (`stop_ok` covers the
  whole stop part).
- ACCESS-POLICY: usart_118_subword needs `ApbBridge`'s middleware in front of the USART in its harness (`.with(range, bridge.middleware())`, which the harness has); without it a sub-word access reaches the model per byte lane, which is not the behavior under test. Not written yet (`tests/usart/DEFERRED.md`).
- The line tests use the uart.md types from `sim-iface`, and `UartRx` for the received items.

## Coverage
Requirements: 126 (USART-001-register-windows..USART-126-kc-time-base). `v1: in`: 102; `v1: stub`: 24 (USART-092-rts-flow-control..USART-115-ne-fe-modes). Every requirement has >= 1 named
test and every test names one requirement (by the `usart_NNN_` prefix; checked by script: 0 uncovered, 0 orphans,
0 duplicate names). Tests: 195 named.
- `[stub]` (plan only, P5): 26 (the 25 tests of USART-092-rts-flow-control..USART-115-ne-fe-modes and usart_086_stub_sources).
- Tests of `in` requirements: 169. Runnable once the model and the `sim-iface` types exist: 157 (incl. 3 `[machine]`,
  11 DMA tests, 4 v1-deviation tests and 1 bounded(T11)). Deferred whole: 12 (11 v2 pin view, usart_036_swap also
  `[machine]`; usart_118_subword: ACCESS-POLICY). Deferred parts inside runnable tests: 6 (usart_014 NE, usart_086_eie NE, usart_069 stop2, and the
  USART2..UART5 parts of usart_001_bases_machine, usart_002_irq_numbers, usart_003_dma_mapping).
- `v1: in` requirements whose every test is deferred: USART-061-start-bit-reject..USART-064-onebit-sampling (v2 pin view; NE unreachable in v1, a v1
  deviation).
Renode robot transcriptions: none (Renode sources not in the cache).
