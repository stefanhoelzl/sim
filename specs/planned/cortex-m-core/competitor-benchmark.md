# Feature 5: the competitor benchmark

Status: built (R66; both reads' findings folded in by the lead). Milestone: [cortex-m-core](README.md).
Builds on [feature 4](benchmarks.md). Everything here is tooling and crate interface; no public API; deletes
nothing.

## Goal
`./x bench` runs the compute benchmarks of feature 4 on QEMU 11.1.2, Renode 1.17.0, Unicorn 2.1.3, and our core,
and reports for each simulator and benchmark the two metrics every later workload reuses (the human, R66): host
instructions (user space, all threads) and the real-time factor (guest time over wall time), both only between the
benchmark's triggers, one run per benchmark and simulator per round, 3 rounds in rotating order, the median and its
spread. Done when the table, every run's self-check passed, is in the milestone file. Takes A-vectors-bench-rewrite.
Not in the gate (B-Q2: wall clock on request).

## First: a spike
No code has built this trigger mechanism (process, a feature's step 2), so the author first runs one benchmark on
each simulator with the triggers and measures: the round trip of an empty window (two triggers back to back), each
simulator's run with and without the debugger attached, and the window's length. The target: the round trip under
1 % of a window. The windows are set by a bench build of the benchmarks with a larger `CPU_MHZ` than feature 4's (a
build option of `tools/bench/build.py`), so the shortest window on the fastest simulator lasts at least 0.5 s. A
missed target goes to the lead before the rest is built. Measured (2026-11-25): an empty window costs 17 to 34 µs on
our core, 35 to 42 µs on Unicorn, 0.11 to 0.16 ms on QEMU with the semihosting handler, 8 to 12 ms on Renode with its
handler's breakpoint; `CPU_MHZ` 600 and CoreMark at 3 000 iterations give QEMU's shortest window about 0.54 s, the
worst round trip 0.7 % of a window. CoreMark's crcfinal for that build comes from QEMU, Renode, and Unicorn
agreeing, recorded with that evidence in `tools/bench/`.

## The triggers
Feature 4's ports run `BKPT #1` and `BKPT #2` at the benchmark's triggers and `BKPT #0` at its end. Each simulator
stops there by its own means:
- **our core:** halting debug (feature 3), and the runner `crates/sim-model-cortex-m/examples/bench.rs` resumes past
  each `BKPT` with `CortexM::resume`;
- **QEMU** (`mps2-an505`): a GDB breakpoint makes QEMU run every instruction of its 1 KiB page one at a time, which
  stretched the windows 3.7 to 22 times in the spike; so its platform layer routes HardFault and DebugMonitor to a
  trigger handler that moves the stacked pc past the `BKPT`, returns, and signals the harness through semihosting
  (no GDB);
- **Renode** (the STM32L552 platform of `13e771fc7:legacy/bench/renode/stm32l552-bench.repl`, `SetGlobalAdvanceImmediately
  true` so it never waits for real time) takes `BKPT` as DebugMonitor; its handler sits alone on its own page, and
  the pinned `arm-none-eabi-gdb` breaks only there;
- **Unicorn:** a thin C runner, `tools/bench/unicorn/run.c`, built by `./x tools` against the library it already
  builds (outside the root workspace, so the gate doesn't depend on it), with a hook on the `BKPT` exception.

At `BKPT #1` the counters are enabled through `perf stat -D -1 --control fifo:ctl,ack` and the guest continues only
after the ack; at `BKPT #2` they are disabled the same way. The wall time is taken at the two acks on every
simulator. The guest time of a benchmark is the cycles between our core's two trigger stops at 160 MHz.

## The pieces
- The platform layers: each target's `memory.ld` and startup (`qemu-an505`, `renode-l552`, `unicorn`), taken back
  from `13e771fc7:legacy/bench/firmware/targets/`, and the trigger handler of QEMU and Renode: a few dozen guest cycles at each
  trigger, their share of a window measured and reported; no other platform code runs inside the window.
- `tools/bench/bench.py` (thin, from legacy's `bench.py`): the rounds, the stops, the self-checks (the output buffer
  read through GDB, Unicorn's runner, or our runner, against feature 4's expected CoreMark lines, kept in one file
  both read), the medians, the table. The runs are pinned to physical cores with `taskset`, and the host's pressure
  (PSI) is checked before each round, as legacy did (`legacy/tools/bench/README.md` "Method"); a loaded host fails
  the command (FAILED_APPROACHES.md:427).
- `perf`: the host's (`linux-tools`), found by `./x bench`, its version recorded with every result; a missing perf
  fails with its install hint. Renode 1.17.0 portable (MIT, .NET bundled) is pinned in `env/versions.toml` and
  installed by `./x tools`.
- The tool test, against a fake simulator so it takes seconds: a failed self-check, counters never enabled, the
  triggers out of order or repeated, and `BKPT #0` before `BKPT #2` each fail the run (silent false passes
  otherwise, tooling-guidelines.md).

## Tests that decide "done"
The spike's measurements in the milestone file and its target met; the tool test; `./x bench` on all four
simulators, every self-check passed, and the table with both metrics, the medians' spread, the host's CPU, perf's
version, and each simulator's version, in the milestone file.

## Risks
- QEMU's host instructions depend on code placement: the same crc32 work cost 4.75 G or 6.81 G after a 20-byte shift
  (spike); the table states it.
- QEMU without `-icount` and Renode keep their own notion of time; the real-time factor divides our guest time by
  their wall time, so it compares speed on the same work.

## Mechanisms
New: the trigger stops through each simulator's debugger, the counter control, the runners. Taken back from legacy:
the platform layers, the Renode platform, the harness's method.
