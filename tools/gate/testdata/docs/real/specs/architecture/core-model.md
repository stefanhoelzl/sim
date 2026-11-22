# Core model

Crates: `sim-types`, `sim-periph`, `sim-isa`, `sim-isa-thumb`, `sim-cortex-m`, `sim-machine`
Read first: [core and machine](core-machine.md)

A CPU core is one memory-mapped peripheral that also executes code. The Cortex-M core, `CortexM` in
`sim-cortex-m`, owns its processor-internal window and everything in it, and the machine drives it only through a
narrow trait, so the machine holds no Arm knowledge. A core's configuration is data: a validated `CortexMSpec`.

```text
 sim-machine ── Cpu trait (sim-periph) ──► CortexM (sim-cortex-m)
                                            │ built from a CortexMSpec
                                            │ instruction set: Thumb (sim-isa-thumb)
                                            ▼
                    processor-internal window 0xE000_0000-0xE000_EFFF, as internal modules:
                    exception state, NVIC, SCB, SysTick, MPU, DWT, DCB, FPB, ICB, ITM, STIR, FP
```

## Concepts
- **`CortexMSpec`**: a validated core configuration: architecture (`Arch`), number of interrupt lines, priority
  bits, FPU present, `CPUID`, reset value of `VTOR`, and the numbers of MPU regions, FPB comparators, and DWT
  comparators. Only `CortexMSpec::new` creates one, so every configuration is within the limits of its
  architecture. `CortexMSpec::CORTEX_M33` is the STM32U585 preset.
- **`CoreModel`** (`sim-types`): the generic core seam that the machine and the JIT share: the register block
  that generated code works on, the trap type, `on_event`, and `run_mode`.
- **`Cpu`** (`sim-periph`): a `CoreModel` that is also a `Peripheral` with a window, and has an instruction set
  (`sim_isa::InstructionSet`), a translation configuration, and an entry state.

## How it works
- The core's window is its bus registers; the processor-internal blocks are internal modules of the core, not
  separate models. Signals are used only for signals that leave the core.
- The guest registers sit next to the core model, in the machine's core slot. Only `on_event`, the core's helper
  calls from generated code, and a halted debugger's register transfer reach them.
- `on_event` handles an event and whatever the core has due then: reset, exception entry and return, wakeup, and
  debug events. It returns the cycles the core spent beyond the instructions.
- The ISA extensions are Armv8-M Mainline with DSP and FPv5-SP.

## Details and edge cases
### MPU
The MPU has registers and no enforcement. `MPU_TYPE` reports the configured number of regions (8 on the U585, so `MPU_TYPE` = 0x800);
the region registers are storage, reached through `MPU_RNR`, `MPU_RBAR`, `MPU_RLAR`, and their aliases, and
read back what was written. No access is checked. Setting `MPU_CTRL.ENABLE` emits a trace warning that regions
are not enforced.

### SoC bus filters
The GTZC has no model. `sim_periph_stm32::u585_stubs` has the Default Stub layouts of its windows (TZSC, TZIC,
and MPCBB): mapped, a stub reads back what was written and raises one unmodeled-register warning at the first
access to each register. The U585 boards map no GTZC window, so an access to it is a bus fault. No access is
filtered.

## Limits
- Security is not modeled: TrustZone is off (`TZEN` = 0), and the SAU, the GTZC, and TF-M are not built.
- MPU regions and GTZC privilege and security settings are not enforced, and no MemManage fault comes from the
  MPU. MPU enforcement is not built; it needs per-page permissions in the JIT fast path, a finer check for
  sub-page regions, invalidation on reconfiguration, and MemManage faults.
- One architecture is validated: `Arch::V8MMainline`, the Cortex-M33 without the Security Extension. There is no
  RISC-V core.

## Decisions
- The core is one memory-mapped peripheral that owns the processor-internal region. Why: the processor-internal
  modules call each other synchronously, so no signals run inside the core.
- A narrow core-to-machine trait. Why: other cores fit without touching the machine.
- Core configurations are data presets of one validated type. Why: a new core variant is a value, not code.
- The exception model is transcribed from the Arm pseudocode; see [testing](testing.md). Why: it is
  reviewable against the specification.
- The MPU has registers without enforcement. Why: none of the 81 Zephyr corpus builds enables the MPU (see
  `crates/sim-cortex-m/spec/ref/u585-core-config.md`); enforcement waits for the first firmware that does.
