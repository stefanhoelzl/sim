# Feature 3b: the translator's facts

Status: agreed by the human (2026-12-07), with its public API; the design read's findings and the human's decision
on them (the state declared in the facts and checked by experiment in a test) are folded in.
Milestone: [hw-oracle](README.md). Part of feature 3, [the plan from the decoder](plan-from-decoder.md), after
[3a](typed-fields.md).

## Goal
The ISA states, per word, what typed fields don't say: a memory access and its shape, a preload, a pc-relative
operand, a pc load, an SP write, the monitor, the implicit state the word reads, and whether its privilege matters.
Done when a unit test in sim-vectors finds, over the 309 encodings, that these facts equal what the rules give today,
each known difference named; a test finds the declared reads equal to what the translator's runs show;
`tests/vectors/inputs/` stays byte-identical, since the plan reads no fact in 3b; `./x bench` doesn't rise; and
`./x gate` passes.

## Today
- `Effects` (crates/sim-isa-armv8m/src/translate/effects.rs:78-99) says that a word touches memory, writes the pc,
  and which of N, Z, C, V it reads. Size, extension, alignment, exclusivity, and "decrement before" are arguments of
  each instruction's `emit` (for example memory.rs:330-332; sync.rs:55; memory.rs:1261-1276); CLREX and the hints are
  unit structs (sync.rs:334-365, memory.rs:1715-1844); an SP write is known only to `Emitter::write`
  (translate/emitter.rs:462-470).
- The rules give these facts by role, ruling, state, and name key (crates/sim-vectors/src/plan.rs:375-419, 465,
  536-579; plan/case.rs:145-259, 322-354; rules/table.rs:17-129, 573-577, 789-813, 827); rules/reads.rs:216-279
  checks the rules' operand registers against the translator's runs.

## The design
- **A fourth method.** `Translation` gains `fn facts(&self) -> I::Facts`, by default the ISA's empty facts
  (`I::Facts: Default`); `Isa::Facts` is the ISA's type, so `sim` names none. `Encoding<I>`
  (crates/sim/src/desc/decode.rs:66-105) gains `facts: fn(u32) -> Decoded<I::Facts>`, which decodes again, emitted by
  the macro's `entry()` (crates/sim-macros/src/instruction.rs:98, 120-125, 145, 349); the translator's path,
  `Instance` and the lowering (desc/translation.rs:25-30, 71), doesn't change.
- **Armv8-M's facts**, per decoded word:
  - an access: load, store, or preload; size in bytes, or a count of words; exclusive; the alignment it needs; an
    immediate or an index register with its shift; the offset of its first word; writeback; pre or post. Its base
    and index are 3a's `Base<N>`, `WbBase<N>`, and `Index<N>` fields, which the test checks against the facts;
  - a pc-relative operand (a literal, ADR, a branch offset, TBB with the pc as its base), a pc load and the alignment
    it needs, an SP write and its source;
  - the monitor: set by a load-exclusive, checked at an address and size by a store-exclusive, cleared by CLREX;
  - the implicit state it reads: the flags, the carry alone (ADC, SBC, RRX), Q, GE, BASEPRI, PRIMASK and FAULTMASK,
    SPSEL, and whether its privilege matters (MRS, MSR, CPS); per word, so MSR's follows its SYSm.

  About 66 instruction structs give them (memory.rs, sync.rs, `Tbb`, the SP writers, `Msr`, `Mrs`, `Cps`, the
  flag readers).
- **One source for emit and facts.** Where `emit` takes a width, an extension, exclusivity, an alignment, or "before"
  as an argument, the instruction names it once as a constant beside its `#[instruction]` impl (the impl takes only
  functions, instruction.rs:120-125), which both read: 27 sites; the 5 macro bodies already pass one argument to both
  (memory.rs:1626, 1665; sync.rs:168, 237, 276).
- **The check by experiment, in a test.** rules/reads.rs becomes the test that runs each encoding's words on the
  translator (sim-engine stays a dev-dependency) and finds that a register or a state kind changes the result exactly
  where the facts and 3a's `Src<N>` fields say the word reads it; reads only, on words that name neither SP nor the
  pc. The generator never runs the translator.
- **What stays test design.** `fix` (rules/table.rs:121-129), the "decrement before" offset of -8 (case.rs:175-177),
  the monitor addresses `MIDDLE` and `ELSEWHERE` (case.rs:255-257), the column choices, and MSR's SYSm-to-state
  triples (triples.rs:103-106) stay the plan's: 3c puts them in the hints.

## Public API, agreed word for word
An instruction's translation may define `fn facts(&self) -> I::Facts`, which by default gives the ISA's empty facts;
`Isa::Facts` is the type of an ISA's facts.

## Tests that decide "done"
- The unit test of sim-vectors, per encoding, in the style of rules/tests.rs:228-280: each fact on the words the
  plan makes equals the rule's role, ruling, state, or name key, and the access's base and index equal 3a's fields.
  Known differences, each named in the test: the P = W = 0 words the decoder calls UNDEFINED before their Rt check
  (memory.rs:302-304, 1103-1106); the rules' SPSEL and pc state, which the rules keep from register fields
  (rules.rs:430).
- rules/reads.rs, rewritten as the experiment above (the human, 2026-12-07); it stays within the unit tests' 300 ms
  per test, with fewer words per encoding where needed (an estimate of 40 to 130 ms before coverage).
- `inputs/` byte-identical; `./x bench` without a rise; the gate.

## What it changes
sim-macros (the fourth method, `facts` in `entry()`), `sim::desc` (`Isa::Facts`, the default, `Encoding::facts`),
sim-isa-armv8m (the facts of about 66 structs, the 27 constants), sim-vectors (the test, rules/reads.rs). The ten other
`Isa` implementors gain `type Facts`: the doc test (crates/sim/src/desc/mod.rs:34), sim/tests/unit/desc.rs:44, and
eight compile-fail tests in sim/tests/compile/fail/ with their `.stderr`; the lead hands them to the author
(AGENTS.md rule 3).

## Risks
- An instruction whose `emit` derives an access from runtime values can't give a static fact; the test shows each.
