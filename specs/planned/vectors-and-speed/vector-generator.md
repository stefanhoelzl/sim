# Feature 3: the rebuild's vector generator

Status: agreed by the human (2026-11-30); the design read's 13 findings folded in, its seven questions decided by
the human. Milestone: [vectors-and-speed](README.md). Backlog: `A-vector-generator`, `A-vectors-it-positions`.

## Goal
`./x vectors` runs the rebuild's own generator, natively, with Unicorn and QEMU as its two instruction oracles; the
legacy vector generator `l1` (about 9 500 lines of Rust at d646a121f) and its build go. Done when:
- the generator makes cases for every encoding the translator's decode tables describe, in every IT position;
- the integer vector files of tests/vectors/thumb/ that those encodings cover are generated anew and the old ones
  deleted once the new ones pass on the translator; the 13 `fp_*` files, `stkof.json`, the `fp_nocp*` files, the 44
  disagreement records, and the 7 capture-queue files stay as they are, until a feature that describes those
  instructions regenerates them (the human);
- each vector also sets and compares PRIMASK, FAULTMASK, BASEPRI, CONTROL, and both stack pointers, a new format
  version;
- every new vector the oracles agree on passes on the translator, or is a finding the author reports with DDI0553's
  answer;
- the docs and `x` follow (below), and `./x gate` passes.

## The human's choices (2026-11-30)
- **Classes from our decode tables:** the generator enumerates the encodings of `Isa::INSTRUCTIONS` (each
  `InstructionEntry`'s encodings and patterns, sim::desc's hidden `__private` types, `descriptions::TABLES` with
  `find` and `decode`); a redraw keeps an instance only when `TABLES` finds this encoding for the word (the most
  specific pattern wins), with a bound on redraws. Outcomes come only from Unicorn and QEMU.
- **Its own rules:** the pc-write and UNPREDICTABLE rules come from the generator's own table, written from DDI0553,
  not from the translator's `effects()` and `case()`; a test compares the two, so the generator would catch a defect
  like the old `writes_pc`, which counted TST and CMP as pc writes.
- **Regenerate the integer files;** keep the FP, stack-limit, NOCP files and the disagreement records.
- **The special registers, set by an MSR prelude:** QEMU's gdbstub can't write them (qemu-11.1.2
  target/arm/gdbstub.c:419-422 is a TODO), and Unicorn's API leaves CONTROL's cached privilege stale. Both oracles run
  MSR instructions before the step, CONTROL last and before r13, and read the registers back.
- **No lockup:** FAULTMASK is 1 only in a case that completes without a fault; QEMU aborts on lockup
  (hw/intc/armv7m_nvic.c:665-673), and lockup is a model test's subject.
- **Both stack pointers:** the format stores MSP and PSP; MSPLIM and PSPLIM are fixed at 0, stated in the format's
  doc.
- **Rust, the GPL side apart:** `sim-vectors` (the generator, the QEMU oracle, the format, `gen`, `check`, `list`) and
  `sim-vectors-unicorn` (the Unicorn oracle, a library and a thin binary), both in the root workspace, dev-only. A
  cargo-deny rule makes `sim-vectors-unicorn` the only crate that may depend on `unicorn-engine`
  (`[[bans.deny]] crate = "unicorn-engine", wrappers = ["sim-vectors-unicorn"]`).
- **Oracle tests edited as in feature 1:** the author drafts the edits of tests/isa/main.rs and the vector files
  uncommitted, the lead commits them, and the diff read checks them; "add-only" (testing.md, tests/vectors/README.md)
  becomes "add-only, except a regeneration the human decides", naming this one.

## Design
- **Replaced by [feature 17](systematic-vectors.md):** the seeded RNG, the rows of field classes with random cases,
  and format 3 of the integer classes; its cases are rows of a covering design, everything else a hash of a row's
  identity, its files format A.
- **Drawn values:** operands biased to edge values (0, -1, the sign bit, shift amounts 0, 31, 32, ...), a seeded RNG
  per class; PRIMASK and FAULTMASK bit 0 only, BASEPRI with its low 4 bits zero (the translator keeps 4 priority
  bits, DDI0553 §B3.13 p.94), CONTROL with nPRIV and SPSEL only (the oracles' FPCA and SFPA aren't this ISA's).
- **IT positions:** every instruction in every position of an IT block, `ITSTATE` set in the start state (valid: an
  exception return restores it, and a debugger may write a consistent EPSR.IT, DDI0553 §B13.5 p.338), drawn only from
  the values an IT instruction can produce [§C1.3.2 p.462]; pc writes only in the last position, by the generator's
  own rules; TST, TEQ, CMP, and CMN included (`A-vectors-it-positions`).
- **Words the tables don't decode,** each space with its expected outcome: UNDEFINSTR, but NOCP in the coprocessor
  space, and no case from the FP or Security Extension encodings the oracles implement and this ISA leaves out.
- **Memory:** the touched bytes from Unicorn's access trace, as the legacy tool did; the legacy rules for the
  exclusive accesses (FAILED_APPROACHES.md:199) and the refusal of bus faults kept.
- **Unaligned store-exclusives:** both oracles complete one though the alignment check precedes the monitor's
  (DDI0553 §E2.1.125 p.1976); the generator lists it as unexpected and stores no vector (the human, 2026-12-01).
- **Disagreements:** stored and queued for a hardware capture, as today.
- **The runner** (tests/isa/main.rs) reads the new format, sets and compares the new state; OVERRIDES name the new
  vectors with the same reason (DDI0553 §E2.1.125); RUN, SKIPPED, and WITHOUT_VECTORS stay, feature 4 emptying the
  last where it can.

## The gate
- Every gate run already has QEMU and Unicorn (`./x tools`), so the adapters are unit-tested against the real
  oracles, their error paths through a fake transport; coverage stays at 100 % with no exemption.
- `cargo_env` (x:664-670) sets `PKG_CONFIG_PATH` to the installed Unicorn, so no build compiles its QEMU core again.
- `sim-vectors-unicorn`'s binary is covered by a test that runs it (`CARGO_BIN_EXE`); its library keeps the doctests
  working.
- Neither crate is in a mutant group (tools, not product).

## What follows
`x` (the help line, `vectors_code`, `L1_*` and `build_l1`, the `./x tools` output), env/versions.toml (the second
2.1.3 pin, equal to the crate's), AGENTS.md rule 11 and its preamble, the process README's Limits, testing.md's ISA
tests, tests/vectors/README.md (the format, the file layout, the generator, add-only), and the capture queue's items
10 and 15 (the new vector names and counts).

## Tests that decide "done"
- The tool's unit tests: the format, the case generation (each kept word is this encoding's, the IT positions, the
  drawn special registers), the generator's own rules against the decoder, and the adapters against the oracles.
- The regenerated vectors pass on the translator (the ISA tests); `./x vectors check` passes on both oracles.
- `./x gate` passes.

## Risks
- Unicorn 2.1.3 is a QEMU 5.0 core and QEMU is 11.1.2: more disagreements where our tables describe encodings the
  legacy classes left out; each goes to the capture queue.
