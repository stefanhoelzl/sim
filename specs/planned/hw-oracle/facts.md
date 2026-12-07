# Feature 3b: the translator's facts

Status: agreed by the human (2026-12-07), with its public API.
Milestone: [hw-oracle](README.md). Part of feature 3, [the plan from the decoder](plan-from-decoder.md), after
[3a](typed-fields.md).

## Goal
The plan can ask the ISA, per word, what typed fields don't say: a memory access and its shape, a pc load, an SP
write, the monitor, and the implicit state that matters. Done when a unit test in sim-vectors finds, over the 309
encodings, that these facts equal what the rules give today (crates/sim-vectors/src/plan.rs:375-419, 465, 536-579;
case.rs:145-259, 345-370; table.rs:17-54, 85-129), each known difference named; `tests/vectors/inputs/` stays
byte-identical; `./x bench` doesn't rise; and `./x gate` passes.

## Today
- `Effects` (crates/sim-isa-armv8m/src/translate/effects.rs:79-99) says only that a word touches memory and writes
  the pc. Size, extension, alignment, exclusivity, and "decrement before" are arguments of each instruction's `emit`
  (for example memory.rs:332; sync.rs:55; memory.rs:1261-1276); CLREX and the hints are unit structs
  (sync.rs:329-352, memory.rs:1714-1844); an SP write is known only to `Emitter::write` (translate/emitter.rs:462-470).
- The lowering keeps the decoded struct only for `emit` (crates/sim-macros/src/instruction.rs:182-230); the
  `Translation` trait has exactly `emit`, `effects`, and `cost` (instruction.rs:98, 142-151).

## The design
- **A fourth method.** `Translation` gains `fn facts(&self) -> I::Facts`, by default the ISA's empty facts;
  `Isa::Facts` is the ISA's type, so `sim` names none. The macro emits a per-encoding `FACTS` beside `EMIT`, which
  decodes again, as `EMIT` does (instruction.rs:203-209); the translator's path doesn't change.
- **Armv8-M's facts**: an access (load or store; size in bytes, or a count of words; exclusive; the alignment it
  needs; the base; an immediate or an index register with its shift; the offset of its first word; writeback; pre or
  post), a pc load and the alignment it needs, an SP write and its source, and the monitor (set by a load-exclusive,
  checked at an address and size by a store-exclusive, cleared by CLREX). About 61 instruction structs give them
  (memory.rs, sync.rs, `Tbb`, the SP writers, `Msr`).
- **One source for emit and facts.** Where `emit` takes a width, an extension, or "before" as an argument, the
  instruction names it once as a constant that both read, so the facts can't drift from the code they describe.
- **The implicit state by experiment.** The plan runs a word on the translator with each state kind changed (SPSEL,
  GE, BASEPRI, PRIMASK and FAULTMASK, the APSR flags) and keeps the kinds that change the result or that the word
  writes, the union over an encoding's words; the register experiment of crates/sim-vectors/src/rules/reads.rs:216-249
  becomes that. The pc's relevance comes from the facts and the typed fields (a literal, a branch offset, TBB with
  the pc), not from the experiment. `sim-engine` becomes a dependency of sim-vectors.
- **What stays test design.** `fix` (the MSR value cleared of bits, table.rs:121-129), the "decrement before" offset
  of -8 (case.rs:169-171), the monitor addresses `MIDDLE` and `ELSEWHERE` (case.rs:255-257), and the column choices
  stay the plan's: 3c puts them in the hints. The rule's CONTROL fix (clear 0b1100) and the translator's `and 3`
  (system.rs:372) answer different questions and aren't compared.

## Public API, for the human word for word
An instruction's translation may define `fn facts(&self) -> I::Facts`, which by default gives the ISA's empty facts;
`Isa::Facts` is the type of an ISA's facts.

## Tests that decide "done"
- The unit test of sim-vectors, per encoding, in the style of rules/tests.rs:228-280: each fact on the words the
  plan makes equals the rule's role, ruling, or name key; the state kinds of the experiment equal `Rule.state`. Known
  differences, each named in the test: the branches' `Pc` (from the facts, not the experiment), and the P = W = 0
  words the decoder calls UNDEFINED before their Rt check (memory.rs:301-305, 1103-1106).
- The experiment stays within the unit tests' 300 ms per encoding (a spike measures it first; above it, the result
  is computed once per process).
- `inputs/` byte-identical; `./x bench` without a rise; the gate.

## What it changes
sim-macros (the fourth method and `FACTS`), `sim::desc` (`Isa::Facts`, the default), sim-isa-armv8m (the facts of
about 61 structs, the shared constants), sim-vectors (the experiment, the test, the dependency on sim-engine),
rules/reads.rs (becomes the experiment).

## Risks
- The experiment is new production code in the generator; its cost per encoding is unmeasured.
- An instruction whose `emit` derives an access from runtime values can't give a static fact; the test shows each.
