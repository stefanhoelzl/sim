# Feature 3c2: the plan from the decoder

Status: agreed by the human (2026-12-07); after its design read, [3c1](plan-columns.md) takes the columns, and this
note keeps the rest.
Milestone: [hw-oracle](README.md).

## Goal
The vector generator takes the ISA from `sim-isa-armv8m` alone. On 3c1's plan, the rules' last semantic parts go:
which words stand, the UNPREDICTABLE edges, and the letter names. Done when a comparison of the plan before and after
shows every pair and triple still shown, or each loss explained to the human; every class is recorded on the board
with `record --all --verify` finding no difference; the ISA tests pass; and `./x gate` passes.

## The design
- **Which words stand.** A word stands where the decode tables give its encoding and `__private::verdict` at a
  word-aligned pc and its place in an IT block is not UNPREDICTABLE (crates/sim-isa-armv8m/src/lib.rs:156-181), so
  the UNDEFINED words the plan tests today (PC_BASE, DUAL_UNDEFINED, P = W = 0; the `it-undefined-*` rows,
  others.rs:48-52, 124-128) stay. `pc_aligned` (plan.rs:332) becomes "UNPREDICTABLE at the pc plus 2". The rules'
  `functions`, `in_it`, and `writes_pc` go. The standing predicate is one function, which feature 4 bypasses for its
  rows.
- **The pruning, measured first.** Without the rules' per-field functions (rules/choose.rs:141-222) the plan filters
  whole words, which multiplies the candidates (LDRD about 13 400 against about 3 800) and lets the covering's
  rotations land on words that don't stand (plan/cover.rs:243-263, 392-424). A spike on the five largest encodings
  measures it against the target: no plan test over 100 ms of CPU, `./x vectors inputs --class all` within twice
  today's 0.32 s. If it misses, the decoder prunes per field, and the note comes back to the human.
- **The UNPREDICTABLE edges from the decoder.** WIDTH, MSB, AT_LEAST_ONE and _TWO, and BASE_LOWEST
  (rules/table.rs:147-297) become the values where the verdict changes, the plan probing a field's values given the
  fields before it (the human, 2026-12-07).
- **Decoder names.** Columns, levels, and the triple rows' ids take the decoder's field names (the human,
  2026-12-07): about 7 400 ids change once, and the record runs anyway.
- **Deleted:** `Rule.pattern`, `functions`, `in_it`, `writes_pc`, and `kinds`; `impl BitOr for State` of 3b's facts, a
  crate interface only the rules' tests used; the rules' tests that compared them
  with the decoder (rules/tests.rs, rules/typed.rs, rules/facts.rs, rulings.rs, dual.rs, functions.rs, choose.rs and
  table.rs tests); rules/reads.rs stays, its registration moved out of `mod rules`. Docs that describe rules:
  tests/vectors/README.md:9-11, 122-166, specs/architecture/testing.md:91-95,
  crates/sim-isa-armv8m/tests/isa/main.rs:21, and the module docs.
- **The hints that still encode the architecture** after 3c1 (`expanded`, a copy of T32ExpandImm; `unshifted`;
  `msr_value`; `MSR_WRITES`; the CPS and MSR state columns; `COPY_OF_M`; 3c1's diff read) take the decoder's own
  functions or the probing instead.
- **Crate interfaces.** The generator reads `__private::verdict` and `sim::desc::__private`; their docs say so
  (lib.rs:156).

## How "done" is shown
- **The comparison.** Before the rules' parts go, the author runs the plan before and after side by side and writes,
  per encoding, every pair and triple lost and every row added, with its cause, into a file beside this note; it goes
  to the human. BarrierOption's own values (typed-fields.md "Risks") are the human's choice with it.
- **The board.** The new inputs are recorded with `record --all --verify`, and the ISA tests run on them; where the
  simulator differs from the board on a new word, the model changes, as `nocp` did, and a larger change goes to the
  human.
- The tests others wrote that 3c2 changes or deletes, handed over by the lead (AGENTS.md rule 3).

## Public API
None: the inputs' format stays; their contents and the triple rows' ids change as the comparison lists.

## Risks
- The plan selects tests from the code it tests; the board decides every outcome, and the backlog's `A-vectors-fuzz`
  covers what the plan can't see.

## Invariants not enforced by types
- **`one-cycle-costs`**: the ISA the standing predicate asks (`crates/sim-vectors/src/cases.rs`, `ISA`) is built with
  one cycle per cost class, which `Armv8m::new` always accepts: its `RefillTooLarge` comes only of a refill over
  `i32::MAX` cycles. No type carries it: `Armv8m::new` takes any cost function and checks the refill at run time, and
  the verdict, which reads no cost, has no constructor without costs. Its exit: a constructor of the verdict's ISA from
  its configuration alone, without costs. The tests that check it from outside: every test that builds a plan (the
  first builds the ISA), among them cases/tests.rs `a_word_stands_where_the_verdict_isnt_unpredictable`, and every
  `./x vectors inputs`.

## Decisions
The human's, 2026-12-07, on [the comparison](comparison-3c2.md).
- The comparison is accepted: every loss is a renamed edge or a value the plan still shows, but STM T1's "all but the
  base", which is no verdict change.
- `BarrierOption` is a type of values of its own: every value the decoder accepts.
- `msr_value`, `MSR_WRITES`, the MSR and CPS state columns, and SSAT's `sh:'0'` stay hints for now; a backlog item
  takes them.
- The author's choices stand: edges by bisecting between test values of different standing, with the later fields at
  their first and last test values; a type of values of its own lists every value; the standing predicate
  `cases::stands`, with the invariant above; `ModImm::expand`, `ShiftType::decode`, and `SRType` public as crate
  interfaces.
