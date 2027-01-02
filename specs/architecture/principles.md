# The principles of the simulator

Status: agreed. These five principles are the design; the [fact base](../facts/README.md), the
[planned designs](../planned/README.md), and the spike reports are its evidence. No API is a contract yet. Each
feature designs the part of the framework it first needs, from these principles and the evidence, and its design
read checks it.

## Correct first
The simulator is instruction-accurate and deterministic, and everything firmware can observe is exact against the
time model ([targets.md](../planned/targets.md) O1 to O9). A faster mechanism changes cost, never an observation,
and each one has an oracle: the same firmware with it off gives the same observations.

## Generic
A framework for any microcontroller-class SoC, any core's architecture (RISC-V too), and the hosts x86-64 and arm64 on
Linux, macOS, and Windows. Chip specifics come from data and models, never from the framework.

## MMIO is a first-class concept
A peripheral access is part of the compiled code, as much as an add is: the pipeline compiles the guest's instructions
and the machine's answer to each access together, and leaving compiled code is the exception
(`specs/planned/memory-access/pipeline.md` at `53b89502d` shows how far that went).

## Measured, not assumed
A mechanism enters the design when a measurement on the workloads shows the design needs it and that it meets its
target. Laziness, dependency tracking, transfers, and every other mechanism the planned designs describe come from
measurements this way, when a feature first needs them; the spike reports and
[FAILED_APPROACHES.md](../../FAILED_APPROACHES.md) hold the evidence so far. A target missed while building is a
design finding, not a tuning loop.

## The guidelines hold
The coding guidelines (Open/Closed, one mechanism per concept, reuse before writing, invariants as types, the Public
API checklist, runtime hygiene), the testing guidelines, the tooling guidelines, and the writing style apply unchanged.

## How the work proceeds
Step by step: the process and tooling first, then the core with the compute benchmarks, then the translator (the
handler-tier milestone), then peripheral by peripheral (NVIC and SysTick, RCC and PWR, TIM, GPIO, USART, GPDMA, FLASH
and ICACHE), each adding and measuring only the part of the framework it needs.

## Decisions
The human's, each with the reason the human gave, where there is one.
- The simulator is rebuilt from first principles, from how the SoC and firmware work, not from the legacy code;
  that code is reference only, at `4aadb1006:legacy/`. Why: a prototype with no users is free to change anything.
- Timing is level B: a cost per instruction class, from a table that a core model supplies and a calibration can adjust,
  and everything firmware observes (register values at read, interrupt boundaries, DMA beats, protocol timing) exact
  against it.
- Wait states and cache timing are part of the time model.
- The hosts are x86-64 and arm64 on Linux, macOS, and Windows; the speed checks measure on x86-64 Linux only.
  Consequences: no host faults or signals for MMIO, W^X-safe code generation, an engine page size independent of the
  host. aarch64 waits behind the x86-64 translator (handler-tier (`specs/planned/handler-tier/README.md` at `983c36404`)).
- Speed counts only the execution thread: its instructions, every time it waits, and compiling on it. Why: whatever can
  run on another core runs there, so compile speed matters only through how long the thread runs slower code or waits.
- Optimizations work on single instructions and accesses; one across instructions comes only for a pattern proven common
  and recurring, matched by meaning, exact on a miss, with its own oracle; the design names where such a pass sits, and
  nobody builds one before the human picks a candidate. Why: loop and poll detection is a heuristic.
- A target that rests on a guess gets a spike before the human agrees its design; a speed target stands only with a
  plan to reach it, and the speed check reports a rise over 2 %. Why: no churn chasing numbers: the design shows by
  measurement that it meets them.
- The design allows for several guest cores and for compiling ahead on workers; no feature builds them yet.
