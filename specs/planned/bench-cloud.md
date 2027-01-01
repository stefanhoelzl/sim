# `./x bench-reference` on a cloud machine
Status: in building, after its design review. Replaces the run on a quiet laptop described in
[benchmarks.md](../architecture/benchmarks.md#x-bench-reference).

**Goal:** `./x bench-reference` always measures on the same type of cloud machine, started by `cloudlift`. An
ssh-runner builds before what isn't built yet; the cloud machine gets a bundle and only measures. What watched a laptop
goes.

```text
 here              ssh-runner, if a part is missing   here                   c8a.large           here
 stale entries ──► build the missing parts ─────────► keep them, bundle ──► measure, print ──► verdicts, reference.json
```

## Public API
- `./x bench-reference [--force] [--simulator S,...] [--benchmark B,...] [--against FILE|REF]`.
- Gone: `--timeout`, `--check`, `--sim-runner`, and `--out`. Another tree's sim is measured by running the command there.

## The steps
1. **Stale entries**, for the competitors from their inputs alone: where nothing is stale or forced, no machine starts.
   sim's key needs its binary, which is kept by the hash of its sources.
2. **The build** of the missing parts alone: sim's runner, its numbers, the bench peripherals' library, and QEMU are kept
   in the tool cache, each by the hash of its inputs. Where one is missing, the ssh-runner client's `start`, `sync` of the
   working tree, uncommitted changes included, `exec` of the build, `sync` of the parts back, and `stop`, which runs on
   every exit and signal. The `exec` installs valgrind and QEMU's build packages by apt where a part needs them.
3. **The bundle**, put together here for each command, in a directory outside any repository that `cloudlift --workdir`
   uploads alone, 76 MB compressed for the prototype: the parts, GDB and Renode from the tool cache, this machine's ELFs,
   the measuring script, and `jobs.json`, each run's command with placeholders for the bundle and the run's directory.
4. **The measurement:** `cloudlift run --instance c8a.large --timeout 90m` with the uv image (Debian 13) by digest. The start
   installs QEMU's and GDB's libraries by apt and fails where `ldd` misses one or the CPU isn't the expected model. Each
   run ends in one JSON line on stdout: the stops, the time, the memory (sim's and QEMU's), `bench_out`, and `r0`.
5. **The entries:** this side reads those lines as they arrive, checks each verdict with `common.verdict`, and writes
   each entry at once. So a failed run, a timeout, or a machine taken back loses only what hadn't run. A failed
   combination keeps its old entry and is named, and the command exits 1. An entry needs every
   run good, sim's with equal cycles.

## What changes
| Today | Then |
|---|---|
| `core.py`: measuring, gates, machine key, and helpers | `core.py` is the measuring script alone, without imports of the repository; the helpers go to `common.py` |
| an adapter returns paths, a function of the process for GDB, and a copy of the environment | it returns a job: commands with placeholders and only the variables it sets |
| one accepted run per entry; `common.ratio_time` takes the best of runs 1, 3, and 5 | every simulator repeats until two runs in a row are within 5 %, 2 to 10 runs; `ratio_time` is the fastest |
| the key hashes built binaries and the builder's libraries | a competitor's key holds its inputs: the pinned version, the build's flags, the device and models, the adapter, GDB's version; sim's holds its binary |
| the key holds the laptop's state | the key holds the instance type, the image's digest, and the expected CPU model; kernel and microcode are recorded |
| Renode in a network namespace | Renode plain: cloudlift's container publishes no port |

**Deleted:** the monitor, the gates, the pre-check, the attempts, the platform profile's hold with `jeepney`, the probes, and
their tests. **Updated:** `benchmarks.md`, `env/README.md`, the process README's "Measuring", `AGENTS.md`, and
`x`. The fields that `./x bench`, the gate's speed check, and the table read stay.

## Evidence
Measured on 2027-01-01 on shared `c7a.large`:
- One build of sim on three machines: the medians differ by 0.1 % in the median benchmark and by about 1 % in nine of ten.
  `coremark` and `embench-aha-mont64` have two times 8 % apart, and `membench-registers-config` 61 to 84 ms; for the last,
  the process's addresses decide. Two runs in one machine don't settle these.
- The prototype ran the whole list, two more competitors included, in 1262 s without a failure, for $0.02.

## Tests that decide done
- Two builds of one tree on two runners: no entry is stale. A changed device, adapter, or script: its entries are.
- A second command on unchanged inputs starts no ssh-runner.
- Two full runs: sim's times within 5 % for every benchmark. Measured on 2027-01-02 on two `c8a.large`: 0.2 % in the
  median benchmark, 1.4 % for nine in ten, 3.5 % at most.
- Tool tests: a failed run keeps the other entries; one good run of two writes none; the fastest run counts; two close
  runs end a benchmark, and the tenth does; another CPU is refused.
- `./x gate`.

## Risks
- sim's binary may differ between two runners; the first test shows it. Then sim's key holds its sources' hash.
- Renode sometimes loses its last stop (`A-renode-lost-stop`): the combination is named, and the next command runs it.
- The upload needs a cloudlift with the fix of its pull request 5; an older one hangs.

## Decisions
- The measurement on the laptop goes entirely. Why: one way to measure.
- Only what is missing is built, and the rest is reused. Why: a full run took 26 minutes, 13 of them the build.
- The build is always on an ssh-runner; the machine is a `c8a.large`, since no run needs more than 2 cores. c8a.large
  has the steadiest times of the three types measured, and takes 38 % less time than either other. The table, measured
  on 2027-01-01, has the difference of sim's faster of two runs across two machines per type, 16 runs on each, over 14
  benchmarks, the least steady ones among them:

  | Type | Median benchmark | At most | `coremark` |
  |---|---|---|---|
  | `c8a.large` | 1.4 % | 8.1 % (`embench-nsichneu`) | 1.0 % |
  | `c7a.large` | 1.8 % | 22.2 % | 8.2 % |
  | `c7i.xlarge` (Intel) | 2.4 % | 8.6 % | 6.6 % |

  Like `c7a.large`, it has two full cores, each with one hardware thread.
- The layout of a process's addresses isn't fixed. Why: with `setarch -R`, single benchmarks differed by up to 37 %, and
  it needs a privileged container.
- Every simulator repeats each benchmark until the slower of its last two runs takes at most 1.05 times the faster one's
  time, with 2 runs at least and 10 at most, and the fastest run counts. Why: one rule for all; it repeats where a
  disturbance slowed a run (one QEMU run took 57 % longer than another) or where .NET still compiles. In two full runs
  it would have repeated 0 and 3 of sim's 73 benchmarks, 0 and 2 of QEMU's, and 6 and 9 of Renode's. One that hasn't
  settled after 10 runs gets its entry and is named; the command still exits 0. Accepted: a benchmark with a rare fast
  time by where the process lies in memory varies more than with a median; between two `c7a.large`, one build's fastest
  of five runs differed by up to 42 % (`membench-registers-config`), its median by 2.9 %.
- One Renode process runs all its benchmarks, together and apart from the other simulators' runs. Why: a start takes 3.8
  s on a `c7a.large`, a further run 0.3 s, and .NET's compiled code stays: between two such machines, the faster of two
  runs differed by up to 59 % with a process per benchmark, by 9 % in a shared one (ten benchmarks). After a failed run
  the next benchmark starts a new process. sim and QEMU start in under 0.2 s and get a fresh process for each run.
  Renode's memory isn't recorded, since a shared process's peak is no single benchmark's: it takes about 360 MB
  whichever runs ([benchmarks.md](../architecture/benchmarks.md#limits)).
- A new Renode process measures at once, without a run that isn't recorded. Accepted: it gets faster as .NET recompiles
  its code, sometimes in steps, so a benchmark measured soon after the start can settle too early. Measured on two
  `c8a.large` with seven benchmarks, each alone in a new process, against a warm process: 6.9 % in the median, at most
  46 % (`irqbench-systick-wfi`: 1.07, 0.93, 0.93, 0.65 s). In a full run this touches the first benchmarks, `coremark`
  first.
- The competitors are QEMU with `-icount` and Renode.
- `cloudlift` and the ssh-runner client of the skill are host programs, as `ch` is for `./x hw`: the client is found at the
  skill's path, and without either the command fails in one line.
