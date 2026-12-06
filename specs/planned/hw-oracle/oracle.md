# Feature 2: the hardware oracle on the new layout

Status: agreed by the human (2026-12-06); the design read's findings and the runner spike are folded in with the
human's decisions on them.
Milestone: [hw-oracle](README.md). Its layout part: [layout.md](layout.md).

## Goal
The NUCLEO-U575ZI-Q records every class, and the expected outcomes come from it alone; Unicorn, QEMU, the rulings of
`expect`, and `disagreements/` go. Done when `./x vectors gen` regenerates every class on the board with no access
outside the windows, `record --verify` finds no two runs of a case that differ, `expected/` has an outcome for every
input, the ISA tests of `sim-isa-armv8m` pass on them, and `./x gate` passes. The one model change they need: an
STC or LDC with P, U, and W 0 raises UNDEFINSTR before the coprocessor check, as the board does.

## Crates and commands
- `sim-vectors-format` (new, `no_std`): the windows (oracle.rs:18-56, 117-127) and the pattern's bytes
  (format.rs:275-311) in `core`; behind its `alloc` feature, on by default, the inputs, results, and expected formats,
  `State`, and `Outcome` (format.rs, format/text.rs, format/files.rs, which import no `sim` crate today). It declares
  `thiserror` with `default-features = false`. The ISA tests take it as a dev-dependency and drop their copies
  (crates/sim-isa-armv8m/tests/isa/main.rs:50-55, 413-478, 520-581).
- `sim-vectors`: the plan, `inputs`, `expect`, and the binary `sim-vectors`, moved out of
  crates/sim-vectors-unicorn/src/main.rs. The `Oracle` trait, `MakeOracle`, record.rs, the oracle slots of
  parallel.rs, toy.rs, and conformance.rs leave it.
- In `hardware/fw/`, each taking the format crate by path:
  - `vectors-protocol` (`no_std`, tested on the host, as `fw-protocol` and `fw-core` are): the batch and outcome
    records in SRAM, the fill, and the compare that yields the changed bytes.
  - `vectors-oracle`: the library behind `fw-host`'s `Debugger` and `Target` ports (host/fw-host/src/hardware_test/
    swd.rs:65-110), tested against their fakes, and the binary `vectors-oracle record|selftest`, whose probe-rs adapter
    on the STLINK-V3E sits outside coverage beside `fw-host-cli`'s (hardware/fw/Cargo.toml:14-21). It drives the core
    by raw DHCSR, DCRSR, and DFSR accesses, never probe-rs's `Core::step` or `run` (armv8m.rs:236-239, 315-375).
  - `vectors-runner`: the target binary, linked into SRAM2 at 0x2003_0000 by its own `memory.x`, written into RAM
    and started by the debugger, never flashed; target-only and outside coverage, as `fw-target-test`.
- `./x vectors record` and `gen` run `vectors-oracle` under `./x hw`; `inputs` and `expect` run natively as today.

## A run on the board
The runner spike ([runner.md](spikes/runner.md)) built and measured this run; the human's changes after it are the
DebugMonitor step, 160 MHz, the read-only code window, and one run per case.
- The runner sets the core clock to 160 MHz (PLL1, voltage range 1, FLASH_ACR.LATENCY 4, the oracle's one FLASH
  write), reads the batch from SRAM3, and per run fills the data and stack windows' changed bytes from the pattern,
  sets the monitor with its own LDREX, sets the registers and CONTROL, and closes its own area and the batch with
  MPU regions, leaving a 1 KiB gate; the code window is read-only to the case.
- A run with PRIMASK and FAULTMASK 0: the runner steps it itself with the DebugMonitor step (DEMCR.MON_STEP, halting
  debug off), and the DebugMonitor handler collects it, but for the inputs the host routes to the debugger by
  decoding them: an open monitor, which the exception return into the case clears; an access within 0x24 bytes under
  SP, where the step's frame lies; a case that sets PRIMASK or FAULTMASK (MSR, CPSID); an MSR to MSP, PSP, MSPLIM, or
  PSPLIM ([runner.md](spikes/runner.md), 2 706 inputs).
- A BKPT input runs on the runner with halting debug and DebugMonitor off and no step: the BKPT escalates to a
  HardFault with HFSR.DEBUGEVT, as on a device with no debugger (DDI0553 rB.z §B13.4.1 RDVCR), and the HardFault
  handler collects it; a masked one locks up. The self-test runs a BKPT inside the HardFault handler, expecting a
  lockup (capture-queue items 9 and 11).
- A WFI that executes, its IT condition passing, runs the same way: the runner executes it without a step and with
  debug off; with no interrupt pending the core sleeps, which the debugger sees in DHCSR.S_SLEEP after a wait,
  records as a sleeping core, and ends with a halt. A WFI its IT block skips retires on the normal route.
  A stepped WFI retires instead, an IMPLEMENTATION DEFINED choice of a step (DDI0553 rB.z §B13.4.2 p.327 RTHTG)
  that firmware never meets ([runner.md](spikes/runner.md)).
- A masked run stops at a BKPT at the case's pc. The debugger writes the instruction, and the xPSR where IT bits are
  set, steps once with halting debug, and pends an NMI, whose stacking frees the runner's registers; the NMI handler
  collects it. The debugger reads SP and the frame under it only where the runner asks.
- Collecting: the runner reads DFSR, saves the registers and the changed bytes of the data and stack windows,
  reads back the MPU and SCB, and appends the outcome.
- A fault or an SVC is the runner's: its handlers record the exception number, CFSR, HFSR, and the stacked frame,
  clear the sticky bits, and return into the runner. A lockup, pc 0xEFFF_FFFE, records the lockup and resets the
  core, the runner and the MPU written again.
- Each input runs with PRIMASK and FAULTMASK 0, then with its own where the first completed. `--verify` runs each
  run twice, an unmasked one on both stepping mechanisms where the routing allows the DebugMonitor step, and fails on
  a difference: it checks the routing and the determinism at once.

## Incremental record
A results line carries a hash of its input line: `<id>|<hash>|<outcome>|<outcome with the case's own>`. `record`
steps every input without a line of its id and hash, keeps the others, and writes the file in the inputs' order; a
line of a removed id goes.

## The spikes
Done ([runner.md](spikes/runner.md)): every class on the board, the simulator differing only in the 8 `nocp` inputs
of a coprocessor store with P, U, and W 0, which the board raises as UNDEFINSTR before the coprocessor check
(DDI0553 rB.z §C2.4.215 orders them the other way); `wfi` retires when stepped and is recorded; both stepping
mechanisms give the same outcomes with the routing above; a full run of every class takes about 140 s at 160 MHz.

## Public API, for the human word for word
- `./x vectors record [--class C]`: the inputs of the classes (all but none left out, without `--class`) without a
  result line of their hash, on the board under `./x hw`; `--all` records every input again; `--verify` runs each run
  twice, an unmasked one on both stepping mechanisms, and fails on a difference. `--oracle` goes, and so do
  `conformance` and `list`'s oracle column.
  `./x vectors gen [--class C]`: inputs, the board's self-test, record, expect. The usage text (cli.rs:27-32) and
  x's help (x:25-26) say the same.
- `results/<class>.txt`: header `R|<class name>|stm32u575`; a line `<id>|<hash>|<outcome with PRIMASK and FAULTMASK
  0>|<outcome with the case's own, or ->`. The accesses field goes.
- `expected/<class>.txt`: header `E|<class name>|stm32u575`; a line `<id>|<primask faultmask>|<outcome>`: the case's
  masks where its masked run completed, else 0 0. The `<rule>|<others>` fields, the `-<reason>` lines, and
  `disagreements/` go. An outcome may be `!lockup`, a case that locks the core up, or `!sleep`, a WFI that puts the
  core to sleep.
- tests/vectors/README.md, "Fixed context": "Thread mode, Non-secure state (an STM32U575 with TZEN = 0), the event
  register set, …; Memory map (RAM on the STM32U575): code window `0x2000_0000 + 64K`, data window `0x2001_8000 +
  12K`, stack window `0x2001_B000 + 8K`; the oracle's runner and vector table lie outside them
  (`sim_vectors_format::layout`)." Its sections on the oracles, the rulings, the decision order, conformance, and
  the known disagreements (:6-7, :28-30, :47-53, :112-160, :205-276) give way to one on the board.

## Tests that decide "done"
- Oracle tests: the board's results of every class, and the ISA tests on them.
- `vectors-oracle selftest` on the board before `record`: a pattern-based case per conformance group of today
  (conformance.rs:124-285), its expected lines in the format crate's files.
- Unit tests: the format crate's round trips (moved), the layout's headroom test ([layout.md](layout.md)),
  `vectors-protocol`'s fill and compare, and `vectors-oracle` against the fakes: a batch, a fault, an SVC, a BKPT
  case on its own route, a `b .` case, an IT state, a lockup, a run under `--verify` that differs, a run on each
  stepping mechanism, an escape, a stale input, a refused board (TZEN 1, RDP not 0xAA), and `expect` failing on a
  missing result.

## What it deletes
`crates/sim-vectors-unicorn/`; qemu.rs, rsp.rs, conformance.rs, record.rs, toy.rs, and their tests; the prelude and
SSRAM items of oracle.rs; `ORACLES` and `LEFT_OUT`; in `expect`, the agreement, `ruled_outcome`, `Ruled`, `Reason`,
`DisagreementFile`, `inside`, `unaligned_word`, `unaligned_sp`, `platform_fault`, `Access`, the `unexpected`,
`counts`, and `left` of `Expectation`, and `reasons_text`; `Ruling::gives` (rules.rs:412) and `undefined_outcome`
(cases.rs:187) where nothing else uses them, while the plan keeps the rulings' data it uses (plan.rs:580-582,
others.rs:124-126); `results/{unicorn,qemu}/` and `disagreements/`; deny.toml:20-21, 42-44; x:629-634, 868-877;
env/Containerfile:57-61 and env/versions.toml:48-49 where only the vectors used them; the two-oracle text of
testing.md (:7-8, 18-19, 31-36, 45-46, 103, 169, 221-222), the process README (:37), coding-guidelines.md:64,
unpredictable.rs:25, and the triage skill. `./x bench-reference` keeps its own Unicorn and QEMU builds
(x:319-350, 480-501, 553-576). New: mutant groups for the format crate and `vectors-oracle`; Limits entries for the
runner and the adapter in testing.md and hardware/fw/README.md.

## Risks
- The per-run cost rests on the cost spike's transaction times; the spike measures it.
- A case that writes the runner's state through the system control space: the runner's readback finds it, and the
  oracle resets the core, as the milestone states.
