# Feature 2: the hardware oracle on the new layout

Status: agreed by the human (2026-12-06), its crates, the run on the board, and its public API.
Milestone: [hw-oracle](README.md). Its layout part: [layout.md](layout.md).

## Goal
The NUCLEO-U575ZI-Q records every class, and the expected outcomes come from it alone; Unicorn, QEMU, the rulings of
`expect`, and `disagreements/` go. Done when `./x vectors gen` regenerates every class on the board with no access
outside the windows and no two runs of a case that differ, `expected/` has an outcome for every input, the ISA tests
of `sim-isa-armv8m` pass on them, and `./x gate` passes.

## Crates
- `sim-vectors-format` (new, `no_std` with `alloc`): the inputs, results, and expected formats, `State`, `Outcome`,
  the pattern and `Memory::byte`, and `oracle::layout`'s windows, moved from crates/sim-vectors/src/format*.rs and
  oracle.rs:18-56, 117-127 (no `sim` or `sim-isa-armv8m` import there today). The runner uses its `core` part only:
  the windows and the pattern's bytes.
- `sim-vectors`: the plan, `inputs`, `expect`, and the binary `sim-vectors`, which moves out of
  crates/sim-vectors-unicorn/src/main.rs. The ISA tests take the format crate as a dev-dependency and drop their
  copies (crates/sim-isa-armv8m/tests/isa/main.rs:50-55, 413-478).
- In `hardware/fw/`: `vectors-oracle`, the host side, a library tested against a fake core as `fw-host` tests its
  bridge client, and a thin probe-rs adapter on the STLINK-V3E outside coverage, as `fw-host-cli` is
  (hardware/fw/Cargo.toml:17-20); `vectors-runner`, the target binary in SRAM2 at 0x2003_0000, built like
  `fw-target-test` with its own `memory.x` and loaded into RAM, never flash. Both take the format crate by path,
  which pulls no JIT ([the cost spike](spikes/cost.md)).

## A batch on the board
The host writes a batch of inputs, each its registers, pattern token, and monitor, into SRAM3 and starts the runner.
Per run the runner fills the windows from the pattern, sets the registers it can, and stops at a BKPT written at the
case's pc. The debugger writes the instruction, the xPSR (IT bits included), and CONTROL, steps once with halting
debug, reads the pc, xPSR, and CONTROL, restores Thread mode, privilege, and the MPU where the case changed them,
and resumes the runner at its collect entry. The runner saves the registers, compares the windows with the pattern,
and appends the outcome; a fault's entry halts by vector catch and goes to the same entry with the fault's
registers. The host reads the outcomes of the batch at once. Each input runs with masks 0, then with its own where
the first completed; each run twice. The MPU guard, the lockup check, and the LDREX setup are
[the milestone's](README.md#a-case-on-the-board).

## Spike first
The author measures the runner on two classes before building the rest: the debugger's transactions per run, the
time per run against the target under 2 ms, the core clock the window fill and compare need (MSIS at 4 MHz takes
milliseconds for 28 KB), and the restore after a case that leaves Handler mode, nPRIV, or a changed MPU. Far above
the target, the note goes back to the human.

## Public API, for the human word for word
- `./x vectors record [--class C]`: the inputs without a result, on the board under `./x hw`; `--all` records every
  input again. `--oracle` goes. `./x vectors gen`: inputs, conformance on the board, record, expect.
- `tests/vectors/results/<class>.txt`: header `R|<class name>|stm32u575`; a line
  `<id>|<outcome with PRIMASK and FAULTMASK 0>|<outcome with the case's own>`; the accesses field goes.
- `tests/vectors/expected/<class>.txt`: header `E|<class name>|stm32u575`; a line `<id>|<primask faultmask>|<outcome>`;
  the `<rule>|<others>` fields and the `-<reason>` lines go; `disagreements/` goes.
- tests/vectors/README.md, "Fixed context": "Thread mode, Non-secure state (an STM32U575 with TZEN = 0), …; Memory
  map (RAM on the STM32U575): code window `0x2000_0000 + 64K`, data window `0x2001_8000 + 12K`, stack window
  `0x2001_B000 + 8K`; the oracle's runner and vector table lie outside them (`sim_vectors_format::layout`)."

## Tests that decide "done"
- Oracle tests: the board's results of every class, and the ISA tests on them; the conformance cases
  (crates/sim-vectors/src/conformance.rs) pass on the board first.
- Unit tests: the format crate's round trips (moved from format/tests.rs), the layout's headroom test
  ([layout.md](layout.md)), and `vectors-oracle` against a fake core: a batch, a fault, a lockup, a run that differs,
  an escape, a restore.

## What it deletes
`crates/sim-vectors-unicorn/`; qemu.rs, rsp.rs, and their tests; the prelude and SSRAM items of oracle.rs; `ORACLES`;
`expect`'s agreement, `ruled_outcome`, `Ruled`, `Reason`, `DisagreementFile`, and the accesses checks
(expect.rs:295-341); `results/{unicorn,qemu}/` and `disagreements/`; the docs' two-oracle text (testing.md, the
process README's oracle tests, the triage skill). The plan keeps the rulings' data it uses (plan.rs:580-582,
others.rs:124-126). `./x bench-reference` keeps its own Unicorn and QEMU builds (x:553-576, x:480-501).

## Risks
- The per-run cost rests on the cost spike's transaction times; the runner spike measures it.
- A case that writes the runner's state through the system control space: the oracle reads back the MPU and SCB
  after each case and reloads the runner when a case changed them.
