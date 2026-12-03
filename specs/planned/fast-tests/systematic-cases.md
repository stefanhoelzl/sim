# Feature 8: every part of an ISA vector's case is systematic

Status: in planning; the human decided the feature and the regeneration of the vectors (2026-12-03). Spike first.
Milestone: [fast-tests](README.md). After feature 5, before feature 6.

## Goal
A case's fields, operand edges, flags, and IT places are systematic (vectors-and-speed feature 17); the rest is a
hash of the case's identity or a pseudo-random sequence seeded by it (tests/vectors/README.md, "Everything else of a
case"). Done when a rule chooses every part, no `Rng` is left in the generator's cases, both oracles agree on every
stored vector, the translator passes them, the new set catches what the old one did (below), and every unit test
of `sim-vectors` is under 100 ms of CPU.

## The parts (the spike proposes each rule)
| Part today | Rule |
|---|---|
| memory words (`generate::windows`, 8 844 words of a sequence a case) | a function of the address, each word and each byte of a word distinct; only the words the trace touched are computed (`prepare` steps the first oracle without them, `reduce` reads them) |
| R0 to R14 a row doesn't set | a marker per register, all distinct, within its role (base, index, target, value) |
| PRIMASK, FAULTMASK (two draws), CONTROL, BASEPRI, Q, GE, the inactive SP | columns where the instruction's outcome can depend on them, else fixed |
| three irregular values of an operand | a fixed list, each value with the fault it shows |
| base addresses, offsets, indexes, branch targets, the pc | columns of their classes: alignment, the window's ends, the sign |
| the word's irregular parts | levels of their fields |
| up to 8 attempts with other values | an ordered list of alternatives a row tries, or a rule that rules the case out before an oracle runs |
| the undefined words (64 of each width a class) | a covering of the fields that are free |

## The spike
On a few classes (ADD (register), LDR (register), STM, MSR, B, STREX): the rules above, and
- the rows and vectors a class, old and new, and the estimate for all (56 516 today);
- the pairs and triples shown and left, old and new;
- **detection:** a fixed list of translator mutants (flags, carries, byte order, sign extension, wrong register, wrong
  address, writeback, IT, special registers), the same list for both sets: each mutant the old set catches, the new
  set catches. This is the check that replaces "nothing changed"; a lost mutant is a finding, not a tolerance;
- both oracles' agreement, and the cases dropped with their reasons;
- the CPU of the generator, CLI, and parallel tests, and of the per-encoding ISA tests; why the two multi-threaded tests
  take 4.1 and 3.3 s under coverage (measured, not guessed).
The author stops and reports; the human decides each part's rule and the number of vectors.

## Then
All classes regenerated with Unicorn and QEMU; the old files and the pins of their lines replaced in the same commit;
the disagreement records and the capture queue kept where their case still exists, else listed for the human; the
README's section rewritten; `rng.rs` goes where nothing uses it (the cut cases and `./x fuzz` of `sim-engine` do).

## Public API
None: the generator and the vector files. The format stays A.

## Risks
- Fixed values find only what they were chosen for; values that differ from case to case may catch faults no list
  names. The detection comparison measures it; the human sees what it can't.
- Regeneration is add-only's exception (testing.md, "except a regeneration the human decides"): this decision is one.
