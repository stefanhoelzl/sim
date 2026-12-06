# Feature 3a: the field table

Status: agreed by the human but for its open point; the table the design read of [typed fields](typed-fields.md)
asks for.
Milestone: [hw-oracle](README.md). Part of feature 3a, [typed fields](typed-fields.md).

This file gives every field of the 309 encodings of `crates/sim-isa-armv8m/src/descriptions` its Armv8-M type, and
each type the `rules::Kind` of sim-vectors that the unit test of 3a compares it with. The author of 3a implements the
types and the attributes from it, and the unit test checks the author's work against the rules, not against the
author's own mapping. A script read the 309 encodings from the descriptions, the seven `macro_rules!` templates
expanded, paired each with its rule by instruction and encoding name as `rules/tests.rs` does, and checked every row
below against its rule: each type gives its rule letter's `Kind`, and each join covers whole rule letters.

## The kind map
A type's `Isa::FieldKind` is one of the kinds below. The unit test maps each to the `rules::Kind` of the column
"Rule kind" and compares `plan::values::levels(kind, width)` of the two. A register type takes its width, `N`
3 or 4: `Src<3>` reads a 3-bit field, R0 to R7, never the pc, and `Src<4>` a 4-bit one.

| Type | Fields | What it holds | Rule kind |
|---|---|---|---|
| `Src<4>`, `Src<3>` | 259, 39 | a register the instruction reads | `Reg` |
| `Dst<4>`, `Dst<3>` | 163, 27 | a register it writes; the decode function keeps its checks of SP and the pc | `Reg` |
| `DstPc` | 6 | a destination that may be the pc, whose write is a branch (the rules' `.pc(..)`) | `Reg` |
| `SrcDst<4>`, `SrcDst<3>` | 15, 10 | a register read and written (the rules' `.reads(..)`) | `Reg` |
| `SrcDstPc` | 2 | read and written, and a branch where it's the pc | `Reg` |
| `Base<4>`, `Base<3>` | 52, 14 | an address base, not written | `Reg` |
| `WbBase<4>`, `WbBase<3>` | 14, 2 | an address base that the encoding may write back | `Reg` |
| `Index<4>`, `Index<3>` | 12, 8 | an index register of an address | `Reg` |
| `Target` | 2 | the register a branch goes to (BX, BLX) | `Reg` |
| `Cond` | 2 | a branch's condition | `Cond` |
| `FirstCond` | 1 | IT's `firstcond` | `Values`, enumerated |
| `ItMask` | 1 | IT's mask | `Mask` |
| `ModImm` | 18 | the modified immediate `i:imm3:imm8` | `ModImm` |
| `ShiftType` | 19 | the type of an immediate shift (`DecodeImmShift`) | `Shift(a)`, `a` the encoding's `ShiftAmount` |
| `ShiftAmount` | 19 | the amount of an immediate shift | `Amount` |
| `RegShiftType` | 1 | the type of a shift by register (`DecodeRegShift`) | `Values`, enumerated |
| `Imm<N>` | 110 | an immediate of `N` bits | `Imm` |
| `BranchOffset<N>` | 2 | a branch offset of one field, sign-extended (B T1, B T2) | `Imm` |
| `Flag` | 92 | a 1-bit field | `Imm` |
| `SBit` | 29 | the S bit of a data-processing instruction | `Imm` |
| `RegList<N>` | 8 | a register list | `List` |
| `SysM` | 2 | the special register of MRS and MSR | `Values`, enumerated |
| `MsrMask` | 1 | MSR's `mask` | `Values`, enumerated |
| `Hint` | 2 | a reserved hint's number | `Values`, enumerated |
| `Op<N>` | 1 | an opcode of `N` bits | `Values`, enumerated |
| `Rotate` | 12 | the rotation of an extend | `Values`, enumerated |
| `BarrierOption` | 3 | the option of DMB, DSB, ISB | `Imm` |
| `Opaque<N>` | 7 | NOCP's coprocessor bits | `Imm` |
| `ShouldBe<V>` | 134 | should-be bits of value `V` | none: `V` against the rule's fixed bits |

### Values of their own
An own-value type (`FirstCond`, `SysM`, `MsrMask`, `Hint`, `Op<N>`, `Rotate`, `RegShiftType`) lists no values. The
unit test enumerates them from the decoder: it builds every word of the encoding with each `ShouldBe` field at its
`V` and every other field at each of its values, at most 2^15 words (MOVS T2's `sr_type`, S, Rm, Rd, Rs). A value of
the field is the type's where at least one of those words is the encoding's in the decode tables and its decode
function returns `Ok`. The values, ascending, are the levels of `Kind::Values`. The rules expect these:

| Type | Encodings | Values the rules give |
|---|---|---|
| `FirstCond` | IT T1 | 0 to 14 (`FIRSTCOND`); 15 is UNPREDICTABLE |
| `SysM` | MRS T1, MSR T1 | 0 to 3, 5 to 11, 16 to 20 (`SYSM`) |
| `MsrMask` | MSR T1 | 1, 2, 3; 0 is UNPREDICTABLE |
| `Hint` | Reserved hint T1, T2 | each but 0 to 4 (T1) or 0 to 4 and 0x14 (T2), `Number`'s levels |
| `Op<4>` | MOVS (register-shifted register) T1 | 2, 3, 4, 7; the others are other instructions |
| `Rotate` | the 12 extends | 0 to 3 (`ROTATE`) |
| `RegShiftType` | MOVS (register-shifted register) T2 | 0 to 3 |

`ItMask` maps to `Mask` directly: the enumeration gives 1 to 15, `Mask`'s levels (mask 0 is a hint's encoding).

### The three clashes
- **`BarrierOption` and `Imm`.** The rules give DMB's, DSB's, and ISB's `option` `Kind::Imm`; an enumeration gives 16
  values for DMB and ISB and 14 for DSB (0 and 4 are SSBB and PSSBB). `BarrierOption` keeps its role and maps to
  `Imm`, as `Flag` and `Opaque` do: the decode functions take every option alike (`let _ = option`), so no option
  is a class of its own, and the rules' levels keep `inputs/` byte-identical.
- **`Opaque` and `Imm`.** NOCP's `o`, `b`, `rest`, and `hw2` are the rules' `o b p q`, each `Kind::Imm`. `Opaque<N>`
  maps to `Imm`: the bits mean nothing to this ISA, and the decode function reads `b` and `rest` only to tell NOCP
  T1 from UNDEFINED. `o` is `Opaque<1>`, not `Flag`, so that the four fields of the coprocessor stay one type.
- **`Rotate` and `Values`.** The rules give `rotate` `Values(&[0, 1, 2, 3])`. `Imm<2>` gives the same set as 0, 3, 1,
  2, and the plan's order is part of `inputs/`. `Rotate` is an own-value type, so its levels come out ascending.

## Joins
An attribute writes a join in pattern order, high part first: `name: Type[w]` for the first part, `name[w]` for each
later one.
ADD (immediate) T3 reads:

```text
#[encoding(0b11110, imm12: ModImm[1], 0b0, 0b1000, S: SBit[1], Rn: Src[4], 0b0, imm12[3], Rd: Dst[4], imm12[8])]
```

Only these joins exist; each is in pattern order, and each is one letter of its rule:

| Join | Parts | Encodings | Type |
|---|---|---|---|
| `imm12` | `i:imm3:imm8` | the 18 of rule kind `MOD` | `ModImm` |
| `imm12` | `i:imm3:imm8` | ADD (immediate) T4, ADD (SP plus immediate) T4, SUB (immediate) T4, SUB (SP minus immediate) T3, ADR T2 and T3, MOV (immediate) T3, MOVT T1 | `Imm<12>` |
| `imm5` | `imm3:imm2` | the 18 shifted-register encodings | `ShiftAmount` |
| `lsb` | `imm3:imm2` | UBFX, SBFX, BFI, BFC | `Imm<5>` |
| `imm5` | `imm3:imm2` | SSAT, USAT, PKHBT/PKHTB | `Imm<5>` |
| `Rn` | `N:Rn` | CMP (register) T2 | `Src<4>` |
| `Rd` | `D:Rd` | MOV (register) T1 | `DstPc` |
| `Rdn` | `DN:Rdn` | ADD (register) T2 | `SrcDstPc` |
| `Rdm` | `DM:Rdm` | ADD (SP plus register) T1 | `SrcDstPc` |
| `imm6` | `i:imm5` | CBNZ, CBZ T1 | `Imm<6>` |

Every other value of several parts stays split as its rule keeps it, each part a field of its own type; the decode
function assembles the value:

| Value | Encodings | Its parts, in pattern order | Why not a join |
|---|---|---|---|
| `S:J2:J1:imm6:imm11:'0'` | B T3 | `S: Flag`, `imm6: Imm<6>`, `J1: Flag`, `J2: Flag`, `imm11: Imm<11>` | J2 before J1; the rule has five letters |
| `S:I1:I2:imm10:imm11:'0'` | B T4, BL T1 | `S: Flag`, `imm10: Imm<10>`, `J1: Flag`, `J2: Flag`, `imm11: Imm<11>` | `I1 = NOT(J1 XOR S)` isn't a bit of the word |
| `imm4:i:imm3:imm8` | MOVT T1, MOV (immediate) T3 | `imm12: Imm<12>` (joined `i:imm3:imm8`), `imm4: Imm<4>` | `imm4` is between `i` and `imm3`; the rule has `jjjj` apart |
| `imm4:imm12` | UDF T2 | `imm4: Imm<4>`, `imm12: Imm<12>` | in pattern order, but the rule has `jjjj` apart |
| `P:M:'0':register_list` | LDM T2, LDMDB T1 | `P: Flag`, `M: Flag`, `register_list: RegList<13>` | the rule has `P`, `M`, `r` apart |
| `M:'0':register_list` | STM T2, STMDB T1 | `M: Flag`, `register_list: RegList<13>` | the rule has `M` and `r` apart |
| `P:'0000000':register_list` | LDM T3 (POP) | `P: Flag`, `register_list: RegList<8>` | `P` is bit 15 of the list, `M` bit 14 |
| `M:'000000':register_list` | STMDB T2 (PUSH) | `M: Flag`, `register_list: RegList<8>` | as for POP |
| `op`, `imm5` | MOV (register) T2 | `op: ShiftType`, `imm5: ShiftAmount` | the rule's `Shift('i')` and `Amount`, two letters |
| `sr_type`, `imm3:imm2` | the 18 shifted-register encodings | `imm5: ShiftAmount`, `sr_type: ShiftType` | the rule's `Shift('i')` and `Amount`; the type is after the amount here |
| `sh`, `imm3:imm2` | SSAT, USAT | `sh: Flag`, `imm5: Imm<5>` | the rule's `b` and `i`, `Imm` and `Imm` |
| `tb`, `imm3:imm2` | PKHBT/PKHTB | `imm5: Imm<5>`, `tb: Flag` | the rule's `b` and `i`, `Imm` and `Imm` |
| `op`, `i:imm5` | CBNZ, CBZ T1 | `op: Flag`, `imm6: Imm<6>` | the rule's `o` and `i`, `Imm` and `Imm` |

So the note's `Shift`, a type with its amount, is no field: it's the value `ShiftType::decode` makes of the two
fields. `BranchOffset<N>` is B T1's and B T2's only; CBZ's offset is zero-extended, an `Imm<6>` the decode function
doubles.

## The fields of every encoding
One row per instruction, its encodings in the order of the descriptions, each field as `name: Type` in pattern order;
`a:b` is a join. Every `ShouldBe<V>` has the value of the rule's fixed bits at its place, which the rules write from
DDI0553's `(0)` and `(1)`. 309 encodings, 1089 fields.

### `arith.rs`

| Instruction | Encodings and their fields |
|---|---|
| ADC (immediate) | T1 `i:imm3:imm8: ModImm`, `S: SBit`, `Rn: Src<4>`, `Rd: Dst<4>` |
| ADC (register) | T1 `Rm: Src<3>`, `Rdn: SrcDst<3>`; T2 `S: SBit`, `Rn: Src<4>`, `z: ShouldBe<0>`, `imm3:imm2: ShiftAmount`, `Rd: Dst<4>`, `sr_type: ShiftType`, `Rm: Src<4>` |
| SBC (immediate) | T1 `i:imm3:imm8: ModImm`, `S: SBit`, `Rn: Src<4>`, `Rd: Dst<4>` |
| SBC (register) | T1 `Rm: Src<3>`, `Rdn: SrcDst<3>`; T2 `S: SBit`, `Rn: Src<4>`, `z: ShouldBe<0>`, `imm3:imm2: ShiftAmount`, `Rd: Dst<4>`, `sr_type: ShiftType`, `Rm: Src<4>` |
| SUB (immediate) | T1 `imm3: Imm<3>`, `Rn: Src<3>`, `Rd: Dst<3>`; T2 `Rdn: SrcDst<3>`, `imm8: Imm<8>`; T3 `i:imm3:imm8: ModImm`, `S: SBit`, `Rn: Src<4>`, `Rd: Dst<4>`; T4 `i:imm3:imm8: Imm<12>`, `Rn: Src<4>`, `Rd: Dst<4>` |
| SUB (register) | T1 `Rm: Src<3>`, `Rn: Src<3>`, `Rd: Dst<3>`; T2 `S: SBit`, `Rn: Src<4>`, `z: ShouldBe<0>`, `imm3:imm2: ShiftAmount`, `Rd: Dst<4>`, `sr_type: ShiftType`, `Rm: Src<4>` |
| RSB (immediate) | T1 `Rn: Src<3>`, `Rd: Dst<3>`; T2 `i:imm3:imm8: ModImm`, `S: SBit`, `Rn: Src<4>`, `Rd: Dst<4>` |
| RSB (register) | T1 `S: SBit`, `Rn: Src<4>`, `z: ShouldBe<0>`, `imm3:imm2: ShiftAmount`, `Rd: Dst<4>`, `sr_type: ShiftType`, `Rm: Src<4>` |
| CMP (register) | T1 `Rm: Src<3>`, `Rn: Src<3>`; T2 `N:Rn: Src<4>`, `Rm: Src<4>`; T3 `Rn: Src<4>`, `z: ShouldBe<0>`, `imm3:imm2: ShiftAmount`, `sr_type: ShiftType`, `Rm: Src<4>` |
| CMN (register) | T1 `Rm: Src<3>`, `Rn: Src<3>`; T2 `Rn: Src<4>`, `z: ShouldBe<0>`, `imm3:imm2: ShiftAmount`, `sr_type: ShiftType`, `Rm: Src<4>` |
| ADD (SP plus register) | T1 `DM:Rdm: SrcDstPc`; T2 `Rm: Src<4>`; T3 `S: SBit`, `z: ShouldBe<0>`, `imm3:imm2: ShiftAmount`, `Rd: Dst<4>`, `sr_type: ShiftType`, `Rm: Src<4>` |
| SUB (SP minus immediate) | T1 `imm7: Imm<7>`; T2 `i:imm3:imm8: ModImm`, `S: SBit`, `Rd: Dst<4>`; T3 `i:imm3:imm8: Imm<12>`, `Rd: Dst<4>` |
| SUB (SP minus register) | T1 `S: SBit`, `z: ShouldBe<0>`, `imm3:imm2: ShiftAmount`, `Rd: Dst<4>`, `sr_type: ShiftType`, `Rm: Src<4>` |
| ADR | T1 `Rd: Dst<3>`, `imm8: Imm<8>`; T2 `i:imm3:imm8: Imm<12>`, `Rd: Dst<4>`; T3 `i:imm3:imm8: Imm<12>`, `Rd: Dst<4>` |
| MOVT | T1 `i:imm3:imm8: Imm<12>`, `imm4: Imm<4>`, `Rd: SrcDst<4>` |
| MOV, MOVS (register-shifted register) | T1 `op: Op<4>`, `Rs: Src<3>`, `Rdm: SrcDst<3>`; T2 `sr_type: RegShiftType`, `S: SBit`, `Rm: Src<4>`, `Rd: Dst<4>`, `Rs: Src<4>` |

### `bits.rs`

| Instruction | Encodings and their fields |
|---|---|
| CLZ | T1 `Rm: Src<4>`, `Rd: Dst<4>`, `Rm2: Src<4>` |
| RBIT | T1 `Rm: Src<4>`, `Rd: Dst<4>`, `Rm2: Src<4>` |
| REV | T1 `Rm: Src<3>`, `Rd: Dst<3>`; T2 `Rm: Src<4>`, `Rd: Dst<4>`, `Rm2: Src<4>` |
| REV16 | T1 `Rm: Src<3>`, `Rd: Dst<3>`; T2 `Rm: Src<4>`, `Rd: Dst<4>`, `Rm2: Src<4>` |
| REVSH | T1 `Rm: Src<3>`, `Rd: Dst<3>`; T2 `Rm: Src<4>`, `Rd: Dst<4>`, `Rm2: Src<4>` |
| UBFX | T1 `z1: ShouldBe<0>`, `Rn: Src<4>`, `imm3:imm2: Imm<5>`, `Rd: Dst<4>`, `z2: ShouldBe<0>`, `widthm1: Imm<5>` |
| SBFX | T1 `z1: ShouldBe<0>`, `Rn: Src<4>`, `imm3:imm2: Imm<5>`, `Rd: Dst<4>`, `z2: ShouldBe<0>`, `widthm1: Imm<5>` |
| BFI | T1 `z1: ShouldBe<0>`, `Rn: Src<4>`, `imm3:imm2: Imm<5>`, `Rd: SrcDst<4>`, `z2: ShouldBe<0>`, `msb: Imm<5>` |
| BFC | T1 `z1: ShouldBe<0>`, `imm3:imm2: Imm<5>`, `Rd: SrcDst<4>`, `z2: ShouldBe<0>`, `msb: Imm<5>` |
| UXTB | T1 `Rm: Src<3>`, `Rd: Dst<3>`; T2 `Rd: Dst<4>`, `z: ShouldBe<0>`, `rotate: Rotate`, `Rm: Src<4>` |
| UXTH | T1 `Rm: Src<3>`, `Rd: Dst<3>`; T2 `Rd: Dst<4>`, `z: ShouldBe<0>`, `rotate: Rotate`, `Rm: Src<4>` |
| SXTB | T1 `Rm: Src<3>`, `Rd: Dst<3>`; T2 `Rd: Dst<4>`, `z: ShouldBe<0>`, `rotate: Rotate`, `Rm: Src<4>` |
| SXTH | T1 `Rm: Src<3>`, `Rd: Dst<3>`; T2 `Rd: Dst<4>`, `z: ShouldBe<0>`, `rotate: Rotate`, `Rm: Src<4>` |

### `branch.rs`

| Instruction | Encodings and their fields |
|---|---|
| B | T1 `cond: Cond`, `imm8: BranchOffset<8>`; T2 `imm11: BranchOffset<11>`; T3 `S: Flag`, `cond: Cond`, `imm6: Imm<6>`, `J1: Flag`, `J2: Flag`, `imm11: Imm<11>`; T4 `S: Flag`, `imm10: Imm<10>`, `J1: Flag`, `J2: Flag`, `imm11: Imm<11>` |
| BL | T1 `S: Flag`, `imm10: Imm<10>`, `J1: Flag`, `J2: Flag`, `imm11: Imm<11>` |
| BX, BXNS | T1 `Rm: Target`, `NS: Flag`, `z: ShouldBe<0b00>` |
| IT | T1 `firstcond: FirstCond`, `mask: ItMask` |

### `control.rs`

| Instruction | Encodings and their fields |
|---|---|
| BLX, BLXNS | T1 `Rm: Target`, `NS: Flag`, `z: ShouldBe<0b00>` |
| CBNZ, CBZ | T1 `op: Flag`, `i:imm5: Imm<6>`, `Rn: Src<3>` |
| TBB, TBH | T1 `Rn: Base<4>`, `z: ShouldBe<0b11110000>`, `H: Flag`, `Rm: Index<4>` |
| NOP | T1 none; T2 `z1: ShouldBe<0b1111>`, `z2: ShouldBe<0>`, `z3: ShouldBe<0>` |
| BKPT | T1 `imm8: Imm<8>` |
| UDF | T1 `imm8: Imm<8>`; T2 `imm4: Imm<4>`, `imm12: Imm<12>` |

### `data.rs`

| Instruction | Encodings and their fields |
|---|---|
| ADD (immediate) | T1 `imm3: Imm<3>`, `Rn: Src<3>`, `Rd: Dst<3>`; T2 `Rdn: SrcDst<3>`, `imm8: Imm<8>`; T3 `i:imm3:imm8: ModImm`, `S: SBit`, `Rn: Src<4>`, `Rd: Dst<4>`; T4 `i:imm3:imm8: Imm<12>`, `Rn: Src<4>`, `Rd: Dst<4>` |
| ADD (SP plus immediate) | T1 `Rd: Dst<3>`, `imm8: Imm<8>`; T2 `imm7: Imm<7>`; T3 `i:imm3:imm8: ModImm`, `S: SBit`, `Rd: Dst<4>`; T4 `i:imm3:imm8: Imm<12>`, `Rd: Dst<4>` |
| CMN (immediate) | T1 `i:imm3:imm8: ModImm`, `Rn: Src<4>` |
| CMP (immediate) | T1 `Rn: Src<3>`, `imm8: Imm<8>`; T2 `i:imm3:imm8: ModImm`, `Rn: Src<4>` |
| ADD (register) | T1 `Rm: Src<3>`, `Rn: Src<3>`, `Rd: Dst<3>`; T2 `DN:Rdn: SrcDstPc`, `Rm: Src<4>`; T3 `S: SBit`, `Rn: Src<4>`, `z: ShouldBe<0>`, `imm3:imm2: ShiftAmount`, `Rd: Dst<4>`, `sr_type: ShiftType`, `Rm: Src<4>` |
| MOV (immediate) | T1 `Rd: Dst<3>`, `imm8: Imm<8>`; T2 `i:imm3:imm8: ModImm`, `S: SBit`, `Rd: Dst<4>`; T3 `i:imm3:imm8: Imm<12>`, `imm4: Imm<4>`, `Rd: Dst<4>` |
| MOV (register) | T1 `D:Rd: DstPc`, `Rm: Src<4>`; T2 `op: ShiftType`, `imm5: ShiftAmount`, `Rm: Src<3>`, `Rd: Dst<3>`; T3 `S: SBit`, `z: ShouldBe<0>`, `imm3:imm2: ShiftAmount`, `Rd: Dst<4>`, `sr_type: ShiftType`, `Rm: Src<4>` |
| MUL | T1 `Rn: Src<3>`, `Rdm: SrcDst<3>`; T2 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |

### `dsp.rs`

| Instruction | Encodings and their fields |
|---|---|
| SMULBB, SMULBT, SMULTB, SMULTT | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `N: Flag`, `M: Flag`, `Rm: Src<4>` |
| SMLABB, SMLABT, SMLATB, SMLATT | T1 `Rn: Src<4>`, `Ra: Src<4>`, `Rd: Dst<4>`, `N: Flag`, `M: Flag`, `Rm: Src<4>` |
| UXTAB | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `z: ShouldBe<0>`, `rotate: Rotate`, `Rm: Src<4>` |
| UXTAH | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `z: ShouldBe<0>`, `rotate: Rotate`, `Rm: Src<4>` |
| SXTAB | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `z: ShouldBe<0>`, `rotate: Rotate`, `Rm: Src<4>` |
| SXTAH | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `z: ShouldBe<0>`, `rotate: Rotate`, `Rm: Src<4>` |

### `dsp_multiply.rs`

| Instruction | Encodings and their fields |
|---|---|
| SMULWB, SMULWT | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `M: Flag`, `Rm: Src<4>` |
| SMLAWB, SMLAWT | T1 `Rn: Src<4>`, `Ra: Src<4>`, `Rd: Dst<4>`, `M: Flag`, `Rm: Src<4>` |
| SMUAD, SMUADX | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `M: Flag`, `Rm: Src<4>` |
| SMUSD, SMUSDX | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `M: Flag`, `Rm: Src<4>` |
| SMLAD, SMLADX | T1 `Rn: Src<4>`, `Ra: Src<4>`, `Rd: Dst<4>`, `M: Flag`, `Rm: Src<4>` |
| SMLSD, SMLSDX | T1 `Rn: Src<4>`, `Ra: Src<4>`, `Rd: Dst<4>`, `M: Flag`, `Rm: Src<4>` |
| SMMUL, SMMULR | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `R: Flag`, `Rm: Src<4>` |
| SMMLA, SMMLAR | T1 `Rn: Src<4>`, `Ra: Src<4>`, `Rd: Dst<4>`, `R: Flag`, `Rm: Src<4>` |
| SMMLS, SMMLSR | T1 `Rn: Src<4>`, `Ra: Src<4>`, `Rd: Dst<4>`, `R: Flag`, `Rm: Src<4>` |
| SMLALBB, SMLALBT, SMLALTB, SMLALTT | T1 `Rn: Src<4>`, `RdLo: SrcDst<4>`, `RdHi: SrcDst<4>`, `N: Flag`, `M: Flag`, `Rm: Src<4>` |
| SMLALD, SMLALDX | T1 `Rn: Src<4>`, `RdLo: SrcDst<4>`, `RdHi: SrcDst<4>`, `M: Flag`, `Rm: Src<4>` |
| SMLSLD, SMLSLDX | T1 `Rn: Src<4>`, `RdLo: SrcDst<4>`, `RdHi: SrcDst<4>`, `M: Flag`, `Rm: Src<4>` |
| UMAAL | T1 `Rn: Src<4>`, `RdLo: SrcDst<4>`, `RdHi: SrcDst<4>`, `Rm: Src<4>` |

### `hints.rs`

| Instruction | Encodings and their fields |
|---|---|
| YIELD | T1 none; T2 `z1: ShouldBe<0b1111>`, `z2: ShouldBe<0>`, `z3: ShouldBe<0>` |
| CSDB | T1 `z1: ShouldBe<0b1111>`, `z2: ShouldBe<0>`, `z3: ShouldBe<0>` |
| DMB | T1 `z1: ShouldBe<0b1111>`, `z2: ShouldBe<0>`, `z3: ShouldBe<0b1111>`, `option: BarrierOption` |
| DSB | T1 `z1: ShouldBe<0b1111>`, `z2: ShouldBe<0>`, `z3: ShouldBe<0b1111>`, `option: BarrierOption` |
| ISB | T1 `z1: ShouldBe<0b1111>`, `z2: ShouldBe<0>`, `z3: ShouldBe<0b1111>`, `option: BarrierOption` |
| SSBB | T1 `z1: ShouldBe<0b1111>`, `z2: ShouldBe<0>`, `z3: ShouldBe<0b1111>` |
| PSSBB | T1 `z1: ShouldBe<0b1111>`, `z2: ShouldBe<0>`, `z3: ShouldBe<0b1111>` |

### `logic.rs`

| Instruction | Encodings and their fields |
|---|---|
| AND (immediate) | T1 `i:imm3:imm8: ModImm`, `S: SBit`, `Rn: Src<4>`, `Rd: Dst<4>` |
| AND (register) | T1 `Rm: Src<3>`, `Rdn: SrcDst<3>`; T2 `S: SBit`, `Rn: Src<4>`, `z: ShouldBe<0>`, `imm3:imm2: ShiftAmount`, `Rd: Dst<4>`, `sr_type: ShiftType`, `Rm: Src<4>` |
| BIC (immediate) | T1 `i:imm3:imm8: ModImm`, `S: SBit`, `Rn: Src<4>`, `Rd: Dst<4>` |
| BIC (register) | T1 `Rm: Src<3>`, `Rdn: SrcDst<3>`; T2 `S: SBit`, `Rn: Src<4>`, `z: ShouldBe<0>`, `imm3:imm2: ShiftAmount`, `Rd: Dst<4>`, `sr_type: ShiftType`, `Rm: Src<4>` |
| ORR (immediate) | T1 `i:imm3:imm8: ModImm`, `S: SBit`, `Rn: Src<4>`, `Rd: Dst<4>` |
| ORR (register) | T1 `Rm: Src<3>`, `Rdn: SrcDst<3>`; T2 `S: SBit`, `Rn: Src<4>`, `z: ShouldBe<0>`, `imm3:imm2: ShiftAmount`, `Rd: Dst<4>`, `sr_type: ShiftType`, `Rm: Src<4>` |
| ORN (immediate) | T1 `i:imm3:imm8: ModImm`, `S: SBit`, `Rn: Src<4>`, `Rd: Dst<4>` |
| ORN (register) | T1 `S: SBit`, `Rn: Src<4>`, `z: ShouldBe<0>`, `imm3:imm2: ShiftAmount`, `Rd: Dst<4>`, `sr_type: ShiftType`, `Rm: Src<4>` |
| EOR (immediate) | T1 `i:imm3:imm8: ModImm`, `S: SBit`, `Rn: Src<4>`, `Rd: Dst<4>` |
| EOR (register) | T1 `Rm: Src<3>`, `Rdn: SrcDst<3>`; T2 `S: SBit`, `Rn: Src<4>`, `z: ShouldBe<0>`, `imm3:imm2: ShiftAmount`, `Rd: Dst<4>`, `sr_type: ShiftType`, `Rm: Src<4>` |
| MVN (immediate) | T1 `i:imm3:imm8: ModImm`, `S: SBit`, `Rd: Dst<4>` |
| MVN (register) | T1 `Rm: Src<3>`, `Rd: Dst<3>`; T2 `S: SBit`, `z: ShouldBe<0>`, `imm3:imm2: ShiftAmount`, `Rd: Dst<4>`, `sr_type: ShiftType`, `Rm: Src<4>` |
| TST (immediate) | T1 `i:imm3:imm8: ModImm`, `Rn: Src<4>` |
| TST (register) | T1 `Rm: Src<3>`, `Rn: Src<3>`; T2 `Rn: Src<4>`, `z: ShouldBe<0>`, `imm3:imm2: ShiftAmount`, `sr_type: ShiftType`, `Rm: Src<4>` |
| TEQ (immediate) | T1 `i:imm3:imm8: ModImm`, `Rn: Src<4>` |
| TEQ (register) | T1 `Rn: Src<4>`, `z: ShouldBe<0>`, `imm3:imm2: ShiftAmount`, `sr_type: ShiftType`, `Rm: Src<4>` |

### `memory.rs`

| Instruction | Encodings and their fields |
|---|---|
| LDR (immediate) | T1 `imm5: Imm<5>`, `Rn: Base<3>`, `Rt: Dst<3>`; T2 `Rt: Dst<3>`, `imm8: Imm<8>`; T3 `Rn: Base<4>`, `Rt: DstPc`, `imm12: Imm<12>`; T4 `Rn: WbBase<4>`, `Rt: DstPc`, `P: Flag`, `U: Flag`, `W: Flag`, `imm8: Imm<8>` |
| LDR (literal) | T1 `Rt: Dst<3>`, `imm8: Imm<8>`; T2 `U: Flag`, `Rt: DstPc`, `imm12: Imm<12>` |
| LDR (register) | T1 `Rm: Index<3>`, `Rn: Base<3>`, `Rt: Dst<3>`; T2 `Rn: Base<4>`, `Rt: DstPc`, `imm2: Imm<2>`, `Rm: Index<4>` |
| LDRB (immediate) | T1 `imm5: Imm<5>`, `Rn: Base<3>`, `Rt: Dst<3>`; T2 `Rn: Base<4>`, `Rt: Dst<4>`, `imm12: Imm<12>`; T3 `Rn: WbBase<4>`, `Rt: Dst<4>`, `P: Flag`, `U: Flag`, `W: Flag`, `imm8: Imm<8>` |
| LDRB (literal) | T1 `U: Flag`, `Rt: Dst<4>`, `imm12: Imm<12>` |
| LDRB (register) | T1 `Rm: Index<3>`, `Rn: Base<3>`, `Rt: Dst<3>`; T2 `Rn: Base<4>`, `Rt: Dst<4>`, `imm2: Imm<2>`, `Rm: Index<4>` |
| LDRH (immediate) | T1 `imm5: Imm<5>`, `Rn: Base<3>`, `Rt: Dst<3>`; T2 `Rn: Base<4>`, `Rt: Dst<4>`, `imm12: Imm<12>`; T3 `Rn: WbBase<4>`, `Rt: Dst<4>`, `P: Flag`, `U: Flag`, `W: Flag`, `imm8: Imm<8>` |
| LDRH (literal) | T1 `U: Flag`, `Rt: Dst<4>`, `imm12: Imm<12>` |
| LDRH (register) | T1 `Rm: Index<3>`, `Rn: Base<3>`, `Rt: Dst<3>`; T2 `Rn: Base<4>`, `Rt: Dst<4>`, `imm2: Imm<2>`, `Rm: Index<4>` |
| LDRSB (immediate) | T1 `Rn: Base<4>`, `Rt: Dst<4>`, `imm12: Imm<12>`; T2 `Rn: WbBase<4>`, `Rt: Dst<4>`, `P: Flag`, `U: Flag`, `W: Flag`, `imm8: Imm<8>` |
| LDRSB (literal) | T1 `U: Flag`, `Rt: Dst<4>`, `imm12: Imm<12>` |
| LDRSB (register) | T1 `Rm: Index<3>`, `Rn: Base<3>`, `Rt: Dst<3>`; T2 `Rn: Base<4>`, `Rt: Dst<4>`, `imm2: Imm<2>`, `Rm: Index<4>` |
| LDRSH (immediate) | T1 `Rn: Base<4>`, `Rt: Dst<4>`, `imm12: Imm<12>`; T2 `Rn: WbBase<4>`, `Rt: Dst<4>`, `P: Flag`, `U: Flag`, `W: Flag`, `imm8: Imm<8>` |
| LDRSH (literal) | T1 `U: Flag`, `Rt: Dst<4>`, `imm12: Imm<12>` |
| LDRSH (register) | T1 `Rm: Index<3>`, `Rn: Base<3>`, `Rt: Dst<3>`; T2 `Rn: Base<4>`, `Rt: Dst<4>`, `imm2: Imm<2>`, `Rm: Index<4>` |
| STR (immediate) | T1 `imm5: Imm<5>`, `Rn: Base<3>`, `Rt: Src<3>`; T2 `Rt: Src<3>`, `imm8: Imm<8>`; T3 `Rn: Base<4>`, `Rt: Src<4>`, `imm12: Imm<12>`; T4 `Rn: WbBase<4>`, `Rt: Src<4>`, `P: Flag`, `U: Flag`, `W: Flag`, `imm8: Imm<8>` |
| STR (register) | T1 `Rm: Index<3>`, `Rn: Base<3>`, `Rt: Src<3>`; T2 `Rn: Base<4>`, `Rt: Src<4>`, `imm2: Imm<2>`, `Rm: Index<4>` |
| STRB (immediate) | T1 `imm5: Imm<5>`, `Rn: Base<3>`, `Rt: Src<3>`; T2 `Rn: Base<4>`, `Rt: Src<4>`, `imm12: Imm<12>`; T3 `Rn: WbBase<4>`, `Rt: Src<4>`, `P: Flag`, `U: Flag`, `W: Flag`, `imm8: Imm<8>` |
| STRB (register) | T1 `Rm: Index<3>`, `Rn: Base<3>`, `Rt: Src<3>`; T2 `Rn: Base<4>`, `Rt: Src<4>`, `imm2: Imm<2>`, `Rm: Index<4>` |
| STRH (immediate) | T1 `imm5: Imm<5>`, `Rn: Base<3>`, `Rt: Src<3>`; T2 `Rn: Base<4>`, `Rt: Src<4>`, `imm12: Imm<12>`; T3 `Rn: WbBase<4>`, `Rt: Src<4>`, `P: Flag`, `U: Flag`, `W: Flag`, `imm8: Imm<8>` |
| STRH (register) | T1 `Rm: Index<3>`, `Rn: Base<3>`, `Rt: Src<3>`; T2 `Rn: Base<4>`, `Rt: Src<4>`, `imm2: Imm<2>`, `Rm: Index<4>` |
| LDRD (immediate) | T1 `P: Flag`, `U: Flag`, `W: Flag`, `Rn: WbBase<4>`, `Rt: Dst<4>`, `Rt2: Dst<4>`, `imm8: Imm<8>` |
| LDRD (literal) | T1 `P: Flag`, `U: Flag`, `W: Flag`, `Rt: Dst<4>`, `Rt2: Dst<4>`, `imm8: Imm<8>` |
| STRD (immediate) | T1 `P: Flag`, `U: Flag`, `W: Flag`, `Rn: WbBase<4>`, `Rt: Src<4>`, `Rt2: Src<4>`, `imm8: Imm<8>` |
| LDM, LDMIA, LDMFD | T1 `Rn: WbBase<3>`, `register_list: RegList<8>`; T2 `W: Flag`, `Rn: WbBase<4>`, `P: Flag`, `M: Flag`, `z: ShouldBe<0>`, `register_list: RegList<13>`; T3 `P: Flag`, `register_list: RegList<8>` |
| LDMDB, LDMEA | T1 `W: Flag`, `Rn: WbBase<4>`, `P: Flag`, `M: Flag`, `z: ShouldBe<0>`, `register_list: RegList<13>` |
| STM, STMIA, STMEA | T1 `Rn: WbBase<3>`, `register_list: RegList<8>`; T2 `W: Flag`, `Rn: WbBase<4>`, `z1: ShouldBe<0>`, `M: Flag`, `z2: ShouldBe<0>`, `register_list: RegList<13>` |
| STMDB, STMFD | T1 `W: Flag`, `Rn: WbBase<4>`, `z1: ShouldBe<0>`, `M: Flag`, `z2: ShouldBe<0>`, `register_list: RegList<13>`; T2 `M: Flag`, `register_list: RegList<8>` |
| PLD (literal) | T1 `U: Flag`, `z: ShouldBe<0>`, `imm12: Imm<12>` |
| PLD, PLDW (immediate) | T1 `W: Flag`, `Rn: Base<4>`, `imm12: Imm<12>`; T2 `W: Flag`, `Rn: Base<4>`, `imm8: Imm<8>` |
| PLD, PLDW (register) | T1 `W: Flag`, `Rn: Base<4>`, `shift: Imm<2>`, `Rm: Index<4>` |
| PLI (immediate, literal) | T1 `Rn: Base<4>`, `imm12: Imm<12>`; T2 `Rn: Base<4>`, `imm8: Imm<8>`; T3 `U: Flag`, `imm12: Imm<12>` |
| PLI (register) | T1 `Rn: Base<4>`, `imm2: Imm<2>`, `Rm: Index<4>` |
| Reserved hint | T1 `hint: Hint`; T2 `z1: ShouldBe<0b1111>`, `z2: ShouldBe<0>`, `z3: ShouldBe<0>`, `hint: Hint`; REGISTER `Rn: Base<4>`, `imm2: Imm<2>`, `Rm: Index<4>`; NEGATIVE `Rn: Base<4>`, `imm8: Imm<8>`; POSITIVE `Rn: Base<4>`, `imm12: Imm<12>`; LITERAL `U: Flag`, `imm12: Imm<12>` |
| LDRT | T1 `Rn: Base<4>`, `Rt: DstPc`, `imm8: Imm<8>` |
| LDRBT | T1 `Rn: Base<4>`, `Rt: Dst<4>`, `imm8: Imm<8>` |
| LDRHT | T1 `Rn: Base<4>`, `Rt: Dst<4>`, `imm8: Imm<8>` |
| LDRSBT | T1 `Rn: Base<4>`, `Rt: Dst<4>`, `imm8: Imm<8>` |
| LDRSHT | T1 `Rn: Base<4>`, `Rt: Dst<4>`, `imm8: Imm<8>` |
| STRT | T1 `Rn: Base<4>`, `Rt: Src<4>`, `imm8: Imm<8>` |
| STRBT | T1 `Rn: Base<4>`, `Rt: Src<4>`, `imm8: Imm<8>` |
| STRHT | T1 `Rn: Base<4>`, `Rt: Src<4>`, `imm8: Imm<8>` |

### `multiply.rs`

| Instruction | Encodings and their fields |
|---|---|
| MLA | T1 `Rn: Src<4>`, `Ra: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| MLS | T1 `Rn: Src<4>`, `Ra: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| UMULL | T1 `Rn: Src<4>`, `RdLo: Dst<4>`, `RdHi: Dst<4>`, `Rm: Src<4>` |
| UMLAL | T1 `Rn: Src<4>`, `RdLo: SrcDst<4>`, `RdHi: SrcDst<4>`, `Rm: Src<4>` |
| SMULL | T1 `Rn: Src<4>`, `RdLo: Dst<4>`, `RdHi: Dst<4>`, `Rm: Src<4>` |
| SMLAL | T1 `Rn: Src<4>`, `RdLo: SrcDst<4>`, `RdHi: SrcDst<4>`, `Rm: Src<4>` |
| UDIV | T1 `Rn: Src<4>`, `z: ShouldBe<0b1111>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| SDIV | T1 `Rn: Src<4>`, `z: ShouldBe<0b1111>`, `Rd: Dst<4>`, `Rm: Src<4>` |

### `packing.rs`

| Instruction | Encodings and their fields |
|---|---|
| PKHBT, PKHTB | T1 `Rn: Src<4>`, `z: ShouldBe<0>`, `imm3:imm2: Imm<5>`, `Rd: Dst<4>`, `tb: Flag`, `Rm: Src<4>` |
| SXTB16 | T1 `Rd: Dst<4>`, `z: ShouldBe<0>`, `rotate: Rotate`, `Rm: Src<4>` |
| UXTB16 | T1 `Rd: Dst<4>`, `z: ShouldBe<0>`, `rotate: Rotate`, `Rm: Src<4>` |
| SXTAB16 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `z: ShouldBe<0>`, `rotate: Rotate`, `Rm: Src<4>` |
| UXTAB16 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `z: ShouldBe<0>`, `rotate: Rotate`, `Rm: Src<4>` |

### `saturate.rs`

| Instruction | Encodings and their fields |
|---|---|
| SSAT | T1 `z1: ShouldBe<0>`, `sh: Flag`, `Rn: Src<4>`, `imm3:imm2: Imm<5>`, `Rd: Dst<4>`, `z2: ShouldBe<0>`, `sat_imm: Imm<5>` |
| USAT | T1 `z1: ShouldBe<0>`, `sh: Flag`, `Rn: Src<4>`, `imm3:imm2: Imm<5>`, `Rd: Dst<4>`, `z2: ShouldBe<0>`, `sat_imm: Imm<5>` |
| SSAT16 | T1 `z1: ShouldBe<0>`, `Rn: Src<4>`, `Rd: Dst<4>`, `z2: ShouldBe<0b00>`, `sat_imm: Imm<4>` |
| USAT16 | T1 `z1: ShouldBe<0>`, `Rn: Src<4>`, `Rd: Dst<4>`, `z2: ShouldBe<0b00>`, `sat_imm: Imm<4>` |
| QADD | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| QDADD | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| QSUB | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| QDSUB | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |

### `simd.rs`

| Instruction | Encodings and their fields |
|---|---|
| SEL | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| USAD8 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| USADA8 | T1 `Rn: Src<4>`, `Ra: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| SADD8 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| SADD16 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| SSUB8 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| SSUB16 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| SASX | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| SSAX | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| QADD8 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| QADD16 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| QSUB8 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| QSUB16 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| QASX | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| QSAX | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| SHADD8 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| SHADD16 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| SHSUB8 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| SHSUB16 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| SHASX | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| SHSAX | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| UADD8 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| UADD16 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| USUB8 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| USUB16 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| UASX | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| USAX | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| UQADD8 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| UQADD16 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| UQSUB8 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| UQSUB16 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| UQASX | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| UQSAX | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| UHADD8 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| UHADD16 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| UHSUB8 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| UHSUB16 | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| UHASX | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |
| UHSAX | T1 `Rn: Src<4>`, `Rd: Dst<4>`, `Rm: Src<4>` |

### `sync.rs`

| Instruction | Encodings and their fields |
|---|---|
| LDREX | T1 `Rn: Base<4>`, `Rt: Dst<4>`, `z: ShouldBe<0b1111>`, `imm8: Imm<8>` |
| STREX | T1 `Rn: Base<4>`, `Rt: Src<4>`, `Rd: Dst<4>`, `imm8: Imm<8>` |
| CLREX | T1 `z1: ShouldBe<0b1111>`, `z2: ShouldBe<0>`, `z3: ShouldBe<0b1111>`, `z4: ShouldBe<0b1111>` |
| LDREXB | T1 `Rn: Base<4>`, `Rt: Dst<4>`, `z1: ShouldBe<0b1111>`, `z2: ShouldBe<0b1111>` |
| LDREXH | T1 `Rn: Base<4>`, `Rt: Dst<4>`, `z1: ShouldBe<0b1111>`, `z2: ShouldBe<0b1111>` |
| LDA | T1 `Rn: Base<4>`, `Rt: Dst<4>`, `z1: ShouldBe<0b1111>`, `z2: ShouldBe<0b1111>` |
| LDAB | T1 `Rn: Base<4>`, `Rt: Dst<4>`, `z1: ShouldBe<0b1111>`, `z2: ShouldBe<0b1111>` |
| LDAH | T1 `Rn: Base<4>`, `Rt: Dst<4>`, `z1: ShouldBe<0b1111>`, `z2: ShouldBe<0b1111>` |
| LDAEX | T1 `Rn: Base<4>`, `Rt: Dst<4>`, `z1: ShouldBe<0b1111>`, `z2: ShouldBe<0b1111>` |
| LDAEXB | T1 `Rn: Base<4>`, `Rt: Dst<4>`, `z1: ShouldBe<0b1111>`, `z2: ShouldBe<0b1111>` |
| LDAEXH | T1 `Rn: Base<4>`, `Rt: Dst<4>`, `z1: ShouldBe<0b1111>`, `z2: ShouldBe<0b1111>` |
| STL | T1 `Rn: Base<4>`, `Rt: Src<4>`, `z1: ShouldBe<0b1111>`, `z2: ShouldBe<0b1111>` |
| STLB | T1 `Rn: Base<4>`, `Rt: Src<4>`, `z1: ShouldBe<0b1111>`, `z2: ShouldBe<0b1111>` |
| STLH | T1 `Rn: Base<4>`, `Rt: Src<4>`, `z1: ShouldBe<0b1111>`, `z2: ShouldBe<0b1111>` |
| STREXB | T1 `Rn: Base<4>`, `Rt: Src<4>`, `z: ShouldBe<0b1111>`, `Rd: Dst<4>` |
| STREXH | T1 `Rn: Base<4>`, `Rt: Src<4>`, `z: ShouldBe<0b1111>`, `Rd: Dst<4>` |
| STLEX | T1 `Rn: Base<4>`, `Rt: Src<4>`, `z: ShouldBe<0b1111>`, `Rd: Dst<4>` |
| STLEXB | T1 `Rn: Base<4>`, `Rt: Src<4>`, `z: ShouldBe<0b1111>`, `Rd: Dst<4>` |
| STLEXH | T1 `Rn: Base<4>`, `Rt: Src<4>`, `z: ShouldBe<0b1111>`, `Rd: Dst<4>` |

### `system.rs`

| Instruction | Encodings and their fields |
|---|---|
| MRS | T1 `z1: ShouldBe<0>`, `z2: ShouldBe<0b1111>`, `z3: ShouldBe<0>`, `Rd: Dst<4>`, `SYSm: SysM` |
| MSR (register) | T1 `z1: ShouldBe<0>`, `Rn: Src<4>`, `z2: ShouldBe<0>`, `mask: MsrMask`, `z3: ShouldBe<0b00>`, `SYSm: SysM` |
| CPS | T1 `im: Flag`, `z: ShouldBe<0b00>`, `I: Flag`, `F: Flag` |
| SVC | T1 `imm8: Imm<8>` |
| SEV | T1 none; T2 `z1: ShouldBe<0b1111>`, `z2: ShouldBe<0>`, `z3: ShouldBe<0>` |
| WFE | T1 none; T2 `z1: ShouldBe<0b1111>`, `z2: ShouldBe<0>`, `z3: ShouldBe<0>` |
| WFI | T1 none; T2 `z1: ShouldBe<0b1111>`, `z2: ShouldBe<0>`, `z3: ShouldBe<0>` |
| NOCP | T1 `o: Opaque<1>`, `b: Opaque<1>`, `rest: Opaque<8>`, `hw2: Opaque<16>`; T2 `o: Opaque<1>`, `rest: Opaque<8>`, `hw2: Opaque<16>` |

## The helpers
The helpers of `descriptions/helpers.rs` move onto the types that hold their argument, or stay where no field does.
Their tests in `descriptions/tests.rs` move with them.

| Helper | Uses | Goes to | Why |
|---|---|---|---|
| `t32_expand_imm_c` | 2 | `ModImm::expand_c` | its argument is a `ModImm` |
| `t32_expand_imm` | 4 | `ModImm::expand` | its argument is a `ModImm` |
| `decode_imm_shift` | 5 | `ShiftType::decode(self, ShiftAmount)` | the two fields of an immediate shift |
| `setflags` | 11 | `SBit::setflags` | see below |
| `sp_or_pc` | 8 | a method of the 4-bit register types | a check of the register's number |
| `not_pc` | 23 | a method of the 4-bit register types | a check of the register's number |
| `not_sp_or_pc` | 38 | a method of the 4-bit register types, one register at a time | one call's registers have different types (`Dst<4>`, `Src<4>`) |
| `low` | 24 | the register types of width 3, which give `RegNotPc` without a check | 3 bits are never the pc |
| `destination` | 4 | `DstPc`, `SrcDstPc` | their write may be the pc |
| `sign_extend` | 4 | stays a free function | B T3, B T4, and BL assemble their offset from split fields; `BranchOffset` calls it too |
| `SP`, `LR` | 53 | stay constants | no field holds them |

The 4-bit register types share their methods through one trait of sim-isa-armv8m, each type implementing it.

`setflags` isn't a method of `Flag`. `SetFlags::Always` and `SetFlags::Never` are the S bit's meaning only; `Flag`
is also P, U, W, H, N, M, R, I, F, `im`, `sh`, `tb`, CBZ's `op`, J1, J2, and the branches' S, the offset's sign, and
`setflags` on any of them would compile and mean nothing. `SBit` is the S bit of the 29 data-processing encodings,
and B's S is a `Flag`.

## Fields no kind of the note fits
The note's kinds hold all but these, each with its proposal:
- **The amount of an immediate shift**, 19 fields: `ShiftAmount`. The note's `Shift` can't be one field
  ([Joins](#joins)).
- **The type of a shift by register**, MOVS T2's `sr_type`: `RegShiftType`, an own-value type. `DecodeRegShift` has
  no RRX, and the rule gives `Values(&[0, 1, 2, 3])`, not `Shift`.
- **The S bit**, 29 fields: `SBit` ([The helpers](#the-helpers)).
- **Registers of two roles beyond ADD's `Rdn`**: `SrcDst<N>` for `Rdn`, `Rdm`, the accumulating `RdLo` and `RdHi`, and
  `Rd` of MOVT, BFI, and BFC; `WbBase<N>` for a base with writeback (a `W` bit, or LDM T1 and STM T1); `DstPc` for the
  `Rt` of LDR (immediate) T3 and T4, LDR (literal) T2, LDR (register) T2, and LDRT, and for MOV (register) T1's
  `D:Rd`; `SrcDstPc` for ADD (register) T2's `DN:Rdn` and ADD (SP plus register) T1's `DM:Rdm`.
- **CLZ's, RBIT's, and REV's copy of Rm**, `Rm2`: `Src<4>`. The rule's function checks that it equals Rm.
- **The list's P and M bits**: `Flag` ([Joins](#joins)).

## Roles against the rules
The unit test of 3a checks each register type's role against the rule of its encoding, and the table agrees on all
309: `Base<N>` and `WbBase<N>` are the rule's `roles.base`, `Index<N>` its `roles.index`, `Target` its
`roles.target`. The `SrcDst<N>` types and a store's `Rt` are its `.reads(..)`, and `DstPc` and `SrcDstPc` its
`.pc(..)`. CLREX's `ANYWHERE` names a base `n` that CLREX hasn't; it's the monitor's role.

## Open point for the human
- **`BarrierOption` maps to `Imm`** in 3a, so `inputs/` stays byte-identical. Whether it gets values of its own is a
  decision for 3c, where it would change the inputs of DMB, DSB, and ISB.

## Decisions
- Types follow the rules' letters, never a value the rules split. Why: the unit test of 3a compares each field with
  one rule letter, and `inputs/` stays byte-identical.
- A register type takes its width, `Src<3>` and `Src<4>`, as `Imm<N>` does. Why: the human's choice; `Src<3>` is
  never the pc, so it gives `RegNotPc` where `Src<4>` gives `Reg`.
- An own-value type lists no values; the unit test enumerates them from the decoder. Why: a list in the type would
  copy the rules' list, and the test would compare a list with itself.
