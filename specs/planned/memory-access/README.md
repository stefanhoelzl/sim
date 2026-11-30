# Milestone: memory access, one path for load, store, and fetch

Status: planning; its features get their design notes one by one. Builds on
[handler-tier](../handler-tier/README.md). Concept: [concept.md](concept.md), on the designs beside it:
[pipeline.md](pipeline.md), [now.md](now.md), [advance.md](advance.md), [dependencies.md](dependencies.md),
[model-api.md](model-api.md), and [bench-board.md](bench-board.md). Evidence: the spikes in [spikes/](spikes/).

## Goal
Every load, store, and fetch of the core takes one path: a master, a route of stages, a target. Translation
resolves each access to the cheapest exact shape, and a peripheral's registers are memory with time attached, read
and written inside the translated code. The milestone ends with the entry point that peripheral models are written
against, and with the slow path measured on synthetic peripherals.

Done when:
- the core's loads, stores, and fetches go through routes built from machine data, with the attribute type the ISA
  defines;
- the stages a route holds keep no history (fixed wait states, the APB lane rule), and their static latency is charged
  to the instruction;
- one helper convention serves every call from translated code into Rust, with one access helper in place of
  `slow_load` and `slow_store`;
- a peripheral model's registers are a host page with an expiry shadow: inline reads, inline storage-only writes,
  guarded sites, the helper for the rest; a model's event lowers the deadline and the run stops at it;
- code runs from RAM, and a write into translated code invalidates it through 16-byte code granules;
- the bench board's synthetic peripherals ([bench-board.md](bench-board.md)), without `BenchCache` and `BenchDma`,
  and their firmware run, and the gate's speed check counts their slow paths against a recorded baseline;
- every configuration that forces a shape off gives the same observations as the reference;
- CoreMark and the 19 Embench kernels keep their guest cycles, and the ISA vectors and slicing still pass;
- `./x gate` passes on the tip.

Out of scope: exceptions and interrupts (the "interrupt due" answer comes with them); DMA, caches, fetch timing, and
the MPU (soc-boot backlog, topic memory-access: `A-dma-transfers`, `A-caches-fetch-timing`, `A-mpu-enforce`); any
STM32U585 peripheral; aarch64 hosts (R76.3).

## Limits
- Fetches cost no wait states: code from flash runs faster than on silicon with wait states and the ICACHE off,
  until `A-caches-fetch-timing`.

## Features
Proposed; each design note may split or merge them.

| # | Feature | Oracle tests | Status |
|---|---|---|---|
| 1 | Accesses and routes: the access, the attribute type, routes and stages without history, the page table; the RAM and flash shapes moved onto them | the ISA vectors, the benchmarks' self-checks and cycles, slicing | not started |
| 2 | The helper convention and its answers; the one access helper; the flag-free region check | as 1; the answer kinds by unit tests | not started |
| 3 | The model entry point: register pages, expiry shadows, handlers, the deadline from a model's events; inline reads, storage-only writes, guarded sites | the bench peripherals' behavior ([bench-board.md](bench-board.md)); every shape forced off | not started |
| 4 | Code that changes: code granules, RAM code, invalidation at the next instruction boundary | self-modifying and RAM-loaded test firmware | not started |
| 5 | The slow-path benchmark: the bench board's firmware in the speed check | the firmware's self-checks | not started |

## Decisions
The human's, each with its reason where one was given.
- Load, store, and fetch take one path: a master, a route of stages, a target. The access's attributes are a type the
  ISA or the SoC defines; the framework fixes only the kind, the width, and the master.
- The milestone ends with the entry point for peripheral models and the slow path measured on the bench board's
  synthetic peripherals. Its stages keep no history; fetches cost no wait states until caches and fetch timing.
- DMA, then caches and fetch timing, are backlog items, not milestones (soc-boot, topic memory-access); the MPU waits
  for `A-mpu-enforce`.
- Caches are exact by default, behind a generic stage interface for any SoC; simplified implementations may follow.
- Translated code depends on 16-byte code granules, a framework constant, chosen without a measurement. Why: the store
  test costs the same at any granule, and 16 bytes keeps false invalidations rare.
- The model API is ergonomic for agents, who write most model code: generic building blocks, no syntax for a
  particular peripheral.
- Calls into model code are as cheap as possible and rarely needed; inlining model code into guest code is no goal.
  Why: most of a model call's cost is framework bookkeeping, not the call.
- The core and its tightly coupled interrupt controller are one model (Arm: the NVIC and the SCB). Why: the exception
  pseudocode updates their state several times within one step.
