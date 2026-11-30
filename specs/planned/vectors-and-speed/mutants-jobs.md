# Feature 2: the mutation run's job count from the machine

Status: agreed by the human (2026-11-30); the design read next. Milestone: [vectors-and-speed](README.md). Backlog:
`A-mutants-jobs`.

## Goal
`./x mutants` derives how many mutants it tests at once from the machine, instead of the fixed `JOBS = 2`
(tools/gate/mutants.py:20). Done when the count follows the rule below, the tool's tests cover it, and `./x gate`
passes.

## The rule
`jobs = max(1, min(cores // 2, available_memory // 6 GiB))`:
- `cores` is `os.cpu_count()`; half of them, since a mutant's build is mostly one `rustc` and its tests use several
  cores (handler-tier feature 6);
- `available_memory` is `MemAvailable` of /proc/meminfo when the run starts; 6 GiB a job, since a mutant whose
  compile-time tables never end grows about 1 GB a minute until the 300 s build timeout (`BUILD_TIMEOUT`, unchanged);
- the count and its two inputs print in the run's first line, so a slow run shows why.

On this machine (16 cores, 31 GiB) that gives 8 jobs on an idle machine, fewer while others' work holds the memory.

## Public API
None: a tool's internals. `./x mutants --base REF` keeps its arguments.

## Tests that decide "done"
- tools/gate/test_mutants.py: the rule at a few points (cores and memory each the limit, the floor of 1), with
  `/proc/meminfo` and the core count passed in, not read in the test.
- `./x test-tools tools/gate` and `./x gate`.

## Risks
- A machine whose memory frees up after the start can't use it; the count is fixed per run.
