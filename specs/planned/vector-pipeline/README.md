# Milestone: the vector pipeline, inputs and results apart

Status: planning; the human agreed the milestone (2026-12-06); its features get their design notes one by one, spikes
first. Builds on [fast-tests](../fast-tests/README.md) feature 12b, the generator's rows from a tree of field levels.
Takes the tooling backlog's `A-vectors-qemu-batch`.

The ISA vector generator (`crates/sim-vectors`, `crates/sim-vectors-unicorn`) runs every case on every oracle one by
one, and decides the next case from the last result. QEMU's gdbstub costs about 58 round trips per case, about two
thirds of `gen`'s CPU time. This milestone splits generation into three steps whose only link is a file: the inputs
come from the plan alone, each oracle runs all of a class's inputs in one call through a guest harness, and a merge
gives the results the ISA tests check. The same harness later runs on a real STM32U585, a third oracle.

```text
 plan ──► inputs ──► inputs/<class>.txt                    (no oracle)
                          │
                          ├──► record --oracle unicorn   ──► results/unicorn/<class>.txt ──┐
                          ├──► record --oracle qemu      ──► results/qemu/<class>.txt    ──┤
                          └──► record --oracle stm32u585 ──► results/stm32u585/...       ──┤
                               (hardware-captures, later)                                  │
                                    expected/<class>.txt, disagreements/<class>.txt ◄── expect
```

## Goal
Every ISA vector's inputs exist without an oracle, every oracle gives every input a result in one call per class,
and the expected results follow from the results files alone.

Done when:
- `./x vectors inputs` writes `tests/vectors/inputs/<class>.txt` from the plan without an oracle;
- `./x vectors record --oracle <unicorn|qemu>` runs a class's inputs file in one call of that oracle and writes
  `tests/vectors/results/<oracle>/<class>.txt`; `./x vectors expect` merges the results into
  `tests/vectors/expected/<class>.txt` and `tests/vectors/disagreements/<class>.txt`; `./x vectors gen` runs the
  three with Unicorn and QEMU;
- one guest harness runs the cases on QEMU, in one QEMU process per class, and on Unicorn; the gdbstub oracle is gone;
- the vectors use one memory layout that is RAM on the AN505 and on the STM32U585, and every vector is regenerated
  with it;
- the ISA tests of `sim-isa-armv8m` read the inputs and expected files;
- `gen`'s wall time for every class is measured at the milestone's start and end;
- `./x gate` passes on the tip.

Out of scope: the hardware oracle, which needs the capture board (hardware-captures); the format-2 files of the
legacy generator (`thumb/fp_*.json`, `thumb/stkof.json`), which stay as they are.

## The steps
- **Inputs:** per case its id (`<encoding> <row>`), the instruction, the registers, the special registers, the
  memory pattern as a token (`plan::values::Memory` with the SP mask), and the monitor; no memory blocks. Every
  oracle, and the ISA tests, fills the code, data, and stack windows from the pattern.
- **Results:** per input, in the inputs' order, its id, whether the vector's PRIMASK and FAULTMASK applied, and the
  outcome: an exception, or the changed registers and the written bytes; Unicorn's also lists its memory accesses.
  The files are checked in: they are the evidence of each expected result, and a new oracle version shows as their
  diff.
- **Expected:** a line per input, in the inputs' order: the outcome, with the ruled outcome and the others' where a
  rule of DDI0553 decides, or `-<reason>`. Without a hardware result, Unicorn and QEMU agree or a rule decides, as
  today; a hardware result, where present, is the expected result, and an emulator that differs is recorded as its
  deviation. No outcome is tested for `-unpredictable` (SP bits 1:0 set, a pc load from an unaligned address),
  `-platform` (a fault of the memory map, an access outside the windows), `-unexpected` (agreed, not DDI0553's), and
  `-disagree`.

No step needs a result of an earlier case:
- PRIMASK and FAULTMASK: the harness runs a case with both 0, and with the vector's values only where that completed;
  a fault with them set locks the core up.
- A pc load: the plan's own address is aligned up front, so no case needs an alternative.

## Features
Proposed; each design note may split or merge them.

| # | Feature | Oracle tests | Status |
|---|---|---|---|
| 1 | [Spikes](spikes.md): how the harness stops after exactly one instruction, (a) traps at every possible next pc that the inputs list, against (b) a QEMU TCG plugin with the DebugMonitor step on hardware; the common layout's addresses (QEMU's mps2-tz map, the STM32U585's SRAM); how QEMU returns the results (semihosting or one memory dump) | the spike reports | not started |
| 2 | The three steps and their files: `inputs`, `record`, `expect`, the common layout, the memory pattern, the mask probe in each oracle, the ISA tests' reader; `check`, the `again` rows, shrinking, the alternatives, and `hw-capture-queue/` gone; every vector regenerated | Unicorn and QEMU, still one case at a time | not started |
| 3 | The guest harness on QEMU: one QEMU process per class; the gdbstub oracle gone | `results/qemu/` byte-identical to feature 2's | not started |
| 4 | Unicorn on the harness: the hook does what a handler would | `results/unicorn/` byte-identical to feature 2's | not started |

## Decisions
The human's, 2026-12-06, each with its reason where one was given.
- Three steps linked only by files: inputs, results per oracle, expected. Why: speed, inputs without an oracle for plan
  work, and oracles rerun on fixed inputs, real hardware included.
- One guest harness on every oracle: QEMU, Unicorn (its hook does what a handler would, since Unicorn delivers no
  exception), and later the STM32U585. QEMU runs it from an ELF in one process per class.
- The harness's stop mechanism, its transport per target, and the layout's addresses come from feature 1's spikes;
  QEMU 11.1.2 has no DEMCR, so no DebugMonitor step there.
- The harness is a `no_std` crate for `thumbv8m.main-none-eabi` in a Cargo workspace of its own; `./x` builds its ELF
  on demand.
- One memory layout, the same on every oracle. Why: absolute addresses reach the outcomes (the flags of an ADD on a
  pointer, LR, ADR, the memory patterns), so placeholders that each target fills in would make the results
  incomparable.
- The inputs carry the memory pattern, not the bytes the instruction touches. Why: those come from a trace, which
  needs an oracle.
- No `again` rows (160 of 64 529 vectors at fast-tests feature 12b), no shrinking of disagreements, and no
  alternative cases. Why: each needs a result before the next case.
- A case that kills a batch (a lockup, a runaway pc) fails the `record` step with its id; the plan is fixed, then
  the class runs again.
- `check` goes: `record` runs again and `git diff` shows what changed.
- `inputs/`, `expected/`, and `disagreements/` change only by the human's decision; any `record` may rewrite
  `results/`. Why: the sim is tested against the first, the second is evidence.
- `hw-capture-queue/` goes: `disagreements/` lists what hardware settles first.
- Hardware's result, where present, is the expected result.
- A class per thread, each with its own QEMU process and Unicorn, as today; hardware runs one class at a time.
- The hardware oracle is a feature of hardware-captures, after this milestone.
