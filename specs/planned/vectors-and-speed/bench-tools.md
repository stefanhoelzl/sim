# Feature 15: one deterministic bench, and wall time against the competitors

Status: agreed by the human (2026-12-01), the limits 2 % on both numbers and 0.1 % for current.
Milestone: [vectors-and-speed](README.md). On feature 14. Evidence:
[spikes/bench-estimate.md](spikes/bench-estimate.md).

## Goal
Each tool answers one question. `./x bench`: what changed in our simulator, between commits, milestones, and spikes; the
same numbers under any machine load. The gate runs the same measurement. `./x bench-reference`: how we compare with
QEMU, Renode, and Unicorn as a user feels it, in wall time on a quiet machine. Done when the three do that, perf is
used by `./x perf` alone, and `./x gate` passes.

## `./x bench [REF] [--write]`
- **Measures** the tree under callgrind (`--smc-check=all`), the gate's 20 ELFs in parallel: per benchmark, in the
  window, host instructions of the generated code and of Rust (compiling and dispatch, which inlining no longer
  separates), the whole run's, and the failed store forwardings of the generated code, by the spike's path count
  (within 68 of 5.2 M of the memory trace; 6 to 10 s for all 20 at load 10); and the estimate of the window's
  generated code, 0.259 cycles an instruction and 11 a failed forwarding.
- **`--write`** writes `bench/numbers.toml`: the numbers with the compiler, CPU, C library, and valgrind they depend
  on.
- **`REF`** compares with the file of that commit (`git show`), benchmark by benchmark and in total; another
  compiler, CPU, C library, valgrind, or set of ELFs: "not comparable", no difference shown. Without `REF`, with the
  tree's file.
- It prints what the estimate can't see: 1 to 3 % on one benchmark, caches, branch prediction, Rust's and the
  guest's own forwardings.

## The gate
In place of the perf speed check: (1) the file is current, each number within 0.1 % of the measured one, so a commit
that changes speed carries its numbers; (2) no benchmark's estimate or window instructions rise more than 2 % over the
file's previous version (`git log` of the file), but for those under `[accepted]`, each with its reason, agreed by the
human, dropped at the next write. The instructions stay because a rise can be real where the estimate is blind.

## `./x bench-reference [--all] [--simulator S,...] [--benchmark B,...]`
How we compare with QEMU, Renode, and Unicorn as a user feels it: **the ratio** of each simulator's best time to
ours, in wall time, on a quiet machine, one after another, each simulator alone (no pairs, no parallel runs, no
sibling guard, no cooling, no protection of the core: the spike [duet-bench](spikes/duet-bench/) measured each; the
human, 2026-12-01). For each measured simulator and benchmark, the **best of 3 runs** (the window's time between the
triggers), with our simulator run 6 times, interleaved with the others; the
ratio uses our runs 1, 3, and 5 (as many as a rival's), the check (A/A, within about 4 %, else "not repeatable" beside
the ratios of that benchmark) our best of those against our best of runs 2, 4, and 6. Beside it, as
information: real-time factor at 160 MHz, start time, and peak memory (VmHWM of the process tree's root).
- **Only what is missing or stale runs.** An entry's key: the simulator's binary and its linked libraries (hash), the
  benchmark's ELF (hash), the tool's measuring code and its adapter (hash), the machine (CPU, microcode, kernel, boost,
  power source), and the number of runs. Our own simulator has a key too. The tool prints first what it will run and why
  ("missing", "qemu: binary changed"). `--all` runs everything; `--simulator` and `--benchmark` restrict to the named
  ones; the other entries stay, their date in the table.
- **Precision stated in the output:** the ratios are good to about 5 to 10 % (3 runs against 3 other runs of the
  same session moved the best/best ratio by 2 % in the mean, 4 % in nine of ten cases, 29 % at worst; a cached rival
  against a new time of ours differed by 4 % in the mean from a joint measurement, 5 % between two sessions). It
  shows which simulator is faster by how much, not 3 %.
- The old perf-, cycle-, and idle-clock-based entries and code go; no load or sibling check refuses a run; load1, the
  siblings' and other CPUs' busy share, the temperature, and the clock are recorded beside each entry.

## Public API
None; `x`'s commands: `speed-baseline` goes (`bench --write`), `bench` and `bench-reference` change as above.

## Deleted
tools/gate/speed.py's perf count, `speed-baseline.toml`, tools/bench/bench.py's table, core.py's perf, tid, cycles, and
clock code, overhead.py's copies of what `./x bench` takes over; the texts that name them (process README "The gate",
testing.md, env/README.md, the profile-performance skill, cortex-m-core/bench-routine.md as history).

## Tests that decide "done"
- Two runs give identical numbers; a run at high load and one at low load too (the report).
- **Falsification, once, in the report:** feature 14 reverted shows its 5.24 M forwardings and an estimate about 43 %
  lower after it; an added `cmp DWORD` of a flag after `setcc BYTE` fails the gate's check; a block of 3 % more
  instructions fails it; a stale file fails it.
- Tool tests where a bug passes silently (process principle 6): the path count on a hand-made block graph with a known
  answer; the limit and the currency check; "not comparable".
- bench-reference: what is stale by each part of the key; a restricted run keeps the others; a planted broken A/A shows
  "not repeatable" and no number; no network and no privileges.
- The existing tool tests of deleted code (other authors') go: the author lists them, the lead deletes them.

## Mechanisms
Replaces perf in the gate and `./x bench`; adds the path count (204 lines in the spike, with a disassembler: objdump, as
overhead.py) and the numbers file.

## Risks
- The 0.259 and the 11 were fitted on this CPU after seeing results, on 8 variants; another CPU needs its own. They are
  in the file beside the numbers.
- callgrind's counts change with the path length of the output (D1 only) and the environment; the tolerance covers it.
- valgrind must run the host's instructions: an AVX-512 path in libc could not run; today's run works.
