# Benchmarks

Crates: `sim-model-bench`, `sim-model-cortex-m`
Read first: [testing](testing.md#system-tests-the-engine-configurations-and-the-system), the benchmark list
[benchmarks.md](../planned/benchmarks.md)

The benchmarks measure the simulator's speed, with two tools that each answer one question. `./x bench` answers
what changed in sim between two commits: it counts host instructions under callgrind, the same numbers under any
machine load, and the gate's speed check runs the same measurement. `./x bench-reference` answers how sim compares
with QEMU, QEMU with `-icount`, Renode, and Unicorn as a user feels it: wall time, on a quiet machine. Both run the
same benchmark firmware, which also runs as the `bench` test class, where each benchmark checks its own result.

```text
 bench/firmware/ ──► tools/bench/build.py ─┬─► gate build ──┬─► test class bench ──► verdict, stored cycles
                                           │                └─► ./x bench ──► bench/numbers.toml
                                           │                     (callgrind)        │
                                           │                                        ▼
                                           │                              the gate's speed check
                                           └─► competitor build ──► ./x bench-reference
                                               (per platform layer)  (wall time) ──► bench/reference/reference.json
```

`bench/firmware/` holds the ports and platform layers that `tools/bench/build.py` builds into ELF files. The gate
build runs on sim's machines: the test class `bench` runs it, and so do `./x bench` and the speed check, which reads
`bench/numbers.toml`. The competitor build runs on every simulator in `./x bench-reference`, whose entries are in
`bench/reference/reference.json`.

## The benchmark firmware
- **The ports** (`coremark-port/`, `embench-port/`, and the ports of `membench` and `irqbench`) run each benchmark
  unmodified between two triggers: `BKPT #1` before the measured work and `BKPT #2` after it
  (`bench_start_trigger()`, `bench_stop_trigger()` in `common/bench.h`). The run ends in `BKPT #0` with `r0` the
  benchmark's verdict, 1 for a pass. Every simulator stops at the same three points.
- **No semihosting:** `bench_printf` writes into `bench_out` in SRAM with its length in `bench_out_len`; a debugger
  or a runner reads it after the end.
- **CoreMark:** the 2K validation run (`TOTAL_DATA_SIZE` 2000, seeds 0x3415, 0x3415, 0x66). Its own check is
  incomplete without a time base, so the verdict is its output: the lines of
  `bench/firmware/coremark-port/expected.txt` in order, and no other line that holds `ERROR`. The `crcfinal` of each
  iteration count comes from runs outside sim: a host build for the gate build's count, QEMU, Renode, and Unicorn
  agreeing for the competitor build's (`tools/bench/coremark-crcfinal.toml`).
- **Embench-IoT 1.0:** its 19 kernels; `verify_benchmark` sets `r0`. `CPU_MHZ` is a workload, never a score.
- **`membench` and `irqbench`** print their output in one format; the verdict is exactly the lines of their
  `expected.txt`. [benchmarks.md](../planned/benchmarks.md) lists their kernels.
- **The platform layers** (`targets/<target>/`): each target's `memory.ld`, and where a simulator needs one, a
  trigger handler (`trigger.c`). `common/startup.c` points every exception vector but `SVCall` at one handler that
  ends the run as a failure, and HardFault and DebugMonitor, where a `BKPT` goes without halting debug, at
  `Trigger_Handler`.
- **The two builds:** `tools/bench/build.py` builds with the pinned `arm-none-eabi-gcc`, CoreMark and Embench at
  the commits of `sources/manifest.toml`, into the tool cache under a key of `bench/firmware/`, the script, both
  commits, the compiler's version, and the build's target and sizes.
  - The gate build, on the CPU-only machine's layer, with CoreMark at 10 iterations, `CPU_MHZ` 1, `MEMBENCH_SCALE` 1.
  - The competitor build (`--bench TARGET`), per platform layer, with CoreMark at 3000 iterations, `CPU_MHZ` 600, and
    the larger scales of `membench`, plus `empty.elf`, whose two triggers are back to back, the cost of a window alone.
- **sim's machines:** `build.machine()` names the machine of each benchmark: the bench machine of
  `sim-model-bench` for `membench-registers`, which touches the bench peripherals, else the CPU-only machine.

## The benchmark tests
The test class `bench` runs the gate build on sim: `crates/sim-model-cortex-m/tests/benchmarks/` on the CPU-only
machine, `crates/sim-model-bench/tests/benchmarks/` on the bench machine, with one shared harness. It runs in the
release profile, outside coverage and `./x check`; `./x gate` builds the ELF files and passes their directory in
`SIM_BENCH`. Each test runs its ELF to `BKPT #1`, `BKPT #2`, and `BKPT #0`, resuming past each trigger as a debugger
does, within twice the benchmark's cycles, and checks the verdict as the preceding section says. The cycles at the
three stops must equal the stored ones (`cycles.rs`), which are the cost table's oracle for the benchmarks: they were
the same on the translator and on the interpreter it replaced.

## The stop protocol
Every simulator's run speaks one protocol with `tools/bench/core.py`, through two FIFOs in its working directory.
At each stop the simulator's side writes one byte to `stop`: `1` or `2` at the triggers, `0` at the end, `f` at any
other stop. Then it waits for one byte on `go`. At `0` and `f` it has written the output buffer to `out.bin` and
`r0` to `r0.bin`. The run passes when its stops are `1`, `2`, `0` and its verdict holds (`verdict()` in
`tools/bench/common.py`).

| Simulator | How it stops at a `BKPT` |
|---|---|
| sim | the runner (`examples/shared/bench.rs` of `sim-model-bench`) runs with halting debug on, so `BKPT` halts the core; it resumes past `#1` and `#2` with `CortexM::resume`, and prints the guest cycles between the triggers |
| QEMU (`mps2-an505`) | without halting debug a `BKPT` escalates to HardFault; QEMU's `Trigger_Handler` speaks the protocol through semihosting files, moves the stacked `pc` past the `BKPT`, and returns; QEMU runs without a debugger |
| QEMU with `-icount` | QEMU's command with `-icount shift=0,align=off,sleep=off`: guest time is the instructions executed |
| Renode (STM32L552) | `BKPT` is DebugMonitor; `Trigger_Handler` sits alone on the last 4 KB page of the flash, where the one breakpoint of `gdb` reads the stacked `BKPT` and speaks the protocol; Renode runs with `SetGlobalAdvanceImmediately true`, in network isolation |
| Unicorn | the runner `tools/bench/unicorn/run.c` hooks every exception and speaks the protocol at a `BKPT` |

The guest time of a window is sim's cycles between the triggers at 160 MHz, for every simulator, so the tools compare
each one on the same work.

## `./x bench`
`./x bench [REF] [--write]` builds the runner of each machine in the release profile (the examples `profile` and
`bench-machine-profile` of `sim-model-bench`, named by `[workspace.metadata.gate.speed]` in `Cargo.toml`), and runs
every benchmark of the gate build under callgrind with `--smc-check=all`, in parallel, with an empty environment.
The runner's function `window`, never inlined, runs from `BKPT #1` to `BKPT #2`, and callgrind's `--toggle-collect`
counts it alone. The runner writes the block map of the window's blocks.

- **The numbers** of a benchmark: the window's host instructions at the block map's addresses are the generated
  code's, `generated`; every other one, the engine's stubs included, is Rust's, `rust`. Their sum is the window. The
  whole run doesn't count: its counts move with the path and the environment, the window's don't.
- **The checks:** a window that callgrind didn't see, an empty window, a map without blocks, or a window without
  generated code fails the command; the run's verdict must pass as in the reference runs.
- **The file** `bench/numbers.toml` (`--write`): format 2, the tools (`rustc`, the C library, valgrind), each ELF's
  hash of its loaded segments, and the numbers per benchmark. The hash leaves out the debug sections, whose strings
  name the worktree.
- **The comparison:** with the file committed at `REF`, else the tree's, over the benchmarks both hold. Another format,
  a missing key, other tools, or another ELF of a common benchmark make it "not comparable": one line, no number.
- **The host:** under valgrind the measured program sees valgrind's synthetic CPU, not the host's. Every host with
  the CPU flags `tools()` requires (`HOST_FLAGS` in `tools/bench/bench.py`) gets the same CPU and the same counts,
  whatever its model.

### Approximate real-time factor
Beside the numbers, and never in the file, `./x bench` prints a real-time factor per benchmark, marked `~`, and
their median, minimum, and maximum. It scales sim's last measured factor of `./x bench-reference` by the window's
instructions:

```text
factor ~ measured factor * window's instructions then / window's instructions of the tree
```

The measured factor is the window's guest cycles at 160 MHz over sim's time in the reference entry; the entry
holds the window's instructions of the gate build at that measurement. A benchmark without such an entry prints
`-`. No verdict uses the factor.

## The gate's speed check
`tools/gate/speed.py` measures the tree as `./x bench` does and judges `bench/numbers.toml`:

- It fails where the file isn't current: other tools, another ELF, a benchmark in only one of the file and the
  measurement, or a number more than 0.1 % off the measured. The fix is `./x bench --write`.
- Its line reports, and never fails on, the benchmarks whose window rises more than 2 % over `main`'s committed file,
  over the parent's where HEAD is `main`'s own commit; the worst with its percent, all of them in the log. Where
  nothing is comparable (no local `main`, no file there, other tools or ELF files), the line says why.
- The line ends with the approximate real-time factors. The table goes to the log, and as Markdown to
  `target/gate-speed.md` for the job summary.

## `./x bench-reference`
`./x bench-reference` measures wall time outside the container, each simulator alone on its own cores, and keeps one
entry per simulator and benchmark in `bench/reference/reference.json`. Unicorn has no exception model and runs no
`irqbench` benchmark. `./x` lists the options.

### Entries and keys
An entry holds its key, its date, its accepted run with what the gates saw, and for sim the guest cycles and the
window's instructions of `./x bench`. Its key holds:
- the machine (`machine_key()`), with the CPU model, microcode, kernel release and command line, `amd_pstate`,
  each pinned CPU's `energy_performance_preference`, boost, `smt/control`, the platform profile, the mains
  supplies, and the pinned processors;
- the sha256 of the measuring module, `tools/bench/core.py`, and of the simulator's adapter (`tools/bench/sims/`);
- what the adapter names: binaries, libraries, versions, and harness inputs;
- the hash of the ELF's loaded segments, and the number of runs, 1.

The command runs the entries that are missing or whose key differs (`--force`: every selected one), benchmark by
benchmark, sim first, and prints first what runs and why. A stale entry it doesn't run keeps its ratio and shows
why it's stale.

### Runs under gates
The command tries each combination of benchmark and simulator until the gates accept one run:

```text
 combination ──► pre-check ──► run to its end ──► check ──► accepted: written at once
      ▲             │           (Monitor records)   │ a gate
      │             │                               │ exceeded
      │             ▼                               ▼
      └──────── failed attempt ◄────────────────────┘     the overall timeout ──► not accepted, named
          (every attempt a line of the attempts log)
```

- **The run's cores:** each adapter declares the physical cores of its simulator's busy threads (`CORES`), 2 for
  Renode and 1 for the others. A run gets that many cores, one hardware thread each, those that the preferred-core
  ranking of `amd_pstate` puts highest, core 0 only if needed; without the ranking files, the highest-numbered. The
  run's siblings are those cores' other threads.
- **The monitor** (`Monitor`) samples every 100 ms on a CPU outside the cores of any run. It records what each gate
  sees and stops no run; `check()` judges the record after the run, so a refused run has its window time too.
- **The gates:**
  - the run's siblings: their mean busy share over the window, at most 20 % of one CPU;
  - the other threads, neither the run's processors nor their siblings: the highest busy share of a 1 s window, less
    the monitor's own, at most 15 % of them;
  - mains power: a sample off a supply of the type Mains refuses the run; a machine without one passes;
  - the platform profile: a sample of another profile than `performance` refuses the run.
- **The pre-check** before each attempt waits, with no limit of its own, until every 1 s window of the last 5 s is
  on mains power and within the load gates, and the temperature is under 90 °C.
- **The platform profile:** the command holds `performance` from after the builds to its end, through
  power-profiles-daemon's D-Bus `HoldProfile` (unprivileged; the client is the pinned `jeepney`). An attempt whose
  profile reads another takes the hold again and fails as a gate if it doesn't read `performance` within 5 s. At its
  end the command sets the profile it found again where the daemon left `performance` with no hold. Without the
  daemon, the profile must already read `performance`; a machine without a profile passes.
- **The window's time** runs from the go at stop `1` to the stop `2`, with no pause before it. The peak memory is
  the simulator process's VmHWM, read while it waits at stop `2`.
- **Attempts:** the command tries again only after a gate's refusal; any other failure (a wrong verdict, no guest
  cycles, a crash, no debugger banner) ends its combination at once. The command writes an accepted run at once, so a
  stopped command loses none. Every attempt appends a JSON line to `target/bench-reference/attempts.jsonl`, with its
  verdict, window time, and record, and a line on the console.
- **The overall timeout** (`--timeout`, 60 minutes by default) alone ends the attempts; it kills a run in progress.
  The command then names each combination not accepted with its last reason and its attempts, and exits 1.

### The output
Per benchmark and simulator: the ratio, that simulator's time over sim's; the time; the real-time factor, sim's
guest time over that time; the peak memory; and the date. The command states its precision: an accepted run is
within about 7.5 % of a quiet run's time in nine of ten cases and about 11 % at most, so the ratios say which
simulator is faster and by how much, not a difference of 3 %.

- `--check` runs each accepted combination once more under the same gates and flags a time more than 8 % off; it
  records nothing.
- `--against FILE|REF` prints sim's time per benchmark beside another reference file's, and runs nothing.
- `--sim-runner FILE --out FILE` measures sim alone with another tree's runner on the CPU-only benchmarks, into
  that file, without instruction counts; each ELF must equal that of sim's entry in the reference file.

## Limits
- The approximate real-time factor assumes time proportional to instructions per benchmark. Across a large change of
  the translator it misleads: in one, instructions grew 14.5 times and time 23 times. It also keeps the old guest
  cycles after a change of the timing model, until `./x bench-reference` measures sim again.
- A host whose processor reports the `avx` flag while its `xsave` state lacks the vector registers, as some
  hypervisors do, gets another synthetic CPU from valgrind; its counts differ, and the speed check fails with
  `write it anew`.
- QEMU without `-icount` and Renode keep their own notion of time; the real-time factor divides sim's guest time by
  their wall time, so it compares speed on the same work.
- Recent heavy load slows a run by 1 to 4 % that no gate sees.
- The reference measures one machine: its numbers hold for the machine of their key.

## Decisions
The human decided each of these but the ones marked as the lead's.
- `./x bench` counts instructions under callgrind; wall time is `./x bench-reference`'s alone. Why: the same numbers
  under any load, so the gate and every machine can check them.
- `./x bench` counts the generated code and Rust, without a cycle estimate. Why: the estimate's failed store
  forwarding count was 0 on every benchmark, so it was a constant times the generated code, blind to Rust, and 18.1
  points off the wall time in the mean.
- The speed check fails only a stale file and reports rises. Why: the committed numbers are the record, and the human
  approves their rises with the merge.
- No verdict uses the approximate real-time factor. Why: it's an estimate between measurements.
- One accepted run per combination, under gates, instead of repeated runs. Why: on a busy machine, repeated runs
  measured the load (FAILED_APPROACHES.md, "Wall clock on a loaded host").
- No gate stops a run. Why: a refused run then has its window time, which the attempts log keeps to judge a limit
  from data.
- The load gates and their limits come from a controlled experiment of 99 runs per workload, quiet, loaded, from
  cool, warm, and hot starts, under each profile (`specs/planned/vectors-and-speed/data/gates-2026-12-11/` at
  `983c36404`). Why the siblings' mean share: the slowdown follows it, about 0.3 to 0.4 % a point, while 1 s peaks of
  10 to 15 % cost nothing. Why 15 % for the other threads: two loaded other cores reached 17.6 to 18.9 % and cost 2.5
  to 12 %; under 20 %, accepted runs were up to 19 % slower.
- No clock gate, and no temperature refuses a run. Why: a run's time follows its mean clock, and a lower clock is
  the chip's own heat, which every run over about 1.5 s reaches; a clock gate refused runs needlessly.
- Mains power. Why: on battery a run has another energy preference and clock policy, which the key shows only
  afterward.
- The profile `performance`, held once for the whole command. Why: the profile sets the energy preference and the
  clock policy; the pre-check's temperature limit keeps a held profile from running a waiting chip hot.
- Cores by busy threads, the highest-ranked. Why: on one core's two threads, Renode took 41 to 58 % longer; sim and
  QEMU on one CPU instead of two took 0.5 % and 0.1 % longer, within their spread.
- Address randomization stays on. Why: turning it off made no measurable difference.
- No pause before the window. Why: its cause, sim's stale branch targets slowing the host's branch predictor, ended
  when an unchained exit's patch site became a no-op instruction; 0 slow runs in 50.
- QEMU runs without a debugger. Why: a GDB breakpoint makes QEMU run every instruction of its page one at a time,
  which stretched windows 3.7 to 22 times. Renode's handler sits alone on its page for the same reason.
- `qemu-icount` is QEMU's adapter with the previous implementation's `-icount` arguments, keyed by QEMU's adapter
  too.
- The competitor build's sizes. Why: the shortest window on QEMU lasts about 0.54 s, so an empty window's round trip
  stays under 1 % of a window (0.7 % at worst when measured).
- An ELF's hash covers its loaded segments only. Why: the debug strings name the worktree.
- The stored benchmark cycles are the cost oracle (the lead). Why: the simulator has no interpreter left
  to agree with them.
