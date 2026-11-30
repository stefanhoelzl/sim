# USART requirements

Model: `sim_periph_stm32::usart::Usart`
Sources: RM0456 Rev 7 ch. 66 (pp.2756-2845) plus §2.3.2, §17.3.3 and §22.3; ES0499 Rev 12 ([errata.md](errata.md));
SVD `CMSIS/SVD/STM32U585.svd` (Keil STM32U5xx_DFP 3.2.0); stm32-data-generated b99bf17 (`usart_v4`); HAL:
STM32CubeU5 d88042d; Embassy abf0a52 is a second opinion only. Printed page = PDF page.
Instances: USART1, USART2, USART3 ("full"); UART4, UART5 ("basic", Table 673 p.2757). All five are `v1: in`. LPUART1
has its own chapter and is out of scope. The RCC v1 model produces clock and reset lines for USART1 only
([RCC decisions](../rcc/decisions.md#ports)): the model is instance-parametrized and the model tests run per instance
with harness clocks; the machine wires USART1 only until the RCC adds the other lines, so `[machine]` tests of
USART2..UART5 are deferred.
Read first: [UART interface](../../../../legacy/docs/reference/interfaces/uart.md), [pin interface](../../../../legacy/docs/reference/interfaces/pin.md),
[timing convention](../../stm32u585/ref/timing-convention.md),
[ports](../../../../legacy/specs/architecture/ports.md), [decisions.md](decisions.md)

The USART model is the serial port of the machine: it sends characters on its line interface from TDR or its
transmit FIFO, receives characters into RDR or its receive FIFO, and raises flags, its interrupt line, and its DMA
requests. The spec applies the human decisions of [decisions.md](decisions.md) (C1-C4, P1-P18, errata faithful
rev U), the edits proposed in [errata.md](errata.md), the global timing convention, the signed-off UART and pin
interfaces, and the model API; it decides nothing new. Where applying a decided rule needed an interpretation, the
requirement says so and the item is on the open list in [conflicts.md](conflicts.md). This spec leaves out RCC
kernel-clock selection ([RCC requirements](../rcc/spec.md)), electrical pin properties, GPDMA channel behavior, and
Standby power-down (PWR spec). The planners' extractions are in
`archive/extractions/usart/` at `922dd838`.

```text
 TDR ──► TXFIFO (FIFOEN=1) ──► shift register ──► tx (Start at t_S, Abort) ──► partner
 RDR ◄── RXFIFO (FIFOEN=1) ◄── receiver ◄── rx (Symbol at the start-bit middle, Truncated) ◄── partner
           │                                  ▲
           ▼                                  │ bit timing: edges of kernel_clock / PRESC
 ISR flags ──► irq, dma_tx, dma_rx
```

## Terms
- `kc`: one usart_ker_ck_pres cycle (the `kernel_clock` input divided by PRESC).
- `Tbit`: bit time in kc.
- `S`: sample time = Tbit/16 (OVER8=0) or Tbit/8 (OVER8=1); sample k of a bit is the interval [(k-1)·S, k·S) from
  the bit's start.
- `N`: data bits including parity: 7 (M=10), 8 (M=00), 9 (M=01).
- `F`: frame length in bits = 1 + N + stop bits.
- `t_S`: start of a transmitted character (the instant its `Start` is emitted on `tx`).
- `t_r`: start of a received character (its start edge, t0 of uart.md; the `start` delivery comes at t_r + ½ bit).
- `t_w`: instant of a bus access.
- Flag pairs that share an ISR bit are written FIFO-off/FIFO-on, for example TXE/TXFNF (bit 7), RXNE/RXFNE (bit 5).
- Origin and status: every requirement lists its origin (`A:`/`B:` IDs) and its status: `agreed`, `resolved`
  (decided by evidence, see the [Resolution log](#resolution-log)), `one-sided` (one planner only, checked against
  the source), `new` (found during reconciliation), or `decided` (the human decision named, [decisions.md](decisions.md)).
  No requirement is UNRESOLVED. Where the RM gives the behavior only by implication, the requirement says
  `derived:` and names the premise.
- Scope tags (as in the [RCC requirements](../rcc/spec.md)): `v1: in` = modeled. `v1: stub` = register storage per
  SVD (that storage, the reset values and the access rules are `in` requirements), behavior not modeled. Tests of
  stub requirements are `[stub]`: planned only, written as code when the requirement is promoted (P5 as revised).
  Tests that the single-model harness cannot express are `[machine]`; tests that wait for a missing piece are
  `[deferred: <reason>]` (listed in [tests.md](tests.md#deferred)).
- TrustZone: v1 runs with TZEN = 0 ([tzen0.md](../../cortex-m33/ref/tzen0.md)); no access check (`check`)
  is needed. DMA accesses are bus accesses with `Attrs.master` = the DMA
  ([access check](../../../../legacy/specs/architecture/register-dsl.md#access-check)).
- Receiver tolerance (§66.5.9 p.2776): no separate tolerance table; a received character whose format differs from
  the receiver's is what uart.md `decode` samples ([UART rules](../../../../legacy/docs/reference/interfaces/uart.md#rules), USART-124-line-start-receive).

## Timing
The global [timing convention](../../stm32u585/ref/timing-convention.md) replaces the pilot's timing questions T1-T8 with their recommended
options. Applied to the USART:
- Item 1a, effects of the access itself act in the access instant: ICR clears, the TXE/TC/TCBGT
  clear by a TDR write, the RXNE/RXFNE update by an RDR read, the flag effects of RQR (SBKF set, RXNE/RXFNE cleared,
  TXE/TXFE set, ABRF/ABRE cleared, RWU set) and TEACK/REACK (T2).
- Item 1b, logic behavior (transmitter, receiver and break start, the start of the idle frame, a new configuration)
  takes effect at the next kc after `t_w`. A clearing UE write acts in the write instant ("stopped immediately",
  USART-017-ue-clear-stops; a documented RM statement takes precedence).
- Item 2: the interrupt line and the DMA request lines follow their flags in the same instant (T7).
- Item 3: receiver events at the RM sample points (T4: RXNE at the end of the last center sample of the stop bit).
- Item 4: IDLE after F·Tbit of high line counted from the end of the last stop bit (T5); RTOF at the start of the
  count + RTO·Tbit + 1 kc (inside the RM window, USART-077-receiver-timeout).
  A write whose effect is a flag set by the new value (RTOR on the fly, USART-078-rtor-write-timeout; RE set after the timeout, USART-079-timeout-re-off)
  acts at t_w + 1 kc (item 1b).
- Item 5: RXFIFO error flags apply when the character reaches the head (T6).
- T1: the idle frame after TE=1 and a start bit after a TDR write into a free shift register start at t_w + 1 kc.
- T3: SBKF clears at the start of the first of the 2 stop bits after a break. T8 (RTS, stub): at the RXNE instant.
- Sample instants: every sample boundary is the exact rational instant (bit start + k·S) rounded up to a whole kc
  (the model counts whole kernel-clock cycles), computed from the character start each time, so rounding never accumulates
  ("no hidden latency"). With BRR a multiple of 16 (8 for OVER8=1) all boundaries are exact.
In the tests every access is made on a kc boundary, so "next kc" is exactly t_w + 1 kc.

## Ports
The ports, bound to the model API ([ports](../../../../legacy/specs/architecture/ports.md)).

| Port | Kind | v1 | Notes |
|---|---|---|---|
| `kernel_clock` | `Sampled<Clock>` | in | RCC `usart1_ker_ck` (pclk2 with USART1SEL = 00, gated by USART1EN; RCC-045-usart1-kernel-clock, RCC-053-usart1-kernel-gate). Bit timing and the latencies of "Timing" count the edges of the sampled anchored clock (USART-126-kc-time-base); a change of its form (a stop, a start, a frequency change) has a reaction ([Input sampling](#input-sampling)). |
| `reset` | `Sampled<Reset>` | in | USART-117-reset-input. v1 wiring: the reset comes from the RCC output `usart1_rst` (system reset OR the RSTR bit, RCC-077-rstr-assert, RCC-088-system-reset-or, RCC-089-reset-wiring; the GPIO precedent, [GPIO decisions](../gpio/decisions.md)). |
| `irq` | `pub fn irq(&self) -> impl Timeline<Value = Level>` (an output) | in | USART-086-interrupt-level; NVIC line 61..65 (USART-002-interrupt-lines). |
| `dma_tx`, `dma_rx` | `Requester<DmaRequest>`, read through `pub fn dma_tx(&self) -> DmaRequest` and `dma_rx` | in | the requests `usart_tx_dma`, `usart_rx_dma` ([DMA request acknowledge](../../../../legacy/specs/architecture/external-interfaces.md#dma-request-and-acknowledge); GPDMA is in v1); the acknowledges are noted, not reacted to ([Input sampling](#input-sampling)). Only the v2 internal DMA interface is postponed. |
| `tx` | `Stream<UartDrive>` | in | uart.md `drive`: `BusDrive::Start(Symbol)` at t_S, `BusDrive::Abort` (USART-121-line-drive-char..USART-123-line-drive-cut). |
| `rx` | `Sampled<Stream<UartRx>>` | in | uart.md `start` and `end` as items: `UartRx::Symbol` at the start-bit middle (USART-124-line-start-receive), `UartRx::Truncated` for an abort of the sender (USART-125-line-end-truncated); one reaction takes the items of an instant in their order. A symbol while UE=0 or RE=0 is not received (USART-060-start-bit-search). |

Model warnings (policy warnings P1, P9-P12, P15, and erratum warnings) are not a port: the model reports them through
its effects (`fx.warn`), and the model harness reads them with `Harness::warnings`.
Names in the requirements: `line_drive` is `tx`; `line_start` and `line_end` are the `UartRx::Symbol` and
`UartRx::Truncated` items of `rx` ("delivered" names the item's emission instant, its reaction runs 1 ps later,
[Input sampling](#input-sampling)); `tx_dma` and `rx_dma` are the requests `dma_tx` and `dma_rx`; the errata switches
are the description's parameters `erratum_2_21_2` and `erratum_2_21_7` (`Feature::Present` by default).
Bundle names: uart.md fields `drive`, `start`, `end`, `rts`, `cts` of the bundle `line` (board files: `usart1.line`);
`tx` carries `drive` and `rx` carries `start` and `end` until the v2 bundle mechanism exists (exact syntax is v2, [planned UART interface](../../../../legacy/specs/planned/interfaces/uart.md#nets-and-bundle)). Not declared in v1 (stub features): `rts` and `cts` (USART-092-rts-flow-control..USART-094-cts-flags, declared when they are promoted), CK, DE (a pin signal, [planned UART interface](../../../../legacy/specs/planned/interfaces/uart.md#pin-view)), NSS, usart_wkup, the
usart_trg inputs, the kernel-clock request.
Dependency: the uart.md types (`Symbol`, `Format`, `BitTime`, `UartDrive`, `Truncated`, `decode`) come from the crate
`sim-iface` (types only, no nets; [external interfaces](../../../../legacy/specs/architecture/external-interfaces.md#decisions)).
Bus access: the USART sits behind the AHB-to-APB bridge; the board's APB bus sits behind the bridge's middleware
`ApbBridge` ([machine description](../../../../legacy/specs/architecture/machine-description.md#access-path)), so the model sees only 32-bit accesses
(USART-118-sub-word-access); the RCC's gate of `USART1EN` (`rcc.usart1_bus()`, RCC-054-board-clock-wiring) sits in
front of the USART's window. The model has no bus-clock input. A model test of sub-word accesses puts `ApbBridge`'s
middleware in front of the USART in its harness (`.with(range, bridge.middleware())`); the others make word accesses.
v1 deviations ([UART limits](../../../../legacy/docs/reference/interfaces/uart.md#limits); they need the v2 pin view and routing):
TXINV, RXINV and SWAP are not represented: symbols are sent and received unchanged, with a trace warning (USART-034-tx-inversion..USART-036-pin-swap);
a transmitter with TE=0 or UE=0 leaves the line idle instead of releasing the TX pin (USART-038-tx-pin-released); `Symbol` cannot carry
noise, so NE is never set in v1 (USART-061-start-bit-reject..USART-064-onebit-sampling).
With PCE=1 and MSBFIRST=1 the parity bit is sent and received after the data bits instead of first, with a trace
warning when that combination is configured (USART-029-bit-order; `Symbol` has a fixed bit order until v2, [UART limits](../../../../legacy/docs/reference/interfaces/uart.md#limits)).

### Input sampling
Each input takes a change of its source as the [input sampling](../README.md#input-sampling) rule says:

| Input | Sampling | Cite or decision | Instant against a reaction in the source's instant |
|---|---|---|---|
| `kernel_clock` | framework-sampled, root clock, `k = 1`; the reaction runs on a change of the clock's form only (a stop, a start, a frequency change, a new anchor), never per cycle, and bit timing reads the sampled anchored clock | model decision ([input sampling](../README.md#input-sampling): a clock input with a reaction); USART-126-kc-time-base, USART-127-clock-change-tx-char..USART-143-partner-truncated | later by 1 ps: the USART takes a change of t_c at t_c + 1 ps ([Kernel clock change or stop mid-character](#kernel-clock-change-or-stop-mid-character)). Moves the `Abort` of a cut character and the reads after it in `usart_clock_change.rs` (USART-127-clock-change-tx-char..USART-143-partner-truncated) by 1 ps; a frame or bit counted in new kc from t_c doesn't move. |
| `reset` | framework-sampled, root clock, `k = 1` | model decision ([input sampling](../README.md#input-sampling)); USART-117-reset-input, USART-137-reset-while-cut | later by 1 ps: the reset instant (the registers, the dropped transfer state, the `Abort` of a character in flight) is 1 ps after the line asserts. Moves `usart_117_reset_input` and `usart_123_abort_reset` (the `Abort` at `t_s + 480` kc becomes `t_s + 480` kc + 1 ps). |
| `rx` (the received items, a stream) | framework-sampled, root clock, `k = 1`; the delivery is the receiver's wake, and the receiver takes each item at its emission instant, the delivery - 1 ps: its own start-bit detection is the synchronizer [RM0456 r7 §66.5.7 Fig. 813 p.2768], and the partner hands each symbol at its start-bit middle (`docs/reference/interfaces/uart.md` "Time points", rule 2) | USART-060-start-bit-search, USART-124-line-start-receive, USART-125-line-end-truncated, USART-138-clock-change-rx | none: `t_r` = the emission instant - ½ `bit_time`, as today; the reaction runs 1 ps after it |
| the acknowledge halves of `dma_tx`, `dma_rx` (`Requester`s) | polled and noted (`DV3-ack-noted`, until phase 5) | [DMA request acknowledge](../../../../legacy/specs/architecture/external-interfaces.md#dma-request-and-acknowledge): a level requester leaves `ack` unconnected, and its data access ends its request (USART-087-tx-dma-request, USART-088-rx-dma-request) | none |
| `cts` | not declared (stub) | USART-093-cts-flow-control, USART-094-cts-flags; decided at their promotion | none |

## Instances, layout, reset

## USART-001-register-windows Register windows of the instances
Status: in (v1)
The USART register blocks shall be at USART1 0x4001_3800, USART2 0x4000_4400, USART3 0x4000_4800, UART4 0x4000_4C00
and UART5 0x4000_5000, each 1 KB, with secure aliases at base + 0x1000_0000.
Cite: [RM0456 r7 §2.3.2 Table 6 p.148]  SVD: USART1..UART5, SEC_* baseAddress  Src: A-001, B-001 agreed (A's cite
Table 673 p.2757 corrected: that table has no addresses).

## USART-002-interrupt-lines Interrupt line per instance
Status: in (v1)
Each instance shall drive one NVIC line: USART1 IRQ 61, USART2 62, USART3 63, UART4 64, UART5 65.
Cite: [RM0456 r7 §22.3 Table 186 p.915]  SVD: interrupt 61..65  Src: A-096, B-002 agreed (B's p.914 corrected).

## USART-003-dma-request-inputs DMA request connections
Status: in (v1)
The USART DMA request outputs shall connect to GPDMA1 request inputs as follows: USART1 rx 24 and tx 25, USART2 26/27,
USART3 28/29, UART4 30/31, UART5 32/33.
Cite: [RM0456 r7 §17.3.3 Table 137 p.688]  SVD: n/a (stm32-data agrees)  Src: A-104 one-sided (B gave it only in
its checks and fixture). Test `[machine]` (GPDMA1 wiring).

## USART-004-register-offsets Register offsets
Status: in (v1)
The USART shall place the registers at CR1 0x00, CR2 0x04, CR3 0x08, BRR 0x0C, GTPR 0x10, RTOR 0x14, RQR 0x18, ISR 0x1C,
ICR 0x20, RDR 0x24, TDR 0x28, PRESC 0x2C and AUTOCR 0x30, with the field layout of the SVD. Reserved bits shall read 0
and ignore writes; the writable bits are the SVD fields (P2), minus the bits USART-009-uart-no-sync-modes makes reserved on UART4/5 (P3).
Cite: [RM0456 r7 §66.8.17 Table 684 pp.2843-2844; "Res., must be kept at reset value" in §66.8.1-§66.8.16]  SVD:
USART1.* (CR1_enabled/_disabled, ISR_enabled/_disabled are two views of one register)  Src: A-002, B-003 agreed;
reserved bits decided (P2, P3; also bits that stm32-data/Embassy write, CR3.WUS/WUFIE, ICR.WUF).

## USART-005-write-only-read-only Write-only and read-only registers
Status: in (v1)
RQR and ICR shall be write-only and read 0 (P7). ISR and RDR shall be read-only, and bus writes to them shall have no
effect.
Cite: [RM0456 r7 p.2827 (RQR "w"), p.2828 (ISR "r"), p.2839 (ICR), p.2840 (RDR "r")]  SVD: access write-only/read-only
Src: A-002, B-007 agreed. Read value decided (P7).

## USART-006-reset-values Register reset values
Status: in (v1)
On reset, CR1, CR2, CR3, BRR, GTPR, RTOR, RDR, TDR and PRESC shall read 0x0000_0000 and AUTOCR shall read 0x8000_0000.
AUTOCR bit 31 (TECLREN, SVD only) shall be plain read/write storage without behavior; clearing it shall emit a trace
warning (P15).
Cite: [RM0456 r7 §66.8.1 p.2806, §66.8.3 p.2813, §66.8.4 p.2817, §66.8.6 p.2824, §66.8.7 p.2825, §66.8.8 p.2826,
§66.8.13 p.2840, §66.8.14 p.2841, §66.8.15 p.2841, §66.8.16 p.2842]  SVD: resetValue, AUTOCR.TECLREN  Src: A-003,
B-004 agreed; TECLREN decided (P15).

## USART-007-isr-reset-usart ISR reset value of USART1 to 3
Status: in (v1)
On reset, ISR of USART1, USART2 and USART3 shall read 0x0280_00C0 (TCBGT, TXFE, TC and TXE/TXFNF set).
Cite: [RM0456 r7 §66.8.10 p.2828 ("XX = 28 if FIFO/smartcard mode supported"); Table 674 p.2758]  SVD: ISR_enabled
resetValue 0x028000C0  Src: A-004, B-005 agreed. The SVD ISR_disabled view says 0x000000C0. That view describes the
same physical register, so the RM value and ISR_enabled decide.

## USART-008-isr-reset-uart ISR reset value of UART4 and UART5
Status: in (v1); Conflicts: C1; Notes: decided
On reset, ISR of UART4 and UART5 shall read 0x0080_00C0 (TXFE, TC and TXE/TXFNF set; TCBGT reserved).
Cite: [RM0456 r7 §66.8.10 p.2828 ("XX = 08 if FIFO supported and smartcard mode not supported"); Table 673 p.2757;
Table 674 p.2758]  SVD: UART4/5 derivedFrom USART1 (0x028000C0, not used)  Src: A-005, B-006; CONFLICT-USART-01
decided for the RM value. A hardware read of UART4->ISR may still override it (correctness.md).

## USART-009-uart-no-sync-modes UART4 and UART5 lack sync modes
Status: in (v1)
Where the instance is UART4 or UART5, the USART shall not run synchronous mode, SPI slave mode or smartcard mode.
CR2.CLKEN, SLVEN, DIS_NSS, CPOL, CPHA, LBCL, CR3.SCEN, NACK, SCARCNT, TCBGTIE, CR1.EOBIE and GTPR.GT shall be reserved
there: they read 0 and ignore writes (P3).
Cite: [RM0456 r7 Table 673 p.2757; Table 674 p.2758; reserved notes p.2807 (EOBIE), pp.2816-2817 (CR2), pp.2818-2820
(CR3), p.2825 (GT)]  SVD: UART4/5 have the full USART1 layout  Src: A-006, B-111 agreed; read-back decided (P3).

## USART-010-isr-fifoen-bits ISR bits 7 and 5 by FIFOEN
Status: in (v1)
While FIFOEN=0, ISR bit 7 shall act as TXE and bit 5 as RXNE. While FIFOEN=1, bit 7 shall act as TXFNF and bit 5 as
RXFNE. The same holds for CR1 bit 7 (TXEIE/TXFNFIE) and CR1 bit 5 (RXNEIE/RXFNEIE).
Cite: [RM0456 r7 §66.8.10 p.2828, §66.8.11 p.2834; §66.8.1 p.2808, §66.8.2 p.2812]  SVD: ISR_*/CR1_* bit 7, bit 5
(the SVD names both views TXFNF/RXFNE)  Src: B-071 one-sided (A gives it as notation only).

## USART-011-isr-fifo-flags-off FIFO flags with FIFOEN 0
Status: in (v1)
While FIFOEN=0, ISR bits 27 (TXFT), 26 (RXFT) and 24 (RXFF) shall read 0, and bit 23 (TXFE) shall read 1 while TDR
holds no data waiting for the shift register (TXE=1) and 0 while it does (P14).
Cite: [RM0456 r7 §66.8.11 p.2834-2835 (bits reserved); §66.8.10 p.2828 (reset value has TXFE=1 and TXFT=0 with
FIFOEN=0 and an empty TXFIFO)]  SVD: ISR_disabled has no fields there  Src: B-072 one-sided; bit 23 decided (P14):
with FIFO off TXFE = TXE, consistent with USART-056-txfe-flag (orchestrator 2026-10-21).

## Register access rules

## USART-012-ue-protected-fields UE-protected fields
Status: in (v1)
While CR1.UE=0, writes to the UE-protected fields shall take effect. The UE-protected fields are: CR1.FIFOEN, M1, M0,
DEAT, DEDT, OVER8, WAKE, PCE and PS; CR2.ADD, MSBFIRST, DATAINV, TXINV, RXINV, SWAP, LINEN, STOP, CLKEN, CPOL, CPHA,
LBCL, LBDL, ADDM7, DIS_NSS and SLVEN, plus ABRMOD (also writable while ABREN=0); CR3.TXFTCFG, RXFTCFG, SCARCNT, DEP,
DEM, DDRE, OVRDIS, ONEBIT, CTSE, RTSE, SCEN, NACK, HDSEL, IRLP and IREN; all of BRR, GTPR and PRESC; and AUTOCR
TRIGSEL, IDLEDIS, TRIGEN, TRIGPOL and TDN. While UE=1, a write shall leave the UE-protected fields unchanged, take the
other bits of the same write, and emit a trace warning (P1).
Cite: [RM0456 r7 pp.2806-2808, pp.2814-2817, pp.2818-2821, p.2824, pp.2825-2826, p.2841, pp.2842-2843]  SVD: fields
listed  Src: A-010 (B-009 covers CR1 only) agreed; writes while UE=1 decided (P1). SCARCNT may also be written 0
while UE=1 (p.2818). ABRMOD while UE=1 and ABREN=0 is a normal write.

## USART-013-ue-set-applies-fields UE set applies same-write fields
Status: in (v1)
When one CR1 write changes UE from 0 to 1, the USART shall apply the UE-protected CR1 fields of that same write.
Cite: [RM0456 r7 §66.8.1 pp.2806-2808] derived: protection is defined by the UE value before the write. Firmware
evidence decides it: HAL_UARTEx_EnableFifoMode writes FIFOEN together with UE=1 (stm32u5xx_hal_uart_ex.c:511-521),
and the Embassy configure path writes M/PCE/OVER8/FIFOEN together with UE=1.  SVD: CR1.UE  Src: A-011, B-009 agreed.

## USART-014-icr-clears-flags ICR clears paired flags
Status: in (v1)
When software writes 1 to an ICR bit, the USART shall clear the paired ISR flag: PECF→PE, FECF→FE, NECF→NE, ORECF→ORE,
IDLECF→IDLE, TXFECF→TXFE, TCCF→TC, TCBGTCF→TCBGT, LBDCF→LBDF, CTSCF→CTSIF, RTOCF→RTOF, EOBCF→EOBF, UDRCF→UDR,
CMCF→CMF. ICR bits written 0, and reserved ICR bits, shall have no effect. The clear happens in the write instant
(convention item 1a).
Cite: [RM0456 r7 §66.8.12 pp.2839-2840]  SVD: ICR.*  Src: A-012, B-008 agreed. derived: "0 has no effect" is the
write-1-to-clear convention. Embassy writes the ISR value into ICR (usart/mod.rs:2959), so reserved bits are written.

## USART-015-error-flags-sticky Error flags stay set
Status: in (v1)
The USART shall keep PE, FE, NE and ORE set until software clears them through ICR (or UE is cleared). Reading RDR
shall not clear them.
Cite: [RM0456 r7 §66.8.10 pp.2833-2834 (only clear method: write 1 to xxCF); Table 683 p.2805 (clear method)]
SVD: ISR, ICR  Src: B-058 one-sided (derived; HAL clears each of them through ICR).

## USART-016-rqr-requests RQR request bits
Status: in (v1)
When software writes RQR, the USART shall perform the request of each bit written 1 (ABRRQ, SBKRQ, MMRQ, RXFRQ,
TXFRQ) and nothing for bits written 0.
Cite: [RM0456 r7 §66.8.9 pp.2827-2828]  SVD: RQR.*  Src: A-013 one-sided (derived: "writing 1 to this bit ...").

## USART-017-ue-clear-stops UE clear stops prescaler and outputs
Status: in (v1)
When CR1.UE is cleared, the USART shall in the write instant stop the prescaler and the outputs and discard any
ongoing transmission or reception; if a character or a break is in flight on `line_drive`, it shall emit
`BusDrive::Abort` in that instant (USART-123-line-drive-cut). CR1, CR2, CR3, BRR, GTPR, RTOR, PRESC and AUTOCR shall keep their
values.
Cite: [RM0456 r7 §66.8.1 bit 0 p.2809 ("stopped immediately, and all current operations are discarded");
docs/reference/interfaces/uart.md rule 6]  SVD: CR1.UE  Src: A-014, B-010 agreed; Abort from uart.md rule 6.

## USART-018-ue-clear-isr-reset UE clear resets ISR flags
Status: in (v1); Conflicts: C2; Notes: decided
When CR1.UE is cleared, every ISR flag except CTS shall return to its reset value in the write instant: ISR shall read
0x0280_00C0 on USART1..3 and 0x0080_00C0 on UART4/5, apart from CTS (TXE/TXFNF, TC, TXFE and, where present, TCBGT
set; PE, FE, NE, ORE, IDLE, RXNE/RXFNE, LBDF, CTSIF, RTOF, EOBF, UDR, ABRE, ABRF, BUSY, CMF, SBKF, RWU, TEACK, REACK,
RXFF, RXFT and TXFT clear). CTS keeps mirroring the CTS input (USART-094-cts-flags, stub; reads 0 in v1).
Cite: [RM0456 r7 §66.8.1 bit 0 p.2809 ("all the USART_ISR status flags are reset"); §66.8.10 p.2828 (reset values)]
SVD: ISR_*  Src: A-015, B-010; CONFLICT-USART-02 decided for the reset value with the accepted recommendation "CTS
keeps mirroring the pin" (decisions.md "All reconciler recommendations accepted"; ISR.CTS is a copy of the input,
p.2831).
While UE=0, a TDR write shall not change ISR (the flags stay at the reset values); the value waits in the queue and
takes effect when UE is set: with FIFOEN=0 TXE/TXFE and TC/TCBGT clear; with FIFOEN=1 TXFNF follows the fill, TXFE and
TC/TCBGT clear. USART-120-tdr-overwrite (replace/drop) applies to writes while UE=0 when TXE reads 1. Cite: [RM0456 r7 §66.8.1 bit 0
p.2809] HW-CHECK (the RM does not say whether TDR is accepted while UE=0).

## USART-019-ue-off-dma-low DMA requests low while UE 0
Status: in (v1)
While CR1.UE=0, the USART shall keep usart_tx_dma and usart_rx_dma deasserted.
Cite: [RM0456 r7 §66.8.1 bit 0 note p.2809 ("The DMA requests are also reset when UE = 0")]  SVD: CR1.UE
Src: A-016, B-093 agreed.

## USART-020-registers-clock-stopped Registers accessible without kernel clock
Status: in (v1)
The USART register interface shall stay readable and writable while usart_ker_ck is stopped.
Cite: [RM0456 r7 §66.5.3 p.2762]  SVD: none  Src: A-023 one-sided.

## Clocks and baud rate

## USART-021-kernel-prescaler Kernel clock prescaler
Status: in (v1)
The USART shall divide usart_ker_ck by PRESC.PRESCALER: codes 0..11 give 1, 2, 4, 6, 8, 10, 12, 16, 32, 64, 128 and
256, and codes 12..15 give 256.
Cite: [RM0456 r7 §66.8.15 p.2842; Fig.814 p.2771]  SVD: PRESC.PRESCALER  Src: A-020, B-011 agreed.
usart_ker_ck_pres cycles start at the kernel-clock count of the UE 0->1 write plus multiples of the divisor (the
prescaler runs only while UE=1). The receiver sees a start edge at the first such cycle at or after it; a logic change
takes effect at the first such cycle after the write; a reception cut by a kernel clock change starts its idle and
timeout counts at the first such cycle at or after the change (USART-138-clock-change-rx, USART-140-receiver-free-after-cut). The count freezes while the clock is
off, so the phase survives a stop and a resume. Cite: [RM0456 r7 §66.8.1 bit 0 p.2809; Fig.814 p.2771] HW-CHECK (the
RM does not give the first cycle's position; no firmware depends on it).

## USART-022-bit-time-over8-0 Bit time with OVER8 0
Status: in (v1)
While OVER8=0, the USART shall use Tbit = BRR[15:0] kc for both transmitter and receiver.
Cite: [RM0456 r7 §66.5.8 Eq.1 pp.2774-2775]  SVD: BRR.BRR, CR1.OVER8  Src: A-021, B-012 agreed.

## USART-023-bit-time-over8-1 Bit time with OVER8 1
Status: in (v1)
While OVER8=1, the USART shall use Tbit = 8·BRR[15:4] + BRR[2:0] kc (= USARTDIV/2, with USARTDIV[3:0] = BRR[2:0]<<1).
If BRR[3]=1 or USARTDIV<16, it shall use this formula as given (BRR[3] ignored) and emit a trace warning (P9).
Cite: [RM0456 r7 §66.5.8 Eq.1 and examples 0x681/0x64 pp.2774-2775; §66.8.6 p.2825]  SVD: BRR.BRR  Src: A-022, B-013
agreed; out-of-range values decided (P9).

## USART-024-rx-oversampling Receiver oversampling
Status: in (v1)
While OVER8=0, the receiver shall take 16 samples per bit. While OVER8=1, it shall take 8.
Cite: [RM0456 r7 §66.5.7 p.2771; Fig.815 p.2772; Fig.816 p.2773]  SVD: CR1.OVER8  Src: B-014 one-sided (A has it
only as a timing note). Sub-bit stimulus: tests deferred (P6, see USART-061-start-bit-reject).

## USART-025-brr-write BRR write applies to next bit
Status: in (v1)
When BRR is written, the USART shall use the new value for the bit times that follow.
Cite: [RM0456 r7 §66.5.8 note p.2775]  SVD: BRR  Src: B-015 one-sided. BRR is UE-protected (USART-012-ue-protected-fields), so this
matters only for writes made while UE=0.

## USART-126-kc-time-base Kernel cycle time base
Status: in (v1)
The USART shall count kc, and with it every bit time, sample time and idle or timeout length, in cycles of its
`kernel_clock` input divided per USART-021-kernel-prescaler; while `kernel_clock` is off it shall make no progress. The `bit_time` it
puts on the line (USART-121-line-drive-char) shall be the exact Tbit · PRESC divisor periods of `kernel_clock`.
Cite: [RM0456 r7 §66.5.3 p.2762 ("The usart_ker_ck is the USART clock source"); §66.5.8 Eq.1 pp.2774-2775;
specs/architecture/builder-and-ports.md "Clocks" items 2 and 4 (`ClockTimer` frozen while off);
docs/reference/interfaces/uart.md "Definition" (`bit_time` = the actual bit time)]  Src: new (model API and uart.md).

## Character format

## USART-026-frame-format Frame format
Status: in (v1)
The USART shall frame each character as a start bit (line low), N data bits and the stop bits (line high). The line
shall be high while idle. On the line interface a character is one uart.md `Symbol::Char` (USART-121-line-drive-char, USART-124-line-start-receive).
Cite: [RM0456 r7 §66.5.4 p.2762; §66.5.6 p.2764; §66.5.2 p.2759]  SVD: none  Src: A-030, B-016 agreed.

## USART-027-data-bits-decode Data bits decoding
Status: in (v1)
The USART shall decode CR1.M[1:0] as 00 → 8 data bits, 01 → 9 and 10 → 7, with the parity bit counted in N while
PCE=1. M=11 shall behave as M=00, with a trace warning (P10).
Cite: [RM0456 r7 §66.5.4 p.2762; §66.8.1 p.2806; Table 681 p.2782]  SVD: CR1.M0, M1  Src: A-031, B-016 agreed;
M=11 decided (P10). M=10 with PCE=1 is uart.md `Format.data_bits` 6 (revision 2).

## USART-028-stop-bits-decode Stop bits decoding
Status: in (v1)
The USART shall decode CR2.STOP as 00 → 1 stop bit, 01 → 0.5, 10 → 2 and 11 → 1.5, in every mode.
Cite: [RM0456 r7 §66.8.3 p.2815; §66.5.6 p.2764 ("can be configured to 0.5, 1, 1.5 or 2")]  SVD: CR2.STOP  Src: A-032
vs B-017, resolved for A (see Resolution log R3). 0.5/1.5 are "to be used" in smartcard mode (p.2765, p.2774). That
is usage advice and does not limit the decode. STOP=01 is uart.md `StopBits::Half` (revision 2).

## USART-029-bit-order Bit order
Status: in (v1)
While MSBFIRST=0, the USART shall send and receive data bit 0 first after the start bit. While MSBFIRST=1, it shall
send the most significant frame data bit first (bit 6, 7 or 8 for M=10, 00, 01).
Cite: [RM0456 r7 §66.8.3 bit 19 p.2814; §66.5.6 p.2764]  SVD: CR2.MSBFIRST  Src: A-033, B-018, B-019 agreed. derived:
the RM says "bit 7/8"; bit 6 for 7-bit frames follows from Table 681 p.2782. On the line interface `Symbol.data` is in
line order (bit k = k-th data bit after the start bit; uart.md "data bits as sent", `Format` has no bit order).
v1 deviation (uart.md "Planned for v2", human 2026-10-21): while PCE=1 and MSBFIRST=1 the hardware sends the parity bit
(the most significant frame bit) first; in v1 the USART sends and receives it after the data bits (`Symbol` carries
data, then parity) and emits a trace warning when that combination is configured.

## USART-030-tx-parity Transmit parity bit
Status: in (v1)
While PCE=1, the transmitter shall replace the most significant frame data bit with a parity bit. The parity bit
makes the number of 1s in the N bits even (PS=0) or odd (PS=1).
Cite: [RM0456 r7 §66.5.13 Table 681 p.2782; §66.8.14 p.2841]  SVD: CR1.PCE, PS  Src: A-034, B-020 agreed.

## USART-031-rx-parity-in-data Received parity in data
Status: in (v1)
While PCE=1, the USART shall place the received parity bit in the MSB of the frame data in RDR (bit 6, 7 or 8 for
M=10, 00, 01).
Cite: [RM0456 r7 Table 681 note p.2782; §66.8.13 p.2840]  SVD: RDR.RDR  Src: A-035, B-045 agreed.

## USART-032-tdr-bits-sent TDR bits sent
Status: in (v1)
The transmitter shall send only the low N bits of TDR[8:0] (the low N-1 bits plus parity while PCE=1). TDR bits above
the frame data length shall have no effect on the line.
Cite: [RM0456 r7 §66.5.4 p.2762 (word length); §66.8.14 p.2841]  SVD: TDR.TDR  Src: A-049 one-sided. derived: only N
bits are shifted out.

## USART-033-data-inversion Data inversion
Status: in (v1)
While DATAINV=1, the USART shall invert data and parity bits (1 = low) on TX and RX. Start and stop bits shall keep
their levels.
Cite: [RM0456 r7 §66.8.3 bit 18 p.2815]  SVD: CR2.DATAINV  Src: A-036, B-033 agreed. derived: the RM inverts "logical
data from the data register" and parity only; it does not mention start and stop bits. On the line interface
`Symbol.data` and `parity_bit` carry the inverted values (uart.md "as sent").

## USART-034-tx-inversion TX pin inversion
Status: in (v1)
While TXINV=1, the transmitter shall invert the whole TX pin level (idle and stop low, start high).
Cite: [RM0456 r7 §66.8.3 bit 17 p.2815]  SVD: CR2.TXINV  Src: A-037, B-032 agreed. v1 deviation (uart.md revision 2,
human 2026-10-21): while TXINV=1 the symbols are sent unchanged and the USART emits a trace warning; the inversion
tests wait for the v2 pin view.

## USART-035-rx-inversion RX pin inversion
Status: in (v1)
While RXINV=1, the receiver shall interpret the RX pin level inverted (idle low on the pin).
Cite: [RM0456 r7 §66.8.3 bit 16 p.2815]  SVD: CR2.RXINV  Src: A-037, B-055 agreed. v1 deviation (uart.md revision 2):
while RXINV=1 symbols are received unchanged, with a trace warning; the inversion test waits for the v2 pin view.

## USART-036-pin-swap TX and RX pin swap
Status: in (v1)
While SWAP=1, the USART shall drive TX output on the RX pin and sample RX input on the TX pin.
Cite: [RM0456 r7 §66.8.3 bit 15 p.2815]  SVD: CR2.SWAP  Src: A-038, B-034 agreed. A pin-routing effect
(external-interfaces.md §3b, v2); on the line interface SWAP changes nothing. v1 deviation (uart.md revision 2):
SWAP=1 gives a trace warning; the routing test (`[machine]`) waits for the v2 pin view.

## Transmitter

## USART-037-tx-idle-high TX idle high
Status: in (v1)
While UE=1 and TE=1 and no frame is being sent, the transmitter shall hold TX high (idle): it emits nothing on
`line_drive`.
Cite: [RM0456 r7 §66.5.2 p.2759]  SVD: CR1.TE  Src: A-041, B-021 agreed.

## USART-038-tx-pin-released TX pin released
Status: in (v1)
While TE=0 or UE=0, the USART shall not drive the TX pin (the pin returns to its GPIO configuration).
Cite: [RM0456 r7 §66.5.2 p.2759 ("When the transmitter is disabled, the output pin returns to its I/O port
configuration"); §66.8.1 bit 0 p.2809]  SVD: CR1.TE, UE  Src: A-041, B-022 agreed. v1 deviation (uart.md revision 2,
human 2026-10-21): while TE=0 or UE=0 the USART emits nothing and the line stays idle; the pin release (P4) waits for
the v2 pin view.

## USART-039-te-idle-frame Idle frame on TE set
Status: in (v1)
When TE changes from 0 to 1 while UE=1, SCEN=0 and AUTOCR.IDLEDIS=0, the transmitter shall send one idle frame
(F bit times high) before the first data frame. The idle frame starts at t_w + 1 kc (T1).
Cite: [RM0456 r7 §66.5.6 p.2765, p.2767 ("Idle characters"); Fig.812 p.2767; §66.8.1 bit 3 p.2809; §66.5.4 p.2762
(idle frame includes the stop bits); timing convention item 1b]  SVD: CR1.TE  Src: A-040, B-023 agreed.

## USART-040-idledis-no-idle IDLEDIS suppresses idle frame
Status: in (v1)
Where AUTOCR.IDLEDIS=1, the transmitter shall not send the idle frame when TE is set.
Cite: [RM0456 r7 §66.8.16 bit 18 p.2842]  SVD: AUTOCR.IDLEDIS  Src: A-040, B-024 agreed.

## USART-041-te-toggle-idle-frame Idle frame after TE toggle
Status: in (v1)
When TE is written 0 and then 1 while a frame is being sent (SCEN=0), the transmitter shall send an idle frame after
the current frame.
Cite: [RM0456 r7 §66.8.1 bit 3 note p.2809]  SVD: CR1.TE  Src: B-025 one-sided. UNCLEAR: §66.5.6 p.2765 says
clearing TE during a transmission corrupts and loses the current data; the TE notes of §66.8.1 p.2809 and §66.8.2 say
the current word completes. Applied (orchestrator 2026-10-21): the current character completes and no `Abort` is
emitted, also when TE stays 0; hardware capture listed in conflicts.md.

## USART-042-teack-mirror TEACK mirrors TE
Status: in (v1)
When the USART has taken a new CR1.TE value into account, it shall copy that value to ISR.TEACK, in the write instant
(T2).
Cite: [RM0456 r7 §66.8.10 bit 21 p.2830; timing convention item 1a]  SVD: ISR.TEACK  Src: A-042, B-056 agreed (B's
"while UE=1" dropped: not in the source; UE=0 clears TEACK through USART-018-ue-clear-isr-reset). HAL UART_CheckIdleState and Zephyr
uart_stm32_init poll TEACK.

## USART-043-reack-mirror REACK mirrors RE
Status: in (v1)
When the USART has taken a new CR1.RE value into account, it shall copy that value to ISR.REACK, in the write instant
(T2).
Cite: [RM0456 r7 §66.8.10 bit 22 p.2830; timing convention item 1a]  SVD: ISR.REACK  Src: A-042, B-057 agreed.

## USART-044-tdr-write-clears-txe TDR write clears TXE
Status: in (v1)
While FIFOEN=0, a TDR write shall clear TXE in the write instant.
Cite: [RM0456 r7 §66.5.6 p.2766 ("Writing to the transmit data register always clears the TXE bit"); §66.8.11 bit 7
p.2837]  SVD: ISR_disabled bit 7  Src: B-026, A-044 resolved (R6). Instant: convention item 1a.

## USART-045-tdr-to-shifter TDR moves to shift register
Status: in (v1)
While FIFOEN=0, when TDR holds data and no frame and no idle frame is being sent, the USART shall move the data to the
shift register, start its frame and set TXE. For a TDR write into a free transmitter this happens at t_w + 1 kc (T1).
Cite: [RM0456 r7 §66.5.6 p.2766 ("places the data in the shift register, the data transmission starts, and the TXE bit
is set"); timing convention item 1b]  SVD: ISR_disabled bit 7  Src: A-043, B-027 resolved (R6).

## USART-046-tdr-held-during-frame TDR held during frame
Status: in (v1)
While a frame or the idle frame is being sent, the USART shall hold a newly written TDR value (TXE=0). At the end of
the last stop bit, it shall load the value into the shift register, set TXE and start the next start bit with no gap.
Cite: [RM0456 r7 §66.5.6 p.2766 ("copied in the shift register at the end of the current transmission"); Fig.812
p.2767]  SVD: ISR_disabled bit 7  Src: A-044, A-045, B-028 agreed. derived: "no gap" (t_S(next) = t_S(prev) + F·Tbit)
comes from Fig.812, which shows contiguous frames.

## USART-047-tc-set TC set at frame end
Status: in (v1)
While AUTOCR.TDN=0, when a frame containing data ends (end of its last stop bit) and TXE=1 (FIFOEN=0) or TXFE=1
(FIFOEN=1), the USART shall set TC.
Cite: [RM0456 r7 §66.5.6 p.2766; §66.8.10 bit 6 p.2832; §66.8.11 bit 6 p.2838]  SVD: ISR.TC  Src: A-046, B-029, B-070
agreed (B-070's "only" is narrowed by the TDN rules, USART-113-autocr-tdn-tc).

## USART-048-tc-held-back TC held back while data queued
Status: in (v1)
The USART shall not set TC at the end of a frame while TDR (FIFOEN=0) or the TXFIFO (FIFOEN=1) still holds data, nor
at the end of an idle frame.
Cite: [RM0456 r7 Fig.812 p.2767; §66.8.10 bit 6 p.2832 ("a frame containing data")]  SVD: ISR.TC  Src: A-047, B-030
agreed (the idle-frame clause comes from A).

## USART-049-tc-clear TC cleared by TDR write or TCCF
Status: in (v1)
When TDR is written or ICR.TCCF is written 1, the USART shall clear TC, in the write instant (convention item 1a).
Cite: [RM0456 r7 §66.8.10 bit 6 p.2832; §66.8.11 bit 6 p.2838]  SVD: ISR.TC, ICR.TCCF  Src: A-048, B-031 agreed.

## USART-050-sbkrq-sets-sbkf SBKRQ sets SBKF
Status: in (v1)
When RQR.SBKRQ is written 1, the USART shall set ISR.SBKF in the write instant (convention item 1a).
Cite: [RM0456 r7 §66.8.9 bit 1 p.2828; §66.5.6 p.2767]  SVD: RQR.SBKRQ, ISR.SBKF  Src: A-050, B-035 agreed.

## USART-051-break-transmit Break transmission
Status: in (v1)
When a break is requested, the transmitter shall, after the current character (at t_w + 1 kc when idle, T1), drive TX
low for 10 (M=00), 11 (M=01) or 9 (M=10) bit times, or for 13 bit times while LINEN=1, and then high for 2 bit times.
On the line interface the low part is one `Symbol::Break` (USART-122-line-drive-break).
Cite: [RM0456 r7 §66.5.6 pp.2765, 2767; §66.5.14 p.2783; §66.8.3 bit 14 p.2815]  SVD: CR1.M, CR2.LINEN  Src: A-051,
B-035, B-108 agreed. The LIN length is v1: in because it costs one constant.

## USART-052-sbkf-clear SBKF cleared after break
Status: in (v1)
The USART shall clear SBKF at the start of the first of the 2 stop bits after a break (T3).
Cite: [RM0456 r7 §66.5.6 p.2767; §66.8.10 bit 18 p.2830]  SVD: ISR.SBKF  Src: A-052, B-035 agreed; instant decided
(T3, timing convention). Embassy send_break polls SBKF=0.

## USART-053-break-before-fifo Break before queued data
Status: in (v1)
While FIFOEN=1, the transmitter shall send a requested break before data still queued in the TXFIFO.
Cite: [RM0456 r7 §66.5.6 p.2767]  SVD: RQR.SBKRQ  Src: A-053, B-036 agreed.

## USART-119-tdr-write-te-off TDR written while TE 0
Status: in (v1); Notes: decided (P11)
When TDR is written while TE=0, the USART shall hold the data (TXE=0) and send it after TE is set and the idle frame
of USART-039-te-idle-frame (USART-040-idledis-no-idle: without the idle frame).
Cite: [RM0456 r7 §66.5.6 note p.2765 ("The TE bit must be set before writing the data to be transmitted")]  SVD: TDR,
CR1.TE  Src: decided (P11; the RM leaves it undefined).

## USART-120-tdr-overwrite TDR overwrite while held
Status: in (v1); Notes: decided (P12)
When TDR is written while TXE=0 (FIFOEN=0), the new value shall replace the held value; when it is written while
TXFNF=0 (FIFOEN=1), the write shall be dropped. Both shall emit a trace warning.
Cite: [RM0456 r7 §66.8.14 note p.2841 ("must be written only when TXE/TXFNF = 1")]  SVD: TDR  Src: decided (P12).

## Transmit FIFO

## USART-054-txfifo-queue TXFIFO queuing
Status: in (v1)
While FIFOEN=1, the USART shall queue each TDR write in an 8-entry TXFIFO and load the shift register from the oldest
entry at frame boundaries.
Cite: [RM0456 r7 Table 674 p.2758 (size 8); §66.5.5 p.2764; §66.5.6 pp.2764, 2766]  SVD: CR1.FIFOEN, TDR  Src: A-055,
B-059 agreed.

## USART-055-txfnf-flag TXFNF flag in FIFO mode
Status: in (v1)
While FIFOEN=1, ISR.TXFNF shall be 1 while the TXFIFO holds fewer than 8 entries and 0 while it holds 8.
Cite: [RM0456 r7 §66.5.6 p.2766; §66.8.10 bit 7 p.2832]  SVD: ISR_enabled.TXFNF  Src: A-056, B-060 agreed.

## USART-056-txfe-flag TXFE flag in FIFO mode
Status: in (v1)
While FIFOEN=1, the USART shall set TXFE when the TXFIFO becomes empty and clear it while the TXFIFO holds data. After
ICR.TXFECF while the TXFIFO stays empty, TXFE shall stay 0 until the TXFIFO becomes empty again after holding data
(event semantics, P13).
Cite: [RM0456 r7 §66.8.10 bit 23 p.2829]  SVD: ISR_enabled.TXFE  Src: A-057, B-061 agreed; re-setting decided (P13).

## USART-057-txft-flag TXFT threshold flag
Status: in (v1)
While FIFOEN=1, ISR.TXFT shall be 1 while the number of free TXFIFO entries is at least the CR3.TXFTCFG threshold,
and 0 otherwise. The thresholds are 000→1, 001→2, 010→4, 011→6, 100→7 and 101→8.
Cite: [RM0456 r7 §66.8.4 bits 31:29 p.2818; Table 683 note 2 p.2805; Table 674 p.2758]  SVD: CR3.TXFTCFG, ISR.TXFT
Src: A-058, B-062 agreed. The RM is inconsistent ("greater than", p.2764, p.2829); resolved in R1.
Codes 110 and 111 of CR3.TXFTCFG are reserved ("must not be used", behavior not given): the USART shall treat them as
101 and emit a trace warning when it is enabled with FIFOEN=1. Cite: [RM0456 r7 §66.8.4 p.2818] HW-CHECK.

## USART-058-txfrq-fifo TXFRQ empties TXFIFO
Status: in (v1)
When RQR.TXFRQ is written 1 while FIFOEN=1, the USART shall empty the TXFIFO and set TXFE. TXFNF shall read 0 until
the flush completes and then 1. The flush completes in the write instant (convention item 1a), so TXFNF reads 1 at once.
Cite: [RM0456 r7 §66.8.9 bit 4 p.2828; §66.8.10 bit 7 note p.2832]  SVD: RQR.TXFRQ  Src: A-059, B-063 agreed.

## USART-059-txfrq-no-fifo TXFRQ without FIFO
Status: in (v1)
When RQR.TXFRQ is written 1 while FIFOEN=0, the USART shall set TXE and discard the data held in TDR.
Cite: [RM0456 r7 §66.8.9 bit 4 p.2828]  SVD: RQR.TXFRQ  Src: A-060 one-sided. The RM restricts its use to smartcard
NACK recovery, and it is reserved on instances without smartcard (UART4/5, P3).

## Receiver

## USART-060-start-bit-search Start bit search
Status: in (v1)
While UE=1 and RE=1, the receiver shall search RX for a start bit. While RE=0, it shall ignore RX: a `line_start`
delivered while UE=0 or RE=0 shall have no effect.
Cite: [RM0456 r7 §66.5.7 p.2769; §66.8.1 bit 2 p.2809]  SVD: CR1.RE  Src: A-065, B-037 agreed.

## USART-061-start-bit-reject Start bit rejection
Status: in (v1)
If a falling edge on RX is not followed by at least 2 of 3 samples at 0 in both the 3rd/5th/7th and the 8th/9th/10th
sample groups, the receiver shall return to idle and set no flag.
Cite: [RM0456 r7 §66.5.7 Fig.813 and note p.2768]  SVD: none  Src: A-066, B-038 agreed. Tests deferred (P6): uart.md
carries characters, not bits ("Not included: Bits/edges"; rejected start bits never reach the receiver, rule 6), and
pin.md gives no path from pins into a bus peripheral ("Pin view of bus interfaces" 4: adapter later).

## USART-062-majority-vote Majority vote sampling
Status: in (v1)
While ONEBIT=0, the receiver shall take each data, parity and stop bit as the majority of the 3 center samples
(samples 8, 9, 10 at OVER8=0), as in Table 678.
Cite: [RM0456 r7 §66.5.7 p.2772; Table 678 p.2773]  SVD: CR3.ONEBIT  Src: A-067, B-039 agreed. Tests deferred (P6, as
USART-061-start-bit-reject).

## USART-063-noise-flag Noise flag NE
Status: in (v1)
While ONEBIT=0, if the 3 center samples of any bit disagree, or a start-bit sample group has only 2 of 3 at 0, the
USART shall set NE together with RXNE/RXFNE for that character.
Cite: [RM0456 r7 §66.5.7 p.2768 (start bit), p.2772 ("NE bit is set at the rising edge of the RXNE bit"), Table 678
p.2773]  SVD: ISR.NE  Src: A-067, B-040 agreed (the start-bit clause comes from B). v1 deviation (uart.md revision 2,
human 2026-10-21): `Symbol` carries no noise, so NE is never set in v1; tests wait for the v2 pin view.

## USART-064-onebit-sampling ONEBIT sampling
Status: in (v1)
While ONEBIT=1, the receiver shall take one center sample per bit and shall not set NE for data, parity or stop bits.
Start-bit noise (USART-063-noise-flag start-bit clause) shall still set NE with RXNE/RXFNE (erratum 2.21.7, switch
`errata.usart_2_21_7`, default on; off = the RM behavior, no NE while ONEBIT=1).
Cite: [RM0456 r7 §66.5.7 p.2772; §66.8.4 bit 11 p.2819; ES0499 r12 §2.21.7 p.34]  SVD: CR3.ONEBIT  Src: A-068, B-041
agreed; erratum reflected (errata.md edit 4; the RM says NE is not set, the erratum decides for silicon, all
revisions, no workaround). Tests deferred (P6).

## USART-065-rdr-load Received character to RDR
Status: in (v1)
While FIFOEN=0, when a character has been received, the USART shall move it to RDR and set RXNE. With 1 stop bit RXNE
shall rise at the end of the last center sample of the stop bit: t_r + (1+N)·Tbit + 10·S (OVER8=0) or + 6·S
(OVER8=1) (T4). While STOP=10, RXNE shall rise at the end of the first stop bit; while STOP=11 at the end of the 1.5
stop bits.
Cite: [RM0456 r7 §66.5.7 p.2769, p.2774 (sampling on the 8th, 9th and 10th samples; 2 stop bits; 1.5 stop bits: "at
the end of the 1.5 stop bit"); Fig.816 p.2773; timing convention item 3]  SVD: RDR.RDR, ISR_disabled bit 5  Src:
A-069, B-042 agreed; instant decided (T4). Sample instants when Tbit is not a multiple of 16 (8 for OVER8=1): rounded
up to whole kc ("Timing"). STOP=01 (0.5 stop bit, `StopBits::Half`): no sampling is done and no framing error or break
is detected (p.2774); the RM gives no RXNE instant. RXNE shall rise after the last data bit's center samples and no
later than the end of the character (t_r + (1.5+N)·Tbit, uart.md `Symbol::duration`); by analogy with the 1.5 stop bits
("at the end of the 1.5 stop bit", p.2774) it is the end of the 0.5 stop bit, t_r + (1+N)·Tbit + ½·Tbit. The test
asserts the two bounds only, because the analogy is not an RM statement (T11).

## USART-066-rdr-read RDR read clears RXNE
Status: in (v1)
When RDR is read while FIFOEN=0, the USART shall return the held character and clear RXNE in the read instant. RDR
bits above the frame data length shall read 0 (P18).
Cite: [RM0456 r7 §66.5.7 p.2769; §66.8.11 bit 5 p.2838; §66.8.13 p.2840]  SVD: RDR, ISR_disabled bit 5  Src: A-070,
B-043 agreed; unused bits decided (P18).

## USART-067-rxfrq-discard RXFRQ discards data
Status: in (v1)
When RQR.RXFRQ is written 1, the USART shall discard all unread received data and clear RXNE (FIFOEN=0) or RXFNE
(FIFOEN=1), in the write instant (convention item 1a).
Cite: [RM0456 r7 §66.5.7 p.2769; §66.8.9 bit 3 p.2828]  SVD: RQR.RXFRQ  Src: A-070, A-090, B-044 agreed.

## USART-068-framing-error Framing error
Status: in (v1)
If the (first) stop bit of a received character is sampled as 0, the USART shall set FE, still store the data in RDR
(RXFIFO), and set RXNE/RXFNE. On the line interface a stop bit sampled 0 is `stop_ok = false` (USART-124-line-start-receive).
Cite: [RM0456 r7 §66.5.7 "Framing error" p.2773; docs/reference/interfaces/uart.md "Definition"]  SVD: ISR.FE  Src: A-071,
B-047 agreed.

## USART-069-second-stop-unchecked Second stop bit unchecked
Status: in (v1)
While STOP=10, the receiver shall not check the second stop bit for a framing error.
Cite: [RM0456 r7 §66.5.7 p.2774]  SVD: CR2.STOP  Src: B-048 one-sided. On the line interface `stop_ok` covers the
whole stop part, and an abort after the middle of the first stop bit truncates nothing (uart.md rule 6), so a broken
second stop bit alone cannot be sent: on the line interface the requirement is met by construction (orchestrator
2026-10-21); that test part stays deferred.

## USART-070-break-receive Break reception
Status: in (v1)
When a break (a whole frame of 0s) is received, the USART shall handle it as a framing error: FE=1, RXNE/RXFNE=1 and
data 0. On the line interface a break is `Symbol::Break` (USART-124-line-start-receive).
Cite: [RM0456 r7 §66.5.7 p.2770; §66.8.10 bit 1 p.2834]  SVD: ISR.FE  Src: A-072, B-049 agreed. derived: data 0 is
the content of an all-0 frame.

## USART-071-parity-error Parity error
Status: in (v1)
While PCE=1, if a received character fails the parity check for PS, the USART shall set PE for that character.
Cite: [RM0456 r7 §66.5.13 p.2782; §66.8.10 bit 0 p.2834]  SVD: ISR.PE  Src: A-073, B-046 agreed. B's "together with
RXNE" is not in the RM. Tests read PE once RXNE=1.

## USART-072-overrun-error Overrun error
Status: in (v1)
While FIFOEN=0 and OVRDIS=0, if a character completes while RXNE=1, the USART shall set ORE, keep the old RDR content
and lose the new character.
Cite: [RM0456 r7 §66.5.7 "Overrun error" p.2770; §66.8.11 bit 3 p.2838]  SVD: ISR.ORE  Src: A-074, B-050 agreed.

## USART-073-ovrdis-no-overrun OVRDIS disables overrun
Status: in (v1)
While OVRDIS=1, the USART shall never set ORE, and each new character shall overwrite RDR and set RXNE. In FIFO mode
the RXFIFO is then bypassed.
Cite: [RM0456 r7 §66.8.4 bit 12 p.2819; §66.8.10 bit 3 note p.2833]  SVD: CR3.OVRDIS  Src: A-075, B-051 agreed.

## USART-074-idle-detect IDLE detection
Status: in (v1); Conflicts: C4; Notes: decided
When RX has been high for one idle frame (F bit times) after a received character, the USART shall set IDLE, at the
end of the last stop bit + F·Tbit (T5). When the receiver is enabled on an idle line, it shall set IDLE after one idle
frame without any received character, at t_w + 1 kc + F·Tbit after the write that enables it (C4 with convention
items 1 and 4).
Cite: [RM0456 r7 §66.5.4 p.2762; §66.5.7 "Idle character" p.2770; §66.8.10 bit 4 p.2833; §66.5.11 note p.2780 ("If
the USART is activated while the line is idle, the idle state is detected after the duration of one IDLE frame");
timing convention item 4]  SVD: ISR.IDLE  Src: A-076, B-052 agreed; CONFLICT-USART-04 decided for (a).

## USART-075-idle-once IDLE set once
Status: in (v1)
After IDLE has been set, the USART shall not set IDLE again until RXNE/RXFNE has been set by a new character.
Cite: [RM0456 r7 §66.8.10 bit 4 note p.2833]  SVD: ISR.IDLE  Src: A-077, B-053 agreed.

## USART-076-busy-flag BUSY flag
Status: in (v1)
The USART shall set BUSY when a start bit is validated and clear it at the end of that reception, successful or not.
Validation is at the end of sample 10 of the 16-sample start-bit detection, t_r + 10/16·Tbit, with OVER8=0 and with
OVER8=1 (rounded up to a whole kc, T14); the end of the reception is the RXNE instant of USART-065-rdr-load.
Cite: [RM0456 r7 §66.8.10 bit 16 p.2830 ("reset at the end of the reception"); §66.5.7 p.2767 (the start bit detection
sequence is the same when oversampling by 16 or by 8); Fig.813 p.2768 ("when oversampling by 16 or 8": one bit time
= samples 1..16) and note p.2768 (validation by the 8th, 9th and 10th samples); timing convention item 3]  SVD: ISR.BUSY
Src: A-078, B-054 agreed. Corrected 2026-10-21 (implementation review): the former "t_r + 10·S" gave 1.25·Tbit with
OVER8=1 (S = Tbit/8), past the start bit.

## USART-077-receiver-timeout Receiver timeout
Status: in (v1)
While RTOEN=1, the USART shall set RTOF when no new start bit is detected for more than RTO bit times. The count
starts at the end of the stop bit (STOP=00 or 11), the end of the 2nd stop bit (STOP=10), or the start of the stop
bit (STOP=01). RTOF shall be set at the start of the count + RTO·Tbit + 1 kc (inside the RM window: not at exactly
RTO·Tbit, set once RTO·Tbit + 2·S is exceeded).
Cite: [RM0456 r7 §66.5.17 p.2789; §66.8.8 p.2827; §66.8.10 bit 11 note p.2831]  SVD: CR2.RTOEN, RTOR.RTO, ISR.RTOF
Src: A-079, B-096 agreed (scope resolved to v1: in, R8, confirmed by P17); instant: convention item 4 (orchestrator
2026-10-21). Deviation: a gap of exactly RTO bit times whose next start edge lies in (RTO·Tbit, RTO·Tbit + 2·S] still
sets RTOF, because uart.md delivers the start at the start-bit middle (½ bit after the edge).
RTOEN gates the flag only: the timeout counter runs independently of RTOEN. While RTOEN=0 the USART shall not set
RTOF. When RTOEN is set after the line has been idle for RTO bit times or more since the start of the count, the USART
shall set RTOF at t_w + 1 kc (the instant of the RE analog, USART-079-timeout-re-off, and of "Timing": a write whose effect is a flag
set by the new value acts at t_w + 1 kc, item 1b); when it is set earlier, RTOF follows at the start of the count +
RTO·Tbit + 1 kc as above. Cite: [RM0456 r7 §66.8.3 bit 23 p.2814 ("0: Receiver timeout feature disabled"); §66.8.10
bit 11 note p.2831 ("The counter counts even if RE = 0 ... If the timeout has already elapsed when RE is set, then
RTOF is set")] derived: the RM states the running counter for RE only; RTOEN is treated by analogy (orchestrator,
2026-10-21, the reconciler's silent-source rule; replaces the reading "clearing RTOEN stops the count").

## USART-078-rtor-write-timeout RTOR write timeout
Status: in (v1)
When RTOR is written with a value lower than or equal to the running timeout counter, the USART shall set RTOF.
Cite: [RM0456 r7 §66.8.8 note p.2827]  SVD: RTOR.RTO  Src: A-080, B-098 agreed.

## USART-079-timeout-re-off Timeout with RE 0
Status: in (v1)
While RE=0, the timeout counter shall keep counting but RTOF shall not be set. When RE is set after the timeout has
elapsed, the USART shall set RTOF.
Cite: [RM0456 r7 §66.8.10 bit 11 note p.2831]  SVD: ISR.RTOF  Src: A-081, B-097 agreed.

## USART-080-character-match Character match
Status: in (v1)
While mute mode is inactive, when a received character equals ADD[7:0], the USART shall set CMF. The comparison uses
the received data bits [7:0] (for 7-bit frames ADD[7] must be 0 to match; P16).
Cite: [RM0456 r7 §66.8.3 bits 31:24 p.2814; §66.8.10 bit 17 p.2830]  SVD: CR2.ADD, ISR.CMF  Src: A-082, B-100
agreed; comparison width decided (P16; P17: v1: in).

## Line interface
The [UART interface](../../../../legacy/docs/reference/interfaces/uart.md) applied.


## USART-121-line-drive-char Character on line_drive
Status: in (v1)
When a data frame starts (t_S), the USART shall emit on `line_drive` one `BusDrive::Start(Symbol::Char { data,
parity_bit, stop_ok: true, format })`: `data` = the N data bits without the parity bit, after DATAINV; `parity_bit` =
`Some(the parity bit as sent)` while PCE=1, else `None`; `format` = { `bit_time`: the actual bit time (USART-126-kc-time-base),
`data_bits`: N - PCE (6..9), `parity`: None / Even (PS=0) / Odd (PS=1), `stop`: One / Half / Two / OneAndHalf for
STOP=00 / 01 / 10 / 11 }.
It shall not emit the next `Start` before the end of the character (t_S + F·Tbit).
Cite: [docs/reference/interfaces/uart.md "Definition", "Time points", rules 1 and 7; RM0456 r7 §66.5.6 p.2764]  Src: new
(uart.md; 6 data bits and `Half` from revision 2). TXINV/RXINV/SWAP: v1 deviation (USART-034-tx-inversion..USART-036-pin-swap).

## USART-122-line-drive-break Break on line_drive
Status: in (v1)
When a break starts (t_B, USART-051-break-transmit), the USART shall emit `BusDrive::Start(Symbol::Break { bits, bit_time })` with
`bits` = 10, 11, 9 or 13 per USART-051-break-transmit, and shall not emit the next `Start` before t_B + (bits + 2)·Tbit.
Cite: [docs/reference/interfaces/uart.md "Definition" (Break { bits, bit_time }); RM0456 r7 §66.5.6 p.2765]  Src: new (uart.md).

## USART-123-line-drive-cut Cut character on line_drive
Status: in (v1)
When a character or a break the USART has started on `line_drive` is cut short (UE cleared, USART-017-ue-clear-stops; reset
asserted, USART-117-reset-input), the USART shall emit `BusDrive::Abort` in that instant. It shall emit no `Abort` when nothing is
in flight.
Cite: [docs/reference/interfaces/uart.md rule 6 ("a sender reset, disabled or powered off mid-character emits Abort")]  Src: new
(uart.md). TE cleared mid-character: no `Abort` (USART-041-te-toggle-idle-frame).

## USART-124-line-start-receive Receive from line_start
Status: in (v1)
When `line_start` delivers a symbol while UE=1 and RE=1, the receiver shall take t_r = now - ½ of the symbol's
`bit_time` and receive it per its own settings. For a `Symbol::Char` whose `format` equals the receiver's (bit time,
data bits, parity, stop bits) the received character shall be `data` (after DATAINV), with PE set if `parity_bit`
fails the PS check (USART-071-parity-error) and FE set if `stop_ok` is false (USART-068-framing-error). A `Symbol::Break` shall be received as a
break (USART-070-break-receive). The receiver events of the character (BUSY, RXNE, flags, IDLE, RTO) follow USART-065-rdr-load..USART-080-character-match from
t_r.
Cite: [docs/reference/interfaces/uart.md "Time points" ("the receiver computes its sampling points from t0 = now - ½ ×
bit_time"), rules 2 and 3]  Src: new (uart.md). A `Symbol::Char` whose format differs from the receiver's shall be
received as `decode(sent, own format, None)` gives (uart.md rule 3; orchestrator 2026-10-21).

## USART-125-line-end-truncated Truncated symbol on line_end
Status: in (v1)
When `line_end` delivers `Truncated { bits_sent, line }` for the character being received, the USART shall complete
that character as uart.md `decode(sent, own format, Some(truncated))` gives: `Char` → data, PE and FE as received
(USART-124-line-start-receive), `Break` → USART-070-break-receive, at the instants it would have had without the truncation.
Cite: [docs/reference/interfaces/uart.md rule 6 ("The receiver completes a truncated character with decode"), "Definition"
(`decode`)]  Src: new (uart.md).

## Receive FIFO

## USART-081-rxfifo-status RXFIFO per-character status
Status: in (v1)
While FIFOEN=1, the USART shall store each received character with its PE, FE and NE status. It shall set RXFNE while
at least one unread character is held, return the oldest on each RDR read (freeing one entry), and clear RXFNE when
none is held.
Cite: [RM0456 r7 §66.5.5 p.2764; §66.5.7 p.2769; §66.8.10 bit 5 p.2833]  SVD: ISR_enabled.RXFNE, RDR  Src: A-085,
B-064, B-065, B-073 agreed.

## USART-082-rxfifo-error-flags FIFO error flags follow RDR
Status: in (v1)
While FIFOEN=1, ISR.PE, FE and NE shall show the status of the character that RDR returns next; they are raised when
that character becomes the head of the RXFIFO (T6).
Cite: [RM0456 r7 §66.5.5 note p.2764; §66.8.10 bits 2:0 notes pp.2833-2834 ("associated with the character in the
USART_RDR"); timing convention item 5]  SVD: ISR.PE/FE/NE  Src: A-086, B-069 agreed; instant decided (T6).

## USART-083-rxfifo-depth RXFIFO depth and RXFF
Status: in (v1)
While FIFOEN=1, the USART shall hold up to 9 unread characters (8 RXFIFO entries plus RDR). It shall set RXFF while 9
are held.
Cite: [RM0456 r7 §66.8.10 bit 24 and bit 26 note p.2829; Table 683 note 3 p.2805; Table 674 p.2758]  SVD: ISR.RXFF
Src: A-087, B-067 agreed.

## USART-084-rxfifo-overrun RXFIFO overrun
Status: in (v1)
While FIFOEN=1 and OVRDIS=0, if a character completes while 9 are held, the USART shall set ORE, keep the held
characters and lose the new one.
Cite: [RM0456 r7 §66.5.7 p.2770; §66.8.10 bit 3 p.2833, bit 26 note p.2829]  SVD: ISR.ORE  Src: A-088, B-068 agreed.

## USART-085-rxft-flag RXFT threshold flag
Status: in (v1)
While FIFOEN=1, ISR.RXFT shall be 1 while the number of unread characters is at least the CR3.RXFTCFG threshold. The
thresholds are 000→1, 001→2, 010→4, 011→6, 100→7 and 101→8.
Cite: [RM0456 r7 §66.5.5 p.2764; §66.8.4 bits 27:25 p.2818; §66.8.10 bit 26 p.2829; Table 674 p.2758]  SVD:
CR3.RXFTCFG, ISR.RXFT  Src: A-089, B-066 agreed.
Codes 110 and 111 of CR3.RXFTCFG are reserved ("must not be used", behavior not given): the USART shall treat them as
101 and emit a trace warning when it is enabled with FIFOEN=1. Cite: [RM0456 r7 §66.8.4 p.2818] HW-CHECK.

## Interrupt line

## USART-086-interrupt-level Interrupt line level
Status: in (v1)
The USART shall drive its interrupt line high while at least one of these pairs is true, and low otherwise (level),
in the same instant as the flag or enable change (T7):
TXE/TXFNF∧TXEIE/TXFNFIE, TXFE∧TXFEIE, TXFT∧TXFTIE, TC∧TCIE, TCBGT∧TCBGTIE, CTSIF∧CTSIE, RXNE/RXFNE∧RXNEIE/RXFNEIE,
ORE∧RXNEIE/RXFNEIE, RXFF∧RXFFIE, RXFT∧RXFTIE, IDLE∧IDLEIE, PE∧PEIE, LBDF∧LBDIE, (FE∨NE∨ORE∨UDR)∧EIE, CMF∧CMIE,
RTOF∧RTOIE, EOBF∧EOBIE. FE or NE with EIE=0 shall not raise the line by themselves.
Cite: [RM0456 r7 §66.7 Table 683 pp.2804-2805; CR1 enables pp.2806-2808; CR2.LBDIE p.2816; CR3 TXFTIE/RXFTIE/TCBGTIE
p.2818, CTSIE p.2819, EIE p.2821; ISR bit 3 p.2833; timing convention item 2]  SVD: CR1/CR2/CR3 *IE, ISR flags
Src: A-095, B-074..B-089 agreed. derived: "level" follows from the per-flag clear methods in Table 683 and HAL clearing
TCIE to end the TC interrupt.

## DMA
All requirements of this section are `v1: in`, with `Level` request outputs
([DMA request acknowledge](../../../../legacy/specs/architecture/external-interfaces.md#dma-request-and-acknowledge)); only the v2
internal DMA interface is postponed.


## USART-087-tx-dma-request TX DMA request
Status: in (v1)
While DMAT=1, the USART shall assert usart_tx_dma while TXE=1 (FIFOEN=0) or TXFNF=1 (FIFOEN=1), except as in USART-116-dmat-clear-erratum.
Cite: [RM0456 r7 §66.5.20 p.2797; Fig.829 note p.2798; ES0499 r12 §2.21.2 p.33]  SVD: CR3.DMAT  Src: B-090 vs A-100,
resolved for B (R4): A's extra TE=1 term is not in the source; erratum clause errata.md edit 1. Under the HAL
workaround (`USART_DMAREQUESTS_SW_WA`) DMAT stays 1 after a transfer, so the request stays asserted while TXE=1 with
no channel serving it; the model must not drop it on its own.

## USART-088-rx-dma-request RX DMA request
Status: in (v1)
While DMAR=1, the USART shall assert usart_rx_dma while RXNE=1 (FIFOEN=0) or RXFNE=1 (FIFOEN=1), except as in
USART-090-ddre-1-errors and USART-091-ddre-0-errors.
Cite: [RM0456 r7 §66.5.20 p.2798; Fig.830 note p.2799]  SVD: CR3.DMAR  Src: A-101, B-091 agreed. Note (errata.md
edit 3): DMAR may stay 1 between transfers (HAL with USART_DMAREQUESTS_SW_WA); ES0499 r12 has no RX counterpart of
2.21.2.

## USART-089-dma-access-flags DMA access updates flags
Status: in (v1)
When the DMA writes TDR or reads RDR, the USART shall update TXE/TXFNF, TC and RXNE/RXFNE as for a CPU access. The
request shall drop when its flag clears.
Cite: [RM0456 r7 Fig.829 p.2798; Fig.830 p.2799; §66.5.7 p.2769]  SVD: TDR, RDR  Src: A-102, B-092 agreed.

## USART-090-ddre-1-errors Receive errors with DDRE 1
Status: in (v1)
While DMAR=1 and DDRE=1, if a received character has PE, FE or NE, the USART shall set the error flag and RXNE/RXFNE,
and mask usart_rx_dma until the error flag is cleared.
Cite: [RM0456 r7 §66.8.4 bit 13 p.2819]  SVD: CR3.DDRE  Src: A-103, B-095 agreed.

## USART-091-ddre-0-errors Receive errors with DDRE 0
Status: in (v1); Conflicts: C3; Notes: decided
While DMAR=1 and DDRE=0, if a received character has PE, FE or NE, the USART shall set the error flag, keep RXNE at 0
and drop the character (no DMA request for it); the next correct character is transferred normally. This holds
outside smartcard mode too.
Cite: [RM0456 r7 §66.8.4 bit 13 p.2819 ("The corresponding error flag is set but RXNE is kept 0 preventing from overrun
... the erroneous data is not transferred (no DMA request), but next correct received data is transferred. (used for
smartcard mode)")]  SVD: CR3.DDRE  Src: B-094 (reading a) vs A OPEN-11; CONFLICT-USART-03 decided for (a). FIFO mode
(FIFOEN=1): the same, the character is not stored in the RXFIFO and RXFNE is unchanged ("the erroneous data is not
transferred", orchestrator 2026-10-21); hardware capture listed in conflicts.md.

## USART-116-dmat-clear-erratum DMAT clear erratum
Status: in (v1); Notes: erratum 2.21.2 (errata.md edit 2)
If DMAT is cleared while UE=1 after having been 1 since UE was last set, the USART shall keep usart_tx_dma deasserted,
even when DMAT is set again, until CR1.UE is cleared (or a reset). The next UE=1 period starts with normal DMA
requests. The lock-out shall emit a trace warning when it engages. Switch `errata.usart_2_21_2`, default on; off = the
RM behavior (USART-087-tx-dma-request without exception).
Cite: [ES0499 r12 §2.21.2 p.33; RM0456 r7 §66.8.1 bit 0 note p.2809 (DMA requests are reset by UE=0);
specs/architecture/peripheral-model.md "Silicon errata"]  Src: new (erratum). Trigger details beyond the erratum text use
the minimal reading (a 1→0→1 DMAT sequence is enough; TE not required; clearing TE does not re-arm): OPEN-E1.

## Flow control and RS485
All requirements of this section are `v1: stub`, per R8, confirmed by P17.


## USART-092-rts-flow-control RTS flow control
Status: stub (v1)
While RTSE=1, the USART shall drive RTS low while it can accept a character and high while RDR is full (FIFOEN=1:
while the RXFIFO is full). The RTS change is at the RXNE instant (T8). On the line interface "low" is `line_rts` = `Ready(true)`
(uart.md rule 5: logical "ready"); while RTSE=0 `line_rts` is true.
Cite: [RM0456 r7 §66.5.21 p.2800; §66.8.4 bit 8 p.2820; docs/reference/interfaces/uart.md rule 5]  SVD: CR3.RTSE  Src: A-110,
B-117 agreed.

## USART-093-cts-flow-control CTS flow control
Status: stub (v1)
While CTSE=1, the transmitter shall start a new frame only while CTS is low (`line_cts` = `Ready(true)`). A frame already
started shall complete.
Cite: [RM0456 r7 §66.5.21 p.2800; §66.8.4 bit 9 p.2820; docs/reference/interfaces/uart.md rule 5]  SVD: CR3.CTSE  Src: A-111,
B-118 agreed.

## USART-094-cts-flags CTS and CTSIF flags
Status: stub (v1)
ISR.CTS shall always read the inverse of the CTS input. While CTSE=1, the USART shall set CTSIF on each CTS toggle.
Cite: [RM0456 r7 §66.8.10 bits 10:9 pp.2831-2832; §66.5.21 p.2800]  SVD: ISR.CTS, CTSIF  Src: A-112, B-119 agreed.

## USART-095-driver-enable Driver enable
Status: stub (v1)
While DEM=1, the USART shall assert DE on the RTS pin (active level per DEP) DEAT sample times before the start bit,
and deassert it DEDT sample times after the end of the last stop bit.
Cite: [RM0456 r7 §66.5.21 p.2801; §66.8.1 bits 25:16 p.2807; §66.8.4 bits 15:14 p.2819]  SVD: CR1.DEAT, DEDT,
CR3.DEM, DEP  Src: A-113, B-120 agreed. DE is a pin signal (uart.md "Not included").

## Lower-detail features
All requirements of this section are `v1: stub`.


## USART-096-mute-mode-entry Mute mode entry
Status: stub (v1)
When RQR.MMRQ is written 1 while MME=1, the USART shall enter mute mode and set RWU, unless (WAKE=0) the idle frame has
already elapsed.
Cite: [RM0456 r7 §66.5.11 pp.2779-2780; §66.8.10 bit 19 p.2830]  SVD: CR1.MME, RQR.MMRQ, ISR.RWU  Src: A-120, B-101
agreed. §66.8.9 p.2828 says MMRQ "resets the RWU flag"; resolved in R2.

## USART-097-mute-no-flags Mute suppresses flags
Status: stub (v1)
While RWU=1, the USART shall set no reception status flag (IDLE included) and raise no receive interrupt.
Cite: [RM0456 r7 §66.5.11 p.2779; §66.8.10 bit 4 note p.2833]  SVD: ISR.RWU  Src: A-120, B-102 agreed.

## USART-098-idle-wakeup Idle line wakeup
Status: stub (v1)
While MME=1, WAKE=0 and RWU=1, when an idle frame is detected, the USART shall clear RWU without setting IDLE.
Cite: [RM0456 r7 §66.5.11 p.2779]  SVD: CR1.WAKE  Src: A-121, B-103 agreed.

## USART-099-address-wakeup Address mark wakeup
Status: stub (v1)
While MME=1 and WAKE=1, an address character (MSB=1) not matching ADD shall set RWU without setting RXNE/RXFNE. A
matching one shall clear RWU and set RXNE/RXFNE. The match uses 4 or 7 bits per ADDM7, or 6 or 8 bits (ADD[5:0],
ADD[7:0]) in 7-bit and 9-bit data modes.
Cite: [RM0456 r7 §66.5.11 p.2780; §66.8.3 bit 4 p.2817]  SVD: CR2.ADD, ADDM7  Src: A-122, B-104 agreed. The 7/9-bit
clause is new (missed by both).

## USART-100-lin-break-detect LIN break detection
Status: stub (v1)
While LINEN=1 and RE=1, when 10 (LBDL=0) or 11 (LBDL=1) consecutive 0 bits are followed by a delimiter, the USART
shall set LBDF.
Cite: [RM0456 r7 §66.5.14 p.2783]  SVD: CR2.LINEN, LBDL, ISR.LBDF  Src: A-123, B-109 agreed.

## USART-101-sync-clock Synchronous clock output
Status: stub (v1)
While CLKEN=1 (USART1/2/3), the USART shall output a clock on CK during data bits only, with the last-bit pulse per
LBCL and polarity/phase per CPOL/CPHA, and shall sample RX on CK edges.
Cite: [RM0456 r7 §66.5.15 pp.2785-2787; Table 673 p.2757]  SVD: CR2.CLKEN, CPOL, CPHA, LBCL  Src: A-124, B-114 agreed.
Synchronous mode is not part of uart.md ("Not included": with SPI).

## USART-102-spi-slave SPI slave mode
Status: stub (v1)
While SLVEN=1 (USART1/2/3), the USART shall act as SPI slave clocked by CK, selected by NSS unless DIS_NSS=1. It
shall set UDR when the first clock pulse of a frame arrives while TDR is empty.
Cite: [RM0456 r7 §66.5.15 pp.2787-2789; §66.8.10 bit 13 p.2831]  SVD: CR2.SLVEN, DIS_NSS, ISR_disabled.UDR
Src: B-115 one-sided.

## USART-103-half-duplex Half-duplex mode
Status: stub (v1)
While HDSEL=1, the USART shall connect TX and RX internally, not use the RX pin, and release TX when not transmitting.
Cite: [RM0456 r7 §66.5.16 p.2789]  SVD: CR3.HDSEL  Src: A-125, B-116 agreed. Single-wire half duplex is a
hub/adapter matter in uart.md ("Not included").

## USART-104-smartcard-mode Smartcard mode
Status: stub (v1)
While SCEN=1 (USART1/2/3), the USART shall run the ISO 7816-3 protocol: NACK on parity error when NACK=1, SCARCNT
retries, guard time GT before TC, TCBGT at frame end without NACK, and CK = ker_pres / (2·PSC[4:0]).
Cite: [RM0456 r7 §66.5.18 pp.2790-2794; §66.8.7 pp.2825-2826; Table 673 p.2757]  SVD: CR3.SCEN, NACK, SCARCNT, GTPR
Src: A-126, B-110 agreed.
Promoted sub-rule (A-usart-debt 2): while SCEN=1 (USART1..3), the USART shall set TCBGT with TC at the end of a
correctly transmitted frame when no data waits (no NACK source in v1); a frame cut by a kernel clock change sets TC
only; a TDR write or ICR.TCBGTCF clears TCBGT. Guard time before TC, NACK and retries stay stub; a trace warning is
emitted when UE is set with SCEN=1. Cite: [RM0456 r7 §66.5.18 p.2791; §66.8.10 bit 25 p.2829] HW-CHECK (cut frame).

## USART-105-smartcard-te Smartcard TE start
Status: stub (v1)
While SCEN=1, setting TE shall send no idle frame and shall start the first transmission after a 1-bit delay.
Cite: [RM0456 r7 §66.8.1 bit 3 note p.2809; §66.5.18 p.2791]  SVD: CR1.TE  Src: B-112 one-sided (A has only the
idle-frame exception).

## USART-106-irda-mode IrDA mode
Status: stub (v1)
While IREN=1, the USART shall send each 0 bit as a high pulse of 3/16 Tbit (IRLP=0) or of 3 IrDA low-power periods
(IRLP=1, period PSC/ker_pres), and shall decode low RX pulses, rejecting pulses shorter than one PSC period.
Cite: [RM0456 r7 §66.5.19 pp.2794-2796]  SVD: CR3.IREN, IRLP, GTPR.PSC  Src: A-127, B-113 agreed.

## USART-107-over8-forced OVER8 forced to 0
Status: stub (v1)
While SCEN=1, IREN=1 or LINEN=1, the USART shall force OVER8 to 0.
Cite: [RM0456 r7 §66.5.7 note p.2772]  SVD: CR1.OVER8  Src: new (missed by both).

## USART-108-auto-baud Auto baud rate
Status: stub (v1)
While ABREN=1, the USART shall measure the first received character per ABRMOD (00 start bit, 01 falling edge to
falling edge, 10 0x7F frame, 11 0x55 frame), write BRR, and set ABRF with RXNE/RXFNE.
Cite: [RM0456 r7 §66.5.10 pp.2777-2778; §66.8.3 bits 22:20 p.2814; §66.8.10 bit 15 p.2830]  SVD: CR2.ABREN, ABRMOD
Src: A-128, B-105 agreed. Erratum 2.21.6 (clearing ABREN) excluded (errata.md).

## USART-109-auto-baud-error Auto baud rate failure
Status: stub (v1)
If the auto baud rate measurement fails (out of range or character comparison failed), the USART shall set ABRE,
ABRF, FE and RXNE/RXFNE.
Cite: [RM0456 r7 §66.5.10 p.2778; §66.8.10 bits 15:14 pp.2830-2831]  SVD: ISR.ABRE  Src: A-128, B-106 agreed.

## USART-110-abrrq-restart ABRRQ restarts measurement
Status: stub (v1)
When RQR.ABRRQ is written 1, the USART shall clear ABRF and ABRE and measure again on the next frame.
Cite: [RM0456 r7 §66.8.9 bit 0 p.2828]  SVD: RQR.ABRRQ  Src: A-128, B-107 agreed.

## USART-111-block-end End of block flag
Status: stub (v1)
The USART shall count received characters from the start of a block and set EOBF when the count reaches BLEN + 4
(USART1/2/3). Outside smartcard mode, the count shall reset when RE=0 or when EOBCF is written 1.
Cite: [RM0456 r7 §66.8.8 bits 31:24 p.2827; §66.8.10 bit 12 p.2831]  SVD: RTOR.BLEN, ISR.EOBF  Src: B-099 one-sided
(B's "while RTOEN=1" dropped: not in the source).

## USART-112-autocr-trigger AUTOCR trigger
Status: stub (v1)
While AUTOCR.TRIGEN=1, when the selected usart_trg[TRIGSEL] edge (TRIGPOL) occurs, the USART shall set TE, send TDN
data, then clear TE and set TC. usart_trg11 is driven by the RTC wakeup-timer interrupt, not rtc_wut_trg (erratum
2.2.4; cross-reference for the RTC/interconnect spec).
Cite: [RM0456 r7 §66.5.22 p.2802; §66.8.16 pp.2842-2843; Table 677 p.2761; ES0499 r12 §2.2.4 p.8]  SVD: AUTOCR.*
Src: A-129, B-121 agreed; erratum clause errata.md edit 6.

## USART-113-autocr-tdn-tc AUTOCR TDN and TC
Status: stub (v1)
While AUTOCR.TDN≠0, the USART shall set TC as follows: when TDN equals the number of data in the TXFIFO, once the
TXFIFO is empty and TDN is reached; when TDN is greater, not until the TXFIFO has been filled up to TDN; when TDN is
less, once TDN is reached even if the TXFIFO is not empty.
Cite: [RM0456 r7 §66.8.10 bit 6 p.2832]  SVD: AUTOCR.TDN  Src: B-122 one-sided (B's "per the TDN rules" made
explicit).

## USART-114-stop-mode-wakeup Stop mode wakeup
Status: stub (v1)
While UESM=1, the USART shall request its kernel clock in Stop mode and wake the device on the events marked
"Exit from Stop: Yes" in Table 683 when their interrupt is enabled. CMF∧CMIE shall not wake the device from Stop mode
in autonomous mode while FIFOEN=0 (erratum 2.21.3).
Cite: [RM0456 r7 §66.8.1 bit 1 p.2809; Table 682 p.2803; Table 683 pp.2804-2805; ES0499 r12 §2.21.3 p.33]  SVD:
CR1.UESM  Src: B-123 one-sided (B's "all enabled interrupt events" narrowed to the Table 683 column: CTSIF, TCBGT,
IDLE, LBDF, RTOF, EOBF and UDR do not wake the device); erratum clause errata.md edit 5. Pending DS13086 for tWUUSART.

## USART-115-ne-fe-modes NE and FE in special modes
Status: stub (v1)
In SPI slave and IrDA modes the USART shall not set NE. In SPI slave mode it shall not set FE.
Cite: [RM0456 r7 §66.5.7 notes p.2772, p.2773]  SVD: ISR.NE, FE  Src: new (missed by both).

## Reset and access size

## USART-117-reset-input Reset input restores registers
Status: in (v1)
When the reset input is asserted, the USART shall return every register to its reset value (USART-006-reset-values..USART-008-isr-reset-uart) and drop
all transfer state (TDR/TXFIFO data, RXFIFO, shift registers, idle-frame, break and timeout state); if a character or
a break is in flight on `line_drive`, it shall emit `BusDrive::Abort` in that instant (USART-123-line-drive-cut). The reset reaction
replaces the whole model state (`*self = Self::new(..)`).
Cite: [RM0456 r7 §11.8.27 p.551 (APB2RSTR.USART1RST "Reset the USART1"); §11.3.2 p.484 (system reset);
specs/architecture/builder-and-ports.md "Power and reset"; docs/reference/interfaces/uart.md rule 6]  Src: new (model API; the
pilot tests used the RCC reset bit). v1 wiring: system reset; RCC `usart1_rst` at promotion of RCC-077-rstr-assert.

## USART-118-sub-word-access Sub-word access
Status: in (v1); Notes: decided (P8); Test: `usart_118_subword`, deferred (`tests/usart/DEFERRED.md`); revised in
[decisions](decisions.md#a-sub-word-access-without-a-warning-2026-11-16)
When software makes an 8- or 16-bit access to the USART, the USART shall take it as a 32-bit access, without a bus
error and without a trace warning: a write carries the written byte or half-word duplicated into all lanes (the
register then takes that 32-bit value under its writable mask), a read is a full 32-bit read with all its side effects
(an RDR read of any lane pops), and the bus returns the addressed lanes. This is the AHB-to-APB bridge's middleware
`ApbBridge` in front of the APB bus of the USART; the model sees only 32-bit accesses. Its model test
`usart_118_subword` puts the same middleware in front of the USART in its harness; it is planned and not written
yet (`tests/usart/DEFERRED.md`).
Cite: [RM0456 r7 §2.1.12 p.133 ("When an 8- or 16-bit access is performed on an APB register, the access is
transformed into a 32-bit access: the bridge duplicates the 8- or 16-bit data to feed the 32-bit vector"); Table 6
p.148 (USART1 on APB2; USART2, USART3, UART4, UART5 on APB1); §66.8 p.2806 ("The peripheral registers have
to be accessed by words (32 bits)", no consequence stated);
[machine description](../../../../legacy/specs/architecture/machine-description.md#access-path)]  Src: decided (P8 as
revised).

## Kernel clock change or stop mid-character
Requirements USART-127-clock-change-tx-char..USART-143-partner-truncated (v1.1). Model behavior where the RM is
silent: decided by the human ([decisions.md](decisions.md#kernel-clock-change-mid-character), G1 (b)). A character in flight (TX or RX) when the USART kernel clock changes or stops
ends as a corrupted symbol; the USART continues on the new clock from the next character; a stopped clock leaves the
character incomplete and it ends as corrupted when the clock resumes (or at reset). Evidence that the hardware
behavior is unspecified: [decisions.md](decisions.md#kernel-clock-change-mid-character). This section adds requirements only; USART-123-line-drive-cut and USART-126-kc-time-base stay as they are.
Terms. `change` = `kernel_clock` goes from one frequency to another without an off phase; `stop` = on -> off;
`resume` = off -> on; a delivery of the state the line already has is none of these (USART-142-clock-unchanged).
Each takes effect at the end of the instant t_c in which the producer delivers it
([timelines](../../../../legacy/specs/architecture/timelines.md#details-and-edge-cases), "Details and edge cases": an access
at exactly t_c still sees the old state, one at t_c + 1 ps the new). The USART takes the change at t_c + 1 ps, in its
reaction to the root-sampled `kernel_clock` ([Input sampling](#input-sampling)): the `Abort` and each other effect
that the requirements below place in t_c (the end of a cut frame or reception, TC, RXNE, FE, BUSY) happen in that
reaction, at t_c + 1 ps. A guest access at t_c + 1 ps comes before the reaction; a model test reads after its run
through t_c + 1 ps, which ends that instant. Whether a character is in flight is judged in the reaction; for a change
on a kc edge, as in the tests, that is the same as at t_c. An instant counted in new kc from t_c
(USART-132-cut-frame-data-waits, USART-133-transmitter-free-after-cut, USART-136-clock-resume-tx) doesn't move. A transmitted character is `in flight` for t_S <= t_c < E, E = t_S +
duration (uart.md `Symbol::duration`; for a break the low part only, USART-122-line-drive-break); a received symbol is
in flight from its start edge t_r (USART-124-line-start-receive: its `line_start` delivery comes ½ bit later), if
`kernel_clock` runs at t_r (USART-141-clock-off-rx), up to, but excluding, its RXNE instant D (USART-065-rdr-load,
USART-076-busy-flag). "New kc" = one cycle of the new kernel clock divided per USART-021-kernel-prescaler (tests use
PRESC = 0).

## USART-127-clock-change-tx-char Clock change during TX character
Status: in (v1)
When `kernel_clock` changes in t_c while a data character is in flight on `line_drive` (t_S <= t_c < E), the USART
shall emit `BusDrive::Abort` in t_c.
Cite: [human decision 2026-10-26, A-clock-runtime-check G1 (b); docs/reference/interfaces/uart.md rule 6 (Abort cuts the
character; the partner gets `end`) and rule 7; builder-and-ports.md "Clocks" 5; RM0456 r7 §66.5.3 p.2762 (silent on a
change)]  SVD: none  Timing: end of t_c  Src: new. The defect specified away: the bit time is fixed at t_S while the
timers rescale (tx.rs), so the next `Start` can fall inside the old character (rule 7) and is dropped.

## USART-128-clock-change-tx-break Clock change during TX break
Status: in (v1)
When `kernel_clock` changes in t_c while a break is in flight on `line_drive` (its low part, t_B <= t_c < t_B + bits
bit times), the USART shall emit `BusDrive::Abort` in t_c.
Cite: [as USART-127-clock-change-tx-char; USART-122-line-drive-break]  SVD: none  Timing: end of t_c  Src: new.

## USART-129-clock-change-at-end Clock change at character end
Status: in (v1)
If `kernel_clock` changes in t_c = E, the end instant of a character (t_c >= E), then the USART shall treat that
character as complete: it shall emit no `Abort`, and TC (USART-047-tc-set) rises in t_c as without the change.
Cite: [human decision 2026-10-26 (G1 (b): only a character in flight is corrupted); builder-and-ports.md "Clocks" 5
("a timer due exactly at the change instant fires with its old expiry")]  SVD: ISR.TC  Timing: t_c = E  Src: new.
Boundary: a change one kc before E cuts the character (USART-127-clock-change-tx-char).

## USART-130-back-to-back-clock Clock change at back-to-back start
Status: in (v1)
When a back-to-back character starts in the change instant itself (t_S = t_c), the USART shall cut it like any
character in flight (USART-127-clock-change-tx-char): its `Start` is emitted in t_c on the old clock and its `Abort` at
t_c + 1 ps, the USART's reaction to the change; the data written for it is consumed. The `Abort` falls before the
start-bit middle, so on a line that is High there (idle, no routed pin) the partner sees nothing (planned uart.md
rule 3: an abort in a later instant than the start and before the start-bit middle).
Cite: [timelines.md "Details and edge cases" (clock change) and "One source per clock" and builder-and-ports.md "Clocks" 5 (a signal delivered in t takes effect at the end
of t, so the `Start` of t_c runs on the old clock and is in flight at the end of t_c); spec/README.md "Input
sampling" (a clock input with a reaction: the reaction 1 ps after the change); specs/planned/interfaces/uart.md
"Rules" 3]  SVD: none
Timing: t_S = t_c  Src: new, decided (human 2026-10-29, decisions.md O3: strict reading of rule 1).

## USART-131-cut-frame-no-data Cut frame without waiting data
Status: in (v1)
When USART-127-clock-change-tx-char cuts a data frame and no data waits (TDR empty, TXFIFO empty), the USART shall end the frame in t_c:
TC rises in t_c, as at the normal end of a frame containing data (USART-047-tc-set). A break cut by USART-128-clock-change-tx-break leaves TC
unchanged, as at the normal end of a break (corrected, human 2026-10-29: TC is set only for a frame containing data).
Cite: [human decision 2026-10-26; RM0456 r7 §66.8.10 bit 6 p.2830 (TC at the end of a frame, via USART-047-tc-set)]
SVD: ISR.TC  Timing: end of t_c  Src: new.

## USART-132-cut-frame-data-waits Cut frame with waiting data
Status: in (v1)
When USART-127-clock-change-tx-char cuts a frame and data waits (TDR holds a value with FIFOEN=0, or the TXFIFO is not empty), the USART
shall emit the next `Start` at t_c + 1 new kc (T1), with `format.bit_time` = the exact Tbit new-kc periods of the new
clock (USART-126-kc-time-base), and the frame shall last F·Tbit new-kc periods (TC after it as USART-047-tc-set). It shall not emit
that `Start` inside the cut character (uart.md rule 7).
Cite: [human decision 2026-10-26 (continues on the new clock from the next character); timing convention item 1b / T1;
builder-and-ports.md "Clocks" 5, 6 (new epoch at t_c); uart.md rule 7]  SVD: none  Timing: t_c + 1 new kc  Src: new.

## USART-133-transmitter-free-after-cut Transmitter free after cut
Status: in (v1)
After a cut (USART-127-clock-change-tx-char, USART-128-clock-change-tx-break, USART-131-cut-frame-no-data) the transmitter shall be free from t_c: a TDR write at t_w >= t_c shall start the
frame at t_w + 1 new kc (USART-045-tdr-to-shifter), on the new clock.
Cite: [human decision 2026-10-26; USART-045-tdr-to-shifter]  SVD: TDR  Timing: t_w + 1 new kc  Src: new.

## USART-134-clock-stop-tx Clock stop during TX
Status: in (v1)
When `kernel_clock` stops in t_o while a data character or a break is in flight on `line_drive`, the USART shall
emit `BusDrive::Abort` in t_o.
Cite: [human decision 2026-10-26 (a stopped clock leaves the character incomplete); uart.md rule 6 (the line carries a
cut character, never a stalled one); RM0456 r7 §66.5.3 p.2762 (silent)]  SVD: none  Timing: end of t_o  Src: new.
Decided (human 2026-10-29, decisions.md O1): the line is cut at the stop; the USART's own frame ends in USART-135-cut-frame-incomplete.

## USART-135-cut-frame-incomplete Cut frame stays incomplete
Status: in (v1)
While `kernel_clock` is off after USART-134-clock-stop-tx, the cut frame shall stay incomplete (TC stays 0, no `Start`; USART-126-kc-time-base).
When the clock resumes in t_u, the USART shall end the frame in t_u: TC rises for a data frame (no data waiting, as USART-131-cut-frame-no-data; not for a break), and no
further `Abort` is emitted.
Cite: [human decision 2026-10-26 ("ended as corrupted when the clock resumes"); USART-126-kc-time-base; USART-123-line-drive-cut (no `Abort`
when nothing is in flight)]  SVD: ISR.TC  Timing: end of t_u  Src: new.

## USART-136-clock-resume-tx Clock resume sends next frame
Status: in (v1)
When the clock resumes in t_u and data waits (USART-135-cut-frame-incomplete), the USART shall emit the next `Start` at t_u + 1 kc of the
resumed clock (the first cycle after switch-on is one period after it, builder-and-ports.md "Clocks" 6), with
`format.bit_time` of the resumed clock.
Cite: [human decision 2026-10-26; builder-and-ports.md "Clocks" 5, 6; USART-126-kc-time-base (existing test: the first `Start` after
switch-on is one period later)]  SVD: none  Timing: t_u + 1 kc  Src: new.

## USART-137-reset-while-cut Reset while frame cut
Status: in (v1)
If reset is asserted while the kernel clock is off and a frame was cut by USART-134-clock-stop-tx, then the USART shall emit no
further `Abort` (nothing is in flight, USART-123-line-drive-cut), return to the reset state (USART-117-reset-input) and send nothing when the
clock resumes.
Cite: [human decision 2026-10-26 ("ended ... at reset"); USART-117-reset-input, USART-123-line-drive-cut]  SVD: all  Timing: reset instant
Src: new.

## USART-138-clock-change-rx Clock change during reception
Status: in (v1)
When `kernel_clock` changes in t_c while a symbol (character or break) is in flight on the receiver, the USART shall
end the reception in t_c as a corrupted character: FE set and RXNE/RXFNE set (the character is stored like a
framing-error character, USART-068-framing-error, including the DMA drop of USART-091-ddre-0-errors), BUSY cleared (USART-076-busy-flag). The data value
and PE of that character are not specified. If `kernel_clock` changes in t_c at or after a symbol's start edge t_r
and before its `line_start` delivery (t_r <= t_c < t_r + ½ bit, USART-124-line-start-receive), then the USART shall
end that reception in the delivery instant in the same way, without setting BUSY.
Cite: [human decision 2026-10-26; RM0456 r7 §66.5.7 "Framing error" p.2773 (FE, RXNE, data stored; USART-068-framing-error);
RM0456 r7 §66.5.7 Fig. 813 p.2768 (the receiver detects the start bit from the falling edge, sampling inside the
start bit: the symbol is in flight from its start edge)] HW-CHECK (a change inside the start bit;
[decisions](decisions.md#later-behavior-questions))
SVD: ISR.FE, ISR.RXNE, ISR.BUSY  Timing: end of t_c; the delivery instant for a change before it  Src: new.

## USART-139-clock-change-after-rxne Clock change after RXNE
Status: in (v1)
If `kernel_clock` changes in t_c = D, the RXNE instant of the symbol, or later, then the USART shall keep the character
as received (FE not set by the change, data intact).
Cite: [human decision 2026-10-26; builder-and-ports.md "Clocks" 5; USART-065-rdr-load]  SVD: ISR.FE  Timing: t_c >= D
Src: new. Boundary: a change one kc before D corrupts it (USART-138-clock-change-rx).

## USART-140-receiver-free-after-cut Receiver free after cut
Status: in (v1)
After USART-138-clock-change-rx the receiver shall be free from t_c (BUSY=0) and shall receive a symbol delivered by `line_start` at
any later instant on the new clock: the sampling instants of USART-065-rdr-load..USART-076-busy-flag count from its start edge in new-kc
periods. A symbol whose bit time differs from the receiver's is received as `decode` gives (USART-124-line-start-receive).
Cite: [human decision 2026-10-26 (continues on the new clock from the next character); USART-124-line-start-receive, USART-065-rdr-load]
SVD: ISR.RXNE, ISR.BUSY  Timing: new kc grid from t_c  Src: new.

## USART-141-clock-off-rx Clock off during reception
Status: in (v1)
While `kernel_clock` is off with a symbol in flight on the receiver, the reception shall stay unfinished (RXNE, FE
unset, BUSY as at the stop: set only for a start bit validated before it, USART-076-busy-flag; USART-126-kc-time-base).
When the clock resumes in t_u, the USART shall end the reception in t_u as USART-138-clock-change-rx does; a symbol
whose clock stopped and resumed before its `line_start` delivery ends in the delivery instant. If `kernel_clock` is off
at a symbol's start edge t_r (the clock starts for the first time or resumes in t_u >= t_r, before the delivery), then
the USART shall not receive that symbol: it sets no RXNE, FE, or BUSY for it, as for a symbol delivered while the
clock is off. A stop or resume in t_r itself takes effect at the end of t_r: a stop in t_r leaves the symbol in flight,
and a resume in t_r leaves it unseen. Limit: the USART judges the clock's state at t_r from its last stop and its last
resume only. If `kernel_clock` both stops and resumes in t_r up to the delivery instant, then the USART shall take that
last stop and that last resume as the only ones since t_r: the clock ran at t_r if the last stop is the earlier of the
two, and was off if the last resume is; with three or more stops and resumes in that window, this can differ from the
clock's real state at t_r. If `kernel_clock` both stops and resumes in t_r up to the delivery instant, then the USART
shall report a model warning at the delivery, also for exactly one stop and one resume there, because the two stamps
cannot tell them from three or more.
Cite: [human decision 2026-10-26 ("ended as corrupted when the clock resumes"); USART-126-kc-time-base; RM0456 r7
§66.5.7 Fig. 813 and note p.2768 (the start bit is detected from the sampled sequence 1 1 1 0, a falling edge after
idle samples; an incomplete sequence returns the receiver to idle with no flag set); §66.5.3 p.2762 (usart_ker_ck is
the USART clock source); the limit: RM0456 says nothing of a clock that stops and resumes inside a start bit, and an
exact state at t_r needs an unbounded history of stops and resumes, which clock delivery must not allocate
(specs/architecture/coding-guidelines.md "Runtime hygiene")] HW-CHECK (a stop or resume inside the first half bit;
[decisions](decisions.md#later-behavior-questions))
SVD: ISR.FE, ISR.RXNE, ISR.BUSY  Timing: end of t_u; the delivery instant for a resume before it  Src: new. A reset
while stopped drops the reception without any flag (USART-117-reset-input).

## USART-142-clock-unchanged Unchanged clock delivery
Status: in (v1)
If `kernel_clock` is delivered with the state the line already has (same frequency, or off while off), then the USART
shall not cut or corrupt any character in flight.
Cite: [builder-and-ports.md "Clocks" 5 (a change = frequency change, off, on); human decision 2026-10-26]
SVD: none  Timing: none  Src: new.

## USART-143-partner-truncated Partner of a cut character
Status: in (v1)
The partner of a character cut by USART-127-clock-change-tx-char, USART-134-clock-stop-tx shall get uart.md `end` with `bits_sent` = the bits whose middle is
at or before the abort instant and `line` as the net samples it (rule 6); a partner whose line reads Low then
decodes a framing error. A High line decodes to the sampled data bits followed by 1s and no framing error (decided, human 2026-10-29:
decisions.md O2; no uart.md change).
Cite: [docs/reference/interfaces/uart.md rule 6 and `decode`; human decision 2026-10-26 ("the partner sees a framing error")]
SVD: none  Timing: abort time point of rule 6  Src: new. The model test checks the model's `Abort` instant and applies
`decode` (the net itself is outside the USART model).

## Errata
ES0499 r12; details and reasons are in [errata.md](errata.md).
Silicon revision modeled: rev U (P19a, decided: "Errata: faithful (rev U), per-erratum switches", [decisions.md](decisions.md);
[silicon errata](../../../../legacy/specs/architecture/peripheral-model.md#silicon-errata)). Policy P19 (decided the same way): reflect an erratum when its
trigger and effect are fully specified and deterministic; exclude "may corrupt / may miss" effects (optional trace
warning on the trigger).
| Erratum | Rev. X/W/U | Status |
|---|---|---|
| 2.21.1 Data corruption due to noisy receive line (p.33) | - / A / A | excluded: effect undefined; optional trace warning (format mismatch follows uart.md `decode`, U5) |
| 2.21.2 No DMA requests after setting/clearing DMAT (p.33) | A / A / A | reflected in USART-116-dmat-clear-erratum and USART-087-tx-dma-request (switch `errata.usart_2_21_2`) |
| 2.21.3 Wakeup on character match fails, autonomous mode, FIFO off (p.33) | A / A / A | reflected in USART-114-stop-mode-wakeup (stub) |
| 2.21.4 Wrong data, smartcard 0.5 stop bit (p.33) | A / - / - | excluded: rev X only (rev U modeled); smartcard is stub |
| 2.21.5 SPI slave autonomous CPOL=1 wrong data (p.34) | A / A / A | excluded: output undefined; stubs USART-101-sync-clock, USART-112-autocr-trigger |
| 2.21.6 Corruption on clearing ABREN (p.34) | A / A / A | excluded: effect undefined; stub USART-108-auto-baud |
| 2.21.7 NE set while ONEBIT is set (p.34) | N / N / N | reflected in USART-064-onebit-sampling (switch `errata.usart_2_21_7`) |
| 2.2.4 Triggers on RTC wakeup-timer interrupt (p.8) | A / A / A | reflected in USART-112-autocr-trigger (stub); also for the RTC/interconnect spec |
| 2.2.17 Bootloader with TZEN set, U585QII (p.13) | N / - / - | excluded: ROM bootloader, not the USART; TZEN=0 |
Totals: 7 USART errata, 3 reflected, 4 excluded; cross-cutting 2.2.4 reflected (stub), 2.2.17 excluded; 3 LPUART
errata (§2.22) belong to the LPUART spec.

## HAL and firmware flag sequences
Merged from both planners' `checks.md`; each step maps to a requirement.

| Flow | Steps | Requirements |
|---|---|---|
| HAL_UART_Init + SetConfig + CheckIdleState | UE=0; CR1 M/PCE/PS/TE/RE/OVER8, CR2 STOP, CR3 ONEBIT/RTSE/CTSE, PRESC, BRR (OVER8 packing); clear LINEN/CLKEN/SCEN/HDSEL/IREN; UE=1; poll TEACK, then REACK | 012, 017, 018, 021-023, 027, 028, 042, 043 |
| HAL_UARTEx_EnableFifoMode / Set{Tx,Rx}FifoThreshold | save CR1; UE=0; CR3 thresholds; CR1 = saved \| FIFOEN (UE=1 in the same write) | 012, 013, 057, 085 |
| HAL_UART_Transmit (polling) | [WA: clear DMAT]; loop: poll TXE, write TDR; poll TC | 044-047, 049, 055 |
| HAL_UART_Receive (polling) | [WA: clear DMAR]; poll RXNE; ORE → ICR.ORECF; RTOF → ICR.RTOCF; read RDR & mask | 065, 066, 072, 077, 014, 031 |
| HAL_UART_Transmit_IT | TXEIE (FIFO: TXFTIE); IRQ writes TDR (FIFO: while TXFNF); last: clear TXEIE, set TCIE; IRQ TC → clear TCIE | 086, 044-047, 055, 057 |
| HAL_UART_Receive_IT + IRQHandler | EIE, PEIE, RXNEIE (FIFO: RXFTIE); error flags cleared via ICR; RX, IDLE, TX, TC, TXFE, RXFF handled | 086, 014, 068, 071, 063, 072, 066, 081, 082, 085 |
| HAL_UART_Transmit_DMA | with `USART_DMAREQUESTS_SW_WA` (stm32u585xx.h): ICR.TCCF before the DMA channel starts; DMAT=1; DMA writes TDR; TCIE at DMA end; DMAT not cleared at DMA end; IRQ TC | 049, 087, 089, 047, 086, 116 |
| HAL_UART_Receive_DMA | PEIE, EIE, DMAR; DMA reads RDR; DMAR not cleared at DMA end (workaround); error IRQ aborts | 088, 089, 086, 090, 091 |
| HAL_UARTEx_ReceiveToIdle_* | ICR.IDLECF; IDLEIE; IRQ IDLE → IDLECF | 074, 075, 086, 014 |
| LL/HAL break, flush | RQR.SBKRQ, poll SBKF=0; RQR.RXFRQ/TXFRQ | 050-052, 067, 058 |
| Embassy configure / set_baudrate | UE=0; BRR/PRESC/CR2/CR3; one CR1 write with UE=1, M, PCE, OVER8, FIFOEN | 013, 054 |
| Embassy clear_interrupt_flags | ICR = ISR value (reserved ICR bits written) | 014, 056 (P13) |
| Zephyr uart_stm32_init | BRR/CR1, spin on TEACK and REACK | 042, 043 |
Result: every step is covered. Note on HAL ORE handling: HAL treats ORE as reportable when RXFTIE=1. That is software
only; the line follows USART-086-interrupt-level. With convention item 1a, a TDR write followed at once by a TXE poll sees TXE=0
(USART-044-tdr-write-clears-txe acts in the write instant), so HAL polling never overwrites TDR.

## SVD and stm32-data cross-check
Both planners agreed; the reconciler re-dumped the SVD and spot-checked stm32-data.

- Bases, IRQs, offsets, field positions, access and reset values in the SVD match the RM. Exceptions: (1) ISR_enabled
  has no UDR (bit 13), but ISR_disabled and the RM have it, and it is one register, so UDR is present. (2)
  ISR_disabled reset 0x000000C0 vs the RM's 0x0280_00C0: RM + ISR_enabled decide (USART-007-isr-reset-usart). (3) UART4/5 derive the
  full USART1 layout: USART-008-isr-reset-uart (C1), USART-009-uart-no-sync-modes (P3). (4) AUTOCR.TECLREN (bit 31) exists only in the SVD: USART-006-reset-values
  (P15). (5) The SVD names the FIFO-off bits TXFNF/RXFNE/TXFNFIE/RXFNEIE (names only).
- stm32-data usart_v4 (b99bf17): AUTOCR, CR2.DIS_NSS, CR3.TCBGTIE, ISR.TCBGT, ISR.UDR and ICR.TXFECF/TCBGTCF/UDRCF are
  missing. It adds CR3.WUS/WUFIE and ISR/ICR.WUF, which are reserved in RM0456 for U5 (confirmed by grep). The SVD
  is used for the layout. Firmware built on stm32-data may write those reserved bits (USART-004-register-offsets, P2).
- Coverage: every register is touched. Fields not covered by a behavior requirement: none. All fields are at least
  stored (USART-004-register-offsets) and the stubs cover the rest.
- The generated register list ([`src/regs/usart_v4.rs`](../../../../legacy/crates/sim-periph-stm32/src/regs/usart_v4.rs): the instance enum, the field
  enums, and `usart_v4_regs!`) carries the layout of the `#[model]` USART. Its tests drive the model through the bus,
  in [`tests/usart/layout.rs`](../../../../legacy/crates/sim-periph-stm32/tests/usart/layout.rs): C1 `usart_008_isr_reset_basic`; P3
  `usart_009_basic_no_sync`, `usart_009_basic_no_smartcard`, and `usart_009_basic_reserved_masks`; P7
  `usart_005_ro_wo`; P15 `usart_006_reset_values` and `usart_006_teclren`.

## Resolution log
Conflicts decided with evidence.

- R1 TXFT condition (USART-057-txft-flag). The RM says "greater than" (p.2764, p.2829) and "reaches" (TXFTCFG p.2818). Decided by:
  Table 683 note 2 p.2805 says a TDR write clears TXFT only if the free count drops below TXFTCFG, so TXFT stays set
  while free >= threshold. Also, code 101 = "TXFIFO empty" (8 free) could never be met under "greater than 8".
  Both planners chose ">="; this is the RM's internal inconsistency, not a disagreement between them.
- R2 MMRQ and RWU (USART-096-mute-mode-entry). §66.8.9 p.2828 says "resets the RWU flag". §66.5.11 p.2779 and ISR.RWU p.2830 say
  MMRQ sets RWU ("can only be set by software, writing 1 to the MMRQ bit"). Two sections against one: p.2828 is
  treated as an editorial error. Both planners agreed.
- R3 STOP 01/11 (USART-028-stop-bits-decode). A: 0.5/1.5 stop bits in every mode. B: smartcard values only (stub). Decided by
  §66.5.6 p.2764 ("can be configured to 0.5, 1, 1.5 or 2") and the unconditional decode on p.2815. A wins.
- R4 TX DMA request and TE (USART-087-tx-dma-request). A: DMAT∧TE∧TXE. B: DMAT∧TXE. §66.5.20 p.2797 and Fig.829 name only DMAT and
  TXE/TXFNF. B wins; A had already marked its TE term as open (OPEN-10).
- R5 ISR layout views. ISR_enabled lacks UDR, and ISR_disabled has reset 0xC0 and no TXFE. The RM shows one
  register with UDR at bit 13 in both views (pp.2828, 2834) and one reset value. RM + SVD ISR_enabled decide.
- R6 TXE on a TDR write while the shift register is free (USART-044-tdr-write-clears-txe, USART-045-tdr-to-shifter). A: "keep TXE=1". B: the write clears TXE,
  and moving the data sets it. Decided by p.2766: "Writing to the transmit data register always clears the TXE bit
  ... the data transmission starts, and the TXE bit is set". B's wording wins.
- R7 TCBGT reset (USART-007-isr-reset-usart). The ISR bit 25 note (p.2829) says the reset value is 1 only if smartcard is supported and
  enabled. The register reset value (p.2828) and the SVD give TCBGT=1 at reset with SCEN=0. The explicit register
  reset value wins. Both planners agreed.
- R8 v1 scope. RTO (USART-077-receiver-timeout..USART-079-timeout-re-off) and character match (USART-080-character-match): A in, B stub (except B-100) → in. RTS/CTS/DE
  (USART-092-rts-flow-control..USART-095-driver-enable): A in, B stub → stub (scope-v1.md: USART "not connected to anything"). Confirmed by the human (P17).
- Human decisions ([decisions.md](decisions.md)): C1 → USART-008-isr-reset-uart; C2 → USART-018-ue-clear-isr-reset; C3 → USART-091-ddre-0-errors; C4 → USART-074-idle-detect;
  P1 → 012; P2 → 004; P3 → 004, 009; P4, P6 → deferred tests (038; 024, 061-064); P5 (revised) → tags;
  P7 → 005; P8 → 118; P9 → 023; P10 → 027; P11 → 119; P12 → 120; P13 → 056; P14 → 011; P15 → 006; P16 → 080;
  P17 → R8; P18 → 066; T1-T8 → "Timing"; errata faithful rev U → "Errata", 064, 116.

## ID mapping
Final IDs ← planner IDs (A, B).

001←A001,B001  002←A096,B002  003←A104  004←A002,B003  005←A002,B007  006←A003,B004  007←A004,B005  008←A005,B006
009←A006,B111  010←B071  011←B072  012←A010,B009  013←A011,B009  014←A012,B008  015←B058  016←A013  017←A014,B010
018←A015,B010  019←A016,B093  020←A023  021←A020,B011  022←A021,B012  023←A022,B013  024←B014  025←B015
026←A030,B016  027←A031,B016  028←A032,B017  029←A033,B018,B019  030←A034,B020  031←A035,B045  032←A049
033←A036,B033  034←A037,B032  035←A037,B055  036←A038,B034  037←A041,B021  038←A041,B022  039←A040,B023
040←A040,B024  041←B025  042←A042,B056  043←A042,B057  044←A044,B026  045←A043,B027  046←A044,A045,B028
047←A046,B029,B070  048←A047,B030  049←A048,B031  050←A050,B035  051←A051,B035,B108  052←A052,B035  053←A053,B036
054←A055,B059  055←A056,B060  056←A057,B061  057←A058,B062  058←A059,B063  059←A060  060←A065,B037  061←A066,B038
062←A067,B039  063←A067,B040  064←A068,B041  065←A069,B042  066←A070,B043  067←A070,A090,B044  068←A071,B047
069←B048  070←A072,B049  071←A073,B046  072←A074,B050  073←A075,B051  074←A076,B052  075←A077,B053  076←A078,B054
077←A079,B096  078←A080,B098  079←A081,B097  080←A082,B100  081←A085,B064,B065,B073  082←A086,B069  083←A087,B067
084←A088,B068  085←A089,B066  086←A095,B074..B089  087←A100,B090  088←A101,B091  089←A102,B092  090←A103,B095
091←B094  092←A110,B117  093←A111,B118  094←A112,B119  095←A113,B120  096←A120,B101  097←A120,B102  098←A121,B103
099←A122,B104  100←A123,B109  101←A124,B114  102←B115  103←A125,B116  104←A126,B110  105←B112  106←A127,B113
107←new  108←A128,B105  109←A128,B106  110←A128,B107  111←B099  112←A129,B121  113←B122  114←B123  115←new
Phase B refresh (new, no planner origin): 116←erratum 2.21.2 (errata.md)  117←model API reset  118←P8  119←P11
120←P12  121..125←uart.md line interface  126←model API clocks.
