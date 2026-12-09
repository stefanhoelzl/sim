Per access: (window - reference) / accesses (reads + writes, callgrind), host instructions; reference c2b35af76 (bisection) on the realistic map for the register benchmarks, on the CPU-only machine for the others. RAM/flash = mean of coremark, arrays-dot, statemate run on that map's runner (no peripheral access): what RAM and flash pay. Frame: pushes before the route's first instruction, forms 0 2 3 6 7 / 1 4 5 8 9.

### CPU-only

| scheme | coremark | dot | statemate | RAM/flash mean | membench-code | frame | helpers B | .text |
|---|---:|---:|---:|---:|---:|---|---:|---:|
| feature 13 (proto-f13-covers) | -19.63 | -24.83 | -13.05 | -19.17 | -12.63 | 0 0 0 0 0 / 1 1 1 1 1 | 1869 | 585645 |
| closure (codetrack) | -20.47 | -24.99 | -15.07 | -20.18 | -18.86 | 0 0 0 0 0 / 0 0 0 0 0 | 1321 | 585197 |
| shape 2: watched ranges (rejected) | -20.44 | -24.93 | -15.07 | -20.15 | -18.84 | 0 0 0 0 0 / 0 0 0 0 0 | 1342 | 585597 |
| Option<u16> as built (proto-f14-answer) | -20.47 | -24.99 | -15.07 | -20.18 | -18.86 | 0 0 0 0 0 / 0 0 0 0 0 | 1341 | 585229 |
| x1b: Option<TargetId>, TargetId an enum of 512 | -20.47 | -24.99 | -15.07 | -20.18 | -18.86 | 0 0 0 0 0 / 0 0 0 0 0 | 1342 | 585229 |
| x1: Written(NonZeroU32), Err in its niche | -20.47 | -24.99 | -15.07 | -20.18 | -18.86 | 0 0 0 0 0 / 0 0 0 0 0 | 1342 | 585229 |
| x2: proto + bench writes inline(always) | -20.47 | -24.99 | -15.07 | -20.18 | -18.86 | 0 0 0 0 0 / 0 0 0 0 0 | 1341 | 585229 |
| x3: x1 + table by slot, no tag test | -20.24 | -24.92 | -14.43 | -19.86 | -18.59 | 0 0 0 0 0 / 0 0 0 0 0 | 1397 | 585229 |

### 1 full U585

| scheme | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | RAM/flash mean | membench-code | frame | helpers B | .text | build s |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|
| feature 13 (proto-f13-covers) | -122.5 | -84.2 | -65.8 | -27.5 | -113.3 | -54.6 | -129.9 | -91.0 | -0.84 | 0.89 | 0.62 | 0.22 | 0.09 | 0 0 0 3 3 / 1 1 1 1 1 | 17415 | 624605 | 11 |
| closure (codetrack) | -123.1 | -84.9 | -67.1 | -28.6 | -117.7 | -56.5 | -129.9 | -91.9 | -1.55 | 1.00 | -1.41 | -0.65 | -6.04 | 0 0 0 3 3 / 0 0 0 0 0 | 16935 | 606189 | 14 |
| shape 2: watched ranges (rejected) | -123.1 | -84.9 | -67.1 | -28.6 | -117.7 | -56.5 | -129.9 | -91.9 | -1.52 | 1.06 | -1.41 | -0.62 | -6.01 | 0 0 0 3 3 / 0 0 0 0 0 | 16938 | 607101 | 7 |
| Option<u16> as built (proto-f14-answer) | -119.8 | -81.7 | -60.7 | -24.3 | -89.1 | -45.3 | -129.8 | -86.9 | 2.57 | 2.21 | 7.98 | 4.26 | -1.59 | 0 0 0 3 3 / 0 0 0 3 3 | 16366 | 606141 | 8 |
| x1b: Option<TargetId>, TargetId an enum of 512 | -123.1 | -84.9 | -67.1 | -28.6 | -117.7 | -56.5 | -129.9 | -91.9 | -1.55 | 1.00 | -1.41 | -0.65 | -6.04 | 0 0 0 3 3 / 0 0 0 0 0 | 16938 | 606189 | 7 |
| x1: Written(NonZeroU32), Err in its niche | -123.1 | -84.9 | -67.1 | -28.6 | -117.7 | -56.5 | -129.9 | -91.9 | -1.55 | 1.00 | -1.41 | -0.65 | -6.04 | 0 0 0 3 3 / 0 0 0 0 0 | 16938 | 606189 | 11 |
| x2: proto + bench writes inline(always) | -122.2 | -82.8 | -64.1 | -25.2 | -111.8 | -52.9 | -129.9 | -89.9 | 1.27 | 1.92 | 7.37 | 3.52 | -2.72 | 0 0 0 3 3 / 0 0 0 0 0 | 17372 | 618157 | 9 |
| x3: x1 + table by slot, no tag test | -122.7 | -84.6 | -66.4 | -28.1 | -114.1 | -55.1 | -129.9 | -91.3 | -1.10 | 1.12 | -0.67 | -0.21 | -5.58 | 0 0 0 3 3 / 0 0 0 0 0 | 17053 | 606285 | 11 |

### 1b U585, SRAM1/2/3 split

| scheme | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | RAM/flash mean | membench-code | frame | helpers B | .text | build s |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|
| feature 13 (proto-f13-covers) | -123.6 | -85.5 | -66.9 | -28.1 | -112.9 | -56.2 | -130.9 | -92.0 | -1.90 | 0.06 | -2.08 | -1.31 | -0.09 | 0 0 0 3 3 / 1 1 1 1 1 | 19103 | 627789 | 8 |
| closure (codetrack) | -124.3 | -86.4 | -68.5 | -29.5 | -118.7 | -58.7 | -130.9 | -93.2 | -2.85 | 0.13 | -3.69 | -2.13 | -6.38 | 0 0 0 3 3 / 0 0 0 0 0 | 19001 | 621117 | 12 |
| shape 2: watched ranges (rejected) | -124.3 | -86.4 | -68.5 | -29.5 | -118.7 | -58.7 | -130.9 | -93.2 | -2.82 | 0.19 | -3.69 | -2.10 | -6.36 | 0 0 0 3 3 / 0 0 0 0 0 | 18995 | 622269 | 8 |
| Option<u16> as built (proto-f14-answer) | -121.1 | -83.4 | -62.3 | -25.6 | -92.3 | -47.7 | -130.8 | -88.4 | 1.07 | 1.30 | 5.03 | 2.47 | -2.31 | 0 0 0 3 3 / 0 0 0 3 3 | 18363 | 620493 | 11 |
| x1b: Option<TargetId>, TargetId an enum of 512 | -124.3 | -86.3 | -68.4 | -29.2 | -118.7 | -58.7 | -130.9 | -93.1 | -2.73 | 0.15 | -3.61 | -2.06 | -6.19 | 0 0 0 3 3 / 0 0 0 0 0 | 18680 | 620797 | 8 |
| x1: Written(NonZeroU32), Err in its niche | -124.3 | -86.3 | -68.4 | -29.2 | -118.7 | -58.7 | -130.9 | -93.1 | -2.73 | 0.15 | -3.61 | -2.06 | -6.19 | 0 0 0 3 3 / 0 0 0 0 0 | 18680 | 620797 | 11 |
| x2: proto + bench writes inline(always) | -123.5 | -84.5 | -65.7 | -26.5 | -114.3 | -55.3 | -130.9 | -91.3 | -0.24 | 1.01 | 4.42 | 1.73 | -3.45 | 0 0 0 3 3 / 0 0 0 0 0 | 19365 | 620861 | 9 |
| x3: x1 + table by slot, no tag test | -124.0 | -86.2 | -67.9 | -29.0 | -114.4 | -57.5 | -130.9 | -92.7 | -2.61 | 0.19 | -3.58 | -2.00 | -6.16 | 0 0 0 3 3 / 0 0 0 0 0 | 18855 | 620941 | 9 |

### 2 nRF53-like

| scheme | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | RAM/flash mean | membench-code | frame | helpers B | .text | build s |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|
| feature 13 (proto-f13-covers) | -124.7 | -87.0 | -68.8 | -31.3 | -117.5 | -58.3 | -131.9 | -93.7 | -4.73 | -3.38 | -4.78 | -4.30 | -3.00 | 0 0 0 3 3 / 1 1 1 1 1 | 9519 | 602525 | 8 |
| closure (codetrack) | -125.3 | -87.5 | -69.9 | -32.3 | -121.9 | -60.0 | -131.9 | -94.5 | -5.24 | -3.26 | -6.71 | -5.07 | -8.96 | 0 0 0 3 3 / 0 0 0 0 0 | 8985 | 598205 | 9 |
| shape 2: watched ranges (rejected) | -125.3 | -87.5 | -69.9 | -32.3 | -121.9 | -60.0 | -131.9 | -94.5 | -5.21 | -3.19 | -6.71 | -5.04 | -8.94 | 0 0 0 3 3 / 0 0 0 0 0 | 8988 | 599165 | 6 |
| Option<u16> as built (proto-f14-answer) | -122.2 | -85.0 | -64.3 | -28.8 | -93.4 | -49.1 | -131.8 | -90.0 | -2.03 | -2.31 | 0.66 | -1.23 | -5.49 | 0 0 0 3 3 / 0 0 0 3 3 | 8508 | 598221 | 7 |
| x1b: Option<TargetId>, TargetId an enum of 512 | -125.3 | -87.5 | -69.9 | -32.3 | -121.9 | -60.0 | -131.9 | -94.5 | -5.24 | -3.26 | -6.71 | -5.07 | -8.96 | 0 0 0 3 3 / 0 0 0 0 0 | 8988 | 598205 | 7 |
| x1: Written(NonZeroU32), Err in its niche | -125.3 | -87.5 | -69.9 | -32.3 | -121.9 | -60.0 | -131.9 | -94.5 | -5.24 | -3.26 | -6.71 | -5.07 | -8.96 | 0 0 0 3 3 / 0 0 0 0 0 | 8988 | 598205 | 8 |
| x2: proto + bench writes inline(always) | -124.5 | -86.1 | -67.8 | -29.7 | -116.0 | -56.8 | -131.9 | -93.0 | -3.34 | -2.61 | 0.04 | -1.97 | -6.63 | 0 0 0 3 3 / 0 0 0 0 0 | 9460 | 596877 | 7 |
| x3: x1 + table by slot, no tag test | -124.9 | -87.3 | -69.3 | -31.8 | -118.3 | -58.8 | -131.9 | -94.0 | -5.01 | -3.18 | -6.07 | -4.75 | -8.69 | 0 0 0 3 3 / 0 0 0 0 0 | 9113 | 598301 | 8 |

### 3 RP2040-like

| scheme | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | RAM/flash mean | membench-code | frame | helpers B | .text | build s |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|
| feature 13 (proto-f13-covers) | -128.3 | -88.0 | -71.2 | -32.5 | -118.8 | -59.3 | -135.9 | -96.4 | -6.26 | -4.70 | -5.50 | -5.49 | -3.87 | 0 0 0 3 3 / 1 1 1 1 1 | 6718 | 599661 | 5 |
| closure (codetrack) | -128.9 | -88.7 | -72.5 | -33.7 | -123.2 | -61.2 | -135.9 | -97.3 | -7.01 | -4.68 | -7.53 | -6.40 | -10.03 | 0 0 0 3 3 / 0 0 0 0 0 | 6132 | 595309 | 9 |
| shape 2: watched ranges (rejected) | -128.9 | -88.7 | -72.5 | -33.7 | -123.2 | -61.2 | -135.9 | -97.3 | -6.98 | -4.61 | -7.53 | -6.37 | -10.01 | 0 0 0 3 3 / 0 0 0 0 0 | 6135 | 596285 | 6 |
| Option<u16> as built (proto-f14-answer) | -125.8 | -85.7 | -66.4 | -30.0 | -96.1 | -50.4 | -135.8 | -92.6 | -3.15 | -3.58 | 0.15 | -2.19 | -6.00 | 0 0 0 3 3 / 0 0 0 3 3 | 5413 | 595117 | 7 |
| x1b: Option<TargetId>, TargetId an enum of 512 | -128.9 | -88.7 | -72.5 | -33.7 | -123.2 | -61.2 | -135.9 | -97.3 | -7.01 | -4.68 | -7.53 | -6.40 | -10.03 | 0 0 0 3 3 / 0 0 0 0 0 | 6135 | 595309 | 6 |
| x1: Written(NonZeroU32), Err in its niche | -128.9 | -88.7 | -72.5 | -33.7 | -123.2 | -61.2 | -135.9 | -97.3 | -7.01 | -4.68 | -7.53 | -6.40 | -10.03 | 0 0 0 3 3 / 0 0 0 0 0 | 6135 | 595309 | 7 |
| x2: proto + bench writes inline(always) | -128.2 | -86.8 | -69.9 | -30.8 | -118.7 | -58.0 | -135.9 | -95.6 | -4.46 | -3.88 | -0.47 | -2.93 | -7.14 | 0 0 0 3 3 / 0 0 0 0 0 | 6471 | 593853 | 6 |
| x3: x1 + table by slot, no tag test | -128.5 | -88.4 | -71.8 | -33.1 | -119.5 | -59.8 | -135.9 | -96.7 | -6.56 | -4.56 | -6.78 | -5.97 | -9.58 | 0 0 0 3 3 / 0 0 0 0 0 | 6248 | 595405 | 7 |

### 4 G0-like

| scheme | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | RAM/flash mean | membench-code | frame | helpers B | .text | build s |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|
| feature 13 (proto-f13-covers) | -128.3 | -101.4 | -71.7 | -32.9 | -118.1 | -60.9 | -135.9 | -97.5 | -6.93 | -6.75 | -4.56 | -6.08 | -4.07 | 0 0 0 3 3 / 1 1 1 1 1 | 6551 | 599437 | 5 |
| closure (codetrack) | -129.1 | -102.1 | -73.2 | -34.0 | -122.5 | -62.8 | -135.9 | -98.6 | -7.71 | -6.75 | -6.58 | -7.01 | -10.24 | 0 0 0 3 3 / 0 0 0 0 0 | 6009 | 595357 | 8 |
| shape 2: watched ranges (rejected) | -129.1 | -102.1 | -73.2 | -34.0 | -122.5 | -62.8 | -135.9 | -98.6 | -7.67 | -6.69 | -6.58 | -6.98 | -10.22 | 0 0 0 3 3 / 0 0 0 0 0 | 6012 | 596333 | 5 |
| Option<u16> as built (proto-f14-answer) | -125.8 | -99.3 | -67.1 | -30.1 | -96.1 | -52.0 | -135.8 | -93.8 | -4.03 | -5.66 | 2.07 | -2.54 | -6.25 | 0 0 0 3 3 / 0 0 0 3 3 | 5919 | 595789 | 7 |
| x1b: Option<TargetId>, TargetId an enum of 512 | -129.1 | -102.1 | -73.2 | -34.0 | -122.5 | -62.8 | -135.9 | -98.6 | -7.71 | -6.75 | -6.58 | -7.01 | -10.24 | 0 0 0 3 3 / 0 0 0 0 0 | 6012 | 595357 | 6 |
| x1: Written(NonZeroU32), Err in its niche | -129.1 | -102.1 | -73.2 | -34.0 | -122.5 | -62.8 | -135.9 | -98.6 | -7.71 | -6.75 | -6.58 | -7.01 | -10.24 | 0 0 0 3 3 / 0 0 0 0 0 | 6012 | 595357 | 8 |
| x2: proto + bench writes inline(always) | -128.2 | -100.3 | -70.6 | -31.5 | -118.8 | -59.8 | -135.9 | -96.9 | -5.40 | -6.05 | -0.71 | -4.05 | -7.68 | 0 0 0 3 3 / 0 0 0 0 0 | 6440 | 593981 | 6 |
| x3: x1 + table by slot, no tag test | -128.8 | -101.7 | -72.5 | -33.4 | -118.1 | -61.4 | -135.9 | -98.0 | -7.26 | -6.63 | -5.84 | -6.58 | -9.79 | 0 0 0 3 3 / 0 0 0 0 0 | 6159 | 595485 | 5 |

### 5 bench (adopted)

| scheme | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | RAM/flash mean | membench-code | frame | helpers B | .text | build s |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|
| feature 13 (proto-f13-covers) | -126.8 | -88.0 | -70.5 | -31.5 | -117.6 | -59.2 | -133.9 | -95.3 | -4.95 | -4.30 | -3.84 | -4.37 | -3.14 | 0 0 0 3 3 / 1 1 1 1 1 | 7331 | 597309 | 7 |
| closure (codetrack) | -127.4 | -88.7 | -71.8 | -32.6 | -122.0 | -61.1 | -133.9 | -96.2 | -5.70 | -4.28 | -5.87 | -5.28 | -9.30 | 0 0 0 3 3 / 0 0 0 0 0 | 6817 | 595837 | 10 |
| shape 2: watched ranges (rejected) | -127.4 | -88.7 | -71.8 | -32.6 | -122.0 | -61.1 | -133.9 | -96.2 | -5.67 | -4.21 | -5.87 | -5.25 | -9.28 | 0 0 0 3 3 / 0 0 0 0 0 | 6820 | 596829 | 5 |
| Option<u16> as built (proto-f14-answer) | -124.2 | -85.8 | -65.8 | -28.7 | -94.9 | -50.6 | -133.8 | -91.5 | -2.03 | -3.18 | 2.78 | -0.81 | -5.31 | 0 0 0 3 3 / 0 0 0 3 3 | 6231 | 595757 | 6 |
| x1b: Option<TargetId>, TargetId an enum of 512 | -127.4 | -88.7 | -71.8 | -32.6 | -122.0 | -61.1 | -133.9 | -96.2 | -5.70 | -4.28 | -5.87 | -5.28 | -9.30 | 0 0 0 3 3 / 0 0 0 0 0 | 6820 | 595837 | 0 |
| x1: Written(NonZeroU32), Err in its niche | -127.4 | -88.7 | -71.8 | -32.6 | -122.0 | -61.1 | -133.9 | -96.2 | -5.70 | -4.28 | -5.87 | -5.28 | -9.30 | 0 0 0 3 3 / 0 0 0 0 0 | 6820 | 595837 | 6 |
| x2: proto + bench writes inline(always) | -126.6 | -86.9 | -69.2 | -29.6 | -117.5 | -58.3 | -133.9 | -94.5 | -3.34 | -3.48 | 2.16 | -1.55 | -6.44 | 0 0 0 3 3 / 0 0 0 0 0 | 7209 | 594445 | 7 |
| x3: x1 + table by slot, no tag test | -127.0 | -88.3 | -71.1 | -32.1 | -118.3 | -59.7 | -133.9 | -95.6 | -5.25 | -4.15 | -5.12 | -4.84 | -8.85 | 0 0 0 3 3 / 0 0 0 0 0 | 6941 | 595933 | 10 |

### 6 synthetic

| scheme | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | RAM/flash mean | membench-code | frame | helpers B | .text | build s |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|
| feature 13 (proto-f13-covers) | -124.5 | -86.6 | -68.2 | -29.8 | -115.6 | -57.3 | -131.9 | -93.2 | -3.43 | -2.97 | -2.92 | -3.11 | -1.94 | 0 0 0 3 3 / 1 1 1 1 1 | 12055 | 605069 | 6 |
| closure (codetrack) | -125.1 | -87.3 | -69.4 | -30.9 | -120.0 | -59.2 | -131.9 | -94.1 | -4.16 | -2.89 | -4.95 | -4.00 | -8.08 | 0 0 0 3 3 / 0 0 0 0 0 | 11505 | 600717 | 10 |
| shape 2: watched ranges (rejected) | -125.1 | -87.3 | -69.4 | -30.9 | -120.0 | -59.2 | -131.9 | -94.1 | -4.13 | -2.83 | -4.95 | -3.97 | -8.06 | 0 0 0 3 3 / 0 0 0 0 0 | 11508 | 601709 | 6 |
| Option<u16> as built (proto-f14-answer) | -121.9 | -84.2 | -63.3 | -27.0 | -92.9 | -48.1 | -131.8 | -89.3 | -0.27 | -1.75 | 3.81 | 0.59 | -3.90 | 0 0 0 3 3 / 0 0 0 3 3 | 10845 | 600605 | 7 |
| x1b: Option<TargetId>, TargetId an enum of 512 | -125.1 | -87.3 | -69.4 | -30.9 | -120.0 | -59.2 | -131.9 | -94.1 | -4.16 | -2.89 | -4.95 | -4.00 | -8.08 | 0 0 0 3 3 / 0 0 0 0 0 | 11508 | 600717 | 7 |
| x1: Written(NonZeroU32), Err in its niche | -125.1 | -87.3 | -69.4 | -30.9 | -120.0 | -59.2 | -131.9 | -94.1 | -4.16 | -2.89 | -4.95 | -4.00 | -8.08 | 0 0 0 3 3 / 0 0 0 0 0 | 11508 | 600717 | 9 |
| x2: proto + bench writes inline(always) | -124.4 | -85.3 | -66.8 | -27.8 | -115.5 | -56.0 | -131.9 | -92.3 | -1.58 | -2.05 | 3.19 | -0.15 | -5.04 | 0 0 0 3 3 / 0 0 0 0 0 | 11869 | 599405 | 7 |
| x3: x1 + table by slot, no tag test | -124.7 | -86.9 | -68.7 | -30.4 | -116.3 | -57.8 | -131.9 | -93.5 | -3.71 | -2.77 | -4.20 | -3.56 | -7.63 | 0 0 0 3 3 / 0 0 0 0 0 | 11627 | 600813 | 6 |

### Spread over the seven maps (1, 1b, 2-6)

| scheme | metric | worst | median | best | worst on |
|---|---|---:|---:|---:|---|
| feature 13 (proto-f13-covers) | registers, mean of 8 per access | -86.09 | -89.14 | -93.33 | 1 full U585 |
| feature 13 (proto-f13-covers) | RAM/flash per access | 0.22 | -4.30 | -6.08 | 1 full U585 |
| feature 13 (proto-f13-covers) | membench-code per access | 0.09 | -3.00 | -4.07 | 1 full U585 |
| closure (codetrack) | registers, mean of 8 per access | -87.45 | -90.41 | -94.77 | 1 full U585 |
| closure (codetrack) | RAM/flash per access | -0.65 | -5.07 | -7.01 | 1 full U585 |
| closure (codetrack) | membench-code per access | -6.04 | -8.96 | -10.24 | 1 full U585 |
| shape 2: watched ranges (rejected) | registers, mean of 8 per access | -87.44 | -90.41 | -94.77 | 1 full U585 |
| shape 2: watched ranges (rejected) | RAM/flash per access | -0.62 | -5.04 | -6.98 | 1 full U585 |
| shape 2: watched ranges (rejected) | membench-code per access | -6.01 | -8.94 | -10.22 | 1 full U585 |
| Option<u16> as built (proto-f14-answer) | registers, mean of 8 per access | -79.71 | -83.08 | -87.50 | 1 full U585 |
| Option<u16> as built (proto-f14-answer) | RAM/flash per access | 4.26 | -0.81 | -2.54 | 1 full U585 |
| Option<u16> as built (proto-f14-answer) | membench-code per access | -1.59 | -5.31 | -6.25 | 1 full U585 |
| x1b: Option<TargetId>, TargetId an enum of 512 | registers, mean of 8 per access | -87.45 | -90.41 | -94.77 | 1 full U585 |
| x1b: Option<TargetId>, TargetId an enum of 512 | RAM/flash per access | -0.65 | -5.07 | -7.01 | 1 full U585 |
| x1b: Option<TargetId>, TargetId an enum of 512 | membench-code per access | -6.04 | -8.96 | -10.24 | 1 full U585 |
| x1: Written(NonZeroU32), Err in its niche | registers, mean of 8 per access | -87.45 | -90.41 | -94.77 | 1 full U585 |
| x1: Written(NonZeroU32), Err in its niche | RAM/flash per access | -0.65 | -5.07 | -7.01 | 1 full U585 |
| x1: Written(NonZeroU32), Err in its niche | membench-code per access | -6.04 | -8.96 | -10.24 | 1 full U585 |
| x2: proto + bench writes inline(always) | registers, mean of 8 per access | -84.84 | -88.22 | -92.75 | 1 full U585 |
| x2: proto + bench writes inline(always) | RAM/flash per access | 3.52 | -1.55 | -4.05 | 1 full U585 |
| x2: proto + bench writes inline(always) | membench-code per access | -2.72 | -6.44 | -7.68 | 1 full U585 |
| x3: x1 + table by slot, no tag test | registers, mean of 8 per access | -86.49 | -89.55 | -93.73 | 1 full U585 |
| x3: x1 + table by slot, no tag test | RAM/flash per access | -0.21 | -4.75 | -6.58 | 1 full U585 |
| x3: x1 + table by slot, no tag test | membench-code per access | -5.58 | -8.69 | -9.79 | 1 full U585 |

### Regret, Option<u16> as built (proto-f14-answer) against the closure

| map | closure (codetrack) | Option<u16> as built (proto-f14-answer) |
|---|---:|---:|
| 1 full U585 | 0.00 % | 9.95 % |
| 1b U585, SRAM1/2/3 split | 0.00 % | 9.55 % |
| 2 nRF53-like | 0.00 % | 9.61 % |
| 3 RP2040-like | 0.00 % | 9.99 % |
| 4 G0-like | 0.00 % | 10.10 % |
| 5 bench (adopted) | 0.00 % | 9.93 % |
| 6 synthetic | 0.00 % | 9.85 % |
| **worst** | **0.00 %** (1 full U585) | **10.10 %** (4 G0-like) |

### Regret, x1b: Option<TargetId>, TargetId an enum of 512 against the closure

| map | closure (codetrack) | x1b: Option<TargetId>, TargetId an enum of 512 |
|---|---:|---:|
| 1 full U585 | 0.00 % | 0.00 % |
| 1b U585, SRAM1/2/3 split | 0.00 % | 0.12 % |
| 2 nRF53-like | 0.00 % | 0.00 % |
| 3 RP2040-like | 0.00 % | 0.00 % |
| 4 G0-like | 0.00 % | 0.00 % |
| 5 bench (adopted) | 0.00 % | 0.00 % |
| 6 synthetic | 0.00 % | 0.00 % |
| **worst** | **0.00 %** (1 full U585) | **0.12 %** (1b U585, SRAM1/2/3 split) |

### Regret, x1: Written(NonZeroU32), Err in its niche against the closure

| map | closure (codetrack) | x1: Written(NonZeroU32), Err in its niche |
|---|---:|---:|
| 1 full U585 | 0.00 % | 0.00 % |
| 1b U585, SRAM1/2/3 split | 0.00 % | 0.12 % |
| 2 nRF53-like | 0.00 % | 0.00 % |
| 3 RP2040-like | 0.00 % | 0.00 % |
| 4 G0-like | 0.00 % | 0.00 % |
| 5 bench (adopted) | 0.00 % | 0.00 % |
| 6 synthetic | 0.00 % | 0.00 % |
| **worst** | **0.00 %** (1 full U585) | **0.12 %** (1b U585, SRAM1/2/3 split) |

### Regret, x2: proto + bench writes inline(always) against the closure

| map | closure (codetrack) | x2: proto + bench writes inline(always) |
|---|---:|---:|
| 1 full U585 | 0.00 % | 4.60 % |
| 1b U585, SRAM1/2/3 split | 0.00 % | 4.19 % |
| 2 nRF53-like | 0.00 % | 3.92 % |
| 3 RP2040-like | 0.00 % | 4.19 % |
| 4 G0-like | 0.00 % | 3.74 % |
| 5 bench (adopted) | 0.00 % | 4.20 % |
| 6 synthetic | 0.00 % | 4.25 % |
| **worst** | **0.00 %** (1 full U585) | **4.60 %** (1 full U585) |

### Regret, x3: x1 + table by slot, no tag test against the closure

| map | closure (codetrack) | x3: x1 + table by slot, no tag test |
|---|---:|---:|
| 1 full U585 | 0.00 % | 1.15 % |
| 1b U585, SRAM1/2/3 split | 0.00 % | 1.03 % |
| 2 nRF53-like | 0.00 % | 1.06 % |
| 3 RP2040-like | 0.00 % | 1.25 % |
| 4 G0-like | 0.00 % | 1.36 % |
| 5 bench (adopted) | 0.00 % | 1.23 % |
| 6 synthetic | 0.00 % | 1.19 % |
| **worst** | **0.00 %** (1 full U585) | **1.36 %** (4 G0-like) |

### Regret, Option<u16> as built (proto-f14-answer) against feature 13

| map | feature 13 (proto-f13-covers) | Option<u16> as built (proto-f14-answer) |
|---|---:|---:|
| 1 full U585 | 0.26 % | 7.26 % |
| 1b U585, SRAM1/2/3 split | 0.35 % | 6.49 % |
| 2 nRF53-like | 0.42 % | 7.05 % |
| 3 RP2040-like | 0.36 % | 7.13 % |
| 4 G0-like | 0.37 % | 7.17 % |
| 5 bench (adopted) | 0.36 % | 7.13 % |
| 6 synthetic | 0.32 % | 7.10 % |
| **worst** | **0.42 %** (2 nRF53-like) | **7.26 %** (1 full U585) |

### Regret, x1b: Option<TargetId>, TargetId an enum of 512 against feature 13

| map | feature 13 (proto-f13-covers) | x1b: Option<TargetId>, TargetId an enum of 512 |
|---|---:|---:|
| 1 full U585 | 2.68 % | 0.01 % |
| 1b U585, SRAM1/2/3 split | 2.99 % | 0.01 % |
| 2 nRF53-like | 2.71 % | 0.01 % |
| 3 RP2040-like | 2.93 % | 0.00 % |
| 4 G0-like | 3.02 % | 0.00 % |
| 5 bench (adopted) | 2.88 % | 0.00 % |
| 6 synthetic | 2.80 % | 0.00 % |
| **worst** | **3.02 %** (4 G0-like) | **0.01 %** (2 nRF53-like) |

### Regret, x1: Written(NonZeroU32), Err in its niche against feature 13

| map | feature 13 (proto-f13-covers) | x1: Written(NonZeroU32), Err in its niche |
|---|---:|---:|
| 1 full U585 | 2.68 % | 0.01 % |
| 1b U585, SRAM1/2/3 split | 2.99 % | 0.01 % |
| 2 nRF53-like | 2.71 % | 0.01 % |
| 3 RP2040-like | 2.93 % | 0.00 % |
| 4 G0-like | 3.02 % | 0.00 % |
| 5 bench (adopted) | 2.88 % | 0.00 % |
| 6 synthetic | 2.80 % | 0.00 % |
| **worst** | **3.02 %** (4 G0-like) | **0.01 %** (2 nRF53-like) |

### Regret, x2: proto + bench writes inline(always) against feature 13

| map | feature 13 (proto-f13-covers) | x2: proto + bench writes inline(always) |
|---|---:|---:|
| 1 full U585 | 0.45 % | 2.34 % |
| 1b U585, SRAM1/2/3 split | 0.72 % | 1.80 % |
| 2 nRF53-like | 0.63 % | 1.82 % |
| 3 RP2040-like | 0.57 % | 1.81 % |
| 4 G0-like | 0.73 % | 1.45 % |
| 5 bench (adopted) | 0.57 % | 1.87 % |
| 6 synthetic | 0.52 % | 1.95 % |
| **worst** | **0.73 %** (4 G0-like) | **2.34 %** (1 full U585) |

### Regret, x3: x1 + table by slot, no tag test against feature 13

| map | feature 13 (proto-f13-covers) | x3: x1 + table by slot, no tag test |
|---|---:|---:|
| 1 full U585 | 1.52 % | 0.01 % |
| 1b U585, SRAM1/2/3 split | 2.06 % | 0.01 % |
| 2 nRF53-like | 1.63 % | 0.01 % |
| 3 RP2040-like | 1.67 % | 0.01 % |
| 4 G0-like | 1.65 % | 0.01 % |
| 5 bench (adopted) | 1.64 % | 0.01 % |
| 6 synthetic | 1.60 % | 0.01 % |
| **worst** | **2.06 %** (1b U585, SRAM1/2/3 split) | **0.01 %** (1 full U585) |

### Option<u16> as built (proto-f14-answer) against closure (codetrack), per write (window difference / writes)

| map | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | membench-code |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| CPU-only |  |  |  |  |  |  |  |  | 0.00 | 0.00 | 0.00 | 0.00 |
| 1 full U585 | 32.44 | 18.18 | 23.34 | 15.52 | 38.73 | 30.16 | 32.43 | 25.74 | 17.71 | 16.32 | 14.63 | 8.14 |
| 1b U585, SRAM1/2/3 split | 32.31 | 16.81 | 22.70 | 14.04 | 35.76 | 29.68 | 32.30 | 24.88 | 16.84 | 15.73 | 13.58 | 7.44 |
| 2 nRF53-like | 30.87 | 14.20 | 20.22 | 12.67 | 38.68 | 29.52 | 30.86 | 23.53 | 13.78 | 12.75 | 11.47 | 6.34 |
| 3 RP2040-like | 30.63 | 17.17 | 22.04 | 13.37 | 36.74 | 29.22 | 30.62 | 24.15 | 16.59 | 14.72 | 11.96 | 7.38 |
| 4 G0-like | 33.58 | 15.94 | 22.51 | 13.86 | 35.74 | 29.21 | 33.57 | 25.02 | 15.78 | 14.69 | 13.47 | 7.31 |
| 5 bench (adopted) | 32.02 | 16.18 | 21.92 | 14.02 | 36.73 | 28.49 | 32.01 | 24.47 | 15.78 | 14.69 | 13.47 | 7.31 |
| 6 synthetic | 31.42 | 17.18 | 22.34 | 14.36 | 36.74 | 29.88 | 31.41 | 24.71 | 16.71 | 15.35 | 13.63 | 7.65 |

### x1b: Option<TargetId>, TargetId an enum of 512 against closure (codetrack), per write (window difference / writes)

| map | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | membench-code |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| CPU-only |  |  |  |  |  |  |  |  | 0.00 | 0.00 | 0.00 | 0.00 |
| 1 full U585 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 |
| 1b U585, SRAM1/2/3 split | 0.05 | 0.68 | 0.32 | 0.99 | 0.00 | 0.01 | 0.05 | 0.34 | 0.52 | 0.19 | 0.12 | 0.34 |
| 2 nRF53-like | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 |
| 3 RP2040-like | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 |
| 4 G0-like | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 |
| 5 bench (adopted) | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 |
| 6 synthetic | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 |

### x1: Written(NonZeroU32), Err in its niche against closure (codetrack), per write (window difference / writes)

| map | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | membench-code |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| CPU-only |  |  |  |  |  |  |  |  | 0.00 | 0.00 | 0.00 | 0.00 |
| 1 full U585 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 |
| 1b U585, SRAM1/2/3 split | 0.05 | 0.68 | 0.32 | 0.99 | 0.00 | 0.01 | 0.05 | 0.34 | 0.52 | 0.19 | 0.12 | 0.34 |
| 2 nRF53-like | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 |
| 3 RP2040-like | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 |
| 4 G0-like | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 |
| 5 bench (adopted) | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 |
| 6 synthetic | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 |

### x2: proto + bench writes inline(always) against closure (codetrack), per write (window difference / writes)

| map | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | membench-code |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| CPU-only |  |  |  |  |  |  |  |  | 0.00 | 0.00 | 0.00 | 0.00 |
| 1 full U585 | 8.77 | 11.96 | 10.83 | 12.34 | 8.05 | 9.62 | 8.78 | 10.31 | 12.09 | 12.42 | 13.67 | 6.06 |
| 1b U585, SRAM1/2/3 split | 8.65 | 10.59 | 10.19 | 10.86 | 6.07 | 9.08 | 8.65 | 9.52 | 11.22 | 11.76 | 12.62 | 5.36 |
| 2 nRF53-like | 7.21 | 7.99 | 7.71 | 9.49 | 8.00 | 8.65 | 7.21 | 8.06 | 8.17 | 8.69 | 10.51 | 4.26 |
| 3 RP2040-like | 6.97 | 10.95 | 9.53 | 10.18 | 6.06 | 8.68 | 6.97 | 8.72 | 10.97 | 10.72 | 10.99 | 5.30 |
| 4 G0-like | 9.15 | 9.95 | 9.71 | 8.85 | 5.06 | 8.01 | 9.15 | 8.89 | 9.91 | 9.41 | 9.16 | 4.68 |
| 5 bench (adopted) | 8.35 | 9.96 | 9.41 | 10.84 | 6.05 | 7.62 | 8.36 | 9.00 | 10.16 | 10.69 | 12.51 | 5.23 |
| 6 synthetic | 6.97 | 10.95 | 9.53 | 11.18 | 6.06 | 8.68 | 6.97 | 8.92 | 11.10 | 11.32 | 12.67 | 5.57 |

### x3: x1 + table by slot, no tag test against closure (codetrack), per write (window difference / writes)

| map | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | membench-code |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| CPU-only |  |  |  |  |  |  |  |  | 1.00 | 0.97 | 1.00 | 0.48 |
| 1 full U585 | 3.63 | 2.03 | 2.59 | 1.99 | 4.96 | 3.78 | 3.63 | 3.01 | 1.93 | 1.63 | 1.16 | 0.83 |
| 1b U585, SRAM1/2/3 split | 3.44 | 1.04 | 1.88 | 1.82 | 5.94 | 3.38 | 3.43 | 2.68 | 1.05 | 0.71 | 0.17 | 0.40 |
| 2 nRF53-like | 3.44 | 1.04 | 1.88 | 1.65 | 4.95 | 3.38 | 3.43 | 2.58 | 1.00 | 0.97 | 1.00 | 0.48 |
| 3 RP2040-like | 3.63 | 2.03 | 2.59 | 1.99 | 4.96 | 3.78 | 3.63 | 3.01 | 1.93 | 1.63 | 1.16 | 0.83 |
| 4 G0-like | 3.63 | 2.03 | 2.59 | 1.99 | 5.95 | 3.78 | 3.63 | 3.08 | 1.93 | 1.63 | 1.16 | 0.83 |
| 5 bench (adopted) | 3.63 | 2.03 | 2.59 | 1.99 | 4.96 | 3.78 | 3.63 | 3.01 | 1.93 | 1.63 | 1.16 | 0.83 |
| 6 synthetic | 3.63 | 2.03 | 2.59 | 1.99 | 4.96 | 3.78 | 3.63 | 3.01 | 1.93 | 1.63 | 1.16 | 0.83 |

### Option<u16> as built (proto-f14-answer) against feature 13 (proto-f13-covers), per write (window difference / writes)

| map | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | membench-code |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| CPU-only |  |  |  |  |  |  |  |  | -3.63 | -2.18 | -3.16 | -11.39 |
| 1 full U585 | 26.65 | 14.21 | 18.73 | 11.54 | 32.76 | 24.99 | 31.40 | 21.08 | 14.68 | 17.81 | 11.48 | -3.08 |
| 1b U585, SRAM1/2/3 split | 24.97 | 11.82 | 16.86 | 9.06 | 27.81 | 22.91 | 29.72 | 18.88 | 12.76 | 16.72 | 11.09 | -4.06 |
| 2 nRF53-like | 25.27 | 11.21 | 16.31 | 9.03 | 32.72 | 24.76 | 29.49 | 19.27 | 11.59 | 14.36 | 8.48 | -4.56 |
| 3 RP2040-like | 24.82 | 13.19 | 17.43 | 9.38 | 30.77 | 24.05 | 28.53 | 19.43 | 13.36 | 15.11 | 8.80 | -3.89 |
| 4 G0-like | 25.39 | 11.95 | 17.01 | 9.87 | 29.77 | 24.03 | 28.58 | 19.38 | 12.45 | 14.58 | 10.32 | -3.99 |
| 5 bench (adopted) | 26.21 | 12.20 | 17.31 | 10.03 | 30.76 | 23.31 | 29.91 | 19.75 | 12.55 | 15.08 | 10.32 | -3.97 |
| 6 synthetic | 25.62 | 13.20 | 17.72 | 10.37 | 30.77 | 24.71 | 29.85 | 20.03 | 13.58 | 16.33 | 10.48 | -3.59 |

### x1b: Option<TargetId>, TargetId an enum of 512 against feature 13 (proto-f13-covers), per write (window difference / writes)

| map | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | membench-code |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| CPU-only |  |  |  |  |  |  |  |  | -3.63 | -2.18 | -3.16 | -11.39 |
| 1 full U585 | -5.79 | -3.97 | -4.61 | -3.98 | -5.97 | -5.17 | -1.03 | -4.65 | -3.03 | 1.49 | -3.16 | -11.22 |
| 1b U585, SRAM1/2/3 split | -7.29 | -4.31 | -5.52 | -3.99 | -7.95 | -6.76 | -2.53 | -5.66 | -3.56 | 1.18 | -2.38 | -11.17 |
| 2 nRF53-like | -5.60 | -2.99 | -3.91 | -3.64 | -5.96 | -4.77 | -1.37 | -4.25 | -2.19 | 1.61 | -3.00 | -10.90 |
| 3 RP2040-like | -5.81 | -3.98 | -4.62 | -3.98 | -5.97 | -5.17 | -2.10 | -4.72 | -3.23 | 0.38 | -3.16 | -11.27 |
| 4 G0-like | -8.19 | -3.99 | -5.50 | -3.99 | -5.97 | -5.17 | -5.00 | -5.64 | -3.33 | -0.12 | -3.16 | -11.30 |
| 5 bench (adopted) | -5.81 | -3.98 | -4.62 | -3.98 | -5.97 | -5.17 | -2.10 | -4.72 | -3.23 | 0.38 | -3.16 | -11.27 |
| 6 synthetic | -5.80 | -3.98 | -4.61 | -3.98 | -5.97 | -5.17 | -1.56 | -4.69 | -3.13 | 0.98 | -3.16 | -11.24 |

### x1: Written(NonZeroU32), Err in its niche against feature 13 (proto-f13-covers), per write (window difference / writes)

| map | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | membench-code |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| CPU-only |  |  |  |  |  |  |  |  | -3.63 | -2.18 | -3.16 | -11.39 |
| 1 full U585 | -5.79 | -3.97 | -4.61 | -3.98 | -5.97 | -5.17 | -1.03 | -4.65 | -3.03 | 1.49 | -3.16 | -11.22 |
| 1b U585, SRAM1/2/3 split | -7.29 | -4.31 | -5.52 | -3.99 | -7.95 | -6.76 | -2.53 | -5.66 | -3.56 | 1.18 | -2.38 | -11.17 |
| 2 nRF53-like | -5.60 | -2.99 | -3.91 | -3.64 | -5.96 | -4.77 | -1.37 | -4.25 | -2.19 | 1.61 | -3.00 | -10.90 |
| 3 RP2040-like | -5.81 | -3.98 | -4.62 | -3.98 | -5.97 | -5.17 | -2.10 | -4.72 | -3.23 | 0.38 | -3.16 | -11.27 |
| 4 G0-like | -8.19 | -3.99 | -5.50 | -3.99 | -5.97 | -5.17 | -5.00 | -5.64 | -3.33 | -0.12 | -3.16 | -11.30 |
| 5 bench (adopted) | -5.81 | -3.98 | -4.62 | -3.98 | -5.97 | -5.17 | -2.10 | -4.72 | -3.23 | 0.38 | -3.16 | -11.27 |
| 6 synthetic | -5.80 | -3.98 | -4.61 | -3.98 | -5.97 | -5.17 | -1.56 | -4.69 | -3.13 | 0.98 | -3.16 | -11.24 |

### x2: proto + bench writes inline(always) against feature 13 (proto-f13-covers), per write (window difference / writes)

| map | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | membench-code |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| CPU-only |  |  |  |  |  |  |  |  | -3.63 | -2.18 | -3.16 | -11.39 |
| 1 full U585 | 2.99 | 7.99 | 6.22 | 8.36 | 2.08 | 4.45 | 7.75 | 5.66 | 9.06 | 13.90 | 10.52 | -5.16 |
| 1b U585, SRAM1/2/3 split | 1.31 | 5.60 | 4.35 | 5.88 | -1.88 | 2.31 | 6.07 | 3.52 | 7.14 | 12.75 | 10.13 | -6.14 |
| 2 nRF53-like | 1.61 | 5.00 | 3.80 | 5.85 | 2.04 | 3.89 | 5.84 | 3.81 | 5.97 | 10.30 | 7.52 | -6.64 |
| 3 RP2040-like | 1.16 | 6.96 | 4.92 | 6.20 | 0.09 | 3.51 | 4.87 | 4.00 | 7.75 | 11.10 | 7.84 | -5.97 |
| 4 G0-like | 0.96 | 5.96 | 4.21 | 4.86 | -0.91 | 2.83 | 4.15 | 3.24 | 6.59 | 9.29 | 6.00 | -6.61 |
| 5 bench (adopted) | 2.55 | 5.98 | 4.80 | 6.85 | 0.08 | 2.45 | 6.26 | 4.28 | 6.93 | 11.07 | 9.36 | -6.04 |
| 6 synthetic | 1.17 | 6.97 | 4.92 | 7.19 | 0.09 | 3.51 | 5.41 | 4.23 | 7.97 | 12.30 | 9.52 | -5.67 |

### x3: x1 + table by slot, no tag test against feature 13 (proto-f13-covers), per write (window difference / writes)

| map | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | membench-code |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| CPU-only |  |  |  |  |  |  |  |  | -2.63 | -1.20 | -2.16 | -10.90 |
| 1 full U585 | -2.16 | -1.94 | -2.02 | -1.99 | -1.01 | -1.38 | 2.60 | -1.64 | -1.10 | 3.12 | -2.00 | -10.39 |
| 1b U585, SRAM1/2/3 split | -3.90 | -3.94 | -3.96 | -3.16 | -2.02 | -3.38 | 0.86 | -3.32 | -3.03 | 1.70 | -2.32 | -11.11 |
| 2 nRF53-like | -2.17 | -1.95 | -2.03 | -1.99 | -1.01 | -1.39 | 2.06 | -1.67 | -1.20 | 2.58 | -2.00 | -10.42 |
| 3 RP2040-like | -2.18 | -1.95 | -2.03 | -1.99 | -1.01 | -1.39 | 1.53 | -1.71 | -1.30 | 2.01 | -2.00 | -10.44 |
| 4 G0-like | -4.56 | -1.96 | -2.91 | -1.99 | -0.02 | -1.39 | -1.37 | -2.56 | -1.39 | 1.51 | -2.00 | -10.47 |
| 5 bench (adopted) | -2.18 | -1.95 | -2.03 | -1.99 | -1.01 | -1.39 | 1.53 | -1.71 | -1.30 | 2.01 | -2.00 | -10.44 |
| 6 synthetic | -2.17 | -1.95 | -2.03 | -1.99 | -1.01 | -1.39 | 2.06 | -1.67 | -1.20 | 2.61 | -2.00 | -10.42 |

