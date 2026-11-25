# Feature 7: what `./x bench` measures, on a quiet machine

Status: built (R68; both reads' findings and the human's answers folded in). Milestone:
[cortex-m-core](README.md). Builds on [feature 5](competitor-benchmark.md). Tooling only; no public API. Deletes the
PSI check (`pressure()`, `--psi-max`, its docstring paragraph) and the real-time factor's spread for our core (one
round).

## Why
Measured on 2026-11-25 (R68): load on other cores or on the SMT siblings slowed every simulator 1.4 to 1.9 times with
CPU time growing like wall time and PSI near 0; load on the run's own CPUs doubled wall time (Renode 148 times); host
instructions didn't move. A disturbed run can't be corrected afterwards, only refused. The design read measured (its
notes, `design-read-feature7.md`): an attached `perf stat --per-thread -p` counts exactly what the launching perf
counts, and its attach (12 to 23 ms) lies outside the window; Renode's emulation thread hands off to its own timing
thread about 12 000 times a second, so a run-delay correction would subtract waits that R15 counts.

## What changes
1. **Two instruction counts per run:** all threads (the launching `perf stat`, as now) and the emulation thread (R15's
   metric): a second `perf stat --per-thread -p <pid> -e instructions:u,task-clock` attached at the first trigger,
   pinned with the same `taskset`, enabled before the launching perf's enable and disabled after its disable; the
   wall time stays between the launching perf's acks. It is waited for with a timeout, then SIGINT, and killed in the
   cleanup (AGENTS.md rule 7). GDB for Renode is pinned the same way.
2. **The emulation thread, by name** (`/proc/<pid>/task/*/comm`): ours `bench` (its main thread, tid = pid, so later
   worker threads don't change it), Unicorn's runner `run`, QEMU `CPU 0/TCG` (with `-name debug-threads=on`), Renode
   `bench.cpu[0]` (from run.resc's machine name). A name not found fails the run with one line.
3. **The real-time factor is plain wall time:** our guest time over the window's wall time; no correction (the human).
   The emulation thread's run delay (`/proc/<pid>/task/<tid>/schedstat`) and both threads' CPU times are recorded.
4. **Quiet-machine checks, in place of PSI,** on windows of 0.5 s or more (the empty window is too short for
   `/proc/stat`'s 10 ms ticks): the busy time (user, nice, system, irq, softirq, steal; not idle or iowait) summed over
   the CPUs outside the run's own and their SMT siblings; the same summed over the SMT siblings alone; and the foreign
   time on the run's own CPUs (their busy time minus the simulator's CPU time over all threads). Each above its limit
   fails the run, with the number. The limits are set from measurement (the human): the author measures this host's
   idle background for each of the three over a few minutes when the machine is idle, sets each limit at a stated
   multiple of it, and records both in the milestone file; until the machine is idle, the author waits.
5. **Rounds:** our core 1 (its counts repeat exactly; its spread shows as n/a), the competitors 3.
6. **Reference numbers in the repository** (the human): `./x bench-reference` measures the competitors and writes
   `bench/reference/<key-digest>.json`: per benchmark and round their raw measurements (instructions of all threads
   and of the emulation thread, wall time, CPU times, run delay), the date, and the key in full: the machine (CPU
   model, microcode, kernel release and command line, the `amd_pstate` mode, EPP, boost, SMT, AC power, the pinned
   CPUs), the tools (perf's and GDB's versions, the sha256 of each simulator binary and the Unicorn runner, of the
   shared libraries QEMU links, and of Renode's tree), the workload (each ELF's sha256), and the method (the sha256 of
   `bench.py`'s measurement code and of every harness input: argv, the Renode repl, run.resc, the GDB commands). No
   host name or user name. Only runs whose self-check and quiet checks passed are written, and only a complete set.
   Whoever runs it commits the file; its diff is reviewed. `./x bench` measures our core only, reads the reference
   whose key matches this machine, and fails with one line naming `./x bench-reference` when none matches.
7. **The canary:** before our core's runs, `./x bench` runs the shortest benchmark on QEMU 5 times; its instructions
   must equal the reference's exactly, and its median wall time must lie within the reference's spread plus a margin
   the author derives from feature 5's and its own measurements; else it fails, naming `./x bench-reference`. The
   reference is never updated by a passing canary.
8. **The results:** per benchmark the instructions of all threads and of the emulation thread, the CPU time of each,
   the run delay, and the real-time factor for ours (today) and each competitor (with the reference's date); the JSON
   keeps every run.

## Tests that decide "done"
- Tool tests, seconds, against the fakes, with a recorded real `perf stat --per-thread -x,` output as the parser's
  testdata (the header, `comm-tid` rows, `<not counted>`):
  - each of the three quiet checks fails its run (fake `/proc/stat`), and busy run CPUs taken by the simulator
    itself don't;
  - an attached perf that never enabled fails;
  - the all-threads count taken as the emulation thread's fails (a fake simulator with two named threads);
  - a missing thread name fails;
  - the reference: one case per key part that makes it not match, failed or partial runs not written, a canary
    with other instructions or wall time fails, a passing canary leaves the file unchanged.
- On the idle machine: the background measured and the limits set; `./x bench-reference` written and committed;
  `./x bench`, every self-check passed, the new table in the milestone file in place of the old one; one run with
  load on other cores and one with load on the SMT siblings, each rejected.

## Decided after the reads (R68)
- **Heat:** the lead's curve with cool-downs showed busy other cores change our core's host cycles by at most about
  4 % but lower the turbo clock (1 core 5 to 6 %, 2 cores 7 %, 4 cores 13 %, 6 cores 22 %), and heat from earlier work
  slows an idle run by up to 22 % for about 2 minutes. So: a calibrated idle clock (our core's CoreMark speed run,
  settled when the medians of a 2-minute span's thirds agree within 1 %), a cool-down to it before each benchmark,
  and for our core a clock check on every window (`--clock-drop`, 12 %) and a real-time factor at nominal clock
  (guest time over host cycles divided by the idle clock) beside the wall-time one. Competitors get the cool-down and
  the quiet checks; their real-time factor is wall time (this host counts user-mode cycles only, which reads low for
  Renode's kernel time).
- **Limits** (the human): other CPUs 250 % of one CPU (`--others-max`), SMT siblings 20 %, foreign time 25 %, clock
  drop 12 %; the competitors' wall time carries up to about 10 % uncertainty at this limit, stated under the table.
  Quiet checks apply to windows of 0.25 s or more.
- **The canary:** the shortest benchmark whose QEMU window lasts 0.5 s or more, 5 runs; its instructions within 1 in
  10^5 of the reference (QEMU and Unicorn vary by up to about 6 in 10^8), its median wall time within the reference's
  spread plus 10 %.
- **Refusals:** a refused run is repeated after a cool-down, 3 runs in all; each stored run records its repeats.
