# Feature 9: the translator's mutant gaps

Status: done (36156a1ea, gate passed). Agreed by the human (2026-12-04): unit tests for what a regular cargo-mutants run on sim-isa-armv8m leaves, and
its dead code. Milestone: [fast-tests](README.md).

## Goal
cargo-mutants 27.1.0 on sim-isa-armv8m at 720e4929e, four shards with the crate's own tests, made 2953 mutants: 1310
caught, 207 missed, 1436 unviable. The 207 again with the tests of sim-isa-armv8m, sim-engine, sim-vectors, and
sim-model-cortex-m: 56 caught, 151 missed (spikes/mutants-isa/still-missed.txt). Reviewers judged each one
(spikes/mutants-isa/judged.md): 121 equivalent, with a reason each. Done when a unit test of the crate catches each
mutant below, the dead code is gone, a run of exactly these mutants with the four crates' tests shows each caught, and
`./x gate` passes.

## The gaps, each a unit test in sim-isa-armv8m (expected values from DDI0553 rB.z, never from a run)
1. The DSP mark (14 mutants: dsp_multiply.rs:113, 142, 371, 398; packing.rs:18, 19, 68, 173, 199, 225, 252;
   saturate.rs:267; simd.rs:415, 440): one test per encoding of the tables, from the existing ENCODINGS list: without
   the DSP extension, an encoding raises UNDEFINSTR if and only if its instruction is on DDI0553 §C1.3.3's list of DSP
   instructions, a list written from the manual, not from the code.
2. A stop ends its block (system.rs:468 CPS, :545 SEV, :588 WFE, :623 WFI): `ADDS r0, #1; <stop>; MOVS r0, #0` stops
   after the stop with ADDS's N and Z.
3. MSR without DSP (system.rs:265:34): `MSR APSR_nzcvq, r0` (F380 8800) is an instruction [§C2.4.126 p.762].
4. MOV (register) T3 (data.rs:532:60): `MOV.W sp, r0, LSL #1` (EA4F 0D40) is UNPREDICTABLE [§C2.4.120 p.743].
5. A resume's ITSTATE (emitter.rs:117:33 `|`, 118:30, 198:30): a round trip of `boundary` and `resumed`: a known K sets
   ITSTATE K, an unknown one leaves it.
6. MLA with the flags in host registers (emitter.rs:314:22): `ADDS r0, #1; MLA r3, r1, r8, r9; ADCS r4, r4` gives
   R3 = R9 + R1 x R8 [§C2.4.117].
7. Sign extension on the slow path (translate/memory.rs:308, 309): LDRSB of 0x80 and LDRSH of 0x8000 from a second
   read-write region [§C2.4.94, §C2.4.98].
8. A region's fast path (translate/memory.rs:80:44): with a read-only region larger than every read-write one, a STR
   into it faults ReadOnly.
9. A block's bound and a NOP resolution (translate/mod.rs:476:35, :500:13): the BlockCycles of an LDR-last and a B-last
   block; a NOP-resolved flag setter after dropped flags, in translate/tests/stops.rs with a Nop resolution.

## Dead code
translate's memory.rs:283-285 (Rt 15 is rejected earlier by `Load::narrow`); memory.rs:1091 with 1058 (LDRD
(literal)'s offset held twice: once).

## Backlog
emitter.rs:282:21: differs only for an ITSTATE with IT[3:0] 0 and IT[7:5] not 0, which no instruction produces.

## Decisions while building (the human, 2026-12-04)
- LDRD (literal)'s offset is held once by reworking `Dual` so that the literal form carries no `Address`; STRD's and
  LDRD (immediate)'s second copy (their `Base` beside the address) go the same way. No behavior changes: the ISA
  vectors and the translator tests show it; the translator runs +0.10 % of its instructions over the 20 benchmarks
  (from +0.14 % on ud to -0.10 % on qrduino) once `Indexed` is the one type of the immediate address (the diff read),
  the generated code unchanged; the human accepted it, numbers rewritten.
- The DSP list comes from the 69 encodings §C2.4 marks "Armv8-M DSP Extension only" (decode `if !HaveDSPExt() then
  UNDEFINED`, §C2.4.138 p.785 to §C2.4.293 p.1010); "§C1.3.3 p.463" in lib.rs:102, translate/effects.rs:104, and
  translate/mod.rs is corrected to that.
- Gap 2's program ends with `CMP r0, #0` [§C2.4.40 p.600], not `MOVS r0, #0`: MOVS leaves C and V live, so ADDS's
  flags stayed in EFLAGS and the SEV and WFI mutants passed. Gap 4's decode rule is on p.744.
