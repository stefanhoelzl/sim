# specs

The knowledge the simulator is built from, and how the agents work. The simulator is being rebuilt from first
principles. The previous implementation, its architecture docs, and its user docs are in the Git history, as reference
only: a citation `4aadb1006:legacy/<path>` is read with `git show`, without its `#heading`; the index is
`4aadb1006:legacy/README.md`.

## The simulator
A Rust simulation framework for microcontroller-class SoCs with a Cranelift JIT, for real-time and
faster-than-real-time execution. The framework is generic over the core's architecture and the SoC; the STM32U585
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
  - the finished milestones are at commits `983c36404`, `caefe55d3`, `53b89502d`, `f1260dc14`, `c819a1fab`, and
    `70e57ea9b` ([planned/](planned/README.md#files))
  - [planned/targets.md](planned/targets.md), [planned/benchmarks.md](planned/benchmarks.md): what "correct"
    means with the targets, and the benchmark list
  - [planned/external-connections/](planned/external-connections/README.md): the milestone of the external connections,
    in planning
  - [planned/interrupts.md](planned/interrupts.md): the parts of the NVIC, the SCB, and SysTick that aren't built
  - [planned/interceptors.md](planned/interceptors.md): the interceptors of an access that aren't built
- [facts/](facts/README.md): the fact base (chip, firmware, host, lessons, agent factories)
- [architecture/](architecture/README.md): the guidelines every crate follows
  - [architecture/principles.md](architecture/principles.md): the five principles of the rebuild and its product decisions
  - [architecture/coding-guidelines.md](architecture/coding-guidelines.md): the coding guidelines
  - [architecture/testing.md](architecture/testing.md): the test concept and testing guidelines
  - [architecture/memory.md](architecture/memory.md), [architecture/access-site.md](architecture/access-site.md),
    [architecture/bench-board.md](architecture/bench-board.md),
    [architecture/bench-peripherals.md](architecture/bench-peripherals.md),
    [architecture/bench-dma.md](architecture/bench-dma.md),
    [architecture/bench-competitors.md](architecture/bench-competitors.md): the bus and code tracking, the access site
    in generated code, the bench machine's board, the bench peripherals and the bench DMA on it, and the board on QEMU
    and Renode
  - [architecture/agenda.md](architecture/agenda.md), [architecture/masters.md](architecture/masters.md),
    [architecture/interceptors.md](architecture/interceptors.md): the wake-ups of a chip's models, its masters beside
    the core, and lazy transfers
  - [architecture/exceptions.md](architecture/exceptions.md): the run, the stepping version, and taking an exception
- [process/](process/README.md): the process: how a change reaches main
- [writing-style.md](writing-style.md): how to write every doc
- [tooling-guidelines.md](tooling-guidelines.md): rules for the Python tools and `x`
- [process/README.md#the-gate](process/README.md#the-gate): the gate and the fast check
- [../env/README.md](../env/README.md): the pinned environment, the firmware corpus, and builds
- [../hardware/fw/README.md](../hardware/fw/README.md): the driver-module firmware, the I2C and PIO bridge of the
  capture boards
- [../FAILED_APPROACHES.md](../FAILED_APPROACHES.md): dead ends, with their reasons
