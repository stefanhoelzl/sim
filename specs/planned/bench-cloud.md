# `./x bench-reference` on a cloud machine
Status: in building, after its design review. Replaces the run on a quiet laptop described in
[benchmarks.md](../architecture/benchmarks.md#x-bench-reference).

**Goal:** `./x bench-reference` always measures on the same type of cloud machine, started by `cloudlift`. Everything is
built before, on an ssh-runner; the cloud machine gets a bundle and only measures. What watched a laptop goes.

```text
 here              ssh-runner               here                   c7a.large           here
 stale entries ──► build, count, bundle ──► pull, stop runner ──► measure, print ──► verdicts, reference.json
```

## Public API
- `./x bench-reference [--force] [--simulator S,...] [--benchmark B,...] [--against FILE|REF]`.
- Gone: `--timeout`, `--check`, `--sim-runner`, and `--out`. Another tree's sim is measured by running the command there.

## The steps
1. **Stale entries**, for the competitors from their inputs alone: where nothing is stale or forced, no machine starts.
   sim's key needs its binary, so sim is built unless `--simulator` leaves it out.
2. **The build:** the ssh-runner client's `start`, `sync` of the working tree, uncommitted changes included, `exec` of the
   prepare half, `sync` of the bundle back, and `stop`, which runs on every exit and signal. The `exec` installs
   valgrind and QEMU's build packages by apt. It builds only the simulators that run.
3. **The bundle**, a directory outside any repository that `cloudlift --workdir` uploads alone, 76 MB compressed for the
   prototype: sim's runner, QEMU without debug information, GDB, Renode, the bench peripherals' library, the ELFs, the
   measuring script, and `jobs.json`, each run's command with placeholders for the bundle and the run's directory.
4. **The measurement:** `cloudlift run --instance c7a.large --timeout 90m` with the uv image (Debian 13) by digest. The start
   installs QEMU's and GDB's libraries by apt and fails where `ldd` misses one or the CPU isn't the expected model. Each
   run ends in one JSON line on stdout: the stops, the time, the memory, `bench_out`, and `r0`.
5. **The entries:** this side reads those lines as they arrive, checks each verdict with `common.verdict`, and writes
   each entry at once. So a failed run, a timeout, or a machine taken back loses only what hadn't run. A failed
   combination keeps its old entry and is named, and the command exits 1. An entry needs both
   runs good, sim's with equal cycles.

## What changes
| Today | Then |
|---|---|
| `core.py`: measuring, gates, machine key, and helpers | `core.py` is the measuring script alone, without imports of the repository; the helpers go to `common.py` |
| an adapter returns paths, a function of the process for GDB, and a copy of the environment | it returns a job: commands with placeholders and only the variables it sets |
| one accepted run per entry; `common.ratio_time` takes the best of runs 1, 3, and 5 | two runs of every simulator; `ratio_time` is the faster, for older entries the fastest |
| the key hashes built binaries and the builder's libraries | a competitor's key holds its inputs: the pinned version, the build's flags, the device and models, the adapter, GDB's version; sim's holds its binary |
| the key holds the laptop's state | the key holds the instance type, the image's digest, and the expected CPU model; kernel and microcode are recorded |
| Renode in a network namespace | Renode plain: cloudlift's container publishes no port |

**Deleted:** the monitor, the gates, the pre-check, the attempts, the platform profile's hold with `jeepney`, the probes, and
their tests. **Updated:** `benchmarks.md`, `env/README.md`, the process README's "Measuring", `AGENTS.md`, `x`, and
`scope.toml`. The fields that `./x bench`, the gate's speed check, and the table read stay.

## Evidence
Measured on 2027-01-01 on shared `c7a.large`:
- One build of sim on three machines: the medians differ by 0.1 % in the median benchmark and by about 1 % in nine of ten.
  `coremark` and `embench-aha-mont64` have two times 8 % apart, and `membench-registers-config` 61 to 84 ms; for the last,
  the process's addresses decide. Two runs in one machine don't settle these.
- The prototype ran the whole list, two more competitors included, in 1262 s without a failure, for $0.02.

## Tests that decide done
- Two builds of one tree on two runners: no entry is stale. A changed device, adapter, or script: its entries are.
- Two full runs: sim's times within 3 % but for the three named benchmarks and `embench-nsichneu`, within 10 % those but
  `membench-registers-config`.
- Tool tests: a failed run keeps the other entries; one good run of two writes none; the faster run counts; another CPU is
  refused.
- `./x gate`.

## Risks
- sim's binary may differ between two runners; the first test shows it. Then sim's key holds its sources' hash.
- Renode sometimes loses its last stop (`A-renode-lost-stop`): the combination is named, and the next command runs it.
- The upload needs a cloudlift with the fix of its pull request 5; an older one hangs.

## Decisions
- The measurement on the laptop goes entirely. Why: one way to measure.
- The build is always on an ssh-runner; the machine is a `c7a.large`, since no run needs more than 2 cores.
- Every simulator runs each benchmark twice, and the faster run counts. Why: one rule for all; it catches a run that a
  disturbance slowed (one QEMU run took 57 % longer than another), and Renode's first run is its warm-up. Accepted: a
  benchmark with a rare fast time by where the process lies in memory varies more than with a median; between two
  machines, one build's fastest of five runs differed by up to 42 % (`membench-registers-config`), its median by 2.9 %.
- One Renode process runs all its benchmarks, together and apart from the other simulators' runs. Why: a start takes 3.8 s
  on a `c7a.large`, a further run 0.3 s; and .NET needs more than two runs to warm up: between two machines, the faster of
  two runs differed by up to 59 % with a process per benchmark, by 9 % in a shared one (ten benchmarks). After a failed
  run the next benchmark starts a new process. sim and QEMU start in under 0.2 s and get a fresh process for each run.
- The competitors are QEMU with `-icount` and Renode.
- `cloudlift` and the ssh-runner client of the skill are host programs, as `ch` is for `./x hw`: the client is found at the
  skill's path, and without either the command fails in one line.
