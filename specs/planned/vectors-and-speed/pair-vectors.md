# Feature 16: an executed vector for every pair

Status: agreed by the human (2026-12-01); the design read's 18 findings folded in, its two human questions open
(marked below). Milestone: [vectors-and-speed](README.md). On the mutation review's tests (`vectors-tests`). Evidence:
the measurement of 2026-12-01 at cc0142703, seed 1.

## Goal
The vector generator claims rows that cover every pair of two fields' classes (tests/vectors/README.md). A row holding
a class that the rules exclude, or whose case the oracles drop, is dropped with its other pairs, and a vector in an IT
block whose condition fails executes nothing. An **item** is a pair of classes of two fields of an encoding, a class
of an encoding with one field, or an encoding with none. With the IT positions merged, 21 112 items are claimed; the
committed corpus executes 11 239; 8 966 have no word that may stand outside an IT block; 246 gave no vector there in
124 tries; **661 have one and miss it**, in 128 encodings. 1 983 vectors of them, 3 states each, ran on the
translator: 1 978 passed, 5 failed for the oracles' reasons, none a translator bug. Done when those items have
executed vectors in the committed corpus, `gen` gives them for a new class by itself, the README says what is true,
and `./x gate` passes.

## How
- **The pass** runs outside an IT block, after all rows of the class, so the rows' bytes and names stay. For each item
  that no executed vector covers it draws cases with the item fixed and the other classes random. Each item has an RNG
  of its own, `seed ^ fnv1a(class, encoding, item)`, so the result doesn't depend on which other items are left, and a
  second run gives nothing new but by a kept case.
- **Two bounds:** the search for a word (the rarest feasible item has a share of 0.34 %, so the limit is 2 000 draws
  of its own, a constant with that reason) and, once a word is found, at most 124 oracle runs. A word search that
  fails ends the item as "no word", with no oracle run.
- **Covers:** a kept case covers an item only where its word classifies back to it (a list class "set" draws one
  register or all too). The classifier is the inverse of `value()`; a committed word in no class is an error. Covered
  are the items of the vectors this run kept and of the class's committed files: format 3, the header's `class` equal
  to the class's name; formats 1 and 2 are skipped, as `check` does; a parse error is an error. A vector counts
  outside an IT block or where `condition_passed` holds (the mutation review's).
- **The summary** counts the "no word" items and names only those with a word and no vector, each with its reasons
  (oracles disagree, outside the windows, platform fault, unaligned pc load). The pass's tries count as `attempts` and
  `rejected` of their own line; its `unexpected` lines are collapsed to one per item.
- **`gen --missing`** skips the rows and writes `<class>-pairs.json` (`--out` for a later round), and no file where it
  has no vectors. The existence of files is checked only for those about to be written, all before any is written. The
  pass's disagreements are counted, never shrunk, recorded, or queued (the human's question 1): the queue file of seed
  1 exists for 27 of the 125 classes, and a colliding id would be skipped silently.
- **Classes in parallel** (the human): `gen` runs the classes on several threads, each with its own Unicorn and QEMU,
  created, used, and dropped by its thread (neither is `Send`). The oracles' factory is a `dyn FnMut + Send` behind a
  `Mutex` held during creation. Workers return the generated classes; the main thread checks the files, then writes
  everything in class order. The thread count is `CARGO_BUILD_JOBS`, else 1; `--jobs N` overrides it. The first failed
  class in class order is named with its error; the others stop at the next case; nothing is written after a failure
  (today the earlier classes are). **The spike comes first:** nothing here runs two Unicorns in one process, and
  process-wide state of its code generator is unproven; `gen --class all` with 8 threads, five times, gives the same
  bytes as one thread, or the author stops and reports (processes in place of threads is the fallback).
- **BASEPRI:** a value MSR writes to BASEPRI or BASEPRI_MAX has its low 4 bits clear (beside `control_value`, renamed
  for both): this ISA keeps 4 priority bits, the oracles 8 (§B3.13: unimplemented bits RAZ/WI). A translator unit test
  shows that the low bits are ignored; named or added by the author.
- **The committed files:** one new file per class with missing items, 125 classes, about 407 vectors and 230 KB (the
  measurement's greedy choice; the pass takes items in order, so more). No existing file changes. The ISA tests list
  files by hand: 125 new `run_files!` lines in tests/isa/main.rs, `<name>_pairs`, drafted by the author and committed
  by the lead.
- **No permanent check** of the corpus (the human): the files are add-only, the pass has its tests, and `gen
  --missing` can be run again.

## Public API
None: `gen`'s options and files are internal tooling.

## Tests that decide "done"
- **The classifier:** `classify(value(kind, class)) == class` for every kind (Shift with its amount, ModImm, Values,
  Mask, one-bit Imm, the List exception), and every committed format-3 word classifies.
- On toy oracles: an item whose row is impossible for another reason gets its vector; an item that only a failing
  condition covers isn't covered; an item no draw can keep is named with its reason and ends the pass, a "no word"
  item is counted and not named; committed items aren't drawn; a vector kept for one item covers another it classifies
  to, and not one it doesn't; the pass's disagreements are counted and nothing is recorded. Each fails without its
  rule.
- Same bytes with 1 and N threads on toys; the first failing class in order is named and every toy is dropped.
- BASEPRI writes have no low bits for SYSm 17 and 18; the others are drawn as before.
- The corpus run's named leftovers equal the measured lists (the 661 all covered, the 246 left); each extra one is
  explained in the report. The ISA tests run the new files; `./x vectors check` passes.
- **`gen --class all --seed 1` gives the same files but for a listed set** (the human's question 2): the rows' vectors
  in the same order, and the pass's after them; stlex and strex differ as today (one vector each, and later names),
  and the 10 msr-register vectors whose Rn has low bits (0024, 0027, 0033, 0040, 0042, 0067, 0091, 0092, 0101, 0104).
  The committed files stay as they are.
- `gen`'s time before and after the pass and with 1 and 8 threads, measured, in the report.

## What stays open
- Items in IT blocks at their own positions (8 665 more vectors, the same items), pairs of state (values, flags,
  monitor), and values inside a class.
- The 246 items without a vector outside an IT block: mostly stores and preloads with PC as base, where the oracles
  disagree or leave the windows. Of the 407, 69 show only UNDEFINSTR.

## Docs
tests/vectors/README.md (the claim, the layout row `<class>-pairs.json`, usage, pass, threads; that a `--missing`
file's content depends on the corpus besides the seed, so the header's seed alone doesn't reproduce it: drafted
uncommitted, protected path), `USAGE` (`--missing` is the first option without a value), the module docs,
vector-generator.md.

## Risks
- The pass's oracle runs: at most 246 x 124 more than the rows', concentrated in two classes (strh-register and
  strb-register have 42 leftovers each), which bounds the parallel time.
- Memory: a Unicorn and a QEMU per thread (about 60 MiB a QEMU).
- "Never in 124 tries" is no proof that no vector exists.
