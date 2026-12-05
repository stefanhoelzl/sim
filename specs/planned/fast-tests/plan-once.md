# Feature 11: each encoding's plan built once, mechanisms on toy encodings

Status: dropped (the human, 2026-12-06): after feature 12b, sim-vectors' 1536 tests take 1.8 s of wall time under
nextest, the slowest 0.40 s; a plan costs milliseconds. The toy encodings are backlog `B-vectors-toy-encodings`.
Milestone: [fast-tests](README.md).

## Goal
sim-vectors' tests build an encoding's whole plan (every standing word, the reach, the design) in each test that
looks at it: three plan tests per large encoding, and the rules tests build 618 plans for 939 tests (the generator
review). Under nextest no two tests share one. MLA T1's plan is about 200 M instructions after feature 10. Done when
each real encoding's plan is built once in the gate's run of sim-vectors, no rule loses its test, and `./x gate`
passes.

## The change
- **One test per real encoding** (ENCODINGS, test_each!): it builds the plan once and checks every per-encoding
  property today's plan and rules tests check on it: each row's word is its encoding's and stands where the row is,
  each row's word classifies to its levels, every pair is shown by a row that stands or is named, the rule finds the
  translator's UNPREDICTABLE cases, and the rest the author lists. A failure names the encoding and the property.
- **Mechanism tests on toy encodings** (toy.rs): a test of a mechanism (four register operands, two destinations, a
  replacement row, a triple, a retry, a record) uses a toy encoding shaped for it, written for the test, instead of
  MLA, SMLAL, or another large real one; each assertion stays, its expected values from the toy's rule.
- The author first lists every sim-vectors test that builds a real plan, with its plan count and instructions, and
  which group each goes to; a test that fits neither is reported before it changes.

## Tests that decide "done"
- No assertion is lost: a table of every old test and where its assertion is now.
- The note's mutation checks of features 5, 8, and 10 still fail their tests (a field mask one bit short, a pair
  count off by one, a window one word late, a wrong first word).
- Before and after: the summed CPU of sim-vectors' tests under nextest, plain and coverage; the slowest test; the
  per-encoding tests each under 100 ms alone.
- `./x gate`.

## Decisions while building (the human, 2026-12-05)
- Step 1 (which tests build real plans, the design of the one per-encoding test, the toys) is done; the data is in the
  author's target/plan-once. The plan speedups the human first agreed (a pair-only replacement search, a cheaper
  reach, the masks key) are dropped: feature 12's tree replaces the parts they speed up. This feature follows feature
  12, its toys written in the tree's rule form.
