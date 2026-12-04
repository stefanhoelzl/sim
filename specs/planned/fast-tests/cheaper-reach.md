# Feature 10: a cheaper `Reach::add`

Status: done (4c741e493, gate passed). Agreed by the human (2026-12-04): before feature 6 decides between cargo test and nextest. Milestone:
[fast-tests](README.md).

## Goal
`Reach::add` (crates/sim-vectors/src/plan/standing.rs) records the pairs of levels one standing word shows, once per
word of an encoding (up to 65 536). It is 78.6 % of the cycles of sim-vectors' library tests in one process under
coverage (cycles:u, perf report), where 16 threads take 336 s of CPU against 40 s on one: the threads share the
coverage counters of its tight double loop (LLVM's known contention; counter promotion helped little, 286 s). Done when
a plan's reach costs a fraction of today's in the plain and the coverage build, every generated vector stays the same,
and `./x gate` passes.

## The change
Many words show the same levels (a 4-bit register is one of few levels). The reach is built from each distinct tuple of
levels once, not once per word; the author measures the distinct count first and chooses the simplest form that cuts
the work (for example a set of distinct tuples, or a cheaper inner loop), with no draw and no output changed.

## Tests that decide "done"
- The regeneration of all vectors into an empty root, `--jobs 8`, compared with tests/vectors by `diff -r` of the
  format A files: identical.
- `Reach` keeps a unit test that a pair a word shows is reached and one no word shows isn't.
- Measured before and after: the instructions of MLA's and SMLAL's plan tests (plain, `./x perf stat -e
  instructions:u`), and sim-vectors' library tests in one process with 16 and 1 threads under coverage (CPU).
- `./x gate`.

## Decisions while building (the human, 2026-12-04)
- `Plan::masks` follows in this feature: what each non-field column shows is computed once per distinct input it
  depends on (the registers in their roles and the fields its rules read), not once per word; MLA's 38 416 words show 4
  distinct tuples of those columns. The inputs are shown by the code, and the regeneration proves no vector changes.
- `Plan::masks` stays as it is (the human): at most about 12 % of a plan test, and an exact small key would depend on
  what `fix` and `relative` read.
- From the generator review (2026-12-04, data in the reviewer's target/review-gen): (a)+(b) the reach keeps, per pair,
  the first standing word that shows it, filled in its own pass, and `standing_with` and `shows` start from it (one
  search per pair instead of millions of words: the design's time -62 %); (d) `Rsp` allocates its buffer once
  (rsp.rs:190-203 zeroes 4 KiB per read); (f) `add_named` in the enumeration's pass. Each keeps every vector
  byte-identical, which the regeneration shows.
- Backlog: the covering design cached by its counts (it helps one process only), QEMU's prelude to a breakpoint
  (needs `./x vectors check`), and one helper for the four row searches (changes rows: with a regeneration).
