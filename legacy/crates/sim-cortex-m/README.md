# sim-cortex-m

Read first: [core and machine](../../specs/architecture/core-machine.md),
[FP execution and stack-limit checks](../../specs/architecture/fp-and-stack-limit.md)

The Cortex-M core model: Armv8-M Mainline, a Cortex-M33 without the Security Extension. It provides
`CortexMSpec`, the register block that generated code works on (`CortexMRegisters`), and the core [`CortexM`],
a `#[model(core)]` description (`CortexM::builder().spec(..).build()`) with the exception model transcribed from
the Arm pseudocode, halting debug, and the processor-internal registers of its window `0xE000_0000` to
`0xE000_EFFF` (the register list `ppb_regs`, crate-internal: ITM, DWT, FPB, ICB, `SysTick`, NVIC, SCB, MPU, DCB,
STIR, and FP). The machine (`sim-machine`) runs it; the front-end (`sim-isa-thumb`) defines the traps and helpers
it executes.

```text
 generated code ── stop (trap, helper, wait, exit request) ──► machine ──► Cpu::on_event
                                                                              │
          reset sequence, faults, debug events, exception return and entry ◄──┘
                                                                              │
 core's own accesses (stacking, unstacking, vector fetches) ──► machine bus as master 0
```

## Concepts
- [`CortexM`]: the core's description; its model implements `sim_types::CoreModel` and `sim_periph::Cpu`.
- `CortexMRegisters`: the register block in the layout the front-end's state fields name; generated code
  works on it in place.
- `ppb_regs` (crate-internal): the registers of the core's window, a hand-written register list with citations
  and the fields a Warm reset keeps (`survives(Warm)`). The read and write methods sit in `core.rs`, each
  delegating to the child module that owns the register; the child modules reach the register fields through the
  accessors of `core.rs`.
- The reset kinds `CoreReset { Cold, Warm }`: power-on is a Cold reset, the reset line a Warm reset, which keeps
  the state that only a Cold reset resets ([reset summary](spec/ref/debug.md#7-reset-summary-simulator-view-no-se)).
- Ports exist only where silicon has external signals: interrupt lines, RXEV and TXEV, LOCKUP,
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
- `fp_ready` and `CONTROL` (FPCA, nPRIV) are private to `registers.rs`; its setters and its mode change clear
  `fp_ready`. `CPACR.CP10`, `FPCCR.LSPACT`, and `FPCCR.ASPEN` are fields of the core's register list: every hardware
  write of FPCCR goes through `Pe::set_fpccr_flag`, which clears `fp_ready`, and the CPACR and FPCCR write
  methods defer the clear to the next `on_event`. Only the `FpCheck` helper sets it, with the `FpChecked`
  token.
- `msplim`, `psplim`, and `splim` are written only through `StackLimits`, so `splim` is always the limit of
  the stack in r13. A non-zero limit write sets the sticky `stack_limits` bit.
- PRIMASK, FAULTMASK, and BASEPRI are private to `registers.rs`, and `CortexMRegisters::set_masks` is the core's
  only writer of them, apart from the power-on value of the whole block, which `take_reset` follows with
  `set_masks`. It writes the core's cell `masks` with them, a `MasksCopy` made only from a register block: the
  read methods of the core's window (`ICSR.ISRPREEMPT`) and the execution priority they compute have the core
  alone, not the guest registers, which sit beside it for generated code (core-machine.md "Registers in place"),
  so they read the copy. The cell survives every reset, as the guest registers keep their masks until the reset
  sequence. Outside the core, `LayoutOf::write` reaches the fields; only tests use it.
- Lazy FP preservation and its fault routing are in `exception/lazy_fp.rs`; the locked-up core's PC is
  0xEFFFFFFE.

## Invariants not enforced by types
- **`irq-line-number`**: the line of a note of the core's interrupt lines fits an `IrqNum`: the noted store has
  one line per index of `Irq` (480 lines), so a note's line is below 480. Not enforced: the noted store numbers
  its lines as `usize`, the port numbers of every group, and `IrqNum` is the architecture's 16-bit number.
  Guard: the core's tests of interrupt line changes (`exceptions.rs` tests, `pending_changes_move_the_computed_values`).
  Exit: the rewrite of the DMA handshakes removes `Note` and the noted store, and the core then reads the changes
  of its interrupt lines as polled inputs.
- **`helper-arity`**: a helper call of translated code carries the arguments its `Helper` variant lists, each in
  its listed width. Not enforced: the instruction set's helper calls carry their arguments as a slice of words
  (`HelperCall`), which the front-end fills and the core reads, so no type ties a helper to its arguments. Sites:
  `Pe::helper` here, and in `sim-isa-thumb` the soft-float operation `FpOp::eval` and the trap id of
  `Trap::of_helper_call`. Guard: the tests of the helpers (`core/tests.rs`, `helpers_execute_on_the_core`;
  `sim-isa-thumb` `fp/tests.rs` and `isa.rs`) and the L1 replay through generated code (`sim-harness` `l1_jit`),
  which runs every helper the front-end emits. Exit: helper arguments typed per `Helper`, a public API change of
  `HelperCall`; none planned.

## Guarantees
- No debug check compares `fp_ready`, `splim`, or the copy `masks` with their sources: their writers make a stale
  value impossible to write.
- Core and debugger tests cover the exception model, lazy preservation (`exception/lazy_fp/tests.rs`), and the
  stack limits; `sim-machine` covers stacking into the PPB.

## Decisions
- The exception model is transcribed one to one from the Arm pseudocode, with its names. Why: the pseudocode
  is the reference, and a transcription can be checked line by line.
- The core's own accesses go through the machine bus as master 0. Why: stacking sees the same memory map,
  middleware, and faults as every other access.
