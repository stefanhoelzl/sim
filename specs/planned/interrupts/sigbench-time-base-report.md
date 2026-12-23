# Report: sigbench's time base, the same work per window

Status: feature 6 of [interrupts](README.md), design note [sigbench-time-base.md](sigbench-time-base.md). It records how
the numbers were taken, the rates, the oracle of sim's count, each ELF's instructions on sim, QEMU `-icount`, and Renode
before and after the change, the runs, and the gate.

## Summary
- **A window holds sim's instructions** on both competitors: at most 0.011 % off on QEMU `-icount` and 0.013 % on Renode.
  At one bench cycle per instruction they executed 24.9 to 85.9 % more than sim.
- **sim's count equals QEMU's and Renode's** on CoreMark and on `embench-crc32`, to the instruction.
- **Every line stays:** the six ELFs print the lines of `bench/firmware/sigbench/expected.txt` with `r0` 1 on both, at
  their rates.
- **No ELF changes:** `common.elf_hash` of the competitor builds' ELFs equals the hash in each of the 309 entries of
  `bench/reference/reference.json`.

## How the numbers were taken
All commands from the repository root, on an AMD Ryzen 7 7840U beside other work. The scripts are in
[spikes/instructions/](spikes/instructions/README.md).

```sh
# the rates: written, then compared
uv run --no-project python -I tools/bench/rates.py --write
uv run --no-project python -I tools/bench/rates.py
# the instructions of a window on the competitor build; before the change without sim, then after it
uv run --no-project python -I specs/planned/interrupts/spikes/instructions/count.py sim,qemu-icount,renode \
    sigbench-periodic sigbench-deadline sigbench-sampling sigbench-chain sigbench-clocks sigbench coremark embench-crc32
```

- **sim** runs the example `instructions` on the competitor build for sim, `build.elf_dir("sim")`: the same scales as the
  other platform layers.
- **QEMU `-icount`** counts by the TCG plugin `marks.c`, **Renode** by hooks that read `ExecutedInstructions`. Both write
  the count at the execution of `BKPT #1`, of the instruction after it, and of `BKPT #2`.
- **The window** is the count from the instruction after `BKPT #1` to `BKPT #2`, so it leaves the trigger handler out.
  The `BKPT` and the handler are 69 instructions on QEMU and 5 on Renode, in every run.
- **Before** is d2097b454, whose device and peripheral take one bench cycle per instruction.

## The rates
`bench/sigbench-rates.toml`, of the gate's build. The cycles are those of the stored windows
(`crates/sim-model-bench/tests/benchmarks/cycles.rs`), and the numbers equal those of the lead's spike in the note.

| ELF | Cycles | Instructions | Cycles per instruction |
|---|---:|---:|---:|
| `sigbench-periodic` | 2 880 370 | 1 708 158 | 1.686 |
| `sigbench-deadline` | 4 027 094 | 2 409 232 | 1.672 |
| `sigbench-sampling` | 3 094 139 | 2 476 398 | 1.249 |
| `sigbench-chain` | 4 018 818 | 2 751 206 | 1.461 |
| `sigbench-clocks` | 3 360 287 | 1 807 469 | 1.859 |
| `sigbench` | 627 171 327 | 373 305 525 | 1.680 |

`rates.py` counts all six in about 35 s; without `--write`, it finds the committed table equal.

## The count's oracle
No timer sets the work of these two, so their windows hold the same instructions on every simulator:

| ELF | sim | QEMU `-icount` | Renode |
|---|---:|---:|---:|
| `coremark`, 3 000 iterations | 836 615 497 | 836 615 497 | 836 615 497 |
| `embench-crc32`, `CPU_MHZ` 600 | 1 672 188 012 | 1 672 188 012 | 1 672 188 012 |

## The instructions of a window
The competitor build: 40 times the gate's calls for a kernel, the gate's one sequence for the mix. The percentages are
against sim.

| ELF | sim | QEMU `-icount`, before | Renode, before | QEMU `-icount`, after | Renode, after |
|---|---:|---:|---:|---:|---:|
| `sigbench-periodic` | 68 326 362 | 115 208 202 (+68.6 %) | 115 206 602 (+68.6 %) | 68 325 562 (-0.001 %) | 68 324 362 (-0.003 %) |
| `sigbench-deadline` | 96 398 776 | 161 129 702 (+67.1 %) | 161 129 780 (+67.1 %) | 96 398 442 (-0.000 %) | 96 398 500 (-0.000 %) |
| `sigbench-sampling` | 99 055 962 | 123 742 642 (+24.9 %) | 123 739 051 (+24.9 %) | 99 044 922 (-0.011 %) | 99 042 978 (-0.013 %) |
| `sigbench-chain` | 110 048 162 | 160 723 202 (+46.0 %) | 160 719 042 (+46.0 %) | 110 039 842 (-0.008 %) | 110 036 020 (-0.011 %) |
| `sigbench-clocks` | 72 299 002 | 134 406 802 (+85.9 %) | 134 406 402 (+85.9 %) | 72 299 202 (+0.000 %) | 72 299 002 (0) |
| `sigbench` | 373 305 525 | 627 137 604 (+68.0 %) | 627 131 442 (+68.0 %) | 373 302 126 (-0.001 %) | 373 295 303 (-0.003 %) |

- **The rate of the gate's build holds at the larger scale:** sim's cycles per instruction on the competitor build are
  those of the table to three decimals.
- **A rate of 1 to 1 fails the check** of 1 % by 24.9 % or more, `sigbench-sampling`'s.

## The runs
Each run of the table above is a run through the simulator's adapter with `common.verdict`'s check: the stops 1, 2, 0,
`r0` 1, and exactly the lines of `expected.txt`, unchanged. All 12 `sigbench` runs at their rates pass, and so do the
four of the oracle. Beside them:
- **Plain QEMU's guard** (`reference.sig_guard`) passes with the properties in its command: one call of K1 stops at its
  first access to `sigbench`'s window, with no output.
- **A rate of 0** ends QEMU at its start, `sig-cycles and sig-instructions must not be 0`. On Renode the platform doesn't
  load, and no GDB server starts.

## Changes by the author
1. **The adapters read the table through `build.sigbench_rate`,** beside `irqbench_reload`, not from `rates.py`. An
   existing tool test (`test_counts.py`, `ImportTest`) lets an adapter import only `build` and `core` of the bench tools.
   The rate itself is in the entry's key, so a changed rate still shows.
2. **The C model never fires an event at `NEVER`** (`due`), the largest 64-bit value, which marks no event. Without the
   check, an access held at the largest instant loops forever on an event that never comes. No smaller instant changes.
3. **The scripts mark the instruction after `BKPT #1` too,** so the window leaves the trigger handler out, and the
   oracle's counts are equal without a correction.

## The gate
`./x gate` passes at f488ed9f2, the diff read's fixes in, this section the one change after it:

```text
bench .                  pass     3 s
speed .                  pass    57 s  against main: 0 of 65 rise more than 2 %; realtime median ~30.27, min ~3.61, max ~46.50
tool tests               pass     8 s
gate pass 248 s, 0 skipped (logs: target/gate-logs)
```

`./x test-tools tools/bench` passes, 94 tests, seven of them this feature's, and `./x check` passes.
