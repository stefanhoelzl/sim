# Feature 6: the flag words read as bytes, measured in cycles

Status: agreed by the human (2026-11-30); the design read's eight findings led to a bound before any code
([spikes/state-fields-bound.md](spikes/state-fields-bound.md)), from which the human dropped the packed flags and
chose this spike. Milestone: [vectors-and-speed](README.md). Backlog: `A-state-field-types`. A spike: throwaway
code on a study branch and a report; the human decides from it what becomes product code.

## Goal
The flag stores write one byte of a `u32` word (`setcc BYTE`, flags.rs:135-150); a later 4-byte read of the same
word (`bt`, `cmp DWORD`, `mov`, flags.rs:208-209, 300, 331-345; system.rs's MRS) can't take its value from the
pending store and waits for it: on the host's Zen 4 about 11 cycles (Agner Fog, *The microarchitecture of Intel, AMD,
and VIA CPUs*, §24.17, p.252). The bound counts 4 821 509 such pairs in the bench window over all 20 benchmarks
(1.58 % of its instructions; CoreMark 56 117, nsichneu 0), plus 418 741 reads after a store in the previous block.
How much of that out-of-order execution hides only cycles show. Done when the report gives the change in cycles per
benchmark against the noise floor, and the human decides.

## Variants
1. **Today**, the baseline.
2. **Byte reads:** every read of a flag's word reads its byte, the field types unchanged: `cmp BYTE [r14 + f], 0`;
   `movzx r32, BYTE [r14 + f]` for a word loaded into a register; for the carry, `cmp BYTE [r14 + c], 1`, which leaves
   CF = NOT C, in place of `bt DWORD [..], 0` (BT has no byte form), the tracker taking the inversion; the constant
   stores `mov BYTE [..], imm` so no 4-byte store precedes a byte read. A field's other bytes stay 0, so the state's
   readers in Rust are unchanged.

3. **The layout alone** (the human, from feature 8's report): today's register map, `r14` kept, with the one-base
   variant's memory layout (the state copied into the context at `enter` and back at the exit, `r14` pointing at the
   copy; `study/register-options-v3`, ac3db9ff0). nsichneu ran 13.2 % faster under that variant with no instruction
   removed; this shows whether the layout or the freed register did it. It is measured against today on its own,
   not together with 2.

Narrow `u8` fields are not a variant: they would remove the same stalls with a public API change; if byte reads pay,
the human decides then whether the types follow.

## Each variant first correct
Variants 2 and 3 pass `./x check` and the ISA vectors, and their benchmarks' self-checks and window guest cycles match
today's, before they are measured. Their host instruction counts are reported too (2's should change by at most a
few `cmc`s, 3's by the copy per entry).

## Measurement
- **Cycles:** `./x bench`'s measure (`core.measure`), which rejects loud and hot runs, in interleaved rounds (today,
  byte reads, layout, today again as the A/A pair), the number of rounds fixed in advance; each delta per benchmark
  against the A/A floor. Decision rule, fixed now: byte reads pay if the total cycles of the window drop beyond the floor and
  no benchmark gets slower beyond it.
- **Not beside another cycle measurement:** it starts after feature 8's cycle runs end, since two at once on this
  machine would each raise the other's noise. The machine's load during the runs is stated.
- **Instructions:** overhead.py at both variants, for the per-class shares.

## The report
specs/planned/vectors-and-speed/spikes/byte-reads.md: the change in cycles and in instructions per benchmark,
against the floor; aha-mont64 and st in detail (the most pairs, the lowest IPC); the code changed. The branch
`study/byte-reads` stays.

## Public API
None in the spike.

## Risks
- A read not found keeps its stall and dilutes the result; the author lists every read of a flag word it changed,
  from a grep of `r14 +` with the flag fields' offsets.
