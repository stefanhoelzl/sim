# Report: synchronous exceptions, irqbench on sim

Status: feature 3 of [exceptions](README.md), design note [synchronous-exceptions.md](synchronous-exceptions.md). It
records `irqbench` on sim against QEMU, QEMU `-icount`, and Renode in wall time, the profiling run's host instructions
per SVC against [irqbench.md](irqbench.md#the-target)'s moving estimate, and the 55 benchmarks' windows.

## Summary
- **Entry and return cost 212 to 220 host instructions an SVC**, against the estimate's 225: the exception block 114
  to 119, the return block 98 to 101 ([the profile](#the-profile)).
- **No run enters a stepping version at a return's pc:** every return lands at the start of a block, the instruction
  after the SVC, which ends its block; no stepping version runs in any of the four windows.
- **sim against the competitors:** sim's windows take 9 to 17 ms, QEMU's 1.8 to 4.1 s, QEMU `-icount`'s 2.4 to 3.7 s,
  and Renode's 5.1 to 11.5 s: QEMU 138 to 334 times, QEMU `-icount` 177 to 257 times, and Renode 340 to 719 times
  sim's, on a machine at a load of 30 to 55 ([the runs](#the-runs)).
- **The 55 windows stay within 0.24 %**, coremark's the largest at +0.22 %; the generated code of each is unchanged,
  and the rise is the translator's Rust, which writes a little more code for each indirect branch.

## How the numbers were taken
All commands from the repository root.

```sh
./x bench                       # the windows, and irqbench's, under callgrind
./x bench --write               # bench/numbers.toml
./x bench-reference --benchmark irqbench-svc-call,irqbench-svc-number,irqbench-svc-unprivileged,irqbench
```

- **The profile:** the callgrind files `./x bench` leaves in `target/bench/counts/<benchmark>/`, each instruction
  address's count summed over the blocks of the run's block map (`map`), by the block's guest pc: the exception block
  at its key's pc 0xFFFFFFFF, the return blocks at an `EXC_RETURN` value, a stepping version as the second block of
  its pc. A small script in `target/scratch`, not committed, did the sums.
- **The SVCs of a window:** the calls of [irqbench-report.md](irqbench-report.md#the-calls-and-the-scales) times the
  SVCs of a call: 129 600 for `irqbench-svc-call` (16 200 × 8), 189 600 for `irqbench-svc-number` (23 700 × 8),
  143 500 for `irqbench-svc-unprivileged` (20 500 × 7), and 132 530 for the mix.

## The profile
Host instructions of each window, and per SVC.

| ELF | Window | Per SVC | Exception block | Return block | Other blocks | Rust |
|---|---:|---:|---:|---:|---:|---:|
| `irqbench-svc-call` | 66 827 266 | 515.6 | 114.0 | 98.0 | 302.3 | 1.4 |
| `irqbench-svc-number` | 65 651 876 | 346.3 | 114.0 | 98.0 | 133.4 | 0.9 |
| `irqbench-svc-unprivileged` | 62 095 122 | 432.7 | 119.0 | 100.6 | 211.3 | 1.9 |
| `irqbench` | 59 805 792 | 451.3 | 115.6 | 98.8 | 232.5 | 4.4 |

The other blocks are the kernels' guest code, the caller's and the handler's, with the SVC's exit to the exception
block. The estimate's parts against the instructions of the path, counted on the blocks' disassembly, whose sums, 111
and 98, agree with the measured 114 and 98:

| Part | Estimate | Counted |
|---|---:|---:|
| the SVC's exit to the exception block: its stores of the cause and `ret`, a chained `jmp` | 10 | 3 |
| the block's check of the budget, the cause, the masks, SVCall pending | 30 | 10 |
| RETPSR from the state's words: N, Z, C, V, Q, GE, T, ITSTATE, IPSR, SPREALIGN | | 35 |
| the frame: its address, one test that the map's first memory holds it, 8 stores | 55 | 20 |
| `EXC_RETURN` into LR, the vector's load, `ActivateException`, the monitor, the event register | 20 | 33 |
| the jump to the handler: a hit of the indirect table | 10 | 12 |
| the return block's check of the budget, the mode, `ValidateExceptionReturn`, CONTROL.SPSEL, `DeActivate` | 20 | 18 |
| the frame's test and 8 loads, INVPC's test | 55 | 18 |
| SP past the frame; the flags, GE, IPSR, EPSR.T, and ITSTATE from RETPSR; the monitor, the event register | 25 | 50 |
| the jump back: a hit of the indirect table | | 12 |

What the profile finds reachable: the xPSR's packing into RETPSR and its unpacking, about 85 of the 212, is the
largest part, against the estimate's none: the state keeps each flag in a word of its own, which the instructions'
flag code reads by byte. A packed flag word kept beside them, or the flags packed and unpacked together with a lookup,
would take most of it; both change code every flag-setting instruction shares, a design question. The frame's stores
and loads, 38 against the estimate's 110, take one test of the map for the whole frame.

## The runs
`./x bench-reference` on the AMD Ryzen 7 7840U, with other sessions' work: the 1-minute load 31.5 at the start, 54.6
during the runs, and 29.7 at the end. Not a quiet machine, which the human asks for; the ratios are about 5 to 10 % at
best on a quiet one (the tool's precision note), and much less precise here. sim's windows are so short that its own
two sets of runs differ by more than the tool's 8 % on three of the four ("?"); no ratio is near 1. The entries of
`bench/reference/reference.json` stay as they were: the loaded runs aren't committed.

| ELF | sim s | QEMU s | ratio | QEMU `-icount` s | ratio | Renode s | ratio |
|---|---:|---:|---:|---:|---:|---:|---:|
| `irqbench-svc-call` | 0.015 | 2.901 | 192 | 2.680 | 177 | 5.140 | 340 |
| `irqbench-svc-number` | 0.017 | 4.098 | 247 | 3.679 | 222 | 11.490 | 692 |
| `irqbench-svc-unprivileged` | 0.009 | 3.096 | 334 | 2.384 | 257 | 6.671 | 719 |
| `irqbench` | 0.013 | 1.828 | 138 | 2.689 | 203 | 6.302 | 476 |

Unicorn has no exception model and runs no `irqbench` ELF.

## The ISA vectors' CPU
Each ISA vector that raises now takes its exception in a second run of one cycle, so its run compiles the exception
block, about 1.4 KiB of code, beside its own one-instruction block. Each vector's core is a new core with a fresh key
of its code, so the translator flushes at every vector and compiles the exception block again: a translator kept
across a test's vectors doesn't keep it. The block's writer, `sim`'s `BlockOut`, and its assembler, `dynasmrt`, build at
opt-level 1 in test builds, as the translator and the engine already do. The process's CPU of the largest vector tests,
three runs each at a load of 12 to 15:

| Test | `sim` and `dynasmrt` at opt-level 0 | at opt-level 1 |
|---|---:|---:|
| `undefined::second::t32` | 0.24 to 0.30 s | 0.16 to 0.17 s |
| `undefined::off::t32` | 0.21 to 0.28 s | 0.13 to 0.14 s |
| `undefined::t32` | 0.26 to 0.28 s | 0.14 to 0.15 s |

At opt-level 0 they reach the unit tests' 300 ms limit under a load above about 30; at opt-level 1, half of it.

## Decisions
- The profile counts host instructions of the generated code by block, not wall time. Why: they are the same under any
  load, as the speed check's are.
