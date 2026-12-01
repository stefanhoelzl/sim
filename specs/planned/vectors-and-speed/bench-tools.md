# Feature 15: one deterministic bench, and wall time against the competitors

Status: agreed by the human (2026-12-01), the limits 2 % on both numbers and 0.1 % for current; the design read follows.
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

## `./x bench-reference [--all]`
Wall time on a quiet machine, each simulator alone, as a user runs it; no pairs, no parallel runs, no sibling guard
(the spike [duet-bench](spikes/duet-bench/) found that they distort or, under load, don't repeat; the human decided
one by one, 2026-12-01): per benchmark and round in one block the order us, QEMU, us, Renode, us, Unicorn, us, the
competitors' order rotating by round; **the result is the ratio** of each competitor's time to the mean of our runs
just before and after it (a steady drift of the clock or the heat cancels), absolute times, the real-time factors,
and each simulator's peak memory (the maximum resident set size the operating system reports at the process's end,
its median and range over the rounds, no limit) as information; our own run between two of ours is the check (A/A).
Rounds, limits, cooling, and the core's protection (the tag and the weight) follow from a measurement on a quiet
host, whose numbers the human sees before they go into the tool (the human, 2026-12-01). A round whose A/A is
outside the limit is repeated, then the benchmark is "not repeatable", never a number. The idle clock, its
calibration, the cool-down, and the hot check go with the cycles. The file keeps the entries per simulator and key
as today; sim's entry names its commit; the old entries go (their times are of another method). The ratio belongs to
this machine; it isn't comparable with another's.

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
- The existing tool tests of deleted code (other authors') go: the author lists them, the lead deletes them.

## Mechanisms
Replaces perf in the gate and `./x bench`; adds the path count (204 lines in the spike, with a disassembler: objdump, as
overhead.py) and the numbers file.

## Risks
- The 0.259 and the 11 were fitted on this CPU after seeing results, on 8 variants; another CPU needs its own. They are
  in the file beside the numbers.
- callgrind's counts change with the path length of the output (D1 only) and the environment; the tolerance covers it.
- valgrind must run the host's instructions: an AVX-512 path in libc could not run; today's run works.
