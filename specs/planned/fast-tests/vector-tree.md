# Feature 12: the ISA vector generator's rows as a pruned tree

Status: agreed by the human (2026-12-05): the tree, with a spike first; the design read's eleven findings folded in
below. Milestone: [fast-tests](README.md). Feature 11's test restructuring follows it; its plan speedups are dropped.

## Today, and why it costs
An encoding's rule (crates/sim-vectors/src/rules/table.rs) says when its word is UNPREDICTABLE as code on a whole word
(`.u(|f| ...)`). So the plan learns which pairs of levels a valid word can show by enumerating every word of every
field value and asking the rule each time: SMLALBB T1 looks up about 170 000 words, 154 000 stand, about 3600
instructions a word, 559 M for its plan (fast-tests feature 11's profile). A covering design then picks the rows from
the levels, and a search finds a word for each row. Almost all words repeat what others showed: whether RdLo is R2 or
R5, both are a low register.

## The change
1. **Fields in an order, each with a function.** For each field of an encoding, in a fixed order, a function that gets
   the fields chosen before it and returns the levels it may take. Today's helpers (`bad`, `pc`, `count`, `listed`)
   stay. MLA's Rd, Rn, Rm: not SP or the pc; Ra: not SP. SMLAL's RdHi: not "the same as RdLo". LDM's list: not
   "contains Rn" where W is 1. BFI's msb: from lsb up. MOV (register) T3's Rd: from S and the shift chosen before it.
2. **Levels and their values.** A register field's levels are its groups (low, high, SP, LR, pc) and "the same as an
   earlier field"; a list's are properties (its count, whether it holds the base or the pc); an immediate's are its
   edges and the relations a rule needs (below, at, above another field). Each level names the one value its word
   takes (a low register: one fixed register; "the same as Rd": Rd's number).
3. **One walk builds the rows.** The tree grows a row field by field. A branch exists only where the field's function
   allows it, so no word that fails a rule is built. At each node it takes only the levels that still cover a pair of
   levels missing so far, so the covering design comes out of the same walk (an in-parameter-order construction). The
   values, the state, and the memory of a row stay as feature 8 makes them.

## What it replaces
The enumeration of every word, the reach, the covering design over the counts, and the replacement search. The rules'
`.u` closures become the field functions, rewritten from DDI0553 and checked against the manual one by one.

## After the design read (the human, 2026-12-05)
- **Why the tree and not levels alone:** group levels over today's enumeration, `.u` kept as a check on each word,
  would give most of the speed (MLA: 6^4 against 16^4 tuples) with no rule rewritten, but keep the enumeration, the
  reach, the covering design, and four row searches. The tree replaces them by one walk; the human chose it for that.
  Rows don't shrink: two 16-level value columns need at least 256.
- **A level picks a group; the value comes from the row** (as feature 8's markers do), different for two fields of one
  group, so a register's bits keep varying. Lists and immediates keep their pattern levels; relation levels (the
  same as a field, holds the base, below or above a field) come beside them.
- **One per-word predicate falls out of the field functions** (run in order on a word's fields): the comparison with
  the translator's UNPREDICTABLE verdict (feature 2's seam) stays, and so does `classify_fields`.
- **The decode tables stay a check on each leaf** (`found`, plan.rs:617-620: SEE lines, e.g. ADD (immediate) T3 with
  Rn 13); the walk backtracks where a leaf is another encoding's. `in_it`, `writes_pc`, `foreign` likewise.
- **Columns in an order:** the fields in each rule's order (pattern order but MOV (register) T3 and ADD/SUB SP-register
  T3, whose d needs y and i first), then the columns a field masks (values, memory, offsets, index, pc), then state.
  A pair counts only where both levels are held (`masks`, `without_effect`). `left` keeps its proof by an exhaustive
  walk over levels where a pair isn't shown.
- **Rows of other kinds** (triples, IT, unaligned, `again`) are walks over the same tree.
- **To decide after the spike:** `sim_vectors::design`'s users (sim-engine's cut tests, `undefined`, rules tests) and
  format A's row names (README:44), a file format.

## The spike, first
The field functions and the walk for MLA T1, SMLALBB T1, LDM T2, STM T1, LDRD (immediate) T1, MOV (register) T3, UBFX,
BFI, MSR (register), IT, STREX, beside today's plan, changing no vector: per encoding the rows, the plan's instructions,
every pair a valid word shows (against today's exhaustive enumeration), the rows against today's design, and what a
row's words look like. It stops and reports.

## Risks
- Every vector changes (other register numbers, other rows): a regeneration, the state comparison, the old pairs
  counted on the new set, and the hand-made mutants (266) and the same tenth of cargo-mutants on both sets: the
  new one loses none the old catches.
- A rule whose answer differs within a level must give that field its own levels (lists, SYSm, immediates); each such
  field is found while rewriting its rule.
- A walk that covers pairs greedily makes more rows than an orthogonal array where one fits; the count is measured.

## Tests that decide "done"
Each field function's rule has a unit test from DDI0553; the walk covers every pair a valid word can show (against a
brute-force check on small encodings); the regenerated set passes the translator, loses no state kind and no mutant
the old set catches; `./x gate`.
