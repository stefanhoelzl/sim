# The principles of the simulator

Status: agreed (R44). These five principles are the design; the [fact base](../facts/README.md), the
[planned designs](../planned/README.md), and the spike reports are its evidence. No API is a contract yet. Each
feature designs the part of the framework it first needs, from these principles and the evidence, and its design
read checks it.

## Correct first
The simulator is instruction-accurate and deterministic, and everything firmware can observe is exact against the
time model ([targets.md](../planned/targets.md) O1 to O9; R2). A faster mechanism changes cost, never an observation,
and each one has an oracle: the same firmware with it off gives the same observations.

## Generic
A framework for any microcontroller-class SoC, any core ISA (RISC-V too), and the hosts x86-64 and arm64 on Linux,
macOS, and Windows (R3, R4). Chip specifics come from data and models, never from the framework.

## MMIO is a first-class concept
A peripheral access is part of the compiled code, as much as an add is: the pipeline compiles the guest's instructions
and the machine's answer to each access together, and leaving compiled code is the exception
([pipeline.md](../planned/memory-access/pipeline.md) shows how far that went).

## Measured, not assumed
A mechanism enters the design when a measurement on the workloads shows the design needs it and that it meets its
target (R10, R14). Laziness, dependency tracking, transfers, and every other mechanism the planned designs describe
come from measurements this way, when a feature first needs them; the spike reports and
[FAILED_APPROACHES.md](../../FAILED_APPROACHES.md) hold the evidence so far. A target missed while building is a
design finding, not a tuning loop.

## The guidelines hold
The coding guidelines (Open/Closed, one mechanism per concept, reuse before writing, invariants as types, the Public
API checklist, runtime hygiene), the testing guidelines, the tooling guidelines, and the writing style apply unchanged
(R11).

## How the work proceeds
Step by step (R44, R45): the process and tooling first, then the core with the compute benchmarks, then the
translator (the handler-tier milestone), then peripheral by peripheral (NVIC and SysTick, RCC and PWR, TIM, GPIO,
USART, GPDMA, FLASH and ICACHE), each adding and measuring only the part of the framework it needs.
