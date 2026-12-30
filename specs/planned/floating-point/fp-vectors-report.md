# Report: the FP vectors on the board

Status: feature 4 of the [floating-point milestone](README.md), design note [fp-vectors.md](fp-vectors.md). Recorded on
2026-12-30 and 31 on a NUCLEO-U575ZI-Q. The oracle reads `DBGMCU_IDCODE` before each session but prints no value; the spike read
`0x2001_6482` from this board.

## Summary
- **Sim gives the board's outcome of all 19 316 inputs,** in a block and in its stepping version. No
  recording showed a difference.
- **The three differences of the spike are the only ones,** and their corrections hold on the board.
- **The integer files are unchanged,** byte for byte, and no integer input ran again.

## The recording
| Round | What | Inputs | Time |
|---|---|---:|---:|
| 1 | both self-tests, 25 FP cases among them, and `nop`, whose results were current | 0 | |
| 2 | `vfma`, `vldm`, and `undefined-fp` with `--verify` | 3 032 | 34 s |
| 3 | the other 46 classes with `--verify` | 16 200 | 296 s |
| 4 | 42 double-precision forms that `undefined-fp` lacked, with `--verify` | 84 | 0.8 s |

Each input ran twice, without a difference between the two, a lost run, or a failure. The inputs, the results, and the
expected outcomes of the 49 classes take 5.1 MB, where the 15 JSON files took 5.8 MB.

## The differences
Sim before is the code at the start of the feature. The inputs that show each are counted by its rule in the files; that
code didn't run them.

| Words | State | Board | Sim before | Now | Inputs |
|---|---|---|---|---|---:|
| of CP10 and CP11 that Armv8.0-M doesn't allocate, but VLLDM and VLSTM, such as `ec00 0a00` | CP10 off | UNDEFINSTR | NOCP | no instance, so UNDEFINSTR | 819 |
| VCVT with a negative count of fraction bits, such as `eeba 0a68` | CP10 on | converts 16 bits with 32 less `imm4:i` fraction bits | UNDEFINSTR | a case that the M33 executes | 66 |
| VLDM and VSTM of no register, such as `ec90 0a00`, and FSTMX with `imm8` 1 | CP10 on, no context | makes a context | a NOP behind CP10's check | the whole FP check | 12 |

## The native paths
An operation that rounds takes its native path only with FPSCR.IXC set, and 217 of the 17 186 inputs with CP10 not off
start so in a context. The ISA tests therefore run each case that completes once more with IXC set and expect the
board's outcome with IXC added: IXC is a sticky flag, which an operation only sets. VMRS, VMSR, and the cases without a
context at the start stay out.

Of the instructions that compute, cases that complete and that no IT block skips, on a host with FMA:

| Run | Cases | On a native path |
|---|---:|---:|
| as the input is | 13 388 | 2 377 |
| with IXC set | 6 720 | 2 034 |

- **As the input is,** they are comparisons, VMAXNM, VMINNM, roundings to an integral value, and 47 others.
- **With IXC set,** each of the 35 classes has native cases, from 12 of VSQRT to 199 of VCMP and of VCMPE. The rest have
  another `RMode`, a mode bit that the guard refuses, or an operand at a border, for which the soft float runs.
- **The cases without a context** run with IXC in a context of their modes and give what the soft float gives.

## The cost
By `./x bench` against feature 7's tip the generated code is the same, and the Rust instructions rise in all 73
benchmarks, by 60 141 together, 0.06 % at the median and 0.22 % at most (`embench-crc32`, 38 instructions). The test for a
word that the FPU refuses (`instance_verdict`) makes 91 % of it: without it the sum is 5 477, whose cause isn't known.

## The tests
The FP classes run as every class does, on the three memory variants, and in eighths in the stepping version, without
FMA, by the soft float alone, with IXC set, and on a core without an FPU. The files and the reader of format 2 are gone.
