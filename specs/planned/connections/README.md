# Milestone: connections, signals between models

Status: in planning; its concept agreed with the human (2026-12-09), the milestone read done and folded in, narrowed by
the human to internal connections (2026-12-13). Builds on [exceptions](../exceptions/README.md). Concept:
[concept.md](concept.md). Hardware facts: [signals.md](../../hardware/stm32u585/ref/signals.md).

## Goal
Models of one chip connect by signals as well as by the bus: a signal is a value of type `Level`, `Pulses`, or `Clock`
that changes at instants; a producer sets its output's value during one of its operations, and the framework delivers
the change at its instant to each consumer's reaction, or wakes the consumer through the chip's agenda at an edge of a
clock it consumes. The framework's part is the mechanism, generic over the chip; no STM32U585 or Cortex-M model is built
on it here. The benchmarks come from how open firmware uses clocks, interrupt lines, and links between peripherals, as
`membench` came from its memory patterns.

Done when:
- `sim` has signals of the value types `Level`, `Pulses`, and `Clock`: a producer's output set during one of its
  operations, the change (its instant, the value before, the value after) delivered at its instant to each consumer's
  reaction with its target's `View`, and the sample before an instant; a delivery allocates nothing
  ([concept](concept.md#signals));
- `sim::time` has exact clocks of a rational period with an anchor, and every conversion between instants, edges, and
  periods that a model needs; a core clock of 48 MHz or 120 MHz runs ([concept](concept.md#clocks));
- the chip's connections and its agenda's shape are const data of the `Chip` type, type-checked, so that a connection
  of two value types doesn't compile; the agenda's slots are run-time state ([concept](concept.md#wiring));
- a consumer subscribes on change, at edge n of a clock, or every k edges; the core is a model like every other,
  consuming its clock; its run ends at the agenda's head, and a model callback that moves a slot earlier or changes a
  signal the core consumes ends the run at the right instruction boundary
  ([concept](concept.md#timed-events-and-the-core), [the core](concept.md#the-core));
- the bench machine has bench models on signals, and `sigbench`'s kernels ([Benchmarks](#benchmarks)) run in
  `./x bench` and on the competitors with the same checksums;
- the 59 benchmarks of `bench/numbers.toml` stay within 2 %, the ISA vectors, the benchmarks' self-checks, and slicing
  pass;
- `./x gate` passes on the tip.

Out of scope: what [concept.md](concept.md#out-of-scope) leaves out, the external connections among it (pins, lines
between chips, UART TX and RX, edge lists published ahead, revisions, decoders, analog signals, gating; backlog
`A-external-connections`, [design](external-connections.md)); the NVIC, SysTick, and the SCB, which build on this
milestone (backlog `A-nvic-scb-systick`); several cores; host input to a core (backlog `A-host-input`).

## Features
Proposed; each design note may split or merge them. Features 1, 2, and 2b need no code of sim and may run beside the
other features.

| # | Feature | Builds on | Status |
|---|---|---|---|
| 1 | The signal patterns of open firmware: a study of their source, and the benchmarks' kernels ([note](signal-profile.md), [Benchmarks](#the-study)) | | done (report agreed by the human, 2026-12-09) |
| 2 | ([note](sigbench-competitors.md)) The kernels as firmware on the competitors: bench models of their own on QEMU `-icount` and Renode, the checksums agreed, as memory-access's 6a did; nothing of sim | 1 | done ([report](sigbench-competitors-report.md)) |
| 2b | `sigbench` cut to the internal kernels: K3 `serial` removed; K5 keeps its timer chain without the pin matrix; the mix's shares recomputed from the study's votes over the remaining patterns ([The kernels](#the-kernels)); the C model loses its UARTs, the matrix, and the edge list; K5's and the mix's expected lines regenerated; nothing of sim | 2 | done ([report](sigbench-competitors-report.md#feature-2b)) |
| 3 | ([note](clocks.md)) Exact clocks in `sim::time`: a rational period, an anchor, dividers on a source's grid, each edge at its instant rounded up, every comparison between instants, and the time arithmetic every model uses; the core's clock on it, its time an edge count, and `Budget`'s clock numbered from the run's first cycle; the changes to `Budget`, `Clock`, `PeriodNotWhole`, and `CortexM::new` are public API (backlog `A-clock-definitions`) | exceptions | done ([report](clocks-report.md)) |
| 4 | ([note](signals.md)) Signals and the wiring: the value types `Level`, `Pulses`, and `Clock`, a producer's output set during one of its operations, the change delivered at its instant to each consumer's input and reaction with its target's `View`, the changes of one instant in breadth-first waves, each committed before its reactions, the sample before an instant, the connections as const data of the `Chip`, type-checked, with no allocation, host code's changes at the current instant, the core as a model whose clock is an input in the chip's state; tested on toy models; `edges_before` stays design, with no user in this milestone (the human, 2026-12-13) | 3 | done ([report](signals-report.md)) |
| 5 | ([note](agenda.md)) The agenda and timed events: first a spike of leaving a block in the middle, measured on `membench-registers`, and of a reaction per change against a slot update, measured on the kernels; then one slot per model, the structure of its minimum, the timed filters (at edge n, every k edges of a clock), the run's end at its head, the check on the callback path, the order at one instant, the loop that replaces `CortexM::run_until` (backlog `A-access-reports-change`) | 4 | done ([report](agenda-report.md)) |
| 6 | Dropped (the human, 2026-12-11): `SignalDecoder<F, T>` stays design; since 2026-12-13 it is out with the external connections, and K3 with it ([concept](concept.md#conversions)) | | dropped |
| 6c | ([note](one-bench.md)) One bench machine and one test pattern for every benchmark (the human, 2026-12-14): every benchmark runs on the same bench machine in sim and on the competitors, and every benchmark's test follows one data-driven pattern (its ELF, one machine, its expected lines, its stored cycles, slicing), so adding a benchmark is an entry in one list and no change shows on one machine only | 5 | done ([report](profile-report.md)) |
| 7 | ([note](bench-models.md)) The bench models in sim for K1, K2, K4, K5's chain, and K6, and those kernels in `./x bench`, measured against the competitors | 2b, 5, 6c | done ([report](bench-models-report.md)) |
| 8 | ([note](page-table.md)) The route over many targets (the human, 2026-12-14): the slow helper's route cost on the one bench machine, membench-code's rise from feature 6c and membench-registers' from feature 7's six windows; its options (a weighted split, the memories first, a two-level route, or another) discussed with the human first, then measured side by side | 7 | done ([report](page-table-report.md)) |

## Measured
Features 1 and 2 (2026-12-09): the study agreed with the human's eight answers; `sigbench`'s seven ELFs agree on QEMU
`-icount` and Renode, 5 of 5 runs each, every share within 0.33 points of the report's. Design reads nine and eleven
findings, the Renode spike, and the diff read's six findings, all folded or fixed. The gate failed only in coverage,
`sim-vectors` `strd_immediate` aborted by the CPU watchdog at a load of 12 to 15, which passed alone; the feature
changes no crate, and the human chose to go on. Agents' time from 2026-12-09 13:20 UTC (tools/session-timing.py),
the concept's interview included: the lead 5.7 h; subagents 5.1 h, of it the reads 0.3 h and the spike 0.4 h.

Feature 2b (2026-12-13): `sigbench` cut to K1, K2, K4, K5's timer chain, and K6; the five kernels and the mix 5 of 5
on QEMU `-icount` and Renode, every share within 0.16 points; K1, K2, K4, K6 byte-identical. Diff read five findings,
fixed. The gate failed twice in coverage under a load of 15 to 18 (CPU-watchdog aborts of Rust tests it doesn't
touch), then passed on the tip (310 s).

Feature 8 (2026-12-15): the route by a flat page table of 1 KB pages and a table of functions per target, reached by
a tail call, no frame in any access helper; a page that windows share reaches the tree. Against the tree:
membench-registers −4.65 to −11.80 %, sigbench −6.14 to −8.24 %, membench-code +0.29 to +2.32 %; on the seven
route maps the worst regret 0.30 % against the tree's 28.80 %. Against `main` membench-code +5.55 to +12.21 %,
accepted as the real route's cost; the rest within 2 %. Two spikes, a survey of 45 chips' windows, design read
seventeen findings, diff read seven, fixed. `./x gate --full` passes (323 s), `./x memcheck` 1 381 tests.

On a quiet machine after feature 8 (2026-12-16): the wall-time A/B of the table against the tree passes on its five
benchmarks, by wall time and by `cycles:u`, the cycles −4.16 to +2.30 % ([report](page-table-report.md#wall-time)).
`./x bench-reference`: sigbench's six 3.6 to 8.6 times real time, 10.3 to 16.2 times as fast as QEMU `-icount` and 35
to 54 times as fast as Renode, the target met ([report](bench-models-report.md#against-the-competitors)); the
median realtime factor per family, sim against QEMU `-icount` and Renode: CoreMark 33.0 (8.2, 4.9), embench 35.0
(7.9, 4.5), membench-system 32.1 (9.0, 5.6), membench-arrays 32.8 (9.5, 5.3), membench-code 18.1 (8.8, 5.6),
membench-registers 15.2 (0.54, 0.19), irqbench 25.7 (0.16, 0.11). Sim's times against `main`'s file: median +1.8 %,
membench-code +8.2 to +16.4 %.

Feature 7 (2026-12-14 to 12-15): sigbench's six models and 21 connections on the bench machine; sim prints every
line of sigbench's expected file, its events per call equal 2b's table; the general path by a tail call (an SRAM
store 59 → 26 host instructions), delivery only where an output was set (the timer poll −25 to −36 %). Against
`main` all 59 +2.70 %, membench-code and membench-registers excepted for feature 8; sigbench about 22 host
instructions per guest cycle. The milestone's mutation run: 2 334 killed, 170 equivalent with their reasons, the
rest killed or skipped as the human agreed. Diff read eleven findings, fixed. `./x gate --full` passes,
`./x memcheck` 924 engine tests. `./x bench-reference` waits for feature 8.

Feature 6c (2026-12-14): every benchmark on the one bench machine and one data-driven test pattern over
`bench/numbers.toml`'s list; generated code equal to main's on all 59; membench-code +4.75 % to +10.62 % against
main (the slow helper's route over 53 targets), accepted for now and open; the profile's candidates 1 and 6 taken
([report](profile-report.md)). Design read thirteen findings with three of the human's answers; diff read four
findings, fixed; earlier tests changed as the human agreed. `./x gate --full` passes on the clean tip (295 s),
`./x memcheck` 906 tests. With it, sigbench's plain-QEMU guard moved into `./x bench-reference`.

Feature 5 (2026-12-13 to 12-14): the agenda and timed events; the spike missed 2 % on a chip with a slot (eager
copies, the callback path), so the human chose lazy copies and a budget of 20 host instructions per callback: CoreMark
+1.67 %, membench at most +1.83 % on a chip with a slot, callbacks +13 to +18; the 59 benchmarks' generated code
identical ([report](agenda-report.md)). Reactions measured cheaper than slot-only updates. Design read thirteen findings,
four of the human's answers; diff read nine findings, fixed, and an exact assertion restored. `./x gate` passes on the
clean tip (398 s), `./x memcheck` 896 tests.

Feature 4 (2026-12-13): signals and the wiring; the 59 windows at most +0.06 % (generated code unchanged); a change
costs about 52 host instructions per consumer unchanged and 130 changed on a toy chip ([report](signals-report.md)).
Design read thirteen findings with four of the human's answers, then breadth-first waves; diff read eight findings,
fixed; earlier tests changed as the human agreed, `u585p.rs` among them. `./x gate` passes on the clean tip (207 s),
`./x memcheck` 896 tests.

Feature 3 (2026-12-10 to 12-11): a core runs at 48 MHz and 120 MHz; the instant without a division, exact on 237 M
quotients; every one of the 59 windows +65 to +254 host instructions, `membench-registers` at 48 MHz +69 and its wall
time within noise ([report](clocks-report.md)). Design read ten findings and the human's second rounding answer
(one integer time line, in place of exact comparisons, which broke the round trip); diff read four findings, fixed;
22 files of earlier tests changed as the human agreed. `./x gate` passes on the clean tip (176 s), `./x memcheck` on
sim-engine 891 tests. Decoders and analog forms dropped from the milestone (the human). Agents' time from 2026-12-10
00:00 UTC (tools/session-timing.py): model time the lead 0.2 h, subagents 0.4 h, the reads 0.1 h; wall time counts
the nights the session waited and says nothing here.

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

### The kernels
`sigbench` after feature 2b: the study's kernels ([signal-report.md](signal-report.md#benchmarks-and-kernels)) that
connect only models of one chip. A kernel's share is its remaining patterns' votes over their sum, 7.465:

| Kernel | Patterns (votes) | Share |
|---|---|---:|
| K1 `periodic` | `time-read` 1.60 | 21.4 % |
| K2 `deadline` | `deadline-compare` 3.41, `deferred-write` 0.20 | 48.4 % |
| K4 `sampling` | `sampling-ring` 0.71, `sampling-poll` 0.305 | 13.6 % |
| K5 `chain` | `event-chain` 0.46: the timer chain, without the pin matrix | 6.2 % |
| K6 `clocks` | `clock-switch` 0.78 | 10.4 % |

K3 `serial` (a line between two UARTs) and K5's pin matrix (a replayed edge list) need external connections and wait
for `A-external-connections`.

### Targets
- The 59 benchmarks of `bench/numbers.toml` use no signal: the gate's speed check reports a rise over 2 %, the oracle of
  "costs nothing when unused".
- The milestone's benchmarks: sim faster in wall time than each competitor that runs them, as `irqbench`'s target
  ([irqbench.md](../exceptions/irqbench.md#the-target)); host instructions per wake-up, per change, and per
  callback's check reported.

## Public API
What users of the framework use changes, each item agreed word for word in its feature's note
([process](../../process/README.md#public-api)): `sim::signal` with the value types `Level`, `Pulses`, and `Clock`, and
a consumer's reaction to a change (feature 4); `sim::time`'s clocks (feature 3); how a model declares its outputs, its
inputs, its reactions, and its subscriptions to a clock's edges, and how a chip declares its connections (features 4 and
5), temporary crate interfaces until the public API for building machines, as `Target` is.

## Backlog items it takes
`A-model-connections` for connections inside a chip, `A-access-reports-change`, and `A-clock-definitions` (soc-boot);
`A-nvic-scb-systick` then depends on this milestone. The external connections are `A-external-connections`.

## Open
- The wall-time A/B of feature 8's route against the tree, on a quiet machine with `./x bench-reference`, before the
  milestone's merge ([page-table.md](page-table.md#decisions)). The route itself is settled by feature 8: a page table
  per chip type and a table of functions per target; membench-code's rise against `main` is accepted as the cost of
  the bench machine's real route (the human, 2026-12-15).

## The milestone read
On the milestone's first draft, folded into b03eb41d7 (2026-12-09): eleven findings, folded in with the human's
answers (the core is a model like every other; `Budget`'s start an edge of the anchored clock; only what the kernels
use is built).

## Files
- [concept.md](concept.md): the milestone's concept and its decisions
- [external-connections.md](external-connections.md): the design of the external connections, out of the milestone
- [signal-profile.md](signal-profile.md): feature 1's design note, the signal patterns of open firmware
- [signal-report.md](signal-report.md) and [study/](study/): feature 1's report, its patterns, kernels, and decisions,
  and the readers' notes per kind of project
- [sigbench-competitors.md](sigbench-competitors.md): feature 2's design note, sigbench on the competitors
- [clocks.md](clocks.md): feature 3's design note, exact clocks; [clocks-extremes.md](clocks-extremes.md): its worked
  values at the extremes; [clocks-report.md](clocks-report.md): its author's report, the speed measured
- [signals.md](signals.md): feature 4's design note, signals and the wiring; [signals-api.md](signals-api.md): its
  API drafts of `sim::signal`; [signals-wiring-api.md](signals-wiring-api.md): its API drafts of the wiring, the
  bus, and the core
- [agenda.md](agenda.md): feature 5's design note, the agenda and timed events; [agenda-api.md](agenda-api.md): its
  API drafts of the timed filters, the run loop, the models' slots, and the bus; [agenda-report.md](agenda-report.md):
  its measured costs, a reaction against a slot update among them, with its study
  [spikes/agenda-costs.rs](spikes/agenda-costs.rs)
- [one-bench.md](one-bench.md): feature 6c's design note, one bench machine and one test pattern for every benchmark
- [profile-report.md](profile-report.md): the milestone's profile, per mechanism, and its candidates ranked; feature
  6c takes candidates 1 and 6
- [bench-models.md](bench-models.md): feature 7's design note, the bench models of `sigbench` in sim
- [page-table.md](page-table.md): feature 8's design note, the route by a page table;
  [spikes/window-survey.md](spikes/window-survey.md) and [spikes/window-survey/](spikes/window-survey/): its survey of
  45 chips' address windows, which settled the page size, with its scripts
- [spikes/agenda-end-bit.md](spikes/agenda-end-bit.md) and [spikes/agenda-end-bit/](spikes/agenda-end-bit/): feature
  5's spike, the end bit of an access and its exit
- [spikes/renode-instant.md](spikes/renode-instant.md) and [spikes/renode-instant/](spikes/renode-instant/): feature 2's
  spike, the instant of a bus access on Renode

## Decisions
The concept's are in [concept.md](concept.md#decisions). The human's, 2026-12-09:
- A milestone of its own after exceptions. Why: interrupts, clocks, and serial lines all need it, and the NVIC's
  milestone builds on it. Since 2026-12-13, serial lines are out with the external connections.
- The benchmarks' kernels come from a study of open firmware's use of signals. Why: as `membench`, kernels from
  firmware and not from the design.

The human's, 2026-12-11:
- No decoders in this milestone: feature 6 is dropped, `SignalDecoder` stays design, and an output connects only to an
  input of its own value type. Why: a smaller first milestone; the one kernel that converts, K3, needs no reusable
  decoder, since its receiver decodes the level waveform itself, as the concept allows a consumer to. Since 2026-12-13,
  K3 is out of `sigbench`, and decoders are out with the external connections.
- No analog value type or forms in this milestone; they stay design. Why: a smaller first milestone; the one kernel
  with an analog input, K4, keeps its input table inside its converter model, as the C model of feature 2 does.
  Since 2026-12-13, analog signals are out with the external connections.

The human's, 2026-12-13:
- Internal connections only, of two value types, `Level` and `Clock`; external connections, edge lists published
  ahead, revisions, decoders, analog signals, and gating go to a later milestone (`A-external-connections`). Why:
  external connections, a UART line among them, are a concern of their own, handled separately
  ([concept](concept.md#decisions)).
- A signal is a value that changes at instants, and the one event is a change, delivered at its instant to each
  consumer's reaction with its target's `View`. Why: for levels and clocks a change event says all a revision would;
  revisions only served lines published ahead, which are external ([concept](concept.md#decisions)).
- Feature 2b cuts `sigbench` to the internal kernels, with the shares recomputed from the study's votes. Why: K3 and
  K5's pin matrix exercise external connections, which the milestone no longer builds.
- Feature 4 is rewritten to the change event; feature 5 adds the timed filters; feature 7 builds the bench models of
  the remaining kernels on 2b and 5. Why: the features follow the narrowed concept.

The human's, 2026-12-14:
- Feature 6c before feature 7: one bench machine for every benchmark, in sim and on the competitors, and one test
  pattern for every benchmark. Why: a benchmark on a machine of its own hides what a change costs the others, and three
  test shapes grew one milestone at a time; adding a benchmark becomes an entry in one list.
- Feature 8, the route over many targets, after feature 7; feature 7 is built without a route change, the route's
  cost on membench-code and membench-registers excepted from its target (2026-12-14). Why: the route's options need a
  discussion first, and two features pay for it.
- `./x bench-reference` on a quiet machine runs after feature 8, not before feature 7's merge (the human,
  2026-12-15). Why: feature 8 changes the numbers again; one run measures the milestone's last code.
