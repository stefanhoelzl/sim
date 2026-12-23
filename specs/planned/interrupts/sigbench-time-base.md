# Feature 6: sigbench's time base, the same work per event

Status: drafted (2026-12-23); its design read's twelve findings folded in
([Changes after the design read](#changes-after-the-design-read)); the human asked for the fix in place of a backlog
line. Milestone: [interrupts](README.md). It gives `sigbench` the rule that the human decided for `irqbench`'s ticks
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
- a window on QEMU `-icount` and on Renode holds sim's instructions within 1 %;
- the rates are sim's cycles and instructions of each window, in a table that the benchmark tests hold current;
- [sigbench.md](../../architecture/sigbench.md) and [benchmarks.md](../../architecture/benchmarks.md) say so;
- `./x test-tools tools/bench` and `./x gate` pass. Nothing of sim's product crates changes, no ELF, and not the
  runner that `./x bench-reference` times.

## Measured
sim's cycles and instructions between the triggers, the gate's build, by a spike of the lead: an example of
`sim-model-bench`, not committed, that runs the window in runs of one clock period, each one instruction. Each
window's cycles equal the stored ones (`crates/sim-model-bench/tests/benchmarks/cycles.rs:90-95`), so the counted
runs are the stored ones. The mix's count takes about a minute, a kernel's a second.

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
None. The tools change: an example of `sim-model-bench`, the rates' table, two properties of QEMU's device, and two
parameters of Renode's peripheral.

## How
- **sim counts a window's instructions,** in an example of its own, `instructions`
  (`crates/sim-model-bench/examples/`), beside `bench` and `profile` and with their `shared/halt.rs`:
  `instructions <ELF>` runs to the start trigger, then in runs of one clock period to the stop trigger, and prints
  `cycles C instructions N`. A run to one picosecond after the core's now executes the instruction that starts at now
  and no other: every cost is at least one cycle (`crates/sim-model-cortex-m/src/costs.rs`), and the first
  instruction that starts at or after the run's end isn't included (`CortexM::run_until`,
  `crates/sim-model-cortex-m/src/lib.rs:288`). A split changes no result (the benchmark tests' sliced checks,
  [benchmarks](../../architecture/benchmarks.md#the-checks)). Why its own example: the runner `bench` is what
  `./x bench-reference` times, and its file is in every entry's key of sim (`tools/bench/sims/sim.py`). Feature 5
  corrects `irqbench`'s reloads with the same example; an entry, a return, and a sleeping cycle are runs without an
  instruction there, which its note settles.
- **The rates' table** is `bench/sigbench-rates.toml`, beside `bench/numbers.toml`: per ELF, the hash of the gate's
  ELF, as `[elfs]` holds it, and the cycles and the instructions of its window in the gate's build. Why the gate's
  build: a kernel's calls are alike, so its rate holds at every scale, and the gate's windows count in a minute.
  `uv run --no-project python -I tools/bench/rates.py [--write]` builds the example, with the linker's directory on
  the path as `bench.py`'s main sets it, counts the six ELFs, and writes the table or compares it. No command of `x`.
- **The benchmark tests hold the table current,** in a test of their own beside `list.rs`, which reads
  `bench/numbers.toml` the same way: every `sigbench` name of the list has an entry and no other name; an entry's hash
  is its ELF's in `[elfs]`; an entry's cycles are the stored window's. A changed kernel changes its ELF's hash, which
  the speed check holds current, and a changed cost moves the stored cycles, so the test fails until the table is
  written anew. What stays unguarded: the instructions under a changed cost that moves no cycle of a window, whose
  end a timer's event fixes.
- **The C model applies the rate.** `sp_rate(sp, cycles, instructions)` sets it and refuses a 0. `sp_read` and
  `sp_write` take the adapter's count of instructions n, as today, and bring the model to the bench cycle
  floor(n × cycles / instructions), the product in 128 bits and the result held at the largest 64-bit instant. The
  rate is 1 to 1 from `sp_create`, so the hand-worked cases hold as they are, and `sp_reset` keeps it: QEMU resets
  the machine once after the device is made.
- **The glue passes it.** QEMU's device takes two properties and Renode's peripheral two constructor parameters, the
  entry's cycles and instructions, and calls `sp_rate` once. The adapters (`tools/bench/sims/qemu.py`, which
  `qemu_icount.py` wraps, and `renode.py`) read the entry by the ELF's name; a benchmark without an entry runs at
  1 to 1, so `membench-registers` and every other ELF are untouched. Plain QEMU's guard of `sigbench` gets the
  properties too, without effect: its device refuses every access.
- **A reference entry's key holds its rate** where its adapter applies one, and no part where none does, so only an
  entry measured at another rate is stale (`reference.entry_key`, `tools/bench/reference.py:80`).
- **The lines don't change.** A kernel prints only values that the models fix at their own instants
  ([What a kernel prints](../../architecture/sigbench.md#what-a-kernel-prints)); the rate changes how many
  instructions lie between two events, never a printed value, and no kernel needs a minimum of instructions per
  event. A line that changes with the rate is a kernel's defect and goes to the lead.
- **The measurement's scripts are committed,** as the spike directory `specs/planned/interrupts/spikes/instructions/`:
  QEMU's plugin that counts the instructions between the triggers, Renode's hook on `ExecutedInstructions`, and their
  driver, feature 0's, which features 5 and 6 use again.

## Tests that decide "done"
- **The count has an oracle of its own:** `instructions` on CoreMark and on one Embench kernel, whose work no timer
  sets, against QEMU `-icount`'s instructions between the triggers of the same benchmark: equal, but for the trigger
  handler's instructions, which the report names.
- **The rate is applied, on both:** each `sigbench` ELF of the competitor build on QEMU `-icount` and on Renode, with
  its rate: its instructions between the triggers within 1 % of `instructions`' count of the same benchmark's ELF for
  sim. It fails at a rate of 1 to 1 by 24.9 % or more.
- The six ELFs of the competitor build on QEMU `-icount` and on Renode, with their rates: `common.verdict` against
  the unchanged `expected.txt`.
- The C model's test (`test_sig_peripherals.c`), new cases beside the hand-worked ones: at a rate of 7 to 4 the
  instants 0, 1, 3, and 4 are the cycles 0, 1, 5, and 7; `sp_reset` keeps the rate; a count whose cycles pass 64 bits
  is held at the largest instant; a rate of 0 is refused; an instant before the previous access's is still `SP_TIME`.
- The benchmark tests' new test of the table, and tool tests in classes of their own: an adapter's command holds the
  rate for a `sigbench` ELF and none for another; a key differs with the rate, and a key without a rate is as today.
- `rates.py` without `--write` on the committed table: equal.

## Changes of another author's tests
None: the new cases and tests stand beside the existing ones.

## Risks
- **In the mix only the window is equal.** It runs at one rate, 1.680, its window's average; its kernels' own rates
  are 1.25 to 1.86, so an event of K4 holds 0.74 of sim's instructions there and one of K6 1.11, on 3.4 % and 11.8 %
  of the mix's guest time. `sigbench.md`'s limits say so. A rate per kernel inside the mix needs a word that the
  firmware writes to the bench blocks, on sim too: not here.
- **Every entry of the reference file goes stale but Unicorn's.** QEMU's binary holds the device, for plain QEMU
  too, and Renode's library the model; sim's entries go stale with every feature that changes sim's code.
  `./x bench-reference` measures them again on a quiet machine, at the milestone's end and before its merge (the
  human, 2026-12-23).
- **QEMU is built anew,** since its device changes (`tools/tool/qemu.py`), and Renode's library too.
- Renode reads the count at the start of an access's translation block. That error is the same in instructions and
  grows by the rate in bench cycles, up to 1.86 times; the kernels' margins of 213 cycles and more hold it.

## Mechanisms added, each with what it replaces
- The example `instructions`: none replaced.
- The rates' table, its writer, and `sp_rate`: replace the fixed one bench cycle per instruction.

## What it deletes
Every sentence that says one guest instruction is one bench cycle on each competitor, or that a period is about
160 000 instructions on each: in `sigbench.md` its picture, its section on the time base, and the reason of its
decision on the core's 160 MHz; and the comments of `qemu-bench-peripherals.c`, `BenchPeripherals.cs`, and
`sig_peripherals.h` on the instant.

## Changes after the design read
The design read's twelve findings (2026-12-23), none large, folded in: `sp_reset` keeps the rate; an oracle of its
own for the count, and the rate checked on Renode too; the competitor build for the 1 % check, since the gate's build
runs on no competitor; the table's test among the benchmark tests, where a change of the stored cycles runs it, with
the ELF's hash beside the cycles; the count in an example of its own, so that the timed runner keeps its key; which
entries go stale; the largest instant and a rate of 0; the command of `rates.py`; a key part only where a rate
applies; the mix's unequal events; the sentences and comments to replace; Renode's error in bench cycles. The read
found that every run of one clock period is one instruction, that the table's arithmetic holds, and that no kernel's
check fails at these rates.

## Decisions
The human's, 2026-12-23:
- `sigbench`'s events hold the same work on every simulator, as `irqbench`'s ticks do, and this milestone fixes it.
  Not a backlog line.
