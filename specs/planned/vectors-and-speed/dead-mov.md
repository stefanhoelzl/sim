# Feature 11: no dead `mov` before an access

Status: agreed by the human (2026-11-30); the design read's three findings folded in. Milestone:
[vectors-and-speed](README.md).

## Goal
Before a load or store, an emitter copies the base register into a scratch register (`mov eax, r8d`) that the
address's `lea eax, [r8 + offset]` overwrites next: 2.2 % of the generated code in the bench window over all 20
benchmarks, 7.0 % on nsichneu (feature 5's report, overhead/README.md, "access moves"; nsichneu-hot.txt, block 1).
Done when no emitter writes that copy, the report's "access moves" shrink by the dead share, and `./x gate` passes
with the speed check's counts lower (a new baseline, the change per benchmark in the milestone file).

## Where the copy comes from
Not from `load` or `store` (translate/memory.rs:163-190), which find the address in rax already. It comes from
`x.owned(base)` followed by `lea a, [base + ..]` at five sites (the design read):
- descriptions/memory.rs:115-118, `Address::Imm`: the offset and pre-indexed forms, LDRT/STRT and STRD included;
- descriptions/memory.rs:123-131, `Address::Reg`;
- descriptions/memory.rs:155-157, `offset_address`: the writeback of LDR, STR, LDRD, STRD;
- descriptions/sync.rs:22-26: the exclusive and acquire/release forms with an offset;
- descriptions/control.rs:113-121: TBB and TBH.

LDM, STM, and LDRD's loads compute their address with `lea` straight into a fresh scratch already.

## How
One emitter helper replaces `owned` at the five sites: the address goes into the base's register if the base is a
scratch already, else into a fresh `scratch()`. The first fresh scratch is rax, so the address lands in eax, but
where rax holds a loaded value (the writeback after a load, the second address of a pc load), where it lands in rcx.
With an index in R8 to R12 (in a scratch), the helper takes the index's scratch as the destination, so `load` needs
no copy back. The helper takes no more scratch registers than `owned` did (the three-scratch invariant holds).

## Public API
None.

## Tests that decide "done"
- One byte test per form, as translate/tests.rs:381-398 compares bytes: the form's code starts with `lea eax, [rN +
  offset]` (or `mov eax, imm` for a literal) and then the region check; each fails on today's code. The forms: LDR and
  STR with offset, pre-index, post-index, and writeback; the register and the literal forms; LDRD and STRD with
  writeback; LDREX/STREX and LDA/STL with an offset; TBB and TBH; LDRT and STRT; a base in R8 to R12; SP as the base.
- The ISA vectors, the stored benchmark cycles, and slicing unchanged; the speed check's counts lower.

## Risks
- None beyond the emitters' register choice; the vectors check every form.
