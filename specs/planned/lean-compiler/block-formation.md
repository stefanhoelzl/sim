# Feature 2: leaner block formation

Status: agreed by the human (2026-12-03); the design read is open.
Milestone: [lean-compiler](README.md). After feature 1.

## Goal
`write_block` takes 12.2 M of its own instructions over the 20 benchmarks, 466 per guest instruction, a quarter of
compiling. No single line dominates: formation copies an instruction's effects three times, and decides for every
instruction what only few need. Done when the compile instructions fall by at least 7 % of the base beyond feature 1
(the prototype: 8.0 %), every block's code is equal ([the measurement](README.md#the-measurement)), and `./x gate` passes.

## How
- **The effects once.** `Plan::Emit` (translate/mod.rs:216) holds an `Instance`, whose effects `Item` (mod.rs:226) holds
  again. `Plan::Emit` holds the word and the `Emit` function; `Item.effects` is the one copy.
- **The common instruction first.** `Effects::quiet` says that an instruction has no UNPREDICTABLE case, no case in an IT
  block or at an unaligned address, and no mark. Outside an IT block, the verdict on such an instance is
  `Verdict::Instruction` by `instance_verdict` (mod.rs:267): `case` finds none, `unaligned` and `ge` are none, and the DSP
  test needs a mark. `plan` (mod.rs:305) returns its code and cost at once; every other instruction takes the verdict as
  before.
- **Whether it may leave, once.** `Item` holds the answer of `may_leave` (mod.rs:489), computed where the item is made;
  the liveness pass and `keep` read it.
- **No condition outside an IT block.** `Emitter::instruction` (emitter.rs:216) calls the emit function directly where
  the instruction isn't in an IT block: its condition is AL there (it.rs:80), whose `test` writes nothing.

`fetch` (mod.rs:431) stays as it is, and so does every access, `Soc`, `BlockOut`, `Layout`, and `Context`.

## Public API
None.

## Mechanisms
Adds `Effects::quiet`, the fast path's one condition. `Emitter::instruction` takes the word, the emit function, and the
effects in place of an `Instance`, and three calls in the tests (translate/tests.rs:245, :358, :492) have to follow with
no change of what they assert: the author drafts them and the lead commits them, since an author edits no test it
didn't write (the human, 2026-12-03).

## Deletes
`Item::may_leave`'s match, the `Instance` in `Plan`.

## Tests that decide "done"
- Oracle tests unchanged: the ISA vectors, the UNPREDICTABLE tests through the seam `verdict` (mod.rs:282), the stored
  cycles, and slicing.
- A test over a sample of every encoding: where `quiet` holds outside an IT block, `instance_verdict` is
  `Verdict::Instruction` at an aligned and an unaligned pc, with and without the DSP extension. `quiet` destructures
  `Effects` without `..`, so a field added to it doesn't compile until `quiet` names it.
- The code of every block equal, and the compile instructions, by the milestone's measurement.

## Risks
- **Conflicts with memory-access:** `translate/mod.rs` and `emitter.rs` are also its files. The overlap is `form_first`
  and `instruction`, where the branch added the exit after a store that changed code; feature 2 keeps that exit after
  `advance`. The milestone's branch rebases onto memory-access's tip before the gate.
