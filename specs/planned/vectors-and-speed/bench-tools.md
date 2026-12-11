# Feature 15: one deterministic bench, and wall time against the competitors

Status: agreed by the human (2026-12-01); the design read's 21 findings folded in, its human questions answered
(below). Milestone: [vectors-and-speed](README.md). On feature 14. Evidence:
[spikes/bench-estimate.md](spikes/bench-estimate.md), [spikes/duet-bench](spikes/duet-bench/README.md),
[spikes/duet-bench/estimators.py](spikes/duet-bench/estimators.py).

The sections from the goal on are the record of the feature; [Changed after the feature](#changed-after-the-feature)
says what the tools do instead.

## Goal
Each tool answers one question. `./x bench`: what changed in our simulator, between commits, milestones, and spikes; the
same numbers under any machine load. The gate runs the same measurement. `./x bench-reference`: how we compare with
QEMU, QEMU with `-icount`, Renode, and Unicorn as a user feels it, in wall time on a quiet machine. Done when the
three do that, perf is used by `./x perf` alone, and `./x gate` passes.

## `./x bench [REF] [--write]`
- **Measures** the tree under callgrind (`--smc-check=all`), the gate's 20 ELFs in parallel in the gate's polite scope
  (x's `bench_code` at normal priority is for wall time alone): per benchmark, in the window, host instructions of the
  generated code (the arena's blocks; the stubs count as Rust) and of Rust; the failed store forwardings of the
  generated code, by the spike's path count (paths.py, objdump's disassembly, the runner `examples/profile`, whose
  self-check is the bench runner's: out.bin, r0.bin, the same `verdict()`), and the estimate of the window's generated
  code, 0.259 cycles an instruction and 11 a failed forwarding. The whole run's counts are dropped: they move with path
  and environment (0.003 % measured), the window's don't.
- **The path count can't be silently dead:** the block map names the pinned registers (r14, r15, from the engine's
  constants; an unknown layout fails), the file also holds the state loads and stores counted per benchmark, and a
  zero fails; an empty window, a missing `window` symbol, or an executed address it can't decode fail loudly.
- **`--write`** writes `bench/numbers.toml`: the numbers; compiler, C library, valgrind, objdump, the ELFs'
  hashes of the loaded segments, a format number, 0.259 and 11. **`REF`** compares with that commit's file (`git
  show`), else the tree's; no file, unknown format, a missing key, or another tool or ELF: "not comparable",
  one line, no number. It prints what the estimate can't see: 1 to 3 % on one benchmark, caches, branch prediction,
  Rust's and the guest's own forwardings.

## The gate
In place of the perf speed check: the file must be current, each number within 0.1 % of the measured (forwardings below
1 000: equal), else "write it anew"; another tool than the file's fails too. The summary's speed line reports, and
never fails on, the benchmarks whose estimate or window instructions rise more than 2 % over `main`'s committed file
(where HEAD is `main`'s own commit, over the parent's): how many, the worst with its percent, all in the log; not
comparable (no file on `main`, another tool or ELF, no local `main`) is said with its reason. The committed numbers
are the record; the human approves the rises with the merge (the human, 2026-12-01).

## `./x bench-reference [--all] [--simulator S,...] [--benchmark B,...]`
**The simulators:** sim, `qemu`, `qemu-icount`, `renode`, `unicorn`. `qemu-icount` is `qemu`'s command with
`-icount shift=0,align=off,sleep=off` (the previous implementation's arguments): guest time is the instructions
executed. Its adapter imports `qemu`'s; its key holds that file's hash and the arguments (the human, 2026-12-01).

**The ratio** of each simulator's best time to ours, in wall time, on a quiet machine, one after another, each
simulator alone, pinned to the same two physical cores (as today). The best of 3 runs (the window's time between the
triggers), our simulator run 6 times, interleaved: the ratio uses our runs 1, 3, and 5, the check our best of runs
2, 4, and 6 against it (A/A, limit 8 %, a constant): over it, the ratio is shown with a "?". Beside it, as
information: real-time factor at 160 MHz and peak memory (VmHWM of the root process, read while it waits at the
stop trigger, with the window's translations and marks; gone or 0 fails). No start time (11 to 52 % spread in the spike). No load, sibling, or clock check
refuses a run; load1, the siblings' and other CPUs' busy share, the temperature, and the clock are recorded.
- **Only what is missing or stale runs.** An entry's key: the simulator's `key_parts` and binary (Renode's tree, GDB, as
  today), the benchmark's ELF (hash of the loaded segments, since `-g` strings name the worktree), the measuring
  module's and the adapter's hash, `core.machine_key` whole as today (EPP, amd_pstate, platform profile, SMT, kernel
  command line included), and the number of runs. The measuring code is a module of its own, which `./x bench` doesn't
  use. Our own entry has a key with the runner's hash, and stores its guest cycles. It prints first what runs and why.
- `--all` runs everything; `--simulator` and `--benchmark` restrict the stale set (with `--all`, force the named); names
  are checked; a stale entry not run shows its ratio with "stale: <part>". Where only ours is stale, the table says that
  the rivals are from an older date.
- **Precision stated in the output:** about 5 to 10 % (3 runs against 3 of the same session moved best/best by 2.0 %
  in the mean, 3.8 % in nine of ten cases, 28.9 % at worst; a cached rival against a new time of ours differed by 4.0 %
  in the mean, 9.0 % at worst, where two sessions' ratios differed by 5.3 % and 14.4 %; estimators.py). About 17 to 23
  minutes for everything, 2 to 3 of them `qemu-icount`'s (an estimate from one benchmark under load). Which simulator
  is faster, and by how much, not 3 %.

## Public API
None; `x`'s commands: `speed-baseline` goes (`bench --write`), `bench` and `bench-reference` change as above.

## Reversed decisions
cortex-m-core's bench-routine.md item 1 (perf counts natively; valgrind dropped as a gate prerequisite) and items 2
and 4 (`./x bench` is the competitor comparison); bench-measurement.md items 1, 2, 4, the calibration, and the
refusals; the handler-tier README's counts of compiling (407-411) as the speed check's.

## Deleted
tools/gate/speed.py's perf count and test_speed.py, `speed-baseline.toml`, tools/bench/bench.py's table, core.py's perf,
tid, cycles, calibrate, cool_down, quiet checks, and clock code, fake_perf.py, perf-per-thread data. Texts: process
README "The gate" and "Limits" (no CI because of CPU counters), AGENTS.md's table, `x`'s help, testing.md, env/README
(perf and the counters; valgrind and objdump named as unpinned host prerequisites), the profile-performance skill,
planned/benchmarks.md:12. overhead.py stays as the spike's evidence. Other authors' tests: each is listed by the author
as kept, rewritten by whom, or deleted, with its reason; the lead decides before any edit.

## Tests that decide "done"
- Two runs give identical window counts; at high load and at low (the report).
- **Falsification, once, in the report:** feature 14 reverted shows its 5.24 M forwardings and an estimate about 75 %
  higher than after (after is 43 % below before); a `cmp DWORD` of a flag after a `setcc BYTE` and a block of 3 % more
  instructions are reported by the gate's check, and a stale file fails it.
- The pipeline on a recorded callgrind file and code bytes with known nonzero failures; unknown register layout, empty
  window, undecodable executed address, all zero, missing counts: each fails. A stale file and other tools fail; a 3 %
  rise is reported and passes, one under 2 % isn't reported; `main`'s own commit compares with its parent; not comparable
  is said: each has a test. `git show REF`: no file, unknown format, missing key.
- bench-reference: each part of the key makes it stale, a restricted run keeps the others, stale shown, best-of
  takes the runs 1, 3, 5 and the check 2, 4, 6, a planted broken A/A shows "?", a failed run stores nothing, a
  partial set isn't written, VmHWM after the process is gone fails, a window timed from the wrong stop fails, the
  import test.

## Risks
- The 0.259 and the 11 were fitted on this CPU after seeing results, on 8 variants.
- A count holds for the process as a whole while the runner is single-threaded (principles.md:49).
- libc's and Rust's feature detection follow the CPU valgrind emulates, not the host's: valgrind 3.22.0 gives every
  host with AVX2 and a few other flags the same synthetic Haswell, and `bench.tools()` requires those flags. Measured
  (2026-12-10): all 55 benchmarks gave identical counts on an AMD Ryzen 7 7840U, an Intel Xeon Platinum 8573C, and two
  AMD EPYC 7763, with the same glibc, valgrind, and rustc, so any such host writes and checks the file. A valgrind
  release with another synthetic CPU changes the counts; its pinned version in the file catches it.

## Changed after the feature
Decided by the human (2026-12-03):
- `./x bench` holds, per benchmark, the window's host instructions of the generated code (callgrind's counts at the block
  map's addresses) and of Rust (the rest); their sum is the window. The failed forwardings, the state's loads and stores,
  the estimate with its weights, the path count with objdump, the pinned registers of the block map, and the hash of the
  counting code are deleted; the counting is in `tools/bench/bench.py`, and the file's `format` is 2. Why: the count found
  0 forwardings on every benchmark, so the estimate was a constant times the generated instructions, blind to Rust, and
  its wall-time prediction was 18.1 points off in the mean ([bench-prediction](../bench-prediction/README.md)).
- The gate's line reports the rise of the window's instructions over `main`'s file and still fails only a stale file.
- `./x bench-reference` only measures; a stale sim entry runs again. `--force` in place of `--all` runs every selected
  entry.

### Approximate real-time factor
`./x bench` prints a real-time factor per benchmark, marked `~`, with its median, minimum, and maximum, which end the
gate's speed line too. Measured runs only recalibrate it, so it needs no quiet machine:

```text
factor = last measured factor × window's instructions then / window's instructions of the tree
```

The measured factor is the one `./x bench-reference` shows for sim: the window's guest cycles at 160 MHz over the best of
runs 1, 3, and 5. When `./x bench-reference` measures sim, it counts the tree as `./x bench` does and stores the window's
instructions of the gate build in sim's entry, outside its key. A benchmark without an entry that has them prints "-".
There is no global constant and no weight. No verdict uses the factor: not the gate's, and not the 2 % of the rises.

It assumes time proportional to instructions, per benchmark. For the change from the old translator to the slow path,
instructions predicted the time ratio with a median error of -37 %: the measured time grew 23 times, the instructions
14.5 times. It also keeps the old guest cycles after a change of the timing model, and it compares different work after a
change of a gate ELF, until sim is measured again.

### Runs under gates
Decided by the human (2026-12-07): `./x bench-reference` measures each run under gates instead of repeating runs, and
records one accepted run per combination of benchmark and simulator. The six runs of sim, the three of a competitor, and
the A/A check are gone. Why: on a busy machine, repeated runs measured the load (sim's runs of 2026-12-06 were 29 % slower
in the median than the quiet ones), and no record refused them
(FAILED_APPROACHES.md, "Wall clock on a loaded host").

```text
 combination ──► pre-check ──► run to its end ──► check ──► accepted: written at once
      ▲             │           (monitor records)   │ a gate
      │             │                               │ exceeded
      │             ▼                               ▼
      └──────── failed attempt ◄────────────────────┘     the overall timeout ──► not accepted: named, nothing recorded
          (every attempt a line of the attempts log)
```

- **No gate stops a run** (decided by the human, 2026-12-11): every run goes to its end. The monitor (`core.Monitor`)
  only records what each gate sees, and a check (`core.check`) of that record after the run accepts it or refuses it
  with every gate exceeded. Only the overall timeout kills a run. Why: a refused run then has its window time too,
  which the attempts log keeps.
- **The monitor** samples the probes every 100 ms on a CPU outside the cores of any run. The two load gates (decided
  by the human, 2026-12-11, from a controlled experiment: sim's coremark and embench-crc32, QEMU's embench-nsichneu,
  and Renode's embench-crc32, 99 runs each, quiet, beside a load of known duty on the run's SMT siblings, beside
  loaded other cores, from cool, warm, and hot starts, and under each platform profile):
  - the run's SMT siblings: their mean busy share over the window, from the go of the stop `1` to the stop `2`
    (`core.measure`'s ticks at the window's ends), at most 20 % of one CPU. The slowdown follows the mean share, by
    about 0.3 to 0.4 % a point (Renode about 0.8 at low shares): a share of 20 % cost 4 to 8 % in the median, one of
    40 % cost 9 to 14 %. Before, the highest 1 s window refused a run over 10 %; the desktop's 1 s peaks of 10 to
    15 % average 1 to 2 % over a run and cost nothing.
  - the other threads, neither the run's CPUs nor their siblings: the highest busy share of a 1 s window, less the
    monitor's process, at most 15 % of those threads. On a run of two cores (12 other threads), quiet runs reached
    2.6 %, one busy outside thread about 8 %, and two loaded other cores 17.6 to 18.9 %, which cost 2.5 to 12 % in
    the median; under a limit of 20 %, Renode's accepted runs were up to 19 % slower. From 2026-12-08 to 2026-12-11
    no gate held them.

  The attempt fails with every gate its record exceeds as its reason. Under these gates, the experiment's accepted
  runs were within 7.5 % of the quiet runs' median in nine of ten and 11.2 % at most (QEMU's embench-nsichneu at
  7.9 % and 11.0 %, within its own quiet runs' spread of 10.1 % and 11.0 %), and the gates accept 119 of the day's
  124 real attempts, where the gates before accepted 78
  ([the accepted runs and attempts](data/gates-2026-12-11/loose_chosen.txt), computed with the other threads' limit
  at 10 %; at 15 % [the grid of limits](data/gates-2026-12-11/loose.txt) gives the same figures, and at 20 %
  QEMU's p90 rises to 10.6 % and Renode's maximum to 19.3 %).
- **No clock gate** (decided by the human, 2026-12-11; before, it refused a run whose lowest 1 s clock in its window
  was under 80 % of `cpuinfo_max_freq`). Why: a run's time follows its mean clock (in the experiment, the time goes
  with the mean clock to the power of 0.95 to 1.05, about 1.03), so a lower clock is the chip's own heat, not a
  disturbance: every run over about 1.5 s reaches 95 to 100 °C and holds it by lowering the clock. Over the two load
  gates, a backstop of 80 % refused no more runs in the experiment, and on the real attempts log the clock gate
  refused 46 runs needlessly. The run records its lowest 1 s clock and its mean clock, both from the go of the stop `1`
  only (an idle CPU's clock is low, as at a start that waits for a debugger), and its temperatures; no temperature
  refuses a run.
- **Mains power:** a run starts only while a power supply of the type Mains is online, and the check refuses a run
  with a sample off it. Why: a run on battery runs under another EPP and clock policy, which the machine key shows only
  afterward. A machine without a Mains supply passes.
- **The platform profile** (decided by the human, 2026-12-08): the command holds `performance` once, from its first
  attempt (after the builds) to its end (the human, 2026-12-11), through power-profiles-daemon's D-Bus `HoldProfile` on
  the system bus (the name `org.freedesktop.UPower.PowerProfiles`, else `net.hadess.PowerProfiles`), which needs no
  root. An attempt whose `/sys/firmware/acpi/platform_profile` reads another profile (the daemon dropped the hold) takes
  it again and starts once it reads `performance` (within 5 s, else the attempt fails as a gate). From 2026-12-09 to
  2026-12-11 the hold was per run, because a pre-check had waited 1 h 40 min at 96.5 °C with the profile held, which
  lets the chip run hotter; the pre-check's temperature limit catches that, at the cost of a longer wait. The connection
  stays open for the whole command; a crash ends the hold by closing it, and the daemon restores the profile before. At
  the end, the command sets the profile it found at its start again where the daemon reads `performance` with no hold:
  tuned-ppd sometimes drops a hold by itself just after its switch, without restoring, and the next hold then keeps
  `performance` (2026-12-11). The machine key, which records each pinned CPU's EPP, is read under a hold too. The
  D-Bus client is `jeepney`, a pure Python package that the script metadata of `tools/bench/reference.py` pins. The
  check refuses a run (as a gate) whose own samples read another profile. Without the daemon, the command fails at once
  unless the profile reads `performance`, and the pre-check requires it too; a machine without the file passes. Why a
  profile at all: it sets the EPP and the clock policy, which the machine key records only afterward.
- **The pre-check** before each attempt, for the CPUs of its run: every 1 s window of the last 5 s is on mains power
  and meets the load gates (the siblings' share of the window at most 20 % of one CPU, the other threads' at most
  15 %), and the temperature is under 90 °C. It waits until then, with no limit of its own; only the overall timeout
  ends it.
- **Attempts:** each combination is tried, in order, until an attempt is accepted; there is no limit per combination.
  Only a gate's refusal, in the pre-check or after the run, is tried again (decided by the human, 2026-12-08). Any other
  failure (a wrong verdict, no guest cycles, a crash, no debugger banner) ends its combination at once with its reason,
  named at the end like one the timeout ended; a broken simulator does not spend the timeout.
  The accepted run is written to the file at once, with its attempt, the pre-check's wait, and what the gates saw
  (`gates`), beside the probes over its window as before, so a stopped command loses no accepted run.
- **The attempts log** (decided by the human, 2026-12-11): every attempt, accepted or not, appends one JSON line to
  `target/bench-reference/attempts.jsonl`: its time, benchmark, simulator, and number; the check's verdict (accepted,
  else the reason and the gates exceeded); and its measurement: the window time (null where the run was cut before
  its end or never started), the record (the siblings' mean share over the window, the other threads' highest 1 s
  share, the lowest 1 s clock and the mean clock, any sample off mains, the profiles read, the temperatures, at the go
  too), the temperature at the end, and the run's CPUs. Why: the times of refused runs, against the accepted ones,
  judge a limit from data. The console shows every attempt in one line: its window time, the siblings' mean share,
  the other threads' share, the mean clock, and the temperatures at the go and the end; a refused attempt's line
  starts with `# ` and ends with its reason (the human, 2026-12-11).
- **The overall timeout** (`--timeout`, minutes) alone ends the gates' attempts. A run in progress at the timeout is
  killed; its log line has no window time.
  The command names each combination not accepted with its last reason and its number of attempts (the one the timeout
  cut counts; one never started has 0), and exits 1.
- **The run's cores** (decided by the human, 2026-12-08 and 2026-12-11): each adapter declares the physical cores of
  its simulator's busy threads (`CORES`), and a run gets that many, one SMT thread each, the cores that amd_pstate's
  preferred-core ranking (`cpufreq/amd_pstate_prefcore_ranking`) puts highest, the cores that boost highest; core 0
  only if needed. The run's siblings are those cores' other threads, and the monitor runs on a CPU outside the cores
  of any run. Renode has 2, its threads `bench.cpu[0]` and `MasterTimeSource`: on one core's two SMT threads its
  coremark took 41 % and its embench-crc32 58 % longer. sim, QEMU, QEMU with `-icount`, and Unicorn have 1: on one
  CPU instead of two, sim's coremark took 0.5 % and QEMU's embench-crc32 0.1 % longer, within their spread
  ([the runs](data/gates-2026-12-11/pin.txt)). On the author's Ryzen 7 7840U these are CPU 10 for one core and CPUs
  6 and 10 for two (ranking 232). Without the ranking files, the highest-numbered cores, as before. Before, every
  simulator ran on two cores.
- **Address randomization stays on** (decided by the human, 2026-12-09): with the 50 ms pause of then, turning it off
  (`setarch -R`) made no measurable difference, 10 runs each of four benchmarks (medians within 0.7 %, no bimodality either way).
- **No pause before the window** (decided by the human, 2026-12-09, memory-access feature 19's Decision 6): at the
  stop `1` of every simulator, `measure()` gives the go at once, and the window's clock starts at the go. From
  2026-12-08 it slept 50 ms first, because a run's window was fast or about 18 % slower at equal instructions, after
  sim's stale branch targets left the host core's branch predictor in a slow state that an idle of 20 ms or more
  reset. Feature 19 (an unchained exit's patch site is a NOP) removed that cause: without the pause, 0 stale-target
  runs in 50, where main with the pause stayed slow on the alloc kernels
  ([the spike](../memory-access/spikes/nop-exit.md#the-pause)).
- **`--check`** runs each accepted combination once more under the same gates and flags a second time that differs
  by more than `CHECK_LIMIT`; nothing of it is recorded. Not the default.
- **`--against FILE|REF`** prints sim's time per benchmark beside that of another reference file, or of the file
  committed at REF, and the change; it runs nothing. An Embench kernel named without its `embench-` prefix, as in a
  file from before the prefix, matches its current name.
- **`--sim-runner FILE --out FILE`** (decided by the human, 2026-12-08) measures sim alone with the runner of
  another tree's build, for example `main`'s, on the cpu-only benchmarks, under the same gates. The entries
  go to the `--out` file, not to the reference file; their key's simulator part is that runner's hash and its
  libraries'; they hold no instruction count. Before any run, each benchmark's ELF must equal that of sim's entry in
  the reference file, so that both runners run the same guest code. `--against` then compares the two files.
- **The ratio** is a competitor's time over sim's, one run each. An entry of six runs from before keeps its ratio time,
  the best of runs 1, 3, and 5, until it is measured again. The key's number of runs is 1, so every older entry is
  stale.

The limits are constants in `tools/bench/core.py` and `tools/bench/reference.py`, each with its evidence: the probes
in `bench/reference/reference.json`, the controlled load tests, and the experiment of 2026-12-11, whose result tables
are in [data/gates-2026-12-11](data/gates-2026-12-11/). The human set the gates' limits.
