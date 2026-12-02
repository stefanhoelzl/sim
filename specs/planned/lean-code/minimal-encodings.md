# Feature 3: the minimal encodings on dynamic registers

Status: draft, before its design read. Milestone: [lean-code](README.md). After features 1, 4, and 6 (the human,
2026-12-02: a feature of this milestone, not a backlog item).

## Goal
The emitters write x86 through dynasm (`x86!` of `sim-macros`, `asm!` of the ISA, `x64!` of `BlockOut`). Where a register
is known only at translation time (`Rd(r)`, `Rq(r)`), dynasm writes a general form: a REX prefix `40` that no register
needs (`rex mov edi, ecx`, `40 89 cf`, against `89 cf`), and a SIB byte on a base register other than rsp and r12
(`lea eax, [rdi+riz*1+0x4]`, `40 8d 44 27 04`, against `8d 47 04`). Feature 1's 8-bit displacements showed what code
size alone gives on the frontend-bound benchmarks (nsichneu -14.5 %, nettle-sha256 -11 % for -0.1 % instructions); these
bytes are the next share. Done when the most executed forms on dynamic registers take their shortest encoding, the
cycles of all 20 benchmarks are measured against the base as feature 1's, no benchmark slower than its base by more than
3 % and its own A/A, and `./x gate` passes.

## First: the count
Before code, the author counts over the 20 gate windows (the profile's block map and callgrind's counts, as feature 5
of vectors-and-speed and feature 1 did) the executed instructions and the code bytes that carry a redundant REX `40` or
a redundant SIB, per form (`mov r, r`; `lea r, [r + d]`; ALU `op r, r` and `op r, imm`; `mov r, [r + d]` and its store;
`movzx`, `movsx`; `cmp`, `test`; the shifts). The forms that hold most of the executed and the touched bytes are built;
the count goes in spikes/encodings/.

## How
- **One place, not each emitter:** the encoding is chosen where the instruction is written, never at the call sites of
  the 16 description files. The author picks between two mechanisms and states why, with the count:
  1. `x86!` and `asm!` (and `x64!`) recognize the counted forms with dynamic registers and write them through a small
     encoder of `sim` (`__private::enc`), which writes REX only where a register needs it (r8 to r15, a byte register
     of spl to dil, or W) and SIB only for rsp and r12 as base or with an index;
  2. or that encoder called from the few emitter helpers that write most of the counted forms (`Emitter::address`,
     `read_into`, `write`, `owned`, the access's moves), where the count shows those cover most.
- The encoder is a crate interface of `sim`, tested against bytes cited from the Intel SDM vol. 2 (§2.1, §2.2.1, the
  ModRM and SIB tables) for every register, also the special cases (rbp and r13 as a base need a displacement; rsp and
  r12 a SIB), and against dynasm's own static-register forms where those are minimal.
- Encodings are semantics-free: no instruction changes, only its bytes. The 5-byte stop patch keeps its rule: no jump
  lands inside an instruction's first 5 bytes past a boundary; the invariant's test (`no-jump-into-a-patch`) covers it.

## Public API
None; the encoder is a crate interface.

## Tests that decide "done"
- Oracle tests unchanged: the ISA vectors, the stored cycles, slicing, feature 9's stop and resume tests, features 1's and
  6's property tests, the benchmarks' self-checks.
- The encoder's unit tests above, one per form and register class.
- Tests of other authors that pin today's bytes: drafted by the author uncommitted, each value from the encoding, taken
  over by the lead and checked by the diff read (the human's ruling of 2026-12-01).
- Cycles A/B on all 20 as feature 1's (no wait for the machine's load), the code bytes per boundary, and the flushes.

## Risks
- The gain is code size alone; on the benchmarks whose code fits the instruction cache it is about nothing, so the A/B,
  not `./x bench`, decides.
- Fewer bytes per boundary bring the boundary store's room (64 bytes per boundary) closer: the flushes are reported.
