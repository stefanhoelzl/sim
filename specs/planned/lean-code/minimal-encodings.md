# Feature 3: the minimal encodings on dynamic registers

Status: agreed by the human (2026-12-02), the design read's ten findings folded in, its questions decided. Milestone:
[lean-code](README.md). After features 1, 4, and 6 (the human, 2026-12-02: a feature of this milestone, not a backlog
item).

## Goal
The emitters write x86 through dynasm (`x86!` of `sim-macros`, `asm!` of the ISA, `x64!` of `BlockOut`). Where a register
is known only at translation time (`Rd(r)`, `Rq(r)`), dynasm writes a general form (dynasm compiler.rs:296, 981-984,
1361): a REX prefix `40` that no register needs (`mov edi, ecx` as `40 89 cf`, against `89 cf`; also mixed forms such as
`mov eax, Rd(x)` and `push Rq`); a SIB byte on a base other than rsp and r12 (`lea eax, [rdi + 4]` as `40 8d 44 27 04`,
against `8d 47 04`); and, with no displacement, mod 01 and a zero byte (`mov eax, [rdi]` as `40 8b 44 27 00`, against
`8b 07`; `lea eax, [rdi + rcx]` as `40 8d 44 0f 00`, against `8d 04 0f`). Feature 1's short displacements showed what code
size alone gives where the code doesn't fit the instruction cache (nsichneu -14.5 % for -0.1 % instructions,
nettle-sha256 -11.1 % for -0.6 %). Done when the forms of the list below take their shortest encoding and hold at least
80 % of the executed redundant bytes of the count, the cycles of all 20 benchmarks are measured against the base as
feature 1's, no benchmark slower than its base by more than 3 % and its own A/A, and `./x gate` passes.

## First: the count
Before the tests, the author counts over the 20 gate windows (the profile's block map and callgrind's counts, as
vectors-and-speed's feature 5 and feature 1 did) the executed instructions and code bytes that carry a redundant REX, a
redundant SIB, or a zero displacement, per form and per emitter site. The count
([spikes/encodings/count.txt](spikes/encodings/count.txt)): 57 720 228 executed redundant bytes, 4.2 % of the executed
code bytes (REX 69 %, SIB 19 %, zero displacement 12 %), in 51 442 921 executed instructions, 17.9 % of them. The forms
built, at these sites, hold 82.6 % of them:
- `mov r32, r32` (89 /r): `Emitter::write`, `address`, `read_into`, `owned`, `branch_indirect`, the store's moves
  (memory.rs), `BlockOut::move_to_eax`, alu.rs `copy`, emit.rs `add`, `shifted`, and `product`;
- `mov r32, imm32` (B8 +rd): `read_into` (the pc), alu.rs `copy`, emit.rs `shifted` and `rrx`;
- `lea r32, [base + disp]` (8D /r): `Emitter::lea`;
- `lea r32, [base + index * scale]`: `Emitter::address`, emit.rs `add` and `rrx`, multiply.rs `Mla`;
- `mov r32, [rsp + disp]` and `mov r64, [rsp + disp]` (8B /r): `Emitter::staged`, `BlockOut::load_region`;
- `shl`, `shr`, `sar r32, imm8` (C1 /4, /5, /7): emit.rs `shift_by`;
- `add`, `or`, `and`, `sub`, `xor`, `cmp r32, imm` and `add`, `sub r64, imm` (83 /digit ib, 81 /digit id): feature 1's
  hand encoders.

The forms take 32-bit operands, the loads and the operations by an immediate 64-bit ones too: the 8- and 16-bit sizes
the design asked for were removed as unused (the human, 2026-12-02). The rest, 17.4 %, stays dynasm's: the
description sites below the cut, the largest `cmp r32, r32` of CMP (1.5 %), `or` and `xor r32, r32` (1.4 and 1.3 %),
and `movsx` of the DSP (1.3 %).

## How
- **One encoder, called by the emitter helpers** (decision 1): a module of `sim` (`__private::enc`, a crate interface)
  writes the listed forms on dynamic registers: REX only where a register needs it (r8 to r15; W); SIB only for an rsp
  or r12 base or an index; mod 00 unless the base's low bits are 101 (rbp, r13). No form has an 8- or 16-bit operand,
  so neither the byte registers spl, bpl, sil, dil nor the `66` prefix occur: removed as unused (the human, 2026-12-02). The emitter helpers that write most of the counted forms call it (`Emitter::address`, `read_into`,
  `write`, `owned`, the access's moves in memory.rs, and the sites the count names); the `x86!`, `asm!`, and `x64!`
  macros stay as they are.
- **The flag check by structure:** the encoder's forms that change the host flags take `&mut impl AssembleFlags`, the
  others `&mut impl Assemble` (block.rs), so a direct call can't write a flag outside a setter or the clobbering scope; a
  trybuild case shows the error.
- **An index is never rsp by type:** the index operand is a register type that excludes rsp (SIB index 100 means no
  index, Intel SDM vol. 2A, table 2-5); rsp is `BlockOut::CONTEXT` since feature 4.
- **Feature 1's hand encoders move onto it and are deleted:** `FlagScope::cmp` (emitter.rs), `with_imm!` (emit.rs), and
  `BlockOut::change_budget`'s bytes (block.rs).
- **The boundary store's room** (decision 3): it reserves one boundary per 64 bytes of arena (boundaries.rs:11), and
  nettle-sha256 is at 64.5; shorter code makes the store fill before the arena and flush. The author derives the reserve
  from the measured bytes per boundary after this feature with a margin, reports its memory, and fixes the stale "about
  140" comment (boundaries.rs:10); `the_smallest_blocks_take_at_least_64_bytes` keeps guarding `SMALLEST_BLOCK`.
- **The stop patch:** no jump lands inside a boundary's 5 bytes past the first, and those bytes lie in the block
  (translator.md, `no-jump-into-a-patch`); the encoder writes no jump, and the jumps stay rel32, so a patch may run past a
  short instruction. The short forms join `FORMS` in tests/stops/native.rs.

## Public API
None; the encoder and the boundary reserve are crate interfaces.

## Tests that decide "done"
- Oracle tests unchanged: the ISA vectors, the stored cycles, slicing, vectors-and-speed's stop and resume tests
  (sim-engine tests/unit/stops), features 1's and 6's property tests, feature 4's stop tests, the benchmarks'
  self-checks.
- The encoder's unit tests, one per form and register class, against bytes cited from the Intel SDM vol. 2A (§2.1,
  table 2-2 ModRM, table 2-5 SIB p.2-10, the REX prefix p.2-8), with rbp and r13 bases, rsp and r12 bases, r12 as an
  index, and 32- and 64-bit operands; the 16-bit forms and byte registers 4 to 7 removed as unused (the human,
  2026-12-02); a trybuild case of a flag-writing form outside a flag scope.
- Tests of other authors that build their expected bytes with dynasm's dynamic forms (translate/tests.rs,
  tests/less_code.rs, tests/carry.rs, tests/flag_words.rs, and others the author finds): drafted uncommitted, each value
  from the encoding, taken over by the lead and checked by the diff read (the human's ruling of 2026-12-01).
- Cycles A/B on all 20 as feature 1's (no wait for the machine's load), the code bytes per boundary, and the flushes,
  which are 0.

## Risks
- The gain is code size alone; where the code fits the instruction cache it is about nothing, so the A/B, not
  `./x bench`, decides.

## Decisions (the human, 2026-12-02)
1. The mechanism: the encoder called by the emitter helpers, the macros unchanged. The other one the read checked,
   `x86!`, `asm!`, and `x64!` routing the forms to the encoder, changes the macros' interface and the flag check's reach
   (`asm!` and `x64!` write flag-changing code outside a flag scope today), an architecture choice: the helpers.
2. The list of forms comes from the count, after the human agrees this note: the author writes it into the note
   with the count, the lead checks it against the 80 % bar, and no second read follows (the process has none), the diff
   read checks the list.
3. The boundary reserve: derived from the measure with a margin in this feature, its memory reported; if it
   needs more than twice today's memory for the records, the author stops and the human decides.
