# Feature 16: an executed vector for every pair

Status: agreed by the human (2026-12-01); the design read's 18 findings and the study of the oracles' disagreements
folded in. Milestone: [vectors-and-speed](README.md). On 3dc22c77b. Evidence: the measurement and the study of
2026-12-01, seed 1. Lands with [feature 17](systematic-vectors.md), which replaces its pass and its regenerated files;
its rulings, the UNPREDICTABLE words, the classifier, and the classes in parallel stay (the human, 2026-12-02).

## Goal
The vector generator claims rows that cover every pair of two fields' classes (tests/vectors/README.md). A row holding
a class that the rules exclude, or whose case the oracles drop, is dropped with its other pairs, and a vector in an IT
block whose condition fails executes nothing. An **item** is a pair of classes of two fields of an encoding, a class
of an encoding with one field, or an encoding with none. With the IT positions merged, 21 112 items are claimed; the
committed corpus executes 11 239; 8 966 have no word that may stand outside an IT block; 246 gave no vector there in
124 tries, of which 146 have only words that DDI0553 calls UNPREDICTABLE; **661 have one and miss it**, in 128
encodings. 1 983 vectors of them ran on the translator: 1 978 passed, 5 failed for the oracles' reasons. Done when the
items that can have an executed vector have one in the committed corpus, the ones that don't are named with their
reason, `gen` gives them for a new class by itself, the README says what is true, and `./x gate` passes.

## How
- **The pass** runs outside an IT block, after all rows of the class, so the rows' bytes and names stay and its
  vectors are appended. For each item that no executed vector of the run covers it draws cases with the item fixed and
  the other classes random. Each item has an RNG of its own, `seed ^ fnv1a(class, encoding, item)`. An executed vector
  is outside an IT block or has `condition_passed`.
- **Two bounds:** the search for a word (the rarest feasible item has a share of 0.34 %, so 2 000 draws, a constant
  with that reason) and, once a word is found, at most 124 oracle runs. A word search that fails ends the item as "no
  word", with no oracle run.
- **Covers:** a kept case covers an item only where its word classifies back to it (a list class "set" draws one
  register or all too). The classifier is the inverse of `value()`.
- **The summary** counts the "no word" items and names only those with a word and no vector, each with its reasons
  (oracles disagree, outside the windows, platform fault, unaligned pc load). The pass's tries have a line of their
  own; its `unexpected` lines are collapsed to one per item. Its disagreements are counted, never shrunk, recorded, or
  queued (the human).
- **A ruling with a condition:** `Ruling` gets `when: fn(Fields, &State) -> bool`; BKPT's is `always`. `ruled_outcome`
  and `accept` check it, with `condition_passed`, so that a failed condition that both oracles complete is a vector
  and not unexpected. New rulings, from DDI0553: a store with Rn = 15 (Rt allowed: not 15, not 13 but for STR; Rm not
  13 or 15; no writeback) is UNDEFINSTR ["if Rn == '1111' then UNDEFINED", §C2.4.224-240; 88 cases]; LDA, STL, STLH,
  LDM, LDMDB, STM, STMDB, LDRD, and STRD at an address that isn't a multiple of 4 (STLH, LDAH: 2) are UNALIGNED [§B7.6
  p.228, §E2.1.294 p.2041; 22 cases]. `unaligned_store_exclusive` becomes one, so `accept` has two checks in place of
  three.
- **No UNPREDICTABLE word:** the rules' `!pc(f, "n")` guards (`store_t`, `puw_store*`, STR* T2, T3, and register) go,
  so a word that is both UNPREDICTABLE and UNDEFINED isn't drawn [RNZWQ §C1.3.4 p.463; RDRSS §C1.4.3 p.468: a PC base
  with writeback]: 78 cases, 146 items. A case whose R13 a non-MSR instruction leaves with bits 1:0 set is rejected
  [RDSDB §C1.4.4 p.469; 84 cases].
- **Left to the hardware queue:** PLDW, YIELD, ISB in an IT block, MSR to MSP and PSP, the FP and unallocated words
  (the human).
- **Classes in parallel** (the human): `gen` runs the classes on several threads, each with its own Unicorn and QEMU,
  created, used, and dropped by its thread (neither is `Send`). The oracles' factory is a `dyn FnMut + Send` behind a
  `Mutex` held during creation. Workers return the generated classes; the main thread checks all files, then writes
  everything in class order. The thread count is `CARGO_BUILD_JOBS`, else 1; `--jobs N` overrides it. The first failed
  class in class order is named with its error; the others stop at the next case; nothing is written after a failure.
  **The spike comes first:** nothing here runs two Unicorns in one process, and the process-wide state of its code
  generator is unproven; `gen --class all` with 8 threads, five times, gives the same bytes as one thread, or the
  author stops and reports (processes in place of threads is the fallback).
- **BASEPRI:** a value MSR writes to BASEPRI or BASEPRI_MAX has its low 4 bits clear (beside `control_value`, renamed
  for both): this ISA keeps 4 priority bits, the oracles 8 [§B3.13: unimplemented bits RAZ/WI]. A translator unit test
  shows that the low bits are ignored, named or added by the author.
- **The committed files are regenerated** at their seeds (the human), by `gen --class all --seed 1`, seed 5 for stlex,
  seed 8 for strex. Allowed differences, each listed in the report: the appended vectors, about 407 and 230 KB; the 10
  msr-register vectors with low BASEPRI bits; the store-exclusives that are rejected, with the later names of their
  files; the vectors of the words and states that the rules above newly reject or rule; their disagreement records and
  queue lines. Anything else is a finding for the lead. The three STREX and STLEX OVERRIDES go; the ISA tests or a
  unit test of the translator keeps its UNALIGNED there.
- **No permanent check** of the corpus (the human).

## Public API
None: `gen`'s options and files are internal tooling.

## Tests that decide "done"
- **The classifier:** `classify(value(kind, class)) == class` for every kind (Shift with its amount, ModImm, Values,
  Mask, one-bit Imm, the List exception), and every committed format-3 word classifies.
- On toy oracles: an item whose row is impossible for another reason gets its vector; an item that only a failing
  condition covers isn't covered; an item no draw can keep is named with its reason and ends the pass, a "no word"
  item is counted and not named; a vector kept for one item covers another it classifies to, and not one it doesn't;
  the pass's disagreements are counted and nothing is recorded; the rows' vectors are those without the pass. Each
  fails without its rule.
- Each ruling's predicate at its boundary: n 14 and 15, Rt 12, 13, 15, W 0 and 1, address modulo 4 from 0 to 3; a
  failed condition in an IT block that both oracles complete is a vector, a ruled case names its rule and the other
  outcome, oracles agreeing on another outcome are listed, `check` fails where either stored outcome changes. The
  words of RNZWQ and RDRSS aren't allowed, and the nearest allowed ones are.
- An R13 left with bits 1:0 set is rejected, MSR to MSP and PSP is not.
- Same bytes with 1 and N threads on toys; the first failing class in order is named and every toy is dropped.
- BASEPRI writes have no low bits for SYSm 17 and 18; the others are drawn as before.
- The regenerated files' named leftovers equal the expected: of the 661 all covered, of the 246 the 100 that aren't
  UNPREDICTABLE either covered or named; each other one is explained. A second `gen` in a scratch root gives the
  committed files byte for byte. The ISA tests, `./x vectors check`, and `./x gate` pass.
- `gen`'s time before and after the pass and with 1 and 8 threads, measured, in the report.

## What stays open
- Items in IT blocks at their own positions (8 665 more vectors, the same items), pairs of state (values, flags,
  monitor), and values inside a class.
- Of the 407 vectors, 69 show only UNDEFINSTR.

## Docs
tests/vectors/README.md (the claim, the pass, the rulings, threads; drafted uncommitted, protected path), `USAGE`, the
module docs, vector-generator.md.

## Risks
- The pass's oracle runs: at most 100 x 124 more than the rows', concentrated in few classes, which bounds the
  parallel time.
- Memory: a Unicorn and a QEMU per thread (about 60 MiB a QEMU).
- "Never in 124 tries" is no proof that no vector exists.
