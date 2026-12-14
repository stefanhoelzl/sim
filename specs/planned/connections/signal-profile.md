# Feature 1: the signal patterns of open firmware

Status: design note, drafted by the lead (2026-12-09); the design read's nine findings folded in
([Changes after the design read](#changes-after-the-design-read)). Milestone: [connections](README.md). Its model is
memory-access's feature 1 ([firmware-profile.md](../memory-access/firmware-profile.md)), whose report
([study/report.md](../memory-access/study/report.md)) the `membench` benchmarks are compiled from. Its result is what
this milestone's benchmarks are compiled from.

## Goal
The fact base [facts/firmware.md](../../facts/firmware.md) records how firmware touches peripherals: its catalog of
access patterns (the timer-tied control loop G and hardware without the CPU H, `firmware.md`:56-57), its idle behavior
(Zephyr's tickless kernel, Cube's 1 kHz SysTick with no WFI, `firmware.md`:84-122), and the legacy S3 benchmarks'
interrupt rates (`firmware.md`:41-42). It doesn't say how firmware uses signals between blocks as such: how often
clocks change, which lines rise how often, which peripheral drives another, how far ahead a core's next wake-up lies.
This study fills that for the benchmarks, so that their kernels come from firmware, not from [the concept](concept.md).

Done when the report in this directory, `signal-report.md`, has:
- **patterns:** each with where it occurs (project, file, commit) and what the firmware and the hardware do, in words
  that name no mechanism of the concept (no signal, waveform, revision, decoder, or agenda), so that the kernel writer's
  brief can name this section alone;
- **the questions of the milestone**, each answered by patterns ([The study](README.md#the-study)): clocks, interrupt
  lines, serial lines, links between peripherals, analog inputs, and idle;
- **properties:** which properties of signal use distinguish firmware (rates, how far ahead a change is known, how many
  blocks one change reaches, how often a block's configuration changes while it runs), and so what the benchmarks must
  cover; the study decides them, not this note;
- **weights:** per pattern, its rate and its work per event, each with its mark, and its votes ([Weights](#weights));
- **benchmarks and kernels:** the proposed benchmarks, their kernels and proportions, each kernel traced to patterns;
  per kernel, what firmware observes and how, and whether its result depends on guest time. Every kernel of this
  milestone reaches its self-check with no exception and no `WFI`: sim has no interrupt controller in this milestone
  (it is part of the core model, `A-nvic-scb-systick`, [concept](concept.md#the-core)), and a core asleep after `WFI`
  stays asleep until an exception (`exceptions/run-interface.md`:98-99). So a kernel observes its signals by what the
  bench models expose (a register a bench model sets at its instant, a polled word), or sleeps in a `WFE` that the
  core's event input ends ([Open](#open)). A pattern that needs an interrupt goes to `A-irqbench-kernels` with its
  interrupt version, and has a polled kernel here only where firmware itself has the polled form (a flag poll, a
  `HAL_Delay`);
- **for feature 2:** per kernel, what a bench model on QEMU, Renode, and Unicorn needs to run it, as memory-access's 6a
  hosted one C model on all three (`bench-peripherals-competitors.md`:12-14), and the time base the bench model uses on
  each competitor: 6a's access count (`bench-peripherals-competitors.md`:127-129) or the guest's instructions; each
  checksum comes from the firmware's own check, and each rate is checked against the cycle budget of each platform's
  clock ([Risks](#risks));
- **the milestone's uses of the kernels:** a map from each item that rests on the kernels to the kernels that exercise
  it, or "none", which then goes to the human: the forms and decoders built (milestone "done when", the level and clock
  types and the others the kernels use), a run-time reconfiguration (a decoder's, a clock's), and the measurements of
  feature 5 (a wake per revision against a slot update, [concept](concept.md#signals)) and of the targets (host
  instructions per wake-up, per revision, and per callback's check, [Targets](README.md#targets));

and the human has agreed it. The report's last section, apart from the patterns, lists what the study met that bears
on the concept (a rate that makes a mechanism's cost matter, a pattern the concept can't express), for features 3 to 6.

## Weights
As memory-access's study ([firmware-profile.md](../memory-access/firmware-profile.md#weights)), with what is counted
changed:
- **Rate:** a pattern's events per second of guest time in a steady state after start-up (interrupts, clock changes,
  configuration changes, frames, samples), a column of its own.
- **Work per event:** the register accesses and the instructions firmware spends per event, a column of its own.
- Each column is measured (**[M]**) where a run counts it, from source (**[S]**) where the code bounds it (a timer's
  period, a baud rate, a tick rate), an estimate (**[E]**) otherwise, with its derivation.
- **Votes:** the one scalar for proportions and significance. As in memory-access's report
  ([Which patterns count](../memory-access/study/report.md#which-patterns-count)), each program has one vote, split
  among its patterns by their share of the program's work: rate times work per event, over the program's sum. Events of
  unlike kinds compare only through that work.
- A pattern counts when it occurs in at least two projects of different kinds, or when it has a significant share of
  one program's vote; the report states the share it takes as significant and why, as memory-access's did (a quarter).
- A kernel's proportion is the votes of its patterns over the programs that have them; the report shows the sum.

## The projects
The 27 projects of memory-access's study, which the human agreed (2026-12-02), already pinned in `corpus/suites.toml`;
a project added only for a pattern the others lack, with its reason, for the human to agree. Each is read in the
subsystems that use signals, not whole:
- **RTOS** (FreeRTOS, Zephyr, ThreadX, NuttX, Embassy): the tick and its tickless idle (FreeRTOS's `tasks.c`,
  `timers.c`, and its Arm port), the timer queue, the idle hook, the UART and ADC drivers, power management.
- **HAL** (STM32Cube U5, MCUXpresso, nrfx, pico-sdk, ESP-IDF, MSPM0): clock configuration and its run-time changes,
  timer, UART, ADC, EXTI or GPIO interrupt, DMA request set-up, the links between peripherals (nrfx's PPI and DPPI, the
  STM32 timer triggers, pico's DMA pacing), low-power modes.
- **Stacks** (lwIP, TinyUSB, NimBLE, OpenThread, others): their timers and how they are driven, the radio's or the bus's
  interrupt rates.
- **Large projects** (PX4, ArduPilot, MCUboot, TF-M, MicroPython, ZMK): sensor sampling, the control loop's timer, the
  serial telemetry, a keyboard's matrix scan.
- **Libraries** (CMSIS-DSP, TensorFlow Lite Micro, LVGL): only where they drive a signal (a display's refresh, an audio
  rate); otherwise none.

A suite's `uses` in `corpus/suites.toml` names the subsystems memory-access's note read (`corpus/suites.toml`:38-41);
the study adds the subsystems above that a suite's `uses` lacks, with this note named beside memory-access's, so the
file stays true.

## How
- **Prior work first.** The fact base and memory-access's report are the start; outside them, the rehosting and fuzzing
  papers of that study model interrupts too (P2IM's interrupt firing, Fuzzware's), each cited where it bears. The report
  names any other prior work it finds.
- **Reading** the subsystems above, for the patterns and their **[S]** bounds: a configured rate is a constant or a
  configuration value in the source; an example's or a sample's configuration is the representative value, with its
  source.
- **Runs, only where the reading leaves a weight the benchmarks depend on unbounded**, as memory-access's runs
  ([study/runs](../memory-access/study/runs/README.md)): study programs the study builds from the pinned sources for
  QEMU's `mps2-an505` or `mps2-an521`, with the study's own flags, on the QEMU of `./x tools`. The corpus images are
  built for the B-U585I-IOT02A board, which QEMU has no machine for. The mps2 machines have SysTick, the CMSDK timers,
  and UARTs, and no ADC, no clock tree, and no links between timers, ADC, and DMA: runs can count only SysTick, timer,
  and UART patterns, and the weights of clocks, analog inputs, and links stay **[S]** or **[E]**. Runs use
  `-icount shift=6,sleep=off`, so that two runs of one program give the same counts. The report names each such weight
  first. Rates on QEMU's peripherals follow QEMU's timing, so a run counts events per guest event (interrupts per frame,
  accesses per interrupt), not per second of host time.
- **Where things go:** the report `signal-report.md` in this directory, its notes per kind of project and any scripts
  in `study/` beside it; nothing in product code or `x`. Downloaded build scripts run only in the dev container
  (`./x corpus`, `./x env`); the sources compile natively with the study's own flags, as memory-access's runs did.

## Public API
None.

## Tests that decide "done"
None; a study. Its checks: each pattern cites its source at a commit; each weight has its marks and, for **[M]**, its
run's command; each kernel traces to patterns; two runs of one program give the same counts.

## Risks
- A configured rate isn't a deployed rate: a sample's 1 kHz timer says what the example does, not what products do. The
  report marks each rate with where it comes from, and the kernels take the rates the patterns' sources agree on.
- A pattern out of its project loses its context (an RTOS's scheduling, a driver's DMA); the report says what each kernel
  keeps of it.
- Sim has no interrupt controller in this milestone: a kernel that only an interrupt makes meaningful (a handler's work
  per event, a tickless idle woken by its timer's interrupt) goes to `A-irqbench-kernels`; the report says which.
- The competitors may not host a bench model with timed behavior as easily as memory-access's register blocks; the
  report flags each kernel whose bench model needs time on a competitor, and feature 2's note decides.
- The same checksum on every competitor: an event-count tolerance taken from one simulator failed on Renode (0.4 to
  0.6 % drift), and a timer workload that saturates the core overshot its count (`FAILED_APPROACHES.md`, "A per-timer
  event-count tolerance from one simulator", "A timer workload that saturates the core"). So each checksum comes from
  the firmware's own check, and each rate is checked against each platform's cycle budget ([Goal](#goal)).

## Open
- **The idle kernel** (the human, 2026-12-09): the study checks whether firmware sleeps in `WFE` until an event with
  no interrupt, the core's event input driven by another block (on the U585 the EXTI's event mode drives RXEV,
  [signals.md](../../hardware/stm32u585/ref/signals.md); STM32Cube's `PWR_SLEEPENTRY_WFE` is a candidate). If the
  pattern counts, it is this milestone's idle kernel, a bench model driving the core's event input, and feature 5
  builds that input. If it doesn't, the idle question is answered by patterns alone here, and its kernel waits for
  `A-irqbench-kernels`.

## What it adds and deletes
The report, its notes, and its scripts in this directory; the `uses` lines in `corpus/suites.toml` for the subsystems it
reads, and pins only for a project it adds; papers in `sources/manifest.toml`; nothing in product code or `x`.

## Changes after the design read
On the note's first draft, folded into 2759e3e26 (2026-12-09), nine findings, each folded in: the weights split into
a rate, a work per event, and votes (1); runs on study programs for mps2, what they can count, and `-icount` (2, 8); no
exception and no `WFI` in this milestone's kernels (3); the competitors' time base and checksums (4); the map of the
milestone's uses of the kernels (5); the S3 benchmarks named as legacy's, and the citations (6, 9); the `uses` lines
(7). The idle question went to the
human, who chose the event-input check ([Open](#open)).
