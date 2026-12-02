# Feature 6a: the bench peripherals on the competitors, and membench-registers

Status: draft for the design read. Milestone: [memory-access](README.md). Concept: [concept.md](concept.md). The
peripherals' behavior: [bench-board.md](bench-board.md#in-the-memory-access-milestone). The spike this note takes its
mechanisms from: [spikes/bench-peripherals.md](spikes/bench-peripherals.md). Feature 6b,
[bench-peripherals.md](bench-peripherals.md), builds the same peripherals in sim on top of this feature.

Oracle tests: none before this feature. The expected lines it adds to `bench/firmware/membench/expected.txt`, the
checksums QEMU, Renode, and Unicorn agree on, are feature 6b's oracle.

## Goal
`membench-registers`, its kernels and its mix, runs on the four competitors of `./x bench-reference`, each with the
bench peripherals in its own way: QEMU a C device in the pinned build, Renode a C# model, Unicorn callbacks in its
runner, and one source for the peripherals' addresses. Run 1 of the study measures the register weights before the
mix's counts freeze. Nothing of sim changes, so the feature runs beside feature 4 ([process](../../process/README.md),
principle 8). Done when:
- run 1's counts are in [study/runs/README.md](study/runs/README.md), and the human has set the proportions of R1 to R6
  on them ([Question 5](#questions-for-the-human));
- every `membench-registers` ELF builds in both of `tools/bench/build.py`'s builds and passes its verdict on QEMU, QEMU
  `-icount`, Renode, and Unicorn (`./x bench-reference --benchmark <name>`), and the gate's build passes on Unicorn,
  whose layout is the CPU-only machine's;
- the mix's measured shares of events match the proportions within 0.5 points, as feature 2's check does for accesses
  ([membench-data.md](membench-data.md#the-mixes));
- QEMU `-icount` and Renode give the same output in 5 runs of each ELF, polls included
  ([workloads.md](workloads.md#the-competitors), "To verify");
- `./x tools` builds QEMU with the device, and `./x test-tools tools/bench` and `./x gate` pass.

## Public API
None. The bench peripherals are test hardware of the benchmarks, not models a user writes against.

## Interfaces
Between the firmware, the tools, and the competitors; each is new:
- **The address source.** Each platform layer's `bench/firmware/targets/<target>/memory.ld` defines one symbol,
  `bench_peripherals`, the base of the bench peripherals' window: `0x4000_0000` on `cpu-only` and `unicorn`,
  `0x4040_0000` on `qemu-an505` and `renode-l552`, where the boards have nothing (the spike's table). The peripherals
  sit at bench-board.md's offsets from it: `BenchFlag` +0x1000, `BenchCounter` +0x2000, `BenchFifo` +0x3000,
  `BenchPort` +0x4000, the second `BenchPort` +0xD000 ([Question 1](#questions-for-the-human)).
- **The firmware's view.** `bench/firmware/membench/bench_regs.h` declares `extern char bench_peripherals[]` and one
  `volatile` register struct per peripheral at its offset. It replaces bench-board.md's `bench_plat.h`, which doesn't
  exist yet.
- **The C model.** `tools/bench/peripherals/bench_peripherals.h`: one state struct of the five peripherals, `bp_read`
  and `bp_write` taking the peripheral, the word's offset, and the time as a count of `PCLK` cycles; no dependency, so
  QEMU and Unicorn share it, as the spike's `bench_model.h`.
- **The QEMU device.** `tools/bench/peripherals/qemu-bench-peripherals.c`, GPL-2.0-or-later as QEMU, a `TYPE_DEVICE`
  without a bus named `bench-peripherals`, with one property `base`; its `realize` maps the five 4 KB windows into the
  system memory.
- **The Renode model.** `tools/bench/peripherals/BenchPeripherals.cs`: one `IDoubleWordPeripheral` per peripheral, a
  `switch` per offset as the C model, the C model's twin.
- **The Unicorn runner.** `tools/bench/unicorn/run.c` takes the base as a fifth argument and maps the five windows with
  `uc_mmio_map` into the C model.
- **The tools.** `x`'s `build_qemu` and `build_bench_unicorn`, the three adapters in `tools/bench/sims/`, and
  `tools/bench/build.py`'s `MEMBENCH_PARTS`, as [How it works](#how-it-works) says.

## What each item becomes
| Today | Becomes |
|---|---|
| `build_qemu` (x:476-497): the archive configured and built as it is; its VERSION the archive's version | the device and the C model copied into `hw/misc/` and one line added to its `meson.build` before `configure`; the VERSION `11.1.2 bench-peripherals <sha256>` of the two files |
| `build_bench_unicorn`, `bench_unicorn_stamp` (x:549-572): the stamp hashes `run.c` | the stamp hashes `run.c` and the C model |
| `tools/bench/sims/qemu.py`'s `command` | adds `-device bench-peripherals,base=<bench_peripherals>`, the symbol read from the ELF (`core.symbol`); `qemu_icount.py` inherits it |
| `tools/bench/sims/renode.py`'s `command`, `key_parts` | `run.resc` includes `BenchPeripherals.cs` and adds the five peripherals at the ELF's base with `machine LoadPlatformDescriptionFromString`; the key hashes the `.cs` |
| `tools/bench/sims/unicorn.py`'s `command` | passes the base, as it passes `bench_out` |
| `MEMBENCH_PARTS`, `BENCH_MEMBENCH_SCALE` (build.py:39-58) | a `registers` part; the competitor build's scale per part, since Renode bounds `registers` ([Speed](#speed)) |
| `expected.txt` | the lines of `membench-registers-*` and `membench-registers` |
| bench-board.md's "addresses are the platform layer's (`bench_plat.h`)" | the platform layer's `memory.ld` symbol; the behavior this note fixes ([Behavior the models share](#behavior-the-models-share)) |
| `env/Containerfile`, `env/versions.toml` | unchanged ([Question 3](#questions-for-the-human)); `env/README.md`'s "Native builds" names the device |

## How it works
```text
 memory.ld: bench_peripherals ──► firmware (bench_regs.h) ──► ELF symbol
                                                                 │ core.symbol
               ┌─────────────────────────┬───────────────────────┼──────────────────────┐
               ▼                         ▼                       ▼                      ▼
   qemu.py: -device base=      renode.py: .resc, .cs     unicorn.py: argument     sim (6b): a test
   bench-peripherals.c ─┐      BenchPeripherals.cs        run.c: uc_mmio_map
                        └──────► bench_peripherals.h ◄──────────┘
```
- **One source for the addresses.** The linker places the window, so the firmware's code is the same instructions on
  every platform: each register's address is the symbol plus a constant, loaded by relocation. With a `#define`
  per platform, `0x4000_0000` and `0x4040_0000` take different encodings, and the kernels' instructions would differ
  between sim and QEMU. Each adapter reads the symbol from the ELF it runs, so an ELF and its competitor's window can't
  disagree.
- **The QEMU device in the pinned build.** `env/versions.toml` keeps pinning QEMU's archive; the device is a source of
  this repository that `./x tools` adds to it, as the spike's `build.sh` does. `build_qemu` builds in its scratch tree
  as today, so a change of the device rebuilds QEMU whole, about 5 minutes ([Question 2](#questions-for-the-human)).
  The stamp holds the device's hash, so a checkout with another device rebuilds; the adapter's key hashes the binary
  already, so `./x bench-reference` runs every QEMU entry again after a change. No board file of QEMU changes:
  `-device` adds the device to `mps2-an505`, and a Secure access reaches it without a PPC or MPC (the spike). Its
  `MemoryRegionOps` take 4-byte accesses only. Without `-device` the binary behaves as the archive's, so the ISA
  vectors' QEMU oracle is unchanged.
- **Renode.** The `.resc` that `renode.py` writes per run includes the `.cs`, which Renode 1.17.0 compiles at each
  start: 3 s outside the window. The adapter key hashes the `.cs`; the `.repl` stays the platform's, and the five
  peripherals' lines come from the ELF's base, which the key covers through the ELF's hash.
- **Unicorn.** Five `uc_mmio_map` windows into the C model, 15 ns over a RAM access (the spike).
- **Time.** The models compute every time-dependent value from the count of `PCLK` cycles at the access, 80 MHz, so
  no model schedules an event: QEMU from `qemu_clock_get_ns(QEMU_CLOCK_VIRTUAL)` (1 ns an instruction under
  `-icount shift=0`, the host's time without it), Renode from its machine's elapsed virtual time, and Unicorn, which
  has no clock, from its model's own count of accesses ([Question 4](#questions-for-the-human)). Polls differ between
  simulators, since guest time does; a checksum covers only values that hold on every simulator.
- **The kernels** are written by a fresh agent from the report's [register kernels](study/report.md#membench-registers)
  and bench-board.md, as feature 2's were (workloads.md, "The benchmarks"); that agent works beside this feature. This
  feature's author integrates them: `MEMBENCH_PARTS["registers"]` with R1 to R6 (`poll`, `timebase`, `status`,
  `items`, `writes`, `config`), the mix `main_registers.c`, the tests, and the tools, and doesn't change what a kernel
  does. The code rules are feature 2's; a kernel makes only word accesses to a register, and prints its checksum line
  and, where it polls with time, a polls line ([Question 6](#questions-for-the-human)).
- **The mix.** The report's proportions count events, not accesses: a poll loop counts once whatever its iterations.
  The repeat counts follow feature 2's method with events in place of accesses: each kernel's events per call from the
  plugin's site counts on QEMU `-icount` (a poll loop's entries, every other register access one event), then count =
  proportion x the target total / events per call. The counts freeze after run 1.
- **Run 1** of [the weights that need runs](study/report.md#weights-that-need-runs), study code beside runs 2 and 3 in
  `study/runs/zephyr/`, run as they are (`uv run --no-project python -I .../runs.py all zephyr`): Zephyr samples in
  their main use, a UART echo and a timer-driven periodic task, not timer tests, on QEMU's `mps2-an521` with the
  spike's plugin and `execs=on`, the window between the triggers after a warm-up. The author first checks that the
  plugin's counts hold on `mps2-an521` (the spike's three checks). Each register site in the window is classified by
  the context of facts §1 (poll, time base, ISR status, data path, periodic, setup) into R1 to R6; the counts give
  register accesses per event, the polls per poll loop, and the time base's share. It needs nothing of the
  bench peripherals, so it comes first, and its polls per event set the `DELAY` of R1's polls.
- **The expected checksums** come from the competitor build on QEMU, QEMU `-icount`, Renode, and Unicorn, the values
  all four agree on, as feature 2's; a gate-scale run on Unicorn confirms the gate's build prints the same.

## Behavior the models share
bench-board.md leaves these open; three implementations (C, C#, and 6b's Rust) must agree, so this note fixes them and
the author moves them into bench-board.md:
- A register is a 32-bit word; an offset that names no register reads 0 and ignores a write. A narrower access is a
  bus fault on QEMU and in sim; Renode ignores it. No kernel makes one.
- `BenchFlag`: `DELAY` keeps bits 24:0, and 0 sets `F` at `START`. `START` clears `F` and `AUX` and sets all nine
  `DELAY` cycles later. A W1C write clears the written bits that are set; a bit not yet set stays pending.
- `BenchCounter`: while `EN`, `VALUE` counts down from `RELOAD` to 0 and reloads, one step per `PCLK` cycle since the
  last write of `RELOAD` or `EN`; while not, it holds. `WRAP` sets at a reload and a read that returns it set clears it.
  `UP` is the `PCLK` cycles since reset, modulo 2^32.
- `BenchFifo`: only `READY` acts. While set, each `RX` read returns the next item of a 32-bit counting sequence from 0,
  and `STATUS` reads `0x101` (`NE`, level 1); while clear, `RX` and `STATUS` read 0. `TX` is ignored, since there is no
  wire. `SRC`, `IE`, `DMAEN`, and `WIRE` are stored and act on nothing ([Question 1](#questions-for-the-human)).
- `BenchPort`: `OUT` keeps bits 15:0; `SETCLR` sets, then clears, so a clear wins; `CFG0` to `CFG5` store 32 bits.
  `SETCLR` reads 0.

## Tests that decide "done"
- Each `membench-registers` ELF passes its verdict on the four competitors in the competitor build, and the gate's
  build on Unicorn; `./x bench-reference --benchmark <name>` writes its entries.
- Repeatability: 5 runs of each ELF on QEMU `-icount` and on Renode give byte-identical outputs, polls lines included.
- The mix's measured events match its counts within 0.1 %, and each share is within 0.5 points of its proportion.
- Once, in the feature's report (`bench-peripherals-report.md` in this directory): each checksum line changed by one bit
  fails its verdict; one behavior of the C model changed in a build for the test (the counting sequence starting at 1)
  changes the checksums on QEMU and Unicorn, and the same change in the C# on Renode; per competitor, the model's
  access counts equal the firmware's for one kernel, as the spike's; each kernel's disassembly shows the register
  accesses its patterns name (a status read then a W1C write in `status`, a base in a register over two instances in
  `config`).
- Run 1's three plugin checks on `mps2-an521`: two identical runs, every site's bytes against its executions, and the
  whole run's total against `libmem.so`'s.
- `./x test-tools tools/bench` passes. No tool test is added: a stale QEMU without the device fails loudly
  (`-device` unknown), and a stale model changes a checksum.

## Speed
A register access costs about 0.75 µs on Renode, 0.12 µs on QEMU, and 0.03 µs on Unicorn (the spike, on a loaded
machine). Renode bounds the competitor build: at 10 M register accesses an ELF takes about 7.5 s there, while
`MEMBENCH_SCALE` 600 of a kernel sized like feature 2's (about 4 M cycles in the gate's build) would take minutes,
over the 600 s timeout for a mix. So `registers` gets its own competitor scale, set so that its largest ELF makes about
10 M register accesses. The gate's build stays within a few million cycles. Nothing of sim's speed changes.

## Risks
- QEMU and Unicorn share one C model, so their agreement checks the tools, not the model; only Renode's C# is an
  independent twin, and 6b's Rust a third. A behavior misread alike in two of them passes.
- Renode's virtual time may advance only at its synchronization points, not per instruction: a poll would see time
  stand still for a quantum and poll more. The checksum holds; the polls per event grow. The author checks it and, if
  so, reads the CPU's executed instructions instead.
- Unicorn's time is its model's access count, not guest time; its numbers with time say so.
- Run 1 runs on CMSDK peripherals, not STM32 ones, and on one RTOS: its counts per event may not carry to other
  drivers. The report marks them **[M]** for Zephyr only.
- A rebuild of QEMU after each device change costs about 5 minutes; while writing the device, the author builds in a
  kept tree in its scratchpad, as the spike's `build.sh` did.
- Every `./x bench-reference` entry of QEMU runs again once, since its binary changes.

## Mechanisms added, each with what it replaces
- The `bench_peripherals` symbol: none (bench-board.md's `bench_plat.h` was never built).
- The C model, the QEMU device, the C# model, Unicorn's windows: none; the spike's study code stays where it is.
- The device in `build_qemu` and its stamp: the archive's version as the stamp.
- The mix's counts by events: none; feature 2's counts by accesses stay for its parts.

## What it deletes
Nothing.

## Questions for the human
1. **What is built of the bench board.** bench-board.md's set includes `BenchMarker`; the membench firmware ends and
   triggers with `BKPT` and reports through `bench_out` (`bench/firmware/common/bench.h`), which do its work on every
   simulator. `BenchFifo`'s source, interrupt, DMA, and wire bits have no kernel. Recommended: no `BenchMarker`; the
   FIFO's bits other than `READY` stored without behavior, as [above](#behavior-the-models-share). Why: one mechanism
   per concept, and no behavior without a kernel that reaches it.
2. **QEMU's build tree.** A scratch tree per build (today's), about 5 minutes per device change; or a kept tree under
   `~/.cache/sim-dev/native/`, seconds per change. Recommended: the scratch tree. Why: the device changes rarely once
   built, a kept tree is state that can go stale, and the author's own iterations use a kept tree in its scratchpad.
3. **The container's QEMU.** `env/Containerfile` builds QEMU too (Containerfile:57-61), used by the study's runs.
   Recommended: unchanged, without the device. Why: nothing in the container runs the bench peripherals; the image's
   hash and rebuild stay as they are.
4. **Time on Unicorn.** Unicorn has no clock ([workloads.md](workloads.md#the-competitors): "no clock"). Options: its
   model's count of accesses as `PCLK` cycles; a block hook that counts instructions, which slows every benchmark on
   Unicorn; or no time kernels on Unicorn. Recommended: the access count. Why: every kernel and the mix then run on all
   four, the checksums agree by construction of what they cover, and Unicorn's other numbers stay as they are.
5. **Run 1 into the proportions.** R1 to R6 are site contexts of 15 projects **[S]**; run 1 measures Zephyr per event
   **[M]**. Recommended: the author reports both side by side, and the human sets the proportions before the mix's
   counts freeze, as the report's Decision 6 had runs 2 and 3 settle theirs. Why: one RTOS's samples may move the time
   base far from what 15 projects' sources show, and that choice is the human's.
6. **The polls of a time kernel.** workloads.md compares wall time per poll, with the number of polls beside it.
   Recommended: a kernel that polls with time prints a second line `polls: <n>`, and `expected.txt` writes it as
   `polls: *`, which `common.verdict` and the Rust benchmark test accept for any number; `./x bench-reference` keeps
   the number with the entry. Why: the checksum stays independent of timing, and the count comes from the run that is
   timed.
