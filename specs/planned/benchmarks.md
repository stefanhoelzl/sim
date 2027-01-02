# The benchmark list (step 4, first item)

Status: planning. Built on `facts/firmware.md` (the pattern catalog A-K, the 100 ms
corpus runs), `facts/chip.md`, `4aadb1006:legacy/tools/bench/README.md`, and `corpus/README.md`. The spikes measure
against this list, so it comes before the design axes. The benchmarks that exist are described in
[benchmarks](../architecture/benchmarks.md); they took another form than the images below, one ELF per kernel and a mix.

## What is built
| Of this list | Built as | Left |
|---|---|---|
| `reads` | `membench-registers`: `poll-short` and `poll-long` (A), `timebase` (B), `items` (D) | K, the memory-mapped window |
| `writes` | `membench-registers`: `writes` (E), `config` (E') | - |
| `interrupts` | `irqbench`: `SVC`, PendSV, and SysTick; the status re-read of C, polled, in `membench-registers-status` | T, C, T3, G, I, and J on the bench peripherals' lines ([interrupts.md](interrupts.md#deferred)) |
| `dma` | `dmabench`, ten kernels and their mix | L, frames in a peripheral's RAM window |
| `memory` | `membench-system`, `-arrays`, and `-code`, with no wait states and no cache | wait states, the cache, and the external window |
| `config` | - | all of it: the MPU and the clock switch beside a FIFO |
| system workloads | - | all four; `./x corpus` builds the Zephyr, Cube, and Embassy firmware |
| start-up | - | both |
| compute | CoreMark and the 19 kernels of Embench | - |

Beyond this list: `sigbench`, signals between models, and `fpbench`, floating point.

## 1. What a workload measures
- **Execution-thread instructions** per unit of guest work (per access, per interrupt, per guest millisecond),
  under callgrind. Worker threads don't count.
- **Waits** (not built; the translator compiles on the execution thread) of the execution thread, as their own
  figures: how often it waits for a worker, and how many guest cycles it runs in a slower tier because compiled code
  isn't ready yet, counted as events in guest time, which lockstep makes deterministic. Wall-clock waits come from
  `./x bench-reference` on request, not from the gate.
- **Cache misses** (not built): cachegrind's L1 and last-level miss counts per workload and phase, with address
  randomization off, reported beside the instruction counts. After a few slices their variation is reviewed; then
  the large workloads (start-up, system images) get a baseline check with a tolerance above it.
- **Phases** (not built; a built benchmark is one window between two `BKPT`s): a workload runs several patterns one
  after another. The firmware marks each phase boundary with a write to a bench marker register; the runner reports
  each phase's count separately, after a warm-up inside the phase. One image and one run give many measured rows.
- **A self-check per phase:** each phase checks its own result (a CRC, a count, a pin trace), so a fast number on a
  broken run can't pass.
- **Deterministic input:** no host stimulus. Input comes from inside the machine: a bench peripheral that produces
  its data at fixed guest times, or a loopback wire between two peripherals.
- **Portable firmware:** C on a platform layer, so a second SoC (RISC-V) gets the same workloads by a new platform
  layer.

## 2. Bench peripherals
[bench-board.md](bench-board.md) says which of these exist and holds the design of the others.

The pattern workloads run on **bench peripherals**: small models with exactly the register behavior a pattern needs,
on a bench board.
- Written against the same model API as every real peripheral, with no special path in the framework: they measure
  the framework's mechanism, not a shortcut.
- Every pattern is measurable from the first feature, before the real model of that peripheral class exists.
- They separate the framework's cost (pattern workloads) from the real models' cost (system workloads, section 4).
- They map to any address, so the workloads run on a second SoC unchanged.

| Bench peripheral | Behavior | Patterns |
|---|---|---|
| `BenchFlag` | a status bit that sets at a programmed delay after a write, a W1C clear, an interrupt line from flag AND enable | A, C, J |
| `BenchCounter` | a free-running counter on a clock, with a wrap flag that clears on read | B |
| `BenchFifo` | an RX FIFO filled at a fixed rate by its own source, a pop on read, an interrupt level while not empty; a TX data register with an action | D, J |
| `BenchPort` | a set/reset register that acts on output pins, plain storage registers | E |
| `BenchMarker` | the phase marker, a phase's self-check, and the end of a run | all |
| `BenchDma` | a channel with source, destination, and count registers; request lines; a linked-list mode that loads descriptors from RAM and writes a status word back | F, H |
| `BenchRam` | a RAM window inside the peripheral that its own engine reads and writes at events | L |
| `BenchExtMem` | a memory-mapped window with a read latency per access and a stall while busy, behind the cache | K, M |
| `BenchEdge` | an input pin with an edge-triggered interrupt | I |

## 3. Pattern workloads: six images, about 30 phases
"Const" means a constant register address in the code; "ptr" means a HAL-style pointer to a register struct.

| Workload | Phases | Why |
|---|---|---|
| **reads** | A flag poll const and ptr; B time base (the wrap-safe triple, and SysTick) const and ptr; D FIFO pop; K memory-mapped window, byte and word | 88 % of read sites read a value only an event changes; pointers cost differently (30 against 9 Ir); a pop is the typical read with an effect |
| **writes** | E set/reset stream that acts (TFT bus); E' configuration writes that only store | 260 k acting writes per display frame; 13 % of register words only store |
| **interrupts** | T one timer at 100 kHz with WFI between; C the same with 8 status reads and a W1C in the handler; three timers at 100, 40, and 16 kHz; G a 20 kHz control loop (status, counter, three compare writes); I edge interrupts from a timer output wired to the edge input; J a level interrupt that re-enters until the FIFO is empty | every kind of interrupt source and handler shape in the catalog; I also measures a wire between two models |
| **dma** | H memory to memory in 1 024-word blocks; H timer-triggered transfers to a set/reset register; H a circular RX ring read through its count register; F a channel reprogrammed per 16-byte transfer; F linked-list descriptors in RAM with a CPU poll on the status word; L frames in a peripheral's RAM window | DMA in every form firmware uses; a DMA write to RAM visible at its instant (O4) |
| **memory** | a compute kernel run from flash with `LATENCY` = 4 and the cache on; the same with the cache off; from SRAM; from `BenchExtMem` through the cache (XIP); data loads at run-time addresses across region edges | wait states and cache timing (T1); the edges of the access path |
| **config** | context switches between two unprivileged threads with their own MPU regions; a clock switch while a counter and a FIFO run | the most frequent run-time configuration change (an RTOS with an MPU), and a rare one |

## 4. System workloads: four images on the real models
Each runs 100 ms of guest time after boot; the unit is one guest millisecond.

| Image | What it represents | Facts |
|---|---|---|
| Zephyr `kernel.timer.timer` | busy time-base reads, tickless kernel | 203 k MMIO per 100 ms, almost all SysTick |
| a Zephyr user-thread image (`kernel.threads.dynamic_thread...user` or `arm_user_stack_test`) | scheduling, PendSV, MPU and privilege changes per switch | covers what `kernel.scheduler` showed (296 k MMIO per 100 ms) plus the MPU |
| Cube `GPIO_IOToggle` | a HAL superloop: `HAL_Delay` polls a RAM tick variable that a 1 kHz SysTick ISR advances | 3.4 M Ir per guest ms today, 4x CoreMark |
| Embassy `timer` | an async executor in WFE, TIM time driver | the legacy run stalled on a PWR ready bit |

Dropped against the earlier draft: Zephyr hello_world idle (the user-thread and Embassy images include idle in WFI
and WFE), Embassy `spi_dma` (needs an SPI model; the dma workload covers the pattern), and the P1-P4 firmware on the
real models (the system images reach the same models with real driver code).

## 5. Start-up and compute
| Workload | Why |
|---|---|
| start-up: a large image whose code runs once (300 KB of distinct functions), and Zephyr hello_world from reset to its output | execution-thread cost and waits while code is still being translated; a real boot |
| compute: CoreMark on a CPU-only board, and Embench `crc32`, `matmult-int`, `huffbench`, `nbody` | the generated code's quality; CoreMark also compares with Renode, QEMU, and Unicorn (`4aadb1006:legacy/tools/bench/README.md`) |

In total: 6 pattern images, 4 system images, 2 start-up images, 5 compute kernels, about 17 runs.

## 6. Which workloads a spike runs
A spike runs three sets, which its case list names:
- **its own:** the workloads whose phases exercise its mechanism, for example the reads and writes workloads for a
  register-access spike;
- **a guard:** CoreMark and one system image, to show that the mechanism costs nothing where it takes no part (the
  lesson "what takes no part must cost nothing");
- **a realism check:** one system image that uses the mechanism, because micro rows and real firmware have
  disagreed before (a budget change: -15 % on micro rows, +10 % on firmware).

The full set runs at each milestone and before the human agrees to the concept.

## 7. Which workloads run when
- **Per feature:** the workloads the change can affect, against the previous feature's numbers; the speed
  check reports each rise over 2 % and doesn't fail on it ([the gate's speed
  check](../architecture/benchmarks.md#the-gates-speed-check)).
- **Per milestone:** all of them, against the targets of [targets.md](targets.md).

## 8. Decisions so far
- B-Q1 (human): no host stimulus; input from bench peripherals and loopback wires inside the machine.
- B-Q2 (human): wall-clock waits in `./x bench-reference` on request, not in the gate.
- B-Q3 (human): patterns of peripherals not modeled yet get bench peripherals now, so the concept is measured on
  them before it is agreed.
- B-Q4 (human): patterns combined into six images with measured phases.
