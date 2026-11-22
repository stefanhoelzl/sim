# Debug

Crates: `sim-types`, `sim-machine`, `sim-cortex-m`, `sim-engine`, `sim-semihost`, `sim-gdb`, `sim-board`
Read first: [core and machine](core-machine.md)

A debug probe is a machine component that a host plugs in, as a real probe plugs into a board. It has only
what a real probe has: bus access through the access port, and the core's debug registers for control (Arm: the
Debug Control Block `DHCSR`, `DCRSR`, `DCRDR`, `DEMCR`, and `DFSR`, the FPB comparators, and `AIRCR`), as
OpenOCD and pyOCD use them. Semihosting and the GDB server are probes. A machine has no probe unless a host
plugs one in.

```text
 host ── Machine::host_request ──► input log ──► HostRequest (to its probe) ─┐
 core enters debug state ──► Halted (probes in attach order) ───────────────┤
 build, restore ───────────► Attached (probes in attach order) ─────────────┤
 wake_at(t) ───────────────► Wake (to that probe) ──────────────────────────┤
                                                                            ▼
                                     Probe::on_event(ev, &mut dyn DebugAccess)
                                       │ read, write at the current time, as the debug master:
                                       │ DHCSR, DCRSR and DCRDR, FPB, AIRCR, memory
                                       ▼
                                     ProbeAction::Continue | Pass (next probe) | Exit(code)
```

## Concepts
- **`Probe`** (`sim-types`): `on_event(&mut self, ev: DebugEvent, t: &mut dyn DebugAccess) -> ProbeAction`. A
  probe is `Send + Any`, so `Machine::probe::<P>(id)` hands it back, for example to read a captured console.
- **`DebugEvent`**: `Attached` (the probe enables halting debug, as a real probe on connect), `Halted` (the core
  entered debug state; the reason is in `DFSR`), `Wake` (a wakeup the probe asked for with `wake_at`), and
  `HostRequest(&[u8])` (a logged host request addressed to this probe).
- **`DebugAccess`**: valid only during `on_event`: `read` and `write` of the bus at the current time, with side
  effects, `now`, and `wake_at`.
- **`ProbeAction`**: `Continue`, `Pass` (`Attached` or `Halted` goes to the next probe), or `Exit(code)`, which
  ends the run with `Exit::ProbeExit(code)`.
- **Probe ids**: `BuildOptions::probe` plugs in a probe and returns its `ProbeId`; the machine asks probes in attach
  order.

## How it works

### Events and routing
`Attached` and `Halted` go through the probes in attach order until one doesn't return `Pass`. `Wake` and
`HostRequest` go only to their probe. A host request, such as a GDB packet from the socket thread, enters
through `Machine::host_request`, goes into the log, and arrives at the next step of a run, also while the core stays
halted ([replay](snapshots.md#replay)).

A probe's accesses have privilege, carry the `debug` attribute and the debugger's master id, happen at the
current time, and split into naturally aligned pieces of at most a word. The effects of the handlers they
run arrive right after the probe call, so a multi-step procedure is a state machine in the probe.

### Run control
Halt, step, and resume are `DHCSR` writes that the core handles; the machine reads `run_mode()`. While the core
is in debug state, simulated time stands still: no trigger matches, no description changes, and the run loop calls
only the probes. A probe's `wake_at` wakeups are probe events, not triggers.

Because the Debug Control Block is part of the core, a debugger's `DCRSR` write completes at once: `S_REGRDY` holds
1 and `DCRDR` is valid at the next read. The transfer runs in `Cpu::debug_transfer` after every debugger access
while the core stays halted.

In `RunMode::Stepping` the machine runs one instruction at a time with `Engine::step`, followed by
`on_event(Ran)`; the code cache isn't flushed. Stepping follows the Arm pseudocode (TopLevel and
SteppingDebug), and vector catch comes after stepping.

### Breakpoints
FPB comparators are translate-time hooks. No block the dispatcher arrives at starts at a breakpoint, so
reaching one is a cache miss whose cold path exits with `CoreEvent::Breakpoint(addr)`, and the core handles the
debug event. This holds in the middle of a block, in an IT block (the cut block keeps ITSTATE and never chains
its fall-through), and at the first block of every run and step. A hit in the cache pays nothing.

The resume token is `Cpu::debug_restarts`, the count of Debug-state exits. A run or step that starts at a count
the executor hasn't seen instructions run after begins at a breakpoint with a one-instruction block, so the
instruction at the breakpoint runs once; the executor takes the count once the run consumed cycles.

`Cpu::breakpoints` gives the enabled addresses of the current instant, computed from the FPB comparators
(`FP_CTRL.ENABLE` and each configured `FP_COMPn` with `BE`), with no generation and no cache. The executor reads them
again after each `on_event`, which follows every change of the core's slot, a write into its window and a reset
included, and after a restore, and compares them with the set the engine compiled its blocks against. It hands the
changed addresses to the engine (`Engine::set_breakpoint`), which invalidates the blocks covering the address and
those ending at it, so they're formed again for the new set. The same holds for generated code, the
interpreter, and the hybrid mode, with chaining on and off.

### The probes
- **Semihosting** (`Semihosting<C: Console>` in `sim-semihost`): on `Halted` with `DFSR.BKPT` and `BKPT 0xAB` at
  the PC, it reads the registers through `DCRSR` and `DCRDR`, writes `r0`, advances the PC, and clears
  `C_HALT`. A semihosting halt is invisible to firmware.
- **GDB** (`Gdb` in `sim-gdb`): it translates GDB register numbers to `REGSEL`, uses a free FPB comparator for
  a breakpoint (8 on the Cortex-M33 of the U585), and falls back to writing `BKPT #0` for a software
  breakpoint. On `Attached` it halts the core, unless `Gdb::no_wait`.
- **Board probes**: the boards of `sim-board` plug in semihosting themselves. A caller that needs another probe
  passes it at construction with `Board::with_probe`, attached after semihosting; probes are build-time only.

## Details and edge cases
- Without a probe, or when no probe takes a `Halted`, every `BKPT`, `0xAB` included, escalates to HardFault
  with `HFSR.DEBUGEVT`, as on a device without a debugger.
- After a snapshot restore every probe gets `Attached` again and initializes again. A GDB server whose debugger
  waits for the stop of a `c`, an `s`, or a Ctrl-C halts the core then and reports that halt as the stop; an
  idle debugger gets none and asks.
- Warm and Cold resets keep the count of Debug-state exits; a power-on clears the comparators, and the
  executor reads the empty set at its next read. Back at 0, the count would make the first run after a reset a resume and miss
  a breakpoint at the reset handler.
- Host requests while the core stays halted take the order of their position in the host-input log.

## Guarantees
- A probe reaches the machine only through `DebugAccess`: it changes the core only through the core's debug
  registers.
- Breakpoints behave the same in every execution mode (`sim-machine` `tests/machine/breakpoints.rs`).

## Limits
- Halting freezes simulated time; a halt mode where time runs on (a real board with `DBGMCU` freeze bits) isn't
  built.
- Probes aren't part of snapshots.
- DWT watchpoints aren't built.

## Decisions
- A probe has only the access port and the debug registers. Why: the same procedures as OpenOCD and pyOCD, and
  no debugger-only machine state.
- `Probe` is a trait in `sim-types`. Why: the machine needs no dependency on any probe crate.
- Control through registers and the return value, not through methods. Why: effects apply at one point, after
  `on_event`, and a probe's state stays snapshot-free.
- Breakpoints are translate-time hooks with a resume token. Why: no per-dispatch lookup, and machine state doesn't
  depend on where a run splits.
- A count of Debug-state exits instead of a flag the core clears. Why: the core learns that an instruction ran
  only in the deferred `on_event` of the stop.
- Halted freezes time, as in QEMU and Renode. Why: a debugger session doesn't change what firmware sees.
