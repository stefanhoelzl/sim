# Global timing convention: "no hidden latency"

Applies wherever a reference manual leaves an exact instant open. Approved by the human at the Phase 0
checkpoint (2026-10-16). All planners, reconcilers and peripheral models follow it; tests assert only what
the RM fixes plus this convention.

1. Register access → effect (split decided 2026-10-21, human):
   a. Effects of the access itself act in the access instant: flag clears by a clear register or W1C bits
      (e.g. USART ICR, RCC CICR), status changes the RM ties to a data-register access (TDR write clears
      TXE/TC, RDR read pops and clears RXNE), request-register flag effects (e.g. USART RQR), and pure
      acknowledge flags (e.g. USART TEACK/REACK). Reason: the register interface does them during the access
      (RM0456 p.2766 "Writing to the transmit data register always clears the TXE bit"); a later effect would
      break polling firmware whenever the kernel clock is slower than the bus.
   b. Behavior of the peripheral's logic takes effect at the next kernel-clock cycle after the write
      (starting a transmission, applying a configuration, switching a clock): the write crosses from the bus
      clock domain into the kernel clock domain. Documented RM delays (e.g. RCC enables: 2 bus-clock cycles)
      take precedence.
2. Flag → interrupt / DMA request line: same cycle as the flag; no extra delay.
3. Protocol events (bit / character reception): at the sample point the RM defines (e.g. USART RXNE right
   after the stop-bit center samples).
4. Time-based events (idle detection, timeouts): counted from the end of the triggering event, exactly by
   the length the RM defines (e.g. USART IDLE after one frame of idle line after the last stop bit).
5. Queued data (FIFOs): status/error flags of a character apply when it reaches the head of the queue.
6. Hardware captures override the convention: a measured instant becomes a documented deviation with
   evidence ([specs/hardware/capture-queue.md](../../capture-queue.md)).

USART instance: crates/sim-periph-stm32/spec/usart/conflicts.md T1–T8 follow this convention (all "rec." options).
