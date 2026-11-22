# specs

How the simulator is designed and how the agents build it. User docs are in [docs/](../docs/README.md); design
that concerns one crate is in that crate's rustdoc; requirement specs and hardware reference notes are next to
their crate in `crates/*/spec/`.

## The simulator
A Rust microcontroller simulation framework, like Renode, trimmed for performance: real-time and
faster-than-real-time execution. Cores and peripherals are defined in Rust, and a machine is a Rust library. The
goal is to boot a full STM32U585 SoC.

```text
 board binary (sim-board-stm32u585) ── builds ──► machine
 firmware (ELF) ── sim-loader ──────────────────► guest memory

 ┌─ machine (sim-machine): run loop, event queue, slots ───────────┐
 │                                                                 │
 │  core (sim-cortex-m)              peripheral models in slots    │
 │    │                              (sim-periph-stm32)            │
 │    ▼                                   ▲                        │
 │  front-end (sim-isa-thumb)             │ MMIO                   │
 │    │ blocks of IR (sim-ir)             │                        │
 │    ▼                                   │                        │
 │  interpreter and JIT (sim-engine) ─────┘                        │
 └─────────────────────────────────────────────────────────────────┘
        ▲                  ▲                   ▲
     sim-gdb          sim-semihost          sim-trace
```

## Reading paths
- New to the project: [the architecture overview](architecture/README.md),
  [core and machine](architecture/core-machine.md), [peripheral model](architecture/peripheral-model.md).
- Writing a peripheral model: [peripheral model](architecture/peripheral-model.md),
  [register DSL](architecture/register-dsl.md), [time functions](architecture/time-functions.md),
  [builder and ports](architecture/builder-and-ports.md), then the
  [peripheral specs](../crates/sim-periph-stm32/spec/README.md).
- Working on the JIT: [the IR](../crates/sim-ir/README.md), [engine](architecture/engine.md),
  [tiered execution](architecture/execution.md),
  [JIT configuration](architecture/execution.md#combinations-of-the-options),
  [JIT memory](architecture/execution.md#dynamic-addresses).
- Working on the process: [process overview](process/README.md), [roles and flow](process/roles-and-flow.md),
  [gates](process/gates.md), [writing style](process/writing-style.md).

## Files
- [glossary.md](glossary.md): the project's terms, one line each
- [architecture/](architecture/README.md): the design as built on main, where it spans crates
- [planned/](planned/README.md): designs signed off and not built yet
- [process/](process/README.md): how the agents work: phases, roles, gates, skills, and writing style
- [archive/](archive/README.md): history: design reviews, measurements, decision logs, and the planners' spec
  extractions
- [../docs/reference/interfaces/](../docs/reference/interfaces/): the external interface specs (analog, CAN,
  Ethernet, I2C, pin, SPI, UART, and USB)
- [../crates/sim-periph-stm32/spec/](../crates/sim-periph-stm32/spec/README.md): peripheral requirement specs,
  test plans, and conflict lists
- [../crates/sim-cortex-m/spec/](../crates/sim-cortex-m/spec/README.md): Cortex-M33 reference notes
- [../crates/sim-board-stm32u585/spec/](../crates/sim-board-stm32u585/spec/README.md): STM32U585 reference notes
  and the peripheral inventory
