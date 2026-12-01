# Feature 17: systematic ISA vectors

Status: a draft of the direction, agreed by the human (2026-12-01); the spike decides. Milestone:
[vectors-and-speed](README.md). Builds on [feature 16](pair-vectors.md): the rulings, the UNPREDICTABLE words, the
parallel `gen`, and the classifier of words; its squash waits for the spike.

## Goal
`./x vectors gen` makes its cases without a random sequence: registers and edge values in systematic combinations,
other values calculated from the case itself. A change to one rule then changes only the cases it is about.

## Why (measured on the 14 302 integer vectors of 3dc22c77b)
- **One sequence reshuffles:** rejecting the UNPREDICTABLE words of stores with Rn = 15 replaced 804 vectors in 9
  files (feature 16's trial), because every later draw of a class is another.
- **Edge values meet by luck:** each operand is drawn on its own. Of the 25 combinations of 0, 1, the largest, the
  smallest, and -1 for two operands, the executed vectors of SDIV, UDIV, and SMMUL have 1 each, those of SMULL, UMULL,
  QADD, and QSUB 0; none divides the smallest number by -1 ([edges.py](spikes/systematic-vectors/edges.py), these 7
  classes only).
- **Registers count by group** (r0 to r7, r8 to r12, SP, LR, PC), so two registers of a group are one case.

## Direction
- **Registers:** every pair of registers of every two register fields, 256 for two fields, about 256 to 350 rows for
  three or four (an estimate), by a covering design with fixed ties; not every combination (4 096 for three).
- **Values:** every combination of a few edges for two value operands, and irregular values calculated from the case's
  identity (instruction, encoding, fields, operand). No seed in `gen`. A search with other values stays as an option
  that writes nothing to the repository.
- **The format, A (the human, 2026-12-01):** one text line a vector, hex, the complete inputs, and of the outcome only
  what differs from the input; whatever isn't named is unchanged (the pc moves past the instruction), which the runner
  checks as today. Measured ([dense.py](spikes/systematic-vectors/dense.py)): 184 bytes a vector against JSON's 598;
  compressed 1.0 MB against 1.4 MB, so it saves reading time and the checkout's size more than the repository's. Not
  chosen: the outcome alone with the inputs recalculated (28 bytes), since a change of the generator would pair old
  outcomes with new inputs; a binary or compressed file, whose diff can't be read.
- The seed-5 and seed-8 files of STLEX and STREX go with the files they belong to.

## First
A spike: the number of vectors (50 000 to 80 000 by a rough estimate, 9 to 15 MB in format A), `gen`'s time, the time
of the ISA tests, and what the new vectors find in the translator. The human decides from it.

## Open
Flags, the carry in, the shift amounts, the IT positions, the exclusive monitor, and memory as axes; which of the
pairs of state become part of the claim (pair-vectors.md, "What stays open").
