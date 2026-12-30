# Benchmarks

Crates: `sim-model-bench`, `sim-model-cortex-m`
Read first: [testing](testing.md#system-tests-the-engine-configurations-and-the-system), the benchmark list
[benchmarks.md](../planned/benchmarks.md), [`sigbench`'s bench blocks](sigbench.md)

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
- **The ports** (`coremark-port/`, `embench-port/`, and the ports of `membench`, `irqbench`, and `fpbench`) run each
  benchmark unmodified between two triggers: `BKPT #1` before the measured work and `BKPT #2` after it
  (`bench_start_trigger()`, `bench_stop_trigger()` in `common/bench.h`). The run ends in `BKPT #0` with `r0` the
  benchmark's verdict, 1 for a pass. Every simulator stops at the same three points.
- **No semihosting:** `bench_printf` writes into `bench_out` in SRAM with its length in `bench_out_len`; a debugger
  or a runner reads it after the end.
- **CoreMark:** the 2K validation run (`TOTAL_DATA_SIZE` 2000, seeds 0x3415, 0x3415, 0x66). Its own check is
  incomplete without a time base, so the verdict is its output: the lines of
  `bench/firmware/coremark-port/expected.txt` in order, and no other line that holds `ERROR`. The `crcfinal` of each
  iteration count comes from runs outside sim: a host build for the gate build's count, QEMU, Renode, and Unicorn
  agreeing for the competitor build's (`tools/bench/coremark-crcfinal.toml`).
- **Embench-IoT 1.0:** its 19 kernels; `verify_benchmark` sets `r0`, and the port prints `verify_benchmark: %d`, so a
  correct run prints `verify_benchmark: 1`, the line `bench/firmware/embench-port/expected.txt` holds per kernel.
  `CPU_MHZ` is a workload, never a score.
- **`membench`, `irqbench`, `sigbench`, and `fpbench`** print their output in one format; the verdict is exactly the
  lines of their `expected.txt`. [membench.h](../../bench/firmware/membench/membench.h) lists `membench`'s kernels,
  [irqbench.h](../../bench/firmware/irqbench/irqbench.h) `irqbench`'s,
  [fpbench.h](../../bench/firmware/fpbench/fpbench.h) `fpbench`'s,
  [bench/firmware/sigbench/README.md](../../bench/firmware/sigbench/README.md) `sigbench`'s, and
  [sigbench.md](sigbench.md) its bench blocks.
- **The expected file** of a benchmark other than CoreMark is that of the build list it belongs to
  (`common.expected_file`), Embench's, `irqbench`'s, `sigbench`'s, `fpbench`'s, else `membench`'s.
- **The platform layers** (`targets/<target>/`): each target's `memory.ld`, and where a simulator needs one, a
  trigger handler (`trigger.c`). `common/startup.c` points HardFault and DebugMonitor, where a `BKPT` goes without
  halting debug, at `Trigger_Handler`, and every other exception vector at one handler that ends the run as a failure.
  The entries of `SVCall`, `PendSV`, and `SysTick` are weak aliases of that handler, `SVC_Handler`, `PendSV_Handler`,
  and `SysTick_Handler`, which a kernel of `irqbench`, or `fpbench`'s switch kernel, replaces with its own. For
  `fpbench`'s ELF files alone, and on every target but Unicorn, it first turns the FPU on.
- **The two builds:** `tools/bench/build.py` builds with the pinned `arm-none-eabi-gcc`, CoreMark and Embench at
  the commits of `sources/manifest.toml`, into the tool cache under a key of `bench/firmware/`, the script, both
  commits, the compiler's version, and the build's target and sizes.
  - The gate build, on sim's layer `targets/sim/`, the bench machine's flash and SRAM, with CoreMark at 10
    iterations, `CPU_MHZ` 1, `MEMBENCH_SCALE` 1.
  - The competitor build (`--bench TARGET`), per platform layer of `BENCH_TARGETS`, with CoreMark at 3000 iterations,
    `CPU_MHZ` 600, and the larger scales of `membench`, `sigbench`, `irqbench`'s interrupt kernels, and `fpbench`'s
    kernels, each kernel of the last two with its own, plus `empty.elf`, whose two triggers are back to back, the cost
    of a window alone.
- **One bench machine:** every benchmark runs on `sim-model-bench`'s `BenchMachine`, in the benchmark tests, in
  `./x bench`, and in `./x bench-reference`: the memories of the CPU-only machine, the dummy windows of the
  STM32U585's peripherals, `membench`'s bench blocks from `0x4040_0000`, and `sigbench`'s from `0x4041_0000`. QEMU,
  QEMU with `-icount`, and Renode present one bench window over both, `0x4040_0000` to `0x4041_8FFF`, to every
  benchmark; Unicorn presents `membench`'s half alone, since no ELF it runs reaches `sigbench`'s. Flash and SRAM stay
  each board's: the platform layers place them, and no benchmark's output depends on them.

### `irqbench`'s interrupt kernels
Four kernels beside the three SVC kernels and their mix, each a benchmark of its own and a pattern of open firmware,
cited at its source in the kernel's file (`specs/planned/interrupts/irqbench-interrupts-report.md` at `f1260dc14` has
each file and line).

| Kernel | Pattern |
|---|---|
| `irqbench-pendsv-switch` | two threads on process stacks; a thread yields by a store of ICSR.PENDSVSET, and PendSV, at the lowest priority, saves r4 to r11 and the PSP, picks the other thread, and returns |
| `irqbench-systick-poll` | SysTick at 1 kHz; its handler adds 1 to a tick word in RAM, which a delay polls |
| `irqbench-systick-wfi` | SysTick at 100 kHz; the idle loop masks by PRIMASK, tests for work, sleeps by `WFI`, and unmasks, where the core takes the tick |
| `irqbench-systick-preempt` | SysTick at 100 kHz at a higher priority than PendSV, whose handler does deferred work that each tick preempts |

- **A call is whole:** it starts and ends in privileged Thread mode on the main stack, with PRIMASK 0, SysTick off,
  and no exception pending, so the triggers run as in every other ELF.
- **A call takes an exact count of ticks:** the handler of the call's last tick stops SysTick and clears its pending
  state. Why: plain QEMU's SysTick follows host time, so a tick lands anywhere.
- **What a kernel prints** are values that the counts fix: the threads' values after their switches, the ticks, the
  nested entries. Never SYST_CVR, how many polls or sleeps a tick took, or a value that depends on the platform. Its
  self-check computes the same values without the exception path, and that the call was whole. A tick lost or
  counted twice is beyond the poll and the wfi kernel's self-check; [the board's programs](board-programs.md) hold
  the count of SysTick's exceptions.
- **A tick holds the same work on every simulator.** sim counts a tick in cycles, a competitor in instructions, and
  sim's cost table charges a load 2 cycles and a taken branch 3. So the poll and the preempt kernel have reloads of
  their own per platform (`build.IRQBENCH_TICKS`, `build.SYSTICK_COUNTS`): a competitor's tick holds the
  instructions that sim executes in one, 91 415 and 1 143, counted on sim. The wfi kernel sleeps through its ticks,
  so its period fixes no work. QEMU with `-icount` counts 50 instructions per count of SysTick. Renode counts 100,
  and its period is its reload, not the reload plus 1; its tick of the preempt kernel, 11 counts, is 3.8 % short of
  sim's, where 12 would be 4.9 % long.
- **The lists:** `build.IRQBENCH_PENDSV` and `build.IRQBENCH_SYSTICK`, in `common.BENCHMARKS` behind `irqbench`'s.

### `fpbench`
Four hard-float kernels, each with an ELF file of its own and a pattern of open firmware, cited at its source in the
kernel's file ([the report](../planned/floating-point/fpbench-report.md) has each file and line, and the FP instructions
each kernel runs).

| Kernel | Pattern |
|---|---|
| `fpbench-filter` | cascades of second-order filter stages (`biquad`), transposed direct form II, over blocks of samples |
| `fpbench-control` | steps of a motor's current control: the ADC's counts to currents, Clarke, Park, two PID controllers with limits, inverse Park, and the voltages to a timer's compare values |
| `fpbench-matrix` | matrix products, then the normalization of a vector by a square root and divisions |
| `fpbench-switch` | two threads with live values in S0 to S31 that yield through PendSV, whose handler tests FType and saves S16 to S31 beside R4 to R11 and LR |

- **The flags:** `build.FP_CFLAGS`, the other ELF files' `CFLAGS` with `-mfpu=fpv5-sp-d16 -mfloat-abi=hard` in place of
  soft float, and `-ffp-contract=off -fno-math-errno`.
- **The fused sums are explicit** (`FP_FMA`), those that the pinned GCC fuses by default in the pattern's own code. Why:
  what GCC fuses depends on the code's shape, so a self-check written another way would round otherwise, and the mix of
  instructions must be that of firmware. Two uses are the kernels' own code, in no pattern: the control kernel's
  conversions to the timer's compare values, and the switch kernel's `steps()`, which mirrors the `VFMA` instructions of
  its threads. GCC emits no `VMLA` or `VMLS` here, so no kernel measures them.
- **Values are normal or zero:** no NaN, infinity, or subnormal reaches an operation or leaves one, and FPSCR keeps its
  reset modes.
- **What a kernel prints** is a checksum of its results' bits, never of FPSCR, EXC_RETURN, or a frame. Its self-check
  computes the same results on a plain path.
- **The switch kernel's second thread** starts without an EXC_RETURN of its own: the handler gives it the LR of the
  call's first entry with FType 1. Why: a constant names a security state, and QEMU's AN505 runs Secure where Renode's
  L552 has no Security Extension.
- **Who runs them:** sim, QEMU, QEMU with `-icount`, and Renode run all four; Unicorn runs all but the switch kernel,
  as it takes no exception.
- **The list:** `build.FPBENCH`, in `common.BENCHMARKS` behind `sigbench`'s. sim computes the arithmetic in soft float,
  whose share of a window [the report on sim](../planned/floating-point/fp-benchmarks-report.md) gives.

## The benchmark tests
The test class `bench` runs the gate build on the bench machine: `crates/sim-model-bench/tests/benchmarks/`, the test
target `benchmarks`. It runs in the release profile, outside coverage and `./x check`; `./x gate` builds the ELF
files and passes their directory in `SIM_BENCH`. Every benchmark is an entry of one list, checked by one pattern
(`pattern.rs`), so adding a benchmark is its entry in `build.py`'s list, its lines, its stored cycles, and
`./x bench --write`, with no test code. Beside the pattern, the same binary holds the tests of a mechanism on test
firmware: code in RAM (`code_in_ram.rs`, `flushes.rs`, `wipes.rs`), the core at 48 MHz and 120 MHz (`clocks.rs`),
and the fast path's map on a chip of its own (`u585p.rs`).

```text
 build.py's lists ──► ./x bench ──► bench/numbers.toml [elfs]: the list
        │                                        │
        ▼                                        ▼
 the gate's ELFs ──► benchmarks (sim-model-bench) ──► per entry, on BenchMachine:
                       cycles.rs, expected.txt files     whole on, whole off, sliced on and off
```

### The list
The list is `bench/numbers.toml`'s `[elfs]`, which the speed check holds current: `common.BENCHMARKS` in its order.
`list.rs` includes the file and reads it with a reader of the line format `./x bench` writes: the line `[elfs]`, then
one line `"<name>" = "<sha256>"` per benchmark, up to the next blank line; a file without `[elfs]`, an empty list,
or a line in another format fails the test, the line named. Each entry has its stored cycles in `cycles.rs` and its
expected lines in the file of its build list, chosen by the word its name starts with (`embench-`, `membench-`,
`irqbench-`, `sigbench-`, `fpbench-`; `coremark` is CoreMark's file), the rule `common.expected_file` follows by
list membership; `tools/bench/test_expected.py` checks that each list's names carry their word alone. A name of the
list without stored cycles fails, and so does a stored name not in the list.

### The checks
Per entry, on the bench machine, each run within twice its stored end:
1. **Whole, the fast path on:** `r0` 1, the verdict, and the cycles at `BKPT #1`, `#2`, and `#0` equal to the stored
   ones.
2. **Whole, the fast path off** (`without_fast_path`): the same.
3. **Sliced, on:** split at every 10 000 cycles and at seeded deadlines, each equal to check 1's run in its output,
   the core's state, the chip, and its cycles.
4. **Sliced, off:** the same two splits, each equal to check 1's run.

Each check is one test that runs the whole list and fails with every failing entry's first divergence, a line each.
The four share one pool of `available_parallelism` threads, so the test harness running them at once runs one pool's
worth of benchmarks, not four. Each run resumes past `BKPT #1` and `#2` as a debugger does. The stored cycles are the
cost table's oracle for the benchmarks; CoreMark's and Embench's were the same on the translator and on the
interpreter it replaced; the other benchmarks' are a baseline whose oracle is their expected lines. `sigbench`'s whole
runs also compare each kernel's events with its events per call (`events.rs`), and one more test holds
`bench/sigbench-rates.toml`, the rates of `sigbench`'s bench clock on the competitors, to the list's hashes and the
stored cycles (`rates.rs`).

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
each one on the same work. A `sigbench` window ends at events of its bench blocks, not after a fixed count of
instructions, so on the competitors its bench clock advances by sim's cycles per instruction
([sigbench.md](sigbench.md#the-time-base)).

## `./x bench`
`./x bench [REF] [--write]` builds the runner of the bench machine in the release profile (the example `profile` of
`sim-model-bench`, named by the one table `[workspace.metadata.gate.speed]` in `Cargo.toml`), and runs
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
entry per simulator and benchmark in `bench/reference/reference.json`. sim's runner is the example `bench` of
`sim-model-bench`, on the bench machine. Unicorn has no exception model, so it runs neither an `irqbench` benchmark
nor `fpbench-switch`. `irqbench`'s SysTick kernels run on sim, QEMU with `-icount`, and Renode alone, since plain
QEMU's ticks are host time; `sigbench` runs on sim, QEMU with `-icount`, and Renode alone, since plain QEMU and
Unicorn have no instant for its bench blocks (`reference.simulators_of`, [sigbench.md](sigbench.md#the-time-base)).
Before any run, the command checks once that one call of `sigbench`'s K1 on plain QEMU stops at its first access to
`sigbench`'s window (`reference.sig_guard`). `./x` lists the options.

### Entries and keys
An entry holds its key, its date, its accepted run with what the gates saw, and for sim the guest cycles and the
window's instructions of `./x bench`. Its key holds:
- the machine (`machine_key()`), with the CPU model, microcode, kernel release and command line, `amd_pstate`,
  each pinned CPU's `energy_performance_preference`, boost, `smt/control`, the platform profile, the mains
  supplies, and the pinned processors;
- the sha256 of the measuring module, `tools/bench/core.py`, and of the simulator's adapter (`tools/bench/sims/`);
- what the adapter names: binaries, libraries, versions, and harness inputs;
- the hash of the ELF's loaded segments, and the number of runs, 1;
- for a `sigbench` ELF on QEMU with `-icount` and on Renode, the rate of its bench clock
  ([sigbench.md](sigbench.md#the-time-base)).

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
- `--sim-runner FILE --out FILE` measures sim alone with another tree's runner on every benchmark whose ELF
  equals that of sim's entry in the reference file, into that file, without instruction counts. The runner must run
  the bench machine: a runner of a tree that runs the CPU-only machine fails `membench-registers`' run at its first
  access to a bench block.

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
- One bench machine for every benchmark, in sim and on the competitors. Why: a benchmark on a machine of its own
  hides what a change costs the others, which the speed check shows on a shared one; the bench machine's real route
  over many windows is a cost the CPU-only machine hid.
- The CPU-only machine stays, for unit tests only: the chip of the core's and the loader's unit tests and the bench
  machine's memories; no benchmark, runner, speed table, or benchmark test names it. Why: on the bench machine, whose
  models end runs and deliver signals, a unit test of exception entry or of the loader would depend on the bench
  models' state.
- The list is `bench/numbers.toml`'s `[elfs]`, read by a reader of its own. Why: it's `common.BENCHMARKS` in order,
  held current by the speed check in the same gate run; a list file of the build would change a tool, and a Rust list
  would be a second list to check against the first. The workspace has no crate for the file's format, and the
  format is the project's own.
- One rule picks a benchmark's expected file, its build list, in Python by membership and in Rust by the list's word,
  with a tool test that keeps the two one rule; Embench has expected lines of its own. Why: every benchmark but
  CoreMark has exact lines, so a benchmark with no lines fails in both.
- One test per check, each over the whole list, on one pool. Why: no new dependency; a test per entry needs
  `libtest-mimic`, and `cargo test` can't filter by benchmark either way.
- The gate's platform layer is `targets/sim/`. Why: it holds the bench machine's memories, and no benchmark runs on
  the CPU-only machine.
- Unicorn's bench window is `membench`'s half alone. Why: no ELF Unicorn runs reaches `0x4041_0000`, and a test of the
  mapping would run a competitor in the tool tests.
- A tick of `irqbench`'s SysTick kernels holds the same work on every simulator, the instructions that sim executes
  in one. Not every simulator's tick in its own units: sim's wall time on the poll kernel would then be of about 0.6
  times the competitors' work. Why: a window is the same work on every simulator, as for every other benchmark.
- Plain QEMU runs the three SysTick kernels for their lines alone and isn't compared on them in wall time. Why: its
  ticks are host time.
- No benchmark takes an interrupt from a line yet. Why: it needs an interrupt output of the competitors' bench
  device ([planned](../planned/interrupts.md#deferred)).
- `sigbench` runs in `./x bench` and in the benchmark tests on sim, and in `./x bench-reference` on sim, QEMU with
  `-icount`, and Renode. Why: its bench blocks take their instants from the guest's time
  ([sigbench.md](sigbench.md#decisions)).
