# Feature 2: the translator's UNPREDICTABLE verdict as a read-only seam

Status: done (9e0892e63, gate passed). Agreed (2026-12-03): the human chose this seam only, the register-read test
staying a run; the design read's five findings folded in (one `Verdict` from `From<Decode>` and `instance_verdict`, no
unreachable arm). The human accepted the split's cost: compiling takes 0.3 to 0.5 % more host instructions (CoreMark
2 980 894 to 2 996 180), bench/numbers.toml rewritten. Milestone: [fast-tests](README.md).

## Goal
The four `sim-vectors` tests `rules::tests::the_rules_find_the_translators_cases_*` (crates/sim-vectors/src/rules/
tests.rs:323-375) compare the generator's own rules with the translator's view of each word: whether it is an
UNPREDICTABLE case at its pc and IT position. That view isn't public, so the tests read it off two translators
(`Machines`, tests.rs:186-210): one that resolves every case to UNDEFINSTR, one to a NOP; their runs differ exactly
where the translator finds a case. Each test runs every word at both alignments on both, 0.7 to 1.1 s at a load of 10.

The view is one pure decision in `sim-isa-armv8m`: `Armv8m::plan` (crates/sim-isa-armv8m/src/translate/mod.rs:239-
283) decodes nothing itself and picks, from the decoded word, the pc, and ITSTATE, an UNDEFINED encoding, an
UNPREDICTABLE encoding (`Unpredictable::Encoding`), an instruction of the absent DSP extension, or an instance's case
(`case`, mod.rs:216-224, its unaligned pc, GE without DSP). Done when that decision is a function of its own, which
`plan` and a read-only seam both call, the four tests ask the seam instead of running translators, each under 100 ms,
and `./x gate` passes.

## The change
- `sim-isa-armv8m` translate/mod.rs defines, once, `pub enum Verdict { Undefined, Unpredictable(Unpredictable),
  Instruction }` (`Debug, Clone, Copy, PartialEq, Eq`), with two sources, in this order:
  - `impl From<Decode> for Verdict`: `Decode::Undefined` is `Undefined`, `Decode::Unpredictable` is
    `Unpredictable(Encoding)`.
  - `fn instance_verdict(&self, effects: &Effects, pc: u32, itstate: ItState) -> Verdict`, for a decoded instance:
    `Undefined` for a DSP instruction without the extension (first: a DSP instruction has cases of its own, such as
    `SameRdLoRdHi`, descriptions/dsp_multiply.rs:18, which the absent extension overrides); then
    `case(..).or(unaligned).or(ge)` as `Unpredictable(case)`; else `Instruction`.
- `plan` keeps its `match decoded`. Its `Err` arms take the verdict from the `From` impl, its `Ok` arm from
  `instance_verdict`, and each arm maps the verdict to its plan as today: `Decode` errors with default effects,
  `Decode::Unpredictable` resolving Execute to UndefinedAfterCondition; a DSP raise with the instance's effects and the
  Exception cost; a case through `self.resolutions`, Execute emitting the instance; `Instruction` emitting it. The
  cycles arm after it (`raises(r) || cost == 0`) stays. No arm can't run, and no behavior changes.
- `sim_isa_armv8m::__private` (lib.rs:152-167, beside `with_block_cap`): `pub use` of `Verdict`, and
  `pub fn verdict(isa: &Armv8m, halfwords: [u16; 2], pc: u32, itstate: u8) -> Verdict`, which decodes `halfwords`
  (`decode`, mod.rs:171; the second halfword ignored for a 16-bit encoding) and takes the verdict from the `From` impl
  or `instance_verdict`, as `plan` does. `ItState`, `Decoded`, and `Instance` stay crate-private.
- `sim-vectors` rules/tests.rs: `Machine`, `Machines`, `raise`, `skip`, `PROGRAMS`, and `WINDOW` go. Where the rule
  finds a case for an UNDEFINED word (tests.rs:339-342), the test asserts `Verdict::Undefined`; elsewhere it compares
  `rule_finds_a_case` with `matches!(verdict, Verdict::Unpredictable(_))`. The seam's `Armv8m` has `dsp: true` and
  four priority bits, as `Machine::new` (tests.rs:138-150) has; without DSP the DSP words would be `Undefined` and MSR
  writing GE `GeWithoutDsp`, against the rules. Each word goes at a pc of 0 mod 4 and that pc plus 2 (the verdict reads
  only bits 1:0 of the pc; one fixed pc such as `layout::CODE` serves). The word list, the alignments, the IT
  positions, the skipped foreign words, and the report of the differing encodings stay. Its module comment (:1-4)
  says it asks the seam.
- `sim-vectors` keeps `sim-engine` as a dev-dependency: `rules::reads` runs instructions on the translator to see
  which registers they read (the human, 2026-12-03); its four quarters take 0.16 to 0.37 s, feature 4's.

## Public API
None. `__private` is a crate interface for the tests of other crates (`#[doc(hidden)]`, like `with_block_cap`).

## Tests that decide "done"
- New, sim-isa-armv8m unit tests of the seam, one each: an UNDEFINED encoding is `Undefined`; an UNPREDICTABLE
  encoding is `Unpredictable(Encoding)`; a branch in an IT block but last is `Unpredictable(PcWriteInItBlock)` and
  last is `Instruction`; an instance UNPREDICTABLE anywhere in an IT block is its case inside and `Instruction`
  outside; an encoding UNPREDICTABLE at an unaligned pc is its case at pc 2 mod 4 and `Instruction` at 0 mod 4; a DSP
  instruction is `Undefined` on a core without DSP; MSR writing GE is `Unpredictable(GeWithoutDsp)` without DSP;
  a plain ADD is `Instruction`.
- The four rules tests, through the seam, each under 100 ms alone; they still report every encoding whose rule and
  verdict differ. Built: 0.12 to 0.19 s each (from 0.7 to 1.1 s); the rest is `words()`, the covering design of every
  encoding, which feature 4 makes fast with the other `sim-vectors` tests (the human, 2026-12-03).
- Mutation check: drop the misplaced pc write from `case` (mod.rs:218); the rules tests at the IT positions but last
  fail, and so does the seam's unit test.
- The translator's own tests and the ISA vectors unchanged: they check that the emitted code does what `plan`
  decided, which the rules tests no longer run (`edges::an_instruction_misplaced_in_an_it_block_raises_undefined_
  whatever_its_condition_on_the_m33`, the undefined and reserved vector files).
- `./x gate`.

## Risks
- The rules tests stop checking that the run raises UNDEFINSTR for an UNDEFINED word (`raise_undefined`,
  tests.rs:194-205); the translator's tests and the ISA vectors' undefined words check it, as above.
