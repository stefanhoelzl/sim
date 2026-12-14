# Feature 2's report: sigbench on the competitors

Status: the author's report of [feature 2](sigbench-competitors.md). It holds the verdicts, the repeatability, the
once-checks, the mix's shares, the windows, and the check of the existing ELFs' bytes. The scratch scripts that
produced the numbers aren't committed. [Feature 2b](#feature-2b), the cut to internal connections, adds its own.

## Summary
- **Both competitors agree.** The seven `sigbench` ELFs of the competitor build print the same lines, with `r0` 1, on
  QEMU `-icount` and Renode, in 5 of 5 runs each; the lines are `bench/firmware/sigbench/expected.txt`. No kernel
  trips an overrun flag: each fails its self-check, and so `r0`, on any.
- **QEMU `-icount shift=1`** prints the same lines as `shift=0` for every ELF.
- **The mix's shares** are within 0.33 points of the report's proportions.
- **The windows:** Renode 10 s to 44 s per kernel and 55 s for the mix, QEMU `-icount` 2 s to 8 s and 16 s; every run
  is far under the 600 s of `core.RUN_TIMEOUT`.
- **The existing ELFs keep their bytes:** `common.elf_hash` of every ELF of the five builds before the feature is the
  same after it.

## How the numbers were taken
All commands from the repository root; `S` is the scratch directory `target/scratch/sigbench`.

```sh
./x tools                                   # QEMU's device and the library, each with both models
uv run --no-project python -I tools/bench/build.py --bench qemu-an505
uv run --no-project python -I tools/bench/build.py --bench renode-l552
```

- **The runs:** each ELF through `core.run_adapter(adapter, benchmark, out, index, cpus=core.choose_cpus(),
  elf_dir=build.elf_dir(adapter.TARGET))` with the adapters `sims.qemu_icount` and `sims.renode`, 5 times in a row per
  ELF. `core.measure` calls `common.verdict`, which for a `SIGBENCH` ELF checks the stops 1, 2, 0, `r0` 1, and the
  output's lines against `expected.txt`; the script also printed `r0.bin` and `out.bin` of every run.
- **The shift:** the same with `sims.qemu_icount.ARGUMENTS`' `shift=0` replaced by `shift=1`.
- **The shares:** a QEMU built by x's `build_qemu` into `S` from a copy of `tools/bench/peripherals/` whose
  `sig_peripherals.c` defines `SP_PRINT_EVENTS`, so a write to `CLK` + 0xFFC prints the model's counts of each kind of
  event; each kernel's ELF of 10 calls built from `membench/main_kernel.c` with that write after its window (the mix's
  with `-DSIGBENCH_EVENTS`), for `qemu-an505`, run through `sims.qemu_icount` with that binary.
- **The ELF hashes:** `common.elf_hash` of every ELF of `build.elf_dir()` and `build.elf_dir(<target>)` for the four
  targets, built from `git archive` of feature 1's commit 2759e3e26 with the kernels (before) and from the finished
  tree (after), compared name by name.

## The verdicts
| ELF | Line | QEMU `-icount` | Renode | `shift=1` |
|---|---|---|---|---|
| `sigbench-periodic` | `checksum: 0x5b73e406` | 5 of 5 | 5 of 5 | pass |
| `sigbench-deadline` | `checksum: 0xfdeea914` | 5 of 5 | 5 of 5 | pass |
| `sigbench-serial` | `checksum: 0x8971e878` | 5 of 5 | 5 of 5 | pass |
| `sigbench-sampling` | `checksum: 0x954d63ae` | 5 of 5 | 5 of 5 | pass |
| `sigbench-chain` | `checksum: 0x323cc25f` | 5 of 5 | 5 of 5 | pass |
| `sigbench-clocks` | `checksum: 0xd0e4e886` | 5 of 5 | 5 of 5 | pass |
| `sigbench` | the six lines above, in that order | 5 of 5 | 5 of 5 | pass |

Each run's output was byte-identical to the others of its ELF on both competitors. Renode's instant, the executed
instructions at the start of the access's translation block, moves no printed value: the kernels print only values
their models fix at their own instants, as the note's printing rule asks. The one-bit check of every line is
`SigbenchTest.test_a_run_with_one_wrong_line_fails` in `tools/bench/test_membench.py`.

## The mix's shares
Per call, on each kernel's own ELF of 10 calls on QEMU `-icount`, the kinds of event each kernel consumes
([Events](sigbench-competitors.md#events)); the guest time is the instant of the print over the calls.

| Kernel | Events per call | Guest time per call | Repeats in the mix | Events in the mix | Share | Report's | Difference |
|---|---:|---:|---:|---:|---:|---:|---:|
| K1 `periodic` | 9 wraps | 18.0 ms | 127 | 1 143 | 13.05 % | 13.15 % | -0.10 |
| K2 `deadline` | 21 matches (15 of TIM0, 6 of TIM3) | 5.0 ms | 124 | 2 604 | 29.72 % | 29.66 % | +0.06 |
| K3 `serial` | 359 bytes (311 into UART1, 48 into UART0) | 41.7 ms | 7 | 2 513 | 28.68 % | 28.43 % | +0.25 |
| K4 `sampling` | 117 codes | 19.4 ms | 6 | 702 | 8.01 % | 8.34 % | -0.33 |
| K5 `chain` | 96 captures, 8 wraps of TIM3 | 14.3 ms | 12 | 1 248 | 14.25 % | 14.01 % | +0.24 |
| K6 `clocks` | 4 switches, 21 wraps of TIM0, 4 of TIM3 | 21.0 ms | 19 | 551 | 6.29 % | 6.41 % | -0.12 |
| the mix | | 3.89 s per sequence | | 8 761 | | | |

Each count is the kernel writer's estimate (bench/firmware/sigbench/README.md, "One call of each kernel") but K4's: 117
codes, one more than 116, the back-to-back conversion in flight when the phase's converter is disabled, which lands
and is dropped. The mix's debug build printed 622.3 M bench cycles at the end of its window.

## The windows
Seconds, 5 runs each in a row, on a machine running other work (a load of 10 to 20 on 16 threads), so the spread is
wide; then the median, in bold. The guest time is the competitor build's: the kernels at `MEMBENCH_SCALE` 40 times their
calls per unit (`build.SIGBENCH`), the mix at 1.

| ELF | Guest time | QEMU `-icount` | Renode |
|---|---:|---|---|
| `sigbench-periodic` | 0.72 s | 3.18 2.43 2.09 2.26 2.16, **2.26** | 10.23 10.11 12.04 9.71 10.96, **10.23** |
| `sigbench-deadline` | 1.00 s | 3.43 2.53 4.40 3.90 2.85, **3.43** | 12.96 13.95 13.12 13.50 12.46, **13.12** |
| `sigbench-serial` | 1.67 s | 13.42 12.10 8.27 7.60 8.11, **8.27** | 45.03 47.84 42.61 36.05 43.76, **43.76** |
| `sigbench-sampling` | 0.78 s | 3.03 4.33 6.56 3.38 2.91, **3.38** | 21.68 18.78 19.29 17.75 17.29, **18.78** |
| `sigbench-chain` | 1.14 s | 4.01 6.42 3.71 3.57 3.86, **3.86** | 21.04 24.14 21.02 28.63 26.63, **24.14** |
| `sigbench-clocks` | 0.84 s | 4.64 5.02 2.97 3.67 7.00, **4.64** | 17.14 20.11 15.72 13.95 17.08, **17.08** |
| `sigbench` | 3.89 s | 16.65 14.53 13.76 16.04 19.11, **16.04** | 54.93 49.60 54.03 56.77 62.20, **54.93** |

Renode takes 14 s to 26 s per second of guest time, under the note's estimate of about 30 s; QEMU `-icount` 3 s to
6 s.

## The existing ELFs
Before (from `git archive` of feature 1's commit 2759e3e26 with the kernels) and after (the finished tree),
`common.elf_hash` of each of the 329 ELFs the five builds had before is the same; the builds after add the seven
`sigbench` ELFs each.
`bench/firmware/membench/expected.txt` is unchanged.

## One QEMU device
The numbers above were taken with a QEMU device of its own for sigbench, `sig-peripherals`, which `sims/qemu_icount.py`
added and which refused to start without `-icount`. Since another author's test,
`tools/bench/test_wall_time.py`'s `IcountTest`, holds QEMU `-icount`'s arguments as they are, the human decided one
device instead ([Decisions](sigbench-competitors.md#decisions)): `bench-peripherals` serves both windows, as Renode's
peripheral does, and without `-icount` answers every access to sigbench's window with a bus error. After that change
and `./x tools`:
- **QEMU `-icount`**, its arguments as before (`-device bench-peripherals` from plain QEMU's command): each of the
  seven ELFs passed its verdict, its lines `expected.txt`'s, in 5 of 5 runs, every run's output byte-identical. The
  windows, medians of 5 on a loaded machine: K1 3.97 s, K2 3.92 s, K3 14.96 s, K4 5.74 s, K5 7.06 s, K6 4.76 s, the
  mix 19.08 s.
- **Plain QEMU:** `sigbench-periodic` of the competitor build stops at its first access to sigbench's window, after its
  start trigger: `stops 1f, not 120`, `r0` 0, no output.
- Renode's peripheral and the C model are unchanged, so Renode's runs above stand.

## Feature 2b
The human's cut (2026-12-13, [Decisions](sigbench-competitors.md#decisions)): `sigbench` keeps the kernels whose
signals are internal to a chip. K3 `serial` is gone; K5 keeps its timer chain without the key matrix; the C model
loses its two UARTs and its matrix, whose offsets now answer a bus error, and the other blocks keep theirs, so the
window stays `0x9000` bytes. The numbers below were taken as feature 2's
([How the numbers were taken](#how-the-numbers-were-taken)), on the finished tree, after `./x tools`; the scratch
directory was `target/scratch/sigbench-2b`.

### The verdicts
| ELF | Line | QEMU `-icount` | Renode | `shift=1` |
|---|---|---|---|---|
| `sigbench-periodic` | `checksum: 0x5b73e406`, unchanged | 5 of 5 | 5 of 5 | pass |
| `sigbench-deadline` | `checksum: 0xfdeea914`, unchanged | 5 of 5 | 5 of 5 | pass |
| `sigbench-sampling` | `checksum: 0x954d63ae`, unchanged | 5 of 5 | 5 of 5 | pass |
| `sigbench-chain` | `checksum: 0xd71a4727`, new | 5 of 5 | 5 of 5 | pass |
| `sigbench-clocks` | `checksum: 0xd0e4e886`, unchanged | 5 of 5 | 5 of 5 | pass |
| `sigbench` | the five lines above, in that order | 5 of 5 | 5 of 5 | pass |

Every run printed `r0` 1, and each run's output was byte-identical to the others of its ELF on both competitors. K5's
line and the mix's came from QEMU `-icount` and Renode printed the same.

### The mix's shares
Per call, on each kernel's own ELF of 10 calls with the debug build on QEMU `-icount`; every count equals the
estimate of the kernels' README.

| Kernel | Events per call | Guest time per call | Repeats in the mix | Events in the mix | Share | Report's | Difference |
|---|---:|---:|---:|---:|---:|---:|---:|
| K1 `periodic` | 9 wraps | 18.0 ms | 144 | 1 296 | 21.33 % | 21.43 % | -0.11 |
| K2 `deadline` | 21 matches (15 of TIM0, 6 of TIM3) | 5.0 ms | 140 | 2 940 | 48.38 % | 48.36 % | +0.02 |
| K4 `sampling` | 117 codes | 19.4 ms | 7 | 819 | 13.48 % | 13.60 % | -0.12 |
| K5 `chain` | 96 captures | 6.3 ms | 4 | 384 | 6.32 % | 6.16 % | +0.16 |
| K6 `clocks` | 4 switches, 21 wraps of TIM0, 4 of TIM3 | 21.0 ms | 22 | 638 | 10.50 % | 10.45 % | +0.05 |
| the mix | | 3.92 s per sequence | | 6 077 | | | |

The mix's debug build printed 627.2 M bench cycles at the end of its window, and its totals per kind agree with the
counts: 819 codes, 384 captures of TIM2, 88 switches.

### The windows
Seconds, 5 runs each in a row, on a machine running other work (a load of about 14 on 16 threads); the median in
bold. The guest time is the competitor build's: K5 now runs 4 calls per unit (`build.SIGBENCH`), so 160 calls of
6.3 ms.

| ELF | Guest time | QEMU `-icount` | Renode |
|---|---:|---|---|
| `sigbench-periodic` | 0.72 s | 3.36 3.53 3.31 3.51 3.39, **3.39** | 13.09 13.45 12.59 13.30 13.15, **13.15** |
| `sigbench-deadline` | 1.00 s | 3.57 3.50 3.23 4.19 3.85, **3.57** | 10.19 12.77 15.04 13.06 12.87, **12.87** |
| `sigbench-sampling` | 0.78 s | 6.03 5.63 5.53 5.57 5.57, **5.57** | 18.72 17.51 20.70 19.10 19.17, **19.10** |
| `sigbench-chain` | 1.00 s | 7.85 8.03 7.89 9.05 9.23, **8.03** | 25.38 25.34 26.31 27.52 26.16, **26.16** |
| `sigbench-clocks` | 0.84 s | 4.37 6.41 5.89 6.10 5.88, **5.89** | 20.22 20.95 21.72 21.49 21.28, **21.28** |
| `sigbench` | 3.92 s | 17.99 14.12 20.32 16.66 19.66, **17.99** | 68.86 68.89 72.22 73.77 67.58, **68.89** |

Every run is far under the 600 s of `core.RUN_TIMEOUT`.

### The existing ELFs
`common.elf_hash` of every ELF of the five builds before (c7c55a7af) and after (the finished tree): every ELF but
`sigbench-chain` and `sigbench` keeps its hash, the kernels K1, K2, K4, and K6 included; `sigbench-serial` is gone.
`bench/firmware/membench/expected.txt` and `bench/firmware/irqbench/expected.txt` are unchanged.

### The tests removed with their blocks
From `tools/bench/peripherals/test_sig_peripherals.c`, feature 2's: the cases "a byte at a matching baud" (with its
`sp_events` checks of the bytes), "a byte at a faster receiver", "a full receive FIFO", "a parity error", "a full
transmit FIFO", "a start sample of 1", "`BRR` below 16", "writes during a frame", "the matrix", and "the matrix
again"; the UARTs' and the matrix's reads of "reset"; and the UART accesses of "faults and offsets with no register".
A new case, "the removed blocks", checks their offsets answer `SP_UNMAPPED`. From
`tools/bench/test_sig_peripherals.py`, the edge list's subtest of the tree's key (the test renamed
`test_the_sig_device_and_model_key_the_tree_and_the_library`); from `tools/bench/test_membench.py`, `serial` of
`SigbenchTest.KERNELS`.
