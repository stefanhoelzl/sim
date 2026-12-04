# Gaps found by the mutation rounds on sim-isa-armv8m (720e4929e)

## Round 1 (shard 0/4): 58 missed, 40 equivalent
Need a unit test in the crate:
- translate/mod.rs:627:46 `&`->`|` in earlier_keys: a state with T=0 resumes inside a cached T=1 block. Test: stop mid-block, clear T, run: INVSTATE.
- translate/mod.rs:476:35 `&&`->`||` in Item::most: assert BlockCycles of an LDR-last and a B-last block.
- translate/mod.rs:500:13 the Resolved arm of `written`: a NOP-resolved flag setter after dropped flags; in translate/tests/stops.rs with RESOLUTIONS' Nop.
Caught by other crates (checked): mod.rs:96:24 x2, 627:51, 627:46 `^`, 402 x2, 413:40 (sim-engine); arith.rs:459 x2, 83 x2, 399:21 (sim-vectors rules).
To confirm with other crates' tests: arith.rs:315:49, 647:54 (sim-vectors), mod.rs:429 guard false (sim-engine stops.rs:221; also a unit test here).

## Round 2 (shard 1/4): 63 missed, 46 equivalent
Need a unit test in the crate:
- dsp_multiply.rs:113, 142, 371, 398, 537, 562, 600: Mark::Dsp dropped. Test over every encoding: without DSP, UNDEFINSTR iff on DDI0553 §C1.3.3's DSP list (from the manual, not the code).
- data.rs:532:65 `&`, 532:60 `>>`: `MOV.W sp, r0, LSL #1` (EA4F 0D40) is Unpredictable [§C2.4.120 p.743].
Caught by other crates (checked): helpers.rs:66 x2, logic.rs:66 `false`, 72 `false` (sim-vectors rules).
To confirm with other crates' tests, else a unit test: dsp_multiply.rs:537, 562, 600 (SameRdLoRdHi), logic.rs:66:18, 72:14, data.rs:600:33 (`MUL r0, sp, r1` FB0D F001), 535:34 (`MOVS.W r0, sp`).

## Round 3 (shard 2/4): 20 missed, 16 equivalent
Caught by sim-vectors' rules test (read, not run), each with a unit-test row for this crate if the run says otherwise:
- memory.rs:97:49 guard true: `LDRB.W r0, [r1, #4]!` F811 0F04 has no case [§C2.4.81 p.675].
- memory.rs:1150:34 `&&`->`||`: `LDM.W r1!, {r2, r3}` E8B1 000C has no case [§C2.4.76 p.659].
- memory.rs:1373:48 `&`->`|`: `STM r1!, {r0}` C101 has no case [§C2.4.222 p.905].
- logic.rs:515:25 `||`->`&&`: `TST.W sp, #1` F01D 0F01 is Unpredictable [§C2.4.252 p.961].
Dead code (no mutant gap): memory.rs:283-285 (Rt 15 rejected earlier by Load::narrow); memory.rs:1091 with 1058 (LdrdLit's offset held twice).

## Round 4 (shard 3/4): 66 missed, 19 equivalent
Under round 2's DSP gap (10): packing.rs:18, 19, 68, 173, 199, 225, 252; saturate.rs:267; simd.rs:415, 440.
Under round 2's SameRdLoRdHi (3): multiply.rs:206 UMLAL FBE2 0003, 231 SMULL FB82 0003, 256 SMLAL FBC2 0003.
Caught by sim-engine kept.rs (4): emitter.rs:114 x3, flags.rs:101 None.
To confirm with sim-engine's cut tests (23), each with a fallback unit test: resume ITSTATE emitter.rs:117 x4, 118 x3,
198 x3 (round trip of boundary and resumed); resume flags flags.rs:101 Some, 101:74, 108:51, 112:40; IT condition from
host flags flags.rs:451, 452, 469, 474 (MOVS r0,#0; IT NE; MOVNE r1,#1 / CMP; IT CS, IT HI); stops that don't end a
block system.rs:468, 545, 588, 623 (ADDS r0,#1; WFI; MOVS r0,#0); join's IT word emitter.rs:668:43 (IT EQ; LDREQ; NOP).
Need a unit test (6): system.rs:265:34 MSR APSR_nzcvq without DSP F380 8800 is Instruction [§C2.4.126 p.762];
emitter.rs:314:22 ADDS; MLA r3,r1,r8,r9 FB01 9308; ADCS [§C2.4.117]; memory.rs:80:44 STR into a read-only region larger
than every read-write one faults ReadOnly; memory.rs:268:29 UnalignedPcLoad resolved by a custom table (Nop, Undefined);
memory.rs:308, 309 LDRSB/LDRSH sign-extend on the slow path [§C2.4.94] (or a vector base level in low RAM).
Backlog (1): emitter.rs:282:21, an ITSTATE with IT[3:0] 0 and IT[7:5] not 0, which nothing produces.
