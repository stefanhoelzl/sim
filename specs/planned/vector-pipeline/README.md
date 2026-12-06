# Milestone: the vector pipeline, inputs and results apart

Status: done, merged into main with the human's approval (2026-12-06); the human agreed the milestone (2026-12-06)
and, after feature 1's spikes, dropped the guest harness (2026-12-06). Builds on
[fast-tests](../fast-tests/README.md) feature 12b, the generator's rows from a tree of field levels.

The ISA vector generator (`crates/sim-vectors`, `crates/sim-vectors-unicorn`) runs every case on every oracle one by
one, and decides the next case from the last result. This milestone splits generation into three steps whose only
link is a file: the inputs come from the plan alone, each oracle records a result for every input of a class in one
`record` call, and a merge gives the results the ISA tests check. The inputs run unchanged on a real STM32U585,
whose results replace the emulators' once it runs.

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
- QEMU runs `mps2-an521` with its first core's DSP extension and FPU, and every case runs in Non-secure state in
  one memory layout that is RAM on the AN521 and on the STM32U585; every vector is regenerated with it;
- the ISA tests of `sim-isa-armv8m` read the inputs and expected files;
- `./x gate` passes on the tip.

Out of scope: the hardware oracle, which needs the capture board (hardware-captures, `A-vectors-hw-oracle`); the
format-2 files of the legacy generator (`thumb/fp_*.json`, `thumb/stkof.json`), which stay as they are.

## The steps
- **Inputs:** per case its id (`<encoding> <row>`), the instruction, the registers, the special registers, the
  memory pattern as a token (`plan::values::Memory` with the SP mask), and the monitor; no memory blocks. Every
  oracle, and the ISA tests, fills the code, data, and stack windows from the pattern.
- **Results:** per input, in the inputs' order, its id, whether the vector's PRIMASK and FAULTMASK applied, and the
  outcome: an exception, or the changed registers and the written bytes; Unicorn's also lists its memory accesses.
  The files are checked in: they are the evidence of each expected result, and a new oracle version shows as their
  diff. An oracle steps the cases one by one inside its call: QEMU through its gdbstub, Unicorn in-process, the
  STM32U585 later over SWD.
- **Expected:** a line per input, in the inputs' order: the outcome, with the ruled outcome and the others' where a
  rule of DDI0553 decides, or `-<reason>`. Without a hardware result, Unicorn and QEMU agree or a rule decides, as
  today; a hardware result, where present, is the expected result. No outcome is tested for `-unpredictable` (SP
  bits 1:0 set, a pc load from an unaligned address), `-platform` (a fault of the memory map, an access outside the
  windows), `-unexpected` (agreed, not DDI0553's), and `-disagree`.

No step needs a result of an earlier case:
- PRIMASK and FAULTMASK: an oracle runs a case with both 0, and with the vector's values only where that completed;
  a fault with them set locks the core up.
- A pc load: the plan's own address is aligned up front, so no case needs an alternative.

## Features
Proposed; each design note may split or merge them.

| # | Feature | Oracle tests | Status |
|---|---|---|---|
| 1 | [Spikes](spikes.md): the stop after one instruction, the common layout, QEMU's transport, and the baseline (reports: [baseline](spikes/baseline.md), [stop](spikes/stop.md), [layout](spikes/layout.md), [transport](spikes/transport.md)) | the spike reports | done |
| 2 | [The machine and the layout](machine-and-layout.md): QEMU on `mps2-an521` with DSP and FPU, every case in Non-secure state (the prelude sets up the SAU and the memory protection controllers), the windows at addresses that are RAM on the AN521 and the STM32U585, Unicorn's map the same; every vector regenerated in today's format | Unicorn and QEMU; the classes the spike found byte-identical stay so where the layout doesn't change them | done (gate passed on 9dddb0eaf) |
| 3 | [The three steps and their files](three-steps.md): `inputs`, `record`, `expect`, the memory pattern, the mask probe in each oracle, the ISA tests' reader; `check`, the `again` rows, shrinking, the alternatives, and `hw-capture-queue/` gone; every vector regenerated (report: [regions](spikes/regions.md)) | every outcome of feature 2's vectors in `expected/`, unchanged, but the `again` rows' | done (gate passed on 4b0ca2af9) |

## Measured
Feature 1's [baseline](spikes/baseline.md): `gen --class all` takes 61.2 s on 14 threads and 211.2 s on one
(308 cases per second, 64 638 cases), at a load average of 14 to 24 on 16 cores.
Feature 2: QEMU costs 1.35 to 1.5 times as much per case on the AN521 in Non-secure state ([the
spike](spikes/non-secure.md)); the regeneration gives 64 415 vectors and 430 disagreements (64 311 and 502 before).
Feature 3: writing and reading back the full regions costs QEMU 1.76 times feature 2's round trips per case ([the
spike](spikes/regions.md)); the regeneration gives 64 305 cases, 64 058 expected outcomes (feature 2's vectors but its
357 `again` rows, each unchanged), and `-disagree` 9, `-unpredictable` 127, `-platform` 94, `-unexpected` 17; 430
disagreements, 421 of them ruled; pairs 204 082 of 209 953 shown, triples 10 149 of 10 535; `gen --class all` 180 s on
`./x`'s threads, on a loaded host.

## Mutation run
`./x mutants --base de3834e99` on 330b79e35: sim-vectors 337 caught, 14 missed, 115 unviable; the other crates had
none. The missed, none a missing test (the diff read of the survivors):
- `conformance.rs:30`: only the conformance run on QEMU can see it (tooling backlog `A-vectors-conformance-unmapped`).
- `format.rs:304:36` (`|` to `^`): the low byte is at most 126, so bit 7 is clear and both give the same byte.
- `format.rs:307:73` (`|` to `^`): the shifted nibble's low four bits are 0.
- `oracle.rs:105`: `Vec::leak(Vec::new())` is the same empty slice as `&[]`.
- `oracle.rs:153-160`, nine in `prelude_secure`: each `|` joins bit fields that don't overlap, and for `PRELUDE`
  (0x1800, pinned by oracle/tests.rs) the shifted bits are 0, so every mutant gives the same bytes.
- `qemu.rs:95:37` (`|` to `^`): a handler's address is even, so both set bit 0.

## Decisions
The human's, 2026-12-06, each with its reason where one was given.
- Three steps linked only by files: inputs, results per oracle, expected. Why: inputs without an oracle for plan work,
  and oracles rerun on fixed inputs, real hardware included.
- No guest harness: each oracle steps the cases one by one inside its `record` call. Why: once the STM32U585 runs
  the vectors, its results replace the emulators', so a harness shared by all three oracles has no use; `gen` takes
  about a minute ([the baseline](spikes/baseline.md)); and no stop mechanism served every oracle ([the stop
  spike](spikes/stop.md)).
- QEMU's machine is `mps2-an521` with `-global sse-200.CPU0_DSP=on -global sse-200.CPU0_FPU=on`. Why: its 128 KB at
  0x2000_0000 keeps the plan's code window, and 215 classes gave results byte-identical to the AN505's
  ([the layout spike](spikes/layout.md)).
- Every case runs in Non-secure state. Why: the sim's core has no Security Extension, nor has an STM32U585 with
  TZEN = 0; QEMU's core still has it and differs where it shows (TT, SG, banked registers, SecureFault, EXC_RETURN),
  which hardware settles.
- Unicorn runs Non-secure if feature 2's spike finds a way without `unsafe` in the project's crates, else Secure;
  its disagreements where the Security Extension shows are then named, not ruled. Why: Unicorn 2.1.3 has no SAU and
  no register for the security state, so it can't simply run
  Non-secure ([feature 2](machine-and-layout.md#unicorn-non-secure-if-the-spike-finds-a-way-else-secure)).
- One memory layout, the same on every oracle. Why: absolute addresses reach the outcomes (the flags of an ADD on a
  pointer, LR, ADR, the memory patterns), so placeholders that each target fills in would make the results
  incomparable.
- The inputs carry the memory pattern, not the bytes the instruction touches. Why: those come from a trace, which
  needs an oracle.
- No `again` rows (160 of 64 529 vectors at fast-tests feature 12b), no shrinking of disagreements, and no
  alternative cases. Why: each needs a result before the next case.
- A case that kills a `record` call fails it with the case's id; the plan is fixed, then the class runs again.
- `check` goes: `record` runs again and `git diff` shows what changed.
- `inputs/`, `expected/`, and `disagreements/` change only by the human's decision; any `record` may rewrite
  `results/`. Why: the sim is tested against the first, the second is evidence.
- `hw-capture-queue/` goes: `disagreements/` lists what hardware settles first.
- Hardware's result, where present, is the expected result.
- A class per thread, each with its own QEMU process and Unicorn, as today; hardware runs one class at a time.
- The hardware oracle is a feature of hardware-captures, after this milestone.
