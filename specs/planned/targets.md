# What "correct" means

Status: reference, not a plan. O1 to O9 hold for each part that is built; CYCCNT, the RTC, and wait states are not.
Based on the [fact base](../facts/README.md) (chip, firmware, host, lessons).

## 1. What firmware can observe

Accuracy level B: the CPU spends cycles per a cost table; everything below is exact against that time model,
deterministic, and independent of how a run is sliced.

| ID | Observation | Exact means |
|---|---|---|
| O1 | the value of a register read | the value the hardware holds at the read's instant: the instruction's cycle offset in its block, not the block start |
| O2 | the side effect of an access | it happens at that access, in program order: an RDR pop, a W1C clear, COUNTFLAG cleared by its read, a write that starts an engine |
| O3 | an interrupt | it is taken at the first instruction boundary where it is pending, enabled, and of enough priority; entry and return cost per the cost model; WFI wakes at the instant |
| O4 | DMA | each beat with an effect on a peripheral happens at its instant; memory a DMA writes is in place before any master reads it; BNDT and the flags are exact when read |
| O5 | time itself | CYCCNT, SysTick, the timers, and the RTC agree with each other; time never runs backwards; a wrap-safe read sequence (CVR, CSR, CVR; hi, lo, hi) sees a consistent state |
| O6 | CPU time | each instruction costs its class's cycles plus the memory path's latency (wait states, cache hit or miss), so a delay or timeout counted in loop iterations takes as long as on silicon under that table |
| O7 | faults | precise, at the faulting instruction, with the fault the chip raises (BusFault, MemManage, SecureFault, or a silent RAZ/WI with an event) |
| O8 | outputs to the host | pin levels, serial streams, and other external outputs change at their exact instants, when something outside the machine attaches to them |
| O9 | the debugger | at a stop, the same state firmware would read at that instant, with no side effect of the debugger's own reads where the chip has none |

What is not observable, and needs no work until something observes it:
- state between two observations: a counter needs no value until it is read or until one of its events is due;
- an output nobody reads (an unread ADC channel, a PWM pin with no attachment), and a DMA's internal steps apart
  from O4;
- the order of two changes in one instant when no observer can tell them apart. Determinism still fixes one order.

From this, one principle: **work follows observations and events, not elapsed time or the number of accesses.**
Laziness is allowed everywhere, as long as each observation gives the eager result. A lazy result must keep the
time base of its creation (lesson "time and lazy evaluation").

Optimizations work at the level of single instructions and single accesses; nothing detects loops or other
patterns across instructions (T2).

## 2. Accuracy statements

- The cost table is data per core, replaceable and calibratable against hardware captures; the architecture does
  not change when it does.
- Each run gives the same result for any slicing and any engine configuration.
- Each mechanism that serves a value without calling the model (an image value, a formula) has an oracle: the same
  firmware with that mechanism off gives the same observations O1-O9.

## 3. Decisions
- T1 (human): wait states and cache timing are part of the time model, as part of the memory path's answer,
  costing nothing where the latency is 0.
- T2 (human): no poll-loop skipping; the framework itself is made fast, at the level of single instructions and
  accesses. Refined by the human ([principles](../architecture/principles.md#decisions)): optimizations across
  instructions on proven, recurring patterns are designed for, not built (`specs/planned/rebuild/execution.md` at
  `a1f645e68`, section 9).
