# Feature 1: the memory patterns of open firmware

Status: draft, for the human. Milestone: [memory-access](README.md). Its result is what the `membench-<part>`
benchmarks ([workloads.md](workloads.md)) are compiled from.

## Goal
A study of the source of open projects: Zephyr, FreeRTOS, Embassy, vendor HALs (STM32Cube), and large open embedded
projects. It finds how their code accesses memory, and which patterns recur, so that the benchmarks take their kernels
from real firmware, as CoreMark takes list processing, matrices, and a state machine, and not from the access path's
design. Done when the report in this directory gives:
- the patterns, each with where it occurs (project, file, commit) and why it matters to a memory access;
- which properties of an access the study found to distinguish firmware's accesses, and so what the benchmarks must
  cover; the study decides them, not this note;
- per pattern, its benchmark: `membench-data`, `membench-code`, or `membench-registers`;
- per benchmark, its kernels and their proportions, with the reasons;

and the human has agreed it.

## The benchmarks it serves
- Like CoreMark: one self-contained firmware per benchmark, the patterns compiled into kernels with no dependency on a
  project, an RTOS, a HAL, or a peripheral; one checksum decides a run.
- Only `membench-registers` touches peripherals, and only the bench peripherals of [bench-board.md](bench-board.md);
  which of them, the study decides.

## How
- Reading the code: the projects' data structures, buffers and queues, drivers, protocol stacks, start-up, and what
  they place in RAM to run. Each source and its commit go into `sources/manifest.toml`.
- Where the code doesn't settle how often a pattern runs, a project's program may be run on a competitor and its
  accesses counted; that is a means of the study, not its subject.
- The projects and the programs read are in the report, each with why.

## Public API
None.

## Tests that decide "done"
None; a study. Its check: each pattern cites its source, and each benchmark's kernels trace back to patterns.

## Risks
- The projects chosen decide the patterns: the human agrees the list of projects first.
- A pattern taken out of its project loses its context (an RTOS's scheduling, a driver's interrupts); the report says
  what each kernel keeps of it.

## What it adds and deletes
The report, committed in this directory; nothing in product code or `x`.
