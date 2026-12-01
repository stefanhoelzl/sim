# Feature 1: less code for the same work

Status: agreed by the human (2026-12-01), the design read's twelve findings folded in, its questions decided. Milestone:
[lean-code](README.md). Evidence:
[spikes/lean-code.md](spikes/lean-code.md), whose prototypes are P1 (flags and shifts), P2 (encodings), and P4 (`imul`
and shifts).

## Goal
The prototypes cut the cycles by 6.4 % over all 20 benchmarks, aha-mont64 by 28 %; their flags had two defects (below),
so the figures are measured again. Done when the parts are built, the cycles of all 20 are measured against the base,
no benchmark is slower than the base by more than 3 % and its own A/A, and `./x gate` passes. A part (flags, shifts,
free flags, encodings) that breaks the limit is left out as a whole, its reason noted here.

## How
**Flags only where they are read.** Liveness knows the flags read after each instruction (translate/mod.rs `liveness`);
the emitters use it as all or nothing (emit.rs `sets_flags`), and `clobber` and `before_flags` (flags.rs) store every flag
that is only in EFLAGS.
- `keep` is the flags the code must keep while it writes an instruction: every flag where `liveness` makes every flag
  live before it (an IT block, an access, a pc write, `ends_block`, a raise), else the flags live after it and those it
  reads. One predicate says where, and `liveness` and `keep` both use it. An exclusive store clobbers EFLAGS before its
  access (sync.rs `passes`), so the flags after it alone don't do: P1 lost them at its fault.
- `Emitter` holds `keep`, all at first; `write` sets it. `clobber` and `before_flags` store only flags of `keep`.
- A flag left out is nowhere: the place `Loc::Dropped`. `forget_host` turns `Host` into `Dropped`, `Both` into `Mem`. In
  a boundary's word it is 0, as `Mem`: `stopped` leaves the state's value, `resumed` needs none.
- A boundary with a dropped flag doesn't hold the state: `Stale::after` takes "a flag is dropped" and counts `span`, so
  the engine stops at the last exact boundary and runs the instructions after it once, as a block of their own
  ([feature 9](../vectors-and-speed/early-exits.md), sim-engine boundaries.rs `inside`, unchanged).
- A dropped flag is never read, stored, or joined: an invariant with its entry in
  [translator.md](../handler-tier/translator.md). Each reader (`store_flag`, `carry_in`, `carry_into`, `jump_unless`, the
  join) fails on `Dropped` as on any broken invariant; P1 read it as `Mem`. A join drops nothing, since in an IT block
  `keep` is every flag.
- `Carry::Dead`, no `bt` and `setc`: the carry of a shifted register where C isn't in `keep` (P1 took `live`, and lost C at
  a stop after a conditional setter). A constant carry keeps its place, which costs no code.
- `clobbers_flags_with_carry` takes the carry from EFLAGS before it forgets them, and stores what is live after the
  instruction: `adds; adcs` with dead result flags is `add; adc`. P1 still stored C.
- LSLS, LSRS, ASRS by 1 to 31 are `mov` and `shl`, `shr`, `sar`, whose CF is the last bit out (`Carry::FromHost`). LSR and
  ASR by 32, ROR, and RRX stay.

**Free flags.** `Emitter::host_flags_free`: no flag of `keep` is only in EFLAGS. There the low product (`product`, which
MUL takes too, in place of its own `mulx`) and the shifted operands (`shifted`) use `imul` and `shl`, `shr`, `sar` in the
flag-clobbering scope, else BMI2's forms.

**Short encodings.** 8-bit displacements for the flag words, R8 to R12, the budget, and the regions' host addresses (the
load's displacement only); 8-bit displacements of `lea` and immediates of ADD, SUB, AND, ORR, EOR, and CMP that fit.
- `Layout::budget` and `RegionLayout::host` become `i8`, made once from the engine's constants (the largest is 120). The
  fields' offsets of `Armv8mState` become `i8` in one `const fn` (decision 2).
- dynasm can't take the 8-bit immediate of `cmp`, nor of `add` and `sub` of memory: its table lists the 32-bit form first
  without the exact-size mark. One helper in the emitter writes `cmp`, taking a `FlagScope`, since `x86!` doesn't check
  `.bytes`, with a REX prefix only where the register needs it; one in `BlockOut` writes the budget's two. Their tests
  compare with bytes cited from the Intel SDM.

## Public API
None; `Layout` and `RegionLayout` are crate interfaces.

## Tests that decide "done"
- Oracle tests: the ISA vectors, the stored cycles, slicing, feature 9's stop and resume tests, and the benchmarks'
  self-checks pass unchanged.
- From outside, against cap 1: a property of partial setters, clobbers, ADC and SBC, IT blocks, every exclusive store,
  faults, and stops at each boundary, with resumes. It fails on P4 by both defects; each is a case of its own too (a
  setter, STREX, STREXB, STREXH at an unaligned and an unmapped address, a killer behind; a stop after `TSTEQ` with a
  shifted register).
- Unit tests: `adds; adcs` with dead flags is `add; adc` and no store; a flag read by a later ADC, IT, condition, or
  access is stored; LSLS, LSRS, ASRS by 1 and 31 with each flag live; MLA, MLS, and MUL with free and with live flags.
- `no_jump_lands_inside_the_patch_of_a_boundary` gets the native shifts and the free-flag forms beside short
  instructions.
- 28 tests of other authors pin today's bytes: 26 of sim-isa-armv8m `translate::tests`, 2 of sim `exec::block`. The human
  (2026-12-01): the author drafts their edits uncommitted, each value from the instruction's encoding; the lead commits
  them, the diff read checks each.
- Cycles A/B on all 20 (`ab.py`, 5 rounds, the minimum, the base twice). `./x bench` can't see the encodings.
- Speed check: instructions fall by about 2.6 % (P4), and `bench/numbers.toml` is written anew.

## Decisions (the human, 2026-12-01)
1. The flags' mechanism as the design read changed it: `keep` is every flag before an instruction that can leave the
   block, and a dead carry follows `keep`.
2. One `const` assertion, that a field's offset fits an `i8`, with its `// compile-time:` comment. Why: the other way is
   two encodings at each access, chosen at run time.
3. `no_code_accesses_a_flag_word_but_by_its_byte`, which scans for 32-bit displacements, is replaced by running the code:
   each sample runs with the upper three bytes of the flag words set and with them 0; the results must be equal and
   those bytes unchanged, which a wider read or write breaks. The test of `offset_of!` (flag_words.rs) stays. Why: an
   8-bit displacement looks like other code.

## Risks
- crc32 was 3.6 % and nettle-aes 1.5 % slower under P4; crc32's was +0.2 and +0.5 % under P1 and P2. Unresolved.
- Shorter code lies under the 5-byte stop patch; the read found no jump into one. The author reports the arena's bytes
  per boundary (64 reserved, about 140 today), the share of boundaries with a span, and a stop's cost, beside feature 9's.
- The release run of all tests times out the compile tests (`compile_rules`, 10 s), which `./x check` leaves out; not the
  feature's.
- The figures are of Zen 4 and a loaded machine.
