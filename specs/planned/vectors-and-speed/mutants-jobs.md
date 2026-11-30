# Feature 2: the mutation run's job count from the machine

Status: agreed by the human (2026-11-30), the rule as amended after the design read (3 GiB a job, a 150 s build
timeout). Milestone: [vectors-and-speed](README.md). Backlog: `A-mutants-jobs`.

## Goal
`./x mutants` derives how many mutants it tests at once from the machine, instead of the fixed `JOBS = 2`
(tools/gate/mutants.py:20). Done when the count follows the rule below, the tool's tests cover it, and `./x gate`
passes.

## The rule
`jobs = max(1, min(cores // 2, (MemAvailable - host_memory(MemTotal)) // 3 GiB))`, read once at the run's start:
- `cores` is `os.cpu_count() or 1`; half of them, since a mutant's build is mostly one `rustc` (handler-tier
  feature 6).
- `host_memory` is `x`'s share the host keeps (x:100, a quarter of RAM, at least 2 GiB), reused, not written again:
  `./x mutants` runs with no cgroup cap (x:966-970), so the rule itself leaves the desktop its share.
- 3 GiB a job: a mutant whose compile-time tables never end grows its `rustc` about 1 GB a minute, and the build
  timeout becomes 150 s (`BUILD_TIMEOUT`, from 300), so a hung build peaks near 2.5 GB; a real mutant build takes
  well under a minute (the human, 2026-11-30).
- Each job's tests run with `--test-threads=max(1, cores // jobs)` (a `--cargo-test-arg`): nextest would otherwise
  start a thread per core in every job, the jobs would slow each other past the 20 s test timeout cargo-mutants sets
  from a baseline run alone, and a mutant that should be missed would count as a timeout, which passes.
- The first output line names the count and its inputs (cores, MemAvailable, the host's share), so a slow run shows
  why; testing.md's "one line per group" (:137-138) says so.

On this machine (16 cores, 31 GiB, the host keeping 7.75 GiB): 7 jobs when idle, 3 with 17 GiB available.

## Where
- tools/gate/mutants.py: a pure function `jobs(cores, meminfo_text)` that takes /proc/meminfo's text, not a path, and
  the run's arguments from it; its docstring and the comment at :20; `BUILD_TIMEOUT`.
- `host_memory`: moved where both `x` and the tool import it, or imported from `x`'s module, whichever the tooling
  guidelines allow (standard library only).
- Disk: each job's copy of the tree (about 30 MB, reflinked) builds its own target directory of the sim group's
  crates (1.4 GB measured in handler-tier feature 6), at most 8 jobs; 243 GB are free.

## Public API
None: a tool's internals. `./x mutants --base REF` keeps its arguments.

## Tests that decide "done"
- tools/gate/test_mutants.py, on `jobs(cores, meminfo_text)` with text written in the test: cores the limit, memory
  the limit, the floor of 1 (memory below the host's share), `cpu_count` None, and a meminfo with no `MemAvailable`
  line, which fails with one stderr line `mutants: ...` and exit 1 (tooling guidelines).
- `./x test-tools tools/gate` and `./x gate`.

## Risks
- A machine whose memory frees up after the start can't use it; the count is fixed per run.
- A real mutant build slower than 150 s under load would count as a timeout; the first run reports its builds'
  times, and the human sees them.
