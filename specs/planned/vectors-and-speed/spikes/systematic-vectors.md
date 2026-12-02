# Spike: systematic ISA vectors

Status: a spike's report for feature 17 (throwaway code on `study/systematic-vectors`, from 56d546888). Nothing under
`tests/vectors` is changed. Code: `crates/sim-vectors/src/systematic.rs` (the cases), `generate/sys.rs` (the runs),
`coverage.rs` (the counts). `./x vectors gen --class all --variant V --jobs 8 --root DIR` makes a corpus; the ISA tests
read it with `SIM_VECTORS_DIR`.

## Result
- **56 000 vectors (`single8e`)** run on the translator in 7 s on 6 cores (today 1.8 s), take 12.2 MB in format A
  (5.8 MB with zlib -9; JSON 37.1 MB), and `gen` makes them in 51 s with 8 threads (feature 16: 21 s).
- They execute 91 063 of 91 069 register pairs (today 10 211), all 3 850 combinations of two operands' five edges (today
  22, a stricter count than `edges.py`'s: distinct registers, every two operands), and 11 871 items of feature 16's
  definition (today 11 239, with its pass 11 863).
- **No translator bug.** 10 vectors differ from the translator, all of one known cause: the oracles execute words that
  DDI0553 leaves unallocated.
- Of 20 planted bugs they find 19; today's corpus and feature 16's find 17. The 20th is hidden by a generator rule.
- A pair design doesn't reach an operation with two values: the plain `single8` misses a planted shift by 32. The `e` rows
  (2 859 more) close that.

## How a case is made
**Columns.** An encoding's columns are its fields (a register field: each of 8 or 16 values, or today's groups; the others:
today's classes), one value column for each register it reads that is no base, index, or target, the memory's word for
loads, the carry (the whole NZCV for a condition), the monitor of a store-exclusive, and nPRIV for CPS, MRS, and MSR. A
value column has 4, 8, or 16 levels: 3, 5, or 12 edges, the rest irregular; a shift amount in a register has edges of its
own (0, 1, 31, 32, 33). So edges are columns of the same design and **cost no rows** where the registers already need
them: 256 rows hold two, three, or four 16-level registers and their values.

**Rows.** The base rows depend on the level counts alone: the orthogonal array of GF(q) (for example 256 rows of 16 x 16 for up to
17 columns: every two columns hold every pair exactly once), or a greedy design with fixed ties, whichever is smaller
after dropping rows the others make redundant. The estimate of 350 rows for four registers isn't needed: 185 of 307
encodings have 256. A row that the rules forbid is left out. Then each pair that no remaining row shows gets a replacement:
the row it stood in with one other column changed, else any row with the pair. A pair of two values counts only if both
registers really hold them (distinct, not SP or PC, not a base). In `single8`, 54 113 base rows give 39 820 that stand and
11 166 replacements.

**Everything else** is a hash of the identity (instruction, encoding, every column's level by meaning, the part, the
attempt): the value inside a class, registers, flags, pc, SP, BASEPRI, memory, PRIMASK. A vector's name is its row
(`udiv/T1 0c5`, or a replacement `udiv/T1 0c5+n=3,m:80000000`), so no index shifts.

**Roles as today, calculated:** a base in the data window, a branch target in the code window with the Thumb bit 7 times
in 8, the monitor open or the store's own. Three differences:
- A base of an access that must be aligned is aligned, and three rows of its own have offsets 1 to 3: else a share of the
  register pairs would show only UNALIGNED. Other bases are unaligned 1 time in 8.
- A base that is its own index holds the address divided by (1 + 2^shift). Today such a case always leaves the windows, so no
  indexed access with n = m is in feature 16's corpus (checked: LDR, LDRB T1, STR, LDRSH T2, TBB, TBH).
- A value is masked to a multiple of 4 only where the word writes SP, not for every MOV and ADD.

**Values chosen by the oracles:** 52 874 rows of `single8` need 1 753 second choices of the irregular parts (at most 8 per
row), and 189 extra rows for pairs whose row had no vector. 207 rows stay without one; no more than 6 register pairs are lost.

**IT blocks.** Per encoding 4 vectors: executed and skipped, last and not last, with conditions and masks from the identity;
and for `MOV (immediate)` T1, 632 vectors: each of the 15 conditions with each NZCV, and every ITSTATE an IT instruction
makes, passed and failed. Together 1 823 vectors in IT blocks of 52 981 (today 11 282 of 14 302), 900 skipped (today
5 634). Executed and skipped are shown for the same 297 and 299 encodings as today. With 2 per encoding (`-it2`) 580 fewer vectors
and one encoding fewer executed in a block, so 4 is the smallest set that keeps today's. The planted bugs of conditions,
ITSTATE, and flags in a block are found by both.

## Numbers
One machine with other load (load average in `systematic-vectors/gen-times.txt`, 6 to 20): the counts are exact, the times are not. Times of the ISA tests are
wall / user of a debug build, 6 tests in parallel.

| Corpus | Vectors | JSON | A | A, zlib -9 | gen, 8 threads (wall, user + sys) | ISA tests | Reg. pairs | Edge comb. | Items |
|---|---|---|---|---|---|---|---|---|---|
| possible | | | | | | | 91 069 | 3 850 | 21 112 claimed |
| today | 14 302 | | 2.6 MB | 1.0 MB | | 1.8 s / 6.4 s | 10 211 | 22 | 11 239 |
| feature 16 | 14 715 | 8.8 MB | 3.0 MB | 1.1 MB | 21 s, 113 s | 2.0 s / 7.1 s | 11 169 | 24 | 11 863 |
| `group4` | 9 425 | 6.3 MB | 2.2 MB | 1.0 MB | 40 s, 231 s | 1.0 s / 3.4 s | 13 004 | 1 383 | 11 859 |
| `group8` | 17 163 | 11.4 MB | 3.9 MB | 1.8 MB | 48 s, 321 s | 2.0 s / 7.5 s | 25 696 | 3 844 | 11 861 |
| `group8e` | 20 843 | 13.9 MB | 4.7 MB | 2.1 MB | 39 s, 311 s | | 29 281 | 3 844 | 11 861 |
| `single4` | 50 202 | 33.6 MB | 11.1 MB | 5.2 MB | 58 s, 450 s | | 91 062 | 1 386 | 11 871 |
| `single8` | 52 981 | 35.2 MB | 11.6 MB | 5.5 MB | 66 s, 489 s | 7.3 s / 24 s | 91 063 | 3 850 | 11 871 |
| `single8e` | 55 840 | 37.1 MB | 12.2 MB | 5.8 MB | 51 s, 465 s | 7.1 s / 31 s | 91 063 | 3 850 | 11 871 |
| `single16` | 70 055 | 46.9 MB | 15.5 MB | 7.2 MB | 86 s, 648 s | 7.3 s / 31 s | 91 063 | 3 850 | 11 871 |

- The name gives the variant: registers as single values or groups, the levels of a value column, `e` for the rows of an
  operation with two edges. Today's 2.6 MB is `dense.py`'s line; the others carry the row's name.
- Per class in `single8e`: 25 of 218 have fewer than 100 vectors, 117 have 200 to 299, the largest (`mov-immediate`) 780. A
  class's slowest test is 0.4 s of the gate's 10 s (`str-immediate`, uninstrumented; coverage's build isn't measured).
- Memory: the generator's process at most 77 MB (`single16`); the machine's QEMUs, 8 of them this run's, together 0.4 to 0.8 GB as in
  feature 16's note. The ISA tests' process 39 MB.
- 170 of `single8`'s about 480 CPU seconds are the search for replacements, mostly the 41 577 pairs no row can show, asked 400 times
  each. A real build should cut that; it isn't optimized here.
- `gen` with 5 and with 8 threads gives the same bytes.

## Locality
Planted changes against `single8` (52 981 vectors; `systematic-vectors/analyze.py locality`):

| Change | Gone | New | Changed | The same | Where |
|---|---|---|---|---|---|
| Rd 12 UNPREDICTABLE in UDIV T1 and ADD (register) T3 | 39 | 29 | 4 | 52 938 | those 2 encodings |
| Rn 14 with writeback UNPREDICTABLE in STR (immediate) T4 | 8 | 10 | 0 | 52 973 | that encoding |
| a sixth edge value in place of an irregular level | 237 | 240 | 9 020 | 43 724 | 243 encodings |

- The first two touch only their encodings; the same kind of change replaced 804 vectors in 9 files in feature 16's trial.
  The few changed are replacements whose neighbor changed (a replacement is skipped if an earlier one shows its pair).
- An edge more is a change about every value column, so it touches each row with that level. Appended as rows of their own,
  a new edge would touch no old vector. A level more, or a field's class more, makes new base rows of the encodings concerned.

## What they find
**Translator.** Every corpus on the translator: no bug.

| Cause | Vectors (`single8e`) | Kind |
|---|---|---|
| LDRD, STRD words of P 0, U 1, W 0 whose second halfword has bits 7:4 of x111 (the exclusives' space with sz 11): the oracles complete (a load of two words, a store-exclusive's status) or raise UNALIGNED; the translator raises UNDEFINSTR | 10 (9 LDRD, 1 STRD) | oracle question, settled: DDI0553 rB.z §C2.3.2.2.2 p.506 (no sz 11), §C2.3.2.2.3 p.506-507 (sz 00 to 10 only), as the existing override of `e8d0 ecff` (feature 16: 1 of 1) |

This is also the generator's gap: the rules let these words stand and `UNALIGNED_DUAL` leaves them out. A ruling
(UNDEFINSTR) turns them into `unexpected` lines. Words: `systematic-vectors/isa-single8e-fail.txt`.

**Oracles** (`single8e`, counted per attempt, so a lost row up to 8 times):

| Cause | Cases | Kind |
|---|---|---|
| PLDW writes the pc on QEMU | 1 880 | known, hardware queue |
| YIELD runs the next instruction on QEMU | 64 | known, hardware queue |
| MSR MSP, PSP with bits 1:0 set | 64 | known; the edges 1, -1, and max hit it more often |
| ISB in an IT block | 8 | known |
| Unaligned store-exclusive, both oracles complete | 80 (unexpected, 10 rows) | known, §E2.1.125 |
| FP word, UNDEFINSTR or NOCP | 1 | known (`fdf2 caab`) |
| Undefined words Unicorn completes and QEMU doesn't | 2 | `f90f 786d`, `f460 e1aa`: oracle question, DDI0553 leaves both unallocated |

The PLDW and YIELD cases are many because each lost row is tried 8 times; a rule that stops at a known disagreement is
cheap.

**A doubt about tests/vectors/README.md**, "Known oracle gap: undefined words both oracles execute": of 128 undefined
words here (112 outside an IT block, 16 in a block of AL), 125 raise UNDEFINSTR on both, the words of `b6xx`, `b7xx`, `b8xx`,
and `ba8x` included, 2 are Unicorn's (above), and 1 gave no vector. The 68 of 160 that today's class drops look like words in an IT block whose
condition fails, which nothing executes (80 % of its cases stand in a block, about half of these are skipped). I didn't
trace the words that the text names. If it holds, the class's 160 cases lose 68 for no reason.

**Rows without a vector** (207): 161 the disagreements above, 23 SP not a multiple of 4 (constant immediates to SP), 13
unaligned pc loads, 10 the unaligned store-exclusives.

## Planted bugs
20 bugs in the translator, switched by `SIM_PLANT`, in `systematic-vectors/plant.py`, committed before their results were read (a2d51142e). Chosen by
kind, from the lead's list and what breaks in a translator: registers (1 to 4), carry and flags (5 to 8, 12, 18), division
(9 to 11), saturation and counts (13 to 15), conditions and ITSTATE (16, 17), an address (19), SP (20). Cells: vectors that fail
more than without a bug; 0 = missed (bold). Data: `systematic-vectors/mutants.txt`.

| # | Bug | today | f16 | group4 | group8 | group8e | single4 | single8 | single8e | single16 |
|---|---|---|---|---|---|---|---|---|---|---|
| 1 | R7 copied from R6's host register | 62 | 65 | 121 | 369 | 464 | 1248 | 1242 | 1313 | 1919 |
| 2 | R11 read from R10's word | 529 | 579 | 626 | 1428 | 1840 | 4693 | 4896 | 5185 | 6288 |
| 3 | a destination that is also read is overwritten early | 14 | 16 | 18 | 35 | 66 | 29 | 32 | 38 | 63 |
| 4 | MLA with Ra R5 and Rm R11 adds R4 | 1 | 1 | **0** | **0** | **0** | 1 | 1 | 1 | 2 |
| 5 | ADC (register) without the carry in | 22 | 28 | 34 | 85 | 184 | 159 | 169 | 257 | 296 |
| 6 | LSRS by a register of 32: carry 0 | **0** | **0** | 3 | 2 | 3 | 7 | **0** | 3 | 3 |
| 7 | ASR #32: carry from bit 30 | 12 | 13 | 24 | 29 | 66 | 103 | 68 | 97 | 121 |
| 8 | a shift amount not cut to its byte | 7 | 7 | 8 | 29 | 29 | 38 | 44 | 44 | 75 |
| 9 | SDIV smallest / -1 gives the largest | **0** | **0** | 3 | 1 | 1 | 14 | 4 | 4 | 1 |
| 10 | SDIV of a negative by 0 gives -1 | 1 | 1 | **0** | 4 | 4 | **0** | 12 | 12 | 9 |
| 11 | UDIV by 2^31 and more gives 0 | 4 | 4 | 12 | 11 | 11 | 60 | 34 | 34 | 54 |
| 12 | QDADD's doubling doesn't set Q | 7 | 7 | 10 | 24 | 24 | 89 | 65 | 65 | 90 |
| 13 | QSUB as an add of the negation | 4 | 4 | 15 | 27 | 27 | 141 | 84 | 84 | 110 |
| 14 | a saturation sets Q at the bound itself | 3 | 3 | **0** | 7 | 7 | 26 | 37 | 37 | 43 |
| 15 | CLZ of 0 gives 31 | 1 | 1 | **0** | 4 | 4 | **0** | 25 | 25 | 16 |
| 16 | HI and LS ignore Z | 343 | 350 | 36 | 48 | 48 | 38 | 45 | 45 | 37 |
| 17 | ITSTATE loses a bit when it advances | 4076 | 3977 | 483 | 486 | 486 | 490 | 496 | 496 | 502 |
| 18 | 16-bit instructions set flags in a block | 132 | 132 | 210 | 205 | 205 | 201 | 199 | 199 | 201 |
| 19 | an index shifted by 3 is shifted by 2 | 69 | 69 | 62 | 96 | 96 | 512 | 508 | 508 | 553 |
| 20 | a write to SP keeps bits 1:0 | **0** | **0** | **0** | **0** | **0** | **0** | **0** | **0** | **0** |
| | found | 17 | 17 | 15 | 18 | 18 | 17 | 18 | **19** | 19 |

- **4** is one register pair: groups miss it, today's corpus has it by luck. **10, 15** need the value 0, which 3 edges leave out.
  **6** needs a triple (LSR, the value's bit 31, the amount 32). `single8` has the pairs and not the triple, so edge rows per
  operation are needed. `single16` finds 9 with one vector: 12 edges leave each pair of edges one row.
- **20** can't be found: the generator drops every SP write that isn't a multiple of 4 (Unicorn and QEMU differ). A translator
  unit test must keep it.
- Today's and feature 16's corpora find 6 and 9 in no vector: the two bugs the direction named.
- 20 bugs of one author are a sample, not a proof.

## Recommendation
**`single8e`:** registers as single values, 8 levels per value (5 edges), the `e` rows, 4 IT vectors per encoding. 55 840
vectors, 12.2 MB in format A. `single16` costs 14 000 more vectors for nothing found here; `group8e` is 20 800 vectors and
finds one bug less (one register pair), the choice if the size matters more than pairs of registers.

## What the note must decide
1. **Size:** 12.2 MB in format A (5.8 MB compressed) against 2.6 MB today, or `group8e` with 4.7 MB? Evidence: bug 4 and
   the 91 063 against 29 281 register pairs.
2. **Claim:** pairs of every two columns, values included, and triples of an operation with two edges (`e`)? Evidence: bug 6.
3. **Which edges:** 5 (0, 1, largest, smallest, -1; amounts 0, 1, 31, 32, 33)? With registers as single values, 3 miss two bugs; 12 found none more. No halfword or
   byte edges are in the 5; `single16`'s 12 have them and found nothing more, but no planted bug was a lane's.
4. **A new edge later:** in the design (9 020 changed vectors) or as appended rows (none)?
5. **IT:** 4 per encoding and the 632 of MOV, 1 823 in place of 11 282? The bugs 16 to 18 are found by `-it2` too; what is
   lost is more than one position per encoding (feature 16's "items in IT blocks" stay open).
6. **P 0, W 0 words of LDRD and STRD:** a ruling UNDEFINSTR, or no such words? Today's override by name goes either way, since names change.
7. **MSR to MSP and PSP:** masked to a multiple of 4 in the calculated state, so that the edge values don't hit the known disagreement?
8. **The undefined class:** check the README's "known oracle gap" (above) before the class is made anew; the words outside IT blocks alone?
9. **Disagreements:** a row is tried 8 times, so the 2 019 disagreements are mostly the same rows again (161 rows are lost to
   them); stop at the first known cause, and record as today (2 per encoding, shrunk)? The spike counts only.
10. **The search for replacements** (a third of `gen`'s CPU time) and the history it keeps (an earlier replacement can make
    a later one unneeded): accept, or a replacement for each pair on its own (more rows, pure locality)?
11. **Format A's header:** the row's name in a line costs 16 to 20 bytes and replaces the index; `gen` needs it nowhere.
12. **Roles that hold an index back:** index values stay a hash here, not a column; unaligned bases are 1 in 8 where allowed.

## What the spike didn't do
- No pass of feature 16, no shrinking, no capture queue; the sim-vectors unit tests don't compile at 56d546888 and
  weren't run, nor the gate.
- The operand table (`systematic::reads`) is the spike's own: `d` as a source, the accumulators; a real build derives it from the
  rules and checks it against the translator's effects.
- WFI is left out, as today.
- `edges.py` counts other things (7 classes, equal registers allowed); the 22 here is for every two operands of every
  encoding in distinct registers.
