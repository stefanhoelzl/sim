# specs

The knowledge the simulator is built from, and how the agents work. The simulator is being rebuilt from first
principles; the previous implementation, its architecture docs, and its user docs are in
[legacy/](../legacy/README.md) as reference only.

## The simulator
A Rust simulation framework for microcontroller-class SoCs with a Cranelift JIT, for real-time and
faster-than-real-time execution. The framework is generic over the core ISA and the SoC; the STM32U585
(Cortex-M33) is the first implementation. Timing is instruction-accurate with a calibratable cost per instruction
class, and everything firmware observes is exact against that time model and deterministic.

## Reading paths
- Working on the simulator: [architecture/principles.md](architecture/principles.md), then
  [process/](process/README.md) and
  [architecture/](architecture/README.md).
- Modeling the chip: [hardware/](hardware/), then [writing-style.md](writing-style.md) "Requirements in EARS".
- Picking up work: [backlog/](process/README.md#backlog), then [../FAILED_APPROACHES.md](../FAILED_APPROACHES.md).

## Files
- [hardware/](hardware/): what the chip does, independent of any implementation
  - [hardware/cortex-m33/](hardware/cortex-m33/README.md): Cortex-M33 reference notes
  - [hardware/stm32u585/](hardware/stm32u585/README.md): STM32U585 reference notes and the peripheral inventory
  - [hardware/stm32-periph/](hardware/stm32-periph/README.md): peripheral requirement specs, test plans, and
    conflict lists
  - [hardware/capture-queue.md](hardware/capture-queue.md): chip behavior that waits for a capture on real hardware
- [backlog/](process/README.md#backlog): work no feature has taken, one file per milestone
- [planned/](planned/README.md): every design not built, in planning until a feature builds it
  - [planned/handler-tier/](planned/handler-tier/README.md): the milestone in progress, the direct x86-64
    translator, with its decisions and spikes
  - [planned/memory-access/](planned/memory-access/README.md): the milestone of one access path for load, store,
    and fetch: its concept, the pipeline, time, dependencies, the model API, the bench board, and the MMIO spikes
  - [planned/exceptions/](planned/exceptions/README.md): the milestone of core exceptions, in planning
  - [planned/targets.md](planned/targets.md), [planned/benchmarks.md](planned/benchmarks.md): what "correct"
    means with the targets, and the benchmark list
  - [planned/process-tooling/](planned/process-tooling/): the feature plans and measurements of the process and
    tooling milestone
  - [planned/lean/](planned/lean/proposal.md): the lean process and tooling that replaced it
  - [planned/cortex-m-core/](planned/cortex-m-core/README.md): the milestone of a Cortex-M core running the compute
    benchmarks at 160 MHz
- [facts/](facts/README.md): the fact base (chip, firmware, host, lessons, agent factories)
- [architecture/](architecture/README.md): the guidelines every crate follows
  - [architecture/principles.md](architecture/principles.md): the five principles of the rebuild and its product decisions
  - [architecture/coding-guidelines.md](architecture/coding-guidelines.md): the coding guidelines
  - [architecture/testing.md](architecture/testing.md): the test concept and testing guidelines
- [process/](process/README.md): the process: how a change reaches main
- [writing-style.md](writing-style.md): how to write every doc
- [tooling-guidelines.md](tooling-guidelines.md): rules for the Python tools and `x`
- [process/README.md#the-gate](process/README.md#the-gate): the gate and the fast check
- [../env/README.md](../env/README.md): the pinned environment, the firmware corpus, and builds
- [../hardware/fw/README.md](../hardware/fw/README.md): the driver-module firmware, the I2C and PIO bridge of the
  capture boards
- [../FAILED_APPROACHES.md](../FAILED_APPROACHES.md): dead ends, with their reasons
