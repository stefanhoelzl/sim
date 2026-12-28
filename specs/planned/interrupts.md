# Interrupts: what isn't built

Status: design, not built. The interrupts milestone built the parts of the NVIC, the SCB, and SysTick that its
benchmarks and tests need ([interrupts](../architecture/interrupts.md#the-parts-built)); this file holds what it
left, each with what it waits for. The milestone's own files are at commit `f1260dc14`
([planned](README.md#files)).

## The parts left
The backlog's milestone [cortex-m33](../backlog/cortex-m33.md) has them as items, each with its cases on the board:
- **NVIC:** NVIC_IABRn, ICTR, STIR, and NVIC_ITNSn.
- **SCB:** AIRCR with priority grouping, VTOR, CCR, SCR with SLEEPONEXIT and SEVONPEND, SHCSR, the fault status and
  address registers, and the ID registers, as registers.
- **SysTick:** SYST_CALIB; the reference clock, a clock of the chip's, which needs instants beside the core's cycles,
  HCLK/8, LSI, or LSE on the STM32U585
  ([u585-core-config.md](../hardware/cortex-m33/ref/u585-core-config.md#2-systick-integration-on-the-stm32u585)); deep
  sleep.
- **Exception model:** the NMI, with ICSR's PENDNMISET and PENDNMICLR; the Security Extension.
- **The RES0 answer** of a privileged access to an unimplemented register [DDI0553 rB.z §B8.2 p.267], in place of
  the bus fault, with a block's last register.

## Deferred
- **Late arrival** of an asynchronous exception during an entry, IMPLEMENTATION DEFINED [DDI0553 rB.z §B3.24 p.124],
  until item 3 of the [capture queue](../hardware/capture-queue.md) says what the Cortex-M33 does. Until then an
  exception that becomes due during an entry is taken after it, with a frame of its own.
- **The instructions between a write that makes an exception due and its entry:** the Cortex-M33 executes one to
  four where no barrier follows, and none behind a DSB and an ISB (`specs/planned/interrupts/spikes/board-programs.md`
  at `f1260dc14`, "What a program must wait for"). Sim takes the exception at the first boundary, which the
  architecture allows [§B8.3 p.268, §B3.32 p.145]. So no outcome of the board's programs holds the stack window,
  where the stacked return address differs.
- **A pulse on a line shorter than a processor clock cycle**
  ([exception-model.md](../hardware/cortex-m33/ref/exception-model.md#14-interrupt-lines-nvic-inputs), "Pulses"):
  every rise that a connection delivers pends, and the lines' record holds no instants, which that rule needs.
- **What depends on the board's cycles:** the value of SYST_CVR at a read against the Cortex-M33's own timing, with
  item 2 of the capture queue; the cost classes of the entry and the return, the Cortex-M4's until a capture gives
  the Cortex-M33's.
- **Exclusive accesses** to the core's own registers (backlog `A-ppb-exclusives`).
- **An interrupt from a signal peripheral's line in a benchmark:** `dmabench` takes the lines of `BenchDma`, its 2D
  unit, and `BenchFifo`'s idle event, on sim, QEMU with `-icount`, and Renode. Left are the interrupt patterns T, C,
  T3, G, I, and J ([benchmarks.md](benchmarks.md)) and the signal study's interrupt kernels, the rest of the backlog's
  `A-irqbench-kernels`. They need lines of `BenchFlag`, `BenchCounter`, and the timers, whose `IE` acts on nothing yet;
  the competitors' device has the interrupt outputs.
- **MMFAR** while MMFARVALID is set, with MPU enforcement (backlog `A-mpu-enforce`): BFAR keeps the first fault's
  address on the board.

## For the board's next record
Cases that a later read asked for, for one session with the board:
- narrow stores of ICSR and of an SHPR from a register with bits above the store's width: the sweep stores from a
  register without them, so a simulator that wrote them too would pass the replay. Unit tests hold the rule
  (`crates/sim-arch-armv8m/tests/exceptions/registers.rs`).

## Decisions
The human's, 2026-12-23: the parts above are left for the chip that needs them, and a register that isn't built is a
bus fault until then ([interrupts](../architecture/interrupts.md#decisions)).
