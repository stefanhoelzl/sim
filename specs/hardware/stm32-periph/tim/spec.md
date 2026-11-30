# TIM2/TIM3/TIM4 requirements

Model: `sim_periph_stm32::tim::Tim`
Sources: RM0456 r7 ch. 55 "General-purpose timers (TIM2/TIM3/TIM4/TIM5)" pp.2235-2348, §2.3.2 Table 6 p.149, §17.3.3
Table 137 p.689, §22.3 Table 186 p.915; SVD Keil STM32U5xx_DFP 3.2.0 `CMSIS/SVD/STM32U585.svd` (TIM3 and TIM4
`derivedFrom` TIM2); ES0499 r12; STM32CubeU5 HAL d88042d (`stm32u5xx_hal_tim.c`, `stm32u585xx.h`) as the second
opinion. Printed page = PDF page. Reconciled from the planners' extractions `extraction-a/` and `extraction-b/`.
Instances: TIM2, TIM3, TIM4: one model without parameters (`Tim::default()`); only the board wiring (base, IRQ,
GPDMA request line) tells them apart; all three are 32-bit timers [RM0456 r7 §55.3 Table 556 p.2236; HAL
`IS_TIM_32B_COUNTER_INSTANCE` lists TIM2..TIM5]. TIM5 (same chapter, 0x4000_0C00, IRQ 48, request 76) is not part of
this spec (OPEN-TIM-H1).
Read first: [global timing convention](../../stm32u585/ref/timing-convention.md),
[ports](../../../../legacy/specs/architecture/ports.md),
[DMA request acknowledge](../../../../legacy/specs/architecture/external-interfaces.md#dma-request-and-acknowledge),
[GPDMA requirements](../gpdma/spec.md), [conflicts](conflicts.md)

The TIM model is the up-counting time base of the general-purpose timers: a prescaler and a counter on the kernel
clock, update events from overflow and software, the update flag with its interrupt line, and the update DMA request,
which the GPDMA acknowledges. The v1 consumers are the bench firmware `legacy/bench/firmware/scenarios/s3_timer.c`,
`s3_multitimer.c`, and `s3_timdma.c` (through `stm32_timer_start` and `PLAT_TIMn_ACK`) and the HAL Base flows
(Init, Start_IT, Start_DMA, IRQHandler, Stop). Down and center-aligned counting, capture and compare, slave modes, and
the other channel features are stubs: their registers store values, their behavior is planned only. The GPDMA side of
the update DMA request is in the [GPDMA requirements](../gpdma/spec.md).

```text
 kernel_clock ──► prescaler ──► counter CNT ──► overflow ──┐
                  (PSC_buf)     (0..ARR_act)               ├──► UEV ──► load PSC_buf, ARR_act
 EGR.UG ───────────────────────────────────────────────────┘     │
                                                                 ├──► UIF ──► irq (while UIE = 1)
                                                                 └──► upd_dma (while UDE = 1)
                                                                        ▲
                                                           GPDMA1 Ack ──┘ lowers it
```

## Terms
- `k`: one cycle of the `kernel_clock` input (`tim2_ker_ck`; 250 ns at the reset clock tree, RCC-043-timer-clock-x1).
- `t_w`: instant of a bus write; in the tests every access is on a `k` edge.
- `P` = PSC_buf + 1 (prescaler ratio). `PSC_buf`: active prescaler value. `ARR_act`: active (shadow) auto-reload
  value. PSC and ARR are the preload registers software reads.
- `UEV`: update event. `E0`: counter-enable instant after a CEN write (TIM-022-cen-start-instant).
- DMA-requesting UEV: a UEV that sets UIF (TIM-046-ug-sets-uif, TIM-050-overflow-uev) while DIER.UDE = 1.
- Origin words, as in the [USART requirements](../usart/spec.md): `agreed`, `resolved` ([conflicts](conflicts.md)),
  `one-sided` (checked against the source), `new`, `decided` (the human's or the orchestrator's decision, named).
- `derived:` marks a detail the sources leave open, decided by the closest source statement
  ([corrections to accepted specs](../../../../.claude/agents/reconciler.md),
  the gap class); each is listed in [Gap decisions](conflicts.md#gap-decisions-derived-in-specmd-for-specshardwarecapture-queuemd-human-may-veto)
  for the [hardware-capture queue](../../capture-queue.md).
- Policies (accepted, reused): P2 (reserved bits read 0, writes ignored; SVD masks), P5, P7 (write-only registers read
  0), P8 as revised (the board's APB1 bus sits behind the AHB-to-APB bridge's middleware `ApbBridge`, so the model
  only sees 32-bit accesses; RM0456 r7 §2.1.12 p.133,
  [access path](../../../../legacy/specs/architecture/machine-description.md#access-path);
  the model tests make word accesses only), the global timing convention, TZEN = 0
  ([TZEN = 0](../../cortex-m33/ref/tzen0.md): no access check).

## Scope
- `v1: in`: the up-counting time base (prescaler, auto-reload, ARPE), update events (overflow, UG, URS, UDIS), UIF and
  the interrupt line, the update DMA request with its acknowledge, CNT, storage, reset, and access rules of every
  register, clocks, reset.
- `v1: stub` (P5: planned only; the register storage of their fields is `in`): down and center-aligned counting,
  one-pulse, slave, external clock, and trigger modes, capture and compare, TRGO, encoder, UIF remap, dithering, DMA
  burst sequencing, debug freeze, low-power modes, input selection.
- Excluded: electrical behavior; channel and ETR pins (no Pin API use in this spec); the x2 timer clock
  (RCC-062-timer-clock-x2).

## Timing (global convention, applied)
- Item 1a: effects of the access itself act in the access instant: storage of every register, SR flag clears
  (rc_w0), EGR.UG (a request register like USART RQR: CNT and prescaler clear, PSC/ARR loads, UIF; OPEN-T2, decided by
  the orchestrator, convention 1a), the UDE gate of the DMA request.
- Item 1b with the RM's documented delay taking precedence: CEN = 1 enables the counter (CNT_EN) one kernel cycle
  after the write ("CNT_EN is set one clock cycle after CEN", RM0456 r7 §55.4.3 p.2243), counted from `t_w` as the
  RCC enable delay (RCC-051-clock-enable-latency); CEN = 0 and an ARR write with ARPE = 0 act one kernel cycle after
  the write.
- Item 2: `irq` and `upd_dma` change in the instant of the flag or event.
- Order within one instant ([decisions](decisions.md#order-within-one-instant)): the bus accesses of an instant
  come first, in their order, then the hardware's changes of that instant, and each change sees what the accesses
  wrote (the simulator's convention; RM0456 r7 gives no order inside one kernel cycle). The count at an instant is
  the one the counter's form reached there, so an overflow due at `t_w` happens even when a write at `t_w` loads CNT
  (the load applies after it). The overflow's update event at `t_w` and its effects (UIF, the DMA request, the
  PSC_buf and ARR_act loads) come after every access of `t_w`: they see the UDIS, UDE, PSC, and ARR written at
  `t_w`, and an SR clear or an acknowledge at `t_w` does not remove them
  ([timelines](../../../../legacy/specs/architecture/timelines.md#details-and-edge-cases): a set by the hardware stays set
  in the clear's instant).
- A read at the instant of one of the model's own events returns the value at that instant, the event included
  (CNT 0 and UIF 1 at an overflow's instant, TIM-051-uif-set-instant).

## Ports (model API)
The port kinds are those of [ports](../../../../legacy/specs/architecture/ports.md#concepts).

| Port | Kind | v1 | Notes |
|---|---|---|---|
| `kernel_clock` | `Polled<Clock>` | in | RCC `tim2_ker_ck`..`tim4_ker_ck` (RCC-050-bus-clock-gating; APB1 timer clock RCC-043-timer-clock-x1). All counting is on its cycles. |
| `reset` | `Sampled<Reset>` | in | TIM-011-reset-input. v1 wiring: system reset; RCC `tim2_rst` at promotion of RCC-077-rstr-assert. |
| `irq` | `pub fn event(&self, e: Event) -> impl Timeline<Value = Level>` with `Event::Update` (an output) | in | the interrupt line `tim_it`, in v1 of the update event only (RM0456 r7 §55.4.2 Table 558 p.2239), TIM-054-irq-level; NVIC 45/46/47 (TIM-002-interrupt-lines). |
| `upd_dma` | `Requester<DmaRequest>` field: the request out, `fn upd_dma(&self) -> impl Timeline<Value = DmaRequest>` (requested while the line is high); the acknowledges of the GPDMA1 handshake `req[60/65/71]` in, noted, `#[on_noted(upd_dma)] fn acknowledged(&mut self, note: Note<()>)` | in | `tim_upd_dma`; held until acknowledged (TIM-060-dma-request-raise..TIM-064-ude-gating); [DMA request acknowledge](../../../../legacy/specs/architecture/external-interfaces.md#dma-request-and-acknowledge), decision ESC-1. |
| `cc1_dma`..`cc4_dma`, `trg_dma`, `trgo`, `ti*`, `etr`, `itr`, `ocref_clr`, channel pins | - | stub | not declared in v1. |

Model warnings (TIM-072-stub-control-warning) are not a port: the model reports them through its effects
(`fx.warn`), and the model harness reads them with `Harness::warnings`.
Names in the requirements: `irq` is the output `event(Event::Update)`.

### Input sampling
Each input takes a change of its source as the [input sampling](../README.md#input-sampling) rule says:

| Input | Sampling | Cite or decision | Instant against a reaction in the source's instant |
|---|---|---|---|
| `kernel_clock` | polled (clock) | TIM-021-disabled-counter-holds..TIM-033-clock-frequency-change | none |
| `reset` | framework-sampled, root clock, `k = 1` | model decision ([input sampling](../README.md#input-sampling)); TIM-011-reset-input | later by 1 ps: the reset instant `t_r` (the registers, `irq` and `upd_dma` low) is 1 ps after the line asserts. Moves `tim_011_reset_input` (the falls of `irq` and `upd_dma` at 60 c become 60 c + 1 ps). |
| the acknowledge half of `upd_dma` | polled and noted (`DV3-ack-noted`, until phase 5): TIM takes each acknowledge with its own instant | TIM-061-dma-ack-lower; [DMA request acknowledge](../../../../legacy/specs/architecture/external-interfaces.md#dma-request-and-acknowledge) (decision ESC-1); RM0456 r7 gives no synchronizer for the acknowledge | none: `upd_dma` falls in the acknowledge's instant, as TIM-061-dma-ack-lower states |

## Instances, layout, access

## TIM-001-register-windows Register windows of TIM2 to TIM4
Status: in (v1)  Conflicts: none  Test: `tim_001_bases` [machine], `tim_001_instances`
The TIM shall occupy 1 KB register blocks at 0x4000_0000 (TIM2), 0x4000_0400 (TIM3), and 0x4000_0800 (TIM4), with
secure aliases at 0x5000_0000, 0x5000_0400, and 0x5000_0800.
Cite: [RM0456 r7 §2.3.2 Table 6 p.149]  SVD: TIM2..TIM4, SEC_TIM2 baseAddress  Src: A-001, B-001 agreed.
Test level: `[machine]` for the addresses; the model tests map each instance at offset 0.

## TIM-002-interrupt-lines Interrupt line per instance
Status: in (v1)  Conflicts: none  Test: `tim_002_irq_numbers` [machine], `tim_002_irq_output`
The TIM shall drive one interrupt line per instance: TIM2 NVIC IRQ 45, TIM3 46, TIM4 47.
Cite: [RM0456 r7 §22.3 Table 186 p.915]  SVD: interrupt TIM2/TIM3/TIM4 = 45/46/47  Src: A-053, B-002 agreed.

## TIM-003-update-dma-requests Update DMA request inputs
Status: in (v1)  Conflicts: none  Test: `tim_003_dma_mapping` [machine]
The TIM shall drive GPDMA1 request input (CxTR2.REQSEL) 60, 65, and 71 with the update DMA request of TIM2, TIM3, and
TIM4. The capture/compare and trigger requests (56..59, 61..64, 66, 67..70) are not wired in v1
(TIM-084-capture-compare, TIM-085-trigger-output).
Cite: [RM0456 r7 §17.3.3 Table 137 p.689; §55.4.26 Table 571 p.2312]  Src: A-063, B-003 agreed.

## TIM-004-register-offsets Register offsets
Status: in (v1)  Conflicts: none  Test: `tim_004_offsets`
The TIM shall place CR1 0x00, CR2 0x04, SMCR 0x08, DIER 0x0C, SR 0x10, EGR 0x14, CCMR1 0x18, CCMR2 0x1C, CCER 0x20,
CNT 0x24, PSC 0x28, ARR 0x2C, CCR1 0x34, CCR2 0x38, CCR3 0x3C, CCR4 0x40, ECR 0x58, TISEL 0x5C, AF1 0x60, AF2 0x64,
DCR 0x3DC, and DMAR 0x3E0, with the SVD field layout.
Cite: [RM0456 r7 §55.5.25 Table 575 pp.2346-2348; §55.5.1-§55.5.24]  SVD: TIM2.* addressOffset  Src: A-002, B-004,
B-005 (offsets) agreed.

## TIM-005-unmodeled-offsets Other offsets read zero
Status: in (v1)  Conflicts: none  Test: `tim_005_reserved_offsets`
The TIM shall read every other offset inside the 1 KB window (0x30, 0x44..0x54, 0x68..0x3D8, 0x3E4..0x3FC) as 0 and
ignore writes to it.
Cite: [RM0456 r7 §55.5.25 Table 575 pp.2346-2348 (reserved rows)]  SVD: gaps  Src: A-003 one-sided. Policy P2.

## TIM-006-counter-width 32-bit counter registers
Status: in (v1)  Conflicts: none  Test: `tim_006_widths`
The TIM shall make CNT, ARR, and CCR1..CCR4 32 bits wide in all three instances, with the same register file and
behavior.
Cite: [RM0456 r7 §55.3 Table 556 p.2236 ("Resolution 32-bit" for TIM2..TIM5)]  SVD: TIM3/TIM4 derivedFrom TIM2
Src: A-004, B-011, B OPEN-R1 agreed (HAL `IS_TIM_32B_COUNTER_INSTANCE` agrees).

## Reset

## TIM-010-reset-values Register reset values
Status: in (v1)  Conflicts: none  Test: `tim_010_reset_values`
When the TIM is reset, the TIM shall read every register as 0 except ARR, which reads 0xFFFF_FFFF.
Cite: [RM0456 r7 §55.5.1-§55.5.24 "Reset value"; §55.5.14 p.2336]  SVD: TIM2.* resetValue  Src: A-010, B-006, B-007
agreed.

## TIM-011-reset-input Reset input restores state
Status: in (v1)  Conflicts: none  Test: `tim_011_reset_input`
When `reset` is asserted at `t_r`, the TIM shall at `t_r` return every register, the counter, the prescaler counter,
PSC_buf, ARR_act, and all flags to their reset state, lower `irq` and `upd_dma` (a held request is dropped), and stop
counting; after the release it stays stopped until CEN is written 1.
Cite: [RM0456 r7 §55.5 "Reset value" of every register; §11.3.2 p.484]  Src: A-011, B-008 agreed. Timing: whole-state
replacement in the reset reaction
([power and reset](../../../../legacy/specs/architecture/power-and-reset.md);
GPIO-015-reset-input precedent).

## TIM-012-power-on-state Power-on outputs and counter
Status: in (v1)  Conflicts: none  Test: `tim_012_power_on`
When the TIM powers on, the TIM shall hold `irq` and `upd_dma` low and the counter stopped.
Cite: [RM0456 r7 §55.5.1 p.2314 (CEN reset 0)]  Src: A-012 one-sided.

## Register storage and access

## TIM-013-cr1-fields CR1 fields
Status: in (v1)  Conflicts: none  Test: `tim_013_cr1_mask`
The TIM shall hold in CR1 DITHEN (12), UIFREMAP (11), CKD (9:8), ARPE (7), CMS (6:5), DIR (4), OPM (3), URS (2), UDIS
(1), and CEN (0) as read/write bits (mask 0x0000_1BFF), and read the other bits as 0, ignoring writes to them.
Cite: [RM0456 r7 §55.5.1 pp.2314-2315]  SVD: TIM2.CR1  Src: A-013, B-009 agreed.

## TIM-014-dier-fields DIER fields
Status: in (v1)  Conflicts: none  Test: `tim_014_dier_mask`
The TIM shall hold in DIER UIE (0), CC1IE..CC4IE (4:1), TIE (6), UDE (8), CC1DE..CC4DE (12:9), TDE (14), IDXIE (20),
DIRIE (21), IERRIE (22), and TERRIE (23) as read/write bits (mask 0x00F0_5F5F), and read the other bits as 0, ignoring
writes to them.
Cite: [RM0456 r7 §55.5.4 pp.2321-2322]  SVD: TIM2.DIER  Src: A-015, B-010 agreed.

## TIM-015-storage-registers Plain storage registers
Status: in (v1)  Conflicts: CONFLICT-TIM-02  Test: `tim_015_storage_masks`
The TIM shall make CR2, SMCR, CCMR1, CCMR2, CCER, CCR1..CCR4, ECR, TISEL, AF1, AF2, and DCR read/write storage of their
SVD fields (masks CR2 0x0200_00F8, SMCR 0x0331_FFFF, CCMR1/CCMR2 0x0101_FFFF, CCER 0x0000_BBBB, CCRx 0xFFFF_FFFF, ECR
0x07FF_00FF, TISEL 0x0F0F_0F0F, AF1 0x0003_C000, AF2 0x0007_0000, DCR 0x000F_1F1F), and read the other bits as 0,
ignoring writes to them. CCMRx is one storage for its output and input views (union mask).
Cite: [RM0456 r7 §55.5.2 p.2315, §55.5.3 p.2317, §55.5.7-§55.5.11 pp.2325-2334, §55.5.15-§55.5.23 pp.2336-2345]
SVD: TIM2.* fields  Src: A-014, B-005 resolved (CONFLICT-TIM-02: storage is `in`, P5).

## TIM-016-psc-arr-width PSC and ARR widths
Status: in (v1)  Conflicts: none  Test: `tim_016_psc_arr_cnt`
The TIM shall make PSC a 16-bit read/write register (mask 0x0000_FFFF), and ARR and CNT 32-bit read/write registers.
When software reads PSC or ARR, the TIM shall return the last value written (the preload value), also while a
different value is active.
Cite: [RM0456 r7 §55.4.3 p.2242 ("Writing to or reading from the autoreload register accesses the preload
register"); §55.5.13 p.2335; §55.5.14 p.2336]  SVD: PSC, ARR, CNT  Src: A-016, B-011, B-032 agreed.

## TIM-017-sr-fields SR fields
Status: in (v1)  Conflicts: CONFLICT-TIM-03  Test: `tim_017_sr_rc_w0`
The TIM shall hold in SR UIF (0), CC1IF..CC4IF (4:1), TIF (6), CC1OF..CC4OF (12:9), IDXF (20), DIRF (21), IERRF (22),
and TERRF (23) (mask 0x00F0_1E5F) as flags that software can only clear by writing 0 (rc_w0): a written 0 clears the
flag at `t_w`, a written 1 leaves it unchanged, and a write never sets a flag. The other bits read 0.
Cite: [RM0456 r7 §55.5.5 pp.2322-2324 (rc_w0); §55.4.29 Table 573 p.2313 ("write 0")]  SVD: TIM2.SR (read-write
without modifiedWriteValues; the RM decides the behavior, CONFLICT-TIM-03)  Src: A-017, B-061, B-085 agreed.
Timing: item 1a.

## TIM-018-sr-read-no-clear SR read does not clear
Status: in (v1)  Conflicts: none  Test: `tim_018_sr_read`
When software reads SR, the TIM shall leave every flag unchanged.
Cite: [RM0456 r7 §55.5.5 pp.2322-2324 (no read side effect is described)]  Src: B-062 one-sided.

## TIM-019-egr-reads-zero EGR reads zero
Status: in (v1)  Conflicts: none  Test: `tim_019_egr_reads_zero`
The TIM shall read EGR as 0 (write-only; its bits are self-clearing events).
Cite: [RM0456 r7 §55.5.6 pp.2324-2325 ("automatically cleared by hardware")]  SVD: EGR write-only  Src: A-005, B-012
agreed. Policy P7.

## TIM-020-dmar-passthrough DMAR outside DMA burst
Status: in (v1)  Conflicts: CONFLICT-TIM-04, G-TIM-7  Test: `tim_020_dmar_window`
`derived:` When software reads or writes DMAR outside a DMA burst, the TIM shall perform the same access to the
register at offset DCR.DBA × 4 (DMA index 0); with DBA selecting an offset that TIM-004-register-offsets does not list,
the access acts as TIM-005-unmodeled-offsets.
Cite: [RM0456 r7 §55.5.24 p.2346 ("A read or write operation to the DMAR register accesses the register located at
the address (TIMx_CR1 address) + (DBA + DMA index) x 4")]  SVD: DMAR (field named ETRSEL: SVD copy error, layout
32 bits)  Src: A-018 (reads 0) vs B-005/B-083 (storage) resolved by the RM (CONFLICT-TIM-04); index 0 is the gap.

## Counting

## TIM-021-disabled-counter-holds Disabled counter holds
Status: in (v1)  Conflicts: none  Test: `tim_021_cen0_holds`
While the counter is disabled (CEN = 0, after the instant of TIM-030-cen-stop-instant), the TIM shall not change CNT
or the prescaler counter by counting. While the counter is disabled, the TIM shall generate no overflow or UEV from
the counter.
Cite: [RM0456 r7 §55.4.3 p.2243 ("tim_cnt_ck ... is enabled only when the counter enable bit (CEN) ... is set")]
SVD: CR1.CEN  Src: A-020, B-026 agreed.

## TIM-022-cen-start-instant CEN start instant
Status: in (v1)  Conflicts: CONFLICT-TIM-01, G-TIM-1  Test: `tim_022_cen_enable`, `tim_022_count_p4`
When CEN is written 1 at `t_w` (SMS = 000), the TIM shall enable the counter at `E0 = t_w + 1 k` and not move it
before. `derived:` From `E0` the prescaler counts from its current value (0 after UG or reset), so the first increment
after a UG falls at `E0 + P·k` (CNT = j at `E0 + j·P·k`).
Cite: [RM0456 r7 §55.4.3 p.2243 ("the actual counter enable signal CNT_EN is set one clock cycle after CEN"); timing
convention item 1b (documented RM delays take precedence; counted from `t_w` as RCC-051-clock-enable-latency)]  SVD: CR1.CEN
Src: A-021 (`t_w + 2 k`) vs B-021/B-022 (`t_w + 1 k`) resolved for B (CONFLICT-TIM-01); first increment at
`E0 + P·k` is the gap (A and B agree on it).

## TIM-023-prescaler-ticks Prescaler tick period
Status: in (v1)  Conflicts: none  Test: `tim_023_prescaler_ratios`
While counting up, the TIM shall increase CNT by 1 every P cycles of `kernel_clock`, P = PSC_buf + 1 from 1 to 65536.
Cite: [RM0456 r7 §55.4.3 p.2243 ("divide the counter clock frequency by any factor between 1 and 65536"); §55.5.13
p.2335 (f_CK_CNT = f_CK_PSC / (PSC + 1))]  SVD: PSC  Src: A-022, B-028 agreed.

## TIM-024-count-up-overflow Count up and overflow
Status: in (v1)  Conflicts: none  Test: `tim_024_count_sequence`
While counting up, the TIM shall count from 0 to ARR_act, and make the tick that follows CNT = ARR_act load CNT = 0 and
be the overflow (CNT reads 0 from that tick).
Cite: [RM0456 r7 §55.4.4 p.2244 ("counts from 0 to the autoreload value ..., then restarts from 0 and generates a
counter overflow event"); Fig. 602 p.2245]  SVD: CNT, ARR  Src: A-023, B-023 agreed.

## TIM-025-overflow-period Overflow period
Status: in (v1)  Conflicts: none  Test: `tim_025_period_exact`, `tim_025_multitimer`
While PSC_buf and ARR_act are constant, the TIM shall space consecutive overflows exactly P·(ARR_act + 1) kernel cycles
apart (bench: PSC 0, ARR 39 / 99 / 249 at 4 MHz = 100 / 40 / 16 kHz).
Cite: [RM0456 r7 §55.4.4 p.2244; §55.5.13 p.2335; §55.5.14 p.2336]  Src: A-024, B-023 agreed.

## TIM-026-full-range-overflow Overflow at 0xFFFF_FFFF
Status: in (v1)  Conflicts: none  Test: `tim_026_wrap32`
While ARR_act = 0xFFFF_FFFF, the TIM shall take CNT from 0xFFFF_FFFF to 0 at the next tick (the overflow of
TIM-024-count-up-overflow).
Cite: [RM0456 r7 §55.3 Table 556 p.2236; §55.5.12 p.2335]  Src: B-024 one-sided (derived from
TIM-006-counter-width, TIM-024-count-up-overflow).

## TIM-027-arr-zero-blocked ARR zero blocks counter
Status: in (v1)  Conflicts: G-TIM-4  Test: `tim_027_arr_zero`
While ARR_act = 0, the TIM shall block the counter: no tick advances CNT and no overflow occurs. `derived:` The
prescaler keeps running; when ARR_act becomes non-zero at t, the first prescaler tick strictly after t is the next
counter tick.
Cite: [RM0456 r7 §55.5.14 p.2336 ("The counter is blocked while the autoreload value is null")]  SVD: ARR
Src: A-025, B-025 agreed; resume instant (A OPEN-R2, B OPEN-T6) is the gap.

## TIM-028-cnt-read-instant CNT read at read instant
Status: in (v1)  Conflicts: none  Test: `tim_028_cnt_read`
When software reads CNT, the TIM shall return the counter value as of the read instant (the value of the last tick at
or before it).
Cite: [RM0456 r7 §55.5.12 p.2335; Fig. 602 p.2245]  SVD: CNT  Src: A-026 one-sided (B tests the same).

## TIM-029-cnt-write CNT write
Status: in (v1)  Conflicts: G-TIM-5  Test: `tim_029_cnt_write`
When software writes CNT, the TIM shall set the counter to the written 32-bit value at `t_w` (UIFREMAP = 0: bit 31 is
a counter bit). `derived:` While counting, the next tick increments the written value and the prescaler counter is not
changed.
Cite: [RM0456 r7 §55.4.3 p.2242 ("can be written or read by software. This is true even when the counter is
running"); §55.5.12 p.2335]  SVD: CNT  Src: A-027, B-020 agreed (CEN = 0); write while running (A OPEN-R1,
B OPEN-T3) is the gap.

## TIM-030-cen-stop-instant CEN stop instant
Status: in (v1)  Conflicts: G-TIM-2  Test: `tim_030_cen_clear`
When CEN is written 0 at `t_w`, the TIM shall stop the counter at `t_w + 1 k`, with CNT keeping its value. `derived:`
A tick due at or before `t_w + 1 k` still happens; later ticks and overflows do not.
Cite: [RM0456 r7 §55.4.3 p.2243 (CNT_EN follows CEN by one clock cycle); §55.5.1 p.2315 (CEN 0: counter disabled)]
Src: A-028, B-026 agreed; the boundary tick (A OPEN-T4, B OPEN-T4 bounded) is the gap (symmetric to
TIM-022-cen-start-instant).

## TIM-031-cen-resume CEN resume keeps CNT
Status: in (v1)  Conflicts: G-TIM-3  Test: `tim_031_cen_restart`
When CEN is written 1 again, the TIM shall continue counting from the held CNT (CEN does not clear CNT). `derived:` The
prescaler counter keeps the value it had when the counter stopped.
Cite: [RM0456 r7 §55.4.3 p.2243; §55.5.12 p.2335]  Src: A-028, B-027 agreed; prescaler phase (A OPEN-T5, B OPEN-T5)
is the gap.

## TIM-032-kernel-clock-off Kernel clock off holds state
Status: in (v1)  Conflicts: none  Test: `tim_032_clock_stop`
While `kernel_clock` is off, the TIM shall hold the counter and prescaler state (no tick, no UEV), with the registers
accessible through the bus clock. When `kernel_clock` runs again, the TIM shall continue counting with the remaining
cycles.
Cite: [RM0456 r7 §55.4.1 Fig. 599 p.2237 (tim_ker_ck feeds the time base); §55.4.28 Table 572 p.2312]  Src: A-029,
B-033 agreed. Timing: counting on the kernel clock's cycles
([Clocks](../../../../legacy/specs/architecture/ports.md#clock-ports):
off freezes the cycle count).

## TIM-033-clock-frequency-change Kernel clock frequency change
Status: in (v1)  Conflicts: none  Test: `tim_033_clock_change`
When the kernel clock changes frequency while counting, the TIM shall keep the old cycle time for the elapsed cycles
and use the new one for the remaining cycles (bus clock and kernel clock are independent: for example, 1 MHz, 2 MHz,
or 8 MHz kernel clock with a 4 MHz bus clock).
Cite: [RM0456 r7 §55.4.1 Fig. 599 p.2237 (tim_pclk, tim_ker_ck); §11.4.15 p.500 (timer clock)]  Src: B-034, A-071
agreed. Timing: [Clocks](../../../../legacy/specs/architecture/ports.md#clock-ports).

## TIM-034-cnt-above-arr CNT passes ARR
Status: in (v1)  Conflicts: G-TIM-6  Test: `tim_034_wrap_past_arr`
`derived:` When a tick makes CNT pass ARR_act without being equal to it (CNT > ARR_act after an ARR change with
ARPE = 0 or a CNT write), the TIM shall count up to 0xFFFF_FFFF and wrap to 0 without an overflow or UEV, then count to
ARR_act.
Cite: [RM0456 r7 §55.4.4 p.2244 ("counts from 0 to the autoreload value ..., then restarts from 0")]  Src: A OPEN-R2,
B OPEN-T6 (both left open); gap decided (overflow = equality with ARR_act).

## Prescaler and auto-reload buffering

## TIM-040-psc-preload PSC preload at UEV
Status: in (v1)  Conflicts: none  Test: `tim_040_psc_buffered`
When software writes PSC, the TIM shall keep the running ratio and load PSC_buf from PSC at the next UEV (overflow or
UG).
Cite: [RM0456 r7 §55.4.3 p.2243 ("The new prescaler ratio is taken into account at the next update event"); Fig. 600,
601 pp.2243-2244]  SVD: PSC  Src: A-030, B-029 agreed.

## TIM-041-arr-immediate ARR write without preload
Status: in (v1)  Conflicts: G-TIM-11, G-TIM-12  Test: `tim_041_arpe0_immediate`, `tim_041_udis_suppresses_arr_transfer`, `tim_041_udis_sampled_at_transfer`, `tim_041_udis_release_keeps_arr_act`, `tim_041_arpe_release_keeps_arr_act`
While ARPE = 0 and UDIS = 0, when software writes ARR at `t_w`, the TIM shall change ARR_act at `t_w + 1 k`.
`derived:` while UDIS = 1 the transparent transfer is suppressed (the shadow register keeps its value); UDIS is
sampled at the transfer instant `t_w + 1 k`, not at `t_w`; ARR_act then keeps its value until the next UEV, also after
UDIS returns to 0 or ARPE goes 1 → 0 with ARR ≠ ARR_act (G-TIM-11, -12).
Cite: [RM0456 r7 §55.4.3 p.2242; §55.5.1 p.2314 (ARPE 0: not buffered); §55.5.1 p.2315 (UDIS: "shadow registers keep
their value"); Fig. 606 p.2247]  SVD: CR1.ARPE, CR1.UDIS, ARR
Src: A-031, B-030 agreed. Timing: item 1b.

## TIM-042-arr-preload ARR write with preload
Status: in (v1)  Conflicts: none  Test: `tim_042_arpe1_deferred`
While ARPE = 1, when software writes ARR, the TIM shall change only the preload and load ARR_act from ARR at the next
UEV.
Cite: [RM0456 r7 §55.4.3 p.2242; Fig. 607 p.2248]  SVD: CR1.ARPE  Src: A-032, B-031 agreed.

## TIM-043-uev-reload UEV loads PSC and ARR
Status: in (v1)  Conflicts: none  Test: `tim_043_uev_loads`
When an overflow UEV occurs (UDIS = 0), the TIM shall, in the UEV instant, load PSC_buf from PSC and ARR_act from ARR
and restart the prescaler counter, so the next tick is P·k (with the new P) after the UEV.
Cite: [RM0456 r7 §55.4.4 p.2244 ("When an update event occurs, all the registers are updated"); Fig. 600 p.2243
(prescaler counter restarts)]  Src: A-033, B-040 agreed.

## Update generation, URS, UDIS

## TIM-044-ug-clears-counter UG clears counter
Status: in (v1)  Conflicts: CONFLICT-TIM-05  Test: `tim_044_ug_clears`, `tim_044_ug_slow_kernel`
When EGR.UG is written 1 at `t_w` (SMS = 000, DIR = 0), the TIM shall at `t_w` set CNT to 0 and clear the prescaler
counter. While the counter is enabled, the TIM shall make the next tick fall at the P-th kernel edge after `t_w` (P
after TIM-045-ug-reloads).
Cite: [RM0456 r7 §55.5.6 UG p.2325; §55.4.4 p.2244; §55.4.5 p.2256 (UG an actual control bit)]  SVD: EGR.UG
Src: A-040, B-043 agreed. Timing: item 1a (OPEN-T2 of A and B, decided by the orchestrator).

## TIM-045-ug-reloads UG reloads PSC and ARR
Status: in (v1)  Conflicts: CONFLICT-TIM-05  Test: `tim_045_ug_loads`
When UG is written 1 while UDIS = 0, the TIM shall load PSC_buf from PSC and ARR_act from ARR at `t_w`, whatever ARPE
and URS are.
Cite: [RM0456 r7 §55.4.4 p.2244; §55.5.6 p.2325 ("generates an update of the registers"); §55.5.13 p.2335]
Src: A-041, B-044 agreed. Timing: item 1a.

## TIM-046-ug-sets-uif UG sets UIF
Status: in (v1)  Conflicts: CONFLICT-TIM-05  Test: `tim_046_ug_sets_uif`
When UG is written 1 while URS = 0 and UDIS = 0, the TIM shall set UIF at `t_w` (and TIM-054-irq-level,
TIM-060-dma-request-raise follow).
Cite: [RM0456 r7 §55.5.5 UIF p.2324 ("When CNT is reinitialized by software using the UG bit ..., if URS = 0 and
UDIS = 0")]  Src: A-042, B-045 agreed. Timing: item 1a.

## TIM-047-ug-urs-no-uif UG with URS sets no UIF
Status: in (v1)  Conflicts: CONFLICT-TIM-05  Test: `tim_047_ug_urs`
When UG is written 1 while URS = 1 and UDIS = 0, the TIM shall do TIM-044-ug-clears-counter and TIM-045-ug-reloads.
When UG is written 1 while URS = 1 and UDIS = 0, the TIM shall not set UIF, raise `irq`, or raise `upd_dma`.
Cite: [RM0456 r7 §55.4.4 p.2244 ("setting the UG bit generates an update event UEV but without setting the UIF flag
(thus no interrupt or DMA request is sent)"); §55.5.1 URS p.2315]  Src: A-043, B-046 agreed. HAL `TIM_Base_SetConfig`.

## TIM-048-ug-udis UG with UDIS
Status: in (v1)  Conflicts: CONFLICT-TIM-05  Test: `tim_048_ug_udis`
When UG is written 1 while UDIS = 1, the TIM shall clear CNT and the prescaler counter (TIM-044-ug-clears-counter).
When UG is written 1 while UDIS = 1, the TIM shall not load PSC_buf or ARR_act, set UIF, or raise `upd_dma`.
Cite: [RM0456 r7 §55.5.1 UDIS p.2315 ("the counter and the prescaler are reinitialized if the UG bit is set");
§55.4.4 p.2244]  Src: A-044, B-047 agreed.

## TIM-049-overflow-udis Overflow with UDIS
Status: in (v1)  Conflicts: none  Test: `tim_049_udis_overflow`, `tim_049_udis_write_before_overflow`
When the counter overflows while UDIS = 1, the TIM shall generate no UEV (no UIF, no load of PSC_buf/ARR_act, no DMA
request). When the counter overflows while UDIS = 1, the TIM shall still restart the counter from 0 and keep counting.
When software writes UDIS at `t_w` and the counter overflows at `t_w`, the TIM shall decide that overflow's UEV by the
written value.
Cite: [RM0456 r7 §55.4.4 p.2244 ("no update event occurs until the UDIS bit has been written to 0. However, the
counter restarts from 0")]  Src: A-045, B-042 agreed; the overflow at `t_w` follows the order within one instant
([decisions](decisions.md#order-within-one-instant)); the model test writes one kernel cycle before the overflow,
and board and firmware runs cover the write at the overflow's instant
([decisions](decisions.md#writes-before-an-update-event)).

## TIM-050-overflow-uev Overflow generates UEV
Status: in (v1)  Conflicts: none  Test: `tim_050_urs1_overflow`
When the counter overflows while UDIS = 0, the TIM shall generate a UEV in the overflow instant that sets UIF, also
while URS = 1.
Cite: [RM0456 r7 §55.5.1 URS p.2315 ("1: Only counter overflow/underflow generates an update interrupt or DMA
request"); §55.5.5 UIF p.2324]  Src: A-046, B-041, B-048 agreed.

## Update flag and interrupt

## TIM-051-uif-set-instant UIF set instant
Status: in (v1)  Conflicts: none  Test: `tim_051_uif_set_sticky`
When a UEV sets UIF, the TIM shall set UIF in the instant of that UEV (CNT reads 0 and UIF 1 from that instant) and
keep it set until software clears it (TIM-017-sr-fields). When a further UEV occurs while UIF = 1, the TIM shall leave
UIF set (nothing queued).
Cite: [RM0456 r7 §55.5.5 UIF p.2324 ("set by hardware on an update event. It is cleared by software"); Fig. 602
p.2245]  Src: A-050, B-041, B-060 agreed.

## TIM-052-uif-independent-enables UIF independent of enables
Status: in (v1)  Conflicts: none  Test: `tim_052_uif_without_enables`
The TIM shall set UIF at its UEVs whatever UIE and UDE are.
Cite: [RM0456 r7 §55.5.5 UIF p.2324; §55.4.29 Table 573 p.2313 (the enable gates only the interrupt)]  Src: B-063
one-sided.

## TIM-053-uif-clear UIF clear by SR write
Status: in (v1)  Conflicts: none  Test: `tim_053_bench_ack`
When software writes the bench ISR acknowledge `SR = 0xFFFF_FFFE` or the HAL clear `SR = ~UIF`, the TIM shall clear
UIF at `t_w` without losing a UEV at or after `t_w` (a UEV at `t_w` comes after the write and leaves UIF set).
Cite: [RM0456 r7 §55.5.5 p.2322 (rc_w0)]  Src: A-051, B-061 agreed (consumer flow of TIM-017-sr-fields); the UEV at
`t_w` follows the order within one instant ([decisions](decisions.md#order-within-one-instant)).

## TIM-054-irq-level Interrupt line level
Status: in (v1)  Conflicts: none  Test: `tim_054_irq_line`
The TIM shall drive `irq` high exactly while UIF = 1 and UIE = 1, changing it in the instant of the flag change or of
the DIER write that changes the condition.
Cite: [RM0456 r7 §55.4.29 Table 573 p.2313 (TIM_UP: UIF / UIE); §55.5.4 UIE p.2322]  Src: A-052, B-064, B-065, B-066
agreed. Timing: items 1a, 2.

## TIM-055-other-flags-never-set Other flags never set
Status: in (v1)  Conflicts: none  Test: `tim_055_other_sources`
The TIM shall never set the other interrupt sources of Table 573 (CCxIF, TIF, IDXF, DIRF, IERRF, TERRF) in v1. The
TIM shall not change `irq` when software writes their enable bits.
Cite: [RM0456 r7 §55.4.29 Table 573 p.2313]  Src: B-067, A-052 agreed (stub consequence of
TIM-084-capture-compare..TIM-086-encoder-mode).

## Update DMA request
The request is a held `DmaRequest` of a `Requester<DmaRequest>`, requested while the line `upd_dma` is high, with the
GPDMA1 acknowledges noted (decision ESC-1, the human's; `DV3-ack-noted`;
[decisions](decisions.md#the-request-type-of-upd_dma)).

## TIM-060-dma-request-raise DMA request raised at UEV
Status: in (v1)  Conflicts: CONFLICT-TIM-06  Test: `tim_060_dma_held`
When a DMA-requesting UEV occurs, the TIM shall raise `upd_dma` in the UEV instant and hold it high until
its acknowledge (TIM-061-dma-ack-lower), a clear of UDE (TIM-064-ude-gating), or the reset input (TIM-011-reset-input);
CEN = 0 does not drop it.
Cite: [RM0456 r7 §55.4.26 Table 571 p.2312 (tim_upd_dma, enable UDE); §55.5.4 UDE p.2321;
external interfaces, [DMA request acknowledge](../../../../legacy/specs/architecture/external-interfaces.md#dma-request-and-acknowledge)]
Src: A-060, B-070 agreed on the rise; the hold is `decided` (ESC-1); replaces A OPEN-D1, B OPEN-A1.

## TIM-061-dma-ack-lower DMA acknowledge lowers request
Status: in (v1)  Conflicts: CONFLICT-TIM-06, G-TIM-8  Test: `tim_061_ack`, `tim_061_ack_with_ug`
When GPDMA1 acknowledges the request at time t (an `Ack` noted on `upd_dma`), the TIM shall drop the request raised
before t and lower `upd_dma` in the acknowledge's instant. If a DMA-requesting UEV also occurs at t, before or after
the acknowledge, then the TIM shall keep that new request, so that `upd_dma` is high at the end of t and stays high
until a later acknowledge. If an acknowledge comes while the line is low, then the TIM shall take it as no effect.
Cite: [[DMA request acknowledge](../../../../legacy/specs/architecture/external-interfaces.md#dma-request-and-acknowledge) (event
requesters hold their request until the acknowledge)]  Src: `decided` (ESC-1); the same-time rule is `derived:` (a
request raised at t is not the one acknowledged at t, GPDMA-072-request-presence, GPDMA-075-ack-pulse; deterministic
whatever the order of the two events at t). It promises that the new request survives, not an unchanged history at
t: an instant that holds both shows no change, and an acknowledge in an instant of its own before the UEV's instant
at the same t shows a zero-length low at t ([decisions](decisions.md#acknowledge-and-update-event-at-one-time)).

## TIM-062-dma-request-merge DMA requests merge
Status: in (v1)  Conflicts: CONFLICT-TIM-06, G-TIM-10  Test: `tim_062_one_request`
When a DMA-requesting UEV occurs while `upd_dma` is already high, the TIM shall keep it high and add no second request.
Cite: [RM0456 r7 §55.4.26 p.2312 (one request signal per source);
[DMA request acknowledge](../../../../legacy/specs/architecture/external-interfaces.md#dma-request-and-acknowledge)]  Src: `derived:`
(one request line, no counter).

## TIM-063-dma-independent-uif DMA request independent of UIF
Status: in (v1)  Conflicts: CONFLICT-TIM-06  Test: `tim_063_independent_of_uif`
The TIM shall make the update DMA request independent of UIF and UIE: with UIF left set, every DMA-requesting UEV after
an acknowledge raises `upd_dma` again.
Cite: [RM0456 r7 §55.4.26 Table 571 p.2312 (enable UDE only); §55.4.29 Table 573 p.2313 (separate enable and clear)]
Src: A-061, B-072 agreed (HAL `HAL_TIM_Base_Start_DMA` sets only UDE; S3-timdma never clears UIF).

## TIM-064-ude-gating UDE gates DMA request
Status: in (v1)  Conflicts: CONFLICT-TIM-06, G-TIM-9  Test: `tim_064_ude`, `tim_064_ude_write_before_overflow`
While UDE = 0, the TIM shall not raise `upd_dma` at a UEV. When software sets UDE later, the TIM shall not raise
`upd_dma` for an earlier UEV. When software clears UDE at `t_w`, the TIM shall lower a held `upd_dma` at `t_w`. When
software sets UDE again, the TIM shall not restore it.
Cite: [RM0456 r7 §55.5.4 UDE p.2321 ("0: Update DMA request disabled")]  Src: A-062, B-071, B-073 agreed; the drop of
a held request is `derived:` (the enable gates the request). Timing: item 1a; a UEV at `t_w` sees the UDE written at
`t_w` (order within one instant); the model test writes one kernel cycle before the overflow, and board and firmware
runs cover the write at the overflow's instant ([decisions](decisions.md#writes-before-an-update-event)).

## Wiring, clocks, warnings

## TIM-070-board-mapping Board mapping
Status: in (v1)  Conflicts: none  Test: `tim_070_board` [machine], `tim_070_s3_timdma` [machine]  Notes: machine
The U585 board shall map TIM2/TIM3/TIM4 on the APB1 bus behind the AHB-to-APB bridge (`ApbBridge`), each behind the
RCC's gate of its enable bit (`rcc.tim2_bus()`..`rcc.tim4_bus()`, the lines `tim2_pclk..tim4_pclk`), connect `kernel_clock` to `tim2_ker_ck..tim4_ker_ck`, `reset` to the system reset, `irq` to NVIC
45/46/47, and `upd_dma` with the GPDMA1 handshake `req[60/65/71]`: the request to the GPDMA and its acknowledges
back to `upd_dma`.
Cite: [RM0456 r7 Table 6 p.149; Table 137 p.689; Table 186 p.915;
[DMA request acknowledge](../../../../legacy/specs/architecture/external-interfaces.md#dma-request-and-acknowledge);
[RCC requirements](../rcc/spec.md) RCC-050-bus-clock-gating, RCC-054-board-clock-wiring]  Src: A-053, A-063, A-070,
B-002, B-003, B ports agreed; ack wiring `decided` (ESC-1).

## TIM-071-bus-clock-off Bus clock off gating
Status: in (v1)  Conflicts: none  Test: `tim_071_bus_off` [machine]  Notes: machine
While the TIM's bus clock line `timN_pclk` is off (including the two cycles of RCC-051-clock-enable-latency), a bus
read of the TIM shall return 0 and a bus write shall leave it unchanged, without a trace warning; the RCC's gate in
front of the TIM answers such an access (RCC-054-board-clock-wiring, RCC-119-gated-access-answer).
Cite: [RM0456 r7 §11.4.24 p.503; [RCC requirements](../rcc/spec.md) RCC-054-board-clock-wiring,
RCC-119-gated-access-answer]  Src: A-070 one-sided (restates RCC-054-board-clock-wiring); revised in
[decisions](decisions.md#the-rccs-gate-in-place-of-bus_clock-2026-11-20).

## TIM-072-stub-control-warning Stubbed control trace warning
Status: in (v1)  Conflicts: none  Test: `tim_072_stub_warning`
When a register write sets a control of a stubbed behavior to a non-reset value (CR1.DIR, CR1.CMS, CR1.OPM,
CR1.UIFREMAP, CR1.DITHEN, CR2.MMS, SMCR.SMS, SMCR.ECE, any CCER.CCxE, any DIER enable other than UIE and UDE) or
writes 1 to EGR.TG or EGR.CCxG, the TIM shall emit one unimplemented-feature trace warning for that write, store the
value, and keep counting up edge-aligned without the stubbed behavior.
Cite: [[peripheral model](../../../../legacy/specs/architecture/peripheral-model.md#warnings) "Warnings"
(unimplemented feature); RM0456 r7 §55.5.1-§55.5.6]  Src: new (A OPEN-W1, B OPEN-A2: both recommend the warning);
consequence of the decided warning rule.

## Stubbed behavior
v1: stub; storage per TIM-013-cr1-fields..TIM-017-sr-fields, warning per TIM-072-stub-control-warning. The tests of
these requirements are `[stub]`: in the test plan only (P5).

## TIM-080-down-counting Down counting
Status: stub (v1)  Conflicts: none  Test: `tim_080_down_count` [stub]
While DIR = 1 (CMS = 00), the TIM shall count down from ARR_act to 0, with the UEV at the underflow; UG loads ARR_act
into the counter.
Cite: [RM0456 r7 §55.4.4 "Down-counting mode" pp.2248-2251; §55.5.6 UG p.2325]  Src: A-100, B-081 agreed.

## TIM-081-center-aligned Center-aligned counting
Status: stub (v1)  Conflicts: none  Test: `tim_081_center_aligned` [stub]
While CMS != 00, the TIM shall count center-aligned with a UEV at each end, with DIR reading the direction.
Cite: [RM0456 r7 §55.4.4 "Center-aligned mode" pp.2251-2256; §55.5.1 p.2314]  Src: A-101, B-081 agreed.

## TIM-082-one-pulse One-pulse mode
Status: stub (v1)  Conflicts: none  Test: `tim_082_one_pulse` [stub]
While OPM = 1, the TIM shall clear CEN at the next UEV.
Cite: [RM0456 r7 §55.5.1 OPM p.2315; §55.4.15 p.2278]  Src: A-102, B-081 agreed.

## TIM-083-slave-modes Slave and external clock modes
Status: stub (v1)  Conflicts: none  Test: `tim_083_slave_modes` [stub]
The TIM shall let the slave modes, external clock modes 1 and 2, trigger inputs, and the XOR input (SMCR, CR2.TI1S)
drive or gate the counter.
Cite: [RM0456 r7 §55.4.5 pp.2256-2260; §55.4.21-§55.4.22 p.2301]  Src: A-103, B-083 agreed.

## TIM-084-capture-compare Capture and compare channels
Status: stub (v1)  Conflicts: none  Test: `tim_084_capture_compare` [stub]
The TIM shall implement capture/compare channels 1..4 (input capture, output compare, PWM, CCxIF/CCxOF, CCxDE requests
56..59 and so on, EGR.CCxG, CR2.CCDS) as RM0456 r7 §55.4.6-§55.4.17 describe.
Cite: [RM0456 r7 §55.4.6-§55.4.17 pp.2260-2282; §55.5.5 p.2323; §55.5.6 p.2324]  Src: A-104, B-074, B-080, B-087
agreed.

## TIM-085-trigger-output Trigger output
Status: stub (v1)  Conflicts: none  Test: `tim_085_trgo` [stub]
The TIM shall drive `tim_trgo` per CR2.MMS, set TIF on EGR.TG, and raise the trigger DMA request with TDE.
Cite: [RM0456 r7 §55.5.2 MMS p.2316; §55.5.6 TG p.2324; Table 571 p.2312]  Src: A-105, B-074, B-083, B-087 agreed.

## TIM-086-encoder-mode Encoder mode
Status: stub (v1)  Conflicts: none  Test: `tim_086_encoder` [stub]
The TIM shall implement encoder mode and the index, direction, and error features (ECR, IDXF, DIRF, IERRF, TERRF) as
RM0456 r7 §55.4.18 describes.
Cite: [RM0456 r7 §55.4.18 pp.2282-2300; §55.5.19 p.2340]  Src: A-106, B-083 agreed.

## TIM-087-uifremap-bit31 UIF remap
Status: stub (v1)  Conflicts: none  Test: `tim_087_uifremap` [stub]
While UIFREMAP = 1, the TIM shall return a copy of UIF in CNT bit 31.
Cite: [RM0456 r7 §55.4.20 p.2301; §55.5.12 p.2335]  Src: A-107, B-082 agreed (B OPEN-R2: promote with a consumer).

## TIM-088-dithering-pattern ARR dithering pattern
Status: stub (v1)  Conflicts: none  Test: `tim_088_dithering` [stub]
While DITHEN = 1, the TIM shall use ARR[3:0] (and CCRx[3:0]) as the dithering pattern of the auto-reload value.
Cite: [RM0456 r7 §55.5.1 DITHEN p.2314; §55.5.14 p.2336]  Src: A-108, B-081 agreed.

## TIM-089-dma-burst DMA burst mode
Status: stub (v1)  Conflicts: none  Test: `tim_089_dma_burst` [stub]
When the DBSS event occurs in DMA burst mode, the TIM shall issue DBL + 1 requests and map the k-th DMAR access to the
register at CR1 + (DBA + k)·4.
Cite: [RM0456 r7 §55.4.25 pp.2311-2312; §55.5.23-§55.5.24 pp.2344-2346]  Src: A-109, B-083 agreed.

## TIM-090-debug-freeze Debug freeze
Status: stub (v1)  Conflicts: none  Test: `tim_090_debug_freeze` [stub]
When the DBGMCU freeze bit of the timer is set and the core is halted, the TIM shall stop the counter.
Cite: [RM0456 r7 §55.4.27 p.2312]  Src: A-110, B-086 agreed (v2 interface,
[internal interfaces](../../../../legacy/specs/planned/internal-interfaces.md)).

## TIM-091-low-power-modes Stop and Standby behavior
Status: stub (v1)  Conflicts: none  Test: `tim_091_stop_mode` [stub]
While in Stop mode, the TIM shall stop with its registers kept and raise no interrupt. In Standby the TIM loses its
state.
Cite: [RM0456 r7 §55.4.28 Table 572 p.2312; Table 573 p.2313]  Src: A-111, B-086 agreed.

## TIM-092-input-selection Input selection and filter clock
Status: stub (v1)  Conflicts: none  Test: `tim_092_input_selection` [stub]
The TIM shall select its inputs and the filter clock by TISEL, AF1.ETRSEL, AF2.OCRSEL, and CR1.CKD as RM0456 r7
§55.4.2 Tables 559-566 and §55.5.20-§55.5.22 describe.
Cite: [RM0456 r7 §55.4.2 pp.2238-2242; §55.5.20-§55.5.22 pp.2341-2343; §55.5.1 CKD p.2314]  Src: A-112, B-081 agreed.

## Errata (ES0499 r12; both planners searched the whole sheet)
- 2.16.1 Bidirectional break mode with short pulses: excluded: break inputs exist only on advanced-control timers.
- 2.16.2 Unexpected PWM output with ocref_clr: excluded: PWM is stub (TIM-084-capture-compare).
- 2.9.1 ADC trigger uncertainty from AHB-clocked timers: excluded: no TRGO or ADC trigger in v1
  (TIM-085-trigger-output).
- 2.2.4 RTC wake-up trigger: excluded: concerns GPDMA triggers and TIM5 inputs, not TIM2..TIM4 update or DMA.
- 2.3.2 TIMICSEL not protected by LPTIM2SEC: excluded: TIM16/TIM17/LPTIM2, TZEN = 0.
Counts: 0 reflected, 5 excluded. No `errata.tim_*` switch.

## HAL / bench flag sequences (checked, every step covered)
| Flow | Steps | Requirements |
|---|---|---|
| `HAL_TIM_Base_Init` → `TIM_Base_SetConfig` | CR1 RMW (DIR/CMS, CKD, ARPE); ARR; PSC; CR1.URS = 1; EGR.UG; CR1 = saved (URS 0) | 013, 016, 040..042, 044, 045, 047 |
| `HAL_TIM_Base_Start_IT` / `_Stop_IT` | DIER.UIE = 1; CR1.CEN = 1 / UIE = 0; CEN = 0 | 014, 022, 030, 054 |
| `HAL_TIM_IRQHandler` | read SR, DIER; UIF & UIE → `SR = ~UIF`; callback | 017, 018, 053, 054 |
| `HAL_TIM_Base_Start_DMA` / `_Stop_DMA` | GPDMA channel to ARR; DIER.UDE = 1; CEN = 1 / UDE = 0; CEN = 0 | 060..064, 030 |
| bench `stm32_timer_start` | CR1 = 0; PSC = 0; ARR = f/hz − 1; EGR = 1; SR = 0; DIER; CR1 = 1 | 010, 016, 022, 025, 030, 044..046, 017 |
| bench ISR `PLAT_TIMn_ACK` | SR = ~1u | 053 |
| S3-timdma (with GPDMA1 ch1, REQSEL 60) | UDE; one request per UEV, acknowledged by the BSRR beat | 060..063, 070; GPDMA-074-destination-request, GPDMA-075-ack-pulse |

The UG of `stm32_timer_start` acts in the access instant (TIM-046-ug-sets-uif), so the following `SR = 0` removes it;
with a UG at `t_w + 1 k` the clear would race it (the reason for the orchestrator's OPEN-T2 decision).

## Open items
- OPEN-TIM-H1 (scope, human): TIM5 is the same IP (base 0x4000_0C00, IRQ 48, REQSEL 76). Decided by the human
  ("later"): TIM5 is instanced with this model when a consumer needs it.
- Promotion notes (stub only): DMAR during a burst (TIM-089-dma-burst); UIF remap with a consumer that reads CNT
  atomically.

## ID mapping (old → new)
A: 001→001, 002→004, 003→005, 004→006, 005→019, 010→010, 011→011, 012→012, 013→013, 014→015, 015→014, 016→016,
017→017, 018→020, 020→021, 021→022, 022→023, 023→024, 024→025, 025→027, 026→028, 027→029, 028→030+031, 029→032,
030→040, 031→041, 032→042, 033→043, 040→044, 041→045, 042→046, 043→047, 044→048, 045→049, 046→050, 050→051, 051→017+053,
052→054+055, 053→002, 060→060, 061→063, 062→064, 063→003, 070→070+071, 071→033, 100→080, 101→081, 102→082, 103→083,
104→084, 105→085, 106→086, 107→087, 108→088, 109→089, 110→090, 111→091, 112→092.
B: 001→001, 002→002, 003→003, 004→004, 005→004+015, 006→010, 007→010, 008→011, 009→013, 010→014, 011→006+016, 012→019,
020→029, 021→022, 022→022+023, 023→024+025, 024→026, 025→027, 026→021+030, 027→031, 028→023, 029→040, 030→041, 031→042,
032→016, 033→032, 034→033, 040→043, 041→050+051, 042→049, 043→044, 044→045, 045→046, 046→047, 047→048, 048→050,
060→051, 061→017+053, 062→018, 063→052, 064→054, 065→054, 066→054, 067→055, 070→060, 071→064, 072→063, 073→064,
074→084+085, 080→084, 081→080+081+082+088+092, 082→087, 083→083+085+086+089, 084→014, 085→017, 086→090+091, 087→084+085.
New: 034, 061, 062, 072.
