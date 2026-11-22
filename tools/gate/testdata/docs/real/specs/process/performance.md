# Performance assurance

## Targets
- The human sets the targets at the end of Phase 0, from a baseline benchmark against QEMU,
  Renode and Unicorn. Example metrics:
  - CoreMark MIPS;
  - Zephyr boot wall time;
  - MMIO ns per access;
  - speed as a multiple of real time on the acceptance firmware.
- Targets and thresholds are protected.

## Benchmark tiers
- **Micro:** MMIO call, block chaining, indirect cache, event queue, IRQ delivery,
  invalidation.
- **Component:** decode throughput, translation time per block, DSL dispatch.
- **Macro:** CoreMark, Embench, Zephyr boot and kernel benchmarks, firmware that uses
  peripherals heavily.

## Metrics
- **Primary metrics are deterministic:**
  - Counters inside the simulator: blocks compiled, compile time, exits by reason,
    indirect-cache hit rate, events, MMIO calls, slow-path accesses, invalidations.
  - Host instruction counts from cachegrind. It needs no privileges, and valgrind is in the
    image.
- **Secondary metric:** wall clock, measured as interleaved A/B runs against main. Take the
  median, and repeat runs made under high load.

## Gates
- The merge gate (inside `./x merge`) includes the perf ratchet: more than 2 % in instruction counts blocks the
  merge. Wall clock is informational only (`./x bench`).
  - Built: instruction counts, stage `perf` of `./x gate merge` (gates.md). Wall clock is not in the gate:
    `./x bench` (benchmarking.md).
- "Pay for what you use" check: peripherals that are not used cost nothing.
- A full perf run happens at the end of each batch and feeds the trend on the dashboard.
- Competitor baselines are re-measured at milestones.

## Misses and regressions
- A missed target or a regression becomes an optimization work item, with a target.
- That work uses the `profile-performance` skill: perf/flamegraph plus internal counters.
