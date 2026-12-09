# Spike: the bench peripherals on QEMU, Renode, and Unicorn

Status: the spike before [feature 6](../README.md)'s design note. Feature 6 has to give each competitor the bench
peripherals in its own way ([workloads.md](../workloads.md#the-competitors)): QEMU a C device, Renode a C# model
loaded with the platform, and Unicorn callbacks in its C runner. This spike tried each of the three with a minimal
`BenchFifo` (with its `READY` bit) and one `BenchPort` of [bench-board.md](../bench-board.md). It measured four
things: whether every access reaches the model, the cost per access, the repeatability, and the build effort. Study
code: [bench-peripherals/](bench-peripherals/). Nothing in `env/`, `tools/`, or `./x` changed.

## Short answer
- **All three work, on the first build.** On every competitor the model's own counts equal the firmware's,
  5 n + 1 accesses for n rounds, in every run. The checksum of the values read is the same on all
  three.
- **The cost per access of the model against the same loop on RAM** (the slope over two sizes, best of 5 runs):

  | | QEMU | QEMU `-icount` | Renode | Unicorn |
  |---|---:|---:|---:|---:|
  | peripheral access | 120 ns | 142 ns | 755 ns | 29 ns |
  | RAM access, the same code | 2.7 ns | 2.4 ns | 6.7 ns | 13.7 ns |
  | ratio | 45 | 59 | 113 | 2.1 |

- **Repeatable:** QEMU `-icount` and Renode give the same guest-visible values in all 5 runs: the checksum, the
  polls, and SysTick's ticks over the loop. Plain QEMU's ticks differ in every run. The wall time's spread comes from
  the machine, not from the simulator (see [Repeatability](#repeatability)).
- **The build effort:**
  - QEMU: one new file and one meson line, with no board change, but a full QEMU build: 4 min 46 s with 4 jobs.
  - Renode: no build step, but each start compiles the C#, which adds 3 s outside the window.
  - Unicorn: 23 lines in the runner's copy, compiled in 0.2 s.

## 1. What was built
| Part | File | Lines | How the competitor gets it |
|---|---|---:|---|
| The model in C | [model/bench_model.h](bench-peripherals/model/bench_model.h) | 71 | shared by QEMU and Unicorn; no dependencies |
| QEMU device | [qemu/bench-spike.c](bench-peripherals/qemu/bench-spike.c) | 90 | `-device bench-spike,fifo=A,port=B` |
| QEMU build | [qemu/build.sh](bench-peripherals/qemu/build.sh) | 20 | the pinned archive, two files copied, one meson line |
| Renode model | [renode/BenchSpike.cs](bench-peripherals/renode/BenchSpike.cs) | 112 | `include @BenchSpike.cs` in the `.resc` |
| Unicorn runner | [unicorn/run.c](bench-peripherals/unicorn/run.c) | 145 | a copy of `tools/bench/unicorn/run.c`, 23 lines more |
| Firmware | [firmware/benchport.c](bench-peripherals/firmware/benchport.c) | 89 | one source; a `bench_plat.h` per platform |
| Runs | [run.py](bench-peripherals/run.py), [measure.sh](bench-peripherals/measure.sh) | 138 | `tools/bench/core.py`'s `measure`, imported |

The model: `BenchFifo` `CTRL`, `PERIOD`, `RX`, and `STATUS`, with `READY` (bit 4). While `READY` is set, `RX`
returns the counting sequence from 0 and `STATUS.NE` reads 1. `TX` does nothing, since the spike has no wire. The
`BenchPort` has `OUT` (16 pins), `SETCLR`, and `CFG0` to `CFG5`. The model counts every access by block, word, and
direction. A write to `BenchFifo` + `0xFFC`, a spike-only register that the model doesn't count, prints the counts.

- **QEMU:** a `TYPE_DEVICE` without a bus, as `generic-loader` is. So `-device` adds it to any machine, and its
  `realize` maps the two 4 KB regions into the system memory at the addresses of its properties. `mps2-tz.c` stays
  unchanged. A Secure access from the firmware reaches it at `0x4040_3000` without a PPC or an MPC in the way.
  The property `lockless=on` maps the regions without the BQL (`memory_region_enable_lockless_io`).
- **Renode:** one `IDoubleWordPeripheral` of `0x2000` bytes, the FIFO block and then the port block. It is a switch,
  not the register framework, as the C model is. The spike's `.repl` adds it to `stm32l552-bench.repl` with `using`.
  The `.resc` includes the `.cs`, which Renode 1.17.0's portable release compiles at run time.
- **Unicorn:** two `uc_mmio_map` regions, each with a read and a write callback into the shared C model.

Addresses (each platform's `bench_plat.h`):

| Platform | `BenchFifo` | `BenchPort` | Why |
|---|---|---|---|
| QEMU `mps2-an505` | `0x4040_3000` | `0x4040_4000` | the SSE-200 and the FPGA use `0x4000_0000` to `0x4030_2FFF`; nothing at `0x4040_xxxx` |
| Renode STM32L552 | `0x4040_3000` | `0x4040_4000` | the L552 has its watchdog at `0x4000_3000`; nothing at `0x4040_xxxx` |
| Unicorn | `0x4000_3000` | `0x4000_4000` | bench-board.md's own; the runner maps nothing there |

The second `BenchPort`, at `0x4040_D000` on QEMU and Renode, falls into the same free range.

The firmware runs n rounds between the triggers. Each round does five accesses: an `OUT` write, a `SETCLR` write,
an `OUT` read, a poll of `STATUS.NE`, and an `RX` read. It mixes what it reads into a checksum, and its verdict is
that checksum against the model's expected value. SysTick's current value is read before and after the loop. The RAM
build runs the same function (`noipa`, so the instructions are identical) over two blocks of RAM.

## 2. Results
Each competitor's runs were made one at a time, pinned to CPUs 8 and 10 (two physical cores, not those of
`./x bench-reference`). The time is the window between `BKPT #1` and `BKPT #2`, as `./x bench-reference` takes it.
Other agents' builds, tests, and benchmarks ran meanwhile, at a load of 8 to 19 on 16 threads. The times are
rough.

### Every access reaches the model
| | QEMU | QEMU `-icount` | Renode | Unicorn |
|---|---|---|---|---|
| model's counts = firmware's | 20 of 20 runs | 10 of 10 | 10 of 10 | 10 of 10 |
| accesses per run, the model's count | 1 000 001 and 10 000 001 | the same | 100 001 and 1 000 001 | 1 500 001 and 15 000 001 |
| checksum | `a1e097e0` (n = 200 000), `4cafc2c0` (n = 2 000 000) | the same | `a1e097e0` (200 000) | |
| RAM build: model accesses | 0 | 0 | 0 | 0 |

The checksum of n = 200 000 is `a1e097e0` on QEMU, QEMU `-icount`, and Renode. Unicorn ran other sizes. Its
checksum of n = 1 000 000, `6f904a60`, equals QEMU's of the same n in the calibration runs. Each poll took one
read, as `READY` promises.

### Cost per access
Best of 5 runs at each of two sizes. The slope is (t(large) - t(small)) / (5 (n large - n small)). It includes the
loop's other 7 instructions per round on both builds, so the difference of the two rows is the model's cost.

| Competitor | Mode | n small, best | n large, best | per access (slope) |
|---|---|---|---|---:|
| QEMU | model | 200 000: 0.120 s | 2 000 000: 1.204 s | 120 ns |
| QEMU | RAM | 2 000 000: 0.031 s | 20 000 000: 0.274 s | 2.7 ns |
| QEMU `-icount` | model | 200 000: 0.134 s | 2 000 000: 1.411 s | 142 ns |
| QEMU `-icount` | RAM | 2 000 000: 0.024 s | 20 000 000: 0.236 s | 2.4 ns |
| Renode | model | 20 000: 0.139 s | 200 000: 0.819 s | 755 ns |
| Renode | RAM | 200 000: 0.019 s | 2 000 000: 0.080 s | 6.7 ns |
| Unicorn | model | 300 000: 0.046 s | 3 000 000: 0.438 s | 29 ns |
| Unicorn | RAM | 300 000: 0.019 s | 3 000 000: 0.203 s | 13.7 ns |

- **QEMU:** an access to an I/O region leaves the translated code through the slow path to the device's callback.
  That costs about 120 ns, 45 times a RAM access.
  - `-icount` costs the same. 20 interleaved runs of n = 2 000 000 gave 1.25 to 1.31 s for each of plain QEMU,
    `-icount`, and both with `lockless=on`.
  - After the first two rounds, all four configurations moved to 2.6 to 2.75 s together, a change of the machine.
  - The BQL costs nothing measurable with one vCPU. The first matrix's slower `lockless` rows (2.16 s and more)
    were the machine too.
- **Renode:** the path from tlib to C# costs about 0.75 µs per access. At a load of 15, a calibration run measured
  2.6 µs. Renode is the most sensitive of the three to the load.
- **Unicorn:** `uc_mmio_map` adds only about 15 ns over its RAM access. Its RAM access is already slow, so the
  ratio is 2.

### Repeatability
5 runs per size and mode:

| | checksum, polls | SysTick ticks over the loop | wall time spread (max / min - 1) |
|---|---|---|---|
| QEMU `-icount` | identical | identical: 56 000, 560 000 (model); 560 000, 5 600 000 (RAM) | model 124 %, 89 %; RAM 35 %, 4.4 % |
| Renode | identical | identical: 2 800, 28 000 (model); 28 000, 280 000 (RAM) | model 21 %, 31 %; RAM 49 %, 9.9 % |
| QEMU, for comparison | identical | different in every run: 2 415 698 to 2 599 131 at n = 200 000 | model 8.3 %, 2.9 %; RAM 18 %, 34 % |
| Unicorn | identical | no SysTick (0) | model 4.3 %, 5.2 %; RAM 13 %, 8.9 % |

- On QEMU `-icount` and Renode, guest time is a function of the instructions alone. SysTick counts 0.28 (QEMU) and
  0.14 (Renode) ticks per round in both builds, so guest time charges nothing for a peripheral access.
- The wall-time spreads follow the machine. On a quiet machine, `./x bench-reference`'s best of 3 holds for them as
  for the other benchmarks. The `-icount` model rows' 89 % and 124 % are the same 1.25 to 2.7 s step as in the
  interleaved runs.
- `READY` involves no time, so this run shows only that nothing else varies. Registers whose values depend on time
  (`BenchFlag`, `BenchCounter`) were not tried.

### Building each
| | QEMU | Renode | Unicorn |
|---|---|---|---|
| steps | unpack, copy 2 files, append 1 meson line, `configure` with `x`'s `QEMU_FLAGS`, `make`, `make install` | none: the `.resc` includes the `.cs` | one `cc` command, as `x`'s `build_bench_unicorn` |
| time | 4 min 46 s wall (4 jobs, `nice 19`, 779 s user CPU, load about 15); after a change of the device, 4.5 to 8 s (`ninja`, the tree kept) | 2.9 s for a Renode start without the include, 5.9 s with it: 3 s per start, every start, outside the window | 0.17 s |
| size | build tree 1.6 GB, install 473 MB; `qemu-system-arm` 99.25 MB, 89 KB more than `./x tools`' | the `.cs` only | runner 4.2 MB, as the original |

QEMU was built natively, as `./x tools` builds it, not in the dev container. The host has QEMU's build
dependencies, and a container build links Debian's libraries, which the host can't load. The binary had to be
comparable with the `qemu-system-arm` that `./x bench-reference` runs. Nothing failed. The device compiled on the
first build; the `lockless` property was added afterwards.

## 3. What feature 6 should take
- **QEMU:** the device as a `TYPE_DEVICE` that `-device` adds with its addresses as properties. The board needs no
  patch, and one device serves every machine. The adapter (`tools/bench/sims/qemu.py`) passes the addresses, so they
  and `bench_plat.h` need one source. `lockless` isn't needed.
- **QEMU's build:** `build_qemu`, the only QEMU build since the image dropped its own (612d996ff), copies the device
  into `hw/misc/` and adds its meson line before `configure`. The stamp has to include the device's hash. With `x`'s
  scratch build tree, every change of a model rebuilds QEMU, about 5 minutes. A kept tree rebuilds it in seconds. Feature 6 decides which.
- **One C model** serves QEMU and Unicorn, as `bench_model.h` does here. Renode needs a C# twin. The checksum that
  QEMU, Renode, and Unicorn agree on (workloads.md) is the check that the twins agree.
- **Renode:** the `.resc` includes the `.cs` and a `.repl` adds the peripheral. The 3 s compile is outside the window,
  so `./x bench-reference`'s numbers don't see it, but each run's start does. The adapter's key has to hash the
  `.cs` and the `.repl`.
- **Unicorn:** `uc_mmio_map`, in the runner that `./x tools` already builds.
- **Sizes:** a peripheral access costs about 0.75 µs on Renode, 0.12 µs on QEMU, and 0.03 µs on Unicorn.
  `membench-registers`' competitor build is bounded by Renode: 10 M accesses take about 7.5 s there.
- **Counts:** the model-side counts were the check of this spike. The benchmark needs only the checksum. A count
  printed at exit could stay as a check of the models, for a test, and is cheap.
- **The verification that workloads.md asks for:** QEMU `-icount` and Renode give repeatable guest-visible values.
  This holds for registers without time. With time, it has to be checked again.

## 4. Open points
- BP-Q1: registers whose values depend on time (`BenchFlag`, `BenchCounter`, the FIFO's source), and how each
  competitor gives the time: QEMU's virtual clock, Renode's virtual time, and Unicorn's lack of a clock. This spike
  had none.
- BP-Q2: Renode could load a precompiled assembly instead of compiling the `.cs` at each start. Not tried: the
  portable release has no .NET SDK.
- BP-Q3: Renode's register framework (`BasicDoubleWordPeripheral`) against the plain switch: the cost difference
  wasn't measured.
- BP-Q4: the costs were measured on a loaded machine. `./x bench-reference` gives the quiet-machine numbers once
  `membench-registers` runs there.

## Reproduce
From the repository root, with `S` a scratch directory and `P=specs/planned/memory-access/spikes/bench-peripherals`:
```sh
$P/qemu/build.sh $S 4                     # QEMU with the device, into $S/qemu-install
U=~/.cache/sim-dev/native/unicorn
mkdir -p $S/unicorn && cc -O2 -std=c11 -Wall -Wextra -Werror -I$U/include -I$P/model $P/unicorn/run.c \
    $U/lib/libunicorn.a -lpthread -lm -o $S/unicorn/run
$P/measure.sh $S                          # every row of section 2, into $S/results.jsonl
# one configuration: build an ELF, then 5 runs
$P/firmware/build.sh qemu-an505 2000000 mmio $S/q.elf
uv run --no-project python -I $P/run.py qemu-icount mmio $S/q.elf $S/runs --qemu $S/qemu-install/bin/qemu-system-arm
```
Renode needs no build. `run.py` writes the `.resc` and the `.repl` of each run and starts Renode and GDB as
`tools/bench/sims/renode.py` does.

## Commits not kept
The commit this note names that neither main nor memory-access holds (612d996ff) was a prototype, spike, baseline, or
state before a rebase; it wasn't kept, and the numbers here stand.
