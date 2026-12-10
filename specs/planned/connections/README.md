# Milestone: connections, signals between models

Status: in planning; its concept agreed with the human (2026-12-09), the milestone read done and folded in. Builds on
[exceptions](../exceptions/README.md). Concept: [concept.md](concept.md). Hardware facts:
[signals.md](../../hardware/stm32u585/ref/signals.md).

## Goal
Models of one chip connect by signals as well as by the bus: a producer publishes a waveform known ahead, a decoder
converts it where the types differ, and a consumer evaluates it at its own instants and wakes through the chip's agenda
when something of its own falls due. The framework's part is the mechanism, generic over the value type and over the
chip; no STM32U585 or Cortex-M model is built on it here. The benchmarks come from how open firmware uses clocks,
interrupt lines, serial lines, and analog inputs, as `membench` came from its memory patterns.

Done when:
- `Signal<T>`, its waveform trait, the revision at an instant, and the sample before an edge are in `sim`, with the
  level and clock value types, and only the other forms the agreed kernels use ([concept](concept.md#signals));
- `sim::time` has exact clocks of a rational period with an anchor and gating, and every conversion between instants,
  edges, and periods that a model or a form needs; a core clock of 48 MHz or 120 MHz runs
  ([concept](concept.md#clocks));
- `SignalDecoder<F, T>` converts where the agreed kernels need it, on the wiring or on a consumer's input, a
  run-time reconfiguration revises from its instant, and a connection of two types with no decoder doesn't compile
  ([concept](concept.md#conversions));
- the chip's connections and its agenda's shape are const data of the `Chip` type, the agenda's slots run-time state;
  the core is a model like every other, consuming its clock; its run ends at the agenda's head, and a model callback
  that moves a slot earlier or revises a signal the core consumes ends the run at the right instruction boundary
  ([concept](concept.md#timed-events-and-the-core), [the core](concept.md#the-core));
- the bench machine has bench models on signals, and the milestone's benchmarks ([Benchmarks](#benchmarks)) run in
  `./x bench` and on the competitors with the same checksums;
- the 55 benchmarks of `bench/numbers.toml` stay within 2 %, the ISA vectors, the benchmarks' self-checks, and slicing
  pass;
- `./x gate` passes on the tip.

Out of scope: what [concept.md](concept.md#out-of-scope) leaves out; the NVIC, SysTick, and the SCB, which build on this
milestone (backlog `A-nvic-scb-systick`); several cores; host input to a core (backlog `A-host-input`).

## Features
Proposed; each design note may split or merge them. Features 1 and 2 need no code of sim and may run beside the
exceptions milestone.

| # | Feature | Builds on | Status |
|---|---|---|---|
| 1 | The signal patterns of open firmware: a study of their source, and the benchmarks' kernels ([note](signal-profile.md), [Benchmarks](#the-study)) | | done (report agreed by the human, 2026-12-09) |
| 2 | ([note](sigbench-competitors.md)) The kernels as firmware on the competitors: bench models of their own on QEMU `-icount` and Renode, the checksums agreed, as memory-access's 6a did; nothing of sim | 1 | done ([report](sigbench-competitors-report.md)) |
| 3 | Exact clocks in `sim::time`: a rational period, an anchor, gating, dividers on a source's grid, and the time arithmetic every model uses; the core's clock on it, its time an edge count, and `Budget`'s start an edge of the anchored clock, with the changes to `Budget`, `Clock`, `PeriodNotWhole`, and `CortexM::new` listed as crate interfaces (backlog `A-clock-definitions`) | exceptions | open |
| 4 | `Signal<T>` and the wiring: the waveform trait, the level and clock forms and those the kernels use, a revision, the sample before an edge, the connections as const data of the `Chip`, the core as a model; tested on toy models | 3 | open |
| 5 | The agenda and timed events: first a spike of leaving a block in the middle, measured on `membench-registers`, and of a wake per revision against a slot update, measured on the kernels; then one slot per model, the structure of its minimum, the run's end at its head, the check on the callback path, the order at one instant, the loop that replaces `CortexM::run_until` (backlog `A-access-reports-change`) | 4 | open |
| 6 | `SignalDecoder<F, T>`: the run-time decoders the kernels use on a consumer's input (`sigbench`'s serial kernel); no static decoder, which no kernel uses | 5 | open |
| 7 | The bench models in sim and the kernels in `./x bench`, measured against the competitors | 2, 5, 6 | open |

## Measured
Features 1 and 2 (2026-12-09): the study agreed with the human's eight answers; `sigbench`'s seven ELFs agree on QEMU
`-icount` and Renode, 5 of 5 runs each, every share within 0.33 points of the report's. Design reads nine and eleven
findings, the Renode spike, and the diff read's six findings, all folded or fixed. The gate failed only in coverage,
`sim-vectors` `strd_immediate` aborted by the CPU watchdog at a load of 12 to 15, which passed alone; the feature
changes no crate, and the human chose to go on. Agents' time from 2026-12-09 13:20 UTC (tools/session-timing.py),
the concept's interview included: the lead 5.7 h; subagents 5.1 h, of it the reads 0.3 h and the spike 0.4 h.

## Benchmarks

### The study
Feature 1 does for signals what memory-access's feature 1 ([firmware-profile.md](../memory-access/firmware-profile.md))
did for memory: it reads the source of open firmware, the same projects unless the study gives a reason, and reports
how firmware uses signals, in words that name no mechanism of this concept, so that the kernels come from firmware and
not from the design. The questions it answers per pattern, with its weight marked measured, from source, or estimated:
- **Clocks:** how often firmware changes a clock and why (start-up only, a low-power mode, scaling the frequency at
  run time), how many peripherals a change reaches, and which run on a kernel clock of their own.
- **Interrupt lines:** the sources and their rates in a steady state (a tick, a periodic timer, a byte received, a
  transfer complete), how often a line rises with its interrupt disabled or pending, and the work per interrupt.
- **Serial lines:** the rates and burst lengths of UART traffic, polled against interrupt- or DMA-driven, and how often
  firmware reconfigures a line's speed or format.
- **Links between peripherals:** a timer that triggers an ADC or a DMA, the EXTI, a timer that gates or clocks another;
  how firmware sets them up and how often each fires.
- **Analog inputs:** polled, triggered by a timer, or continuous with DMA; sampling rates.
- **Idle:** sleeping until a timer or a line wakes the core (a tickless idle), and how far ahead the next wake-up is.

The report proposes the benchmarks and their kernels, each kernel traced to its patterns, and the human agrees it.
Sim has no interrupt controller until the NVIC's milestone, so a kernel observes its signals by what the bench models
expose to firmware (a register a timer's model sets at its instant, a polled pending word), and the kernels on
interrupts join with the NVIC (backlog `A-irqbench-kernels`).

### Targets
- The 55 benchmarks of `bench/numbers.toml` use no signal: the gate's speed check reports a rise over 2 %, the oracle of
  "costs nothing when unused".
- The milestone's benchmarks: sim faster in wall time than each competitor that runs them, as `irqbench`'s target
  ([irqbench.md](../exceptions/irqbench.md#the-target)); host instructions per wake-up, per revision, and per
  callback's check reported.

## Public API
What users of the framework use changes, each item agreed word for word in its feature's note
([process](../../process/README.md#public-api)): `Signal<T>` and the waveform trait with its forms (feature 4);
`sim::time`'s clocks (feature 3); `SignalDecoder` (feature 6); how a model declares its outputs, its inputs, and its
wake-up, and how a chip declares its connections (features 4 and 5), temporary crate interfaces until the public API
for building machines, as `Target` is.

## Backlog items it takes
`A-model-connections`, `A-access-reports-change`, and `A-clock-definitions` (soc-boot); `A-nvic-scb-systick` then
depends on this milestone.

## Open
- A wake per revision against a revision that only updates the consumer's state and slot: the human's question
  whether `FAILED_APPROACHES.md`'s +32.7 % applies; it was legacy's mechanism, so feature 5 measures both
  ([concept](concept.md#signals)).

## The milestone read
On the milestone's first draft, folded into 3b95b5d71 (2026-12-09): eleven findings, folded in with the human's
answers (the core is a model like every other; `Budget`'s start an edge of the anchored clock; only what the kernels
use is built).

## Files
- [concept.md](concept.md): the milestone's concept and its decisions
- [signal-profile.md](signal-profile.md): feature 1's design note, the signal patterns of open firmware
- [signal-report.md](signal-report.md) and [study/](study/): feature 1's report, its patterns, kernels, and decisions,
  and the readers' notes per kind of project
- [sigbench-competitors.md](sigbench-competitors.md): feature 2's design note, sigbench on the competitors
- [spikes/renode-instant.md](spikes/renode-instant.md) and [spikes/renode-instant/](spikes/renode-instant/): feature 2's
  spike, the instant of a bus access on Renode

## Decisions
The concept's are in [concept.md](concept.md#decisions). The human's, 2026-12-09:
- A milestone of its own after exceptions. Why: interrupts, clocks, and serial lines all need it, and the NVIC's
  milestone builds on it.
- The benchmarks' kernels come from a study of open firmware's use of signals. Why: as `membench`, kernels from
  firmware and not from the design.
