# Route maps: A against C over seven chip shapes

Nothing merged. Branches (this repository): `route-maps-apk` (A+P+K), `route-maps-c` (C), `route-maps-cx` (C-x),
`route-maps-cm` (C+M), each the previous study's branch plus `study route-maps: the bench machine's chip shape picked
by ROUTE_MAP` (`crates/sim-model-bench/src/maps.rs`). Patches in `target/scratch/rm/patches/`, the maps as built
(`base size executable`, one line per target) in `target/scratch/rm/maps/`, raw numbers and listings in
`target/scratch/rm/out/`, scripts `rm/measure.sh`, `rm/all.sh`, `rm/py/tables.py`.

## The rule, fixed before the numbers
Per map, a scheme's **regret** = the mean over the 12 benchmarks (8 membench-registers, coremark, arrays-dot,
statemate, membench-code, all on that map's runner) of `window / best window of the compared schemes on that map - 1`.
**Pick the scheme whose worst regret over the seven maps is least; within 1 point, the smaller helpers on the largest
map.** Regret is per map, so the hardest map (the whole U585) does not decide for every scheme by itself; a scheme loses
by being far from the best somewhere. The same rule judges C against C+M.

## The maps
Every map keeps flash (0x0800_0000, 2 MB), SRAM (0x2000_0000, 768 KB) and the five bench blocks (4 KB at
0x4040_1000/2000/3000/4000/D000) as targets, the rest dummies answering BusFault; bench firmware unchanged; the
benchmarks' verdicts (checksums, output) passed on every runner.

| map | targets | 16 MB with several windows | source |
|---|---:|---|---|
| 1 full U585 | 219 | 0x40:52 0x42:31 0x46:23 0x50:47 0x52:31 0x56:23 | exact: `specs/hardware/stm32u585/ref/inventory.toml` (101 peripherals + secure aliases), flash/SRAM C-bus and secure aliases, SRAM4 (+alias), FMC/OCTOSPI 256 MB windows |
| 1b U585, SRAM1/2/3 split | 221 | as 1, plus 0x20:3 | as 1, SRAM1 192K / SRAM2 64K / SRAM3 512K three targets over the one RAM (an author's choice the RM allows) |
| 2 nRF53-like | 91 | 0x40:47 0x50:42 | approximate (memory): 42 peripheral ids, 4 KB at 0x4000_0000 + id*4K, secure aliases at 0x5000_0000 |
| 3 RP2040-like | 46 | 0x40:32 0x50:6 | approximate: 27 APB at 16 KB steps, AHB at 0x5000_0000, SIO 0xD000_0000, ROM, XIP windows, SRAM alias 0x2100_0000 |
| 4 G0-like | 28 | 0x40:23 0x50:3 | approximate: 21 peripherals of 1 KB |
| 5 bench (adopted) | 53 | 0x40:51 | `route-study-map` |
| 6 synthetic | 107 | 0x40:56 0x41:22 0x42:27 | xorshift32 seed 0x5EED2026: 100 windows, sizes 4 B..64 KB, gaps 4 B..4 MB log-uniform, upward from 0x4000_0000 |
| CPU-only | 2 | none | `profile` runner |

Schemes: **A+P+K** and **C** as in `route-study.md`. **C-x**: the general ordering variant, every executable target
(`peek` is Some, a property the author declares) compared first in description order, then C's tree over the rest
(the plain tree past 8 executable windows). **C+M**: C, plus the core's marks without 16 MB: per executable window a
flag and an area of bits, the write's hot test a compare per executable window against constants, then its flag
(`crates/sim-engine/src/code.rs`). The first C+M build kept the flags in a `Vec` (bounds-check panic path, so a push);
its numbers are in `rm/tables-cm1-vec.md`; the tables below are the fixed one (flags inline).

## Tables
Per access: (window - reference) / accesses (reads + writes, callgrind), host instructions; reference c2b35af76 (bisection) on the realistic map for the register benchmarks, on the CPU-only machine for the others. RAM/flash = mean of coremark, arrays-dot, statemate run on that map's runner (no peripheral access): what RAM and flash pay. Frame: pushes before the route's first instruction, forms 0 2 3 6 7 / 1 4 5 8 9.

### CPU-only

| scheme | coremark | dot | statemate | RAM/flash mean | membench-code | frame | helpers B | .text |
|---|---:|---:|---:|---:|---:|---|---:|---:|
| A+P+K | -17.73 | -21.31 | -12.69 | -17.24 | -7.40 | 0 0 0 0 0 / 0 0 0 0 0 | 1412 | 586925 |
| C | -20.31 | -25.03 | -14.43 | -19.92 | -8.97 | 0 0 0 0 0 / 0 0 0 0 0 | 1326 | 585117 |
| C-x (exec first) | -19.20 | -23.47 | -12.63 | -18.43 | -8.10 | 0 0 0 0 0 / 0 0 0 0 0 | 1402 | 587885 |
| C+M (marks per exec window) | -18.32 | -24.19 | -9.30 | -17.27 | -4.39 | 0 0 0 0 0 / 1 1 1 1 1 | 1532 | 585821 |

### 1 full U585

| scheme | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | RAM/flash mean | membench-code | frame | helpers B | .text | build s |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|
| A+P+K | -113.0 | -79.5 | -60.0 | -24.6 | -86.8 | -48.2 | -121.8 | -83.4 | -0.27 | 1.72 | 2.53 | 1.33 | 6.29 | 3 4 4 4 4 / 4 5 5 5 5 | 5753 | 599613 | 6 |
| C | -122.8 | -84.7 | -66.6 | -28.2 | -115.5 | -55.7 | -129.9 | -91.5 | -1.53 | 0.69 | -0.77 | -0.53 | 19.40 | 0 0 0 3 3 / 0 0 0 0 0 | 16840 | 624045 | 8 |
| C-x (exec first) | -117.1 | -83.4 | -66.3 | -33.5 | -92.4 | -55.4 | -123.9 | -88.8 | -8.96 | -10.46 | -9.09 | -9.50 | 14.30 | 0 0 0 3 3 / 0 0 0 3 3 | 16768 | 624253 | 8 |
| C+M (marks per exec window) | -121.9 | -83.0 | -64.0 | -25.4 | -108.9 | -52.2 | -129.8 | -89.6 | 0.97 | 1.69 | 5.65 | 2.77 | 24.02 | 0 0 0 3 3 / 1 1 1 1 1 | 17093 | 625229 | 8 |

### 1b U585, SRAM1/2/3 split

| scheme | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | RAM/flash mean | membench-code | frame | helpers B | .text | build s |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|
| A+P+K | -112.8 | -77.2 | -57.3 | -21.6 | -85.0 | -43.3 | -121.8 | -81.8 | 5.78 | 6.23 | 6.56 | 6.19 | 10.59 | 3 4 4 4 4 / 4 5 5 5 5 | 6802 | 604061 | 7 |
| C | -123.9 | -86.0 | -67.7 | -28.8 | -115.1 | -57.3 | -130.9 | -92.6 | -2.58 | -0.14 | -3.47 | -2.06 | 19.57 | 0 0 0 3 3 / 0 0 0 0 0 | 18476 | 627181 | 8 |
| C-x (exec first) | -109.9 | -80.0 | -60.7 | -32.4 | -85.9 | -48.0 | -117.9 | -82.9 | -7.44 | -8.77 | -9.01 | -8.41 | 13.44 | 0 1 1 3 3 / 0 0 0 0 0 | 16231 | 626669 | 8 |
| C+M (marks per exec window) | -120.3 | -84.3 | -62.2 | -26.9 | -84.4 | -45.6 | -130.8 | -87.9 | -0.00 | 0.82 | -0.89 | -0.03 | 20.20 | 0 0 0 3 3 / 0 0 0 3 3 | 17881 | 626237 | 7 |

### 2 nRF53-like

| scheme | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | RAM/flash mean | membench-code | frame | helpers B | .text | build s |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|
| A+P+K | -118.8 | -83.2 | -68.3 | -33.8 | -116.7 | -58.9 | -124.9 | -90.7 | -10.11 | -8.01 | -9.85 | -9.32 | -2.21 | 0 0 0 3 3 / 0 0 0 0 0 | 4199 | 596589 | 6 |
| C | -125.0 | -87.5 | -69.6 | -32.0 | -119.7 | -59.4 | -131.9 | -94.3 | -5.41 | -3.57 | -6.17 | -5.05 | 0.98 | 0 0 0 3 3 / 0 0 0 0 0 | 8954 | 601965 | 6 |
| C-x (exec first) | -120.8 | -84.7 | -69.8 | -35.3 | -118.2 | -61.6 | -126.9 | -92.5 | -10.61 | -11.20 | -10.06 | -10.62 | -2.33 | 0 0 0 3 3 / 0 0 0 0 0 | 8661 | 600717 | 7 |
| C+M (marks per exec window) | -124.1 | -86.1 | -67.3 | -29.7 | -113.1 | -56.2 | -131.9 | -92.6 | -3.40 | -2.72 | -1.04 | -2.38 | 4.01 | 0 0 0 3 3 / 1 1 1 1 1 | 9134 | 601101 | 6 |

### 3 RP2040-like

| scheme | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | RAM/flash mean | membench-code | frame | helpers B | .text | build s |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|
| A+P+K | -119.2 | -81.4 | -64.2 | -25.4 | -89.8 | -46.6 | -126.9 | -87.6 | -0.46 | 1.69 | 2.43 | 1.22 | 5.93 | 3 4 4 4 4 / 4 5 5 5 5 | 5789 | 596605 | 6 |
| C | -128.6 | -88.6 | -72.0 | -33.2 | -121.0 | -60.4 | -135.9 | -96.9 | -6.94 | -4.90 | -6.89 | -6.24 | -0.02 | 0 0 0 3 3 / 0 0 0 0 0 | 6149 | 599101 | 5 |
| C-x (exec first) | -120.8 | -87.0 | -69.7 | -35.8 | -116.7 | -61.3 | -126.9 | -92.7 | -10.60 | -10.89 | -10.06 | -10.52 | -2.32 | 0 0 0 3 3 / 0 0 0 0 0 | 5868 | 598109 | 6 |
| C+M (marks per exec window) | -127.7 | -87.5 | -70.1 | -31.3 | -114.4 | -57.6 | -135.8 | -95.5 | -5.40 | -4.19 | -2.50 | -4.03 | 3.68 | 0 0 0 3 3 / 1 1 1 1 1 | 6292 | 596349 | 5 |

### 4 G0-like

| scheme | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | RAM/flash mean | membench-code | frame | helpers B | .text | build s |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|
| A+P+K | -117.9 | -84.0 | -65.9 | -32.8 | -94.0 | -54.0 | -124.9 | -89.0 | -8.16 | -7.12 | -9.03 | -8.11 | -0.38 | 0 0 0 3 3 / 0 0 0 3 3 | 4025 | 597245 | 5 |
| C | -128.6 | -101.9 | -72.5 | -33.6 | -120.3 | -62.0 | -135.9 | -98.0 | -7.61 | -6.94 | -5.94 | -6.83 | -0.27 | 0 0 0 3 3 / 0 0 0 0 0 | 5990 | 598925 | 6 |
| C-x (exec first) | -121.7 | -86.9 | -68.5 | -34.8 | -95.5 | -57.1 | -128.9 | -92.1 | -8.86 | -10.52 | -9.34 | -9.57 | -0.78 | 0 0 0 3 3 / 0 0 0 3 3 | 5183 | 597501 | 6 |
| C+M (marks per exec window) | -127.8 | -100.9 | -70.7 | -31.7 | -113.7 | -59.1 | -135.8 | -96.6 | -6.08 | -6.24 | -1.56 | -4.63 | 3.31 | 0 0 0 3 3 / 1 1 1 1 1 | 6123 | 598285 | 5 |

### 5 bench (adopted)

| scheme | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | RAM/flash mean | membench-code | frame | helpers B | .text | build s |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|
| A+P+K | -118.9 | -82.9 | -68.1 | -33.5 | -115.2 | -58.1 | -124.9 | -90.6 | -9.67 | -7.44 | -9.75 | -8.95 | -1.82 | 0 0 0 3 3 / 0 0 0 0 0 | 4097 | 595261 | 6 |
| C | -127.1 | -88.5 | -71.3 | -32.2 | -119.8 | -60.3 | -133.9 | -95.9 | -5.63 | -4.50 | -5.23 | -5.12 | 0.71 | 0 0 0 3 3 / 0 0 0 0 0 | 6750 | 596765 | 5 |
| C-x (exec first) | -121.0 | -85.8 | -69.9 | -35.6 | -116.7 | -61.4 | -126.9 | -92.7 | -10.61 | -11.20 | -10.06 | -10.62 | -2.32 | 0 0 0 3 3 / 0 0 0 0 0 | 6687 | 598797 | 6 |
| C+M (marks per exec window) | -126.3 | -87.4 | -69.4 | -30.4 | -113.2 | -57.4 | -133.9 | -94.4 | -4.08 | -3.76 | -0.84 | -2.90 | 4.25 | 0 0 0 3 3 / 1 1 1 1 1 | 6903 | 596781 | 6 |

### 6 synthetic

| scheme | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | RAM/flash mean | membench-code | frame | helpers B | .text | build s |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|
| A+P+K | -113.5 | -81.1 | -63.7 | -32.0 | -91.8 | -52.6 | -119.9 | -85.8 | -8.17 | -7.13 | -9.03 | -8.11 | -0.32 | 0 0 0 3 3 / 0 0 0 3 3 | 4133 | 596285 | 6 |
| C | -124.8 | -87.1 | -69.0 | -30.5 | -117.8 | -58.4 | -131.9 | -93.7 | -4.11 | -3.16 | -4.31 | -3.86 | 1.91 | 0 0 0 3 3 / 0 0 0 0 0 | 11482 | 604525 | 6 |
| C-x (exec first) | -118.0 | -84.6 | -66.7 | -34.1 | -93.3 | -55.9 | -124.9 | -89.5 | -8.86 | -10.82 | -9.34 | -9.67 | -0.78 | 0 0 0 3 3 / 0 0 0 3 3 | 9825 | 602381 | 6 |
| C+M (marks per exec window) | -123.9 | -86.0 | -67.1 | -28.7 | -111.2 | -55.5 | -131.8 | -92.2 | -2.56 | -2.43 | 0.08 | -1.64 | 5.08 | 0 0 0 3 3 / 1 1 1 1 1 | 11619 | 603597 | 6 |

### Spread over the seven maps (1, 1b, 2-6)

| scheme | metric | worst | median | best | worst on |
|---|---|---:|---:|---:|---|
| A+P+K | registers, mean of 8 per access | -75.11 | -80.13 | -86.90 | 1b U585, SRAM1/2/3 split |
| A+P+K | RAM/flash per access | 6.19 | -8.11 | -9.32 | 1b U585, SRAM1/2/3 split |
| A+P+K | membench-code per access | 10.59 | -0.32 | -2.21 | 1b U585, SRAM1/2/3 split |
| C | registers, mean of 8 per access | -86.87 | -89.92 | -94.11 | 1 full U585 |
| C | RAM/flash per access | -0.53 | -5.05 | -6.83 | 1 full U585 |
| C | membench-code per access | 19.57 | 0.98 | -0.27 | 1b U585, SRAM1/2/3 split |
| C-x (exec first) | registers, mean of 8 per access | -77.20 | -85.70 | -88.86 | 1b U585, SRAM1/2/3 split |
| C-x (exec first) | RAM/flash per access | -8.41 | -9.67 | -10.62 | 1b U585, SRAM1/2/3 split |
| C-x (exec first) | membench-code per access | 14.30 | -0.78 | -2.33 | 1 full U585 |
| C+M (marks per exec window) | registers, mean of 8 per access | -80.31 | -87.63 | -92.03 | 1b U585, SRAM1/2/3 split |
| C+M (marks per exec window) | RAM/flash per access | 2.77 | -2.38 | -4.63 | 1 full U585 |
| C+M (marks per exec window) | membench-code per access | 24.02 | 4.25 | 3.31 | 1 full U585 |

### Regret, route schemes (A, C, C-x)

| map | A+P+K | C | C-x (exec first) |
|---|---:|---:|---:|
| 1 full U585 | 12.85 % | 5.61 % | 5.36 % |
| 1b U585, SRAM1/2/3 split | 16.60 % | 3.73 % | 9.41 % |
| 2 nRF53-like | 3.23 % | 3.17 % | 1.36 % |
| 3 RP2040-like | 17.22 % | 2.27 % | 2.76 % |
| 4 G0-like | 10.59 % | 1.22 % | 7.75 % |
| 5 bench (adopted) | 4.57 % | 3.03 % | 2.16 % |
| 6 synthetic | 8.51 % | 2.88 % | 5.45 % |
| **worst** | **17.22 %** (3 RP2040-like) | **5.61 %** (1 full U585) | **9.41 %** (1b U585, SRAM1/2/3 split) |

### Regret, C against C+M

| map | C | C+M (marks per exec window) |
|---|---:|---:|
| 1 full U585 | 0.00 % | 4.07 % |
| 1b U585, SRAM1/2/3 split | 0.00 % | 7.79 % |
| 2 nRF53-like | 0.00 % | 3.76 % |
| 3 RP2040-like | 0.00 % | 3.57 % |
| 4 G0-like | 0.00 % | 3.55 % |
| 5 bench (adopted) | 0.00 % | 3.48 % |
| 6 synthetic | 0.00 % | 3.33 % |
| **worst** | **0.00 %** (1 full U585) | **7.79 %** (1b U585, SRAM1/2/3 split) |

### Regret, all four

| map | A+P+K | C | C-x (exec first) | C+M (marks per exec window) |
|---|---:|---:|---:|---:|
| 1 full U585 | 12.85 % | 5.61 % | 5.36 % | 10.02 % |
| 1b U585, SRAM1/2/3 split | 16.60 % | 3.73 % | 9.41 % | 11.61 % |
| 2 nRF53-like | 3.23 % | 3.17 % | 1.36 % | 7.09 % |
| 3 RP2040-like | 17.22 % | 2.27 % | 2.76 % | 5.94 % |
| 4 G0-like | 10.59 % | 1.22 % | 7.75 % | 4.84 % |
| 5 bench (adopted) | 4.57 % | 3.03 % | 2.16 % | 6.65 % |
| 6 synthetic | 8.51 % | 2.88 % | 5.45 % | 6.34 % |
| **worst** | **17.22 %** (3 RP2040-like) | **5.61 %** (1 full U585) | **9.41 %** (1b U585, SRAM1/2/3 split) | **11.61 %** (1b U585, SRAM1/2/3 split) |

### C+M against C, per write (window difference / writes)

| map | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | membench-code |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| CPU-only |  |  |  |  |  |  |  |  | 8.57 | 11.18 | 8.00 | 8.38 |
| 1 full U585 | 9.26 | 10.03 | 9.74 | 10.17 | 9.02 | 9.42 | 12.97 | 9.82 | 10.72 | 13.48 | 10.00 | 8.45 |
| 1b U585, SRAM1/2/3 split | 36.21 | 9.56 | 20.07 | 6.89 | 41.63 | 31.62 | 39.91 | 24.14 | 11.08 | 12.87 | 4.02 | 1.16 |
| 2 nRF53-like | 8.87 | 8.05 | 8.33 | 8.17 | 8.99 | 8.61 | 12.57 | 8.70 | 8.66 | 11.50 | 8.00 | 5.55 |
| 3 RP2040-like | 8.47 | 6.06 | 6.91 | 6.99 | 8.96 | 7.80 | 11.59 | 7.70 | 6.63 | 9.52 | 6.84 | 6.77 |
| 4 G0-like | 8.47 | 6.06 | 6.91 | 6.66 | 8.96 | 7.80 | 11.59 | 7.63 | 6.57 | 9.49 | 6.83 | 6.57 |
| 5 bench (adopted) | 8.48 | 6.07 | 6.91 | 6.67 | 8.97 | 7.80 | 12.19 | 7.67 | 6.67 | 9.94 | 6.83 | 6.48 |
| 6 synthetic | 8.48 | 6.07 | 6.91 | 6.67 | 8.97 | 7.80 | 12.18 | 7.67 | 6.67 | 9.90 | 6.83 | 5.79 |


Build seconds are one incremental release build each (fat LTO) on a loaded machine: no difference between the schemes
shows above that noise (A 5-7 s, C 5-8 s, the largest on the U585 maps for both).

## What the numbers say

**The spread.** Worst case over the seven maps, per access (reference as above; lower is better):

| | registers (mean of 8) | RAM/flash | membench-code | worst regret | helpers, U585 | .text, U585 |
|---|---:|---:|---:|---:|---:|---:|
| A+P+K | -75.1 (1b) | **+6.19** (1b) | +10.6 (1b) | 17.2 % (RP2040) | 5 753 | 599 613 |
| C | **-86.9** (1) | -0.53 (1) | +19.6 (1b) | **5.6 %** (U585) | 16 840 | 624 045 |
| C-x | -77.2 (1b) | **-8.41** (1b) | +14.3 (1) | 9.4 % (1b) | 16 768 | 624 253 |

Medians: registers A -80.1, C -89.9, C-x -85.7; RAM/flash A -8.1, C -5.1, C-x -9.7.
- **A is the best RAM/flash scheme only where its layout assumptions hold** (nRF, G0, bench, synthetic: -8 to -9.3 per
  access, 3-4 better than C). Where they don't, it is the worst of all: on the U585 and the RP2040 shape RAM pays
  +1.2/+1.3 and every form pushes 3-5 before the route (the frame result of the previous study is gone); on 1b +6.2.
- **C degrades smoothly with the window count and with nothing else**: RAM/flash from -6.8 (28 windows) to -0.5 (219),
  about one compare per doubling, frames identical on every map (word reads 3, the model call; everything else 0).
  Best on the register benchmarks on every map.
- **C-x** is the best on RAM/flash everywhere (-8.4 to -10.6, flat in the window count), but each peripheral access pays
  the executable compares first, and on 1, G0 and synthetic LLVM puts 3 pushes on the word writes: 3 to 25 worse per
  access on the writes benchmark than C (U585 -92.4 vs -115.5, G0 -95.5 vs -120.3).

**Pick by the rule: C** (worst regret 5.6 % on the full U585, against C-x 9.4 % and A 17.2 %). C is also ahead of A on
each workload separately in the worst case (registers -86.9 vs -75.1; RAM/flash -0.5 vs +6.2), so the pick does not
hang on the rule's weighting of 8 register to 4 memory benchmarks. Its price is code: helpers grow ~57 B per window
(6.0 KB at 28 windows, 16.8 KB at 219; .text +24 KB over A on the U585), since a narrow form keeps the whole tree.
With RAM-only weighting C-x would win; it is not a map tuning (see below) but a workload bet, and its cost is on the
peripheral side the register benchmarks measure.

## Layout assumptions each scheme encodes
- **A** (table + crowded tree + arms): (1) the 16 MB granule: RAM and flash are one load only if each is alone in its
  16 MB; split SRAM1/2/3 (1b) puts RAM behind the crowded tree (+6.2 per access, worst of all). (2) **The arms are
  the first 8 targets by index**: a target alone in its 16 MB with index >= 8 keeps the pointer arm (P is not compiled
  out), so every form pushes 3-5 before the route, RAM included. That is a statement about ordering: on the U585 the
  FMC/OCTOSPI windows at 0x6000_0000+ (index > 200), on the RP2040 shape SIO at 0xD000_0000 (index 45); any chip with
  a lone window above its crowded peripheral 16 MB has it. (3) Slots hold indices <= 253 (the U585 at 219 is close).
- **C** (one tree balanced by window count): no granule, no ordering, no slot width; the tree holds 512 windows
  (`tree::MOST`, a compile error past it). Cost is log2(windows) compares for every access, RAM included, and code
  linear in windows per form.
- **C-x**: no map tuning: the rule reads the author's `peek`, not addresses, and is balanced like C after it. It
  encodes two assumptions: memory accesses dominate peripheral ones (a workload assumption), and few executable windows
  (unrolled 8; each one more costs every peripheral access a compare: 1b's four make it 9.4 % regret). An ordering by
  "RAM first" picked by address or name would be hidden tuning; this one is not, but it trades the register
  benchmarks for the memory ones, so it should be judged as a workload choice, not as a free win.

## C+M: the core's marks without 16 MB
Per write, C+M against C (window difference / writes): +6 to +13 on every map with 2 executable windows (CPU-only
+8.0 to +11.2), +4 to +42 on 1b (4 executable windows; the register benchmarks' writes +20 to +42). Per access:
membench-code (writes into SRAM, which holds code) +3.0 to +4.6 worse (1b +0.6), RAM/flash +2.0 to +3.3 worse.
Frame: every write form pushes 1 before the route (LLVM's branchless select between the two windows' flags needs
a register; `rm/out/cm-cpu.s` write-9), against 0 in C. Helpers +130 to +250 B. Regret against C: 3.3 % to 7.8 %
(worst 1b). By the rule: **keep the 16 MB flag**. The reason: the flag is one shift and one byte load whatever the map;
a compare per executable window is two instructions each plus the flag, and grows with the executable windows. The
window granule doesn't help membench-code either: its writes land in the SRAM window that holds the code, so they take
the cold path in both (the cold path, `code::write` with an inlined copy of the tree, is ~20 instructions per write at
219 windows: C's membench-code +19.4 per access on the U585, A +6.3).

Not measured, the variant that would remove the compares: the marks tested at the route's leaf (the leaf knows its
target as a constant, so only an executable leaf loads its flag; peripherals pay nothing). It needs the bus to take
the marks test as a visitor argument (an API change).

**16 MB structures left with C + M**: none on an access's path. Left: `Bus::peek` (the translator's fetch and the
cold write-over-mark compare) still routes through `Routes` (slot table per 16 MB, built in `Bus::new`) and its
bisection; and dead code in the study branch (`Slot`, `Several`, `Crowd`, `read_rare`/`write_rare`, `parts`, only
`peek` and the A remnants use them). Peek could take C's tree with a peek visitor; then `parts` and the slot table go.

## Tests
Every runner passed the benchmark verdicts (checksums, output). `sim-engine` unit tests on C+M and C-x: all pass except
`a_translator_*costs_only_the_pages_it_uses` (1-2), which fail the same on `route-study-f13` (previous study), not
the route. C+M's marks seam (`marked`) and `Wide` (more than 8 executable windows, the run-time fallback) pass.
