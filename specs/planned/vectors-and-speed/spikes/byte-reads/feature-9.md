# Feature 9's comparison: cycles

Base `bench-base` (81d7a7862) against `bench-feature` (6be5ce673), as built by feature 9's author; the numbers inform,
since feature 9 has landed. 8 rounds, fixed in advance, 2026-12-01 00:24 to 00:37 CET, by `cycles.py` as in [the
byte-reads report](../byte-reads.md): base, feature, base again (the A/A), the order rotating by one per round. Three
runs in 8 rounds don't balance: each takes two of its positions three times and one twice.

- **Total, all 20:** +0.12 % cycles, against a total A/A of 0.03 %; instructions -2.06 % (A/A 0.00 %).
- **Floor:** the largest A/A of any benchmark is 1.17 % (nsichneu), the median 0.19 %. Beyond the largest: slower slre
  +2.94 %, sglib-combined +2.34 %, nettle-aes +1.91 %, nsichneu +1.53 %; faster crc32 -2.82 %, nettle-sha256 -2.53 %.
- **Refused and repeated:** 20 of 500, at most 4 before an accepted run; the other CPUs' load over the accepted
  windows a median of 61 % of a CPU (30 to 135); 1-minute load average 1.0 to 2.0. Window guest cycles equal in every
  run.
- **Clock** (not checked): medians base 4.554, feature 4.546, base again 4.556 GHz.
- The sha256 of the runners is in [feature-9-cycles.json](feature-9-cycles.json); I did not rebuild them from the
  commits.

| benchmark | base (M) | A/A (base-b) | feature |
|---|---|---|---|
| coremark | 1,431.5 | -0.17 % | -0.77 % |
| aha-mont64 | 7,570.3 | -0.08 % | +0.15 % |
| crc32 | 3,259.0 | +0.42 % | -2.82 % |
| cubic | 6,561.2 | -0.25 % | -0.65 % |
| edn | 5,742.7 | +0.02 % | -0.20 % |
| huffbench | 2,838.2 | -0.87 % | -0.46 % |
| matmult-int | 7,336.4 | +0.04 % | -0.30 % |
| minver | 5,103.7 | +0.05 % | +0.03 % |
| nbody | 4,050.5 | +0.07 % | +0.94 % |
| nettle-aes | 2,098.9 | +0.31 % | +1.91 % |
| nettle-sha256 | 2,445.8 | -1.07 % | -2.53 % |
| nsichneu | 4,210.8 | +1.17 % | +1.53 % |
| picojpeg | 4,043.9 | +0.16 % | +0.62 % |
| qrduino | 2,521.4 | -0.05 % | +0.36 % |
| sglib-combined | 2,502.3 | +0.07 % | +2.34 % |
| slre | 2,351.2 | -0.49 % | +2.94 % |
| st | 7,287.6 | +0.02 % | -0.06 % |
| statemate | 1,330.2 | +0.70 % | +1.14 % |
| ud | 3,190.7 | -0.20 % | +0.09 % |
| wikisort | 3,802.4 | +0.49 % | +0.48 % |
| all 20 | 79,678.9 | +0.03 % | +0.12 % |

The instructions per benchmark are in [feature-9-cycles.txt](feature-9-cycles.txt).
