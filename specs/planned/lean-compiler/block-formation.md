# Feature 2: leaner block formation

Status: agreed by the human (2026-12-03), with `emitter.rs` in it; the design read's seven findings are folded in.
Milestone: [lean-compiler](README.md). Built beside feature 1, squashed and measured after
it.

## Goal
`write_block` takes 12.2 M of its own instructions over the 20 benchmarks, 466 per guest instruction, a quarter of
compiling. No single line dominates: formation copies an instruction's effects three times, and decides for every
instruction what only few need. Done when the compile instructions are at least 3 499 197 (7 % of the base,
5de55440d) below feature 1's squashed commit (the prototype, with the fast path in `plan`: 8.0 %; the author's number
before the rebase onto it is provisional), every block's code is equal ([the measurement](README.md#the-measurement)), and `./x gate` passes.

## How
- **The effects once.** `Plan::Emit` (translate/mod.rs:216) holds an `Instance`, whose effects `Item` (mod.rs:226) holds
  again. `Plan::Emit` holds the word and the `Emit` function; `Item.effects` is the one copy.
- **The common instruction first.** `Effects::quiet` says that an instruction has no UNPREDICTABLE case, no case in an IT
  block or at an unaligned address, and no mark. `instance_verdict` (mod.rs:267) begins with it: outside an IT block, a
  quiet instance is `Verdict::Instruction`, as the rest of the function would find. `plan` and the seam `verdict`
  (mod.rs:282) so keep one decision. If that costs the 7 %, the author stops and reports.
- **Whether it may leave, once.** `Item` holds the answer of `may_leave` (mod.rs:489), computed where the item is made, for a
  `Plan::Resolved` by whether it raises, in an IT block too; the liveness pass and `keep` read the field, which keeps
  the method's doc.
- **No condition outside an IT block.** `Emitter::instruction` (emitter.rs:216) calls the emit function directly where
  the instruction isn't in an IT block: its condition is AL there (it.rs:80), whose `test` writes nothing.

`fetch` (mod.rs:431) stays as it is, and so does every access, `Soc`, `BlockOut`, `Layout`, and `Context`.

## Public API
None.

## Mechanisms
Adds `Effects::quiet`, the fast path's one condition. `Emitter::instruction(word, emit, effects: &Effects,
site)` takes these in place of an `Instance`, and three calls in the tests (translate/tests.rs:245, :358, :492) have to follow with
no change of what they assert: the author drafts them and the lead commits them, since an author edits no test it
didn't write (the human, 2026-12-03). They compile only with the code and are the one exception the diff read allows.

## Deletes
The method `Item::may_leave`, whose rule moves to where the item is made; the `Instance` in `Plan`.

## Tests that decide "done"
- Oracle tests unchanged: the ISA vectors, the UNPREDICTABLE tests through the seam `verdict` (mod.rs:282), the stored
  cycles, and slicing.
- `quiet` equals, in both directions, its definition over the fields (`case`, `in_it_block`, `unaligned`, and `mark` all
  `None`), over a sample of every encoding with the resolved ones chained in, and over `Effects` built by hand with only
  one of the four set; both answers occur. `quiet` destructures `Effects` without `..`.
- `verdict` inside and outside an IT block, at an aligned and an unaligned pc, with and without the DSP extension, for a
  quiet instance and for one of each field: the fast path outside an IT block only.
- The code of every block equal, and the compile instructions, by the milestone's measurement.

## Risks
- **Conflicts with memory-access:** [where it meets memory-access](README.md#where-it-meets-memory-access). In
  `form_first` that branch changed only the parameter; the exit after a store that changed code is in
  `Emitter::instruction` (emitter.rs:224), where feature 2 keeps it after `advance`.
