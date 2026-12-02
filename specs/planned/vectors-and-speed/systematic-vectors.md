# Feature 17: systematic ISA vectors

Status: agreed by the human (2026-12-02) from the spike ([spikes/systematic-vectors.md](spikes/systematic-vectors.md),
`study/systematic-vectors` 16fcf134a). Milestone: [vectors-and-speed](README.md). On [feature 16](pair-vectors.md)'s
branch
(`feature16`): both land as one commit.

## Goal
`./x vectors gen` makes its cases without a random sequence: every pair of every two columns of an encoding's design,
registers as single values and operand values included, triples of an operation with two edges, and everything else a
hash of the case's identity. A change of one rule changes only the cases it is about. Done when the integer vector
files
are made anew in format A, the 19 of 20 planted bugs the spike's `single8e` found are found by the committed corpus,
the
translator passes them, and `./x gate` passes.

## The human's choices (2026-12-02)
- **`single8e`:** registers as single values, 8 levels per operand value (5 edges, the rest irregular), the `e` rows
  of an
  operation with two edges, about 56 000 vectors and 12.2 MB in format A.
- **The claim:** pairs of every two columns, values included, and triples of an operation with two edges. Edges 0, 1,
  the
  largest, the smallest, -1; shift amounts 0, 1, 31, 32, 33. A later edge is appended as rows of its own.
- **IT blocks:** 4 vectors per encoding (executed and skipped, last and not last) and, for MOV (immediate) T1, each
  condition with each NZCV and every ITSTATE an IT instruction makes.
- **LDRD and STRD words of P 0, W 0 with sz 11** are UNDEFINSTR by a ruling [DDI0553 rB.z §C2.3.2.2.2-3 p.506-507];
  the
  last override goes.
- **Disagreements:** a row stops at the first known cause; 2 per encoding are recorded, shrunk and queued, as today.
- **Format A** (systematic-vectors' direction): one line a vector, hex, complete inputs, the outcome only where it
  differs;
  the row's name in place of an index.
- **Feature 16** lands with this, without its pass of items and its regenerated files; its rulings, UNPREDICTABLE
  words,
  classifier, and parallel `gen` stay.

## How
The spike's construction (spikes/systematic-vectors.md, "How a case is made"), rebuilt as product code:
- **Columns and rows:** the orthogonal array over GF(q) or a greedy design with fixed ties, whichever is smaller; a
  row the
  rules forbid is left out; a pair no row shows gets a replacement row. Knowing early which pair can't stand (no word,
  or the rules) replaces the spike's search, which asked each of 41 577 such pairs 400 times (170 of 480 CPU seconds).
- **The operand table** (which registers an encoding reads) comes from the rules and is checked against the
  translator's
  effects by a test, not the spike's own table.
- **Roles as the spike's:** an aligned base where the access must be aligned, with three rows of offsets 1 to 3; a
  base
  that is its own index holds the address divided by (1 + 2^shift); a value masked to a multiple of 4 only where the
word
  writes SP, MSP, or PSP (the lead).
- **The undefined class:** first check tests/vectors/README.md's "known oracle gap" (the spike found 125 of 128
  undefined
  words raising UNDEFINSTR on both); words outside IT blocks or under AL, so none is lost to a failed condition.
- **Files:** format A, one file per class, `gen` and `check` and the ISA tests' runner read and write it; the JSON
  files
  of the integer classes go. The FP, stack-limit, and NOCP files and the disagreement records stay as they are. The
  seed-5 and seed-8 files go; `--seed` goes, and no option searches other values: the hash has no other input (the
  human, 2026-12-02).
- **Time:** `gen` measured on a quiet machine with 1 and 8 threads. The registers stay one QEMU message each: the QEMU
  tests' scripted gdbstub reads the pc from its `P` packet, so a `G` packet isn't simple (the lead, 2026-12-02).

## Public API
None: the generator, its options, and the vector format are internal tooling.

## Tests that decide "done"
- The design: every pair of every two columns is shown by a row that stands, or named with its reason; triples of the
  `e`
  rows; a change of one rule changes only its encoding's rows (the spike's locality table, as a test on toy oracles).
- `gen` with 1 and 8 threads, and twice, gives the same bytes.
- The planted bugs (spikes/systematic-vectors/plant.py), switched by a test-only seam or in a scratch copy: the 19
  found,
  by name; the 20th (SP's bits 1:0) kept by a translator unit test.
- Format A: read and written back byte for byte; a vector that changes any named or unnamed value fails `check` and
  the
  runner.
- The ISA tests on the new files, `./x vectors check`, and the gate; the ISA tests' time in the gate's coverage build.

## Mechanisms
Adds: the design, the hash of the identity, format A, the rulings above. Replaces: the random sequence, the seed, the
JSON
format for the integer classes, feature 16's pass of items. Texts that follow: tests/vectors/README.md (protected:
drafted,
the lead commits), vector-generator.md, pair-vectors.md's status.

## Risks
- 12.2 MB more in the checkout; 7 s in place of 2 s for the ISA tests.
- 20 bugs of one author are a sample, not a proof.

