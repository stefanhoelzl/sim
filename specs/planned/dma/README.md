# Milestone: DMA, masters beside the core

Status: planning; the milestone read's findings decided by the human (2026-12-19). Builds on main (53b89502d). Concept: [concept.md](concept.md).

## Goal
The framework supports bus masters beside the core, and their transfers are exact against the time model at close to
copy cost: a transfer between plain memory runs no code per unit, and the framework moves its bytes when something
observes them or when it ends. The milestone is framework work; its user is `BenchDma`
on the bench machine.

Done when:
- the machine owns the bus, and a DMA issues transfers on it beside the core;
- a lazy transfer's host instructions grow with its length only by the copy, and a CPU read of its output at any
  instant sees exactly the units written by then;
- an eager transfer runs each unit at its instant, with the effects of the callback it reaches;
- with lazy transfers off, every transfer eager, firmware makes the same observations;
- a write by a DMA into translated code takes effect at the core's next instruction;
- `dmabench` runs in `./x bench` and on QEMU with `-icount` and Renode with the same checksums;
- the benchmarks without DMA meet the target that feature 6's spike sets for them, the human agreeing it;
- `./x gate` passes on the tip.

## Features
Proposed; each design note may split or merge them.

| # | Feature | Builds on | Status |
|---|---|---|---|
| 1 | The earlier milestones' design out of `specs/planned/` ([note](docs-move.md)): memory-access, exceptions, ci, and mutants, as the process's milestone end asks and connections did; the built design to `specs/architecture/` and the crates' rustdoc, checked against the code, every citation moved, the evidence cited at the commit before the move; the human agrees the new `specs/architecture/` text | | planned |
| 2 | The DMA patterns of open firmware: a study of their source (note `dma-profile.md`), each pattern confirmed and cited at its file and line, with its counts: buffer accesses while a transfer runs (polls on the output, writes to the source ahead of the channel), transfer lengths, memory to memory against paced by a peripheral, how completion is observed (the TC interrupt, a poll, BNDT), circular and linked-list use, DMA buffers beside the stack and hot data, and DMA2D's fills, blends, and conversions in graphics libraries and STM32CubeU5's examples; its report agreed by the human; nothing of sim, so in parallel with 1, 4, and 6 | | planned |
| 3 | `dmabench`: the `dma` image of [bench-board.md](../bench-board.md) (H mem, H periph, H ring, F, F list, L), with draft phases for a DMA2D-like 2D unit in `BenchDma` (a fill of a 240 x 320 RGB565 framebuffer, a blend of a 64 x 64 ARGB8888 sprite into it with line offsets while the CPU polls the busy bit, a CPU read of the framebuffer in the middle of a blend) and for the worst cases: a CPU poll on a transfer's output, a CPU write to its source ahead of the channel, hot data and the stack beside a DMA buffer, a DMA into code in RAM, two channels interleaved; `BenchDma` as a C model that QEMU with `-icount` and Renode run, the checksums agreeing; its phases and `BenchDma`'s registers, the drafts here and in bench-board.md confirmed or changed by the study, and bench-board.md changed only then; nothing of sim, so in parallel with 1, 4, and 6 | 2 | planned |
| 4 | The bus leaves the core: the machine owns the bus, `Translator::run` takes it beside the core, a model's wake-up issues transfers on it, and a master's write reaches the core's code tracking by `Code::woke` extended ([the bus leaves the core](concept.md#the-bus-leaves-the-core)); public API: `Core::new`, `bus`, `bus_mut`, `Translator::run` | 1 | planned |
| 5 | Eager transfers and `BenchDma` in Rust: one bus access per unit at its instant; `dmabench` in `./x bench`, every transfer eager, as the baseline | 3, 4 | planned |
| 6 | Watches: first a spike that measures a flush per watch against a check in the context on `dmabench`'s phases, and how several watches map; then a range of plain bytes whose accesses, fetches included, first run a catch-up; every writer meets them, a model's view write included ([Watches](concept.md#watches)) | 3, 4 | planned |
| 7 | Lazy transfers: the transfer description, `Progress`, the catch-up, the buffer of units in flight, the transforms; translated code under an output discarded at the start, `READS_CHANGE` for chips with a lazy master; the break-even measured on `dmabench`'s worst cases and the switch to eager set from it; `BenchDma` lazy where its endpoints are plain; public API: `Transfer`, `Progress`, `done`, `transform` | 5, 6 | planned |

No chip's DMA model is part of the milestone, neither GPDMA1 nor DMA2D: no STM32 peripheral exists yet, and they
come with the chip's peripherals. The concept's examples of them shape its interfaces
([Transforms](concept.md#transforms)). The `Model` transform's user is `BenchDma`'s 2D unit; if the study drops the
2D phases, the `Model` transform leaves feature 7 with them.

## Decisions
The human's, 2026-12-19.
- DMA is a milestone of its own, in place of the backlog item `A-dma-transfers`. Why: it changes the bus's owner, the
  fast path's map, and the model API.
- The benchmark first, before the mechanism. Why: a baseline for each phase, and the worst cases of the lazy design
  measured from the start.
- A study of open firmware's DMA patterns before the benchmark's phases, as `sigbench` and `irqbench` had. Why: the
  lazy design's costs depend on how firmware touches buffers while transfers run, which no study has counted.
- No chip's DMA model, GPDMA1 included, in this milestone. Why: it is framework work, and no STM32 peripheral exists
  yet.
- Feature 4 stays: the bus leaves the core. Why: the cleaner design, the bus the chip's and the core one master
  among several.
- The earlier milestones' design moves out of `specs/planned/` as this milestone's first feature. Why: the docs
  this milestone builds on must match the code; `fast-path.md` (at `53b89502d`) stated limits in the context that
  feature 18 of memory-access had removed.
- The concept's decisions are in [concept.md](concept.md#decisions).
