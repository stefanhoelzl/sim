# Feature 6: sigbench's time base, the same work per event

Status: drafted (2026-12-23), before its design read; the human asked for the fix in place of a backlog line.
Milestone: [interrupts](README.md). It gives `sigbench` the rule that the human decided for `irqbench`'s ticks
([irqbench-interrupts.md](irqbench-interrupts.md#decisions)): a window is the same work on every simulator.

Oracle tests: the lines of `bench/firmware/sigbench/expected.txt` and the hand-worked cases of the C model
(`tools/bench/peripherals/test_sig_peripherals.c`), both unchanged.

## Goal
A window of a `sigbench` ELF holds the same instructions on every simulator. Today one guest instruction is one bench
cycle on QEMU `-icount` and on Renode ([the time base](../../architecture/sigbench.md#the-time-base)), and sim's core
cycle is one: sim's cost table charges a load 2 cycles and a taken branch 3, so a competitor executes more
instructions than sim in the same window. The bench clock of a competitor advances by sim's cycles per instruction
of the ELF it runs. Done when:
- the six ELFs print their lines on QEMU `-icount` and on Renode with their rates, `r0` 1;
- a window on QEMU `-icount` holds sim's instructions within 1 %;
- the rates are sim's cycles and instructions of each window, in a table of the tools that a tool test holds current;
- [sigbench.md](../../architecture/sigbench.md) and [benchmarks.md](../../architecture/benchmarks.md) say so;
- `./x test-tools tools/bench` and `./x gate` pass. Nothing of sim's product crates changes, and no ELF.

## Measured
sim's cycles and instructions between the triggers, the gate's build, by a spike of the lead: an example of
`sim-model-bench`, not committed, that runs the window in runs of one clock period, each one instruction. Each
window's cycles equal the stored ones (`crates/sim-model-bench/tests/benchmarks/cycles.rs:90-95`), so the counted
runs are the stored ones.

| ELF | Cycles | Instructions | Cycles per instruction |
|---|---:|---:|---:|
| `sigbench-periodic` | 2 880 370 | 1 708 158 | 1.686 |
| `sigbench-deadline` | 4 027 094 | 2 409 232 | 1.672 |
| `sigbench-sampling` | 3 094 139 | 2 476 398 | 1.249 |
| `sigbench-chain` | 4 018 818 | 2 751 206 | 1.461 |
| `sigbench-clocks` | 3 360 287 | 1 807 469 | 1.859 |
| `sigbench` | 627 171 327 | 373 305 525 | 1.680 |

So a competitor executes 1.25 to 1.86 times sim's instructions in a window today.

## Public API
None. The tools change: the runner's mode, the rates' table, two properties of QEMU's device, and two parameters of
Renode's peripheral.

## How
- **sim counts a window's instructions.** The runner of `./x bench-reference` (`bench`,
  `crates/sim-model-bench/examples/shared/bench.rs`) gains a mode, `bench --instructions <ELF>`: it runs to the start
  trigger, then in runs of one clock period to the stop trigger, and prints `cycles C` and `instructions N`. A run to
  one picosecond after the core's now executes the instruction that starts at now and no other
  (`CortexM::run_until`, `crates/sim-model-cortex-m/src/lib.rs:288`: the first instruction that starts at or after
  the run's end isn't included), and a split changes no result (the benchmark tests' sliced checks,
  [benchmarks](../../architecture/benchmarks.md#the-checks)). Feature 5 corrects `irqbench`'s reloads with the same
  mode; an entry, a return, and a sleeping cycle are runs without an instruction there, which its note settles.
- **The rates' table** is `tools/bench/sigbench-rates.toml`: per ELF, the cycles and the instructions of its window
  in the gate's build. Why the gate's build: a kernel's calls are alike, so its rate holds at every scale, and the
  gate's windows count in seconds. `tools/bench/rates.py --write` builds the runner, counts the six ELFs, and writes
  the table; without `--write` it compares.
- **A tool test holds the table current:** each entry's cycles equal the stored window of the benchmark tests
  (`cycles.rs`), which the gate holds equal to sim's. A changed kernel or a changed cost moves the stored cycles, and
  the test fails until the table is written anew.
- **The C model applies the rate.** `sp_rate(sp, cycles, instructions)` sets it; `sp_read` and `sp_write` take the
  adapter's count of instructions, as today, and bring the model to the bench cycle floor(n × cycles / instructions),
  the product in 128 bits. The rate at reset is 1 to 1, so the hand-worked cases hold as they are.
- **The glue passes it.** QEMU's device takes two properties and Renode's peripheral two constructor parameters, the
  entry's cycles and instructions; each calls `sp_rate` once. The adapters (`tools/bench/sims/qemu.py`, which
  `qemu_icount.py` wraps, and `renode.py`) read the entry by the ELF's name; a benchmark without an entry runs at
  1 to 1, so `membench-registers` and every other ELF are untouched.
- **A reference entry's key holds its rate,** so an entry measured at another rate is stale
  (`reference.entry_key`, `tools/bench/reference.py:80`).
- **The lines don't change.** A kernel prints only values that the models fix at their own instants
  ([What a kernel prints](../../architecture/sigbench.md#what-a-kernel-prints)); the rate changes how many
  instructions lie between two events, never a printed value. A line that changes with the rate is a kernel's defect
  and goes to the lead.

## Tests that decide "done"
- The six ELFs of the competitor build on QEMU `-icount` and on Renode, with their rates: `common.verdict` against
  the unchanged `expected.txt`.
- QEMU `-icount`'s instructions between the triggers of each ELF of the gate's build, by the plugin of the tree
  (`specs/planned/memory-access/spikes/qemu-access-counts/`), against the table's: within 1 %.
- The C model's test (`test_sig_peripherals.c`), new cases beside the hand-worked ones: at a rate of 7 to 4 the
  instants 0, 1, 3, and 4 are the cycles 0, 1, 5, and 7; a count near 2^64 doesn't overflow; an instant before the
  previous access's is still `SP_TIME`.
- Tool tests, in classes of their own: every ELF of `build.SIGBENCH` has an entry, and no other benchmark; each
  entry's cycles equal the stored window; an adapter's command holds the rate for a `sigbench` ELF and none for
  another; a key differs with the rate.
- `rates.py` without `--write` on the committed table: equal.

## Changes of another author's tests
None: the new cases and tests stand beside the existing ones.

## Risks
- **The mix runs at one rate,** its window's average, 1.680; its kernels' own rates are 1.25 to 1.86.
- **QEMU is built anew,** since its device changes (`tools/tool/qemu.py`), and Renode's library too.
- **The reference file's entries of QEMU `-icount` and Renode go stale** with the device, for every benchmark, as
  sim's do with every change of its runner. `./x bench-reference` measures them again on a quiet machine; that run is
  the human's, after this feature.
- Renode reads the count at the start of an access's translation block, as today; the rate doesn't change that
  error.

## Mechanisms added, each with what it replaces
- The runner's mode `--instructions`: none replaced.
- The rates' table, its writer, and `sp_rate`: replace the fixed one bench cycle per instruction.

## What it deletes
The sentences of `sigbench.md` that say one guest instruction is one bench cycle on each competitor, and that a period
is about 160 000 instructions on each.

## Decisions
The human's, 2026-12-23:
- `sigbench`'s events hold the same work on every simulator, as `irqbench`'s ticks do, and this milestone fixes it.
  Not a backlog line.
