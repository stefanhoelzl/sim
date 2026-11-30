# Feature 6: the state's field types and the packed flags, measured

Status: agreed by the human (2026-11-30), a spike first. Milestone: [vectors-and-speed](README.md). Backlog: `A-state-field-types`. A spike
first: throwaway code on a study branch and a report; the human decides from it what becomes product code.

## Goal
Two questions about `Armv8mState` (crates/sim-isa-armv8m/src/state.rs:8), every field a `u32` today:
1. **Narrower fields** (the milestone's Goal: "the narrowest type that accepts every value the generated code writes,
   where the speed check shows it pays"): a `u8` for N, Z, C, V, Q, T, ITSTATE, PRIMASK, FAULTMASK, BASEPRI, CONTROL,
   the event register, and the enumerations' words.
2. **The packed flags** (the human, from feature 5's report): N, Z, C, V in one word that `lahf` and `seto` store in
   one go and `sahf` loads, against today's four words, each stored by its own `setcc` (flags.rs:135-150). The flag
   stores are 13.5 % of the generated code in the bench window, 3.3 % of them around a clobbering scope, which waits
   for this measurement (the milestone's Decisions).

Feature 5's report already says that a field's width changes no instruction count (overhead/README.md:217): a flag
store is one `setcc`, a register one `mov`, whatever the width. So question 1 is a question of cycles only, and the
speed check, which counts instructions, can't show it pays. Question 2 changes counts.

## Variants
1. **Today**, the baseline.
2. **Narrow:** the fields above as `u8` (not `bool` or an enum: the generated code writes them, and a `bool` or an
   enum holding a value it doesn't name is undefined behavior); the emitters' `DWORD` accesses to them become `BYTE`,
   and a `cmp`/`bt` of a word becomes the byte's.
3. **Packed:** one field `nzcv` in `lahf`'s layout (AH: SF bit 7, ZF bit 6, CF bit 0; AL: OF from `seto`).
   - A store is `lahf ; seto al ; mov [r14 + nzcv], ax`, after a `cmc` where CF holds NOT C.
   - A load to EFLAGS is `mov ax, [r14 + nzcv] ; add al, 0x7f ; sahf`, so a condition tested from the words becomes
     a host `jcc`.
   - It stores all four at once, so a flag only in its word must be in EFLAGS first, or the store writes a stale
     value.
   - `lahf` needs rax, which may hold an access's address (translator.md, `address-in-rax`); where it does, the
     store comes before the address.
4. **Both**, if 2 and 3 each show a gain.

## Each variant first correct
Every variant passes `./x check`, and its benchmarks' self-checks and window guest cycles match today's, before it is
measured.

## Measurement
As feature 8 (register-spike.md): overhead.py `collect` and `report` for instructions and the per-class shares; cycles
through `./x bench`'s measure in interleaved rounds fixed in advance, with an A/A pair as the noise floor; the
machine's load stated.

## The report
specs/planned/vectors-and-speed/spikes/state-fields.md: for each variant, the change per benchmark in instructions
and in cycles against the noise floor; for 3, the flag stores and loads before and after, split as feature 5's
report splits them, and the clobbering scopes' share; the code changed. The branch `study/state-fields` stays.

## For the human, after the report
- Which variants become product code, as a feature of their own, with their public API: `Armv8mState`'s fields are
  public (handler-tier typed-state.md), so a narrower type, or `nzcv` in place of `n`, `z`, `c`, `v`, changes it.
  With the packed layout, the lead would propose accessors `n()`, `z()`, `c()`, `v()` rather than a public field in
  x86's layout.

## Public API
None in the spike.

## Risks
- The packed store needs all four flags in EFLAGS; where a block has some only in their words, the store first
  loads them, which can cost more than today's single `setcc`. The per-class split shows it.
