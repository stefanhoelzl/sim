# Feature 2: the DMA patterns of open firmware

Status: design note, drafted by the lead and agreed by the human (2026-12-19); the design read's twelve findings
folded in; the phases' forms changed by the human's decision of 2026-12-25, after the interrupts milestone reached
`main`. Milestone: [dma](README.md). Its model is the connections milestone's feature 1
(`specs/planned/connections/signal-profile.md` at `caefe55d3`), whose report `sigbench` is compiled from. Its result
is what feature 3's `dmabench` is compiled from.

## Goal
The fact base records DMA only in passing: the catalog's pattern F, a channel reprogrammed per operation
(`specs/facts/firmware.md`:55), and H, hardware without the CPU, with a few rates (`firmware.md`:57); DMA2D's flag
polls (`firmware.md`:50); and how firmware learns a transfer's end (`firmware.md`:152-156). The
[concept](concept.md) rests on facts no study has counted: how often firmware touches a buffer while its transfer
runs, how often it starts a transfer, what a transfer's endpoints are, and where its buffers lie. This study counts
them, so that `dmabench`'s phases come from firmware, not from the concept or from the draft phases.

Done when the report in this directory, `dma-report.md`, has:
- **patterns:** each with where it occurs (project, file and lines, at its commit) and what the firmware and the DMA
  do, in words that name no mechanism of the concept (no watch, catch-up, lazy, or eager), so that the kernel writer's
  brief can name this section alone;
- **the milestone's questions**, each answered by patterns:
  - buffer accesses while a transfer runs: core reads of the destination (a poll on a status word, a ring read behind
    the DMA), core writes of the source ahead of the channel; counted per transfer and per unit;
  - transfers per second and their lengths, so the cost of starting one is weighed;
  - each transfer's endpoints: plain memory or a register, which register (a timer's DMAR burst, a GPIO set/reset
    register, a data register), and any transfer whose range crosses from memory into registers;
  - memory to memory against paced by a peripheral, and which peripherals pace;
  - channels running at once, and per channel its input ranges, its output, and its list descriptors;
  - how completion is observed: the transfer-complete interrupt, a poll of a flag, a poll of a RAM word, a read of the
    remaining count;
  - circular and linked-list use; list descriptors in RAM that the core writes while the channel runs;
  - source and destination widths that differ (padding, packing) and byte exchange, so that feature 7 knows whether a
    plain copy serves;
  - where DMA buffers lie against the stack and the data the core uses most (static, heap, stack, a section of their
    own);
  - DMA into memory that code later runs from (a loader, an overlay);
  - DMA2D: fills, blends, and conversions, their sizes and rates, in LVGL and STM32CubeU5's examples, and how the
    core waits for them;
- **properties:** which properties of DMA use distinguish firmware beyond the questions above, and so what `dmabench`
  must cover; the study decides them, not this note;
- **weights:** per pattern, its columns with their marks, and its votes ([Weights](#weights));
- **benchmarks and phases:** `dmabench`'s phases, each traced to patterns, with its proportion; per phase what firmware
  observes and how, and its self-check. Each phase takes the form firmware has: where its patterns' sources wait by
  an interrupt, the phase takes the interrupt, from a line of the bench peripheral into the core
  ([interrupt lines](../../architecture/interrupts.md#interrupt-lines)); where they poll, it polls. A form gets a
  kernel of its own where it holds a quarter of one program's vote, the share at which a pattern counts. The
  interrupt kernels keep the rules of `irqbench`'s
  ([benchmarks](../../architecture/benchmarks.md#irqbenchs-interrupt-kernels)): a call is whole, it takes an exact
  count of events, and what a kernel prints is fixed by counts and data, never by where an interrupt lands. Nothing
  of the study goes to the backlog's `A-irqbench-kernels`;
- **a verdict on every draft:** each draft phase kept, changed, or dropped, with its patterns: the drafts of the
  milestone file's feature 3 (the 2D unit, the worst cases), the `dma` image's phases
  ([specs/planned/bench-board.md](../bench-board.md), "The bench firmware"), and `BenchDma`'s registers there (two channels,
  4 `PCLK` cycles per beat, the descriptor layout);
- **for feature 3:** per phase, what `BenchDma` needs on QEMU with `-icount` and on Renode: a bus master in each
  competitor's C model (in QEMU, an address space the device writes through, as `make_dma`'s "downstream" link does
  for the PL081; in Renode, the system bus), its time base as one of the two of
  [specs/architecture/bench-board.md](../../architecture/bench-board.md) (the access count or the guest's
  instructions), an interrupt output of the device into each competitor's interrupt controller with a timer of the
  device at each interrupt's instant, and each checksum from the firmware's own check;
- **the milestone's uses of the phases:** a map from each item that rests on them to the phases that exercise it, or
  "none", which then goes to the human: the eager path (feature 5), the spike's flush per watch against a check in the
  context (feature 6), the break-even and the `Model` transform (feature 7), a fetch from a watched output, and the
  benchmarks without DMA against which feature 6's target is set;

and the human has agreed it. The report's last section lists what the study met that bears on the concept (a rate that
makes a mechanism's cost matter, a pattern the concept can't express), for features 4 to 7.

## Weights
As the connections study's, with what is counted changed:
- **Columns:** per pattern, transfers per second of guest time in a steady state after start-up; units per transfer
  and bytes per unit; core accesses to the transfer's buffers while it runs, per transfer and per unit, the unit of the
  legacy break-even (`FAILED_APPROACHES.md`:775-778); and the register accesses and instructions firmware spends to
  start and finish a transfer.
- Each column is measured (**[M]**) where a run counts it, from source (**[S]**) where the code bounds it (a buffer's
  size, a baud rate, a frame rate), an estimate (**[E]**) otherwise, with its derivation.
- **Votes:** the one scalar for proportions is the bytes a pattern's DMA moves per second (transfers per second times
  units per transfer times bytes per unit). Each program has one vote, split among its patterns by their share of the
  program's bytes per second; a pattern with no DMA transfer of its own (a list descriptor's write) shares its
  channel's. A pattern counts when it occurs in two projects of different kinds, or when it holds a significant share
  of one program's vote; the report states the share and why.
- **Proportions:** a phase's proportion is the votes of its patterns over the programs that have them; the report shows
  the sum, as the connections study did.

## The projects
The pinned projects of `corpus/suites.toml`, read in the subsystems that use DMA, not whole:
- **RTOS** (Zephyr, NuttX, Embassy): the DMA drivers for STM32 (Zephyr's `dma_stm32`, Embassy's `embassy-stm32`
  `dma`), the UART, SPI, I2C, and ADC drivers in their DMA modes, their async ring buffers.
- **HAL** (STM32CubeU5, MCUXpresso, nrfx, pico-sdk, ESP-IDF, MSPM0): the DMA driver, linked lists and LPBAM in
  STM32CubeU5, its DMA2D driver and examples, pico's DMA pacing and chaining, nrfx's EasyDMA.
- **Stacks** (lwIP, TinyUSB, NimBLE, FatFs): their buffers as a DMA sees them; NimBLE's nrf5x radio through EasyDMA;
  FatFs's SD drivers in DMA mode (`source/drivers/sd/sd_diskio_dma_*`).
- **Large projects** (PX4, ArduPilot, MicroPython): the serial and sensor buses in DMA mode; PX4's DShot and
  `srgbled_dma` (`platforms/nuttx/src/px4/stm/stm32_common/`); ArduPilot's `RCOutput` DShot and `shared_dma`
  (`libraries/AP_HAL_ChibiOS`), timer-paced DMA into timer registers.
- **LVGL**: its display flush and its DMA2D draw unit.

A project added only for a pattern the others lack is the human's to agree, with its reason. The fact base names VESC
for timer-paced DMA at 375 k transfers per second (`firmware.md`:57); the study proposes it only if PX4's and
ArduPilot's DShot don't show that pattern at a comparable rate.

The subsystems read go into `corpus/suites.toml` as connections' did (its header comment): for a source-only suite, on
a third line of `uses`, with the header comment extended to name this note; for Zephyr, Embassy, and STM32CubeU5, whose
`uses` names what the corpus builds, in the suite's comment.

## How
- **Prior work first:** the fact base, the legacy DMA spike behind `FAILED_APPROACHES.md`'s DMA entries
  (`FAILED_APPROACHES.md`:771-783), and any rehosting or fuzzing paper that models DMA, each cited where it bears.
- **Reading** the subsystems above for the patterns and their **[S]** bounds: a buffer size, a frame or sample rate, a
  baud rate is a constant or a configuration value in the source; an example's configuration is the representative
  value, with its source.
- **Runs only where reading leaves a weight `dmabench` depends on unbounded.** QEMU's `mps2-an505` and `mps2-an521`
  map four PL081 controllers, which none of the drivers above program, and QEMU moves a PL081 transfer whole within the
  write that enables it, so no transfer is in flight in guest time. A run can count only the instructions and register
  accesses to start and finish a transfer; every weight of a transfer in flight (core accesses while it runs, a poll
  loop's length) stays **[S]** or **[E]**. Runs use `-icount shift=6,sleep=off`, so that two runs give the same
  counts.
- **Where things go:** `dma-report.md` in this directory, its notes per kind of project and any scripts in `study/`
  beside it; nothing in product code or `x`. Downloaded build scripts run only in the dev container (`./x corpus`,
  `./x env`).

## Public API
None.

## Tests that decide "done"
None; a study. Its checks: each pattern cites its source file and lines at a commit; each weight has its marks and,
for **[M]**, its run's command; each phase traces to patterns; two runs of one program give the same counts.

## Risks
- A configured rate isn't a deployed rate; the report marks each rate's source, and the phases take the rates the
  sources agree on.
- Buffer accesses while a transfer runs depend on scheduling, which reading bounds poorly, and runs can't count them;
  where the concept's cost turns on them, the report says so, and feature 7's break-even is measured on `dmabench`,
  not taken from the report.
- No benchmark takes an interrupt from a line yet: the bench machine has no line, and the competitors' bench device
  no interrupt output ([interrupts.md](../interrupts.md#deferred)). The report says what each needs, and a spike
  measures Renode's time across sleep and its timer before feature 3's note relies on them.
- A bus master in a competitor's C model may be harder than the register blocks; the report flags each phase whose
  `BenchDma` needs more than reads and writes at its instants, and feature 3's note decides.

## What it adds
The report, its notes, and its scripts in this directory; `uses` lines and comments in `corpus/suites.toml`, and pins
only for a project the human agrees; papers in `sources/manifest.toml`; nothing in product code or `x`.
