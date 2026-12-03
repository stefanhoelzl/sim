# Feature 1: the places of the flags as bytes

Status: agreed by the human (2026-12-03); the design read's seven findings are folded in.
Milestone: [lean-compiler](README.md).

## Goal
The translator asks for the places of N, Z, C, and V at every boundary, exit, and change of EFLAGS. Each is a `Loc`, an
enum over an enum (translate/flags.rs:40, :53), matched one flag at a time: `Tracker::word` (flags.rs:109) takes 72 host
instructions a call over 23 476 calls, and `forget_host` (flags.rs:164) 71 over 16 042. Done when the four places are
bytes that one `u32` operation handles, the compile instructions fall by at least 5 % of the base (the prototype on
memory-access's 5de55440d: 5.8 %), every block's code is equal ([the measurement](README.md#the-measurement)), and `./x gate` passes.

## How
The module `flags/places.rs` holds the byte `Loc` and `Places`, the four of them; their bytes are private to it. `Tracker`
holds a `Places` and `inverted`, and its `word`, `forget_host`, and `dropped` delegate.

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
- `dropped` tests bit 3 of every byte. `Places::all_stored`, every flag in its word or in both, is the early return of
  `store_all`; a dropped flag isn't stored, so `Loc::place`'s `expect` still meets it.
- `Place` stays, and so does exhaustive matching on it. The interface of `Loc`: `at(Place)`, the constants `HOST` and
  `DROPPED`, `Default` (in its word), `PartialEq`, `known() -> Option<Place>`, and `place()` with its `expect`. `Places`
  gives and sets one flag's `Loc`. No other code sees a byte.

A lookup table per place, the other shape tried, raised the compile instructions 1.2 % on the
prototype; the feature's commit enters it in `FAILED_APPROACHES.md`.

## Public API
None.

## Mechanisms
Replaces the enum `Loc` and its matches. Adds the invariant `loc-byte-valid`: a `Loc` holds one of the six bytes above.
- Why no type carries it: an enum is a byte for free, but a byte becomes an enum again only by a match per flag, the cost
  this feature removes, or by `unsafe`.
- The module upholds it: the constructors make only these bytes, and `forget_host` maps each to one of them. `known`
  gives `None` for any other.
- Its entry stands beside `dropped-flag-unread` in [translator.md](../handler-tier/translator.md), whose file for that
  one follows `Loc::place`; the site is the doc comment of `Loc`.

## Deletes
The enum `Loc`, `Loc::without_host`.

## Tests that decide "done"
- Oracle tests unchanged: the ISA vectors, the stored cycles, slicing, and the stop and resume tests.
- Unit tests in `places.rs`, over all 6^4 places: `word`, `forget_host`, `dropped`, and `all_stored` against their
  definitions, written out flag by flag over `Place`; `Tracker::word` with both values of `inverted`.
- `known` gives the `Place` of each `at(Place)` back, and `None` for the dropped byte and, in the same test, for every
  byte that is none of the six.
- The code of every block equal, and the compile instructions, by the milestone's measurement; `./x bench
  --write` where a number moves.

## Risks
- `store_all`'s early return skips no `note_reads`: `flags_into_words` (flags.rs:307-310) notes the reads before it.
- A flag in both at a join: `joined` (flags.rs:174) goes through `Loc::place`, as before.
