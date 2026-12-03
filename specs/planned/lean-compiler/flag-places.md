# Feature 1: the places of the flags as bytes

Status: agreed by the human (2026-12-03); the design read is open.
Milestone: [lean-compiler](README.md).

## Goal
The translator asks for the places of N, Z, C, and V at every boundary, exit, and change of EFLAGS. Each is a `Loc`, an
enum over an enum (translate/flags.rs:40, :53), matched one flag at a time: `Tracker::word` (flags.rs:109) takes 72 host
instructions a call over 23 476 calls, and `forget_host` (flags.rs:164) 71 over 16 042. Done when the four places are
bytes that one `u32` operation handles, the compile instructions fall by at least 5 % of the base (the prototype: 5.8 %),
every block's code is equal ([the measurement](README.md#the-measurement)), and `./x gate` passes.

## How
`Loc` becomes a byte, private to a module of its own under `flags`, which alone makes and reads its bits:

| Place | Byte | In a boundary's word |
|---|---|---|
| in its state word | 0 | 0 |
| in EFLAGS only | 1 | 1 |
| the constant 0, 1 | 2, 3 | 2, 3 |
| in both | 4 | 0 |
| dropped | 8 | 0 |

- Bits 1:0 are the place in a boundary's word, so `word` masks the four bytes and folds them, with no branch. The
  boundary's word keeps its layout, so `stopped`, `resumed`, and `Tracker::at` keep their meaning.
- `forget_host` turns byte 1 into 8 and byte 4 into 0, over all four at once. `after_flags` (flags.rs:438) calls it, then
  sets the flags it wrote to EFLAGS; `Loc::without_host` goes.
- `dropped` tests bit 3 of every byte. `store_all` returns at once where every flag is in its word or in both; a dropped
  flag doesn't take that return, so `Loc::place`'s `expect` still meets it.
- `Place` stays, and so does exhaustive matching on it: the constructor `Loc::at(Place)` and `Loc::known() ->
  Option<Place>`, `None` for a dropped flag, are the only ways in and out. No other code sees a byte.

A lookup table per place, the other shape tried, raised the compile instructions 1.2 %.

## Public API
None.

## Mechanisms
Replaces the enum `Loc` and its matches. Adds one invariant no type enforces, `loc-byte-valid`: a `Loc` holds one of
the six bytes above. The module upholds it: `Loc`'s constructors make only these, and `forget_host` maps each of them to
one of them.

## Deletes
The enum `Loc`, `Loc::without_host`.

## Tests that decide "done"
- Oracle tests unchanged: the ISA vectors, the stored cycles, slicing, and the stop and resume tests.
- A unit test over all 6^4 places with both values of `inverted`: `word`, `forget_host`, `dropped`, and the early return
  of `store_all` against their definitions, written out flag by flag over `Place`. It fails for a wrong mask or shift.
- The byte of each place is its `Place` back through `known`, and no other byte has one.
- The code of every block equal, and the compile instructions, by the milestone's measurement.

## Risks
- `store_all`'s early return skips no `note_reads`: `flags_into_words` (flags.rs:307-310) notes the reads before it.
- A flag in both at a join: `joined` (flags.rs:174) goes through `Loc::place`, as before.
