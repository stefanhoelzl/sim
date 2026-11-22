# Core model

Crates: `sim-types`, `sim-periph`, `sim-isa`, `sim-isa-thumb`, `sim-cortex-m`, `sim-machine`, `sim-board`
Read first: [core and machine](core-machine.md)

A CPU core is one `#[model(core)]` module, a model with a register window that also executes code. The Cortex-M
core, `CortexM` in `sim-cortex-m`, owns its processor-internal window and everything in it, and the machine drives
it only through a narrow trait, so the machine holds no Arm knowledge. A core's configuration is data: a validated
`CortexMSpec`, a parameter of the core's description.

```text
 sim-machine ── Cpu trait (sim-periph) ──► #[model(core)] mod cortex_m: CortexM (sim-cortex-m)
                                            │ CortexM::builder().spec(CortexMSpec::CORTEX_M33).build()
                                            │ instruction set: Thumb (sim-isa-thumb)
                                            ▼
                    processor-internal window 0xE000_0000-0xE000_EFFF (register list ppb_regs!),
                    as internal modules: exception state, NVIC, SCB, SysTick, MPU, DWT, DCB, FPB,
                    ICB, ITM, STIR, FP
```

The picture shows the core's side of the machine: the machine reaches the core only through `Cpu`, the core's
description takes its `CortexMSpec`, and the processor-internal blocks are modules of the one core model.

## Concepts
- **`CortexMSpec`**: a validated core configuration: architecture (`Arch`), number of interrupt lines, priority
  bits, FPU present, `CPUID`, reset value of `VTOR`, and the numbers of MPU regions, FPB comparators, and DWT
  comparators. `CortexMSpec::m33` and `CortexMSpec::new` create one: `m33` from arguments that are valid by
  their types, `new` from a configuration that it checks. So every configuration is within the limits of its
  architecture. `CortexMSpec::CORTEX_M33` is the STM32U585 preset.
- **`CoreModel`** (`sim-types`): the generic core seam that the machine and the JIT share: the register block
  that generated code works on, the trap type, and `run_mode`.
- **`Cpu`** (`sim-periph`): the trait a `#[model(core)]` module implements: `on_event`, helper calls, the
  breakpoints, an instruction set (`sim_isa::InstructionSet`), a translation configuration, and an entry state.
- **`CortexM33`** (`sim-board`): the core variant of the U585 boards, a composite of the core (`cpu`), its supply
  (`vdd`), and its reset controller (`reset`), built with
  `CortexM33::builder().irq_lines(..).priority_bits(..).boot(..).build()`.

## How it works
- The core's window is its bus registers; the processor-internal blocks are internal modules of the core, not
  separate models. The core uses signals only for what leaves it.
- The guest registers sit next to the core model, in the machine's core slot. Only `on_event`, the core's helper
  calls from generated code, and a halted debugger's register transfer reach them.
- `on_event` handles an event and whatever the core has due then: reset, exception entry and return, wakeup, and
  debug events. It returns the cycles the core spent beyond the instructions.
- The ISA extensions are Armv8-M Mainline with DSP and FPv5-SP.

## Details and edge cases
### MPU
The MPU has registers and no enforcement. `MPU_TYPE` reports the configured number of regions (8 on the U585, so
`MPU_TYPE` = 0x800); the region registers are storage, reached through `MPU_RNR`, `MPU_RBAR`, `MPU_RLAR`, and their
aliases, and read back what the last write stored. No check applies to an access. Setting `MPU_CTRL.ENABLE` emits a
trace warning that regions aren't enforced.

### Bus filters of the SoC
The GTZC has no model. `sim_periph_stm32::u585_stubs` has the Default Stub layouts of its windows (TZSC, TZIC,
and MPCBB): mapped, a stub reads back what the last write stored and raises one unmodeled-register warning at the first
access to each register. The U585 boards map no GTZC window, so an access to it's a bus fault. No filter applies to
an access.

## Limits
- Security isn't modeled: the TrustZone feature is off (`TZEN` = 0), and the SAU, the GTZC, and TF-M aren't built.
- MPU regions and GTZC privilege and security settings aren't enforced, and no MemManage fault comes from the
  MPU. MPU enforcement isn't built; it needs per-page permissions in the JIT fast path, a finer check for
  sub-page regions, invalidation on reconfiguration, and MemManage faults.
- One architecture has validation: `Arch::V8MMainline`, the Cortex-M33 without the Security Extension. There is no
  RISC-V core.
- The pulse rule of the interrupt lines counts the processor clock's edges on its current anchor, so a change of
  the processor clock inside one pulse, inside one instruction, counts from the anchor's instant.

## Decisions
- The core is one memory-mapped peripheral that owns the processor-internal region. Why: the processor-internal
  modules call each other synchronously, so no signals run inside the core.
- A narrow core-to-machine trait. Why: other cores fit without touching the machine.
- Core configurations are data presets of one validated type. Why: a new core variant is a value, not code.
- The authors transcribe the exception model from the Arm pseudocode; see [testing](testing.md). Why: it's
  reviewable against the specification.
- The MPU has registers without enforcement. Why: none of the 81 Zephyr corpus builds enables the MPU (see
  `crates/sim-cortex-m/spec/ref/u585-core-config.md`); enforcement waits for the first firmware that does.
