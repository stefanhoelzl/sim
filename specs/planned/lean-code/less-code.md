# Feature 1: less code for the same work

Status: in its design read. Milestone: [lean-code](README.md). Evidence: [spikes/lean-code.md](spikes/lean-code.md),
whose prototypes are P1 (flags and shifts), P2 (encodings), and P4 (`imul` and shifts).

## Goal
The prototypes together cut the cycles by 6.4 % over all 20 benchmarks, aha-mont64 by 28 %. Done when they are built,
the cycles of all 20 are measured against the base, no benchmark is slower beyond its A/A spread, and `./x gate` passes.

## How
**Flags only where they are read** (P1). Liveness knows each instruction's flags read later
(translate/mod.rs `liveness`); the emitters use it only as all or nothing (emit.rs `sets_flags`), and `clobber`,
`before_flags`, and `store_flag` (flags.rs) store every flag that is only in EFLAGS.
- `Emitter` holds `keep`, the flags the instruction or a later one reads (`live | reads`; every flag in an IT block),
  which `write` (translate/mod.rs) sets before each instruction; it starts as all. `clobber` and `before_flags` store
  only flags of `keep`.
- A flag left out is nowhere: the new place `Loc::Dropped`. `forget_host` turns `Host` into `Dropped`, `Both` into
  `Mem`. In a boundary's word it is 0, as `Mem`: `stopped` leaves the state's value, and `resumed` needs none.
- A boundary with a dropped flag is one whose state the code doesn't hold: `Stale::after` takes "a flag is dropped" and
  counts `span` there too, so a stop re-runs the instructions since the last exact boundary, the mechanism of
  [feature 9](../vectors-and-speed/early-exits.md) unchanged (sim-engine boundaries.rs `inside`).
- No dropped flag is read: every flag is live before an access, a pc write, a raise, and in an IT block, so each exit
  and join finds every flag somewhere.
- `clobbers_flags_with_carry` takes the carry from EFLAGS before it forgets them, so `adds; adcs` with dead result flags
  is `add; adc`, not four `setcc`, a `cmp byte`, and a `cmc`.
- `Carry::Dead`: a logic instruction whose C nobody reads writes none (`logic_kind`, no `bt` and `setc`).
- LSLS, LSRS, ASRS by 1 to 31 are `mov` and `shl`, `shr`, `sar`, whose CF is the last bit out (`Carry::FromHost`), not
  `mov imm; shlx; bt; setc; test`. LSR and ASR by 32, ROR, and RRX stay.

**Free flags** (P4). `Emitter::host_flags_free`: no flag of `keep` is only in EFLAGS. There MLA, MLS, and the shifted
operands (`shifted`) use `imul` and `shl`, `shr`, `sar` in the flag-clobbering scope, else BMI2's forms as today. MUL
(data.rs) keeps `mulx`, as in the prototype.

**Short encodings** (P2). 8-bit displacements for the flag words, R8 to R12, the budget, and the regions' host
addresses; 8-bit displacements of `lea` and 8-bit immediates of ADD, SUB, AND, ORR, EOR, and CMP where the value fits.
- An offset is an `i8` by construction: a `const` assertion where it is made, no `as` cast.
- dynasm picks the 32-bit immediate for `cmp reg, imm8` and for `sub` and `add` of memory, since its table lists that
  form first without the exact-size mark: one helper for each writes the bytes, checked by a test against objdump's
  or dynasm's own register forms.

## Public API
None. `Layout`'s offsets stay `i32`; crate interfaces only.

## Deletes
`bt` and `setc` of the dead carries and of shifts; nothing is kept beside. `BMI2` forms stay where flags are live.

## Tests that decide "done"
- Oracle tests: the ISA vectors, the stored cycles, slicing, feature 9's stop and resume tests, and the benchmarks'
  self-checks (`./x gate`) pass unchanged.
- Unit tests of the author: `adds; adcs` with dead flags compiles to `add; adc` and no flag store; each place drops
  only dead flags (a flag read by a later ADC, IT, condition, or access is stored); LSLS, LSRS, and ASRS at 1 and 31 with
  each flag live; a stop at every boundary of a block with dropped flags equals the cap-1 run.
- 28 tests of other authors pin today's bytes; the prototype P2 fails them. Two kinds: expected bytes (the forms get
  shorter), and the scan `no_code_accesses_a_flag_word_but_by_its_byte`, which finds flag words by their 32-bit
  displacement and is blind to an 8-bit one. **The human's to decide** (Rule 3): the proposal is feature 9's way, the
  author drafts the edits uncommitted, each expected value derived from the instruction's encoding and the scan made to
  see the 8-bit form; the lead commits them, and the diff read checks each. No test edits were made in the prototype.
- Cycles A/B on all 20 (the profile's `ab.py`, 5 rounds, the minimum, base twice for the A/A). P2 shows there only:
  `./x bench` counts instructions.
- Speed check: instructions fall by 2.6 % over all 20, so `bench/numbers.toml` is written anew.

## Risks
- crc32 was 3.6 % slower under P4 (P1 and P2 +0.2 and +0.5 %), unresolved: noise is up to 7 % at 3 rounds. The author
  measures it; a part that is slower beyond its A/A is left out and its reason noted.
- Shorter code and the 5-byte stop patch (`no-jump-into-a-patch`): a jump target inside an instruction stays 5 bytes past
  its start, since the region check and the conditional jumps keep their 32-bit forms. The invariant's test covers it.
- More boundaries have a `span`; the author reports the share and a stop's cost beside feature 9's 5.2 %.
- The study ran the release test suite after two rebuilds with 2 tests, then 1, timed out (10 s limit), not seen again;
  which ones isn't known. The author looks for them.
- The figures are of Zen 4 and a loaded machine.
