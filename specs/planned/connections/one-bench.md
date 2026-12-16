# Feature 6c: one bench machine and one test pattern

Status: design note, drafted by the lead (2026-12-14); the design read and the human's answers to it folded the same
day ([Decisions](#decisions)). Milestone: [connections](README.md), before feature 7. At 583449b5f. Its models are
memory-access's feature 6b ([bench-peripherals.md](../memory-access/bench-peripherals.md)), which gave
`membench-registers` a machine of its own, and [route.md](../memory-access/route.md), which made that machine 53
targets.

Oracle tests: 583449b5f `crates/sim-model-cortex-m/tests/benchmarks/` `crates/sim-model-bench/tests/benchmarks/`
`bench/firmware/coremark-port/expected.txt` `bench/firmware/membench/expected.txt`
`bench/firmware/irqbench/expected.txt` `bench/firmware/code-in-ram/expected.txt`.

## Goal
Every benchmark runs on one bench machine, in sim and on each competitor, and every benchmark's test is one entry of
one list, checked by one pattern. A benchmark on a machine of its own hides what a change costs the others (the human
refused a sigbench machine for this reason, [bench-models.md](bench-models.md#decisions), 1), and three test shapes
grew one milestone at a time. Done when:
- the 59 benchmarks of `bench/numbers.toml` run in `./x bench` and `./x bench-reference` on `BenchMachine`, through
  one runner per tool, and no tool, table, or test names another machine of sim for a benchmark;
- one benchmark test runs every entry of the list ([The list](#the-list)): `r0` 1, its expected lines, its stored
  cycles at its three stops, with the fast path on and off, and split into slices, ending as one run;
- QEMU, QEMU `-icount`, and Renode present the bench window of `0x4040_0000` to `0x4041_8FFF` to every benchmark,
  and Unicorn membench's half, as it does today ([Decisions](#decisions), 3);
- `bench/numbers.toml` is written anew, every `generated` number equal to 583449b5f's, every window within 2 % of
  `main`'s file, each window's rise and Rust rise reported ([Speed](#speed));
- `./x gate` passes.

Out: feature 7's sig models; any change of firmware sources, startup, or memory layout; a QEMU board of the project's
own; Unicorn's window.

## The survey
### Machines in sim
| Machine | Where | Targets | Used by |
|---|---|---|---|
| `CpuOnly` | `sim-model-bench/src/cpu_only.rs:49-128` | flash 2 MB at `0x0800_0000`, SRAM 768 KB at `0x2000_0000` | 51 benchmarks; the unit tests of `sim-model-cortex-m` (`tests/unit/machine.rs`, `end_to_end.rs`) and of `sim-model-bench` (`tests/unit/cpu_only.rs`) |
| `BenchMachine` | `machine.rs:36-354` | 53: `CpuOnly`'s two (`memories`, :37), 46 dummy U585 windows from `0x4000_0000` to `0x4003_37FF` (:43-228), membench's five 4 KB blocks at `0x4040_1000` to `0x4040_DFFF` (:231-237, :296-335) | `membench-registers`' eight ELFs |
| `U585p` | `tests/benchmarks/u585p.rs:41-175` | flash, SRAM, 101 windows of 12 registers | the four `plainregs` test ELFs, the fast path's map |

`TestMachine` (`cpu_only.rs:44-47`) builds any of them from an ELF (`machine`, `machine_on`, `machine_with_clock`,
:155-191), the core at 160 MHz. The ELF is the same on either machine: the gate's build links every ELF to one
platform layer, `bench/firmware/targets/cpu-only/memory.ld`, flash and SRAM only (`build.py:41`, :206-211).

Which runs where: `build.machine` (`build.py:88-92`) answers `"bench"` for the parts of `BENCH_MACHINE_PARTS`
(:85, `registers`) and `"cpu-only"` for the rest. `./x bench` picks the runner per benchmark
(`bench.py:127-129`) from the gate data's speed tables, one per machine (`Cargo.toml:28-36`: `profile` and
`bench-machine-profile`); `./x bench-reference` from `sims/sim.py:13`, :24 (`bench` and `bench-machine`);
`reference.CPU_ONLY` (`reference.py:44`) limits `--sim-runner` to the CPU-only benchmarks. `test_machine.py:13-18`
guards that only `membench-registers` runs on the bench machine. The human's reason in 6b
([bench-peripherals.md](../memory-access/bench-peripherals.md#decisions), 2): one machine for all would cost every
benchmark "an estimated 2 to 4 % of its `rust` column".

### The competitors
| Competitor | Board, memories | Bench window | Every run? |
|---|---|---|---|
| QEMU, QEMU `-icount` | mps2-an505; code `0x1000_0000` 4 MB, data `0x3800_0000` 2 MB (`targets/qemu-an505/memory.ld:6-10`) | `-device bench-peripherals` (`sims/qemu.py:15-16`): one region from `0x4040_0000` over both windows (`qemu-bench-peripherals.c:109`); plain QEMU refuses sigbench's half (:16-17) | yes |
| Renode | STM32L552; flash `0x0800_0000` 508 KB plus the trigger's 4 KB, SRAM 192 KB (`targets/renode-l552/memory.ld:7-12`) | `BenchPeripherals.cs` over `0x4040_0000`, `+0x19000` (`sims/renode.py:30`, :64-68) | yes |
| Unicorn | the CPU-only layout (`targets/unicorn/memory.ld`, `unicorn/run.c:27-30`) | membench's window only, `BP_BASE`, `BP_SIZE` 0xE000 (`run.c:129`) | yes; no sigbench window |

Each competitor has its board's own peripherals, and sim has the U585's dummies; no benchmark reaches either. Every
competitor runs every benchmark of `common.BENCHMARKS` but Unicorn irqbench (`reference.simulators_of`,
`reference.py:54-56`); sigbench runs only on QEMU `-icount` and Renode until feature 7. Two kinds of build exist: the
gate's (`build.py:228-230`, on the `cpu-only` layer), and the competitor build per target (:231-234, the four of
`BENCH_TARGETS`, :52), of which sim runs the `cpu-only` target's (`sims/sim.py:7`).

### The tests: three shapes
| Shape | Where | Benchmarks | Checks |
|---|---|---|---|
| 1 | `sim-model-cortex-m/tests/benchmarks/` | CoreMark, 19 Embench, 18 membench data, 9 membench-code: 47 | `main.rs:43-158`: three macros, CoreMark's lines in order with its measured-cycles literal (:46), Embench `r0` only with a measured-cycles literal each (:88-108), membench exact lines; `cycles.rs:11-62`, 47 stored; `off.rs:11-74`, the fast path off; no slicing |
| 2 | `sim-model-bench/tests/benchmarks/` | `membench-registers`' 8 | `main.rs:37-65`, a macro; `cycles.rs:7-25`, 8 stored; slicing every 10 000 cycles and seeded (:154-175); `off.rs`, off and sliced off |
| 3 | none in Rust | irqbench's 4 | `./x bench`'s verdict (`common.verdict`, `common.py:139-164`) and `bench/numbers.toml` only |

Beside them, tests of a mechanism on test firmware share the binaries: `code_in_ram.rs` (split at every cycle),
`clocks.rs` (CoreMark at 48 MHz and 120 MHz), `flushes.rs` and `wipes.rs` (on `CpuOnly`, in `sim-model-bench`), and
`u585p.rs`. The harness (`sim-model-cortex-m/tests/benchmarks/harness.rs`) is shared by `#[path]`
(`sim-model-bench/tests/benchmarks/main.rs:17-18`). The gate runs the class `bench` by one target name, `benchmarks`
(`tools/gate/workspace.py:22-23`, `class_args` :190-193), in every crate that has it, in the release profile, each
binary bounded to 180 s (`gate.py:46`, :245); the speed check compares `./x bench`'s numbers with
`bench/numbers.toml`, which holds the 59 and their ELF hashes, and reports rises over 2 % against `main`'s
(`speed.py:41-51`).

## How it works
```text
 build.py's lists ──► ./x bench ──► bench/numbers.toml [elfs]: the list
        │                                        │
        ▼                                        ▼
 the gate's ELFs ──► benchmarks (sim-model-bench) ──► per entry, on BenchMachine:
                       cycles.rs, expected.txt files     whole on, whole off, sliced on and off
```
### One bench machine
- **sim.** `BenchMachine` runs every benchmark, CPU-only ones included. The ELFs don't change: the gate's build links
  every one to the same flash and SRAM, which `BenchMachine` holds as `CpuOnly` does. `build.machine`,
  `BENCH_MACHINE_PARTS`, `reference.CPU_ONLY`, and the per-machine maps go: one runner `bench` (`./x bench-reference`)
  and one `profile` (`./x bench`, the speed check), both on `BenchMachine`; the examples `bench-machine` and
  `bench-machine-profile` are deleted.
- **The gate data's `speed`.** It becomes one table, `[workspace.metadata.gate.speed]` of `package`, `example`, and
  `features`, without a machine key (`Cargo.toml:28-36`). `workspace.speed_data` (`workspace.py:138-154`) reads it as
  one table, `bench.measure` (`bench.py:331-347`) builds its one example, and `bench.measure_all` (:124-131) runs it on
  every benchmark. The gate's bench class needs no change: `class_args` selects `--test benchmarks`, now in one crate.
- **`CpuOnly` stays, for unit tests only** ([Decisions](#decisions), 1): the unit tests of the core
  (`sim-model-cortex-m/tests/unit/`) and the loader's (`sim-model-bench/tests/unit/cpu_only.rs`) keep a chip with no
  models, and it stays `BenchMachine`'s `memories`. No benchmark, runner, speed table, or benchmark test names it. Why:
  once feature 7 gives `BenchMachine` models, `Bus::ENDS_RUNS` (`memory.rs:2112`) and `FRESH`'s emptying
  (:2310-2313) change the core's paths; a unit test of exception entry or of the loader then depends on the bench
  models' state, and the human's reason concerns what a benchmark measures, which a unit test doesn't.
- **`--sim-runner`.** With `CPU_ONLY` gone (`reference.py:44`, used at :546 and :594), `./x bench-reference
  --sim-runner` runs every benchmark of `common.BENCHMARKS` whose ELF equals the reference file's sim entry: the 59,
  and the 65 after feature 7. It accepts a runner on `BenchMachine` only, that is a runner of a tree at 6c or later.
  A runner of an earlier tree runs `CpuOnly`, where `membench-registers`' first access to its block is a bus fault;
  that run fails the verdict's stops and measures nothing. The help texts (`reference.py:588-590`, `x`'s :28-30) say
  so.
- **The competitors.** QEMU, QEMU `-icount`, and Renode already present the one region over membench's and
  sigbench's windows to every benchmark. Unicorn stays as it is, membench's window only: no ELF Unicorn runs reaches
  `0x4041_0000` ([Decisions](#decisions), 3). Flash and SRAM stay each board's: the AN505 has no memory at
  `0x0800_0000` and Renode's L552 has 512 KB and 192 KB, so an identical memory map would need a QEMU board of the
  project's own; the platform layers fix them, and no benchmark's output depends on them.
- **The platform layer's name.** `targets/cpu-only/` names a machine that no benchmark uses; it becomes
  `targets/sim/`, its comment the bench machine's memories ([Decisions](#decisions), 4). Its `memory.ld` is
  unchanged, so no loaded byte changes. The name's sites, each changed to `sim`: `build.TARGET` (`build.py:41`),
  `BENCH_TARGETS` (:52), `sims/sim.py:7`, `runner_adapter`'s `TARGET="cpu-only"` (`reference.py:511`), the comments
  and help texts that say "cpu-only benchmarks" (`reference.py:26`, :502, :589, `x`:30), the comment of
  `targets/unicorn/memory.ld:1` ("the CPU-only machine's layout"), and the seven spike scripts that call
  `build.elf_dir('cpu-only')`: `lean-code/spikes/block-alignment/abv.py:55`, `budget/abv.py:50`,
  `lean-code/ab.py:26`, `nsichneu/abv2.py:52`, and `vectors-and-speed/spikes/byte-reads/cycles.py:47`,
  `longer-blocks/cycles.py:58`, `register-options/cycles.py:33`, which have since left the tree with their milestones'
  directories and stay at `983c36404`, unchanged. The speed table `speed.cpu-only`
  (`Cargo.toml:28`) goes with the per-machine tables. `bench/numbers.toml` and `bench/reference/reference.json` hold
  no target name.

### What the ELFs, expected files, and numbers do
- **No ELF's loaded bytes change**: no memory map, startup, or source changes. `common.elf_hash` (`common.py:75`)
  hashes only loaded segments, so `bench/numbers.toml`'s `[elfs]` and `bench/reference/reference.json`'s `elf` keys
  stay, and the speed check stays comparable with `main`'s file. The renamed layer changes the build's cache key, a
  rebuild of equal ELFs.
- **`expected.txt` files**: unchanged but for their stale comments ([Tests that change](#tests-that-change)), and
  Embench's new one ([The verdict](#the-verdict)).
- **`bench/numbers.toml`**: every window moves, written anew with `./x bench --write`. The check of the rewrite: every
  benchmark's `generated` equal to 583449b5f's (the translator's code depends on the chip only through `Bus<M>`'s
  constants, which are false on both machines, and the fast path's plain ranges, flash and SRAM on both); the Rust
  column of the 51 rising by what the bench machine's route costs; `membench-registers`' eight unchanged, their
  machine the same. [Speed](#speed) states the target.
- **`bench/reference/reference.json`**: sim's entries go stale, since their key holds the runners' hashes
  (`sims/sim.py:27-32`). The competitors' entries stay. The runs on a quiet machine wait for feature 7's, which
  changes the runners again ([Decisions](#decisions), 5).

### One test pattern
#### The list
The benchmarks are `build.py`'s lists, joined in `common.BENCHMARKS` (`common.py:15-16`). The Rust test needs them at
run time. Compared:

| Source | For | Against |
|---|---|---|
| **`bench/numbers.toml`'s `[elfs]`, read at compile time** | exactly `common.BENCHMARKS` in its order (`bench.py:346`), which the speed check holds current in the same gate run (`speed.py:26-38`); no tool changes | the test reads a file of `./x bench`; a new benchmark needs `./x bench --write` first, which it needs anyway |
| a list file `build.py` writes beside the ELFs | the build's own list | a tool change, and `BENCHMARKS` moved from `common.py` into `build.py` |
| a generated Rust table | compile-time names | a generator and a check that it's current: two mechanisms |
| the expected files at run time | the data is there | Embench's 19 have no lines and CoreMark's file names no benchmark; the stored cycles still need a list |
| a Rust list, as today | per-benchmark test names | a second list, checked against the first |

Chosen: `[elfs]` ([Decisions](#decisions), 2). The test includes `bench/numbers.toml` with `include_str!` and reads
`[elfs]` with a reader of its own of the line format `bench.text` writes (`bench.py:196-197`): the line `[elfs]`, then
one line `"<name>" = "<sha256>"` per benchmark, up to the next blank line. The workspace has no TOML crate (`toml`
reaches `Cargo.lock` only through `trybuild`), and the format is one the project writes. A file without `[elfs]`, an
empty list, or a line of the list in another format fails the test, the line named.

Each entry's data, by its name: its stored cycles in one table, `sim-model-bench/tests/benchmarks/cycles.rs`, the
union of today's two (47 and 8, values unchanged) and irqbench's four, first measured here, a baseline as membench's
were; and its lines in its expected file ([The verdict](#the-verdict)). A name of the list without stored cycles fails,
and so does a stored name not in the list. Adding a benchmark is its entry in `build.py`'s list, its lines, its stored
cycles, and `./x bench --write`; no test code.

#### The verdict
`common.verdict`'s rule, one for both: CoreMark's lines in order with no other `ERROR` line; every other benchmark's
output exactly its lines. Embench's port prints one line, `verify_benchmark: %d` of the kernel's own check
(`embench-port/port.c:23`), which no file holds today. Each kernel's `verify_benchmark` at embench-iot 0466a18e
(`sources/manifest.toml` `embench-iot-git`) returns a comparison or 0 and 1, so a correct run prints
`verify_benchmark: 1`. A new `bench/firmware/embench-port/expected.txt` holds that line per kernel, in membench's
format, so that a benchmark with no lines fails in both, where today an Embench kernel is `r0` alone
([Decisions](#decisions), 6).

One rule chooses each benchmark's expected file, in Python and in Rust: the build list the benchmark belongs to.
`common.membench_lines` picks by list membership (`common.py:130-131`: `IRQBENCH`, `SIGBENCH`, else membench's file)
and gains `EMBENCH_KERNELS` and its file. The Rust test has only the names, and every list of `build.py` names its
entries with its list's word, `embench-`, `membench-`, `irqbench-`, and `sigbench-` (`coremark` is CoreMark's file):
it maps that word to the same file, one `include_str!` each. A tool test checks that each list's names carry its word
and no other list's, so the two readings stay one rule. Feature 7 adds sigbench's word and one `include_str!` of
`bench/firmware/sigbench/expected.txt`; Python's branch exists already.

#### The checks
Per entry, on `BenchMachine`, each within twice its stored end:
1. **Whole, fast path on:** `r0` 1, the verdict, the cycles at `BKPT #1`, `#2`, and `#0` equal to the stored ones.
2. **Whole, fast path off** (`without_fast_path`): the same.
3. **Sliced, on:** every 10 000 cycles and at seeded deadlines (6b's `every` and `seeded`), each equal to check 1's
   run in output, `state()`, the chip, and `cycles()`.
4. **Sliced, off:** the same two splits, equal to check 1's run.

These are today's checks of shape 2, given to all 59; slicing and the off splits are new for the 51 and irqbench. Each
check is one `#[test]` that runs the list and fails with every failing entry's first divergence, one line each
([Decisions](#decisions), 7). The four checks share one pool of `std::thread::available_parallelism` threads, a static
of the harness, so that libtest running the four at once runs one pool's worth of runs, not four.

#### Where it lives
One crate's benchmark target: `sim-model-bench`'s `benchmarks`, the bench machine's crate. `harness.rs`,
`code_in_ram.rs`, and `clocks.rs` move there; `sim-model-cortex-m` loses its `[[test]] benchmarks`
(`Cargo.toml:33-36`) and its `tests/benchmarks/`. The tests of a mechanism stay named tests beside the pattern:
`code_in_ram.rs`, `clocks.rs`, `flushes.rs`, and `wipes.rs` on `BenchMachine`; `u585p.rs` on its own chip, since it
tests the fast path's map on 101 plain windows, which is no benchmark's machine.
[testing.md](../../architecture/testing.md)'s "Benchmark test" changes to the one pattern on the bench machine over
the list.

## Public API
None. The machines, runners, and tests are test hardware and tools; `sim_model_bench::cpu_only` keeps its items.

## Tests that decide done
- **The pattern:** each of the 59 passes the four checks, the 55 stored triples unedited; irqbench's four stored.
- **The list:** the test fails on a name of `[elfs]` without stored cycles, on a stored name not in `[elfs]`, and on
  an empty `[elfs]`, each shown once by a scratch edit in the author's worktree, its output in the report.
- **The mechanism tests** on `BenchMachine`, their assertions unedited: `code_ram_loaded`, `code_self_modifying`,
  `coremark_at_48_mhz`, `coremark_at_120_mhz`, the flushes and the wipes; `u585p.rs` unchanged.
- **The tools:** `./x test-tools tools/bench tools/gate` pass; a tool test checks that `common.verdict` and
  `membench_lines` find lines for every benchmark but CoreMark, and one that each build list's names carry its word
  alone ([The verdict](#the-verdict)).
- **Speed:** `bench/numbers.toml` written, `generated` equal to 583449b5f's for all 59, every window within 2 % of
  `main`'s file ([Speed](#speed)).
- `./x gate` passes.

### Tests that change
Each drafted by the author uncommitted, for the human's approval; every assertion of an oracle file keeps its value.
- `sim-model-cortex-m/tests/benchmarks/main.rs`: deleted; its three macros become the pattern, its CoreMark rule the
  verdict, CoreMark's measured-cycles literal (:46, `4_394_319`) and Embench's (:88-108) dropped for the stored end,
  and its doc comment moves to the new `main.rs`.
- `sim-model-cortex-m/tests/benchmarks/cycles.rs`: its 47 entries move, unedited, into the one `cycles.rs`; its
  comment's "on the CPU-only machine" (:3) becomes the bench machine.
- `sim-model-cortex-m/tests/benchmarks/off.rs`: deleted; check 2.
- `sim-model-cortex-m/tests/benchmarks/harness.rs`: moved; the `#[path]` include goes.
- `sim-model-cortex-m/tests/benchmarks/code_in_ram.rs`, `clocks.rs`: moved, `CpuOnly` replaced by `BenchMachine`.
- `sim-model-bench/tests/benchmarks/main.rs`: the `membench!` macro, `REGISTERS`, and the slicing test become the
  pattern; `sliced`, `every`, and `seeded` stay as its helpers.
- `sim-model-bench/tests/benchmarks/cycles.rs`: its 8 entries join the one table, unedited.
- `sim-model-bench/tests/benchmarks/off.rs`: deleted; checks 2 and 4.
- `sim-model-bench/tests/benchmarks/flushes.rs`, `wipes.rs`: `CpuOnly` replaced by `BenchMachine`.
- `bench/firmware/coremark-port/expected.txt:4` and `bench/firmware/membench/expected.txt:5`: the comment's reader,
  `crates/sim-model-cortex-m/tests/benchmarks/`, becomes `sim-model-bench`'s; no line changes.
- `tools/bench/test_machine.py`: deleted, with the machine choice it guards.
- `tools/bench/test_numbers.py:101`: `bench.measure`'s workspace with one `speed` table, without the machine key.
- `tools/bench/test_gates.py:352-366`: `runner_context` and the `--sim-runner` test over `common.BENCHMARKS`, not
  `reference.CPU_ONLY`.
- `sim-model-bench/src/machine.rs:19-34`'s doctest and `lib.rs:1-10`: which benchmarks run where.

## Speed
**What moves.** The 51 benchmarks of `CpuOnly` take `BenchMachine`'s route: their accesses through the helper see 53
targets in place of two. route.md measured the bench machine's frame: the word reads (forms 6 and 7) push three
registers before the route, where `CpuOnly` pushes none
([route.md](../memory-access/route.md#speed)). Generated code stays equal; only the Rust column moves.

**Estimate.** 6b's estimate, before route.md's tree, was 2 % to 4 % of the Rust column. The Rust share of a window is
0.1 % to 0.3 % on Embench, 16 % on CoreMark and `membench-system`, and 23 % to 28 % on `membench-code`'s, so the windows
rise about 0 % on Embench, 0.3 % to 0.6 % on CoreMark, and up to 1.1 % on `membench-code`. Not measured.

**Target.** The milestone's: each window within 2 % of `main`'s file (983c36404), where the speed check's line shows
it, and `generated` equal to 583449b5f's for all 59 ([Decisions](#decisions), 8). The report lists every benchmark's
window rise and Rust rise against both. The room: at 583449b5f the largest window rise against `main` is
`membench-code-packets`' +0.26 %, with CoreMark at +0.22 %, `membench-system-calls` at +0.07 %, and
`embench-wikisort` at +0.01 %; the estimate's 1.1 % on `membench-code` leaves it under 2 %. A benchmark over 2 % is
the human's to decide, never a reason for a second machine.

**The plan.** `./x bench 583449b5f` and `./x bench main` before and after the move, with nothing else changed, and
route.md's [listing check](../memory-access/route.md#the-listing-check) on `profile` built for `BenchMachine`; then
the tests.

## Risks
- `machine.rs:43-228`: the route over 53 windows on every helper access of the 51 ([Speed](#speed)); a rise over the
  estimate goes to the human with its profile.
- `memory.rs:2112`, :2119, `cpu_only.rs:91-109`: equal generated code rests on `Bus::<BenchMachine>::ENDS_RUNS` and
  `READS_CHANGE` being false and the plain ranges being flash and SRAM on both machines; a `generated` difference is a
  finding, not a rewrite.
- `memory.rs:2310-2313`: after feature 7, every benchmark pays what its models cost the chip, `FRESH`'s emptying on
  every bus access and the end bit, where bench-models.md estimated it for `membench-registers` alone; that is this
  feature's point, and feature 7's note is changed to measure all 59.
- `gate.py:46`: one binary now holds every benchmark's four checks, bounded to 180 s. Today's two binaries take about
  1 s together; the off and sliced runs of 59 on the one pool are estimated under 30 s on this host, an estimate, not
  measured, and feature 7's 627 M cycles of mix add a few seconds. The author reports the binary's time from CI's gate
  job (ubuntu-24.04, a 15-minute job, `.github/workflows/gate.yml:22-23`).
- New checks may find faults: slicing of CoreMark, Embench, membench's data and code parts, and irqbench's SVCs has
  never run, nor irqbench with the fast path off. A failure is triaged as a bug of sim, not dropped from the pattern.
- `reference.py:501-512`: `--sim-runner` with a runner of a tree before 6c runs `CpuOnly` and fails at
  `membench-registers` ([One bench machine](#one-bench-machine)); a comparison with an earlier tree's sim takes that
  tree's entries of the reference file instead.

## Mechanisms added, each with what it replaces
- The list from `bench/numbers.toml`'s `[elfs]`, by its own reader: the four Rust lists (`embench!`, two `membench!`,
  `off!`, and `REGISTERS`).
- The one pattern of four checks on one pool: the three shapes.
- Embench's expected lines: the `r0`-only verdict of 19 kernels.
- The one rule of the expected file, by build list: Python's membership and Rust's per-macro files.

## What it deletes
`build.machine`, `BENCH_MACHINE_PARTS`, `reference.CPU_ONLY`, `sims/sim.py`'s per-machine `RUNNERS`, the per-machine
`speed` tables and their parsing, the examples `bench-machine` and `bench-machine-profile`, `sim-model-cortex-m`'s
benchmark target, both `off.rs`, `tools/bench/test_machine.py`, and the comments that put a benchmark on `CpuOnly`
(`build.py:82-84`, `sims/sim.py:1-3`, `bench.py:10`, `x`'s `--sim-runner` text, `Cargo.toml:16-20`).

Feature 7's note changes with it: Decision 7 and For the human 1 (sigbench's tests in files of their own) are
replaced by this pattern, since sigbench's six are entries of the list (dated in
[bench-models.md](bench-models.md#decisions)); "The CPU-only machine and the dummies stay as they are" and the
runners' `build.machine` change go; its Speed measures the 59 on the machine with the sig models.

## Decisions
The human's, 2026-12-14, on the drafted note: every choice of the former "For the human" list as recommended, but 3
and 8, which the answers to the design read replaced the same day:
1. **`CpuOnly`.** Kept for unit tests only, as `BenchMachine`'s memories and the chip of the core's and the loader's
   unit tests; no benchmark names it. Alternative: deleted, its unit tests on `BenchMachine`, which after feature 7
   run on a chip with models.
2. **The list.** `bench/numbers.toml`'s `[elfs]`, current by the speed check. Alternative: a list file that
   `build.py` writes beside the ELFs, a tool change.
3. **Unicorn's window: unchanged**, membench's half only; no mapping of sigbench's half and no test of it. Why: no ELF
   Unicorn runs reaches `0x4041_0000`, and a test of the mapping would run a competitor in the tool tests, against
   the human's rule of 2026-12-14 that no tool test runs one. Replaces the drafted mapping of the whole region with
   sigbench's half refusing (on the design read).
4. **The platform layer's name.** `targets/cpu-only/` renamed `targets/sim/`. Alternative: the name kept, the comment
   fixed.
5. **The reference runs.** sim's stale entries rerun on a quiet machine with feature 7's run, which changes the
   runners again. Alternative: rerun before 6c merges.
6. **Embench's lines.** A new expected file with each kernel's `verify_benchmark: 1`, so every benchmark but CoreMark
   has exact lines. Alternative: Embench stays `r0` alone, and the list carries each benchmark's kind of verdict.
7. **One test per check, the list on a pool.** With no new dependency; `cargo test` can't filter by benchmark.
   Alternative: `libtest-mimic`, a test per entry from the list at run time, a new dev-dependency.
8. **The 2 % target against `main`'s file**, the milestone's, `generated` equal to 583449b5f's, each window's rise
   reported. Why: against today's `main` (983c36404) the largest window rise is `membench-code-packets`' +0.26 %
   (`membench-system-calls` +0.07 %, `embench-wikisort` +0.01 %, CoreMark +0.22 %); the earlier +2.87 % and
   +2.54 % were against the old `main` 087124688, before exceptions. Replaces (on the design read) the target against
   the tip's file and the profiling step before this feature, the first done and the second moot.
9. **The tests that change.** The human agreed the author's patch of the other authors' tests as drafted
   ([Tests that change](#tests-that-change)), every assertion with its value (2026-12-14).
10. **The profile's candidates.** Of the milestone's profile ([profile-report.md](profile-report.md#candidates)), the
    human took two for this feature (2026-12-14): candidate 1, the helpers' refused transfer by a tail call, and
    candidate 6, `execute` and `exited` inline in the run loop. Candidates 2 to 5 are not taken; 3, `FRESH` only where a
    target delivers, is left to feature 7.
11. **The harness's run.** On the diff read's finding 3, the human agreed (2026-12-14) that the moved harness's
    `run_on` takes the stored cycles alone, its bound twice the stored end, on the bench machine without a machine
    parameter; no assertion changes.

## Changes after the design read
1. Re-anchored to 583449b5f (the status line, `Oracle tests:`, Speed, and the `generated` test): the note's first
   anchor, the tree before the rebase onto `main`, left the branch with that rebase; its oracle files are unchanged.
2. Every moved reference re-cited, and every site of the `cpu-only` rename listed, the spike scripts' `elf_dir` calls
   included ([One bench machine](#one-bench-machine)).
3. The gate changes: the gate data's `speed` is one table, read by `workspace.speed_data` and `bench.measure`;
   `test_numbers.py:101` and `test_gates.py:352-366` join the tests that change.
4. `--sim-runner` runs every benchmark of `common.BENCHMARKS` and takes a runner on `BenchMachine` only; an earlier
   tree's runner fails at `membench-registers`.
5. `[elfs]` is read by a reader of its own of `bench.text`'s line format; an empty or unreadable list fails.
6. One rule chooses each benchmark's expected file, by build list, in Python and in Rust; feature 7 adds sigbench's
   word and one `include_str!`.
7. The stale comments of oracle files join the tests that change: `coremark-port/expected.txt:4`,
   `membench/expected.txt:5`, and `cycles.rs:3`.
8. Embench's `verify_benchmark: 1` cites its source, embench-iot 0466a18e, each kernel's `verify_benchmark`.
9. CoreMark's measured-cycles literal (`main.rs:46`) is dropped with Embench's.
10. The four checks share one pool; the "under 30 s" is an estimate on this host, and the time comes from CI.
11. README's 6c row says one machine; the status line no longer says the answers are open.
12. Unicorn keeps its window; its mapping, its test, and its rebuilt runner are gone (Decision 3).
13. Speed's target is the milestone's 2 % against `main`, restated from today's numbers; the profiling step and the
    target against the tip's file are gone (Decision 8).

The human's, 2026-12-14:
- membench-code's rises against `main` (4.75 % to 10.62 %, the slow helper's route over 53 targets) are accepted for
  now; a solution is discussed before the milestone ends (the milestone's [Open](README.md#open)). Why: the cost is
  the bench machine's real memory map, which the CPU-only machine hid; the fix is a route design question.
