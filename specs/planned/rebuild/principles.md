# Rebuild: principles

Status: agreed direction of the rebuild (R44). These five principles are the design; everything else in this
directory is evidence: the facts, the spike reports, and the drafts that explored and measured mechanisms. No API is a
contract yet. Each feature designs the part of the framework it first needs, from these principles and the evidence,
and its own review checks it.

## 1. Correct first
The simulator is instruction-accurate and deterministic, and everything firmware can observe is exact against the
time model (targets.md O1 to O9; R2). A faster mechanism changes cost, never an observation, and each one has an
oracle: the same firmware with it off gives the same observations.

## 2. Generic
A framework for any microcontroller-class SoC, any core ISA (RISC-V too), and the hosts x86-64 and arm64 on Linux,
macOS, and Windows (R3, R4). Chip specifics come from data and models, never from the framework.

## 3. MMIO is a first-class concept
A peripheral access is part of the compiled code, as much as an add is: the pipeline compiles the guest's instructions
and the machine's answer to each access together, and leaving compiled code is the exception (pipeline.md is the
evidence of how far that went).

## 4. Measured, not assumed
A mechanism enters the design when a measurement on the workloads shows it is needed and that it meets its target
(R10, R14). Laziness, dependency tracking, transfers, the interpreter tier, and every other mechanism the drafts
describe are derived from measurements this way, when a feature first needs them; the spike reports in `spikes/` are
the evidence so far. A target missed while building is a design finding, not a tuning loop.

## 5. The guidelines hold
The coding guidelines (Open/Closed, one mechanism per concept, reuse before writing, invariants as types, the Public
API checklist, runtime hygiene), the testing guidelines, the tooling guidelines, and the writing style apply unchanged
(R11).

## How the work proceeds
Step by step (R44, R45): the "process and tooling" milestone first, in full (the cleanup, the agent files, the
build tooling, the gate); then the core, the CoreMark milestone, measuring where the core gains performance; then
peripheral by peripheral (NVIC and SysTick, RCC and PWR, TIM, GPIO, USART, GPDMA, FLASH and ICACHE), each adding and
measuring only the part of the framework it needs.
