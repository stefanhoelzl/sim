# Spike: native paths for FP operations

Status: done (2026-12-30), on feature 6's code (2a5f265e9). Its code was throwaway; feature 7 builds it anew.
Milestone: [floating point](../README.md#native-paths).

**The three groups VFMA, VMUL, and VADD with their variants reach the target:** the three arithmetic kernels take 0.40
to 0.61 of QEMU's time. Every FP operation has a native path that agrees with the soft float bit for bit; with all of
them the kernels take 0.27 to 0.43 of it. A guard on FPSCR and the result is enough: no operand needs a test while
FPSCR.FZ is 0.

```text
 hot   FPSCR & (RMode | FZ | IXC) == IXC ? ──no──────────────────────────┐
       SSE operation ; result finite and above FLT_MIN ? ──no──┐         │
       store S[d]  ◄──────────┬──────────────┬─────────────┐   │         │
 cold                         │              │             │   ▼         ▼
       a zero result of a zero operand ──────┘             │   zero?     FZ 1 alone: operands not subnormal,
       the agreed guard's own operation, FZ 1 ─────────────┘   │ no      then the operation again ; else
       the soft float ◄────────────────────────────────────────┴─────────┘
```

## The wall time
Seconds of the window on the reference build's ELF files, the median of 7 interleaved runs, the least and the most in
parentheses. The 1-minute load was 2.0 to 3.3, the platform profile `balanced`, on mains power. The target's runs had a
quiet machine and `performance`, where sim took 3.035, 1.952, and 2.050 s: today's row is 5 to 8 % slower here.

| Form | Filter | Control | Matrix | Switch |
|---|---|---|---|---|
| **target** | **0.545** | **0.576** | **0.589** | 2.418 |
| today | 3.266 (3.212 to 3.392) | 2.051 (2.036 to 2.081) | 2.192 (2.187 to 2.288) | 0.112 |
| three groups | 0.219 (0.213 to 0.222) | 0.256 (0.255 to 0.262) | 0.362 (0.360 to 0.370) | 0.046 |
| every operation | 0.218 (0.216 to 0.221) | 0.154 (0.150 to 0.160) | 0.252 (0.248 to 0.255) | 0.046 |
| and S registers in xmm | 0.141 (0.139 to 0.142) | 0.111 (0.110 to 0.114) | 0.247 (0.245 to 0.253) | 0.045 |
| every one, a host without FMA, VFMA soft | 2.670 | 1.076 | 2.041 | 0.066 |
| the same, VFMA by double precision | 0.361 (0.358 to 0.372) | 0.239 (0.236 to 0.243) | 0.450 (0.443 to 0.457) | 0.046 |
| VFMA alone; VFMA and VMUL | 0.706; 0.220 | 1.143; 0.599 | 0.377; 0.362 | 0.090; 0.081 |

The kernels' outputs are the same in each form. Host instructions of the gate's window, by callgrind, today, with the
three groups, and with every operation: 568.8 M, 31.4 M, 31.4 M; 409.4 M, 69.0 M, 35.5 M; 184.8 M, 33.8 M, 26.5 M; and
420.7 M, 222.8 M, 222.8 M.

## 1. The shape of the code
Three guards and three places for the test of FPSCR. Host instructions and cycles of one operation, by `./x perf stat`
on 32 M of them in a loop, the least of 3 runs at a load of 3 to 6. "Chain" feeds each result to the next operation
through the state.

| Guard, FPSCR's test | Instructions VADD, VMUL, VFMA | Cycles alone | Cycles in a chain |
|---|---|---|---|
| soft float | 401, 282, 434 | 135, 96, 125 | 142, 77, 125 |
| agreed, an integer test an operand | 19, 19, 24 | 3.5, 3.6, 4.2 | 13.1, 13.1, 13.4 |
| agreed, operands and result in one vector | 18, 18, 20 | 3.6, 3.7, 4.7 | 13.1, 13.1, 14.0 |
| **FPSCR with FZ, then the result alone** | 11, 11, 12 | 1.9, 2.2, 2.2 | 12.2, 12.2, 13.2 |
| the same, FPSCR's answer in a word of the state | 9, 9, 10 | 2.0, 1.9, 2.2 | 12.1, 12.2, 13.2 |
| the same, no test of FPSCR (unsound) | 7, 7, 8 | 1.9, 1.9, 1.9 | 12.1, 12.2, 13.2 |
| the third, its accumulator in an xmm register | 11, 11, 12 | | 3.1, 3.1, 4.1 |

- **The guard costs nothing in a chain.** The chain's time is the store and the load of the S register, 9 cycles, and
  the operation's 3 or 4. The branches are predicted, so the tests run beside it.
- **The vector's gain is eaten by its inserts.** In the kernels it equals the integer tests: 0.241, 0.281, and 0.399 s
  against 0.240, 0.286, and 0.398, 10 to 12 % behind the third form.
- **The soft float's call goes in a cold path.** In line, behind a jump, the times are within 2 %, and the hot code is
  spread over more cache lines.
- **Bytes** an operation: 69 to 82 hot, in dynasm's long encodings with 32-bit displacements, and 240 to 320 cold,
  against 88 to 90 today.

## 2. The guard is right
`native_right` compares each path with the soft float, result and FPSCR: 84 forms of the operations, each on all pairs
of the 256 exponents with both signs and 8 edge fractions (for three operands, all triples of 224 edge values), with FZ
0 and 1; and on 100 M random cases, 7 of 16 aimed at a border of the range or at a cancellation. **No mismatch** in the
three guards, nor with the state's word. `native_every_value` runs all 2^32 operands of 24 operations of one operand:
none. The 1 306 ISA tests and the 309 exception tests pass with each form, and random programs of FP instructions, 1 000
to 20 000 a form, with IT blocks, VMSR, and accesses, whole and cut at every cycle, end in the same states as with the
soft float.

`native_drops` leaves one condition out and counts the mismatches. Only what the last row names can go:

| Condition | Without it |
|---|---|
| RMode 0 | wrong for every operation that rounds by it |
| IXC 1 | a lost IXC, but for VCVT from fixed point of 16 bits, which is exact |
| FZ 0, or no subnormal operand | wrong with FZ 1: a flushed operand, a lost IDC |
| above the underflow range | a lost UFC: VMUL, VDIV, VFMA, VMLA's product; VADD with FZ 1 alone, its subnormal sums being exact |
| not FLT_MIN itself | a lost UFC: Arm finds an underflow before the rounding (0x00800000 times 0x3F7FFFFF); never in VADD |
| finite | another NaN, or a lost OFC, IOC, or DZC |
| a zero result's operands | a lost UFC for a product or a quotient that underflows to 0; VADD needs none |
| **can go with FZ 0** | **every operand's test:** an infinity or a NaN among them shows in the result, and a subnormal one gives the IEEE result on both sides |

**RMode and IXC once a block isn't worth it.** Without any test (unsound) the kernels take 0.215, 0.252, and 0.348 s
against 0.219, 0.256, and 0.362: at most 4 %. The sound form of one test a block, whose cold path leaves the block
where FPSCR still fails, gives 0.208, 0.256, and 0.364. It would also make a new block at each operation while RMode
isn't 0.

**FZ 1** takes the cold path's second guard: 24 to 29 instructions, 4.5 to 5.4 cycles alone. A guard that tests the
operands in the hot code needs no such path, and is 10 to 12 % slower with FZ 0.

## 3. The target
Reached, by 2.5, 2.2, and 1.6 times with the three groups (filter, control, matrix), and by 2.5, 3.7, and 2.3 with every
operation. The machine wasn't quiet, so `./x bench-reference` still has to confirm it.

## 4. Every operation
All are built and checked. FPSCR's bits are those the path tests; every path but the conversions from integers refuses a
NaN. Instructions and cycles before and after, alone, the soft float's call included; in a chain where measured.

| Operation | SSE | FPSCR | The guard besides | Instructions | Cycles alone | Chain |
|---|---|---|---|---|---|---|
| VADD, VSUB | `addss`, `subss` | RMode, IXC, FZ | finite | 401, 393 → 11 | 135 → 1.9 | 142 → 12 |
| VMUL, VNMUL | `mulss` | the same | in range | 282 → 11, 13 | 96 → 2.2, 2.7 | 77 → 12, 15 |
| VFMA, VFMS, VFNMA, VFNMS | `vfmadd231ss` and the like | the same | in range | 434 → 12 | 125 → 2.2 | 125 → 13 |
| VDIV | `divss` | the same | in range | 344 → 11 | 121 → 3.1 | 116 → 19 |
| VSQRT | `sqrtss` | the same | finite | 345 → 11 | 142 → 5.2 | 146 → 24 |
| VMLA, VMLS, VNMLA, VNMLS | `mulss`, `addss` | the same | product in range, sum finite | 666 → 17 to 19 | 227 → 3.3 | 226 → 12 |
| VCMP, VCMPE | `ucomiss` | FZ | ordered | 89 → 14 | 15 → 3.3 | |
| VMAXNM, VMINNM | `maxss`, `minss` | FZ | ordered; equal ones by AND or OR, cold | 207 → 9 | 36 → 1.9 | 36 → 11 |
| VCVT from an integer | `cvtsi2ss` | RMode, IXC | none | 145 → 7, 8 | 30 → 1.3, 1.8 | |
| VCVT, VCVTR to an integer | `cvttss2si`, `cvtss2si` | IXC, FZ; R: RMode | not saturated | 149 → 9, 10 | 36 → 1.7 | |
| VCVTA, VCVTN, VCVTP, VCVTM | with `roundss` | IXC, FZ | the same | 145 → 9 to 14 | 35 → 1.7 to 2.7 | |
| VCVT with fixed point | with `mulss` by a power of 2 | IXC; to it: FZ | the same | 95 to 150 → 10 to 13 | 26 to 35 → 2.0 to 3.0 | |
| VRINTR, X, Z, N, P, M; A | `roundss` | FZ; R, X: RMode; X: IXC | not a NaN | 149 → 9, 11; 14 | 32 → 1.9; 2.7 | 42 → 12; 19 |
| VCVTB, VCVTT to a half | `vcvtps2ph` | AHP, RMode, IXC, FZ | in range | 165 → 13 | 37 → 2.5 | |
| VCVTB, VCVTT from a half | `vcvtph2ps` | AHP | not a NaN | 102 → 10 | 21 → 2.3 | |

- **Ties away** (VCVTA, VRINTA) have no SSE mode: the path adds the largest value below 0.5 with the operand's sign,
  then truncates. All 2^32 operands agree.
- **In the kernels,** each beside the three groups, 5 runs: VCVT from integers takes the control kernel from 0.261 to
  0.217 s, to integers to 0.219, VCMPE to 0.249. VDIV takes the matrix kernel from 0.373 to 0.290 s, VSQRT to 0.345,
  both to 0.257. The others are in no kernel, so their gain is the table's alone.
- **Why every one:** each is 5 to 15 lines on the common guard. The smallest gain in cycles is VCMP's, 4.7 times.
- **Not built:** VCMP with the VMRS behind it in one, which would save FPSCR's way to the flags.

## 5. FMA and the other CPU features
- **How:** `is_x86_feature_detected!` where the engine tests BMI2 (`crates/sim-engine/src/lib.rs:500`), then a field of
  `Layout`, which the emitter reads. BMI2 doesn't imply FMA: GCC 13 lists `lujiazui` with BMI2 and without AVX, FMA, and
  F16C.
- **Without FMA, double precision is exact too:** the product of two singles fits a double, and the one wrong case, a
  sum that lies on a tie of single precision, shows in its low 29 bits and goes to the soft float. No mismatch in 122 M
  cases for each sign; without that test 350 000. It costs 22 instructions, 3.6 cycles alone and 18 in a chain, and
  **reaches the target on every host**.
- **The tests:** the emitter takes the form as an option, not from the CPU, so one host runs every test in both. The
  spike ran the ISA files and the comparison with the soft float so; TestFloat still tests the soft float alone.
- **Others:** `roundss` needs SSE4.1, the halves F16C and AVX. Without them those operations stay soft.
- **`./x bench`:** callgrind runs the FMA path here. `HOST_FLAGS` (`tools/bench/bench.py:35`) gains `fma`, or the
  numbers would depend on the host.

## 6. MXCSR
- **What the paths need:** round to nearest, FTZ 0, DAZ 0, every exception masked: 0x1F80, a thread's default, which
  Rust assumes for its own floats. The sticky flags don't matter.
- **What holds it:** nothing in the engine, which neither reads nor writes MXCSR. The System V ABI makes a called
  function keep its control bits, so the Rust that a block calls leaves them.
- **Threads:** the code runs on the thread that calls the run, and the engine starts none. A new thread inherits its
  parent's MXCSR (tested), and a host program built with `-ffast-math` may set FTZ and DAZ. The paths then give wrong
  results: with DAZ the recommended guard fails in VADD, VFMA, VMLA, VCMP, VMAXNM, VSQRT, and the directed roundings;
  the agreed one doesn't. With FTZ both fail in VADD.
- **So the engine sets it:** a run reads MXCSR at its start, and where the control bits differ, loads the default and
  puts the old ones back at its end. An `ldmxcsr` before every VADD of a chain cost no measurable cycle; the cost at a
  run's start wasn't measured in the engine.

## 7. S registers in xmm registers
Built for every kernel: a block keeps each native result in one of 13 xmm registers and still stores it, so the state is
whole at every exit.

- **The gain:** 35 % in the filter, 28 % in the control kernel, 2 % in the matrix kernel, whose chain runs from one
  block into the next. The instructions stay the same; the cycles fall, from 932 M to 565 M in the filter.
- **The price:** about 60 lines. The emitter tracks a map of 32 entries; a cold path that calls Rust loads the held
  registers again, so `Cold` carries the map; a conditional body, a boundary, and the FP check empty it. That is a new
  invariant, and each new writer of an S register has to know it.
- **Across blocks,** the matrix kernel's sum could take 4 cycles for 13. By its about 66 M VFMAs, an estimate, that is
  at most 0.15 of its 0.25 s. It needs a map that every block shares, which wasn't tried.

## 8. Block size and translation time
48 of one instruction, the largest block, written into a warm buffer:

| Instruction | Block today | Block native | Stepping today | Stepping native |
|---|---|---|---|---|
| VADD | 4 221 B, 4.4 µs | 14 829 B, 10.1 µs | 18 391 B, 10.0 µs | 28 999 B, 17.5 µs |
| VFMA | 4 317 B, 5.3 µs | 19 197 B, 13.6 µs | 18 487 B, 12.2 µs | 33 367 B, 20.1 µs |
| VFMA by double precision | | 23 805 B, 14.2 µs | | 37 975 B, 21.0 µs |

The buffer holds 262 144 B, and today's largest stepping version takes 162 252. The second guard for FZ 1 is the largest
part of the cold code; one copy of the call for each block would save most of the rest.

## Recommendation
The third guard, FPSCR with FZ tested at each operation and then the result, with FZ 1 and exact zeros in the cold
path; every operation; VFMA by FMA where the host has it, else by double precision. Reason: of the sound forms only
the test once a block is faster, by 5 % in the filter alone. It depends on MXCSR more than the agreed one, which
question 6 covers.

## What the feature changes
Lines at 2a5f265e9; `A` is `crates/sim-arch-armv8m/src`.

- `A/descriptions/fp.rs:712`, `:762`: `SoftFloat` names its native operation. `A/translate/fp.rs:408`: `soft_float`
  writes the path, a module of its own (the spike's `A/translate/native.rs`).
- `A/translate/memory.rs:116`: `Path` gains the slow code. `A/translate/mod.rs:379`: two cold paths for an arithmetic
  instruction, one for the others. The spike counts two for all, so
  `each_fp_instance_does_what_its_effects_say_and_writes_the_cold_paths_counted` fails with it.
- `crates/sim-engine/src/lib.rs:500` and `crates/sim/src/exec/block.rs:590`: the CPU's features. The run's start: MXCSR.
  `A/translate/mod.rs:800` and `crates/sim/src/exec/block.rs:186`: the contract names MXCSR.
- With question 7: `A/translate/memory.rs:92` and `:454`, `A/translate/emitter.rs:224` and `:927`,
  `A/translate/fp.rs:392`.

## Not measured
- Another CPU than the Zen 4; Intel's store forwarding and `divss` differ.
- Firmware whose results are all exact: IXC stays 0, and every operation that tests it stays soft.
- The benchmarks without FP code, whose emitters are unchanged; the empty chain columns; the wall time with FZ 1.
