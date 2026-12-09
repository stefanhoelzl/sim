# Spike: the fast path's site at main's wall time

The evidence of feature 18's design note ([site-layout.md](../site-layout.md)): the prototype of the three decided fixes
and of every write limit as an immediate, the measurements that led to them, and the counts of its flushes. The
prototype, branch `feature-18-proto` (2960406c8; the three fixes at e8fc14964), wasn't kept; its wall-time tables are
in [data/site-layout/](data/site-layout/); its scripts, logs, runner builds, ELFs, and arena dumps weren't kept, and
the numbers here stand.

## The prototype
Each fix behind a build-time switch of `option_env!`, so that one tree builds every variant:
- `SIM_F18_L`: the site's words in a block after the budget, before the indirect table (`Words`, native.rs);
- `SIM_F18_R`: a read compares against its range's end as an immediate;
- `SIM_F18_B`: one host address per memory, the region's offset folded in; the access `[rdx + rcx]`;
- `SIM_F18_W`: every write limit an immediate of the code written (Decisions 5 and 6): a memory's in the block, `cmp
  ecx, imm32; jae`, from `BlockOut::write_limit`, which the engine sets before each translation; a small range's in its
  routine's leaf, patched in place at a lowering (`Routines::imms`); the limits from the hull of every range the core
  translated (`Code::hull`, kept by a change of code); a lowering takes a fresh code key, so the key check flushes;
- `SIM_F18_D`: an experiment, the write limit's load kept and its result unused;
- `SIM_F18_COUNT`: prints each flush, each lowering, and each stop of the runner, for the counts below.

Its test chips: `crates/sim-engine/tests/unit/lowered.rs`, three tests of Decisions 5 and 6, passing.

## Why the feature: feature 17's wall time
Measured with an ad-hoc script (`ab.py`: the window between `BKPT #1` and `#2`, interleaved, pinned to one CPU, rounds
started at a load below 1.5), the medians against main; not a measurement of record, which `./x bench-reference`'s A/B
mode gives:

| | statemate | matmult-int | nettle-sha256 |
|---|---:|---:|---:|
| feature 17 | +25.0 % | +10.1 % | +7.3 % |
| layout alone | +9.9 % | +9.3 % | +2.1 % |
| reads against a constant alone | +15.4 % | +8.9 % | +2.4 % |
| one base word alone | +14.3 % | +9.8 % | +2.8 % |
| the three | +5.0 % | +8.4 % | -2.6 % |
| the three, writes against an immediate | -0.4 % | +0.2 % | -1.6 % |

Over the 22, five rounds: feature 17 left 11 within 2 % of main, the three 15, the three with immediate writes 20;
`aha-mont64` (+3.9 %) and `sglib-combined` (+3.1 %) stayed above, a question for the A/B mode.

Window-only counters (`./x perf stat --control`, `perfwin.py`, one run each): on statemate the op cache's misses were
27 times main's in feature 17, 3.4 times with the three fixes; its cycles +18 %, +4 %, and -1.4 % with immediate writes.
On matmult-int the three fixes left +8.7 % of cycles with the op cache at main's; the same code with the write limit's
load kept and unused was slower again. The load of a write limit costs, not its compare: as `FAILED_APPROACHES.md`'s
memory-form budget compare, a `cmp` with a memory operand before `jcc` doesn't macro-fuse on Zen 4.

## Flushes of the prototype
Every write limit an immediate (`SIM_F18_W`), the lowered limit kept across changes of code; counted with
`SIM_F18_COUNT` on the gate's ELFs, and by the engine's tests:

| Firmware | flushes before | after | lowerings | in the window |
|---|---:|---:|---:|---:|
| `code-ram-loaded` | 2 | 3 | 1 | - |
| `code-self-modifying` | 79 | 80 | 1 | - |
| `membench-code` and each of its 8 kernels | 0 | 4 | 4 | 0 |
| the others of `./x bench`, in their window (its profile) | 0 | 0 | 0 | 0 |

`membench-code`'s four lowerings: one before `BKPT #1` (its first SRAM block), three after `BKPT #2`, in code run
after the window and lower in SRAM than any code before it. The profile of `./x bench` took every flush of the run as a
block map that isn't whole; the prototype counts only the window's and writes the block map at `BKPT #2`.

## Instructions
`./x bench` with every switch (`bench-LRBW.txt`), against feature 17's `bench/numbers.toml`: `generated` equal on every
benchmark; the window -0.03 to +0.03 % per benchmark, +0.00 % over all. The first build, which widened the hulls at
every fetch and set the block's limits at every translation, cost +2 to +4 % of Rust (CoreMark's window +0.60 %); the
hulls folded after a translation and the limits set only where they changed took it back. The rows that moved most:

```text
benchmark                         generated    change         rust    change       window    change
coremark                           14407989   +0.00 %      2735821   +0.05 %     17143810   +0.01 %
embench-matmult-int                19133748   +0.00 %        39018   +0.07 %     19172766   +0.00 %
embench-statemate                   9885040   +0.00 %        38825   +0.72 %      9923865   +0.00 %
membench-system-alloc              14082623   +0.00 %      1182310   +0.36 %     15264933   +0.03 %
membench-arrays-cipher             15062339   +0.00 %      2806087   -0.18 %     17868426   -0.03 %
membench-code                      79406134   +0.00 %     31382771   +0.07 %    110788905   +0.02 %
all                              1571629771   +0.00 %    446952122   +0.01 %   2018581893   +0.00 %
```

## Commits not kept
The commits this note names that neither main nor memory-access holds (2960406c8 and e8fc14964) were prototypes, spikes,
baselines, or states before a rebase; they weren't kept, and the numbers here stand.
