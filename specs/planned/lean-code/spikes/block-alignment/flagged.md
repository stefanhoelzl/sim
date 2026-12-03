Cycles against base in the same round, in %: the median (95 % range); `loss` where the range lies wholly above the A/A's.

| benchmark | base (M cycles, median) | base2 | feat | rounds | SMT share |
|---|---|---|---|---|---|
| crc32 | 2,141 | -0.18 (-2.39 to +1.06) | +0.07 (-2.05 to +0.57) | 10 | 2 % |
| nbody | 1,656 | -0.74 (-3.12 to +0.23) | -0.72 (-2.93 to +1.73) | 10 | 2 % |
| qrduino | 1,914 | +0.16 (-0.09 to +0.73) | +0.35 (-0.58 to +0.67) | 10 | 2 % |
| slre | 2,231 | -1.61 (-4.33 to +1.82) | -1.95 (-4.78 to -0.45) | 10 | 2 % |
| all 4, pooled | | -0.10 (-0.75 to +0.20) | -0.54 (-1.17 to +0.29) | | |

Losses: none

L1-I misses / op-cache misses against base's in the same round, the median, in %

| benchmark | base2 | feat |
|---|---|---|
| crc32 | +2.5 / +1.9 | -8.5 / +95.7 |
| nbody | -3.8 / -0.8 | +56.2 / +46.5 |
| qrduino | +0.7 / -0.4 | -4.5 / -4.8 |
| slre | -2.7 / -3.1 | -28.6 / +85.6 |

Runs kept: 120; tries: 128; over the SMT limit after 6 tries: 0; self-checks failed: 0; load1 median 7.7, max 11.2
Window guest cycles different from base's: none
