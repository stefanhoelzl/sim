# Scope of v1 and v1.1

Status: signed off; the goals of v1 and v1.1
Item: none; the items of v1 and v1.1 build it
Crates: `sim-board-stm32u585`, `sim-periph-stm32`, `sim-periph-generic`, `sim-cortex-m`, `sim-machine`,
`sim-semihost`, `sim-gdb`
Read first: [Architecture](../architecture/README.md)

What v1 and v1.1 of the simulator deliver, for which firmware, and for which use cases. The main goal of v1 is
reliable performance numbers against other frameworks; booting the full STM32U585 SoC with its acceptance
firmware is the goal of v1.1.

```text
 v1:   benchmark firmware S1-S4 ──► simulator, QEMU (plain and -icount), Renode, Unicorn ──► numbers
 v1.1: acceptance firmware (Zephyr hello_world, STM32CubeU5 examples) ──► full U585 boot, GDB server
```

## Goal
- v1: reliable performance numbers against QEMU (plain and with `-icount`), Renode, and Unicorn for the benchmark
  scenarios S1 to S4 of [benchmarking](../../tools/bench/README.md). All four run on the simulator with the same
  firmware as on the competitors, with validated outputs, a documented fidelity comparison per scenario, and a
  reproducible method: a quiet host, repetitions, and the spread.
- v1.1: boot a full STM32U585 SoC: the acceptance firmware and the GDB server.
- The on-chip peripherals a typical firmware touches are modeled or are a Default Stub.
- No off-chip devices: no sensors, no OSPI flash, no Wi-Fi.

## Acceptance firmware
- Zephyr `hello_world` on `b_u585i_iot02a`.
- STM32CubeU5 HAL examples. The examples must boot; an example that waits for external input, such as
  `GPIO_EXTI` waiting for a button press, need not pass.
- Semihosting is the console for firmware that prints, such as Zephyr `hello_world`. The Cube examples print
  nothing; their verdict is the LED pin and the clock. `GPIO_EXTI` and `RCC_ClockConfig` need the EXTI model;
  `CRYP_AES_GCM` needs the AES model, which is in v1.2.
- The USART is modeled, because firmware initializes it, and is connected to nothing.
- An interactive shell or console is deferred.

## In scope
- Engine: own Thumb-2 decoders, the IR, and Cranelift; Armv8-M Mainline with DSP and FPv5; the NVIC and the
  exception model.
- The time model, the event queue, lazy peripherals, and skipping time while the core waits in WFI.
- The machine description, the peripheral API, the register DSL generated from SVD, the Default Stub, and the
  `CortexMSpec` preset of the Cortex-M33.
- Code-write detection; see [engine](../architecture/engine.md).
- Snapshot safety by trait bounds; see [determinism](../architecture/determinism.md).
- Tools: the Unicorn and QEMU instruction oracles, semihosting as the console, and the GDB server in v1.1 with
  breakpoints, step mode, and run control.
- GPIO pins use the pin types of [pin.md](../../docs/reference/interfaces/pin.md): the model has a pin pair per
  pin, `Pin<Polled<Level>>` with a drive that is a timeline of `Drive`. A drive changes one port-clock cycle after the
  register write, and consumers read it lazily.
- TrustZone (the SAU, the GTZC, and TF-M) is deferred.

## Use cases
- Primary: CI testing, interactive debugging, and hardware in the loop (HIL). v1 cannot do HIL, because pacing
  and host I/O adapters are deferred; the use case shapes the architecture.
- Not a goal: fuzzing, and distributing one simulation across threads, processes, or hosts.

## Limits
- Several boards or MCUs in one machine, wired through nets and run by one deterministic scheduler, need the
  interface nets; they are in [interface nets](interface-nets.md).
- One thread per core with deterministic synchronization is not built; it is possible later.
