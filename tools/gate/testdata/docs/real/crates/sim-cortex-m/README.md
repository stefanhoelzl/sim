# sim-cortex-m

Read first: [core and machine](../../specs/architecture/core-machine.md),
[FP execution and stack-limit checks](../../specs/architecture/fp-and-stack-limit.md)

The Cortex-M core model: Armv8-M Mainline, a Cortex-M33 without the Security Extension. It provides
`CortexMSpec`, the register block that generated code works on (`CortexMRegisters`), and the core [`CortexM`],
one memory-mapped peripheral with the exception model transcribed from the Arm pseudocode, halting debug, and
the processor-internal registers of its window `0xE000_0000` to `0xE000_EFFF` ([`PpbRegs`]: ITM, DWT, FPB, ICB,
`SysTick`, NVIC, SCB, MPU, DCB, STIR, and FP). The machine (`sim-machine`) runs it; the front-end
(`sim-isa-thumb`) defines the traps and helpers it executes.

```text
 generated code ── stop (trap, helper, wait, exit request) ──► machine ──► CortexM::on_event
                                                                              │
          reset sequence, faults, debug events, exception return and entry ◄──┘
                                                                              │
 core's own accesses (stacking, unstacking, vector fetches) ──► machine bus as master 0
```

## Concepts
- [`CortexM`]: the core; it implements `sim_types::CoreModel`.
- `CortexMRegisters`: the register block in the layout the front-end's state fields name; generated code
  works on it in place.
- [`PpbRegs`]: the registers of the core's window, a hand-written `register_block!` list with citations.
- Signals exist only where silicon has external signals: interrupt lines, RXEV and TXEV, LOCKUP,
  SYSRESETREQ, clocks, power, and reset.

## How it works
The machine hands every stop of generated code, and every change made to the core outside its own calls, to
`on_event`. The core decides itself what is due: it runs a pending reset sequence, raises faults and debug
events, performs exception returns, and takes pending exceptions. `run_mode` tells the machine what the core
does now.

### The core's own bus accesses
Exception stacking and unstacking and vector fetches are accesses of the core's slot as bus master 0, at the
time of the call, each with the attributes the core gives it:
- Vector fetches are privileged [DDI0553 rB.z §E2.1.426 p.2091].
- `PushStack` stores with the privilege of the stacked context, the interrupted one [DDI0553 rB.z §E2.1.394
  p.2076-2077].
- `PopStack` loads with the privilege of the context returned to: unprivileged into unprivileged Thread mode
  [DDI0553 rB.z §E2.1.330 p.2056].
- Device memory changes nothing for these aligned word accesses [DDI0553 rB.z §E2.1.419 p.2087-2088].
- Stacking into the core's own window (the PPB, CONSTRAINED UNPREDICTABLE [DDI0553 rB.z §B8.2 p.267]) is
  refused while the core's handler runs, and is a stacking bus fault.

### Sealed derived state
- `fp_ready` and the fields its condition reads are private to `registers.rs`. Their setters clear it, the
  CPACR and FPCCR hooks defer the clear to the next `on_event`, and only the `FpCheck` helper sets it, with the
  `FpChecked` token.
- `msplim`, `psplim`, and `splim` are written only through `StackLimits`, so `splim` is always the limit of
  the stack in r13. A non-zero limit write sets the sticky `stack_limits` bit.
- Lazy FP preservation and its fault routing are in `exception/lazy_fp.rs`; the locked-up core's PC is
  0xEFFFFFFE.

## Guarantees
- No debug check compares `fp_ready` or `splim` with their conditions: their writers make a stale value
  impossible to write.
- Core and debugger tests cover the exception model, lazy preservation (`exception/lazy_fp/tests.rs`), and the
  stack limits; `sim-machine` covers stacking into the PPB.

## Decisions
- The exception model is transcribed one to one from the Arm pseudocode, with its names. Why: the pseudocode
  is the reference, and a transcription can be checked line by line.
- The core's own accesses go through the machine bus as master 0. Why: stacking sees the same memory map,
  middleware, and faults as every other access.
