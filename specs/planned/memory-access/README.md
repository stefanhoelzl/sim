# Milestone: memory access, one path for load, store, and fetch

Status: planning; its features get their design notes one by one. Builds on
[handler-tier](../handler-tier/README.md) and [vectors-and-speed](../vectors-and-speed/README.md). Concept:
[concept.md](concept.md).

## Goal
Every load, store, and fetch of the core takes one path: a master, a route, a target. RAM, flash, and peripherals are
targets of one interface, and the translator knows none of them. The path is measured on memory workloads, against the
competitors too, and the human decides the fast path from the results.

Done when:
- the core's loads, stores, and fetches go through one path to targets described by constant data;
- peripherals are written against the agreed public API, to which stages can be added without changing a peripheral;
- code runs from RAM, and a write into translated code takes effect at the next instruction;
- one access helper replaces `slow_load` and `slow_store`, and an access carries the exact instant of its instruction;
- the translator holds no code for a particular kind of target;
- bench peripherals answer accesses from compiled code, and an access to one doesn't end the block;
- the [workloads](workloads.md) run here and on the competitors, with a recorded baseline;
- the report of feature 5 is in this directory, the human has decided the fast path, and its features are built; with it
  off every workload gives the same observations;
- CoreMark and the 19 Embench kernels keep their guest cycles, and the ISA vectors and slicing still pass;
- `./x gate` passes on the tip.

The target for the fast path is today's speed within 2 %, on the 20 benchmarks and the plain memory workloads; the
human decides on the measurements.

Out of scope: boards and environments; access attributes; any stage; invalidation finer than the whole translation
cache; latency, wait states, and fetch timing; exceptions and interrupts, and any event that moves a run's deadline;
dependency tracking, timelines, triggers, and any model API beyond the peripheral API; the public API for building
machines; DMA, caches, and the MPU (soc-boot backlog, topic memory-access: `A-dma-transfers`, `A-caches-fetch-timing`,
`A-mpu-enforce`); any STM32U585 peripheral; aarch64 hosts (R76.3).

## Features
Proposed; each design note may split or merge them.

| # | Feature | Oracle tests | Status |
|---|---|---|---|
| 1 | The plain memory workloads of [workloads.md](workloads.md), on today's translator and the competitors | the workloads' self-checks | not started |
| 2 | The access path: accesses, alignment, target descriptions, the peripheral API and `ExecutableMemory` (public API), RAM and flash as targets, the one helper with the exact instant; every inline access deleted; `bench/numbers.toml` written anew | the ISA vectors, the benchmarks' and workloads' self-checks, the benchmarks' cycles, slicing | not started |
| 3 | Code in RAM: RAM as `ExecutableMemory`, the marks, "code changed"; its workloads | RAM-loaded and self-modifying test firmware, at every slicing | not started |
| 4 | Bench peripherals as targets, their workloads, and their models on the competitors | the workloads' self-checks, slicing | not started |
| 5 | Measurement of the path on every workload: a report, no product code ([workloads.md](workloads.md#the-report)) | none | not started |
| 6 and on | The fast path, as the human decides on feature 5's report | as 2 to 4, with the fast path on and off | open |

Feature 1 starts after feature 15 of [vectors-and-speed](../vectors-and-speed/README.md), which reworks the bench
tools. It comes before the access path because only today's translator gives the plain memory workloads a baseline.

## Files
- [concept.md](concept.md): the milestone's concept
- [workloads.md](workloads.md): the memory workloads, the competitors, and the report
- [bench-board.md](bench-board.md): the bench peripherals' behavior and their firmware
- [later.md](later.md): the access shapes, stages, and expiry, from the milestone's earlier scope; evidence
- [pipeline.md](pipeline.md), [now.md](now.md), [advance.md](advance.md), [dependencies.md](dependencies.md),
  [model-api.md](model-api.md): earlier designs, from before the direct translator; evidence
- [spikes/](spikes/): the spikes' reports, on earlier engines

## Decisions
The milestone's are in [concept.md](concept.md#decisions); those for what it leaves out are in
[later.md](later.md#decisions).
