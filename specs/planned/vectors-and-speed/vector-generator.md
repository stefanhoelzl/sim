# Feature 3: the rebuild's vector generator

Status: draft; the human's four choices made (2026-11-30); the design read next. Milestone:
[vectors-and-speed](README.md). Backlog: `A-vector-generator`, `A-vectors-it-positions`.

## Goal
`./x vectors` runs the rebuild's own generator, natively, with Unicorn and QEMU as its two instruction oracles; the
legacy vector generator `l1` (about 9 500 lines of Rust at d646a121f), its build in `x` (`L1_COMMIT`, `L1_PATHS`,
`build_l1`), and AGENTS.md rule 11's exception go. Done when:
- the generator makes cases for every encoding the translator's decode tables describe, in every IT position, and
  the stored vectors are generated anew by it (the human): the new files replace tests/vectors/thumb/, the old ones
  deleted once the new ones pass on the translator;
- each vector also sets and compares PRIMASK, FAULTMASK, BASEPRI, and CONTROL, a new format version (the human);
- every new vector the oracles agree on passes on the translator, or is a finding the author reports with DDI0553's
  answer;
- `./x gate` passes.

## The human's choices (2026-11-30)
- **Classes from our decode tables:** the generator enumerates the encodings `sim_isa_armv8m`'s tables describe
  (each instruction's `#[encoding]` patterns), so every described instruction gets cases by construction. The
  outcomes still come only from Unicorn and QEMU. A sample of words the tables don't decode is drawn too, which the
  oracles must agree raise UNDEFINSTR; a disagreement shows an instruction the tables miss.
- **Regenerate all:** no attempt to reproduce the legacy files' random cases.
- **Wider compared state:** the four special registers, set before the step and compared after; both oracles expose
  them (Unicorn's register API; QEMU's gdbstub `m-system` feature). The event register stays out: neither exposes it.
- **Rust, the GPL side apart:** Unicorn through the `unicorn-engine` crate in a binary crate of its own, as the
  legacy tool kept it; QEMU over its gdbstub.

## Design
- **Crates:** `sim-vectors` (the generator, the QEMU oracle, the format, the subcommands `gen`, `check`, `list`) and
  `sim-vectors-unicorn` (the GPL side: the Unicorn oracle and the binary), both in the root workspace, dev-only (no
  product crate depends on them). How the gate covers them (which tests run without the oracles installed) is for
  the design read to settle.
- **Cases:** per encoding, its fields drawn at random and redrawn until our decoder gives an instance that isn't a
  named UNPREDICTABLE case; operands biased to edge values (0, -1, the sign bit, shift amounts 0, 31, 32, ...), a
  seeded RNG per class. Memory: the touched bytes from Unicorn's access trace, as the legacy tool did.
- **IT positions:** every instruction in every position of an IT block (`ITSTATE` in the start state, as the legacy
  tool set it), branches and other pc writes only in the last position, where DDI0553 allows them; TST, TEQ, CMP, and
  CMN included (`A-vectors-it-positions`).
- **Disagreements:** stored and queued for a hardware capture, as today.
- **The runner:** crates/sim-isa-armv8m/tests/isa/main.rs reads the new format, sets and compares the four
  registers, and keeps RUN, SKIPPED, OVERRIDES, and WITHOUT_VECTORS, which feature 4 then empties where it can.

## Public API
None outside the new tool crates; `./x vectors` keeps its subcommands. The human decides any change to the vector
format beyond the four registers.

## Tests that decide "done"
- The tool's unit tests: the format, the case generation (fields decode to an instance; the IT positions), the
  outcome comparison; without the oracles.
- The regenerated vectors pass on the translator (the ISA tests).
- `./x vectors check` passes on both oracles.
- `./x gate` passes.

## Risks
- Unicorn 2.1.3 is a QEMU 5.0 core and QEMU is 11.1.2: more disagreements than the legacy classes met, where our
  tables describe encodings the legacy classes left out; each goes to the capture queue.
- Writing the special registers through QEMU's gdbstub may not refresh its cached translation flags (the legacy
  adapter set CONTROL by an MSR prelude for that reason); the design read and the author check it.
