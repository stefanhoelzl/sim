# Spike: a peripheral's interrupt at a set instant on Renode

Status: a spike for feature 3 of [dma](../README.md), about the interrupt kernels of `dmabench`
([the study](../dma-report.md#benchmarks-and-phases)). It builds on the spike of a bus access's instant,
`git show b313f2525:specs/planned/connections/spikes/renode-instant.md`, and answers its RI-Q1. Study code and every
result: [renode-interrupts/](renode-interrupts/). Nothing in `tools/`, `env/`, or `./x` changed.

**Two findings of feature 3d correct this report,** whose measurements stand ([the
hosts](../../../architecture/bench-competitors.md#the-hosts)): at an access after a computation, `SyncTime` and
`ElapsedVirtualTime` can lag behind the executed instructions by up to a quantum, so they aren't the clock of an access;
and the guard needs one event at each `WFI` and `WFE`, not one every 10 instructions while the line is set.

## Short answer
- **Time:** only virtual time advances while the core sleeps; `ExecutedInstructions` stands still. A peripheral
  schedules with `machine.ScheduleAction` after `cpu.SyncTime()`, and takes `machine.ElapsedVirtualTime` as its clock.
- **Exact, at the default block size too:** an event due while the core runs or already sleeps reaches the handler's
  first instruction at its instant, 0 instructions late. `cpu MaximumBlockSize 1` isn't needed for it.
- **One trap:** a `WFI` that starts with the interrupt already pending, or that ends at the event's instant, sleeps on
  to the end of the quantum, up to 10 000 instructions late, at every block size. A guard in the peripheral, an empty
  event every 10 instructions while its line is set, bounds this to 10.
- **Cost:** the guard takes 1.15 to 1.34 times the wall time of the plain default, block size 1 1.17 times.
- **For `dmabench`:** the default block size, `SyncTime` and `ElapsedVirtualTime`, events at absolute instants, and
  the guard.

## Setup
All numbers are measured on Renode 1.17.0's STM32L552, unless marked **[S]**, read from Renode's source, or **[E]**, an
estimate. One instruction is 10 ns of virtual time, the default quantum 100 µs, so 10 000 instructions.
- **Firmware,** [irq.S](renode-interrupts/irq.S): each case stores a delay to the probe, which raises NVIC line 90 that
  many instructions later. The core counts in `r6` the instructions it executes, and the handler's first instruction
  stores `r6`, so a running core's lateness comes from the firmware, not from Renode's counters. The cases: 16 delays
  from 0 to 1 000 003; the store 0, 1, 7, or 50 instructions into its translation block (P), or after an `ISB`; the
  core running, asleep in `WFI`, or asleep in `WFI` with PRIMASK set, as `irqbench-systick-wfi` sleeps.
- **Peripheral,** [IrqProbe.cs](renode-interrupts/IrqProbe.cs), and **driver,** [run.py](renode-interrupts/run.py),
  with Renode's settings as `tools/bench/sims/renode.py` has them.
- **Results,** [results.txt](renode-interrupts/results.txt): each run's command and output. A command there is
  `uv run --no-project python -I specs/planned/dma/spikes/renode-interrupts/run.py target/spike/out ...`.
- **Source,** for **[S]**: `renode-infrastructure` at 066a7f13c (Renode 1.17.0's submodule) and `tlib` at 167decf91.

## Time across sleep
| Source | While the core sleeps |
|---|---|
| `cpu.ExecutedInstructions` | stands still: 7 from the store to the handler, for a sleep of 1 000 or 1 000 003 |
| `machine.ElapsedVirtualTime` | advances to the event's instant; exact at an access after `cpu.SyncTime()` |
| `machine.ClockSource.CurrentValue` | advances alike; in an event's callback it is always the due instant |

- **How it sleeps [S]:** at a `WFI`, `BaseCPU.CpuThreadBodyInner` reports the time up to the nearest clock entry or the
  quantum's end at once; `SetGlobalAdvanceImmediately true` leaves out the host's sleep.
- **How an event fires [S]:** `BaseCPU` never asks for more instructions than the nearest clock entry allows, and the
  translator cuts a block to that count. So an event ends a block at its exact instant.
- **`machine.ScheduleAction(delay, action)`** syncs the time itself, adds a one-shot clock entry, and asks the CPU to
  return after the current block **[S]**.
- **A `LimitTimer`** (one-shot, 1 GHz) is as exact after an explicit `cpu.SyncTime()`. Without one, its events came 13
  instructions early in these cases, by the time not yet reported.
- **In a callback, compute the next event from an absolute due time:** 200 000 chained events were 0 late.

## Exactness
Lateness in instructions, from the instant the firmware asked for to the handler's first instruction:

| Case | Default block size | `MaximumBlockSize 1` |
|---|---|---|
| running, due after the store's block | -P (0 after an `ISB`) | 0 |
| running, due inside the store's block | up to 502 late, the rest of the block | 0; 1 for a line raised by the store itself |
| asleep, due during the sleep | 0 against the device's clock | 0 |
| due at the end of the `WFI` instruction | 8 112 to 9 983 | 9 786 to 9 983 |
| due before the `WFI`, not yet taken: under PRIMASK, or in the store's block | 8 126 to 9 989 | 9 723 to 9 961 |
| the last two with the guard | 10, or the rest of the block rounded up to 10, at most 60 | 10 |

With PRIMASK set the handler follows the wake by 4 instructions of the firmware's own; the two rows of thousands
hold them, the others don't.
- **P is the store's error, not the event's:** the device sees an access at its block's start, so it starts early by
  the instructions before it, less where a quantum or a page already cut the block. Every event is then exact on
  the device's own clock. An `ISB` right before the store makes it exact.
- **The block bounds the second row:** a block ends at a 1 KB page **[S]**, so at 512 instructions of 16 bits.
  `machine.TryRestartTranslationBlockOnCurrentCpu()` in the access ends the block there: a running core is then at most 1 late.
- **The quantum bounds the trap:** `WFI` skips ahead without looking at pending interrupts **[S]**. At a quantum of
  10 µs the lateness is up to 989, at 1 ms up to 99 989. Another clock event before that ends the skip.
- **A lost wake:** where a store raises the line at once (delay 0) and an unmasked `WFI` is in the same block, the core
  sleeps at the handler's first instruction and doesn't wake: it is there a millisecond later in 3 of 3 runs, and a
  run without that check hadn't ended after 300 s. Block size 1 doesn't show it. The cause is in `tlib`: it
  enters the exception with its sleep flag still set **[S]**. With PRIMASK set the case is only late.
- **SysTick starts:** raising an external line sets `SYST_CSR.ENABLE` (read as 4 before the first interrupt, 5 after).
  Its interrupt stays off, but a self-check that SysTick is off, as `irqbench_whole_systick`, fails on Renode **[E]**.
- **Deterministic:** each setting gave one hash of all 315 records in every run: 5 runs each of the two block sizes,
  with and without the guard, 2 of every other setting. Under GDB as the harness runs it, and without
  `SetGlobalAdvanceImmediately`, the hash is the default's.

## Cost
Interrupts at a fixed period, the handler with a status read, an acknowledge, and a sum of 32 words; first over a core
that computes, then over one that sleeps by the masked `WFI`; 200 M instructions of virtual time each. Medians of 7
runs in seconds of host time, a 16-thread machine at a load of 1.6 to 3.4, this spike's own run included:

| Setting | Every 1 000: computing | asleep | both, ratio | Every 12 500: computing | asleep | both, ratio |
|---|---:|---:|---:|---:|---:|---:|
| default | 2.319 | 1.629 | 1.00 | 0.650 | 0.477 | 1.00 |
| default, `LimitTimer` | 2.308 | 1.528 | 0.97 | 0.701 | 0.441 | 1.01 |
| default, guard | 3.012 | 2.281 | 1.34 | 0.849 | 0.443 | 1.15 |
| block size 1 | 2.894 | 1.713 | 1.17 | 1.135 | 0.184 | 1.17 |
| block size 1, guard | 3.568 | 2.347 | 1.50 | 1.297 | 0.221 | 1.35 |
| default, quantum 10 µs | 2.606 | 1.875 | 1.14 | 1.342 | 0.493 | 1.63 |

- **Without interrupts,** 200 M computing instructions take 0.304 s, at block size 1 0.736 s, 2.4 times.
- **An interrupt** costs about 10 µs computing and 8 µs asleep at a period of 1 000; the guard adds about 3.4 µs.
- **Every 12 500** the sleeping core is faster at block size 1. The likely cause is retranslation of blocks cut at
  events **[E]**.

## What follows for `dmabench`
- **Time base:** at each access `cpu.SyncTime()`, then `machine.ElapsedVirtualTime.TimeElapsed.Ticks / 10` as the
  instructions, through the ELF's rate to bench cycles. `ExecutedInstructions`, which `sigbench` uses, would stop in
  each `WFI`. The two agree while nothing sleeps (the earlier spike).
- **Events:** the C model names its next event in bench cycles c; the adapter schedules it at the instruction
  ceil(c × instructions / cycles), and again after each access or callback that changes it.
- **The guard** belongs in the adapter, from the line's rise to its fall. It fires once per interrupt while the handler
  acknowledges first, and repeats while the line stays set behind a masked section.
- **Block size and quantum** stay at their defaults, as `sigbench`'s. Block size 1 makes the starts exact, but doesn't
  close the trap.
- **Kernels:** sleep with PRIMASK set, acknowledge first, and don't check that SysTick is off. A kernel that
  needs an exact start puts an `ISB` before the write.

**The margin.** With the guard a ring's interrupt is at most 10 instructions late, 19 bench cycles at `sigbench`'s
highest rate, 1.86. Without it, up to 10 000 instructions, 18 600 cycles or 116 µs. The rates are
[the study's](../dma-report.md#benchmarks-and-phases), the comparison is **[E]**:

| Interrupt | Time until the next | Without the guard | With it |
|---|---:|---|---|
| half of the 64-unit table at 1 M units/s | 32 µs, 5 120 cycles | **overruns** | 0.4 % of it |
| exchanges at 4 000 /s | 250 µs | up to 47 % of it | under 0.1 % |
| half of the 32-word ring at 43 500 words/s | 368 µs | up to 32 % | under 0.1 % |
| half of the 256-byte ring at 41 800 B/s | 3.06 ms | up to 4 % | under 0.1 % |

So with the guard Renode asks for no margin of its own: the handler's work decides, and a budget with `ring-out`'s
margin of 4 holds. A transfer that ends inside its start's block adds up to 512 instructions, 6 µs, once per start.

**What can't be made exact:** an access's instant within a block at the default block size, and the wake of a `WFI`
whose interrupt is already pending, which stays up to 10 instructions late. So a kernel prints no value that
depends on when its handler runs, as [`sigbench`'s](../../../architecture/benchmarks.md#what-a-kernel-prints).

## Open points
- RQ-1: several lines, priorities, and nested handlers; the probe has one line.
- RQ-2: a callback that writes guest memory as a bus master, and the cost of the C model's calls.
- RQ-3: without `SetGlobalAdvanceImmediately`, whether the host ever slept in these runs; the harness always sets it.
- RQ-4: the guard's interval was measured at 10 only; a longer one costs less behind a long masked section **[E]**.
