| variant | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | statemate | arrays-dot | system | code | sum over 55 | generated equal |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| b | +0.04 | +0.35 | +0.38 | +0.46 | +0.02 | +0.30 | -0.00 | +0.20 | -0.30 | +0.93 | +0.32 | +0.10 | +0.10 | 3589.8 M (+0.18 %) | True (55) |
| a | +20.18 | +17.66 | +11.07 | +5.64 | +11.25 | +5.84 | +21.97 | +15.10 | -0.30 | +0.93 | +0.32 | +0.10 | +0.10 | 3767.6 M (+5.14 %) | True (55) |
| s1-f | -0.85 | -0.59 | -0.40 | -0.18 | +1.46 | +0.56 | -1.00 | -0.53 | -0.73 | -0.36 | +0.21 | -0.41 | -0.41 | 3554.3 M (-0.81 %) | True (55) |
| map-f | +2.25 | -14.49 | -19.77 | -35.31 | -7.89 | -24.61 | +5.97 | -10.12 | -30.93 | -32.26 | -43.47 | -21.39 | -11.25 | 1983.5 M (-44.64 %) | False (55) |
| cache-f | +0.21 | -16.59 | -20.87 | -35.72 | -2.11 | -24.59 | +2.99 | -11.48 | -31.06 | -32.33 | -44.81 | -21.65 | -9.23 | 1987.8 M (-44.52 %) | False (55) |

Every window's change (%):

| benchmark | b | a | s1-f | map-f | cache-f |
|---|---:|---:|---:|---:|---:|
| coremark | -0.57 | -0.57 | -1.40 | -59.23 | -59.48 |
| embench-aha-mont64 | +0.38 | +0.38 | -0.31 | -21.44 | -21.44 |
| embench-crc32 | -0.82 | -0.82 | -1.64 | -61.28 | -66.21 |
| embench-cubic | +0.50 | +0.50 | -0.76 | -42.53 | -43.14 |
| embench-edn | -1.16 | -1.16 | -1.79 | -66.36 | -66.89 |
| embench-huffbench | +0.34 | +0.34 | -1.21 | -63.02 | -63.08 |
| embench-matmult-int | +0.28 | +0.28 | -1.35 | -70.70 | -70.70 |
| embench-minver | +0.60 | +0.60 | -0.83 | -49.10 | -49.42 |
| embench-nbody | +0.34 | +0.34 | -0.73 | -39.06 | -39.45 |
| embench-nettle-aes | -1.67 | -1.67 | -2.03 | -63.60 | -69.06 |
| embench-nettle-sha256 | +0.16 | +0.16 | -1.32 | -64.87 | -65.40 |
| embench-nsichneu | -2.25 | -2.25 | -2.26 | -70.39 | -70.39 |
| embench-picojpeg | +0.74 | +0.74 | -1.13 | -66.11 | -66.98 |
| embench-qrduino | -1.22 | -1.22 | -1.76 | -60.03 | -60.75 |
| embench-sglib-combined | -0.15 | -0.15 | -1.46 | -67.08 | -67.52 |
| embench-slre | +0.23 | +0.23 | -1.25 | -61.26 | -62.34 |
| embench-st | +0.40 | +0.40 | -0.62 | -35.24 | -35.40 |
| embench-statemate | +2.17 | +2.17 | -0.84 | -75.64 | -75.79 |
| embench-ud | +0.04 | +0.04 | -1.26 | -62.14 | -62.23 |
| embench-wikisort | +0.91 | +0.91 | -0.95 | -59.11 | -59.25 |
| membench-system-queue | +0.27 | +0.27 | -1.21 | -64.39 | -64.44 |
| membench-system-stream | +0.29 | +0.29 | -1.13 | -57.80 | -58.69 |
| membench-system-lists | -0.30 | -0.30 | -1.45 | -64.05 | -64.58 |
| membench-system-alloc | +0.19 | +0.19 | -1.08 | -55.47 | -55.90 |
| membench-system-packets | +0.09 | +0.09 | -1.18 | -58.24 | -58.85 |
| membench-system-calls | +0.58 | +0.58 | -1.23 | -66.98 | -68.01 |
| membench-system-copies | +0.36 | +0.36 | -1.22 | -63.81 | -63.58 |
| membench-system-interpreter | -0.61 | -0.61 | -1.26 | -47.54 | -50.15 |
| membench-arrays-dot | +0.28 | +0.28 | +0.19 | -38.62 | -39.81 |
| membench-arrays-biquad | -0.07 | -0.07 | -0.28 | -12.95 | -13.02 |
| membench-arrays-fft | -0.12 | -0.12 | -1.38 | -64.96 | -66.15 |
| membench-arrays-strided | +0.31 | +0.31 | -0.45 | -28.84 | -28.89 |
| membench-arrays-cipher | -0.92 | -0.92 | -1.61 | -60.17 | -61.27 |
| membench-arrays-hash | +0.29 | +0.29 | -1.04 | -61.88 | -63.24 |
| membench-arrays-bignum | +0.11 | +0.11 | -1.29 | -65.35 | -65.35 |
| membench-arrays-pixels | +0.83 | +0.83 | -0.79 | -51.95 | -52.76 |
| membench-system | +0.27 | +0.27 | -1.15 | -59.37 | -60.08 |
| membench-arrays | +0.13 | +0.13 | -0.57 | -41.07 | -41.67 |
| membench-code-queue | +0.27 | +0.27 | -1.21 | -34.74 | -28.84 |
| membench-code-stream | +0.29 | +0.29 | -1.13 | -30.77 | -25.45 |
| membench-code-lists | -0.30 | -0.30 | -1.45 | -41.12 | -36.46 |
| membench-code-alloc | +0.19 | +0.19 | -1.08 | -30.04 | -24.93 |
| membench-code-packets | +0.09 | +0.09 | -1.18 | -33.33 | -28.57 |
| membench-code-calls | +0.58 | +0.58 | -1.23 | -31.57 | -24.31 |
| membench-code-copies | +0.36 | +0.36 | -1.22 | -32.83 | -26.72 |
| membench-code-interpreter | -0.61 | -0.61 | -1.26 | -36.19 | -33.48 |
| membench-code | +0.27 | +0.27 | -1.15 | -31.24 | -25.63 |
| membench-registers-poll-short | +0.05 | +26.57 | -1.12 | +2.96 | +0.27 |
| membench-registers-timebase | +0.46 | +23.12 | -0.77 | -18.97 | -21.72 |
| membench-registers-status | +0.55 | +15.70 | -0.57 | -28.02 | -29.58 |
| membench-registers-items | +0.77 | +9.39 | -0.30 | -58.80 | -59.48 |
| membench-registers-writes | +0.03 | +18.77 | +2.43 | -13.17 | -3.52 |
| membench-registers-config | +0.49 | +9.62 | +0.92 | -40.56 | -40.53 |
| membench-registers-poll-long | -0.00 | +27.78 | -1.26 | +7.55 | +3.78 |
| membench-registers | +0.28 | +20.91 | -0.73 | -14.01 | -15.90 |
