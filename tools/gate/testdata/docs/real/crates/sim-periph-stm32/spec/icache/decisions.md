# ICACHE decisions

The decisions behind the [ICACHE requirements](spec.md): the human's scope and timing decisions, and the planner's
decisions that the sources settle. The planner worked on the item "FLASH and ICACHE in acceptance boot" (v1.1).

## Human decision
- D-ICACHE-1 (human, 2026-10-25, option (a) only): control and status registers only; caching is transparent (no
  timing, no cache behavior). Applied throughout; the [Out of scope](spec.md#out-of-scope-option-a) section of the
  spec lists what is excluded.
- D-ICACHE-2 (human, 2026-10-25, "keep immediate unless the RM requires otherwise"): every invalidate (after reset,
  CACHEINV = 1, EN 1 -> 0) completes in the instant that starts it. The RM does not require a duration: it names only
  the flag transitions BUSYF 1 -> 0 and BSYENDF 0 -> 1 [RM0456 r7 §8.4.2 p.367, §8.4.5 p.369, §8.4.11 p.374].
  Consequence: BUSYF is never 1 on a bus read; ICACHE_SR reads 0x2 from the first access after reset, although the
  register table lists the reset value 0x1 [§8.7.2 p.377], which is the state during the post-reset invalidate. Polls
  the boot path does (Zephyr `wait_for_icache`: BUSYF == 0 then clear BSYENDF; HAL `WaitForInvalidateComplete`: skip
  when BUSYF == 0, clear BSYENDF; HAL `Disable` and Zephyr disable: EN == 0) all pass at their first read.

## Planner decisions
- D-ICACHE-3: the RM text beats the SVD where they differ; here they agree on every reset value and access (CR 0x4, SR
  0x1, IER/FCR 0, monitors 0, CRRx 0x200; SR and the monitors read-only, FCR write-only, CACHEINV write-only). The SVD
  reset value of SR is 0x1 and the model deviates from it on purpose (D-ICACHE-2); both the RM table and the SVD give
  0x1.
- D-ICACHE-4: the ICACHE has no reset or enable bit in the RCC (a text search of RM ch. 11 finds none; the boot scope
  review lists none), so the reset source is the system reset. The chapter says only "when the ICACHE reset signal is
  released" [§8.4.2 p.367]. Decided (human 2026-10-29, C5): the reset source follows the model-wide policy
  (untested).
- D-ICACHE-5: `SR` after a CACHEINV with BSYENDF already 1 stays 1 (set again). The RM defines BSYENDF only as set at
  the end of a procedure and cleared by CBSYENDF; the tests clear it first, as HAL and Zephyr do.
- D-ICACHE-6 (decided, human 2026-10-29, C1): tests use `sim_periph_stm32::icache::Icache::new()`, a `reset` input port
  (kind `Reset`), and an `irq` output port (kind `Level`), named after the RCC and TIM models. Behavior is unaffected
  by other names.
- D-ICACHE-7: unmapped offsets: policy `RazWi` with a warning (as
  [D-FLASH-3](../flash/decisions.md#planner-decisions)).
- D-ICACHE-8 (decided, human 2026-10-29, C3): writing `EN` = 0 while `EN` is already 0 starts no invalidate
  (ICACHE-013-disable-invalidate is the 1 -> 0 transition only). Spec text, untested.
- D-ICACHE-9 (decided, human 2026-10-29, C4): an ignored `WAYSEL` write while `EN` = 1 records a trace warning (as USART
  P1); the `ICACHE_CRRx` lock covers BASEADDR and REMAPADDR only (ICACHE-022-crr-address-lock); REN, RSIZE, MSTSEL, and
  HBURST stay writable. Spec text, untested.
