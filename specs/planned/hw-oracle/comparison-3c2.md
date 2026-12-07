# Feature 3c2: the plan before and after, compared

Milestone: [hw-oracle](README.md). Feature: [the plan from the decoder](plan-from-decoder.md). For the human's
acceptance before the board's record.

## How it was compared
The plan before is the one of 979ffaf40 (the rules' functions, `in_it`, `writes_pc`, `pc_aligned`, and letters), its
letters named by the decoder's field of the same bits; the plan after stands by the verdict, probes the UNPREDICTABLE
edges, and names its columns by the decoder. Per encoding, both list the pairs of levels that some standing row
shows, the triples claimed that some row shows, and the standing rows by name and word. Of the 309 encodings, 267 are
the same in all of them; 42 differ, 32 in their pairs and 10 only in their rows or words.

| | before | after |
|---|---|---|
| rows of the encodings | 62 537 | 62 707 |
| inputs, with the undefined words | 64 493 | 64 663 |
| input files that change | | 71 of 219 |
| ids gone, of them triple rows renamed | | 7 193, 7 182 |
| pairs shown | 204 367 | 205 070 |

No triple is lost or added: the triples claimed and shown are the same in every encoding, under their new names.

## The causes
1. **Edges by probing, renamed.** The rules' chosen values (`edge0`, `edge1`) become the values whose word stands next
   to an UNPREDICTABLE one, found by bisecting between the type's test values (`below`: the next value is UNPREDICTABLE,
   `above`: the previous one is), with the later fields at their first test values and at their last. Every pair of an
   old edge is shown by the new one, but where the note's next items say otherwise.
   - UBFX, SBFX: `widthm1=edge0` (msbit 31) is `widthm1=below`.
   - BFC, BFI: `msb=edge0` (msb at the lsb) is `msb=above`.
   - LDM T2, LDMDB T1, STM T2, STMDB T1: `register_list=edge0` (two registers) and `edge1` (the base beside the
     next) are `above` and `below`: the lists next to a list of one register, or with W 1, next to one that holds the
     base.
   - LDM T1, LDM T3 (POP), STMDB T2 (PUSH): `register_list=edge0` (one register) is `above`, the list of R0 next to the
     empty one.
2. **No edge where no value is UNPREDICTABLE.** At lsb 0, no width of UBFX and SBFX and no msb of BFC and BFI is
   UNPREDICTABLE: the old edge (widthm1 31, msb 0) is a test value there, and its pairs (`lsb=0 || widthm1=edge0`,
   `lsb=0 || msb=edge0`, 4 in all) show as `lsb=0 || widthm1=1f` and `lsb=0 || msb=0`.
3. **STM T1: a base listed above the lowest stands.** The rule forbade it as a store of an UNKNOWN value [DDI0553 rB.z
   §C2.4.222 p.907]; the decoder doesn't call it UNPREDICTABLE, so those words stand, and the rows (55, from 59) store
   whatever the board stores. Its edges "the base alone" and "all but the base" are no verdict change: 4 pairs of
   `register_list=edge1` (with `C0`, `C1`, `page0`, `page1`) are lost as a class, their lists shown by the complements
   of the patterns.
4. **The empty list, a test value of `RegList`.** POP `{pc}` and PUSH `{lr}` (LDM T3 and STMDB T2 with P or M 1) were
   the rules' chosen values and no test value; without the rules they would be lost, so the type's test values gain the
   empty list, which is UNPREDICTABLE without P or M. LDM T3 and STMDB T2 gain `register_list=0` (14 and 6 pairs).
5. **UNDEFINED before UNPREDICTABLE.** The decoder calls a store with Rn 15 and the P = W = 0 forms UNDEFINED before
   it checks Rt and Rm, and the verdict says UNDEFINED, which stands (the note, "Which words stand"); the rules forbade
   the UNPREDICTABLE registers of those words too. New register levels, each only on such words: `Rt=sp` of LDRB, LDRH
   (immediate) T3, LDRSB, LDRSH (immediate) T2, and of the stores STRB, STRH (immediate) T2, T3, (register) T2, STRT,
   STRBT, STRHT; `Rt=pc` of STR, STRB, STRH (immediate) T4 or T3; `Rm=sp` of STR, STRB, STRH (register) T2; and of
   STR (immediate) T3 the pair `Rn=pc || Rt=sameRn`. 16 encodings, 617 pairs and 168 rows. The board decides: such a
   word is UNPREDICTABLE too [§C1.3.4 p.463 RNZWQ], and the simulator raises UNDEFINSTR.
6. **IT's mask with firstcond AL.** With AL, a mask with an else (more than one bit set) is UNPREDICTABLE, so masks 2,
   4, and 8 are edges there: `mask=below` and `mask=above`, 6 pairs, no row more.
7. **BarrierOption, its own values:** see below.
8. **Rows and words that move.** Without the rules' functions the pass meets SP earlier in some register columns
   (`Rm=sp` of LDR (register) T2 and the other loads by register, PLD, PLI), so a level's place and the design's words
   change; the pairs stay. CMP (register) T2, CPS, LDRT, and the encodings above have words moved the same way. With
   their rows changed by item 5, LDRB, LDRH (immediate) T3, LDRSB, LDRSH (immediate) T2, and STR (immediate) T3 have
   one case with base SP fewer each: 26, 26, 26, 26, and 25, from 27, 27, 27, 27, and 26 (the plan's test of the stack
   window counts them).

## Not derived from the decoder
Kept as hints by the human's decision (2026-12-07), with a backlog item: which bits the M33 keeps of an MSR
(`msr_value`: CONTROL's FPCA and SFPA, BASEPRI's low bits, the stack pointers' bits 1:0), the state an MSR's write
depends on (`MSR_WRITES`), and the state columns of MSR and CPS: the decoder and its facts don't say them (the facts
hold reads, and MSR reads no SPSEL or masks). `expanded` is the decoder's `ModImm::expand` and `unshifted` its
`ShiftType::decode`; SSAT's `sh:'0'` stays in the hint.
`COPY_OF_M` is gone: a register field that holds an earlier one's register in every combination has no value column.

## BarrierOption
The human chose its own values (2026-12-07): every value the decoder accepts, 16 for DMB and ISB and 14 for DSB (0 and
4 are SSBB and PSSBB), where it had a plain immediate's 6 (DSB 5). Each of the three keeps its 40 rows: the option
and the carry make 32 pairs, which the 32 rows every encoding has hold; DMB and ISB show 20 pairs more, DSB 18.

## Every lost pair and every added one, per encoding
### BFC|T1
Counts: rows 145 -> 146, words changed 106, pairs -28 +27, triples -0 +0

- `C0 || msb=edge0` → `C0 || msb=above`
- `C1 || msb=edge0` → `C1 || msb=above`
- `Rd:0 || msb=edge0` → `Rd:0 || msb=above`
- `Rd:1 || msb=edge0` → `Rd:1 || msb=above`
- `Rd:10000 || msb=edge0` → `Rd:10000 || msb=above`
- `Rd:1273e8d4 || msb=edge0` → `Rd:1273e8d4 || msb=above`
- `Rd:3 || msb=edge0` → `Rd:3 || msb=above`
- `Rd:5bc33a9d || msb=edge0` → `Rd:5bc33a9d || msb=above`
- `Rd:7fff || msb=edge0` → `Rd:7fff || msb=above`
- `Rd:7fffffff || msb=edge0` → `Rd:7fffffff || msb=above`
- `Rd:80 || msb=edge0` → `Rd:80 || msb=above`
- `Rd:80000000 || msb=edge0` → `Rd:80000000 || msb=above`
- `Rd:80000001 || msb=edge0` → `Rd:80000001 || msb=above`
- `Rd:a53cc95e || msb=edge0` → `Rd:a53cc95e || msb=above`
- `Rd:ffff || msb=edge0` → `Rd:ffff || msb=above`
- `Rd:ffff8000 || msb=edge0` → `Rd:ffff8000 || msb=above`
- `Rd:fffffffd || msb=edge0` → `Rd:fffffffd || msb=above`
- `Rd:ffffffff || msb=edge0` → `Rd:ffffffff || msb=above`
- `Rd=high || msb=edge0` → `Rd=high || msb=above`
- `Rd=low || msb=edge0` → `Rd=low || msb=above`
- `Rd=lr || msb=edge0` → `Rd=lr || msb=above`
- `lsb=0 || msb=edge0` → `lsb=0 || msb=0`
- `lsb=1 || msb=edge0` → `lsb=1 || msb=above`
- `lsb=10 || msb=edge0` → `lsb=10 || msb=above`
- `lsb=15 || msb=edge0` → `lsb=15 || msb=above`
- `lsb=18 || msb=edge0` → `lsb=18 || msb=above`
- `lsb=1f || msb=edge0` → `lsb=1f || msb=above`
- `lsb=6 || msb=edge0` → `lsb=6 || msb=above`
- added `C0 || msb=above`
- added `C1 || msb=above`
- added `Rd:0 || msb=above`
- added `Rd:1 || msb=above`
- added `Rd:10000 || msb=above`
- added `Rd:1273e8d4 || msb=above`
- added `Rd:3 || msb=above`
- added `Rd:5bc33a9d || msb=above`
- added `Rd:7fff || msb=above`
- added `Rd:7fffffff || msb=above`
- added `Rd:80 || msb=above`
- added `Rd:80000000 || msb=above`
- added `Rd:80000001 || msb=above`
- added `Rd:a53cc95e || msb=above`
- added `Rd:ffff || msb=above`
- added `Rd:ffff8000 || msb=above`
- added `Rd:fffffffd || msb=above`
- added `Rd:ffffffff || msb=above`
- added `Rd=high || msb=above`
- added `Rd=low || msb=above`
- added `Rd=lr || msb=above`
- added `lsb=1 || msb=above`
- added `lsb=10 || msb=above`
- added `lsb=15 || msb=above`
- added `lsb=18 || msb=above`
- added `lsb=1f || msb=above`
- added `lsb=6 || msb=above`

### BFI|T1
Counts: rows 280 -> 280, words changed 256, pairs -48 +47, triples -0 +0

- `C0 || msb=edge0` → `C0 || msb=above`
- `C1 || msb=edge0` → `C1 || msb=above`
- `Rd:0 || msb=edge0` → `Rd:0 || msb=above`
- `Rd:1 || msb=edge0` → `Rd:1 || msb=above`
- `Rd:10000 || msb=edge0` → `Rd:10000 || msb=above`
- `Rd:1273e8d4 || msb=edge0` → `Rd:1273e8d4 || msb=above`
- `Rd:3 || msb=edge0` → `Rd:3 || msb=above`
- `Rd:5bc33a9d || msb=edge0` → `Rd:5bc33a9d || msb=above`
- `Rd:7fff || msb=edge0` → `Rd:7fff || msb=above`
- `Rd:7fffffff || msb=edge0` → `Rd:7fffffff || msb=above`
- `Rd:80 || msb=edge0` → `Rd:80 || msb=above`
- `Rd:80000000 || msb=edge0` → `Rd:80000000 || msb=above`
- `Rd:80000001 || msb=edge0` → `Rd:80000001 || msb=above`
- `Rd:a53cc95e || msb=edge0` → `Rd:a53cc95e || msb=above`
- `Rd:ffff || msb=edge0` → `Rd:ffff || msb=above`
- `Rd:ffff8000 || msb=edge0` → `Rd:ffff8000 || msb=above`
- `Rd:fffffffd || msb=edge0` → `Rd:fffffffd || msb=above`
- `Rd:ffffffff || msb=edge0` → `Rd:ffffffff || msb=above`
- `Rd=high || msb=edge0` → `Rd=high || msb=above`
- `Rd=low || msb=edge0` → `Rd=low || msb=above`
- `Rd=lr || msb=edge0` → `Rd=lr || msb=above`
- `Rd=sameRn || msb=edge0` → `Rd=sameRn || msb=above`
- `Rn:0 || msb=edge0` → `Rn:0 || msb=above`
- `Rn:1 || msb=edge0` → `Rn:1 || msb=above`
- `Rn:10000 || msb=edge0` → `Rn:10000 || msb=above`
- `Rn:1273e8d4 || msb=edge0` → `Rn:1273e8d4 || msb=above`
- `Rn:3 || msb=edge0` → `Rn:3 || msb=above`
- `Rn:5bc33a9d || msb=edge0` → `Rn:5bc33a9d || msb=above`
- `Rn:7fff || msb=edge0` → `Rn:7fff || msb=above`
- `Rn:7fffffff || msb=edge0` → `Rn:7fffffff || msb=above`
- `Rn:80 || msb=edge0` → `Rn:80 || msb=above`
- `Rn:80000000 || msb=edge0` → `Rn:80000000 || msb=above`
- `Rn:80000001 || msb=edge0` → `Rn:80000001 || msb=above`
- `Rn:a53cc95e || msb=edge0` → `Rn:a53cc95e || msb=above`
- `Rn:ffff || msb=edge0` → `Rn:ffff || msb=above`
- `Rn:ffff8000 || msb=edge0` → `Rn:ffff8000 || msb=above`
- `Rn:fffffffd || msb=edge0` → `Rn:fffffffd || msb=above`
- `Rn:ffffffff || msb=edge0` → `Rn:ffffffff || msb=above`
- `Rn=high || msb=edge0` → `Rn=high || msb=above`
- `Rn=low || msb=edge0` → `Rn=low || msb=above`
- `Rn=lr || msb=edge0` → `Rn=lr || msb=above`
- `lsb=0 || msb=edge0` → `lsb=0 || msb=0`
- `lsb=1 || msb=edge0` → `lsb=1 || msb=above`
- `lsb=10 || msb=edge0` → `lsb=10 || msb=above`
- `lsb=15 || msb=edge0` → `lsb=15 || msb=above`
- `lsb=18 || msb=edge0` → `lsb=18 || msb=above`
- `lsb=1f || msb=edge0` → `lsb=1f || msb=above`
- `lsb=6 || msb=edge0` → `lsb=6 || msb=above`
- added `C0 || msb=above`
- added `C1 || msb=above`
- added `Rd:0 || msb=above`
- added `Rd:1 || msb=above`
- added `Rd:10000 || msb=above`
- added `Rd:1273e8d4 || msb=above`
- added `Rd:3 || msb=above`
- added `Rd:5bc33a9d || msb=above`
- added `Rd:7fff || msb=above`
- added `Rd:7fffffff || msb=above`
- added `Rd:80 || msb=above`
- added `Rd:80000000 || msb=above`
- added `Rd:80000001 || msb=above`
- added `Rd:a53cc95e || msb=above`
- added `Rd:ffff || msb=above`
- added `Rd:ffff8000 || msb=above`
- added `Rd:fffffffd || msb=above`
- added `Rd:ffffffff || msb=above`
- added `Rd=high || msb=above`
- added `Rd=low || msb=above`
- added `Rd=lr || msb=above`
- added `Rd=sameRn || msb=above`
- added `Rn:0 || msb=above`
- added `Rn:1 || msb=above`
- added `Rn:10000 || msb=above`
- added `Rn:1273e8d4 || msb=above`
- added `Rn:3 || msb=above`
- added `Rn:5bc33a9d || msb=above`
- added `Rn:7fff || msb=above`
- added `Rn:7fffffff || msb=above`
- added `Rn:80 || msb=above`
- added `Rn:80000000 || msb=above`
- added `Rn:80000001 || msb=above`
- added `Rn:a53cc95e || msb=above`
- added `Rn:ffff || msb=above`
- added `Rn:ffff8000 || msb=above`
- added `Rn:fffffffd || msb=above`
- added `Rn:ffffffff || msb=above`
- added `Rn=high || msb=above`
- added `Rn=low || msb=above`
- added `Rn=lr || msb=above`
- added `lsb=1 || msb=above`
- added `lsb=10 || msb=above`
- added `lsb=15 || msb=above`
- added `lsb=18 || msb=above`
- added `lsb=1f || msb=above`
- added `lsb=6 || msb=above`

### CMP (register)|T2
Counts: rows 313 -> 313, words changed 3, pairs -0 +0, triples -0 +0


### CPS|T1
Counts: rows 96 -> 96, words changed 64, pairs -0 +0, triples -0 +0


### DMB|T1
Counts: rows 40 -> 40, words changed 37, pairs -0 +20, triples -0 +0

- added `C0 || option=2`
- added `C0 || option=3`
- added `C0 || option=4`
- added `C0 || option=7`
- added `C0 || option=9`
- added `C0 || option=a`
- added `C0 || option=b`
- added `C0 || option=c`
- added `C0 || option=d`
- added `C0 || option=e`
- added `C1 || option=2`
- added `C1 || option=3`
- added `C1 || option=4`
- added `C1 || option=7`
- added `C1 || option=9`
- added `C1 || option=a`
- added `C1 || option=b`
- added `C1 || option=c`
- added `C1 || option=d`
- added `C1 || option=e`

### DSB|T1
Counts: rows 40 -> 40, words changed 36, pairs -0 +18, triples -0 +0

- added `C0 || option=2`
- added `C0 || option=3`
- added `C0 || option=7`
- added `C0 || option=9`
- added `C0 || option=a`
- added `C0 || option=b`
- added `C0 || option=c`
- added `C0 || option=d`
- added `C0 || option=e`
- added `C1 || option=2`
- added `C1 || option=3`
- added `C1 || option=7`
- added `C1 || option=9`
- added `C1 || option=a`
- added `C1 || option=b`
- added `C1 || option=c`
- added `C1 || option=d`
- added `C1 || option=e`

### ISB|T1
Counts: rows 40 -> 40, words changed 37, pairs -0 +20, triples -0 +0

- added `C0 || option=2`
- added `C0 || option=3`
- added `C0 || option=4`
- added `C0 || option=7`
- added `C0 || option=9`
- added `C0 || option=a`
- added `C0 || option=b`
- added `C0 || option=c`
- added `C0 || option=d`
- added `C0 || option=e`
- added `C1 || option=2`
- added `C1 || option=3`
- added `C1 || option=4`
- added `C1 || option=7`
- added `C1 || option=9`
- added `C1 || option=a`
- added `C1 || option=b`
- added `C1 || option=c`
- added `C1 || option=d`
- added `C1 || option=e`

### IT|T1
Counts: rows 214 -> 214, words changed 194, pairs -0 +6, triples -0 +0

- added `C0 || mask=above`
- added `C0 || mask=below`
- added `C1 || mask=above`
- added `C1 || mask=below`
- added `firstcond=e || mask=above`
- added `firstcond=e || mask=below`

### LDM, LDMIA, LDMFD|T1
Counts: rows 101 -> 101, words changed 21, pairs -13 +13, triples -0 +0

- `C0 || register_list=edge0` → `C0 || register_list=above`
- `C1 || register_list=edge0` → `C1 || register_list=above`
- `mem:0 || register_list=edge0` → `mem:0 || register_list=above`
- `mem:1 || register_list=edge0` → `mem:1 || register_list=above`
- `mem:7fffffff || register_list=edge0` → `mem:7fffffff || register_list=above`
- `mem:80000000 || register_list=edge0` → `mem:80000000 || register_list=above`
- `mem:even || register_list=edge0` → `mem:even || register_list=above`
- `mem:ffffffff || register_list=edge0` → `mem:ffffffff || register_list=above`
- `mem:half || register_list=edge0` → `mem:half || register_list=above`
- `mem:odd || register_list=edge0` → `mem:odd || register_list=above`
- `mem:word || register_list=edge0` → `mem:word || register_list=above`
- `page0 || register_list=edge0` → `page0 || register_list=above`
- `page1 || register_list=edge0` → `page1 || register_list=above`
- added `C0 || register_list=above`
- added `C1 || register_list=above`
- added `mem:0 || register_list=above`
- added `mem:1 || register_list=above`
- added `mem:7fffffff || register_list=above`
- added `mem:80000000 || register_list=above`
- added `mem:even || register_list=above`
- added `mem:ffffffff || register_list=above`
- added `mem:half || register_list=above`
- added `mem:odd || register_list=above`
- added `mem:word || register_list=above`
- added `page0 || register_list=above`
- added `page1 || register_list=above`

### LDM, LDMIA, LDMFD|T2
Counts: rows 119 -> 116, words changed 84, pairs -49 +52, triples -0 +0

- `C0 || register_list=edge0` → `C0 || register_list=above`
- `C0 || register_list=edge1` → `C0 || register_list=above`
- `C1 || register_list=edge0` → `C1 || register_list=above`
- `C1 || register_list=edge1` → `C1 || register_list=above`
- `M=0 || register_list=edge0` → `M=0 || register_list=above`
- `M=0 || register_list=edge1` → `M=0 || register_list=above`
- `M=1 || register_list=edge0` → `M=1 || register_list=above`
- `M=1 || register_list=edge1` → `M=1 || register_list=above`
- `P=0 || register_list=edge0` → `P=0 || register_list=above`
- `P=0 || register_list=edge1` → `P=0 || register_list=above`
- `P=1 || register_list=edge0` → `P=1 || register_list=above`
- `P=1 || register_list=edge1` → `P=1 || register_list=above`
- `Rn=high || register_list=edge0` → `Rn=high || register_list=above`
- `Rn=high || register_list=edge1` → `Rn=high || register_list=above`
- `Rn=low || register_list=edge0` → `Rn=low || register_list=above`
- `Rn=low || register_list=edge1` → `Rn=low || register_list=above`
- `Rn=lr || register_list=edge0` → `Rn=lr || register_list=above`
- `Rn=sp || register_list=edge0` → `Rn=sp || register_list=above`
- `SP0 || register_list=edge0` → `SP0 || register_list=above`
- `SP0 || register_list=edge1` → `SP0 || register_list=above`
- `SP1 || register_list=edge0` → `SP1 || register_list=above`
- `SP1 || register_list=edge1` → `SP1 || register_list=above`
- `SP2 || register_list=edge0` → `SP2 || register_list=above`
- `SP2 || register_list=edge1` → `SP2 || register_list=above`
- `W=0 || register_list=edge0` → `W=0 || register_list=above`
- `W=0 || register_list=edge1` → `W=0 || register_list=above`
- `W=1 || register_list=edge0` → `W=1 || register_list=above`
- `mem:0 || register_list=edge0` → `mem:0 || register_list=above`
- `mem:0 || register_list=edge1` → `mem:0 || register_list=above`
- `mem:1 || register_list=edge0` → `mem:1 || register_list=above`
- `mem:1 || register_list=edge1` → `mem:1 || register_list=above`
- `mem:7fffffff || register_list=edge0` → `mem:7fffffff || register_list=above`
- `mem:7fffffff || register_list=edge1` → `mem:7fffffff || register_list=above`
- `mem:80000000 || register_list=edge0` → `mem:80000000 || register_list=above`
- `mem:80000000 || register_list=edge1` → `mem:80000000 || register_list=above`
- `mem:even || register_list=edge0` → `mem:even || register_list=above`
- `mem:even || register_list=edge1` → `mem:even || register_list=above`
- `mem:ffffffff || register_list=edge0` → `mem:ffffffff || register_list=above`
- `mem:ffffffff || register_list=edge1` → `mem:ffffffff || register_list=above`
- `mem:half || register_list=edge0` → `mem:half || register_list=above`
- `mem:half || register_list=edge1` → `mem:half || register_list=above`
- `mem:odd || register_list=edge0` → `mem:odd || register_list=above`
- `mem:odd || register_list=edge1` → `mem:odd || register_list=above`
- `mem:word || register_list=edge0` → `mem:word || register_list=above`
- `mem:word || register_list=edge1` → `mem:word || register_list=above`
- `page0 || register_list=edge0` → `page0 || register_list=above`
- `page0 || register_list=edge1` → `page0 || register_list=above`
- `page1 || register_list=edge0` → `page1 || register_list=above`
- `page1 || register_list=edge1` → `page1 || register_list=above`
- added `C0 || register_list=above`
- added `C0 || register_list=below`
- added `C1 || register_list=above`
- added `C1 || register_list=below`
- added `M=0 || register_list=above`
- added `M=0 || register_list=below`
- added `M=1 || register_list=above`
- added `M=1 || register_list=below`
- added `P=0 || register_list=above`
- added `P=0 || register_list=below`
- added `P=1 || register_list=above`
- added `P=1 || register_list=below`
- added `Rn=high || register_list=above`
- added `Rn=high || register_list=below`
- added `Rn=low || register_list=above`
- added `Rn=low || register_list=below`
- added `Rn=lr || register_list=above`
- added `Rn=lr || register_list=below`
- added `Rn=sp || register_list=above`
- added `Rn=sp || register_list=below`
- added `SP0 || register_list=above`
- added `SP0 || register_list=below`
- added `SP1 || register_list=above`
- added `SP1 || register_list=below`
- added `SP2 || register_list=above`
- added `SP2 || register_list=below`
- added `W=0 || register_list=above`
- added `W=0 || register_list=below`
- added `W=1 || register_list=above`
- added `W=1 || register_list=below`
- added `mem:0 || register_list=above`
- added `mem:0 || register_list=below`
- added `mem:1 || register_list=above`
- added `mem:1 || register_list=below`
- added `mem:7fffffff || register_list=above`
- added `mem:7fffffff || register_list=below`
- added `mem:80000000 || register_list=above`
- added `mem:80000000 || register_list=below`
- added `mem:even || register_list=above`
- added `mem:even || register_list=below`
- added `mem:ffffffff || register_list=above`
- added `mem:ffffffff || register_list=below`
- added `mem:half || register_list=above`
- added `mem:half || register_list=below`
- added `mem:odd || register_list=above`
- added `mem:odd || register_list=below`
- added `mem:word || register_list=above`
- added `mem:word || register_list=below`
- added `page0 || register_list=above`
- added `page0 || register_list=below`
- added `page1 || register_list=above`
- added `page1 || register_list=below`

### LDM, LDMIA, LDMFD|T3
Counts: rows 100 -> 107, words changed 31, pairs -16 +29, triples -0 +0

- `C0 || register_list=edge0` → `C0 || register_list=above`
- `C1 || register_list=edge0` → `C1 || register_list=above`
- `P=0 || register_list=edge0` → `P=0 || register_list=above`
- `P=1 || register_list=edge0` → `P=1 || register_list=0`
- `SP0 || register_list=edge0` → `SP0 || register_list=above`
- `SP1 || register_list=edge0` → `SP1 || register_list=above`
- `SP2 || register_list=edge0` → `SP2 || register_list=above`
- `mem:0 || register_list=edge0` → `mem:0 || register_list=above`
- `mem:1 || register_list=edge0` → `mem:1 || register_list=above`
- `mem:7fffffff || register_list=edge0` → `mem:7fffffff || register_list=above`
- `mem:80000000 || register_list=edge0` → `mem:80000000 || register_list=above`
- `mem:even || register_list=edge0` → `mem:even || register_list=above`
- `mem:ffffffff || register_list=edge0` → `mem:ffffffff || register_list=above`
- `mem:half || register_list=edge0` → `mem:half || register_list=above`
- `mem:odd || register_list=edge0` → `mem:odd || register_list=above`
- `mem:word || register_list=edge0` → `mem:word || register_list=above`
- added `C0 || register_list=0`
- added `C0 || register_list=above`
- added `C1 || register_list=0`
- added `C1 || register_list=above`
- added `P=0 || register_list=above`
- added `P=1 || register_list=0`
- added `SP0 || register_list=0`
- added `SP0 || register_list=above`
- added `SP1 || register_list=0`
- added `SP1 || register_list=above`
- added `SP2 || register_list=0`
- added `SP2 || register_list=above`
- added `mem:0 || register_list=0`
- added `mem:0 || register_list=above`
- added `mem:1 || register_list=0`
- added `mem:1 || register_list=above`
- added `mem:7fffffff || register_list=0`
- added `mem:7fffffff || register_list=above`
- added `mem:80000000 || register_list=0`
- added `mem:80000000 || register_list=above`
- added `mem:even || register_list=0`
- added `mem:even || register_list=above`
- added `mem:ffffffff || register_list=0`
- added `mem:ffffffff || register_list=above`
- added `mem:half || register_list=0`
- added `mem:half || register_list=above`
- added `mem:odd || register_list=0`
- added `mem:odd || register_list=above`
- added `mem:word || register_list=above`

### LDMDB, LDMEA|T1
Counts: rows 119 -> 116, words changed 84, pairs -49 +52, triples -0 +0

- `C0 || register_list=edge0` → `C0 || register_list=above`
- `C0 || register_list=edge1` → `C0 || register_list=above`
- `C1 || register_list=edge0` → `C1 || register_list=above`
- `C1 || register_list=edge1` → `C1 || register_list=above`
- `M=0 || register_list=edge0` → `M=0 || register_list=above`
- `M=0 || register_list=edge1` → `M=0 || register_list=above`
- `M=1 || register_list=edge0` → `M=1 || register_list=above`
- `M=1 || register_list=edge1` → `M=1 || register_list=above`
- `P=0 || register_list=edge0` → `P=0 || register_list=above`
- `P=0 || register_list=edge1` → `P=0 || register_list=above`
- `P=1 || register_list=edge0` → `P=1 || register_list=above`
- `P=1 || register_list=edge1` → `P=1 || register_list=above`
- `Rn=high || register_list=edge0` → `Rn=high || register_list=above`
- `Rn=high || register_list=edge1` → `Rn=high || register_list=above`
- `Rn=low || register_list=edge0` → `Rn=low || register_list=above`
- `Rn=low || register_list=edge1` → `Rn=low || register_list=above`
- `Rn=lr || register_list=edge0` → `Rn=lr || register_list=above`
- `Rn=sp || register_list=edge0` → `Rn=sp || register_list=above`
- `SP0 || register_list=edge0` → `SP0 || register_list=above`
- `SP0 || register_list=edge1` → `SP0 || register_list=above`
- `SP1 || register_list=edge0` → `SP1 || register_list=above`
- `SP1 || register_list=edge1` → `SP1 || register_list=above`
- `SP2 || register_list=edge0` → `SP2 || register_list=above`
- `SP2 || register_list=edge1` → `SP2 || register_list=above`
- `W=0 || register_list=edge0` → `W=0 || register_list=above`
- `W=0 || register_list=edge1` → `W=0 || register_list=above`
- `W=1 || register_list=edge0` → `W=1 || register_list=above`
- `mem:0 || register_list=edge0` → `mem:0 || register_list=above`
- `mem:0 || register_list=edge1` → `mem:0 || register_list=above`
- `mem:1 || register_list=edge0` → `mem:1 || register_list=above`
- `mem:1 || register_list=edge1` → `mem:1 || register_list=above`
- `mem:7fffffff || register_list=edge0` → `mem:7fffffff || register_list=above`
- `mem:7fffffff || register_list=edge1` → `mem:7fffffff || register_list=above`
- `mem:80000000 || register_list=edge0` → `mem:80000000 || register_list=above`
- `mem:80000000 || register_list=edge1` → `mem:80000000 || register_list=above`
- `mem:even || register_list=edge0` → `mem:even || register_list=above`
- `mem:even || register_list=edge1` → `mem:even || register_list=above`
- `mem:ffffffff || register_list=edge0` → `mem:ffffffff || register_list=above`
- `mem:ffffffff || register_list=edge1` → `mem:ffffffff || register_list=above`
- `mem:half || register_list=edge0` → `mem:half || register_list=above`
- `mem:half || register_list=edge1` → `mem:half || register_list=above`
- `mem:odd || register_list=edge0` → `mem:odd || register_list=above`
- `mem:odd || register_list=edge1` → `mem:odd || register_list=above`
- `mem:word || register_list=edge0` → `mem:word || register_list=above`
- `mem:word || register_list=edge1` → `mem:word || register_list=above`
- `page0 || register_list=edge0` → `page0 || register_list=above`
- `page0 || register_list=edge1` → `page0 || register_list=above`
- `page1 || register_list=edge0` → `page1 || register_list=above`
- `page1 || register_list=edge1` → `page1 || register_list=above`
- added `C0 || register_list=above`
- added `C0 || register_list=below`
- added `C1 || register_list=above`
- added `C1 || register_list=below`
- added `M=0 || register_list=above`
- added `M=0 || register_list=below`
- added `M=1 || register_list=above`
- added `M=1 || register_list=below`
- added `P=0 || register_list=above`
- added `P=0 || register_list=below`
- added `P=1 || register_list=above`
- added `P=1 || register_list=below`
- added `Rn=high || register_list=above`
- added `Rn=high || register_list=below`
- added `Rn=low || register_list=above`
- added `Rn=low || register_list=below`
- added `Rn=lr || register_list=above`
- added `Rn=lr || register_list=below`
- added `Rn=sp || register_list=above`
- added `Rn=sp || register_list=below`
- added `SP0 || register_list=above`
- added `SP0 || register_list=below`
- added `SP1 || register_list=above`
- added `SP1 || register_list=below`
- added `SP2 || register_list=above`
- added `SP2 || register_list=below`
- added `W=0 || register_list=above`
- added `W=0 || register_list=below`
- added `W=1 || register_list=above`
- added `W=1 || register_list=below`
- added `mem:0 || register_list=above`
- added `mem:0 || register_list=below`
- added `mem:1 || register_list=above`
- added `mem:1 || register_list=below`
- added `mem:7fffffff || register_list=above`
- added `mem:7fffffff || register_list=below`
- added `mem:80000000 || register_list=above`
- added `mem:80000000 || register_list=below`
- added `mem:even || register_list=above`
- added `mem:even || register_list=below`
- added `mem:ffffffff || register_list=above`
- added `mem:ffffffff || register_list=below`
- added `mem:half || register_list=above`
- added `mem:half || register_list=below`
- added `mem:odd || register_list=above`
- added `mem:odd || register_list=below`
- added `mem:word || register_list=above`
- added `mem:word || register_list=below`
- added `page0 || register_list=above`
- added `page0 || register_list=below`
- added `page1 || register_list=above`
- added `page1 || register_list=below`

### LDR (register)|T2
Counts: rows 111 -> 112, words changed 9, pairs -0 +0, triples -0 +0


### LDRB (immediate)|T3
Counts: rows 107 -> 111, words changed 95, pairs -0 +34, triples -0 +0

- added `C0 || Rt=sp`
- added `C1 || Rt=sp`
- added `O0 || Rt=sp`
- added `O1 || Rt=sp`
- added `O2 || Rt=sp`
- added `O3 || Rt=sp`
- added `P=0 || Rt=sp`
- added `Rn=high || Rt=sp`
- added `Rn=low || Rt=sp`
- added `Rn=lr || Rt=sp`
- added `Rn=sp || Rt=sameRn`
- added `Rt=sp || SP0`
- added `Rt=sp || SP1`
- added `Rt=sp || SP2`
- added `Rt=sp || U=0`
- added `Rt=sp || U=1`
- added `Rt=sp || W=0`
- added `Rt=sp || imm8=0`
- added `Rt=sp || imm8=1`
- added `Rt=sp || imm8=55`
- added `Rt=sp || imm8=66`
- added `Rt=sp || imm8=78`
- added `Rt=sp || imm8=80`
- added `Rt=sp || imm8=ff`
- added `Rt=sp || page0`
- added `Rt=sp || page1`
- added `Rt=sp || pc0`
- added `Rt=sp || pc1`
- added `Rt=sp || pc2`
- added `Rt=sp || pc3`
- added `Rt=sp || pc4`
- added `Rt=sp || pc5`
- added `Rt=sp || pc6`
- added `Rt=sp || pc7`

### LDRB (register)|T2
Counts: rows 109 -> 109, words changed 32, pairs -0 +0, triples -0 +0


### LDRH (immediate)|T3
Counts: rows 107 -> 111, words changed 95, pairs -0 +34, triples -0 +0

- added `C0 || Rt=sp`
- added `C1 || Rt=sp`
- added `O0 || Rt=sp`
- added `O1 || Rt=sp`
- added `O2 || Rt=sp`
- added `O3 || Rt=sp`
- added `P=0 || Rt=sp`
- added `Rn=high || Rt=sp`
- added `Rn=low || Rt=sp`
- added `Rn=lr || Rt=sp`
- added `Rn=sp || Rt=sameRn`
- added `Rt=sp || SP0`
- added `Rt=sp || SP1`
- added `Rt=sp || SP2`
- added `Rt=sp || U=0`
- added `Rt=sp || U=1`
- added `Rt=sp || W=0`
- added `Rt=sp || imm8=0`
- added `Rt=sp || imm8=1`
- added `Rt=sp || imm8=55`
- added `Rt=sp || imm8=66`
- added `Rt=sp || imm8=78`
- added `Rt=sp || imm8=80`
- added `Rt=sp || imm8=ff`
- added `Rt=sp || page0`
- added `Rt=sp || page1`
- added `Rt=sp || pc0`
- added `Rt=sp || pc1`
- added `Rt=sp || pc2`
- added `Rt=sp || pc3`
- added `Rt=sp || pc4`
- added `Rt=sp || pc5`
- added `Rt=sp || pc6`
- added `Rt=sp || pc7`

### LDRH (register)|T2
Counts: rows 109 -> 109, words changed 32, pairs -0 +0, triples -0 +0


### LDRSB (immediate)|T2
Counts: rows 107 -> 111, words changed 95, pairs -0 +34, triples -0 +0

- added `C0 || Rt=sp`
- added `C1 || Rt=sp`
- added `O0 || Rt=sp`
- added `O1 || Rt=sp`
- added `O2 || Rt=sp`
- added `O3 || Rt=sp`
- added `P=0 || Rt=sp`
- added `Rn=high || Rt=sp`
- added `Rn=low || Rt=sp`
- added `Rn=lr || Rt=sp`
- added `Rn=sp || Rt=sameRn`
- added `Rt=sp || SP0`
- added `Rt=sp || SP1`
- added `Rt=sp || SP2`
- added `Rt=sp || U=0`
- added `Rt=sp || U=1`
- added `Rt=sp || W=0`
- added `Rt=sp || imm8=0`
- added `Rt=sp || imm8=1`
- added `Rt=sp || imm8=55`
- added `Rt=sp || imm8=66`
- added `Rt=sp || imm8=78`
- added `Rt=sp || imm8=80`
- added `Rt=sp || imm8=ff`
- added `Rt=sp || page0`
- added `Rt=sp || page1`
- added `Rt=sp || pc0`
- added `Rt=sp || pc1`
- added `Rt=sp || pc2`
- added `Rt=sp || pc3`
- added `Rt=sp || pc4`
- added `Rt=sp || pc5`
- added `Rt=sp || pc6`
- added `Rt=sp || pc7`

### LDRSB (register)|T2
Counts: rows 109 -> 109, words changed 32, pairs -0 +0, triples -0 +0


### LDRSH (immediate)|T2
Counts: rows 107 -> 111, words changed 95, pairs -0 +34, triples -0 +0

- added `C0 || Rt=sp`
- added `C1 || Rt=sp`
- added `O0 || Rt=sp`
- added `O1 || Rt=sp`
- added `O2 || Rt=sp`
- added `O3 || Rt=sp`
- added `P=0 || Rt=sp`
- added `Rn=high || Rt=sp`
- added `Rn=low || Rt=sp`
- added `Rn=lr || Rt=sp`
- added `Rn=sp || Rt=sameRn`
- added `Rt=sp || SP0`
- added `Rt=sp || SP1`
- added `Rt=sp || SP2`
- added `Rt=sp || U=0`
- added `Rt=sp || U=1`
- added `Rt=sp || W=0`
- added `Rt=sp || imm8=0`
- added `Rt=sp || imm8=1`
- added `Rt=sp || imm8=55`
- added `Rt=sp || imm8=66`
- added `Rt=sp || imm8=78`
- added `Rt=sp || imm8=80`
- added `Rt=sp || imm8=ff`
- added `Rt=sp || page0`
- added `Rt=sp || page1`
- added `Rt=sp || pc0`
- added `Rt=sp || pc1`
- added `Rt=sp || pc2`
- added `Rt=sp || pc3`
- added `Rt=sp || pc4`
- added `Rt=sp || pc5`
- added `Rt=sp || pc6`
- added `Rt=sp || pc7`

### LDRSH (register)|T2
Counts: rows 109 -> 109, words changed 32, pairs -0 +0, triples -0 +0


### LDRT|T1
Counts: rows 93 -> 92, words changed 46, pairs -0 +0, triples -0 +0


### PLD, PLDW (register)|T1
Counts: rows 91 -> 91, words changed 15, pairs -0 +0, triples -0 +0


### PLI (register)|T1
Counts: rows 92 -> 92, words changed 13, pairs -0 +0, triples -0 +0


### SBFX|T1
Counts: rows 149 -> 151, words changed 131, pairs -32 +31, triples -0 +0

- `C0 || widthm1=edge0` → `C0 || widthm1=below`
- `C1 || widthm1=edge0` → `C1 || widthm1=below`
- `Rd=high || widthm1=edge0` → `Rd=high || widthm1=below`
- `Rd=low || widthm1=edge0` → `Rd=low || widthm1=below`
- `Rd=lr || widthm1=edge0` → `Rd=lr || widthm1=below`
- `Rd=sameRn || widthm1=edge0` → `Rd=sameRn || widthm1=below`
- `Rn:0 || widthm1=edge0` → `Rn:0 || widthm1=below`
- `Rn:1 || widthm1=edge0` → `Rn:1 || widthm1=below`
- `Rn:10000 || widthm1=edge0` → `Rn:10000 || widthm1=below`
- `Rn:1273e8d4 || widthm1=edge0` → `Rn:1273e8d4 || widthm1=below`
- `Rn:3 || widthm1=edge0` → `Rn:3 || widthm1=below`
- `Rn:5bc33a9d || widthm1=edge0` → `Rn:5bc33a9d || widthm1=below`
- `Rn:7fff || widthm1=edge0` → `Rn:7fff || widthm1=below`
- `Rn:7fffffff || widthm1=edge0` → `Rn:7fffffff || widthm1=below`
- `Rn:80 || widthm1=edge0` → `Rn:80 || widthm1=below`
- `Rn:80000000 || widthm1=edge0` → `Rn:80000000 || widthm1=below`
- `Rn:80000001 || widthm1=edge0` → `Rn:80000001 || widthm1=below`
- `Rn:a53cc95e || widthm1=edge0` → `Rn:a53cc95e || widthm1=below`
- `Rn:ffff || widthm1=edge0` → `Rn:ffff || widthm1=below`
- `Rn:ffff8000 || widthm1=edge0` → `Rn:ffff8000 || widthm1=below`
- `Rn:fffffffd || widthm1=edge0` → `Rn:fffffffd || widthm1=below`
- `Rn:ffffffff || widthm1=edge0` → `Rn:ffffffff || widthm1=below`
- `Rn=high || widthm1=edge0` → `Rn=high || widthm1=below`
- `Rn=low || widthm1=edge0` → `Rn=low || widthm1=below`
- `Rn=lr || widthm1=edge0` → `Rn=lr || widthm1=below`
- `lsb=0 || widthm1=edge0` → `lsb=0 || widthm1=1f`
- `lsb=1 || widthm1=edge0` → `lsb=1 || widthm1=below`
- `lsb=10 || widthm1=edge0` → `lsb=10 || widthm1=below`
- `lsb=15 || widthm1=edge0` → `lsb=15 || widthm1=below`
- `lsb=18 || widthm1=edge0` → `lsb=18 || widthm1=below`
- `lsb=1f || widthm1=edge0` → `lsb=1f || widthm1=below`
- `lsb=6 || widthm1=edge0` → `lsb=6 || widthm1=below`
- added `C0 || widthm1=below`
- added `C1 || widthm1=below`
- added `Rd=high || widthm1=below`
- added `Rd=low || widthm1=below`
- added `Rd=lr || widthm1=below`
- added `Rd=sameRn || widthm1=below`
- added `Rn:0 || widthm1=below`
- added `Rn:1 || widthm1=below`
- added `Rn:10000 || widthm1=below`
- added `Rn:1273e8d4 || widthm1=below`
- added `Rn:3 || widthm1=below`
- added `Rn:5bc33a9d || widthm1=below`
- added `Rn:7fff || widthm1=below`
- added `Rn:7fffffff || widthm1=below`
- added `Rn:80 || widthm1=below`
- added `Rn:80000000 || widthm1=below`
- added `Rn:80000001 || widthm1=below`
- added `Rn:a53cc95e || widthm1=below`
- added `Rn:ffff || widthm1=below`
- added `Rn:ffff8000 || widthm1=below`
- added `Rn:fffffffd || widthm1=below`
- added `Rn:ffffffff || widthm1=below`
- added `Rn=high || widthm1=below`
- added `Rn=low || widthm1=below`
- added `Rn=lr || widthm1=below`
- added `lsb=1 || widthm1=below`
- added `lsb=10 || widthm1=below`
- added `lsb=15 || widthm1=below`
- added `lsb=18 || widthm1=below`
- added `lsb=1f || widthm1=below`
- added `lsb=6 || widthm1=below`

### STM, STMIA, STMEA|T1
Counts: rows 59 -> 55, words changed 55, pairs -8 +4, triples -0 +0

- `C0 || register_list=edge0` → `C0 || register_list=above`
- `C0 || register_list=edge1`: lost, no edge (the base listed above the lowest stands)
- `C1 || register_list=edge0` → `C1 || register_list=above`
- `C1 || register_list=edge1`: lost, no edge (the base listed above the lowest stands)
- `page0 || register_list=edge0` → `page0 || register_list=above`
- `page0 || register_list=edge1`: lost, no edge (the base listed above the lowest stands)
- `page1 || register_list=edge0` → `page1 || register_list=above`
- `page1 || register_list=edge1`: lost, no edge (the base listed above the lowest stands)
- added `C0 || register_list=above`
- added `C1 || register_list=above`
- added `page0 || register_list=above`
- added `page1 || register_list=above`

### STM, STMIA, STMEA|T2
Counts: rows 59 -> 59, words changed 47, pairs -27 +30, triples -0 +0

- `C0 || register_list=edge0` → `C0 || register_list=above`
- `C0 || register_list=edge1` → `C0 || register_list=above`
- `C1 || register_list=edge0` → `C1 || register_list=above`
- `C1 || register_list=edge1` → `C1 || register_list=above`
- `M=0 || register_list=edge0` → `M=0 || register_list=above`
- `M=0 || register_list=edge1` → `M=0 || register_list=above`
- `M=1 || register_list=edge0` → `M=1 || register_list=above`
- `M=1 || register_list=edge1` → `M=1 || register_list=above`
- `Rn=high || register_list=edge0` → `Rn=high || register_list=above`
- `Rn=high || register_list=edge1` → `Rn=high || register_list=above`
- `Rn=low || register_list=edge0` → `Rn=low || register_list=above`
- `Rn=low || register_list=edge1` → `Rn=low || register_list=above`
- `Rn=lr || register_list=edge0` → `Rn=lr || register_list=above`
- `Rn=sp || register_list=edge0` → `Rn=sp || register_list=above`
- `SP0 || register_list=edge0` → `SP0 || register_list=above`
- `SP0 || register_list=edge1` → `SP0 || register_list=above`
- `SP1 || register_list=edge0` → `SP1 || register_list=above`
- `SP1 || register_list=edge1` → `SP1 || register_list=above`
- `SP2 || register_list=edge0` → `SP2 || register_list=above`
- `SP2 || register_list=edge1` → `SP2 || register_list=above`
- `W=0 || register_list=edge0` → `W=0 || register_list=above`
- `W=0 || register_list=edge1` → `W=0 || register_list=above`
- `W=1 || register_list=edge0` → `W=1 || register_list=above`
- `page0 || register_list=edge0` → `page0 || register_list=above`
- `page0 || register_list=edge1` → `page0 || register_list=above`
- `page1 || register_list=edge0` → `page1 || register_list=above`
- `page1 || register_list=edge1` → `page1 || register_list=above`
- added `C0 || register_list=above`
- added `C0 || register_list=below`
- added `C1 || register_list=above`
- added `C1 || register_list=below`
- added `M=0 || register_list=above`
- added `M=0 || register_list=below`
- added `M=1 || register_list=above`
- added `M=1 || register_list=below`
- added `Rn=high || register_list=above`
- added `Rn=high || register_list=below`
- added `Rn=low || register_list=above`
- added `Rn=low || register_list=below`
- added `Rn=lr || register_list=above`
- added `Rn=lr || register_list=below`
- added `Rn=sp || register_list=above`
- added `Rn=sp || register_list=below`
- added `SP0 || register_list=above`
- added `SP0 || register_list=below`
- added `SP1 || register_list=above`
- added `SP1 || register_list=below`
- added `SP2 || register_list=above`
- added `SP2 || register_list=below`
- added `W=0 || register_list=above`
- added `W=0 || register_list=below`
- added `W=1 || register_list=above`
- added `W=1 || register_list=below`
- added `page0 || register_list=above`
- added `page0 || register_list=below`
- added `page1 || register_list=above`
- added `page1 || register_list=below`

### STMDB, STMFD|T1
Counts: rows 59 -> 59, words changed 47, pairs -27 +30, triples -0 +0

- `C0 || register_list=edge0` → `C0 || register_list=above`
- `C0 || register_list=edge1` → `C0 || register_list=above`
- `C1 || register_list=edge0` → `C1 || register_list=above`
- `C1 || register_list=edge1` → `C1 || register_list=above`
- `M=0 || register_list=edge0` → `M=0 || register_list=above`
- `M=0 || register_list=edge1` → `M=0 || register_list=above`
- `M=1 || register_list=edge0` → `M=1 || register_list=above`
- `M=1 || register_list=edge1` → `M=1 || register_list=above`
- `Rn=high || register_list=edge0` → `Rn=high || register_list=above`
- `Rn=high || register_list=edge1` → `Rn=high || register_list=above`
- `Rn=low || register_list=edge0` → `Rn=low || register_list=above`
- `Rn=low || register_list=edge1` → `Rn=low || register_list=above`
- `Rn=lr || register_list=edge0` → `Rn=lr || register_list=above`
- `Rn=sp || register_list=edge0` → `Rn=sp || register_list=above`
- `SP0 || register_list=edge0` → `SP0 || register_list=above`
- `SP0 || register_list=edge1` → `SP0 || register_list=above`
- `SP1 || register_list=edge0` → `SP1 || register_list=above`
- `SP1 || register_list=edge1` → `SP1 || register_list=above`
- `SP2 || register_list=edge0` → `SP2 || register_list=above`
- `SP2 || register_list=edge1` → `SP2 || register_list=above`
- `W=0 || register_list=edge0` → `W=0 || register_list=above`
- `W=0 || register_list=edge1` → `W=0 || register_list=above`
- `W=1 || register_list=edge0` → `W=1 || register_list=above`
- `page0 || register_list=edge0` → `page0 || register_list=above`
- `page0 || register_list=edge1` → `page0 || register_list=above`
- `page1 || register_list=edge0` → `page1 || register_list=above`
- `page1 || register_list=edge1` → `page1 || register_list=above`
- added `C0 || register_list=above`
- added `C0 || register_list=below`
- added `C1 || register_list=above`
- added `C1 || register_list=below`
- added `M=0 || register_list=above`
- added `M=0 || register_list=below`
- added `M=1 || register_list=above`
- added `M=1 || register_list=below`
- added `Rn=high || register_list=above`
- added `Rn=high || register_list=below`
- added `Rn=low || register_list=above`
- added `Rn=low || register_list=below`
- added `Rn=lr || register_list=above`
- added `Rn=lr || register_list=below`
- added `Rn=sp || register_list=above`
- added `Rn=sp || register_list=below`
- added `SP0 || register_list=above`
- added `SP0 || register_list=below`
- added `SP1 || register_list=above`
- added `SP1 || register_list=below`
- added `SP2 || register_list=above`
- added `SP2 || register_list=below`
- added `W=0 || register_list=above`
- added `W=0 || register_list=below`
- added `W=1 || register_list=above`
- added `W=1 || register_list=below`
- added `page0 || register_list=above`
- added `page0 || register_list=below`
- added `page1 || register_list=above`
- added `page1 || register_list=below`

### STMDB, STMFD|T2
Counts: rows 140 -> 140, words changed 77, pairs -7 +12, triples -0 +0

- `C0 || register_list=edge0` → `C0 || register_list=above`
- `C1 || register_list=edge0` → `C1 || register_list=above`
- `M=0 || register_list=edge0` → `M=0 || register_list=above`
- `M=1 || register_list=edge0` → `M=1 || register_list=0`
- `SP0 || register_list=edge0` → `SP0 || register_list=above`
- `SP1 || register_list=edge0` → `SP1 || register_list=above`
- `SP2 || register_list=edge0` → `SP2 || register_list=above`
- added `C0 || register_list=0`
- added `C0 || register_list=above`
- added `C1 || register_list=0`
- added `C1 || register_list=above`
- added `M=0 || register_list=above`
- added `M=1 || register_list=0`
- added `SP0 || register_list=0`
- added `SP0 || register_list=above`
- added `SP1 || register_list=0`
- added `SP1 || register_list=above`
- added `SP2 || register_list=0`
- added `SP2 || register_list=above`

### STR (immediate)|T3
Counts: rows 162 -> 161, words changed 122, pairs -0 +1, triples -0 +0

- added `Rn=pc || Rt=sameRn`

### STR (immediate)|T4
Counts: rows 161 -> 166, words changed 133, pairs -0 +37, triples -0 +0

- added `C0 || Rt=pc`
- added `C1 || Rt=pc`
- added `O0 || Rt=pc`
- added `O1 || Rt=pc`
- added `O2 || Rt=pc`
- added `O3 || Rt=pc`
- added `P=0 || Rt=pc`
- added `Rn=high || Rt=pc`
- added `Rn=low || Rt=pc`
- added `Rn=lr || Rt=pc`
- added `Rn=pc || Rt=sameRn`
- added `Rn=pc || W=1`
- added `Rn=sp || Rt=pc`
- added `Rt=pc || SP0`
- added `Rt=pc || SP1`
- added `Rt=pc || SP2`
- added `Rt=pc || U=0`
- added `Rt=pc || U=1`
- added `Rt=pc || W=0`
- added `Rt=pc || imm8=0`
- added `Rt=pc || imm8=1`
- added `Rt=pc || imm8=55`
- added `Rt=pc || imm8=66`
- added `Rt=pc || imm8=78`
- added `Rt=pc || imm8=80`
- added `Rt=pc || imm8=ff`
- added `Rt=pc || page0`
- added `Rt=pc || page1`
- added `Rt=pc || pc0`
- added `Rt=pc || pc1`
- added `Rt=pc || pc2`
- added `Rt=pc || pc3`
- added `Rt=pc || pc4`
- added `Rt=pc || pc5`
- added `Rt=pc || pc6`
- added `Rt=pc || pc7`
- added `Rt=sameRn || W=1`

### STR (register)|T2
Counts: rows 185 -> 202, words changed 151, pairs -0 +41, triples -0 +0

- added `C0 || Rm=sp`
- added `C1 || Rm=sp`
- added `Rm=sameRn || Rn=pc`
- added `Rm=sameRt || Rt=sp`
- added `Rm=sp || Rn=pc`
- added `Rm=sp || Rt:0`
- added `Rm=sp || Rt:1`
- added `Rm=sp || Rt:10000`
- added `Rm=sp || Rt:1273e8d4`
- added `Rm=sp || Rt:3`
- added `Rm=sp || Rt:5bc33a9d`
- added `Rm=sp || Rt:7fff`
- added `Rm=sp || Rt:7fffffff`
- added `Rm=sp || Rt:80`
- added `Rm=sp || Rt:80000000`
- added `Rm=sp || Rt:80000001`
- added `Rm=sp || Rt:a53cc95e`
- added `Rm=sp || Rt:ffff`
- added `Rm=sp || Rt:ffff8000`
- added `Rm=sp || Rt:fffffffd`
- added `Rm=sp || Rt:ffffffff`
- added `Rm=sp || Rt=high`
- added `Rm=sp || Rt=low`
- added `Rm=sp || Rt=lr`
- added `Rm=sp || Rt=sameRn`
- added `Rm=sp || SP0`
- added `Rm=sp || SP1`
- added `Rm=sp || SP2`
- added `Rm=sp || imm2=0`
- added `Rm=sp || imm2=1`
- added `Rm=sp || imm2=2`
- added `Rm=sp || imm2=3`
- added `Rm=sp || pc0`
- added `Rm=sp || pc1`
- added `Rm=sp || pc2`
- added `Rm=sp || pc3`
- added `Rm=sp || pc4`
- added `Rm=sp || pc5`
- added `Rm=sp || pc6`
- added `Rm=sp || pc7`
- added `Rn=pc || Rt=sameRn`

### STRB (immediate)|T2
Counts: rows 153 -> 165, words changed 118, pairs -0 +23, triples -0 +0

- added `C0 || Rt=sp`
- added `C1 || Rt=sp`
- added `Rn=pc || Rt=sameRn`
- added `Rn=pc || Rt=sp`
- added `Rt=sp || SP0`
- added `Rt=sp || SP1`
- added `Rt=sp || SP2`
- added `Rt=sp || imm12=0`
- added `Rt=sp || imm12=1`
- added `Rt=sp || imm12=555`
- added `Rt=sp || imm12=666`
- added `Rt=sp || imm12=800`
- added `Rt=sp || imm12=878`
- added `Rt=sp || imm12=f80`
- added `Rt=sp || imm12=fff`
- added `Rt=sp || pc0`
- added `Rt=sp || pc1`
- added `Rt=sp || pc2`
- added `Rt=sp || pc3`
- added `Rt=sp || pc4`
- added `Rt=sp || pc5`
- added `Rt=sp || pc6`
- added `Rt=sp || pc7`

### STRB (immediate)|T3
Counts: rows 151 -> 168, words changed 137, pairs -0 +74, triples -0 +0

- added `C0 || Rt=pc`
- added `C0 || Rt=sp`
- added `C1 || Rt=pc`
- added `C1 || Rt=sp`
- added `O0 || Rt=pc`
- added `O0 || Rt=sp`
- added `O1 || Rt=pc`
- added `O1 || Rt=sp`
- added `O2 || Rt=pc`
- added `O2 || Rt=sp`
- added `O3 || Rt=pc`
- added `O3 || Rt=sp`
- added `P=0 || Rt=pc`
- added `P=0 || Rt=sp`
- added `P=1 || Rt=sp`
- added `Rn=high || Rt=pc`
- added `Rn=high || Rt=sp`
- added `Rn=low || Rt=pc`
- added `Rn=low || Rt=sp`
- added `Rn=lr || Rt=pc`
- added `Rn=lr || Rt=sp`
- added `Rn=pc || Rt=sameRn`
- added `Rn=pc || Rt=sp`
- added `Rn=pc || W=1`
- added `Rn=sp || Rt=pc`
- added `Rn=sp || Rt=sameRn`
- added `Rt=pc || SP0`
- added `Rt=pc || SP1`
- added `Rt=pc || SP2`
- added `Rt=pc || U=0`
- added `Rt=pc || U=1`
- added `Rt=pc || W=0`
- added `Rt=pc || imm8=0`
- added `Rt=pc || imm8=1`
- added `Rt=pc || imm8=55`
- added `Rt=pc || imm8=66`
- added `Rt=pc || imm8=78`
- added `Rt=pc || imm8=80`
- added `Rt=pc || imm8=ff`
- added `Rt=pc || page0`
- added `Rt=pc || page1`
- added `Rt=pc || pc0`
- added `Rt=pc || pc1`
- added `Rt=pc || pc2`
- added `Rt=pc || pc3`
- added `Rt=pc || pc4`
- added `Rt=pc || pc5`
- added `Rt=pc || pc6`
- added `Rt=pc || pc7`
- added `Rt=sameRn || W=1`
- added `Rt=sp || SP0`
- added `Rt=sp || SP1`
- added `Rt=sp || SP2`
- added `Rt=sp || U=0`
- added `Rt=sp || U=1`
- added `Rt=sp || W=0`
- added `Rt=sp || W=1`
- added `Rt=sp || imm8=0`
- added `Rt=sp || imm8=1`
- added `Rt=sp || imm8=55`
- added `Rt=sp || imm8=66`
- added `Rt=sp || imm8=78`
- added `Rt=sp || imm8=80`
- added `Rt=sp || imm8=ff`
- added `Rt=sp || page0`
- added `Rt=sp || page1`
- added `Rt=sp || pc0`
- added `Rt=sp || pc1`
- added `Rt=sp || pc2`
- added `Rt=sp || pc3`
- added `Rt=sp || pc4`
- added `Rt=sp || pc5`
- added `Rt=sp || pc6`
- added `Rt=sp || pc7`

### STRB (register)|T2
Counts: rows 174 -> 200, words changed 146, pairs -0 +71, triples -0 +0

- added `C0 || Rm=sp`
- added `C0 || Rt=sp`
- added `C1 || Rm=sp`
- added `C1 || Rt=sp`
- added `Rm=high || Rt=sp`
- added `Rm=low || Rt=sp`
- added `Rm=lr || Rt=sp`
- added `Rm=sameRn || Rn=pc`
- added `Rm=sameRn || Rt=sp`
- added `Rm=sameRt || Rt=sp`
- added `Rm=sp || Rn=pc`
- added `Rm=sp || Rt:0`
- added `Rm=sp || Rt:1`
- added `Rm=sp || Rt:10000`
- added `Rm=sp || Rt:1273e8d4`
- added `Rm=sp || Rt:3`
- added `Rm=sp || Rt:5bc33a9d`
- added `Rm=sp || Rt:7fff`
- added `Rm=sp || Rt:7fffffff`
- added `Rm=sp || Rt:80`
- added `Rm=sp || Rt:80000000`
- added `Rm=sp || Rt:80000001`
- added `Rm=sp || Rt:a53cc95e`
- added `Rm=sp || Rt:ffff`
- added `Rm=sp || Rt:ffff8000`
- added `Rm=sp || Rt:fffffffd`
- added `Rm=sp || Rt:ffffffff`
- added `Rm=sp || Rt=high`
- added `Rm=sp || Rt=low`
- added `Rm=sp || Rt=lr`
- added `Rm=sp || Rt=sameRn`
- added `Rm=sp || SP0`
- added `Rm=sp || SP1`
- added `Rm=sp || SP2`
- added `Rm=sp || imm2=0`
- added `Rm=sp || imm2=1`
- added `Rm=sp || imm2=2`
- added `Rm=sp || imm2=3`
- added `Rm=sp || pc0`
- added `Rm=sp || pc1`
- added `Rm=sp || pc2`
- added `Rm=sp || pc3`
- added `Rm=sp || pc4`
- added `Rm=sp || pc5`
- added `Rm=sp || pc6`
- added `Rm=sp || pc7`
- added `Rn=pc || Rt=sameRn`
- added `Rn=pc || Rt=sp`
- added `Rt=sp || SP0`
- added `Rt=sp || SP1`
- added `Rt=sp || SP2`
- added `Rt=sp || idx:0`
- added `Rt=sp || idx:1`
- added `Rt=sp || idx:101`
- added `Rt=sp || idx:24`
- added `Rt=sp || idx:7`
- added `Rt=sp || idx:fffffeff`
- added `Rt=sp || idx:ffffffdc`
- added `Rt=sp || idx:ffffffff`
- added `Rt=sp || imm2=0`
- added `Rt=sp || imm2=1`
- added `Rt=sp || imm2=2`
- added `Rt=sp || imm2=3`
- added `Rt=sp || pc0`
- added `Rt=sp || pc1`
- added `Rt=sp || pc2`
- added `Rt=sp || pc3`
- added `Rt=sp || pc4`
- added `Rt=sp || pc5`
- added `Rt=sp || pc6`
- added `Rt=sp || pc7`

### STRBT|T1
Counts: rows 150 -> 157, words changed 109, pairs -0 +22, triples -0 +0

- added `C0 || Rt=sp`
- added `C1 || Rt=sp`
- added `Rn=pc || Rt=sameRn`
- added `Rn=pc || Rt=sp`
- added `Rt=sp || SP0`
- added `Rt=sp || SP1`
- added `Rt=sp || SP2`
- added `Rt=sp || imm8=0`
- added `Rt=sp || imm8=1`
- added `Rt=sp || imm8=55`
- added `Rt=sp || imm8=66`
- added `Rt=sp || imm8=78`
- added `Rt=sp || imm8=80`
- added `Rt=sp || imm8=ff`
- added `Rt=sp || pc0`
- added `Rt=sp || pc1`
- added `Rt=sp || pc2`
- added `Rt=sp || pc3`
- added `Rt=sp || pc4`
- added `Rt=sp || pc5`
- added `Rt=sp || pc6`
- added `Rt=sp || pc7`

### STRH (immediate)|T2
Counts: rows 153 -> 165, words changed 118, pairs -0 +23, triples -0 +0

- added `C0 || Rt=sp`
- added `C1 || Rt=sp`
- added `Rn=pc || Rt=sameRn`
- added `Rn=pc || Rt=sp`
- added `Rt=sp || SP0`
- added `Rt=sp || SP1`
- added `Rt=sp || SP2`
- added `Rt=sp || imm12=0`
- added `Rt=sp || imm12=1`
- added `Rt=sp || imm12=555`
- added `Rt=sp || imm12=666`
- added `Rt=sp || imm12=800`
- added `Rt=sp || imm12=878`
- added `Rt=sp || imm12=f80`
- added `Rt=sp || imm12=fff`
- added `Rt=sp || pc0`
- added `Rt=sp || pc1`
- added `Rt=sp || pc2`
- added `Rt=sp || pc3`
- added `Rt=sp || pc4`
- added `Rt=sp || pc5`
- added `Rt=sp || pc6`
- added `Rt=sp || pc7`

### STRH (immediate)|T3
Counts: rows 151 -> 168, words changed 137, pairs -0 +74, triples -0 +0

- added `C0 || Rt=pc`
- added `C0 || Rt=sp`
- added `C1 || Rt=pc`
- added `C1 || Rt=sp`
- added `O0 || Rt=pc`
- added `O0 || Rt=sp`
- added `O1 || Rt=pc`
- added `O1 || Rt=sp`
- added `O2 || Rt=pc`
- added `O2 || Rt=sp`
- added `O3 || Rt=pc`
- added `O3 || Rt=sp`
- added `P=0 || Rt=pc`
- added `P=0 || Rt=sp`
- added `P=1 || Rt=sp`
- added `Rn=high || Rt=pc`
- added `Rn=high || Rt=sp`
- added `Rn=low || Rt=pc`
- added `Rn=low || Rt=sp`
- added `Rn=lr || Rt=pc`
- added `Rn=lr || Rt=sp`
- added `Rn=pc || Rt=sameRn`
- added `Rn=pc || Rt=sp`
- added `Rn=pc || W=1`
- added `Rn=sp || Rt=pc`
- added `Rn=sp || Rt=sameRn`
- added `Rt=pc || SP0`
- added `Rt=pc || SP1`
- added `Rt=pc || SP2`
- added `Rt=pc || U=0`
- added `Rt=pc || U=1`
- added `Rt=pc || W=0`
- added `Rt=pc || imm8=0`
- added `Rt=pc || imm8=1`
- added `Rt=pc || imm8=55`
- added `Rt=pc || imm8=66`
- added `Rt=pc || imm8=78`
- added `Rt=pc || imm8=80`
- added `Rt=pc || imm8=ff`
- added `Rt=pc || page0`
- added `Rt=pc || page1`
- added `Rt=pc || pc0`
- added `Rt=pc || pc1`
- added `Rt=pc || pc2`
- added `Rt=pc || pc3`
- added `Rt=pc || pc4`
- added `Rt=pc || pc5`
- added `Rt=pc || pc6`
- added `Rt=pc || pc7`
- added `Rt=sameRn || W=1`
- added `Rt=sp || SP0`
- added `Rt=sp || SP1`
- added `Rt=sp || SP2`
- added `Rt=sp || U=0`
- added `Rt=sp || U=1`
- added `Rt=sp || W=0`
- added `Rt=sp || W=1`
- added `Rt=sp || imm8=0`
- added `Rt=sp || imm8=1`
- added `Rt=sp || imm8=55`
- added `Rt=sp || imm8=66`
- added `Rt=sp || imm8=78`
- added `Rt=sp || imm8=80`
- added `Rt=sp || imm8=ff`
- added `Rt=sp || page0`
- added `Rt=sp || page1`
- added `Rt=sp || pc0`
- added `Rt=sp || pc1`
- added `Rt=sp || pc2`
- added `Rt=sp || pc3`
- added `Rt=sp || pc4`
- added `Rt=sp || pc5`
- added `Rt=sp || pc6`
- added `Rt=sp || pc7`

### STRH (register)|T2
Counts: rows 174 -> 200, words changed 146, pairs -0 +71, triples -0 +0

- added `C0 || Rm=sp`
- added `C0 || Rt=sp`
- added `C1 || Rm=sp`
- added `C1 || Rt=sp`
- added `Rm=high || Rt=sp`
- added `Rm=low || Rt=sp`
- added `Rm=lr || Rt=sp`
- added `Rm=sameRn || Rn=pc`
- added `Rm=sameRn || Rt=sp`
- added `Rm=sameRt || Rt=sp`
- added `Rm=sp || Rn=pc`
- added `Rm=sp || Rt:0`
- added `Rm=sp || Rt:1`
- added `Rm=sp || Rt:10000`
- added `Rm=sp || Rt:1273e8d4`
- added `Rm=sp || Rt:3`
- added `Rm=sp || Rt:5bc33a9d`
- added `Rm=sp || Rt:7fff`
- added `Rm=sp || Rt:7fffffff`
- added `Rm=sp || Rt:80`
- added `Rm=sp || Rt:80000000`
- added `Rm=sp || Rt:80000001`
- added `Rm=sp || Rt:a53cc95e`
- added `Rm=sp || Rt:ffff`
- added `Rm=sp || Rt:ffff8000`
- added `Rm=sp || Rt:fffffffd`
- added `Rm=sp || Rt:ffffffff`
- added `Rm=sp || Rt=high`
- added `Rm=sp || Rt=low`
- added `Rm=sp || Rt=lr`
- added `Rm=sp || Rt=sameRn`
- added `Rm=sp || SP0`
- added `Rm=sp || SP1`
- added `Rm=sp || SP2`
- added `Rm=sp || imm2=0`
- added `Rm=sp || imm2=1`
- added `Rm=sp || imm2=2`
- added `Rm=sp || imm2=3`
- added `Rm=sp || pc0`
- added `Rm=sp || pc1`
- added `Rm=sp || pc2`
- added `Rm=sp || pc3`
- added `Rm=sp || pc4`
- added `Rm=sp || pc5`
- added `Rm=sp || pc6`
- added `Rm=sp || pc7`
- added `Rn=pc || Rt=sameRn`
- added `Rn=pc || Rt=sp`
- added `Rt=sp || SP0`
- added `Rt=sp || SP1`
- added `Rt=sp || SP2`
- added `Rt=sp || idx:0`
- added `Rt=sp || idx:1`
- added `Rt=sp || idx:101`
- added `Rt=sp || idx:24`
- added `Rt=sp || idx:7`
- added `Rt=sp || idx:fffffeff`
- added `Rt=sp || idx:ffffffdc`
- added `Rt=sp || idx:ffffffff`
- added `Rt=sp || imm2=0`
- added `Rt=sp || imm2=1`
- added `Rt=sp || imm2=2`
- added `Rt=sp || imm2=3`
- added `Rt=sp || pc0`
- added `Rt=sp || pc1`
- added `Rt=sp || pc2`
- added `Rt=sp || pc3`
- added `Rt=sp || pc4`
- added `Rt=sp || pc5`
- added `Rt=sp || pc6`
- added `Rt=sp || pc7`

### STRHT|T1
Counts: rows 150 -> 157, words changed 109, pairs -0 +22, triples -0 +0

- added `C0 || Rt=sp`
- added `C1 || Rt=sp`
- added `Rn=pc || Rt=sameRn`
- added `Rn=pc || Rt=sp`
- added `Rt=sp || SP0`
- added `Rt=sp || SP1`
- added `Rt=sp || SP2`
- added `Rt=sp || imm8=0`
- added `Rt=sp || imm8=1`
- added `Rt=sp || imm8=55`
- added `Rt=sp || imm8=66`
- added `Rt=sp || imm8=78`
- added `Rt=sp || imm8=80`
- added `Rt=sp || imm8=ff`
- added `Rt=sp || pc0`
- added `Rt=sp || pc1`
- added `Rt=sp || pc2`
- added `Rt=sp || pc3`
- added `Rt=sp || pc4`
- added `Rt=sp || pc5`
- added `Rt=sp || pc6`
- added `Rt=sp || pc7`

### STRT|T1
Counts: rows 150 -> 157, words changed 109, pairs -0 +22, triples -0 +0

- added `C0 || Rt=sp`
- added `C1 || Rt=sp`
- added `Rn=pc || Rt=sameRn`
- added `Rn=pc || Rt=sp`
- added `Rt=sp || SP0`
- added `Rt=sp || SP1`
- added `Rt=sp || SP2`
- added `Rt=sp || imm8=0`
- added `Rt=sp || imm8=1`
- added `Rt=sp || imm8=55`
- added `Rt=sp || imm8=66`
- added `Rt=sp || imm8=78`
- added `Rt=sp || imm8=80`
- added `Rt=sp || imm8=ff`
- added `Rt=sp || pc0`
- added `Rt=sp || pc1`
- added `Rt=sp || pc2`
- added `Rt=sp || pc3`
- added `Rt=sp || pc4`
- added `Rt=sp || pc5`
- added `Rt=sp || pc6`
- added `Rt=sp || pc7`

### UBFX|T1
Counts: rows 149 -> 151, words changed 131, pairs -32 +31, triples -0 +0

- `C0 || widthm1=edge0` → `C0 || widthm1=below`
- `C1 || widthm1=edge0` → `C1 || widthm1=below`
- `Rd=high || widthm1=edge0` → `Rd=high || widthm1=below`
- `Rd=low || widthm1=edge0` → `Rd=low || widthm1=below`
- `Rd=lr || widthm1=edge0` → `Rd=lr || widthm1=below`
- `Rd=sameRn || widthm1=edge0` → `Rd=sameRn || widthm1=below`
- `Rn:0 || widthm1=edge0` → `Rn:0 || widthm1=below`
- `Rn:1 || widthm1=edge0` → `Rn:1 || widthm1=below`
- `Rn:10000 || widthm1=edge0` → `Rn:10000 || widthm1=below`
- `Rn:1273e8d4 || widthm1=edge0` → `Rn:1273e8d4 || widthm1=below`
- `Rn:3 || widthm1=edge0` → `Rn:3 || widthm1=below`
- `Rn:5bc33a9d || widthm1=edge0` → `Rn:5bc33a9d || widthm1=below`
- `Rn:7fff || widthm1=edge0` → `Rn:7fff || widthm1=below`
- `Rn:7fffffff || widthm1=edge0` → `Rn:7fffffff || widthm1=below`
- `Rn:80 || widthm1=edge0` → `Rn:80 || widthm1=below`
- `Rn:80000000 || widthm1=edge0` → `Rn:80000000 || widthm1=below`
- `Rn:80000001 || widthm1=edge0` → `Rn:80000001 || widthm1=below`
- `Rn:a53cc95e || widthm1=edge0` → `Rn:a53cc95e || widthm1=below`
- `Rn:ffff || widthm1=edge0` → `Rn:ffff || widthm1=below`
- `Rn:ffff8000 || widthm1=edge0` → `Rn:ffff8000 || widthm1=below`
- `Rn:fffffffd || widthm1=edge0` → `Rn:fffffffd || widthm1=below`
- `Rn:ffffffff || widthm1=edge0` → `Rn:ffffffff || widthm1=below`
- `Rn=high || widthm1=edge0` → `Rn=high || widthm1=below`
- `Rn=low || widthm1=edge0` → `Rn=low || widthm1=below`
- `Rn=lr || widthm1=edge0` → `Rn=lr || widthm1=below`
- `lsb=0 || widthm1=edge0` → `lsb=0 || widthm1=1f`
- `lsb=1 || widthm1=edge0` → `lsb=1 || widthm1=below`
- `lsb=10 || widthm1=edge0` → `lsb=10 || widthm1=below`
- `lsb=15 || widthm1=edge0` → `lsb=15 || widthm1=below`
- `lsb=18 || widthm1=edge0` → `lsb=18 || widthm1=below`
- `lsb=1f || widthm1=edge0` → `lsb=1f || widthm1=below`
- `lsb=6 || widthm1=edge0` → `lsb=6 || widthm1=below`
- added `C0 || widthm1=below`
- added `C1 || widthm1=below`
- added `Rd=high || widthm1=below`
- added `Rd=low || widthm1=below`
- added `Rd=lr || widthm1=below`
- added `Rd=sameRn || widthm1=below`
- added `Rn:0 || widthm1=below`
- added `Rn:1 || widthm1=below`
- added `Rn:10000 || widthm1=below`
- added `Rn:1273e8d4 || widthm1=below`
- added `Rn:3 || widthm1=below`
- added `Rn:5bc33a9d || widthm1=below`
- added `Rn:7fff || widthm1=below`
- added `Rn:7fffffff || widthm1=below`
- added `Rn:80 || widthm1=below`
- added `Rn:80000000 || widthm1=below`
- added `Rn:80000001 || widthm1=below`
- added `Rn:a53cc95e || widthm1=below`
- added `Rn:ffff || widthm1=below`
- added `Rn:ffff8000 || widthm1=below`
- added `Rn:fffffffd || widthm1=below`
- added `Rn:ffffffff || widthm1=below`
- added `Rn=high || widthm1=below`
- added `Rn=low || widthm1=below`
- added `Rn=lr || widthm1=below`
- added `lsb=1 || widthm1=below`
- added `lsb=10 || widthm1=below`
- added `lsb=15 || widthm1=below`
- added `lsb=18 || widthm1=below`
- added `lsb=1f || widthm1=below`
- added `lsb=6 || widthm1=below`

