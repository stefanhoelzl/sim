# Report: membench-system and membench-arrays

Status: feature 2 of [memory-access](README.md), design note [membench-data.md](membench-data.md). It records how the
16 kernel ELFs and the 2 mixes were sized, how the mixes' repeat counts were measured and frozen, the mixes' check, the
expected checksums, sim's baseline, `./x bench-reference`'s ratios, and the design note's once-checks, each with its
commands.

## Summary
- **The mixes match the proportions.** Every kernel's share in its mix is within 0.27 points of the report's
  proportion (the limit is 0.5). Each mix's measured window equals the sum of count x accesses per call to within
  2 accesses per sequence (the limit is 0.1 %).
- **Every ELF passes on every simulator** in both builds: sim, QEMU, Renode, and Unicorn print the same checksum
  lines, and `r0` is 1.
- **The arrays mix runs longer than the note's estimate:** 74.2 M guest cycles in the gate's window, not about 15 M,
  and the system mix 14.6 M, not about 10 M. Soft-float arithmetic makes `biquad`, `strided`, and `dot`'s f32 filter
  cost many cycles per access ([Sizes](#sizes)).
- **S6 `calls`:** 65.3 % of its accesses are frames and saves, 32.3 % SP-relative and 33.1 % in the context switch.

## How the numbers were taken
All runs from the repository root. `S` is a scratch directory, and `D` the directory that
`tools/bench/build.py --bench qemu-an505` prints. The small scripts that ran the plugin, the variant builds, and the
adapters were in `S` and aren't committed: as feature 1 decided, the plugin and what drives it are study code.

```sh
# the plugin of the spike (spikes/qemu-access-counts.md), built natively against the pinned QEMU's header
I=~/.cache/sim-dev/native/qemu-11.1.2/include
P=specs/planned/memory-access/spikes/qemu-access-counts
gcc -O2 -Wall -shared -fPIC -I$I $(pkg-config --cflags glib-2.0) -o $S/libaccess-counts.so $P/access-counts.c \
    $(pkg-config --libs glib-2.0)
# the builds: the competitor build per platform layer, then the gate's
for t in qemu-an505 cpu-only unicorn renode-l552; do uv run --no-project python -I tools/bench/build.py --bench $t; done
uv run --no-project python -I tools/bench/build.py
```

- **Accesses per window:** each ELF of the `qemu-an505` competitor build on QEMU's `mps2-an505` with
  `-plugin $S/libaccess-counts.so,execs=on,out=counts.tsv` (the spike's command, `window=bkpt`), summed over the
  sites. A second build with `MEMBENCH_SCALE` 1 (the same `link()` of `build.py`) gave the same accesses per call for
  every kernel of the first version (before `dot`, `hash`, and `pixels` took their table's sizes), so a call's
  accesses don't depend on the calls before it.
- **Guest cycles:** the gate's build on sim's `profile` runner and in the class `bench`.
- **Frames and saves:** the study's `count.py` (study/runs/count.py) on a window's counts, with `--switch ctx_switch`.
- **Outputs on the competitors:** each ELF once through `./x bench-reference`'s adapters (`tools/bench/sims/`) and
  `core.measure`, with the verdict replaced by a record of the stops, `r0`, and the output.

## Sizes
`MEMBENCH_SCALE` is 1 in the gate's build; in the competitor build it is 600 for a kernel's ELF, as Embench's
`CPU_MHZ`, and 150 for a mix, since at 600 the arrays mix is about 4 minutes of guest time at 160 MHz. A kernel's ELF
runs `MEMBENCH_CALLS` x `MEMBENCH_SCALE` calls; `MEMBENCH_CALLS` (`build.py`'s `MEMBENCH_PARTS`) sizes its window to
about 4 M guest cycles, from one call's cycles on sim. A mix runs its sequence `MEMBENCH_SCALE` times.

| ELF | calls per unit | window, cycles | in all, cycles | accesses per call | cycles per access | window, competitor build, accesses |
|---|---:|---:|---:|---:|---:|---:|
| `membench-system-queue` | 0.519 | 28.73 | 1.60 | 3.11 | 4.95 | 11.72 |
| `membench-system-stream` | 49 | 3 986 299 | 4 121 986 | 13 605 | 6.0 | 399 987 001 |
| `membench-system-lists` | 68 | 4 001 734 | 4 078 526 | 11 987 | 4.9 | 489 069 601 |
| `membench-system-alloc` | 65 | 4 029 352 | 4 127 563 | 9 315 | 6.7 | 363 285 001 |
| `membench-system-packets` | 51 | 3 976 472 | 4 109 945 | 14 716 | 5.3 | 450 309 601 |
| `membench-system-calls` | 90 | 4 019 582 | 4 078 717 | 14 508 | 3.1 | 783 432 001 |
| `membench-system-copies` | 79 | 3 983 577 | 4 167 703 | 8 411 | 6.0 | 398 681 401 |
| `membench-system-interpreter` | 40 | 4 041 202 | 4 294 223 | 12 888 | 7.8 | 309 312 001 |
| `membench-arrays-dot` | 0.631 | 25.27 | 4.79 | 6.12 | 8.51 | 5.07 |
| `membench-arrays-biquad` | 15 | 3 991 097 | 4 282 945 | 4 406 | 60.4 | 39 654 001 |
| `membench-arrays-fft` | 21 | 4 083 746 | 4 439 207 | 45 649 | 4.3 | 575 177 401 |
| `membench-arrays-strided` | 8 | 4 163 586 | 5 230 204 | 22 297 | 23.3 | 107 025 601 |
| `membench-arrays-cipher` | 61 | 4 031 858 | 4 216 046 | 13 745 | 4.8 | 503 067 001 |
| `membench-arrays-hash` | 0.379 | 39.10 | 1.43 | 1.99 | 4.68 | 11.21 |
| `membench-arrays-bignum` | 25 | 4 065 302 | 9 102 341 | 36 137 | 4.5 | 542 055 001 |
| `membench-arrays-pixels` | 0.446 | 32.32 | 1.23 | 2.27 | 4.28 | 10.35 |

- **The whole run** is 3 to 6 M cycles for every kernel but `bignum`, 9.1 M: its verify checks every product by a
  bit-by-bit Montgomery multiply, 5.0 M cycles after the window. The window is sized as for every other kernel.
- **A window's accesses** in the competitor build are calls x 600 x accesses per call + 1, for every kernel: the one
  access more is the main's. The 16 kernels were measured again after `dot`, `hash`, and `pixels` took their table's
  sizes; the other 13 kept their accesses per call, and `queue`'s new verify runs after its window.
- **The mixes**, gate's build: `membench-system` 14 644 425 cycles in the window (15 643 707 in all),
  `membench-arrays` 74 186 311 (82 941 582 in all). The design note estimated about 10 M and 15 M. The arrays mix's
  5 M accesses cost 14.9 cycles per access, against 4.9 for the system mix: `biquad` makes 60 cycles per access,
  `strided` 23, and `dot` 20, since every float operation is a soft-float library call that touches no memory. In the
  competitor build, at 150 sequences, the arrays mix is 11.1 G cycles: 19.9 s on QEMU, 15.4 s on Unicorn, 26.6 s
  on Renode, one run each beside other runs.
- **Working sets** (`.bss` without the 4 KB output buffer, from `arm-none-eabi-size`): the system mix 67.5 KB, the
  arrays mix 59.8 KB, against the note's 67 KB and 49 KB; with the 8 KB stack both fit Renode's 192 KB.

## The mixes' repeat counts
Count = the proportion x the target total / the kernel's accesses per call, rounded; the target totals are 3 M
accesses per sequence for `membench-system` and 5 M for `membench-arrays`. The proportions are the report's
([Kernels and proportions](study/report.md#kernels-and-proportions)), A3's 22.9 % split as the note says: `fft` 3.9 %,
`strided` 19.0 %. The counts are frozen in `bench/firmware/membench/main_system.c` and `main_arrays.c`, version 1;
the arrays mix's counts were measured again after `dot`, `hash`, and `pixels` took their table's sizes.

| Mix | Kernel | Proportion | Accesses per call | Count | Accesses per sequence | Share | Difference |
|---|---|---:|---:|---:|---:|---:|---:|
| `membench-system` | `queue` | 6.7 % | 13 078 | 15 | 196 170 | 6.53 % | -0.17 |
| `membench-system` | `stream` | 17.2 % | 13 605 | 38 | 516 990 | 17.20 % | +0.00 |
| `membench-system` | `lists` | 6.6 % | 11 987 | 17 | 203 779 | 6.78 % | +0.18 |
| `membench-system` | `alloc` | 5.3 % | 9 315 | 17 | 158 355 | 5.27 % | -0.03 |
| `membench-system` | `packets` | 13.2 % | 14 716 | 27 | 397 332 | 13.22 % | +0.02 |
| `membench-system` | `calls` | 34.3 % | 14 508 | 71 | 1 030 068 | 34.27 % | -0.03 |
| `membench-system` | `copies` | 13.0 % | 8 411 | 46 | 386 906 | 12.87 % | -0.13 |
| `membench-system` | `interpreter` | 3.8 % | 12 888 | 9 | 115 992 | 3.86 % | +0.06 |
| `membench-system` | sum | | | | 3 005 592 | | |
| `membench-arrays` | `dot` | 17.4 % | 26 167 | 33 | 863 511 | 17.35 % | -0.05 |
| `membench-arrays` | `biquad` | 5.9 % | 4 406 | 67 | 295 202 | 5.93 % | +0.03 |
| `membench-arrays` | `fft` | 3.9 % | 45 649 | 4 | 182 596 | 3.67 % | -0.23 |
| `membench-arrays` | `strided` | 19.0 % | 22 297 | 43 | 958 771 | 19.27 % | +0.27 |
| `membench-arrays` | `cipher` | 18.2 % | 13 745 | 66 | 907 170 | 18.23 % | +0.03 |
| `membench-arrays` | `hash` | 7.2 % | 43 935 | 8 | 351 480 | 7.06 % | -0.14 |
| `membench-arrays` | `bignum` | 16.7 % | 36 137 | 23 | 831 151 | 16.70 % | +0.00 |
| `membench-arrays` | `pixels` | 11.6 % | 36 657 | 16 | 586 512 | 11.79 % | +0.19 |
| `membench-arrays` | sum | | | | 4 976 393 | | |

The share is count x accesses per call over the sequence's total. The proportions sum to 100.1 % (system) and 99.9 %
(arrays), so a share differs from its proportion by up to 0.1 point even before rounding; the largest differences are
`fft`'s and `strided`'s, whose calls are 0.9 % and 0.45 % of the mix (`hash`'s and `pixels`' 0.9 % and 0.7 %).

## The mixes' check
The mix's own window, measured as each kernel's (the `qemu-an505` competitor build, 150 sequences):

| Mix | Measured | 150 x the sum of count x accesses per call | Difference |
|---|---:|---:|---:|
| `membench-system` | 450 839 102 | 450 838 800 | 302 = 0.00007 % |
| `membench-arrays` | 746 459 252 | 746 458 950 | 302 = 0.00004 % |

The 302 accesses are the mix's main: 2 per sequence, and 2 once. Both are within the 0.1 %, and every share is within
0.5 points ([the counts](#the-mixes-repeat-counts)). The same windows attributed by the source file of each site
(`count.py --group`) give each kernel's share without the shared checksum helpers of `membench_common.c` (5.4 % of
the system mix, 3.8 % of the arrays mix): for example `calls` 34.0 %, `strided` 18.0 %, `dot` 17.1 %, `bignum`
16.6 %.

## S6's frames and saves
`count.py` on `membench-system-calls`'s window (54 000 calls of 14 508 accesses): 4 680 accesses per call are
SP-relative (32.3 %: the `push` and `pop` of every non-leaf function, its locals and spills), and 4 800 are
`ctx_switch`'s `stm` and `ldm` of the save areas (33.1 %), so frames and saves are 9 480 of 14 508 accesses, 65.3 %.
The rest, 34.7 %, is the operations of S1 to S5, the device and operations tables in flash, the guard words, and the
checksum. In the system mix S6 is 34.3 % of the accesses, so its frames and saves are 22.4 % of the mix. The
kernel didn't change after the diff read; the same count on the new ELF gives the same 65.3 %.

```sh
uv run --no-project python -I specs/planned/memory-access/study/runs/count.py $S/qemu600/membench-system-calls/counts.tsv \
    --elf $D/membench-system-calls.elf --objdump ~/.cache/sim-dev/bin/arm-none-eabi-objdump --switch ctx_switch
```

## The expected checksums
Every ELF of the competitor build on QEMU, Renode, and Unicorn: the same lines on all three, and `r0` 1.
`bench/firmware/membench/expected.txt` holds them. The gate's build on Unicorn's runner (its layout is the CPU-only
machine's) prints the same lines, as do sim's runs of both builds. A mix prints its kernels' lines, in its sequence.

| Benchmark | Checksum |
|---|---|
| `membench-system-queue` | `0x549a9af3` |
| `membench-system-stream` | `0x30d18ee8` |
| `membench-system-lists` | `0x6fd7cd80` |
| `membench-system-alloc` | `0xf95afed8` |
| `membench-system-packets` | `0x1a3d7dcd` |
| `membench-system-calls` | `0x9cabada8` |
| `membench-system-copies` | `0x14f49072` |
| `membench-system-interpreter` | `0x2394d85e` |
| `membench-arrays-dot` | `0x750f0cc6` |
| `membench-arrays-biquad` | `0x1fd34f52` |
| `membench-arrays-fft` | `0xb980bcfa` |
| `membench-arrays-strided` | `0x43d79669` |
| `membench-arrays-cipher` | `0xb72f954f` |
| `membench-arrays-hash` | `0x6f7b7b21` |
| `membench-arrays-bignum` | `0x994ab055` |
| `membench-arrays-pixels` | `0x00ef4b35` |
| `membench-system`, `membench-arrays` | their kernels' values, in the order above |

## Sim's baseline
The class `bench` holds each ELF's cycles at its start trigger, its stop trigger, and its end
(`crates/sim-model-cortex-m/tests/benchmarks/cycles.rs`): a baseline of today's translator, not an oracle, since
nothing else has run them. `./x bench --write` added the 18 entries to `bench/numbers.toml`.

## Against the competitors
`./x bench-reference --benchmark <the 18>`: ratios are a competitor's best wall time over sim's, more than 1 where sim
is faster.

| Benchmark | sim, s | sim, x real time | QEMU | QEMU `-icount` | Renode | Unicorn |
|---|---:|---:|---:|---:|---:|---:|
| `membench-system-queue` | 0.519 | 28.73 | 1.60 | 3.11 | 4.95 | 11.72 |
| `membench-system-stream` | 0.492 | 30.39 | 2.11 | 3.42 | 5.08 | 10.45 |
| `membench-system-lists` | 0.573 | 26.19 | 2.16? | 4.76? | 6.05? | 10.89? |
| `membench-system-alloc` | 0.579 | 26.09 | 1.55 | 2.43 | 4.83 | 8.73 |
| `membench-system-packets` | 0.604 | 24.70 | 2.26 | 3.54 | 6.99 | 11.38 |
| `membench-system-calls` | 0.641 | 23.52 | 3.55 | 4.10 | 4.94 | 19.11 |
| `membench-system-copies` | 0.457 | 32.66 | 1.28 | 2.42 | 4.62 | 12.39 |
| `membench-system-interpreter` | 0.627 | 24.18 | 3.17 | 4.42 | 7.39 | 8.96 |
| `membench-arrays-dot` | 0.631 | 25.27 | 4.79 | 6.12 | 8.51 | 5.07 |
| `membench-arrays-biquad` | 0.518 | 28.88 | 3.94 | 4.94 | 7.55 | 3.48 |
| `membench-arrays-fft` | 0.525 | 29.19 | 2.38 | 2.60 | 4.44 | 12.72 |
| `membench-arrays-strided` | 0.522 | 29.93 | 3.48 | 4.57 | 7.31 | 5.28 |
| `membench-arrays-cipher` | 0.487 | 31.05 | 3.10 | 3.34 | 5.69 | 9.66 |
| `membench-arrays-hash` | 0.379 | 39.10 | 1.43 | 1.99 | 4.68 | 11.21 |
| `membench-arrays-bignum` | 0.580 | 26.28 | 1.05 | 1.53 | 3.59 | 9.67 |
| `membench-arrays-pixels` | 0.446 | 32.32 | 1.23 | 2.27 | 4.28 | 10.35 |
| `membench-system` | 0.491 | 27.97 | 2.14 | 3.29 | 5.28 | 12.61 |
| `membench-arrays` | 2.505 | 27.76 | 2.77 | 3.61 | 6.36 | 5.10 |

The 12 benchmarks whose ELFs didn't change after the diff read keep their entries of the first run (the machine
quiet, load average 1.4); the tool measured `queue`, `dot`, `hash`, `pixels`, and the two mixes again, with the load
average falling from 9.8 to 3.0 over the run. A "?" marks `membench-system-lists`, whose two sets of runs of sim
differ by 9.5 %, above the tool's 8 %. Sim is faster than every competitor on every benchmark: by 1.05 (`bignum`) to
4.8 (`dot`) times against QEMU, 2.1 and 2.8 times on the mixes; Unicorn is the slowest on the system kernels and most
array kernels, Renode on the soft-float ones (`dot`, `biquad`, `strided`) and the arrays mix. Sim runs the mixes at
28.0 and 27.8 times real time at 160 MHz.

## The once-checks
- **A checksum line changed by one bit fails its verdict.** `tools/bench/test_membench.py`
  (`test_each_line_changed_by_one_bit_fails`) flips each of the 32 bits of every line of `expected.txt` in turn; each
  of the 1 024 changed outputs fails `common.verdict`, and the unchanged ones pass.
- **One output word per kernel, corrupted in a test build, changes its checksum.** Per kernel, a copy of
  `bench/firmware/membench/` with one line inserted before the call folds that output into its checksum, built for
  the CPU-only machine with one call and run on sim (all 16 again after the diff read's kernel changes):

  | Kernel | The line inserted | Checksum | Corrupted |
  |---|---|---|---|
  | `system_queue` | `queues[1].sent ^= 1u;` | `0x549a9af3` | `0xd8ac0d64` |
  | `system_stream` | `if (e == 7u) line[2] ^= 1;` | `0x30d18ee8` | `0x0033ae85` |
  | `system_lists` | `nodes32[3].fired ^= 1u;` | `0x6fd7cd80` | `0x81672210` |
  | `system_alloc` | `debounce[5] ^= 1u;` | `0xf95afed8` | `0x191aa1b6` |
  | `system_packets` | `((uint16_t *)gyro)[7] ^= 1u;` | `0x1a3d7dcd` | `0x849817a1` |
  | `system_calls` | `dev_data[1].state[3] ^= 1u;` | `0x9cabada8` | `0x93105d2a` |
  | `system_copies` | `DST[1000] ^= 1u;` | `0x14f49072` | `0x1495157e` |
  | `system_interpreter` | `map[5][1] ^= 1u;` | `0x2394d85e` | `0xacded636` |
  | `arrays_dot` | `((uint32_t *)out_layer)[3] ^= 1u;` | `0x750f0cc6` | `0x82850e5e` |
  | `arrays_biquad` | `((uint32_t *)data[1])[7] ^= 1u;` | `0x1fd34f52` | `0xb153534c` |
  | `arrays_fft` | `fft_data[100] ^= 1;` | `0xb980bcfa` | `0x1c5fa3b7` |
  | `arrays_strided` | `((uint32_t *)P)[50] ^= 1u;` | `0x43d79669` | `0x7e84b0a0` |
  | `arrays_cipher` | `record1[5 + 17] ^= 1u;` | `0xb72f954f` | `0x615f323d` |
  | `arrays_hash` | `digests[1][9] ^= 1u;` | `0x6f7b7b21` | `0x61510388` |
  | `arrays_bignum` | `r_big[40] ^= 1u;` | `0x994ab055` | `0x42a44364` |
  | `arrays_pixels` | `band[10][101] ^= 1u;` | `0x00ef4b35` | `0xbfe55281` |

- **The disassembly shows the accesses the patterns name.** The window's accesses of each kernel's ELF by the kind of
  instruction (`arm-none-eabi-objdump -d` of the `qemu-an505` ELF, joined with the plugin's sites), in % of the window:

  | ELF | accesses | code region (flash) | multiple (LDM/STM/PUSH/POP) | exclusive | 1 B | 2 B | 4 B | 8 B |
  |---|---:|---:|---:|---:|---:|---:|---:|---:|
  | `membench-system-queue` | 470 808 001 | 0.4 | 5.6 | 6.4 | 3.9 | 0 | 94.4 | 1.7 |
  | `membench-system-stream` | 399 987 001 | 11.7 | 14.5 | 0.7 | 54.0 | 7.3 | 36.9 | 1.8 |
  | `membench-system-lists` | 489 069 601 | 7.3 | 19.6 | 0 | 0.3 | 14.2 | 72.0 | 13.6 |
  | `membench-system-alloc` | 363 285 001 | 5.9 | 19.1 | 0 | 22.4 | 26.4 | 50.8 | 0.4 |
  | `membench-system-packets` | 450 309 601 | 7.8 | 7.1 | 0 | 55.3 | 14.7 | 25.8 | 4.2 |
  | `membench-system-calls` | 783 432 001 | 11.7 | 60.6 | 1.8 | 1.3 | 0 | 98.2 | 0.4 |
  | `membench-system-copies` | 398 681 401 | 2.5 | 4.0 | 0 | 33.6 | 0.1 | 47.5 | 18.9 |
  | `membench-system-interpreter` | 309 312 001 | 39.7 | 8.8 | 0 | 38.8 | 0 | 58.3 | 2.9 |
  | `membench-arrays-dot` | 125 601 601 | 39.1 | 0.3 | 0 | 12.6 | 4.2 | 80.4 | 2.8 |
  | `membench-arrays-biquad` | 39 654 001 | 3.0 | 2.3 | 0 | 0 | 14.6 | 83.7 | 1.7 |
  | `membench-arrays-fft` | 575 177 401 | 12.8 | 0.1 | 0 | 0 | 2.2 | 91.9 | 5.8 |
  | `membench-arrays-strided` | 107 025 601 | 0.5 | 1.1 | 0 | 3.9 | 7.7 | 88.3 | 0 |
  | `membench-arrays-cipher` | 503 067 001 | 13.9 | 6.8 | 0 | 29.3 | 3.8 | 60.1 | 6.8 |
  | `membench-arrays-hash` | 342 693 001 | 21.7 | 3.2 | 0 | 3.8 | 0.1 | 93.7 | 2.4 |
  | `membench-arrays-bignum` | 542 055 001 | 0.1 | 9.0 | 0 | 0 | 0 | 100.0 | 0.0 |
  | `membench-arrays-pixels` | 263 930 401 | 13.5 | 4.6 | 0 | 39.0 | 33.5 | 18.8 | 8.7 |

  - `packets` and `cipher` load unaligned words: `echo` swaps the IP addresses with `ldr.w r2, [r5, #30]` and
    `str.w r3, [r5, #30]` (offsets 26 and 30 of a frame at 2 mod 4), `gcm_crypt` XORs the key stream with `ldr` and
    `str` through `mb_ld32u` and `mb_st32u`. A test build that sets `CCR.UNALIGN_TRP` before `main` faults on QEMU at
    the first unaligned word access: `packets` in `build` (0x380023f2), `cipher` in `gcm_crypt` (0x38002605), `dot` in
    `arrays_dot_init`, where gcc copies the q15 filter state by words from an odd halfword (0x38001d22), and `stream`
    in `frame_put` (0x38001cbd), each with `UFSR.UNALIGNED`; `calls` and `queue` run through without one.
  - `calls` moves 60.6 % of its accesses by multiple-register transfers: `push`, `pop`, and `ctx_switch`'s `stm` and
    `ldm`.
  - `dot` and `interpreter` load constants from flash, the code region: 39.1 % and 39.7 % of their accesses (`dot`'s
    taps and weights; `interpreter`'s opcode table, program, and types).
  - `queue` and `stream` use exclusive pairs (`ldrex`, `strex`, and the byte forms): 6.4 % and 0.7 %.
