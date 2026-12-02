# Feature 6: the carry kept across a clobbering scope

Status: agreed by the human (2026-12-02), the design read's ten findings folded in; the save and the restore inside the
scope replace the earlier design, which held the flag in a register across instructions.
Milestone: [lean-code](README.md). Before feature 4 (the human, 2026-12-02).

## Goal
A guest flag that lives across host code which destroys EFLAGS goes through memory: `clobber` (translate/flags.rs:325)
stores it with `setcc BYTE [r14 + flag]`, and its reader loads it back (`cmp BYTE [r14 + C], 1 ; cmc` before an `adc`,
flags.rs `carry_in`). In aha-mont64's add-with-carry loop (`adds` ... `orr` ... `adc`) that round trip sits on the
critical path. With the budget in `r15` (feature 4) it shows: aha-mont64 +6.2 % against an A/A of -0.1 %, 10 rounds at
load 3 ([spikes/carry/aha-mont64-feature-4.txt](spikes/carry/aha-mont64-feature-4.txt)), since the budget's memory chain
had paced the loop. This reverses the parking of the clobbering scope's flag stores (3.3 % of the generated code) by the
milestone vectors-and-speed, which waited for a cheap save and restore. Done when the scope keeps C in a scratch
register where one is free, aha-mont64 with feature 4's code on top is within the done limit (3 % and its A/A against
the base before feature 4), no benchmark is slower than its base by more than 3 % and its A/A, and `./x gate` passes.

## How
The save and the restore sit inside the scope itself, in `clobbers_flags` and `clobbers_flags_with_carry` (flags.rs:346,
353): where C is only in CF, kept (`keep`), and a scratch byte register is free for the whole scope, the scope writes
`setc cl` (or `setnc` in the inverted sense, so the byte always holds C) before its body and `bt ecx, 0` after it, which
gives CF = C, `inverted` false. The tracker sees C in `Host` after the scope: no new place, no change at a boundary, at a
stop, or at a resume, and nothing held across instructions. Where no scratch is free, or N, Z, or V are kept too, the
scope stores as today.
- Which scratch is free: one of rax, rcx, and rdx that the instruction hasn't taken when the scope begins; a body writes
  only the scratch registers it has taken, an entry under the invariants not enforced by types
  (`scope-writes-taken-scratch`, translator.md). The divides take all three and store as today; a shift by a register,
  whose body names eax and ecx, saves in dl. As built; the agreed text said the body names its registers and the shifts
  take none (the diff read).
- Other EFLAGS clobbers that aren't scopes (`if_zero`, emitter.rs:599; the SP write, emitter.rs:449; `jump_unless`'s word
  path, flags.rs:467) store as today.
- **Only C**, since the motivating case is an `adc` after a logic or move instruction; `lahf` and `sahf` (CF, ZF, SF) were
  a second variant, but at aha-mont64's site rax holds the `orr`'s operand, so they don't apply there and add a CPUID
  requirement (LAHF-SAHF): left out.

## First: the measurement
The author counts, over the 20 windows, the executed scopes that keep C and find a free scratch, then measures today
against the feature on all 20 with the A/A (feature 1's `ab.py`, 5 rounds), and aha-mont64 with feature 4's study code
(`study/budget-6`) on top, 10 rounds. If aha-mont64 stays outside the limit, the author stops and reports.

## Public API
None.

## Deletes
Nothing; the store stays where no scratch is free.

## Tests that decide "done"
- Oracle tests unchanged: the ISA vectors, the stored cycles, slicing, feature 9's stop and resume tests, feature 1's
  property test, the benchmarks' self-checks.
- The author's own property test against cap 1: random setters, scopes that keep C with and without a free register (a
  divide, a shift by a register), an access, an IT block, a CBZ, and an exit between the setter and an ADC, SBC, or
  conditional; a stop and a resume at each boundary.
- Unit tests: `adds; orr; adc` saves C in a scratch byte, stores no flag, and loads none; a scope with no free scratch
  stores as today; the inverted sense.
- Cycles A/B as above.

## Risks
- The share of scopes with a free scratch decides the gain; the count comes first.
