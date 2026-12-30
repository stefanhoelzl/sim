# Feature 4: the FP vectors on the board

Status: built (2026-12-30; [report](fp-vectors-report.md)), after a spike ([fp-vectors.md](spikes/fp-vectors.md)), its
[decision](#decisions) the human's. Milestone: [floating point](README.md). Builds on features 2b
([soft-float.md](soft-float.md)) and 3 ([fp-context.md](fp-context.md)). The design it extends is
[ISA vectors](../../architecture/isa-vectors.md).

Oracle tests: the board's outcomes, recorded by this feature under `tests/vectors/results/`. The spike's cases
(`spikes/fp-vectors/`) are inputs alone.

## Goal
The ISA vectors test every FP instruction against the STM32U575. Done when:
- each FP instruction has its inputs from the plan, the board's results, and the expected outcomes, and sim gives each;
- sim agrees with the board in the three places where the spike found it wrong;
- the integer inputs, results, and expected files stay byte for byte;
- the FP JSON files and the reader of format 2 are gone;
- `./x gate` passes.

## Public API
None. The vector files' format is the project's own. Crate interfaces: a `FieldKind` of `sim_arch_armv8m::fields` for an
FP register, and a case of `Unpredictable`.

## How
- **Sim's corrections,** each from the board ([the differences](spikes/fp-vectors.md#the-differences)):
  - **NOCP or UNDEFINSTR first:** a word that the encoding tables of Armv8.0-M allocate checks CP10 in its own decode;
    an unallocated one is UNDEFINED with no check. That the M33 decodes the space of a disabled coprocessor is its
    choice of an IMPLEMENTATION DEFINED one [DDI0553 rB.z §E2.1.229 p.2021-2022]. The design read rebuilt the spike's
    6 976 words by this rule and got its 3 824 differences. One predicate says whether a word is allocated: a word of
    the tables, its double-precision form, bit 8 set, VCVT between F64 and F32, and the transfers VMOV of an S
    register or a lane, VMSR, and VMRS of any register. It replaces `is_lazy_multiple`; every other word has no
    instance.
  - **Negative fraction bits** of VCVT get a case of `Unpredictable`, which the M33's table
    (`crates/sim-model-cortex-m/src/unpredictable.rs`) resolves to `Execute`: a 16-bit value with 32 - `imm4:i` fraction
    bits.
  - **An empty VLDM or VSTM** runs the whole FP check where it resolves to a NOP (`Emitter::resolved`,
    `translate/emitter.rs`), a pending save included, which the board didn't show with one pending. A word that raises
    UNDEFINSTR keeps CP10's check alone.
- **An FP case** is a case of an FP class, whose files say so in their header, `armv8m.main+dsp+fp`. Its state gains
  S0 to S31, FPSCR, FPDSCR, CP10's access, and FPCA. An input names what differs from its default, distinct values in
  S0 to S31, CP10 on, FPCA 1; the hash holds every FP key of an FP class, its default too, and none of another, so an
  integer input's hash stays. An outcome, also one of an exception, names the S registers, FPSCR, and FPCA that
  changed.
- **The runner** loads the state by its own VLDM and VMSR before the case and reads it in the collect and in the fault's
  entry before anything else uses the FPU, on all three mechanisms ([the answers](spikes/fp-vectors.md#the-answers)).
  FPCCR has its reset value in the case, so a new context shows; the collect clears it before its first FP instruction,
  so no FP word reaches the case's stack. CPACR is the case's, written last, and 0 in the runner.
- **The batch:** a bit of its mode says that a table of FP parts follows. A batch without it is today's.
- **The route:** an FP load or store near SP goes to the debugger, whose careful path reads 0x6C bytes under SP.
- **The oracle's deadline** of a batch becomes 5 ms a record, since a batch whose memory pattern changes with each case
  passes today's 1 ms and counts as lost.
- **The FP registers** become one field each, `Single` and `Double`, in place of `FpReg` and a lone `Flag`
  (`crates/sim-arch-armv8m/src/fields.rs:234`), with a `FieldKind` of their own. Today their kind is a core
  register's, and the lone bit looks like an operation. The instructions state their facts: their accesses, as the
  integer loads and stores do, and the S registers and the FPSCR bits that they read. A word that doesn't execute has
  none. The two VMOVs that share a name get the manual's titles.
- **The plan** takes a set of tables where it uses the core's now, and an architecture with the FPU for the FP classes.
  These come after the core's, so that no integer row moves. Their columns:
  - an FP operand: 16 values, the most that the arrays take: both zeros, a subnormal and the largest one, the least and
    the greatest normal, 1 and its neighbor, a tie, a value for each integer border, infinities, a quiet and a signaling
    NaN with payloads; the halves and the integers have lists of their own;
  - RMode with FZ, DN, and AHP, crossed with the operands; FPCA; CP10 on, privileged only, or off;
  - triples of RMode with two operands' edge values, and of three operands with 5 values each.
- **The class `undefined-fp`:** a covering of the words of CP10 and CP11 that have no instance, each with CP10 off and
  on. The class `undefined` stays as it is.
- **The spike's words** that no row shows become fixed rows of the plan's hints, so the inputs still come from the plan
  alone. Its cases of other instructions with FP state, such as MRS of CONTROL, go to feature 5's programs. A VLDM that
  faults in the middle has no input: a memory fault fails a record today, and that guarantee stays. Its evidence is the
  spike's.
- **Recording:** `./x hw` serves only a CodeHydra workspace, so the lead records from the branch's, with the author's
  tree committed on the author's branch. In rounds: the oracle's self-test, with an FP case for each mechanism, masks,
  BASEPRI, and a stack limit among them; then three classes with `--verify`; then all. After the last one the author
  writes `expected/` and mends what differs. The gate runs only then, since every class needs its expected file.

## Tests that decide "done"
- The board's results of every FP input, and sim on them, in a block and stepping; `--verify` once over the FP classes.
- The integer files' bytes before and after.
- The format: an FP input, a result, and an outcome written and read; a hash of an integer input unchanged; a changed FP
  default changes an FP hash.
- `rules/reads.rs` over the FP classes: what the facts say a word reads is what changes its result.
- **In place of what goes with the JSON files:** each FP input's word on `Fpu::NONE`; a run whose S register or FPSCR
  differs from the outcome diverges, on an FP input; FZ, DN, AHP, and RMode crossed with the operands, by the columns
  above.
- **Tests that change,** each keeping its rule but for the board's outcome:
  - `translate/tests/fp.rs`: `vlldm_and_vlstm_alone_have_no_instance` (now
    `vlldm_and_vlstm_and_the_unallocated_words_have_no_instance`), `every_fp_word_makes_the_check`,
    `each_fp_instance_does_what_its_effects_say_and_writes_the_cold_paths_counted`, and
    `a_resolved_fp_word_writes_the_check_first`;
  - `tests/exceptions/fp.rs`: `a_list_of_no_register_is_a_nop_behind_the_check` and
    `a_negative_count_of_fraction_bits_is_undefined` (now `a_negative_count_of_fraction_bits_converts_16_bits`);
  - `tests/exceptions/lazy.rs`: `an_fp_instruction_behind_an_empty_list_makes_its_check`;
  - the test of the resolutions in `crates/sim-model-cortex-m/src/`;
  - `a_batch_waits_for_its_runner` in `hardware/fw/host/vectors-oracle/src/tests.rs`: a batch of 30 records waits at least
    180 ms in place of 60, 30 ms and 5 ms a record;
  - `outcomes()` in `translate/tests/native.rs`, whose core resolves `NegativeFractionBits` to `Execute`, and
    `tests/isa/scattered.rs`, which runs VLDM, VLDR, VSTM, and VSTR too and gives `decoded()` the vector;
  - the tests of `tests/isa/main.rs` that read format 2's optional fields: `an_input_and_its_expected_line_are_read_as_the_readme_says`,
    `an_expected_lines_outcome_is_read_as_the_readme_says`, and `a_stack_overflow_row_and_the_limits_are_read`, the same
    values without the `Option`; `the_memory_is_the_windows_layout`, `each_format_s_bus_holds_each_window_s_bytes` (now
    `the_bus_holds_each_window_s_bytes`), and `every_vector_file_is_run`, without format 2's half;
  - `every_committed_word_of_the_inputs_classifies` in `crates/sim-vectors/src/items/tests.rs`, which leaves the files of
    an FP header to `inputs/fp_tests.rs`.
- **Literals that take `fp: None`,** so that they compile, with no other value and no assertion changed: `state()` in
  `crates/sim-vectors-format/src/format/tests.rs`, `ended()` in `crates/sim-vectors-format/src/programs/tests.rs`, two in
  `crates/sim-model-cortex-m/tests/programs/machine.rs`, and one each in `crates/sim-vectors/src/cli/tests.rs` and
  `crates/sim-vectors/src/expect/tests.rs`.

## Risks
- **More differences may show:** each is mended in the soft float or the decoder, and feature 7's paths are tested
  again.
- **The author writes `unsafe` runner code without the board,** from the spike's, which ran. The rounds above bound
  what a mistake costs.
- **Masks, BASEPRI, and stack limits with FP state** weren't tried by the spike, and most rows set them; the first round
  shows them.
- **Size:** 16 values an operand give about 20 000 inputs (the design read's count over the FPU's list), before the
  columns of the FP state. At 230 to 250 bytes a case that is about 5 MB, which the JSON files' 5.8 MB leave, and 3 to 6
  minutes on the board with the masked runs.

## Mechanisms added, each with what it replaces
- The FP state of a case, in the files, the records, and the runner: replaces format 2 and its reader.
- The FP columns of the plan: none replaced.

## What it deletes
`tests/vectors/thumb/` with its 15 files; format 2's reader, its chips, and `serde` in the ISA tests. The texts that become false change with it: `tests/vectors/README.md`;
`specs/architecture/isa-vectors.md` and `testing.md`, whose new text the human agrees; line 258 of
`specs/hardware/cortex-m33/ref/instruction-set.md`; and the docs of `descriptions/fp.rs` and `unpredictable.rs`.

## Decisions
- **The protected files change as this note says** (the human, 2026-12-30): the FP classes' files join `inputs/` and
  `expected/`, no existing one changes, and `tests/vectors/thumb/` goes.
- **The plan gets FP registers of their own and the class `undefined-fp`,** and the board records in rounds (the human,
  2026-12-30), after the design read found that the first plan took FP registers for core registers.
