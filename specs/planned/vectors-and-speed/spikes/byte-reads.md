# Spike: the flag words read as bytes, and the memory layout alone, measured

Status: the report of [feature 6](../state-fields.md), a spike: study code on branches, no product change. The human
decides from it what becomes product code.

## Short answer
- **Byte reads:** -39.93 % of the cycles over all 20 (A/A floor 0.04 %), +0.19 % of the instructions. The rule is met:
  no benchmark runs slower beyond the floor, the largest A/A of any benchmark (1.06 %); nsichneu's +0.49 % is inside
  it and inside its own A/A (0.63 %). Cycles saved: st -65.3 %, aha-mont64 -62.1 %, matmult-int -59.2 %, CoreMark
  -12.8 %; wall time -36.5 % over all 20.
- **Where it comes from:** over all 20, 11.1 cycles saved per byte-store-then-4-byte-read pair of the bound, the 11
  cycles Agner Fog gives for Zen 4's failed store forwarding. nsichneu, with no pair, doesn't change.
- **The layout alone:** no gain. All 20 -0.17 %, every benchmark inside the largest A/A but slre (-1.40 %) and
  statemate (-1.27 %); nsichneu +0.84 %, not -13.2 %.
- **nsichneu's 13.2 %:** today's base no longer has the slow nsichneu: its median is 4 296 M cycles, close to
  feature 8's one-base variant (4 379 M) against feature 8's today (5 045 M, at ed927b81d, before features 11, 12, 3,
  and 4). The layout brings nothing on the current code; whether it or the freed register made the gain at ed927b81d
  can't be told from this.

## Branches and evidence
| Branch | Commit | Holds |
|---|---|---|
| `study/byte-reads` | 644b423c48f18bdb772f803a70fe4912df07dd23 | variant 2 on 470514e74 (the scripts and this report follow) |
| `study/byte-reads-layout` | 6974576c76a0bceacc5b66c01b7c2802dabd7bf7 | variant 3 on 470514e74 |

In [byte-reads/](byte-reads/): `cycles.py` (run and report), `cycles.json` and `cycles.txt` (the rounds), `compare.py`
and `instructions.txt` (callgrind), overhead.py's reports (`v1-today.txt`, `v2-byte-reads.txt`, `v3-layout.txt`),
`pairs.py` and `pairs.txt` (cycles against pairs), and feature 9's rounds (`feature-9-cycles.*`, [feature
9](byte-reads/feature-9.md)).

## The variants
- **2, byte reads**, on 470514e74. Reads changed, from a grep of `r14 +` with the flag fields:
  - flags.rs, `carry_in`: C by `cmp BYTE [c], 1` (CF = NOT C) in place of `bt DWORD`, with a `cmc` for the normal
    sense and none for the inverted;
  - flags.rs, `carry_into`: C by `movzx`;
  - flags.rs, `test_words`: one flag by `cmp BYTE [f], 0`; HI's C and Z by `movzx`; GE and GT's N by `movzx`, V by
    `xor al`, Z by `or al`;
  - system.rs, `read_xpsr` (MRS): N, Z, C, V, and Q and GE in the same loop, by `movzx`.
  - Stores made bytes: the constants of `store_flag`, and MSR's N, Z, C, V, and Q (`mov BYTE`), so no 4-byte store
    precedes a byte read.
  - Not changed: SEL's read of GE, whose stores are 4-byte; Q's sticky `mov DWORD [q], 1`, which is wider than a byte
    read. In the compiled blocks of the 20 runs no 4-byte access to N, Z, C, or V remains (by disassembly); the only
    one to a flag word is the sticky store.
- **3, the layout** (3 files): the context holds a copy of the state, copied in at `enter` and back at the exit, the
  words before it in v3's order, `r14` at the copy. `r15` stays at the context's start, so v3's negative offsets don't
  exist here, and the map, the `Layout`, and the slow calls are today's. The stub's `mov r14, [r15 + STATE]` became a
  `lea`; the generated code's instruction counts are today's in every class.

## Correct first
`./x check` passed on both variants' trees (no test edited). All 20 benchmarks of the gate build end at `BKPT #0` with
whole-run and window guest cycles equal to today's. Every accepted bench run passed the self-check (`verdict`), and
its window guest cycles equal today's in all 20.

## Cycles
8 rounds, fixed in advance: per benchmark today, byte reads, layout, today again, the order rotating by one per round
(two full rotations). 2026-12-01 00:11 to 00:24 CET; each run is core.py's `measure`, pinned to CPUs 12 and 14, with
the quiet checks at their limits. The median of the 8 rounds against today; [cycles.txt](byte-reads/cycles.txt) has
the instructions too.

| benchmark | today (M) | A/A (today-b) | 2 byte reads | 3 layout |
|---|---|---|---|---|
| coremark | 1,417.8 | -0.15 % | -12.82 % | +0.69 % |
| aha-mont64 | 7,578.7 | -0.01 % | -62.12 % | -0.22 % |
| crc32 | 3,266.5 | -0.27 % | -24.61 % | -0.14 % |
| cubic | 6,572.2 | +0.41 % | -46.46 % | -0.16 % |
| edn | 5,748.1 | -0.20 % | -52.39 % | +0.01 % |
| huffbench | 2,825.9 | -0.78 % | -20.72 % | -0.46 % |
| matmult-int | 7,322.1 | +0.02 % | -59.15 % | +0.05 % |
| minver | 5,093.4 | +0.01 % | -50.44 % | +0.23 % |
| nbody | 4,047.9 | +0.24 % | -51.65 % | -0.94 % |
| nettle-aes | 2,125.6 | -0.08 % | -2.74 % | -0.30 % |
| nettle-sha256 | 2,423.1 | +0.80 % | -18.48 % | -0.09 % |
| nsichneu | 4,296.6 | +0.63 % | +0.49 % | +0.84 % |
| picojpeg | 4,053.4 | +0.08 % | -37.98 % | -0.22 % |
| qrduino | 2,523.2 | -0.45 % | -17.43 % | -0.39 % |
| sglib-combined | 2,508.0 | -0.26 % | -10.76 % | -0.83 % |
| slre | 2,365.7 | -0.55 % | -0.87 % | -1.40 % |
| st | 7,283.9 | +0.11 % | -65.33 % | +0.12 % |
| statemate | 1,348.6 | +1.06 % | -1.05 % | -1.27 % |
| ud | 3,192.9 | +0.22 % | -30.42 % | -0.39 % |
| wikisort | 3,807.9 | -0.22 % | -53.43 % | -0.29 % |
| all 20 | 79,801.4 | +0.04 % | -39.93 % | -0.17 % |

- **Floor:** the A/A pair differs by a median of 0.23 % per benchmark, at most 1.06 % (statemate), 0.04 % in total;
  each benchmark's own is in the table. The spread of today's 16 runs is a median of 2.67 %, at most 9.40 %.
- **The rule** (the note's; the floor for "no benchmark slower" is the largest A/A of any benchmark, fixed by the lead
  before any run): byte reads meet it. Against its own A/A no benchmark is slower either. Layout (no rule; for
  information): nothing is slower beyond the largest A/A; beyond its own A/A are CoreMark +0.69 %, nsichneu +0.84 %,
  minver +0.23 %, st +0.12 %, and matmult-int +0.05 %.
- **Refused and repeated:** 16 of 656 runs, at most 1 before an accepted one; all as not quiet. Other CPUs' load over
  the accepted windows, a median of 62 % of a CPU (30 to 185), from the desktop; 1-minute load average 1.3 to 2.4. No
  run was too short for the quiet checks.
- **Clock:** no idle clock and no clock check (the human). The runs' own clock: today a median of 4.42 GHz (3.85 to
  4.65), byte reads 4.22 (3.77 to 4.53), layout 4.44, today-b 4.43. Cycles:u don't depend on it as wall time does;
  wall time falls by 36.5 % for byte reads, less than the cycles by the lower clock.

### Byte reads against the pairs
The bound's in-block pairs (a byte store, then a 4-byte read of the same word), scaled by host instructions to the
bench window ([pairs.txt](byte-reads/pairs.txt)):

| | pairs (M) | cycles saved (M) | per pair | IPC today | IPC byte reads |
|---|---|---|---|---|---|
| st | 377.6 | 4 758.8 | 12.6 | 1.28 | 3.72 |
| aha-mont64 | 304.2 | 4 708.0 | 15.5 | 1.07 | 2.90 |
| CoreMark | 14.2 | 181.8 | 12.8 | 3.19 | 3.66 |
| nsichneu | 0 | -21.0 | | 2.28 | 2.27 |
| all 20 | 2 868 | 31 867 | 11.1 | | |

aha-mont64 and st had the lowest IPC and the most pairs per cycle, and gain most, though byte reads add 2.5 % and 0.5
% instructions there: each carry-in with the normal sense costs a `cmc`. The gain exceeds the bound's 36.3 % at 11
cycles a pair: the bound took its window's cycles from an older, noisier bench run (nsichneu's IPC 1.68 there, 2.28
here; nettle-aes 2.38 and 4.47), so its denominator was larger, and it counted only pairs in one block. The per-pair
figure divides the whole change by the in-block pairs only, and the failed forwardings weren't counted on the machine,
so the mechanism is inferred from the pairs, the cost per pair, and nsichneu's 0.

### nsichneu and the layout
nsichneu's medians (M cycles): today 4 296, today-b 4 324, byte reads 4 318, layout 4 332. The layout is not faster:
+0.84 % against the largest A/A of 1.06 %. In feature 8's rounds, at ed927b81d, today was 5 045 (today-b 5 099) and
the one-base variant 4 379; feature 9's base now runs 4 211. nsichneu's instructions fell 7 % since (10 521 M to 9 783
M, the dead `mov` of feature 11 among them), its cycles 15 %. So on the current code the gain that feature 8 saw is
already in the base, and the layout adds nothing. The spike can't tell whether the layout or the freed register made
it at ed927b81d: that would take this variant on that base.

## Instructions
Callgrind, the gate build's window ([instructions.txt](byte-reads/instructions.txt)): byte reads +0.18 % (546 386 of
305 645 387, all in the guest work, where `cmc` lands); aha-mont64 +2.54 %, st +0.52 %, CoreMark +0.01 %, nsichneu
0.00 %. Layout +0.01 %, every class of the generated code equal to today's; CoreMark +0.12 %, outside the generated
code, most likely the copies at each entry.

## Limits
- The cycles are one host's (Zen 4), with the desktop running and no clock check; two calibrations before the rounds
  did not settle.
- Variant 3's copies cost host instructions per entry from Rust, not isolated: overhead.py's "compiling" phase reads 1
  795 host instructions a block where feature 8's read 20 237, so its compile and dispatch rows don't separate them. I
  didn't look into the cause.
- Variant 3 was measured alone, not with variant 2.
- 4-byte reads of other state words stored by a narrower store were not looked for.

## Deviations
- Beyond the note: Q and GE are read as bytes in MRS (one loop with the flags), and MSR's stores are bytes.
- The calibrated idle clock and clock check were dropped by the human's decision, so refusals were for load only.
