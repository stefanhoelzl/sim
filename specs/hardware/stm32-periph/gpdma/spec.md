# GPDMA1 requirements

Model: `sim_periph_stm32::gpdma::Gpdma`
Sources: RM0456 Rev 7 ch. 17 (pp.685-764) plus §2.3.2 Table 6 (p.147), §3.5.7 (p.169), §11.4.24 (p.503), §22.3
Table 186 (pp.914, 916); SVD `CMSIS/SVD/STM32U585.svd` (Keil STM32U5xx_DFP 3.2.0); ES0499 Rev 12; STM32CubeU5 HAL
d88042d (`stm32u5xx_hal_dma.c/.h`, `stm32u585xx.h`) as second opinion. Printed page = PDF page.
Instances: GPDMA1, 16 channels. LPDMA1 has its own chapter and is excluded.
Read first: [timing convention](../../stm32u585/ref/timing-convention.md),
ports (`4aadb1006:legacy/specs/architecture/ports.md`),
DMA request acknowledge (`4aadb1006:legacy/specs/architecture/external-interfaces.md#dma-request-and-acknowledge`),
[TIM2/TIM3/TIM4 requirements](../tim/spec.md) (status words and `derived:`), [conflicts](conflicts.md)

The GPDMA1 model moves data between memory and peripherals as a bus master, on software requests or on the hardware
request lines of the peripherals, which it acknowledges. It is coupled with the [TIM requirements](../tim/spec.md)
through the request and acknowledge pair. The v1 consumers are `4aadb1006:legacy/bench/firmware/scenarios/s3_dma.c`
(`plat_dma_m2m_start`: channel 0, SWREQ, word beats, 1024 words per block, TC interrupt) and `s3_timdma.c`
(`plat_timdma_start`/`_rearm`: channel 1, DREQ, REQSEL 60, word beats into GPIOA BSRR, TC interrupt, re-arm in the
ISR); the USART DMA requests (USART-003-dma-request-inputs, USART-087-tx-dma-request..USART-091-ddre-0-errors,
USART-116-dmat-clear-erratum); and the HAL flows in [HAL and bench flag sequences](#hal-and-bench-flag-sequences).
`v1: in` = the 16 channels with single-block linear transfers, data widths 1/2/4 with the right-aligned
conversions, increments, BNDT/SAR/DAR running values, FIFO level, TCF/HTF/DTEF/USEF/SUSPF and the interrupt lines,
MISR, hardware requests with acknowledge, suspend/resume/reset, arbitration, storage/reset/access rules of every
register, clock and reset inputs, the master port of each source and destination access (SAP, DAP), the
privilege and security of each access, and the privilege protection of the registers. `v1: stub` (P5): linked
lists (with their LAP port), 2D addressing, bursts > 1, packing/unpacking and byte/half-word exchange, triggers,
block requests, arbitration per master port, TrustZone (TZEN = 1), autonomous mode, low-power and debug behavior.
This spec leaves out LPDMA1 (own chapter), Standby power-down (PWR), and electrical behavior. Conflicts and gap decisions are in [conflicts.md](conflicts.md); the planners'
extractions (with `open-questions.md`) are in
`archive/extractions/gpdma/` at `922dd838`.

```text
 software (SWREQ) ─────────┐
 req[REQSEL]: DmaRequest ──┼──► channel x (arbitration) ──► beat: read SAR ──► FIFO ──► write DAR
                           │              │                 (bus master, one access per slot)
 req[REQSEL]: Ack ◄────────┘              └──► TCF, HTF, errors ──► irq(x), MISR
```

## Terms
- `c`: one cycle of the `clock` input (`gpdma1_hclk`; 250 ns at reset clocks).
- Slot: an edge of `clock`. `next(t)`: the first slot strictly after t (`t + c` when t is a slot).
- `t_w`: instant of a bus write (a slot in the tests).
- `CxREG`: channel x's register `REG`, at 0x50 + 0x80·x + offset.
- `sw`/`dw`: source/destination data width in bytes (2^SDW_LOG2, 2^DDW_LOG2).
- Item: the data of one source read.
- `L`: FIFO level of a channel in bytes of source data.
- `H`: 2^dma_fifo_size[x] = half the FIFO: 4 bytes on channels 0..11, 16 bytes on 12..15 (Table 135 p.687).
- `BNDT0`: BNDT at the enable.
- Policies reused: P1 (writes to fields that are read-only while enabled: ignored, trace warning), P2, P7, P8
  (GPDMA1 is on AHB1, an AHB range, no element: sub-word accesses reach the model per byte lane, without a warning;
  GPDMA-006-byte-lane-access), the global timing convention, and TZEN = 0
  ([tzen0.md](../../cortex-m33/ref/tzen0.md): every access non-secure).

## Timing
The global timing convention, applied; RM0456 ch. 17 gives no cycle counts.

- Item 1a: register effects of the access itself act in the access instant: storage, FCR clears, the EN/IDLEF change
  of a valid enable, USEF of an invalid enable ("no USEF to be immediately reported", p.740), SUSP/RESET read-back,
  IDLEF on resume, RESET of an idle or suspended channel.
- Item 1b: the channel logic acts from the next slot: first access at `next(t_w)`, suspension at `next(t_w)`; a
  request line that changed at t is seen from `next(t)` (it crosses into the GPDMA clock domain).
- Item 2: flags, the interrupt line, MISR and `ack` change in the instant of the access that causes them.
- Beat cost (gap, decided by analogy): one bus access per slot, a beat = its
  read slot then its write slot (GPDMA-050-bus-slots..GPDMA-052-software-request). The RM decides what is ready when (FIFO rule p.716, first-read
  gating p.721).
- Exact events (ESC-2): every access is an event at its slot (GPDMA-064-instant-timing).
- A read at the instant of one of the model's own events sees the state after the event (harness order).

## Ports
The ports, bound to the model API (`4aadb1006:legacy/specs/architecture/ports.md`).

| Port | Kind | v1 | Notes |
|---|---|---|---|
| `clock` | `Polled<Clock>` | in | RCC `gpdma1_hclk` (RCC-050-bus-clock-gating..RCC-052-clock-disable-latency). Slots are edges of it. The window's gating is not this input but the RCC's gate `rcc.gpdma1_bus()` in front of the window, which follows the same line (RCC-054-board-clock-wiring, GPDMA-012-hclk-gating). |
| `reset` | `Sampled<Reset>` | in | GPDMA-009-reset-input. v1 wiring: system reset; RCC `gpdma1_rst` at promotion of RCC-077-rstr-assert. |
| `req` | `Each<Line, Handshake<DmaRequest>>` (126) | in | one DMA handshake per REQSEL value, `Line` 0..125 (Table 137): the request in, noted, unconnected = low (GPDMA-070-request-line-select, GPDMA-072-request-presence); the acknowledges out, one `Ack` per accepted destination write of a hardware-request beat (external interfaces (`4aadb1006:legacy/specs/architecture/external-interfaces.md#dma-request-and-acknowledge`), GPDMA-075-ack-pulse). |
| `irq` | `pub fn irq(&self, x: Channel) -> Level` (an output; 16, `Channel` 0..15) | in | GPDMA-091-interrupt-line-level; NVIC 29..36, 80..87 (GPDMA-002-channel-interrupts). |
| master ports | `GpdmaPort { P0, P1 }`, reached as `bus.on(port)` from the handler parameter `bus` | in | port 0 and port 1 (AHB): a source read on the port SAP names, a destination write on the one DAP names (GPDMA-084-master-ports), each access with its channel's privilege (GPDMA-018-privileged-channels) and nonsecure (GPDMA-019-nonsecure-transfers); accesses at the slot instant (engine (`4aadb1006:legacy/specs/architecture/engine.md#details-and-edge-cases`), bus masters during a run). |
| trigger inputs, `gpdma_chx_tc` outputs, RCC clock request | - | stub | GPDMA-113-trigger-gating, GPDMA-115-autonomous-clock. |

Model warnings (policy warning P1, GPDMA-117-stub-feature-use) are not a port: the model reports them
through its effects (`fx.warn`), and the model harness reads them with `Harness::warnings`.

### Input sampling
Each input takes a change of its source as the [input sampling](../README.md#input-sampling) rule says:

| Input | Sampling | Cite or decision | Instant against a reaction in the source's instant |
|---|---|---|---|
| `clock` | polled (clock) | GPDMA-010-clock-off, GPDMA-012-hclk-gating, GPDMA-050-bus-slots | none |
| `reset` | framework-sampled, root clock, `k = 1` | model decision ([input sampling](../README.md#input-sampling)); GPDMA-009-reset-input | later by 1 ps: the reset instant `t_r` (the registers, idle channels, `irq` low) is 1 ps after the line asserts. The tests of `tests/gpdma/` read after the release: unchanged. |
| the request of `req[n]` | model synchronizer (GPDMA-072-request-presence): the commit notes each change with its instant, and the slot takes the level the line had before it, a rise at `t` from `next(t)` [RM0456 r7 §17.4.11 pp.720-721]; the framework doesn't sample it again | GPDMA-070-request-line-select, GPDMA-072-request-presence | none: the 12 tests of `tests/gpdma/requests.rs` pass as written |

## Layout, access, reset

## GPDMA-001-register-window GPDMA register window
Status: in (v1)
The GPDMA1 register window shall be at 0x4002_0000, 4 KB, with the secure alias at 0x5002_0000.
Cite: [RM0456 r7 §2.3.2 Table 6 p.147]  SVD: GPDMA1 0x40020000, SEC_GPDMA1 0x50020000  Src: A-001, B-001 agreed.

## GPDMA-002-channel-interrupts Interrupt line per channel
Status: in (v1)
The GPDMA shall drive one interrupt line per channel: channels 0..7 on NVIC IRQ 29..36, channels 8..15 on 80..87.
Cite: [RM0456 r7 §22.3 Table 186 pp.914, 916; §17.7 p.732 ("one GPDMA interrupt line for each channel")]
SVD: GPDMA1_CH0..CH15 = 29..36, 80..87  Src: A-010, B-002, B-003 agreed.

## GPDMA-003-global-offsets Global register offsets
Status: in (v1)
The GPDMA shall place SECCFGR at 0x00, PRIVCFGR 0x04, RCFGLOCKR 0x08, MISR 0x0C and SMISR 0x10.
Cite: [RM0456 r7 §17.8.1-§17.8.5 pp.734-737]  SVD: GPDMA_SECCFGR..SMISR  Src: A-002, B-004 agreed.

## GPDMA-004-channel-offsets Channel register offsets
Status: in (v1)
The GPDMA shall place the registers of channel x (0..15) at 0x50 + 0x80·x + LBAR 0x00, FCR 0x0C, SR 0x10, CR 0x14,
TR1 0x40, TR2 0x44, BR1 0x48, SAR 0x4C, DAR 0x50, LLR 0x7C, and for x = 12..15 also TR3 0x54 and BR2 0x58.
Cite: [RM0456 r7 §17.8.6-§17.8.19 pp.737-762; §17.3.1 Table 135 p.687]  SVD: C0LBAR 0x50 .. C15LLR 0x84C, C12TR3 0x6A4
Src: A-003, A-004, B-005 agreed (plat.h `GPDMA_CH(n)` agrees).

## GPDMA-005-reserved-writable-masks Reserved bits and writable masks
Status: in (v1)
Reserved bits shall read 0 and ignore writes, with the writable masks SECCFGR/PRIVCFGR/RCFGLOCKR 0x0000_FFFF (but
GPDMA-013-seccfgr-tzen0, GPDMA-015-rcfglockr-tzen0), CxLBAR 0xFFFF_0000, CxCR 0x00C3_7F05 (+ RESET, GPDMA-021-cr-fields), CxTR1 0x4FFB_7BFB (GPDMA-025-tr1-fields),
CxTR2 0xC33F_CE7F, CxBR1 0x0000_FFFF (x = 0..11) or 0xF7FF_FFFF (x = 12..15), CxSAR/CxDAR 0xFFFF_FFFF, CxTR3
0x1FFF_1FFF, CxBR2 0xFFFF_FFFF, CxLLR 0xF801_FFFC (x = 0..11) or 0xFE01_FFFC (x = 12..15); every offset of the window
that GPDMA-003-global-offsets, GPDMA-004-channel-offsets do not list (0x14..0x4F, the gaps of each channel block, TR3/BR2 of channels 0..11, 0x850..0xFFF)
shall read 0 and ignore writes.
Cite: [RM0456 r7 "Reserved, must be kept at reset value" in §17.8.1-§17.8.19 pp.734-762; §17.8.16 p.757, §17.8.17 p.758
("x = 12 to 15")]  SVD: field masks  Src: A-004, A-006, B-007, B-008 agreed (A OPEN-P1, B OPEN-W1: RAZ/WI, P2).

## GPDMA-006-byte-lane-access Sub-word access byte lanes
Status: in (v1)
A half-word or byte access shall act only on the addressed byte lanes (a read returns those lanes, the register's
side effects as for a word access), without a bus error and without a trace warning.
Cite: [RM0456 r7 §17.8 p.734 ("must be accessed with an aligned 32-bit word data access"; no consequence stated);
RM0456 r7 §2.1.12 p.133 (the 8- and 16-bit transform is the APB bridges'); Table 6 p.147 (GPDMA1 on AHB1)]  Src: A-005, B-010
agreed; revised in [decisions](decisions.md#a-sub-word-access-without-a-warning-2026-11-16). Policy P8. Deviation,
HW-CHECK (hw-capture-queue 35): the RM states no answer to a narrow access, and firmware that follows
§17.8 never makes one.

## GPDMA-007-fcr-misr-access FCR reads zero, status read-only
Status: in (v1)
CxFCR shall read 0; writes to CxSR, MISR and SMISR shall have no effect.
Cite: [RM0456 r7 §17.8.7 p.738 ("a write register"); §17.8.8 p.739 ("a read register"); §17.8.4 p.736]  SVD: FCR
write-only, SR/MISR read-only  Src: A-028, A-029, B-009 agreed. Policy P7.

## GPDMA-008-reset-values Register reset values
Status: in (v1)
On reset every GPDMA register shall read 0 except CxSR, which shall read 0x0000_0001 (IDLEF) on all 16 channels.
Cite: [RM0456 r7 §17.8.1-§17.8.19 "Reset value"; §17.8.8 p.739]  SVD: resetValue  Src: A-007, B-006 agreed.

## GPDMA-009-reset-input Reset input restores state
Status: in (v1)
When `reset` is asserted at `t_r`, the GPDMA shall at `t_r` return every register to its reset value, make every
channel idle without setting a flag, empty every FIFO, drop arbitration state, lower all interrupt lines and make no
further access or `ack`.
Cite: [RM0456 r7 §17.4.2 p.694 ("After a GPDMA reset, a GPDMA channel x is in idle state"); §17.8.8 p.740 (IDLEF
after hard reset)]  Src: A-008, B-011 agreed. Timing: reset reaction (builder-and-ports.md "Power and reset").

## GPDMA-010-clock-off Clock off keeps channel state
Status: in (v1)
While `clock` is off, the GPDMA shall make no access and keep all channel state; when it runs again each channel
continues with its next access at the next slot. Instants count in `clock` cycles; a frequency change keeps the
elapsed cycles and rescales the remaining ones.
Cite: [RM0456 r7 §17.4.1 Fig. 51 p.694 ("DMA clock"); §11.4.24 p.503]  Src: A-009, B-013, B-014 agreed (B OPEN-C1).
Timing: `ClockTimer` semantics (builder-and-ports.md "Clocks").

## GPDMA-011-request-indexing Request and ack line indexing
Status: in (v1)
Requests and acknowledges shall be indexed by Table 137: the handshake `req[n]`, its request and its acknowledges, is
the line of REQSEL = n, n = 0..125 (among them usart1_rx 24, usart1_tx 25, tim2_upd 60, tim3_upd 65, tim4_upd 71); an
unconnected request reads low.
Cite: [RM0456 r7 §17.3.3 Table 137 pp.687-691; external-interfaces.md §7]  SVD: CxTR2.REQSEL  Src: A-011, B-060
agreed; `ack` `decided` (ESC-1).

## GPDMA-012-hclk-gating Window gated by hclk
Status: in (v1); Notes: machine
While `gpdma1_hclk` is off (including the two cycles of RCC-051-clock-enable-latency), bus reads of the GPDMA window shall return 0 and
writes be ignored, without a trace warning, for every bus master; the RCC's gate in front of the window answers them
(RCC-054-board-clock-wiring, RCC-119-gated-access-answer).
Cite: [RM0456 r7 §11.4.24 p.503; crates/sim-periph-stm32/spec/rcc RCC-054-board-clock-wiring, RCC-119-gated-access-answer;
specs/architecture/memory-access.md (the RCC clock gate is memory access middleware)]
Src: B-012 one-sided (restates RCC-054-board-clock-wiring); revised in
[decisions](decisions.md#the-rccs-gate-in-front-of-the-window-2026-11-20).

## Global registers

## GPDMA-013-seccfgr-tzen0 SECCFGR with TZEN 0
Status: in (v1)
While TZEN = 0, SECCFGR shall read 0 and ignore writes.
Cite: [RM0456 r7 §17.8.1 p.734 ("A write access to this register must be secure"); §3.5.7 p.169 ("All secure
registers in TrustZone-aware peripherals are RAZ/WI")]  Src: A-013 vs B-110 (storage) resolved for A
(CONFLICT-GPDMA-03).

## GPDMA-014-privcfgr-storage PRIVCFGR storage
Status: in (v1)
PRIVCFGR bits 15:0 shall be read/write storage; a write that would change PRIVx while CxCR.EN = 1 shall leave PRIVx
unchanged and emit a trace warning.
Cite: [RM0456 r7 §17.8.2 p.735 ("must be written when GPDMA_CxCR.EN = 0. ... read-only when GPDMA_CxCR.EN = 1")]
Src: A-014, B-110 agreed on storage; the EN rule is new (P1).

## GPDMA-015-rcfglockr-tzen0 RCFGLOCKR with TZEN 0
Status: in (v1)
While TZEN = 0, RCFGLOCKR shall read 0 and ignore writes.
Cite: [RM0456 r7 §17.8.3 p.736 ("If TZEN = 0, this register cannot be written")]  Src: A-015 vs B-110 resolved for A
(CONFLICT-GPDMA-03).

## GPDMA-016-misr-interrupt-lines MISR mirrors interrupt lines
Status: in (v1)
MISR bit x shall read 1 exactly while interrupt line x is high (GPDMA-091-interrupt-line-level); bits 31:16 read 0.
Cite: [RM0456 r7 §17.8.4 p.736 ("logical OR of all the flags of GPDMA_CxSR, each source flag being enabled by the
corresponding interrupt enable bit")]  Src: A-016, B-094 agreed.

## GPDMA-017-smisr-zero SMISR reads zero
Status: in (v1)
SMISR shall read 0 (no channel is secure with TZEN = 0).
Cite: [RM0456 r7 §17.8.5 p.737 ("does not contain any information about a nonsecure channel")]  Src: A-017, B-095
agreed.

## GPDMA-018-privileged-channels Privileged-only channels
Status: in (v1)
The GPDMA shall make each source read and each destination write of channel x a privileged access while PRIVx = 1
and an unprivileged access while PRIVx = 0.
Cite: [RM0456 r7 §17.4.15 p.728 ("When a channel is configured in a privileged (or unprivileged) state, the source
and destination data transfers are privileged (respectively unprivileged) transfers over the AHB master port");
§17.8.2 p.735 (PRIVx: 0 unprivileged, 1 privileged)]  Src: A-018, B-110, B-111 agreed; narrowed to the transfers
([decisions](decisions.md#master-ports-and-privilege-built-2026-11-19)): the register protection is
GPDMA-118-privileged-field-reads and GPDMA-119-privileged-field-writes; TZEN = 1 is outside v1
([tzen0.md](../../cortex-m33/ref/tzen0.md)), and the security of the transfers is
GPDMA-019-nonsecure-transfers.

## GPDMA-019-nonsecure-transfers Nonsecure transfers
Status: in (v1)
While TZEN = 0, the GPDMA shall make each source read and each destination write of every channel a nonsecure
access.
Cite: [RM0456 r7 §3.5.5 p.163 (Note: "DMA secure channels are not available when TrustZone is deactivated"; Table 11:
a nonsecure channel's transfer from a nonsecure source to a nonsecure destination is "OK"); §17.4.14 p.727 (SSEC and
DSEC make a transfer secure only on a channel with SECx = 1); §17.8.10 SSEC p.744, DSEC p.743]  Src: new
(reconciler, [decisions](decisions.md#master-ports-and-privilege-built-2026-11-19)); follows from
GPDMA-013-seccfgr-tzen0 and GPDMA-025-tr1-fields, which keep SECx, SSEC and DSEC at 0.

## Channel registers

## GPDMA-020-lbar-storage LBAR storage
Status: in (v1)
CxLBAR bits 31:16 (LBA) shall be read/write storage.
Cite: [RM0456 r7 §17.8.6 pp.737-738]  SVD: CxLBAR.LBA  Src: A-019, B-112 agreed.

## GPDMA-021-cr-fields CR fields
Status: in (v1)
CxCR shall hold EN (0), SUSP (2), TCIE (8), HTIE (9), DTEIE (10), ULEIE (11), USEIE (12), SUSPIE (13), TOIE (14),
LSM (16), LAP (17) and PRIO (23:22); RESET (1) is write-only and reads 0.
Cite: [RM0456 r7 §17.8.9 pp.740-742]  SVD: CxCR (RESET write-only)  Src: A-020, B-007 agreed.

## GPDMA-022-cr-locked-fields CR fields locked while enabled
Status: in (v1)
While CxCR.EN = 1, a write that would change PRIO, LAP or LSM shall leave them unchanged and emit a trace warning; a
write of their current values is silent (HAL read-modify-writes).
Cite: [RM0456 r7 §17.8.9 p.741 ("This bit must be written when EN = 0. This bit is read-only when EN = 1")]
Src: A-021, B-017 agreed. Policy P1.

## GPDMA-023-config-locked-while-enabled Configuration locked while enabled
Status: in (v1)
While CxCR.EN = 1, a write that would change CxLBAR, CxTR1, CxTR2, CxBR1, CxSAR, CxDAR, CxLLR (or CxTR3, CxBR2 on
channels 12..15) shall have no effect and emit a trace warning (a write of the current value is silent); BNDT, SAR
and DAR keep their hardware updates.
Cite: [RM0456 r7 §17.8.6 p.737, §17.8.10 p.742, §17.8.11 p.746, §17.8.12 p.750, §17.8.14 p.754, §17.8.15 p.756,
§17.8.18 p.759 ("read-only when GPDMA_CxCR.EN = 1")]  Src: A-022, B-018 agreed. Policy P1.

## GPDMA-024-interrupt-enable-writes Interrupt enables always writable
Status: in (v1)
The interrupt enables TCIE..TOIE and SUSP shall be writable whatever EN is, and a CxCR write with several fields
(TCIE | EN) shall store the enables before the enable is evaluated.
Cite: [RM0456 r7 §17.8.9 pp.741-742 (only PRIO, LAP, LSM carry the EN note)]  Src: B-019, B-100, A-021 agreed.

## GPDMA-025-tr1-fields TR1 fields
Status: in (v1)
CxTR1 shall hold SDW_LOG2 (1:0), SINC (3), SBL_1 (9:4), PAM (12:11), SBX (13), SAP (14), DDW_LOG2 (17:16), DINC (19),
DBL_1 (25:20), DBX (26), DHX (27) and DAP (30) (mask 0x4FFB_7BFB); SSEC (15) and DSEC (31) shall read 0 and ignore
writes while TZEN = 0.
Cite: [RM0456 r7 §17.8.10 pp.742-746 (SSEC/DSEC: "a secure register bit. This bit can only be read by a secure
software ... A secure write is ignored when GPDMA_SECCFGR.SECx = 0")]  SVD: CxTR1 (0xCFFB_FBFB incl. SSEC/DSEC)
Src: A-023 vs B-007 resolved for A (CONFLICT-GPDMA-04).

## GPDMA-026-tr2-fields TR2 fields
Status: in (v1)
CxTR2 shall hold REQSEL (6:0), SWREQ (9), DREQ (10), BREQ (11), TRIGM (15:14), TRIGSEL (21:16), TRIGPOL (25:24) and
TCEM (31:30) (mask 0xC33F_CE7F).
Cite: [RM0456 r7 §17.8.11 pp.746-749 (text: TRIGSEL[6:0] at 22:16); §17.8.20 Table 144 p.763 and §16.3.16 p.681
(TRIGSEL[5:0])]  SVD: CxTR2 (TRIGSEL 21:16; HAL `DMA_CTR2_TRIGSEL_Msk` 0x3F)  Src: A-024, B-007 agreed on the SVD mask;
B OPEN-L1 (RM 7 bits) resolved for the SVD (CONFLICT-GPDMA-05: the RM is inconsistent, SVD decides layout).

## GPDMA-027-br1-fields BR1 fields
Status: in (v1)
CxBR1 shall hold BNDT (15:0) on channels 0..11, and BNDT, BRC (26:16), SDEC (28), DDEC (29), BRSDEC (30), BRDDEC (31)
on channels 12..15; CxTR3 (SAO 12:0, DAO 28:16) and CxBR2 (BRSAO 15:0, BRDAO 31:16) of channels 12..15 shall be
read/write storage.
Cite: [RM0456 r7 §17.8.12 p.750, §17.8.13 pp.751-753, §17.8.16 p.757, §17.8.17 p.758]  Src: A-004, A-025, B-007,
B-113 agreed.

## GPDMA-028-llr-fields LLR fields
Status: in (v1)
CxLLR shall hold LA (15:2), ULL (16), UDA (27), USA (28), UB1 (29), UT2 (30), UT1 (31), and on channels 12..15 also
UB2 (25) and UT3 (26).
Cite: [RM0456 r7 §17.8.18 pp.759-760, §17.8.19 pp.761-762]  Src: A-026, B-007 agreed.

## GPDMA-029-sar-dar-storage SAR and DAR storage
Status: in (v1)
CxSAR and CxDAR shall be 32-bit read/write registers.
Cite: [RM0456 r7 §17.8.14 pp.754-755, §17.8.15 p.756]  Src: A-027, B-007 agreed.

## GPDMA-030-sr-flags SR read-only flags
Status: in (v1)
CxSR shall be read-only with IDLEF (0), TCF (8), HTF (9), DTEF (10), ULEF (11), USEF (12), SUSPF (13), TOF (14) and
FIFOL (23:16) = the number of items in the channel's FIFO (destination beats available, GPDMA-051-slot-offers).
Cite: [RM0456 r7 §17.8.8 pp.739-740 (FIFOL "Number of available write beats in the FIFO, in units of the programmed
destination data width")]  SVD: CxSR  Src: A-028, B-090 agreed on the flags; FIFOL `in` resolved (A-080, B-119 stub;
CONFLICT-GPDMA-07).

## GPDMA-031-fcr-clear-flags FCR clears flags
Status: in (v1)
Writing 1 to a CxFCR bit TCF (8), HTF (9), DTEF (10), ULEF (11), USEF (12), SUSPF (13) or TOF (14) shall clear that
CxSR flag at `t_w`; writing 0 shall have no effect.
Cite: [RM0456 r7 §17.8.7 pp.738-739; §17.7 Table 143 p.732]  SVD: CxFCR  Src: A-029, B-091 agreed. Timing: item 1a.

## Enable and user setting errors

## GPDMA-040-enable-start EN write starts channel
Status: in (v1)
When software writes CxCR.EN = 1 to a channel with EN = 0 and a valid configuration (GPDMA-044-invalid-config-rules), EN shall read 1 and
IDLEF 0 from `t_w`.
Cite: [RM0456 r7 §17.4.2 p.694; §17.8.8 IDLEF p.740 ("deasserted by hardware when the channel is enabled ... with a
valid channel configuration"); §17.8.9 EN p.742]  Src: A-030, B-015 agreed. Timing: item 1a (HAL
`HAL_DMA_PollForTransfer` polls IDLEF right after the enable).

## GPDMA-041-enable-clear-conditions EN cleared only by hardware
Status: in (v1)
A write of 0 to EN shall be ignored; EN shall be cleared only by completion, a transfer error, a user setting error
or RESET.
Cite: [RM0456 r7 §17.8.9 EN p.742 ("Writing 0 into this EN bit is ignored")]  Src: A-031, B-016 agreed.

## GPDMA-042-enable-while-enabled EN write while enabled
Status: in (v1)
Writing EN = 1 to a channel that is already enabled shall not restart or change its transfer.
Cite: [RM0456 r7 §17.8.9 EN p.742; §17.8.10-§17.8.15 (read-only while EN = 1)]  Src: B-103 one-sided.

## GPDMA-043-invalid-config-usef Invalid configuration sets USEF
Status: in (v1)
When EN = 1 is written with an invalid configuration, the GPDMA shall set USEF at `t_w`, keep EN = 0 and IDLEF = 1 and
make no access.
Cite: [RM0456 r7 §17.4.16 "User setting error" p.729; Fig. 52 p.695; §17.8.8 p.740]  Src: A-032, B-020 agreed.
Timing: item 1a (A OPEN-T5, B OPEN-T3 agree).

## GPDMA-044-invalid-config-rules Invalid configuration rules
Status: in (v1)
A configuration shall be invalid when SDW_LOG2 = 11, DDW_LOG2 = 11, BNDT = 0, BNDT is not a multiple of sw, SAR is not
a multiple of sw, or DAR is not a multiple of dw. (`derived:` BNDT = 0 is invalid in v1 also with LLR.UB1 = 1, the
linked-list update being a stub, GPDMA-110-linked-list-mode.)
Cite: [RM0456 r7 §17.4.16 pp.729-730; §17.8.10 SDW/DDW notes pp.744, 746; §17.8.12 p.751; §17.8.14 p.755; §17.8.15
p.756]  Src: A-033..A-037, B-021..B-026 agreed.

## GPDMA-045-other-user-errors Other user setting errors
Status: stub (v1)
The other user setting errors (packing with BNDT not a multiple of dw, unaligned 2D offsets of channels 12..15, an
LLI with a null block) shall set USEF.
Cite: [RM0456 r7 §17.4.16 pp.729-730]  Src: A-038 one-sided.

## Data transfer

## GPDMA-050-bus-slots Bus access slots
Status: in (v1)
`derived:` The GPDMA shall make bus accesses only at slots, at most one access per slot over the whole GPDMA (both
master ports one resource), each one bus read of sw bytes at SAR or one bus write of dw bytes at DAR made through
`bus` at the slot instant.
Cite: [RM0456 r7 §17.4.10 p.716 ("two pipelined and separated burst transfers"); §17.4.11 p.721 ("re-arbitration
occurs after each granted single/burst transfer"); Table 140 p.713]  Src: A T-model 1 + A-041 + A-075, B-041 + B-080
agreed (A OPEN-T1, B OPEN-T1: gap, orchestrator instruction 2026-10-21).

## GPDMA-051-slot-offers Access offered at slot
Status: in (v1)
At each slot an enabled, not suspended channel shall offer its destination write when its FIFO holds an item and,
for SWREQ = 0 with DREQ = 1, a request is present (GPDMA-072-request-presence); otherwise its source read when bytes remain
(BNDT > 0), L ≤ H − sw and the request condition of GPDMA-073-source-request, GPDMA-074-destination-request holds; `derived:` a ready write is offered before
the read. Hence a single channel with SWREQ = 1 or DREQ = 0 alternates read slot, write slot.
Cite: [RM0456 r7 §17.4.10 p.716 (source burst "when FIFO level ≤ 2^dma_fifo_size[x] − (SBL_1+1)·2^SDW_LOG2";
destination burst "when FIFO level ≥ (DBL_1+1)·2^DDW_LOG2"); Table 135 p.687]  Src: A T-model 1 / OPEN-T1 (FIFO
derivation) one-sided; write-first is the gap.

## GPDMA-052-software-request Software request transfer
Status: in (v1)
With SWREQ = 1 the channel shall need no request (REQSEL, DREQ, BREQ ignored); `derived:` after a valid enable at `t_w`, a
single active channel shall read at `next(t_w) + 2k·c` and write at `next(t_w) + (2k+1)·c` (k = 0..n−1, n = BNDT0/sw), so the
last write of the block is at `t_w + 2n·c` for `t_w` on a slot.
Cite: [RM0456 r7 §17.4.11 p.720 (software request); §17.8.11 SWREQ p.749]  Src: A-039, A-040, A-054, B-040, B-042
agreed. Timing: item 1b (first access) and GPDMA-050-bus-slots, GPDMA-051-slot-offers.

## GPDMA-053-address-increment Address increment
Status: in (v1)
After each source read SAR shall advance by sw when SINC = 1 (else stay), and after each destination write DAR by dw
when DINC = 1 (else stay); a fixed address is accessed once per item.
Cite: [RM0456 r7 Table 140 p.713; §17.8.10 SINC/DINC pp.744-745]  Src: A-042, B-043, B-071 agreed.

## GPDMA-054-equal-width-copy Equal data width copy
Status: in (v1)
With sw = dw the destination write shall carry the value of the source read unchanged (little endian, no
reordering) when SBX, DBX and DHX are 0, and the block shall move exactly BNDT0 bytes.
Cite: [RM0456 r7 Table 141 p.718 (equal widths); §17.8.10 PAM p.745 ("ignored" when equal)]  Src: A-043, B-049 agreed.

## GPDMA-055-width-conversion Data width conversion
Status: in (v1)
With sw ≠ dw and PAM[1] = 0 (SBX = DBX = DHX = 0), each item shall give one destination write: for dw > sw the item
zero-extended (PAM = 00) or sign-extended (PAM = 01); for dw < sw its low dw bytes (PAM = 00) or its high dw bytes
(PAM = 01).
Cite: [RM0456 r7 Table 141 pp.718-720; §17.8.10 PAM p.745]  Src: A-044 vs B-116 (stub) resolved for A
(CONFLICT-GPDMA-06).

## GPDMA-056-bndt-countdown BNDT countdown
Status: in (v1)
BNDT shall decrease by sw at each source read (visible from that instant) and read 0 after the last read; SAR shall
show the next read address and DAR the next write address at every instant.
Cite: [RM0456 r7 §17.8.12 BNDT p.751 ("the remaining number of data items in the current source block to be
transferred"); §17.8.14 p.754, §17.8.15 p.756 ("continuously updated by hardware")]  Src: A-046, B-044, B-045 agreed.

## GPDMA-057-block-completion Block completion events
Status: in (v1)
In the instant of the last destination write of the block, the GPDMA shall set TCF, clear EN and set IDLEF; BNDT
reads 0, SAR and DAR read the addresses after the last item (or unchanged with SINC/DINC = 0), the configuration
registers are unchanged.
Cite: [RM0456 r7 §17.4.2 p.694; Fig. 52 p.695; §17.8.8 TCF p.740; §17.8.9 EN p.742]  Src: A-047, B-031, B-047
agreed. Timing: item 2 (A OPEN-T8, B agree).

## GPDMA-058-half-transfer Half transfer event
Status: in (v1)
In the instant of the destination write after which the items written stand for ceil(BNDT0 / 2) or more source bytes,
the GPDMA shall set HTF (with one item, HTF and TCF together).
Cite: [RM0456 r7 §17.7 p.733 ("half of the source block size bytes (rounded-up integer of BNDT[15:0] / 2) is
transferred to the destination"); §17.8.8 HTF p.740]  Src: A-048, B-046 agreed.

## GPDMA-059-tcem-single-lli TCEM with single LLI
Status: in (v1)
`derived:` with LLR = 0 (the block is the only LLI), TCEM 00..11 shall give the same TCF and HTF events.
Cite: [RM0456 r7 §17.8.11 TCEM pp.747-748; §17.7 p.733]  Src: A-049, B-048 agreed.

## GPDMA-060-max-block-size Maximum block size
Status: in (v1)
BNDT up to 0xFFFF shall be transferred in full (e.g. 0xFFFC bytes = 16383 words, 0xFFFF bytes at sw = 1).
Cite: [RM0456 r7 §17.8.12 BNDT p.751 ("maximum source block size is 64 Kbytes - 1")]  Src: B-050 one-sided.

## GPDMA-061-large-fifo-channels Channels 12 to 15 FIFO
Status: in (v1)
Channels 12..15 shall behave as channels 0..11 for single-block transfers except for their 32-byte FIFO (H = 16, half
the FIFO).
Cite: [RM0456 r7 §17.3.1 Table 135 p.687; §17.4.10 p.716]  Src: B-114 one-sided.

## GPDMA-062-restart-after-end Restart after completion
Status: in (v1)
After completion or an error, the channel shall accept a new configuration and start a new transfer at the next
valid enable. `derived:` the RM requires a RESET after a data transfer error before the next enable and does not say
what happens without it; v1 accepts such an enable and starts from the written registers.
Cite: [RM0456 r7 §17.4.2 p.694 ("ready to be reconfigured then enabled again"); §17.4.16 p.729 ("the user must issue
a channel reset ... before the user enables again the same channel")]  Src: B-032, A-067
agreed; enable without RESET (A OPEN-P4, B OPEN-E1) is the gap.

## GPDMA-064-instant-timing Events at specified instants
Status: in (v1)
Every access, flag change, `irq` and `ack` change shall happen at the instant this spec gives; an implementation that
executes several beats at once shall be observably identical: every bus access by any master, every read of a GPDMA
register and every input change shall see, and every output shall show, the same values at the same instants as
beat-by-beat execution.
Cite: [specs/archive/reviews/2026-10-21-design-deferred-writers.md at commit 922dd838 (human 2026-10-21, ESC-2: exact beats first; lazy catch-up only as an equivalent
optimization); engine.md "Bus masters reaching peripheral windows" ("Reads and writes happen at the access time")]
Src: B-051, `decided` (ESC-2).

## Hardware requests and acknowledge
ESC-1, decided by the human.


## GPDMA-070-request-line-select Request line selection
Status: in (v1)
With SWREQ = 0 a channel shall take its requests only from the request of `req[REQSEL]`; REQSEL = 126 or 127 shall never present
a request.
Cite: [RM0456 r7 §17.4.11 p.720; §17.8.11 REQSEL p.749; Table 137 pp.687-691 (0..125)]  Src: A-054, A-061, B-061,
B-062 agreed.

## GPDMA-071-shared-request-line Two channels one request line
Status: stub (v1)
Two enabled channels with the same REQSEL: the RM forbids it without error reporting; v1 serves the line by
arbitration order (each channel samples the line itself).
Cite: [RM0456 r7 §17.4.11 p.721 (Caution)]  Src: A OPEN-P6, B OPEN-R3 (no test).

## GPDMA-072-request-presence Request present at slot
Status: in (v1)
A request shall be present for a channel at slot S when the request of `req[REQSEL]` is high at S with the value the line had
before S (`derived:` the crossing of convention 1b): a line that rises at t is first seen at `next(t)`, a line lowered at t (by the requester in the instant of
the GPDMA's write or `ack`) is seen low from `next(t)`. There is no edge memory: a line already high when the channel
is enabled or resumed is a present request.
Cite: [RM0456 r7 §17.4.11 pp.720-721 (hardware request from the peripheral); external-interfaces.md §7 (event
requesters hold the request until ack; level requesters' data access clears it)]  Src: `decided` (ESC-1; replaces
A-055, A-058 and B-063, B-064, B-066, B-067 edge latching and the lost-request deviation A OPEN-A1, B OPEN-R4).

## GPDMA-073-source-request Source peripheral request
Status: in (v1)
With SWREQ = 0 and DREQ = 0 (source peripheral), every source read shall need a present request and the write of its
item follows without one; a request shall be served by one item: the next request-gated read is not offered before
the slot after the previous item's write.
Cite: [RM0456 r7 §17.8.11 DREQ p.749 ("source peripheral"); §17.4.11 p.721]  Src: A-056, B-069 agreed. Timing: the
read at the first slot with a present request (seen at `next(t_q)`), the write at the next slot (GPDMA-051-slot-offers).

## GPDMA-074-destination-request Destination peripheral request
Status: in (v1)
With SWREQ = 0 and DREQ = 1 (destination peripheral), the first source read of the block and every destination write
shall need a present request; the later source reads shall be made as GPDMA-051-slot-offers allows without a request
(prefetch up to H bytes). With word items on channels 0..11 this prefetches one item, so after the first beat each
request is served by a write at the first slot that sees it.
Cite: [RM0456 r7 §17.4.11 p.721 ("the first memory read of a ... block ... is gated by the occurrence of the
corresponding and selected hardware request. This first read request to memory is not taken into account earlier by
the arbiter"); §17.4.10 p.716 (source burst scheduled "as early as possible" by the FIFO level)]  Src: A-057 vs B-069
(no prefetch) resolved for A by the RM (CONFLICT-GPDMA-01).

## GPDMA-075-ack-pulse Acknowledge on destination write
Status: in (v1)
When the destination write of an item of a channel with SWREQ = 0 is accepted by the bus, the GPDMA shall emit one
acknowledge (`Ack`) on `req[REQSEL]` in the instant of that write; `derived:` after the write access, and no `ack`
for a failed access (GPDMA-095-source-bus-error, GPDMA-096-destination-bus-error); no `ack` for SWREQ = 1 or for a
source read.
Cite: [external-interfaces.md §7 "v1 DMA request acknowledge" ("emitted when a hardware-request beat for line n
completes (after its write)")]  Src: `decided` (ESC-1).

## GPDMA-076-inactive-no-requests Inactive channel serves no requests
Status: in (v1)
A disabled, suspended or completed channel shall not serve requests; the line stays with the requester and is
served when the channel is enabled again or resumed (GPDMA-072-request-presence).
Cite: [RM0456 r7 §17.4.2 p.694; §17.4.3 pp.695-696]  Src: A-059, B-068, B-070 agreed; B-067 (requests while
disabled lost) replaced by ESC-1.

## GPDMA-077-block-request Block request
Status: stub (v1)
With BREQ = 1 one request shall transfer a whole block (block request; lptim1_ue, lptim2_ue).
Cite: [RM0456 r7 §17.3.4 Table 138 p.691; §17.8.11 BREQ p.749]  Src: A-060, B-118 agreed.

## Arbitration

## GPDMA-080-arbitration-grant One grant per slot
Status: in (v1)
At each slot the GPDMA shall grant one offered access (GPDMA-051-slot-offers) among all channels; a channel that offers an access
and loses shall offer it again at the next slot; a channel that is disabled, suspended or waits for a request offers
none.
Cite: [RM0456 r7 §17.4.11 p.721 ("arbitrated ... versus the other simultaneous requested GPDMA transfers";
re-arbitration after each single)]  Src: A-075, B-080, B-084 agreed.

## GPDMA-081-high-priority-wins High priority wins
Status: in (v1)
An offered access of a channel with PRIO = 11 shall win over every channel with PRIO 00..10.
Cite: [RM0456 r7 §17.4.11 p.721 ("granted via a fixed-priority arbitration against any other low-priority traffic
class"); §17.8.9 PRIO p.741]  Src: A-076, B-081 agreed.

## GPDMA-082-round-robin Round-robin within priority
Status: in (v1)
Within PRIO = 11, and within each low-priority queue, offering channels shall be granted round-robin in channel
index order (after channel i the first offering channel above i, wrapping); `derived:` every round-robin pointer
starts so that the lowest index wins first.
Cite: [RM0456 r7 §17.4.11 pp.721-722 ("round-robin arbitrated")]  Src: A-077, B-082 agreed; start state is the gap.

## GPDMA-083-low-priority-queues Low-priority queues
Status: in (v1)
For PRIO 00, 01, 10 a channel of priority p shall be in queues 0..p; a second round-robin stage shall alternate
between the queues that hold an offering channel (`derived:` starting with queue 0; a queue's pointer moves only when
that queue grants). Two always-offering channels with PRIO 00 and 01 get 1 and 3 of every 4 slots; with 00 and 10,
1 and 5 of every 6; three with 00, 01, 10 get 2, 5 and 11 of every 18.
Cite: [RM0456 r7 §17.4.11 pp.721-723 (Fig. 68; example 1 "1/4", "1/6"; example 2 "1/9", "5/18", "11/18")]
Src: A-078, B-083 agreed.

## GPDMA-084-master-ports Master port routing
Status: in (v1)
The GPDMA shall make each source read of channel x on the master port that CxTR1.SAP names and each destination
write on the master port that CxTR1.DAP names (0: port 0, 1: port 1).
Cite: [RM0456 r7 §17.4.10 p.716 ("one burst from the source to the FIFO over the allocated source master port, as
defined by GPDMA_CxTR1.SAP"; "one burst from the FIFO to the destination over the allocated destination master
port, as defined by GPDMA_CxTR1.DAP"); §17.8.10 SAP p.744, DAP p.743]  Src: A-051, B-111 agreed; narrowed to SAP and
DAP ([decisions](decisions.md#master-ports-and-privilege-built-2026-11-19)): LAP is
GPDMA-086-link-transfer-port, the arbitration per port GPDMA-085-port-arbitration.

## GPDMA-085-port-arbitration Arbitration per master port
Status: stub (v1)
The GPDMA shall arbitrate the ready transfers allocated to each master port separately from those of the other port.
Cite: [RM0456 r7 §17.4.11 p.721 (a ready source or destination transfer "is arbitrated based on the channel priority
(GPDMA_CxCR.PRIO[1:0]) versus the other simultaneous requested GPDMA transfers to the same master port")]
Src: A-051, B-111 (the second half of the old GPDMA-084 text). v1: GPDMA-050-bus-slots, one access per slot over
both ports, a timing gap decided by analogy (the RM gives no cycle counts); no warning, because only the instants
of the accesses differ, and those are a gap on either port.

## GPDMA-086-link-transfer-port Linked-list load port
Status: stub (v1)
When channel x loads a linked-list item, the GPDMA shall make each 32-bit read of the load on the master port that
CxCR.LAP names, with the channel's privilege (PRIVx), and nonsecure while TZEN = 0.
Cite: [RM0456 r7 §17.4.11 p.721 (each 32-bit link read is "scheduled over the allocated master port
(GPDMA_CxCR.LAP)"); §17.8.9 LAP p.741; §17.4.15 p.728 (the load "is automatically performed with privileged
(respectively unprivileged) transfers, via the GPDMA_CxCR.LAP allocated master port"); §3.5.5 p.163 ("When a channel
is configured as nonsecure, in linked-list mode, the loading of the next linked-list data structure from memory is
performed with nonsecure transfers")]  Src: A-051, B-111 (LAP of the old GPDMA-084 text). Stub with
GPDMA-110-linked-list-mode; its warning is the LLR ≠ 0 one of GPDMA-117-stub-feature-use.

## Flags and interrupts

## GPDMA-090-sticky-flags Event flags stay set
Status: in (v1)
TCF, HTF, DTEF, ULEF, USEF, SUSPF and TOF shall stay set until cleared by CxFCR (also when the event repeats); an
event after the clear sets the flag again.
Cite: [RM0456 r7 §17.7 Table 143 p.732, p.733]  Src: A-062, B-091 agreed.

## GPDMA-091-interrupt-line-level Interrupt line level
Status: in (v1)
Interrupt line x shall be high exactly while at least one of TCF·TCIE, HTF·HTIE, DTEF·DTEIE, ULEF·ULEIE, USEF·USEIE,
SUSPF·SUSPIE, TOF·TOIE is 1 in channel x, changing in the instant of the flag or enable change; lines of different
channels are independent.
Cite: [RM0456 r7 §17.7 Table 143 p.732, p.733; §17.8.4 p.736]  Src: A-063, A-064, A-065, B-092, B-093 agreed.
Timing: items 1a, 2.

## GPDMA-092-no-ulef-tof ULEF and TOF never set
Status: in (v1)
The v1 model shall never set ULEF or TOF.
Cite: [RM0456 r7 §17.4.16 p.729 (ULEF from LLI updates); §17.4.12 p.725 (TOF from trigger overrun)]  Src: B-099 one-sided
(stub consequence of GPDMA-110-linked-list-mode, GPDMA-113-trigger-gating).

## Errors

## GPDMA-095-source-bus-error Source read bus error
Status: in (v1)
When the bus answers a source read with an error, the GPDMA shall at that instant set DTEF, clear EN, set IDLEF and
make no write of that item and no further access; `derived:` BNDT and SAR keep the values before the failed read.
Cite: [RM0456 r7 §17.4.16 "Data transfer error" p.728]  Src: A-066, B-096 agreed; register values (A OPEN-T10,
B OPEN-E1) are the gap.

## GPDMA-096-destination-bus-error Destination write bus error
Status: in (v1)
When the bus answers a destination write with an error, the GPDMA shall at that instant set DTEF, clear EN, set IDLEF
and make no further access and no `ack`; `derived:` DAR keeps its value (BNDT and SAR were advanced by the read) and
the FIFO is cleared at that instant (FIFOL = 0; end of the transfer, G-GPDMA-12).
Cite: [RM0456 r7 §17.4.16 p.728]  Src: A-066, B-097 agreed; values are the gap.

## GPDMA-097-llu-bus-error Linked-list update bus error
Status: stub (v1)
A bus error during a linked-list update shall set ULEF, clear EN and set IDLEF.
Cite: [RM0456 r7 §17.4.16 "Link transfer error" p.729]  Src: A-068 one-sided.

## Suspend, resume, reset

## GPDMA-100-suspend-active Suspend active channel
Status: in (v1)
When SUSP = 1 is written at `t_w` to an active channel, SUSP shall read 1 from `t_w`, the channel shall make no access
from `next(t_w)`, and SUSPF and IDLEF shall be set at `next(t_w)`; EN stays 1 and the FIFO content, BNDT, SAR and DAR
are kept.
Cite: [RM0456 r7 §17.4.3 p.695 ("wait for the completion of any ongoing GPDMA transfer over its master ports"); §17.8.8
FIFOL note p.739 (after a suspension FIFOL tells how much has not reached the destination); §17.8.8 IDLEF p.740]
Src: A-069, A-070 vs B-027 (finish the item's write first) resolved for A (CONFLICT-GPDMA-02). Timing: item 1b.

## GPDMA-101-resume-suspended Resume suspended channel
Status: in (v1)
When SUSP = 0 is written at `t_w` to a suspended channel, IDLEF shall read 0 from `t_w` and the channel shall offer its
next access (the pending write of a buffered item, else the next read) from `next(t_w)`; SUSPF stays set until
cleared.
Cite: [RM0456 r7 §17.4.3 p.696 (resume); Fig. 53 p.696 ("Channel state = Active")]  Src: A-071, B-030 agreed.
IDLEF on resume `derived:` (B OPEN-M1) from §17.8.8 p.740.

## GPDMA-102-abort-reset RESET aborts idle or suspended channel
Status: in (v1)
When RESET = 1 is written at `t_w` to an idle channel (EN = 0) or a suspended one, the GPDMA shall at `t_w` clear EN
and SUSP (whatever bits 2 and 0 carry), empty the FIFO, drop the channel's internal state and set IDLEF, and leave the
flags, CxCR enables and PRIO/LSM/LAP, LBAR, TR1, TR2, BR1, SAR, DAR, LLR (TR3, BR2) unchanged.
Cite: [RM0456 r7 §17.4.4 p.696 step 3 ("the reset of the FIFO, the reset of the channel internal state, the reset of
the GPDMA_CxCR.EN bit, and the reset of the GPDMA_CxCR.SUSP bit"), step 4 (software reprograms BR1/SAR/DAR);
§17.8.9 RESET/SUSP/EN p.742]  Src: A-072, A-073, B-028, B-029, B-101 agreed. Timing: item 1a.

## GPDMA-103-abort-active RESET on active channel
Status: in (v1)
`derived:` RESET = 1 written to an active channel that is not suspended shall take effect (GPDMA-102-abort-reset) when the channel
next reaches a steady state: when a suspension requested in the same or a later write completes, or when the block
ends (completion or error); until then it has no effect.
Cite: [RM0456 r7 §17.8.9 RESET p.742 ("The reset is effective when the channel is in steady state")]  Src: A-072
(immediate) vs B OPEN-S2 (open) resolved by the RM statement (CONFLICT-GPDMA-08); the deferral is the gap.

## GPDMA-104-suspend-idle SUSP on idle channel
Status: stub (v1)
SUSP = 1 written to an idle channel: stored with SUSPF not set (A OPEN-P2) or SUSPF set (A-074); RM silent.
Cite: [RM0456 r7 §17.4.3 p.695 ("suspend ... a channel still active")]  Src: A-074, B OPEN-S2 (open for promotion).

## Stubbed features

## GPDMA-110-linked-list-mode Linked-list mode
Status: stub (v1)
With LLR ≠ 0 the GPDMA shall run the linked-list mode (LSM, LAP, ULL/UT1/UT2/UB1/USA/UDA/UT3/UB2 updates, ULEF).
Cite: [RM0456 r7 §17.4.5-§17.4.9 pp.697-713; §17.8.18 p.759]  Src: A-052, B-112 agreed.

## GPDMA-111-channels-12-15-2d 2D features of channels 12 to 15
Status: stub (v1)
Channels 12..15 shall apply TR3 and BR2 offsets, SDEC/DDEC/BRSDEC/BRDDEC and BRC repetitions.
Cite: [RM0456 r7 §17.4.10 pp.714-715; §17.8.13 pp.751-753; §17.8.16-§17.8.17 pp.757-758]  Src: A-053, B-113 agreed.

## GPDMA-112-burst-beats Burst beats
Status: stub (v1)
SBL_1/DBL_1 ≠ 0 shall give bursts of SBL_1 + 1 / DBL_1 + 1 beats.
Cite: [RM0456 r7 §17.4.10 pp.713, 716-717; §17.8.10 pp.744-745]  Src: A-050, B-115 agreed.

## GPDMA-113-trigger-gating Trigger gating
Status: stub (v1)
TRIGPOL 01/10 shall gate transfers by the TRIGSEL trigger (TRIGM, memorization, TOF), and a completed transfer shall
pulse `gpdma_chx_tc` for one clock cycle.
Cite: [RM0456 r7 §17.4.12 pp.724-725; §17.3.5 Table 139 pp.691-693; §17.7 note p.732]  Src: A-012, A-079, B-117 agreed.

## GPDMA-114-packing-exchange Packing and exchange
Status: stub (v1)
PAM[1] = 1 shall pack/unpack through the FIFO; SBX, DBX, DHX shall exchange bytes/half-words.
Cite: [RM0456 r7 §17.4.10 pp.717-720; §17.8.10 pp.743-745]  Src: A-045, B-116 agreed.

## GPDMA-115-autonomous-clock Autonomous mode and Stop
Status: stub (v1)
The GPDMA shall request its clock from the RCC (autonomous mode), keep or update registers in Stop 0/1 and suspend
channels on a debug halt per DBGMCU.
Cite: [RM0456 r7 §17.3.2 p.687; §17.4.17 pp.730-731; §17.5 p.731; §17.6 Table 142 pp.731-732]  Src: A-081 one-sided.

## GPDMA-117-stub-feature-use Enable with stubbed feature
Status: in (v1)
At a valid enable whose configuration uses a stubbed feature (LLR ≠ 0, non-zero TR3/BR2/BRC/SDEC/DDEC/BRSDEC/BRDDEC
on channels 12..15, SBL_1 or DBL_1 ≠ 0, PAM[1] = 1 with sw ≠ dw, SBX/DBX/DHX that would act, TRIGPOL = 01/10,
BREQ = 1 with SWREQ = 0), the GPDMA shall emit one unimplemented-feature trace warning and run the transfer as v1
defines it without that feature (LLR, offsets and triggers ignored, singles, PAM[1] = 1 as PAM = 00, no exchange,
BREQ as a burst request).
Cite: [specs/architecture/peripheral-model.md "Warnings" (unimplemented feature); RM0456 r7 §17.8.9-§17.8.18]
Src: A OPEN-P5 + stub notes of A-045/-050/-052/-053/-079, B-112..B-118 / OPEN-U1 agreed (warning and plain
transfer; consequence of the decided warning rule and the P9/P10 precedent). SAP/DAP/LAP = 1 and PRIVx = 1 left the
conditions ([decisions](decisions.md#master-ports-and-privilege-built-2026-11-19)): SAP, DAP and PRIVx act
(GPDMA-084-master-ports, GPDMA-018-privileged-channels), LAP acts only on a linked-list load, which LLR ≠ 0 already
reports (GPDMA-086-link-transfer-port), and the register privilege protection is modeled
(GPDMA-118-privileged-field-reads, GPDMA-119-privileged-field-writes, GPDMA-124-privcfgr-unprivileged-write).

## Register privilege protection
Modeled by the human's scope decision Q27 (a)
([decisions](decisions.md#register-privilege-protection-modeled-2026-11-19)). An unprivileged access to a protected
field is a silent failure: no bus error and no trace warning [RM0456 r7 §3.6.3 p.172 ("The addressed resource follows
a silent-fail behavior, returning all zero data for read and ignoring any write"; "There is no illegal access event
generated for illegal unprivileged read and write accesses")].

## GPDMA-116-unprivileged-access-warning Unprivileged access to a privileged channel
Status: retired
Successors: GPDMA-118-privileged-field-reads, GPDMA-119-privileged-field-writes and
GPDMA-124-privcfgr-unprivileged-write. With the protection modeled, no unprivileged access differs from the RM, so no
warning is left ([decisions](decisions.md#register-privilege-protection-modeled-2026-11-19)).

## GPDMA-118-privileged-field-reads Unprivileged reads of a privileged channel
Status: in (v1)
If an unprivileged access reads a field of channel x while PRIVx = 1 (a field of channel x's registers CxLBAR..CxLLR,
CxTR3 and CxBR2, or MISR.MISx), then the GPDMA shall return 0 for that field.
Cite: [RM0456 r7 §17.4.15 p.728 ("An unprivileged read access to a register field of this channel is forced to
return 0, except for GPDMA_PRIVCFGR, GPDMA_SECCFGR, GPDMA_RCFGLOCKR"); §17.8.4 p.736 ("An unprivileged software is
restricted to read the status of unprivileged (and nonsecure) channels, other privileged bit fields returning
zero")]  Src: A-018, B-110 (the register part of the old GPDMA-018 text); promoted by Q27 (a).

## GPDMA-119-privileged-field-writes Unprivileged writes of a privileged channel
Status: in (v1)
If an unprivileged access writes a field of channel x's registers CxLBAR..CxLLR, CxTR3 or CxBR2 while PRIVx = 1,
then the GPDMA shall leave that field and the channel's state unchanged, without the trace warnings of
GPDMA-022-cr-locked-fields and GPDMA-023-config-locked-while-enabled.
Cite: [RM0456 r7 §17.4.15 p.728 ("An unprivileged write access to a register field of this channel has no impact");
§3.6.3 p.172 (silent fail, no illegal access event)]  Src: A-018, B-110 (the register part of the old GPDMA-018
text); promoted by Q27 (a). The write of PRIVCFGR is GPDMA-124-privcfgr-unprivileged-write.

## GPDMA-123-unprivileged-read-warning Warning at an unprivileged configuration read
Status: retired
Successor: GPDMA-118-privileged-field-reads. The read it warned about returns 0 as the RM says, so no warning is
left ([decisions](decisions.md#register-privilege-protection-modeled-2026-11-19)).

## GPDMA-124-privcfgr-unprivileged-write Unprivileged write of PRIVCFGR
Status: in (v1)
If an unprivileged access writes PRIVCFGR, then the GPDMA shall leave every PRIVx unchanged, for privileged and
unprivileged channels alike, without the trace warning of GPDMA-014-privcfgr-storage.
Cite: [RM0456 r7 §17.8.2 p.735 ("A write access to this register must be privileged"); §17.4.15 p.728 ("Any
channel x is a privileged or unprivileged hardware resource, as configured by a privileged agent via
GPDMA_PRIVCFGR.PRIVx"); §3.6.3 p.172 ("Any unprivileged transaction trying to access a privileged resource is
considered as illegal"; silent fail: "ignoring any write")]  Src: new (reconciler); the PRIVCFGR part of the
old GPDMA-119 text, and its open point decided
([decisions](decisions.md#register-privilege-protection-modeled-2026-11-19)).

## Machine wiring
All requirements of this section are `v1: in`, with machine tests.


## GPDMA-120-board-mapping Board mapping
Status: in (v1); Notes: machine
The U585 board shall map GPDMA1 on the AHB1 bus (no bridge) behind the RCC's gate `rcc.gpdma1_bus()`, connect `clock` to
`gpdma1_hclk`, `reset` to the system reset, `irq(x)` to NVIC 29..36 / 80..87, USART1 `rx_dma`/`tx_dma` to
`req[24]`/`req[25]` (their acknowledges unused: a level requester's data access ends its request), and TIM2/TIM3/TIM4
`upd_dma` to `req[60/65/71]`, the request to the GPDMA and the acknowledges back to the TIM's `upd_dma`
(TIM-061-dma-ack-lower).
Cite: [RM0456 r7 Table 6 p.147; Table 137 pp.688-689; Table 186 pp.914, 916; external-interfaces.md §7]
Src: A-082, B-060 agreed; ack wiring `decided` (ESC-1).

## GPDMA-121-machine-decoding Master access through machine decoding
Status: in (v1); Notes: machine
GPDMA accesses shall go through the machine's address decoding at their instant: memory, or a peripheral window
through its range's access policy and the middleware in front of it, the AHB-to-APB bridge and the RCC's gate (an 8/16-bit write to an APB register arrives as a 32-bit
write with the data duplicated); an access the bus refuses is a bus error (GPDMA-095-source-bus-error, GPDMA-096-destination-bus-error); a write into translated
code invalidates the affected blocks.
Cite: [RM0456 r7 §2.1.12 p.133; engine.md "Bus masters reaching peripheral windows"; builder-and-ports.md "Access
policies per address range" ("Applies to every bus master (CPU, DMA)")]  Src: A-083, B-052 agreed.

## GPDMA-122-s3-configurations S3 timing configurations
Status: in (v1); Notes: machine
In the S3 configurations (c = one hclk cycle; the timer's kernel clock equals hclk): S3-dma (channel 0, SWREQ,
1024 words) shall complete each block at `t_w(EN) + 2048 c`; S3-timdma (channel 1, DREQ, REQSEL 60) shall write
BSRR exactly once per TIM2 update, at `next(t_UEV)` for every update after the first of a block and at
`next(max(t_UEV, t_w(EN))) + c` for the first (the channel cannot start before its enable, GPDMA-072-request-presence..GPDMA-075-ack-pulse; the
request is seen at `next(t_UEV)`, TIM-060-dma-request-raise); no update is lost across the re-arm (the request is held until served,
so a later block's first write is at or after `next(t_UEV) + c`).
Cite: [GPDMA-052-software-request, GPDMA-072-request-presence..GPDMA-075-ack-pulse; TIM-060-dma-request-raise, TIM-061-dma-ack-lower; bench s3_dma.c, s3_timdma.c]  Src: B-072 one-sided
(consequence of the requirements cited); corrected 2026-10-22 after the board tests (`max(t_UEV, t_w(EN))`).

## Errata
ES0499 r12; both planners searched the whole sheet and found no GPDMA erratum.

- 2.2.4 GPDMA1 triggers on the RTC wakeup interrupt instead of rtc_wut_trg: excluded: triggers are stub (GPDMA-113-trigger-gating);
  add `errata.gpdma_2_2_4` at promotion.
- 2.2.26 Hang when low-power entry meets a GPDMA flash read: excluded: no low-power model (GPDMA-115-autonomous-clock).
- 2.5.x, 2.6.x PSRAM / OCTOSPI bursts and reads: excluded: no off-chip memory.
- 2.21.2 USART DMA request after DMAT clear: requester side, reflected in USART-116-dmat-clear-erratum; the GPDMA serves the level.
Counts: 0 reflected, 4 excluded (2.21.2 is reflected on the USART side).

## HAL and bench flag sequences
Every step of these flows is checked and covered by a requirement.

| Flow | Steps | Requirements |
|---|---|---|
| `HAL_DMA_Init` | CR \|= SUSP\|RESET (idle); poll CR.EN == 0; CR RMW PRIO/LAP/LSM; TR1 RMW (SSEC/DSEC kept); TR2 RMW; BR1 = 0; LLR = 0 | 102, 103, 021, 022, 025, 026, 027, 028 |
| `HAL_DMA_ConfigChannelAttributes` | PRIVCFGR RMW of PRIVx; SECCFGR RMW of SECx (secure builds only); TR1 RMW of SSEC/DSEC | 014, 013, 025, 018, 019 |
| `HAL_DMA_Start_IT` | BR1; FCR = 0x7F00; SAR; DAR; CR \|= TCIE\|DTEIE\|ULEIE\|USEIE\|TOIE (+HTIE); CR \|= EN | 023, 027, 029, 031, 024, 040, 043, 044 |
| `HAL_DMA_IRQHandler` | read MISR/SR; FCR per flag; TC: read BR1, FCR = TC\|HT, callback; error: CR \|= RESET | 016, 030, 031, 057, 058, 091, 095, 096, 102 |
| `HAL_DMA_PollForTransfer` | poll SR.IDLEF (full) or HTF; FCR = TC\|HT | 040, 057, 058, 031 |
| `HAL_DMA_Abort` / `_Abort_IT` | CR \|= SUSP (\|SUSPIE); poll SUSPF / SUSPF interrupt; CR \|= RESET; FCR = all | 100, 091, 102, 031 |
| bench `plat_dma_m2m_start` (S3-dma) | TR1 0x000A_000A; TR2 0x200; BR1 4N; SAR; DAR; LLR 0; CR 0x101; ISR FCR = 1<<8 | 025, 026, 040, 052..058, 091, 031 |
| bench `plat_timdma_start`/`_rearm` (S3-timdma) | TR1 0x0002_000A; TR2 0x43C; DAR BSRR; LLR 0; BR1 4n; SAR; CR 0x101; ISR FCR, re-arm | 070, 072..076, 057, 091, 031, 122 |
| USART DMA (HAL_UART_Transmit_DMA / Receive_DMA) | TR2 DREQ\|25 / 24; byte widths; USART raises `tx_dma`/`rx_dma` | 072..076, 051, 053 |

## Open items
- OPEN-GPDMA-H1 (scope, human veto): GPDMA-055-width-conversion makes the PAM[1] = 0 width conversions `in` without a v1 consumer
  (CONFLICT-GPDMA-06); the alternative is `stub` with the GPDMA-117-stub-feature-use warning. Decided by the human ("in"): GPDMA-055-width-conversion stays `in`.
- OPEN-TIM-H1 (TIM5 scope): [TIM requirements](../tim/spec.md#open-items).
- Promotion notes (stub only): GPDMA-071-shared-request-line (shared REQSEL), GPDMA-104-suspend-idle (SUSP on an idle channel).

## ID mapping
Planner IDs (A, B) → reconciled IDs.

A: 001→001, 002→003, 003→004, 004→004+005+027, 005→006, 006→005, 007→008, 008→009, 009→010, 010→002, 011→011, 012→113,
013→013, 014→014, 015→015, 016→016, 017→017, 018→018, 019→020, 020→021, 021→022, 022→023, 023→025, 024→026, 025→027,
026→028, 027→029, 028→007+030, 029→007+031, 030→040, 031→041, 032→043, 033..037→044, 038→045, 039→052, 040→052,
041→050, 042→053, 043→054, 044→055, 045→114, 046→056, 047→057, 048→058, 049→059, 050→112, 051→084, 052→110, 053→111,
054→052+070, 055→072, 056→073, 057→074, 058→072 (edge memory dropped, ESC-1), 059→076, 060→077, 061→070, 062→090,
063→091, 064→091, 065→091, 066→095+096, 067→062, 068→097, 069→100, 070→100, 071→101, 072→102+103, 073→102, 074→104,
075→050+080, 076→081, 077→082, 078→083, 079→113, 080→030+114, 081→115, 082→120, 083→121.
B: 001→001, 002→002, 003→002, 004→003, 005→004, 006→008, 007→005, 008→005, 009→007, 010→006, 011→009, 012→012, 013→010,
014→010, 015→040, 016→041, 017→022, 018→023, 019→024, 020→043, 021..026→044, 027→100, 028→102, 029→102, 030→101,
031→057, 032→062, 033→040+057, 040→052, 041→050+051, 042→052, 043→053, 044→056, 045→056, 046→058, 047→057, 048→059,
049→054, 050→060, 051→064, 052→121, 060→011+120, 061→070, 062→070, 063→072, 064→072, 065→073, 066→072, 067→076
(replaced), 068→076, 069→073+074, 070→076, 071→053, 072→122, 080→080, 081→081, 082→082, 083→083, 084→080, 085 dropped
(determinism is framework-wide, determinism (`4aadb1006:legacy/specs/architecture/determinism.md`); every test asserts exact sequences), 090→030,
091→031, 092→091, 093→091, 094→016, 095→017, 096→095, 097→096, 098→091+062, 099→092, 100→024, 101→102, 102→100+102
(HAL flow), 103→042, 110→013+014+015+018, 111→018+084, 112→020+110, 113→027+111, 114→061, 115→112, 116→055+114,
117→113, 118→077, 119→030.
New: 051 (FIFO derivation, from A OPEN-T1), 075, 117 (merged warnings), GPDMA-014-privcfgr-storage EN rule; split
from 018 and 084 after the master ports were built ([decisions](decisions.md#master-ports-and-privilege-built-2026-11-19)):
019, 085, 086, 116, 118, 119; split from 116 ([decisions](decisions.md#the-read-half-of-gpdma-116-2026-11-19)): 123; split from 119
([decisions](decisions.md#register-privilege-protection-modeled-2026-11-19)): 124. Retired: 116, 123.
