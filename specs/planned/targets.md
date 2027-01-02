# What "correct" means, and the targets (steps 2 and 3)

Status: planning. Built on `facts/` (chip, firmware, host, lessons). Numbers are Ir
(callgrind instructions) on x86-64 Linux. Each target says whether it rests on a measurement, a derivation, or a
guess.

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

## 2. The cost targets

Per access pattern of the firmware catalog (facts/firmware.md section 1). "Today" is the baseline of the legacy
code; the per-access figures include the guest loop around the access.

| Pattern | Today | Target | Evidence |
|---|---|---|---|
| A flag poll, constant address | about 227 per read | at most 10 | measured: a RAM load costs 9; the legacy register image serves constant addresses inline with a kind test and a load |
| A flag poll, run-time address (HAL pointer) | about 227 | at most 30 | measured: a load served from a shadow through a stub in generated code, 30 (toy bench, without the time compare) |
| B time-base read | about 541 | at most 25 at a constant address, 45 at a run-time address | derived: A plus a load of the cycle count, a subtraction, and a scaled shift; not measured per read |
| C status re-read in an ISR | about 790-870 | as A | as A |
| D data register with a side effect | about 600 | at most 350 (was 150, restated to the mechanism's measured floor) | measured floor: a helper call returning a constant, 92 (trampoline 42, adapter 22, call 19); the model's own work on top is a guess |
| E write that acts (BSRR, CCR) | about 940 | at most 175, plus about 85 per changed connected pin (was 150, restated to the measured floor); through a net with two readers, 1 200 for one changed pin and 9 900 for 16 (the human's, 2027-01-01, `specs/planned/external-connections/README.md` at `6fec02ba8`) | as D; measured today: the register write itself 160, the rest output evaluation and bookkeeping |
| E' write that only stores | about 220 | at most 10 | as A, a store |
| H DMA memory to memory | 7 677 per 4 KB | near `memcpy`; about 9 400 per 4 KB, the core's own work included, is near enough (the human's, 2027-01-02) | measured: `dmabench-copy` |
| H DMA beat to a peripheral | about 1 075 per write | at most 2 000, 2 800, or 3 900 by kernel, the core's own work included (was 250, a guess; restated to the dma milestone's limits) | measured: a prototype's units (`specs/planned/dma/README.md` at `70e57ea9b`, "Feature 5's prototype") |
| timer interrupt, whole (S3) | 33.7 k | at most 7 k with Rust exception entry and return; 5 k with in-run stops | guess: today 6.4 k NVIC and exception, 9.2 k MMIO, 2.2 k dispatch, 11.4 k unattributed |
| block exit back to the machine | about 2 k | avoided on the common paths | guess |
| WFI until the next event | | a constant per wake | follows from event-driven time |
| compute code (S1 CoreMark, S5) | 5.3 Ir per guest cycle | no worse, with wait states and cache timing on | measured today; the added cost of T1 is a guess |
| start-up (S4) | 170 M | no worse | measured today |

Per-access numbers are the access alone (9 for a served read); the core spike's A 38, B 44, and C 18.5 are per loop
iteration with the guest's own loop around the access (RAM loop 36), so they meet the per-access targets.

### Where each target stands
A figure marked "spike" is of a throwaway form, before the mechanism was built
(`specs/planned/memory-access/spikes/core.md` at `53b89502d` has the framework-core spike's). A figure marked "built"
is of the simulator, from the doc it links.

| Pattern | Status | What settles it |
|---|---|---|
| A const, A ptr (behind the S-6 guard) | met by measurement on the proposed mechanism: 9 (mmio spike) | - |
| B time base | met: 19 linear, 9 constant (mmio spike) | - |
| C hit | met: 9 (mmio spike) | the first read after a change: framework-core spike |
| E through a net with two readers | built, met: 1 172 for one changed pin, 9 582 for 16 ([pads](../architecture/pads.md#performance)) | - |
| D, E, E' | measured (core spike): D 341 (restated target 350); E 161 unconnected, 175 with one pin, 333 with 16 (restated 175 + about 85 per changed pin); E' about 5 over a RAM store; hub 584 with interest on (fail 600) | - |
| timer interrupt | met. Built: a SysTick tick with `WFI` between 1 782, one that preempts a handler 5 389 ([interrupts](../architecture/interrupts.md#performance)). The bench patterns aren't built ([interrupts.md](interrupts.md#deferred)); spike: T 4.5 k, C 5.4 k, T3 4.1 k, G 4.6 k, J 4.4 k, 3 run ends each | the patterns T, C, T3, G, and J on the built simulator |
| H periph | restated to the limits of the dma milestone: a unit that a request line paces at most 2 000 in `dmabench-periph`, 2 800 in `message-irq`, and 3 900 in `message-poll`, the core's own work included. Built, met: about 1 700, 2 500, and 3 700 ([masters](../architecture/masters.md#performance)) | - |
| H mem | met (the human's, 2027-01-02). Built: about 9.4 k per 1 024 words, the window of `dmabench-copy` in `bench/numbers.toml` over its units, the core's own work included; `memcpy` takes about 6 k (core spike) | - |
| block exit, WFI | follow from the agenda; 3 run ends per interrupt measured | - |
| compute without wait states | met (backend, pinned, flags spikes) | - |
| compute with wait states and the cache | unmeasured; the lesson gives 3 to 5 Ir per block for a cache check | the FLASH and ICACHE features, each before its plan |
| start-up (S4) | restated: at most +6.1 % against legacy on S4 and +2.9 % on `hello` at the interpreter threshold of 8, +1 % at 70 (startup spike), instead of "no worse" | - |
| F, G, I to M, `config` | proposed for the human with the design: G, I, J within the interrupt target (G 4.6 k, J 4.4 k measured); F at most 25 k per 16-byte transfer and F list at most 20 k per block (21 k and 18 k measured); K, L, M, and `config` with their features (the memory and DMA features, the MPU question) | the human, with the design |

How the targets are derived:
- 88 % of firmware read sites read a value that only an event or a CPU write changes (facts/firmware.md section 1),
  so such a read can cost what a memory load costs, if the value is in place before the read (O1 by the value plus
  its expiry).
- Only accesses with an effect (O2) need model code. Today's cost is mostly routing and bookkeeping (580 of about
  900 Ir); the route is static per address region (facts/chip.md section 4), so it can be resolved when the block is
  translated.

## 3. Accuracy statements

- The cost table is data per core, replaceable and calibratable against hardware captures; the architecture does
  not change when it does.
- Each run gives the same result for any slicing, any number of compile workers, and any engine configuration.
- Each mechanism that serves a value without calling the model (an image value, a formula) has an oracle: the same
  firmware with that mechanism off gives the same observations O1-O9.

## 4. Decisions
- T1 (human): wait states and cache timing are part of the time model, as part of the memory path's answer,
  costing nothing where the latency is 0.
- T2 (human): no poll-loop skipping; the framework itself is made fast, at the level of single instructions and
  accesses. Refined by the human ([principles](../architecture/principles.md#decisions)): optimizations across
  instructions on proven, recurring patterns are designed for, not built (`specs/planned/rebuild/execution.md` at
  `a1f645e68`, section 9).
- T3: each target marked "guess" gets a spike in the concept phase, before the human agrees to the concept.

## 5. What the facts already suggest for step 4 (hypotheses, not decisions)
History: these hypotheses went into the design, partly changed (the notes cited are in `specs/planned/memory-access/`
at `53b89502d`): route and configuration (pipeline.md P3), register kinds (model-api.md views and timelines), pushing
changes (replaced: views are pulled and served, model-api.md), event-driven time (advance.md, now.md), DMA bulk
(model-api.md "Transfers").

- The route of an access is resolved when the block is translated, from the address region; a change of a run-time
  configuration (clock gate, MPU, security) is rare and invalidates the affected blocks instead of being checked per
  access.
- Each register has a kind derived from its SVD and its spec: storage, value with an expiry, time formula, read
  effect, or acts. The JIT serves the first three inline; only the last two call the model.
- Models push changes at their events (into the value the JIT reads) instead of answering every read; tracking is
  per register word, not per field cell.
- Time is event-driven: a value with its expiry, and the run's deadline lowered in place when an event becomes due,
  so most interrupts need no block exit.
- DMA moves data in bulk where nothing observes the beats, and per beat where a beat has an effect.
