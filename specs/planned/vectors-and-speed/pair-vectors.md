# Feature 16: an executed vector for every pair

Status: agreed by the human (2026-12-01), before its design read. Milestone: [vectors-and-speed](README.md). On the mutation review's tests. Evidence: the
measurement of 2026-12-01 at cc0142703, seed 1 (below).

## Goal
The vector generator claims rows that cover every pair of two fields' classes (tests/vectors/README.md). A row holding
a class that the rules exclude, or whose case the oracles drop, is dropped with its other pairs, and a vector in an IT
block whose condition fails executes nothing. With the positions merged, 21 112 pairs are claimed; the committed
corpus executes 11 239; 8 966 have no word that may stand there; 246 gave no vector outside an IT block in 124 tries;
**661 have one and miss it**, in 128 encodings (STRD 36, LDRD 33, SMLAxy 21, ADD 20, ADC 19). 1 983 vectors of them, 3
states each, ran on the translator: 1 978 passed, 5 failed for the oracles' reasons (below), none a translator bug.
Done when those pairs have executed vectors in the committed corpus, `gen` gives them for a new class by itself,
the README says what is true, and `./x gate` passes.

## How
- **The pass:** after an encoding's rows outside an IT block, for each pair of its fields' classes that no executed
  vector covers, `gen` draws cases with that pair fixed and the other classes random until one is kept, at most 124
  times, through the same checks as any case. A pair that a kept case covers on the way is done. `gen`'s summary
  counts the pairs left over and names them in the output.
- **Covered** are the pairs of the vectors this run kept and of the class's committed files, where the vector is
  outside an IT block or its condition passes.
- **`gen --missing`** skips the rows: the pass alone, against the committed files, into a new file
  `<class>-pairs.json`. A second `--missing` adds nothing.
- **Classes in parallel** (the human): `gen` runs the classes on several threads, each with its own Unicorn and QEMU; a
  class's random sequence is its own (`seed ^ fnv1a(class name)`), so the files don't depend on the number of threads,
  and the output keeps the classes' order. Today `gen` is one thread that waits for QEMU's answer to one small request
  after another (about 26 000 waits a second; QEMU has 64 % of the CPU time). The number of threads follows `x`'s rule
  for builds; a QEMU that fails ends the run with its class named, and no QEMU is left.
- **The committed files:** one new file per class with missing pairs, 125 instructions, by the measurement about 407
  vectors and 230 KB (a greedy choice from 1 983; the pass takes pairs in order, so a little more). No existing file
  changes. Each passes on both oracles (`./x vectors check`) and on the translator.
- **No permanent check** of the corpus (the human): the files are add-only, the pass has its tests, and `gen --missing`
  can be run again.
- **BASEPRI:** a value MSR writes to BASEPRI or BASEPRI_MAX has its low 4 bits clear, as BASEPRI's start state has:
  this ISA keeps 4 priority bits, the oracles 8 (§B3.13: unimplemented bits RAZ/WI). It made 3 of the 5 failures; the
  other 2 are unaligned STREXH, which the generator rejects since the mutation review.

## Public API
None: `gen`'s option and files are internal tooling.

## Tests that decide "done"
- On toy oracles: a pair whose row is impossible for another reason gets its vector; a pair that only a failing-
  condition vector covers isn't counted as covered; a pair no draw can keep is named and ends the pass; the committed
  files' pairs aren't drawn again. Each fails without its rule.
- A BASEPRI write has no low bits, for SYSm 17 and 18; the other special registers are drawn as before.
- `gen --class all --seed 1` writes the same bytes with 1 thread and with several; a class whose oracle fails is named,
  and the other threads' QEMUs end.
- The ISA tests run the new files; `./x vectors check` passes; a second `gen --missing` over the corpus writes nothing.
- `gen --class all --seed 1` without `--missing` still gives the committed vectors of the rows in the same order, the
  pass's vectors after them (or the difference is listed and the human decides).

## What stays open
- Pairs in IT blocks at their own positions (8 665 more vectors, the same pairs), pairs of state (values, flags,
  monitor), and values inside a class.
- The 246 pairs without a vector outside an IT block in 124 tries: mostly stores and preloads with PC as base, where the
  oracles disagree or leave the windows. Of the 407, 69 show only UNDEFINSTR.

## Risks
- The pass's tries are oracle runs; `gen` takes 59 s now, about 10 s with 8 threads (an estimate): the report gives both.
- Memory: a Unicorn and a QEMU per thread (about 60 MiB a QEMU).
- "Never in 124 tries" is no proof that no vector exists.
