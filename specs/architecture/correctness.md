# What "correct" means

Crates: `sim`, `sim-engine`, `sim-arch-armv8m`, `sim-model-cortex-m`
Read first: [the principles](principles.md)

The simulator promises exactness against its time model. This file lists what firmware, the host, and a debugger can
observe, and what "exact" means for each. The [fact base](../facts/README.md) has the evidence behind the list.

## The observations
Accuracy level B: the CPU spends cycles per a cost table; everything below is exact against that time model,
deterministic, and independent of a run's slices.

| ID | Observation | Exact means |
|---|---|---|
| O1 | the value of a register read | the value the hardware holds at the read's instant: the instruction's cycle offset in its block, not the block start |
| O2 | the side effect of an access | it happens at that access, in program order: a pop of a data register, a W1C clear, COUNTFLAG cleared by its read, a write that starts an engine |
| O3 | an interrupt | the core takes it at the first instruction boundary where it's pending, enabled, and of enough priority; entry and return cost per the cost model; WFI wakes at the instant |
| O4 | DMA | each beat with an effect on a peripheral happens at its instant; memory a DMA writes is in place before any master reads it; the channel's count and the flags are exact when read |
| O5 | time itself | CYCCNT, SysTick, the timers, and the RTC agree with each other; time never runs backwards; a wrap-safe read sequence (value, status, value; high, low, high) sees a consistent state |
| O6 | CPU time | each instruction costs its class's cycles plus the memory path's latency (wait states, cache hit or miss), so a delay or timeout counted in loop iterations takes as long as on silicon under that table |
| O7 | faults | precise, at the faulting instruction, with the fault the chip raises (BusFault, MemManage, SecureFault, or a silent read of zero or ignored write, with an event) |
| O8 | outputs to the host | pin levels, serial streams, and other external outputs change at their exact instants, when something outside the machine attaches to them |
| O9 | the debugger | at a stop, the same state firmware would read at that instant, with no side effect of the debugger's own reads where the chip has none |

What isn't observable, and needs no work until something observes it:
- state between two observations: a counter needs no value until something reads it or one of its events is due;
- an output nobody reads (an unread ADC channel, a PWM pin with no attachment), and a DMA's internal steps apart
  from O4;
- the order of two changes in one instant when no observer can tell them apart. Determinism still fixes one order.

From this, one principle: **work follows observations and events, not elapsed time or the number of accesses.**
Any part may be lazy, as long as each observation gives the eager result. A lazy result must keep the
time base of its creation ([the lessons](../facts/lessons.md), "time and lazy evaluation").

## Guarantees
- The cost table is data per core, which hardware captures can calibrate. Another table changes no design.
- Each run gives the same result for any slicing and any engine configuration.
- Each mechanism that serves a value without calling the model has an oracle: the same firmware with that mechanism
  off gives the same observations.

## Limits
- The list holds for each part that exists. The simulator has no CYCCNT, no RTC, no wait states, and no cache.
