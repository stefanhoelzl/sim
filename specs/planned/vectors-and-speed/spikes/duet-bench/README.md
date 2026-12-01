# Duet benchmarking for the reference

Status: spike, ended, not built (2026-12-01). Read first: [feature 15](../../bench-tools.md).

The spike asks whether running the compared simulators at the same moment on different cores gives
`./x bench-reference` repeatable ratios on this machine, with no settings changed and other work running. The
procedure is the duet procedure of arXiv 2001.05811, of which the author read only the abstract.

## Decision
`./x bench-reference` runs each simulator alone, one after another, on a quiet machine: no duet, no parallel runs, no
guard. The prepared comparison of the three designs isn't run; of `quiet.py` only the one-after-another design ran
([One after another](#one-after-another-on-a-quiet-machine)) (the human, 2026-12-01).

## What was measured
- **Machine:** AMD Ryzen 7 7840U laptop, 8 cores, turbo on. Other agents' niced work ran throughout, so no condition
  was quiet.
- **Simulators:** sim at 345a6f1f4, sim again (A/A), feature 14 at 29ae2a164 ("f14"), QEMU, Renode, and Unicorn, each
  pinned to one CPU of its own core (8, 10, 12, 14), Renode too.
- **Benchmarks:** coremark, st, nsichneu, and aha-mont64. Windows are about 1.5 s when calibrated, 0.7 to 1.5 s in the
  series, sized by iterations per simulator; sim's guest cycles per iteration are constant over the sizes used.
- **Run:** a group's simulators wait at their first trigger and are released together; the window ends at each one's
  second trigger, by the harness's clock. No perf and no counters.
- **Designs:** one after another; pairs (sim with each other simulator, cores swapped round by round); all four (sim and
  the three rivals; for the A/A, sim twice and two of the three rivals in turn, because five exceed the four cores).
- **Conditions:** as is (load1 4.5 to 10.1), with 4 `nice 10` burners (6.1 to 14.7), and a fresh start directly after
  (3.3 to 12.8). 16 rounds each, fixed after a 4-round first look.
- **Guarded series** (post hoc): one after another and pairs, with a spin loop at nice 0 on the SMT siblings of CPUs 8
  and 10 for the whole series; the same three conditions, 16 rounds.
- **All 20 benchmarks** (guarded pairs, sim, f14, and QEMU): stopped after 6 to 7 of 8 rounds, without burners only.

Not measured: hours apart, pairs or all four on a quiet machine, all four under the guard, Renode and Unicorn on all 20, memory bandwidth,
the shared cache, and power.

## Results
### Movement between the three conditions
A ratio is the rival's time per iteration over sim's. The geomean over the 4 benchmarks moves by, with the worst
single benchmark in parentheses:

| | One after another | Pairs | All four | Guarded, one after another | Guarded pairs |
|---|---|---|---|---|---|
| A/A | 0.8 % (2.3) | 3.1 % (11.7) | 1.7 % (5.3) | 0.3 % (1.3) | 0.4 % (2.1) |
| QEMU | 13.4 % (39) | 16.5 % (46) | 25.3 % (53) | 1.2 % (3.9) | 1.0 % (2.3) |
| Renode | 8.9 % (17) | 6.5 % (28) | 15.8 % (47) | 1.7 % (4.3) | 1.7 % (4.7) |
| Unicorn | 2.1 % (19) | 11.4 % (38) | 17.5 % (36) | 2.2 % (8.8) | 0.7 % (3.4) |

As is against fresh, mean per benchmark (one after another, pairs, all four): QEMU 2.4, 2.5, 8.2 %; Renode 2.1, 5.0,
5.6 %; Unicorn 2.0, 2.5, 7.1 %. The burners cause the rest. Unguarded duet is no more repeatable than one after
another.

### Why duet doesn't cancel the load
- A busy SMT sibling (over 80 %, against under 10 %) slows a run by 1.3 to 2.1 times, by a factor that differs between
  simulators and benchmarks, so it isn't common to both sides of a pair.
- Two cores in a pair have different siblings. At least one sibling is over 50 % busy in 11 % of the groups of one after
  another, 35 % of the pairs, and 80 % of all four; in all four, by CPU: 8: 5 %, 10: 55 %, 12: 39 %, 14: 27 %.
- With the sibling under 10 % busy, all four costs sim 6 to 10 %, QEMU 0 to 11 %, Renode 3 to 7 %, and Unicorn 0 to 3 %
  over one after another, except Unicorn's nsichneu (0.80, 7 runs, unexplained). The causes can't be separated.
- All four against pairs, as is and fresh: QEMU -5 to +22 %, Renode -12 to +6 %, Unicorn -16 to +22 %.
- Overlap: the median deviation from the cell's median is 2.5 % (pairs) and 2.6 % (all four) at an overlap of 0.95 or
  more, 6 to 14 % below. A low overlap also marks a disturbed run.

### The guard changes the ratios
It makes the numbers repeatable and changes the quantity. Time per iteration one after another, guarded over
idle sibling (a cut chosen afterwards, 16 to 29 runs per cell):

| | aha-mont64 | coremark | nsichneu | st |
|---|---|---|---|---|
| sim | 1.21 | 1.77 | 1.40 | 1.18 |
| f14 | 1.96 | 1.93 | 1.39 | 1.85 |
| QEMU | 1.86 | 1.78 | 1.63 | 1.86 |
| Renode | 1.44 | 1.44 | 1.15 | 1.42 |
| Unicorn | 1.79 | 1.71 | 1.49 | 1.73 |

Ratios to sim, idle siblings (one after another, pairs; 6 to 14 pairs per cell) against guarded:

| | Idle | Guarded |
|---|---|---|
| f14, aha-mont64 | 0.408, 0.418 | 0.661, 0.658 |
| f14, st | 0.389, 0.383 | 0.608, 0.606 |
| f14, coremark | 0.882, 0.884 | 0.962, 0.967 |
| QEMU, st | 0.748, 0.693 | 1.178, 1.134 |
| Unicorn, aha-mont64 | 0.762, 0.730 | 1.129, 1.094 |

The last two rows flip the ordering, both in sim's favor. The idle ratios of f14 agree with feature 14's measured
cycles (-60 to -66 %); the guarded ones don't. That sim's base loses little to a busy sibling because it waits on
failed store forwardings is a guess, not tested.

### Spread, start time, and cost
- A/A pairs: the interquartile range is 8 to 12 % without the guard and 0.8 to 1.5 % with it; one after another 3.8 to
  5.4 % and 1.4 to 3.2 %.
- All 20 benchmarks, partial: the A/A medians are 0.990 to 1.006; the interquartile range reaches 6 % (ud).
- Start time (launch to first trigger): the ratios' interquartile ranges are 11 to 52 % in every design, not usable.
- All 20 benchmarks, 3 rivals, and A/A at 16 rounds, extrapolated: about 50 minutes for guarded pairs (75 under load),
  35 to 45 for all four.
- A guarded Renode run hung until the 180 s limit once and was repeated.

## One after another on a quiet machine
The run of `quiet.py run ... seq`: the 4 benchmarks, 6 rounds as two halves of 3, each round and benchmark on one CPU
(8, 10, 12, or 14 in turn), sim, sim again, QEMU, Renode, and Unicorn in rotating order, windows of about 0.9 s. It took
3 minutes (17:20 to 17:23), with the desktop in use: load1 1.8 to 2.8, other CPUs busy 1.35 (median) to 2.6. The CPU
was at 95 to 100 °C throughout, and the clock at the windows' ends was 3.67 to 4.84 GHz. The sibling limit was 60 %
instead of the prepared 15 %, changed before the run on the lead's instruction. No run was marked or repeated, so there
is no marked run to compare. The halves are minutes apart, so they don't show drift over hours.

Ratio to sim of the same round, median (minimum to maximum) over 6 rounds. The halves are the medians of 3 rounds:

| | coremark | st | nsichneu | aha-mont64 |
|---|---|---|---|---|
| sim again | 1.005 (0.970 to 1.031) | 0.991 (0.983 to 1.007) | 1.007 (0.881 to 1.062) | 0.999 (0.939 to 1.034) |
| its halves | 1.000, 1.018 | 0.993, 0.990 | 1.011, 0.908 | 1.001, 0.996 |
| QEMU | 1.897 (1.730 to 2.000) | 0.776 (0.739 to 0.829) | 4.231 (3.742 to 4.820) | 0.331 (0.294 to 0.346) |
| its halves | 1.898, 1.896 | 0.809, 0.760 | 4.230, 4.232 | 0.326, 0.335 |
| Renode | 6.848 (6.660 to 7.140) | 3.598 (3.339 to 3.673) | 13.456 (12.772 to 14.990) | 2.550 (2.406 to 2.673) |
| its halves | 6.956, 6.794 | 3.438, 3.616 | 13.573, 13.339 | 2.512, 2.610 |
| Unicorn | 6.729 (6.351 to 6.928) | 2.058 (2.019 to 2.271) | 4.400 (3.366 to 5.080) | 0.780 (0.732 to 0.839) |
| its halves | 6.723, 6.736 | 2.046, 2.065 | 4.399, 4.401 | 0.759, 0.800 |

Time per iteration in microseconds, median (minimum to maximum, % of the median):

| | coremark | st | nsichneu | aha-mont64 |
|---|---|---|---|---|
| sim | 113.7 (-4.2 to +5.1) | 2735 (-7.0 to +2.6) | 1797 (-8.1 to +13.3) | 2838 (-3.2 to +10.4) |
| sim again | 114.7 (-5.1 to +1.5) | 2722 (-7.5 to +2.3) | 1721 (-4.2 to +18.7) | 2855 (-1.5 to +3.1) |
| QEMU | 216.0 (-4.3 to +3.5) | 2114 (-8.5 to +10.0) | 7483 (-5.8 to +8.0) | 945.9 (-6.5 to +3.5) |
| Renode | 784.3 (-3.4 to +3.1) | 9614 (-4.6 to +4.8) | 24864 (-5.2 to +7.1) | 7349 (-3.3 to +2.6) |
| Unicorn | 759.4 (-4.4 to +4.1) | 5646 (-7.5 to +10.3) | 7935 (-21.2 to +5.7) | 2245 (-4.3 to +6.5) |

Half against half, the mean and the worst of the 4 benchmarks, and the movement of the geomean. "Ratio of medians" is
the division of each simulator's median of 3 runs:

| | Ratios of a round | Geomean | Ratio of medians |
|---|---|---|---|
| sim again | 3.5 % (11.3) | 2.5 % | 3.5 % (12.9) |
| QEMU | 2.3 % (6.4) | 0.9 % | 7.0 % (11.3) |
| Renode | 3.3 % (5.2) | 1.2 % | 6.0 % (8.1) |
| Unicorn | 1.6 % (5.3) | 1.6 % | 1.2 % (1.5) |

- **3 rounds:** the two halves differ by up to 6.4 % for a rival's ratio and 11.3 % for sim against itself (nsichneu).
- **Within a round:** sim against sim spans 0.881 to 1.062 over all benchmarks and rounds, so a single round's ratio is
  uncertain by up to 12 %. nsichneu's is the largest (time of sim: -8.1 to +13.3 %).
- **Sibling share:** the time over the cell's median is 0.984 below 5 % (52 runs), 1.003 from 5 to 15 % (46), and 1.033
  from 15 to 60 % (22; largest 1.19). The 15 % mark would have marked those 22. These bands are post hoc.
- **CPU:** no CPU differs by more than 1 % from the cell's median (30 runs each).
- **Start** (launch to first trigger), seconds, median: sim 0.004, QEMU 0.042, Renode 2.276, Unicorn 0.005.
- **Time:** 1.39 s a run; the 20 benchmarks of 4 simulators would take about 6 minutes at 3 rounds and 11 at 6, and
  with sim again 7 and 14 (extrapolated, windows of 0.9 s).

## Deviations of the author
- The guard was added after the first series, without asking. All four was left out of the guarded series, and pairs
  were chosen for the all-20 run, without asking; the lead stopped that run.
- The idle-sibling cuts, `posthoc.py`, and `guardcost.py` were chosen after the tables were seen.
- `out/first.jsonl` labels every record `four` (a defect of `duet.py`, since fixed); the group's size gives the design.
  It served only to choose the number of rounds.
- The 20 benchmarks' ELFs rest on r0 and the stops; cycle linearity and CoreMark's CRC lines were checked on the 4.

## Files
| File | Holds |
|---|---|
| `duet.py` | the harness: `calibrate` and `run` (`--guard`, `--load`) |
| `firstlook.py` | linearity, CRC lines, and the pinning of QEMU and Renode |
| `analyse.py`, `posthoc.py`, `guardcost.py` | the tables |
| `quiet.py` | the prepared comparison of the three designs; only its one-after-another design ran |
| `alone.py` | the tables of that run |
| `out/` | the raw records, the sizes, and the tables' text |
