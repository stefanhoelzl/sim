# Feature 6a: the bench peripherals on the competitors, and membench-registers

Status: built (ad48561f0). Milestone: [memory-access](README.md). Concept: [concept.md](concept.md). The
peripherals' behavior: [bench-board.md](bench-board.md#in-the-memory-access-milestone). The spike this note takes its
mechanisms from: [spikes/bench-peripherals.md](spikes/bench-peripherals.md). Feature 6b,
[bench-peripherals.md](bench-peripherals.md), builds the same peripherals in sim on top of this feature.

Oracle tests: none before this feature. The expected lines it adds to `bench/firmware/membench/expected.txt`, the
checksums and polls QEMU, Renode, and Unicorn agree on, are feature 6b's oracle.

## Goal
`membench-registers`, its kernels and its mix, runs on the four competitors of `./x bench-reference`, each with the
bench peripherals of one C model at one fixed base: QEMU through a device in the pinned build, Renode through a C#
peripheral that calls the model as a native library, and Unicorn through callbacks in its runner. Run 1 of the study
measures the register weights before the mix's counts freeze. Nothing of sim changes, so the feature runs beside
feature 4 ([process](../../process/README.md), principle 8). Done when:
- run 1's counts are in [study/runs/README.md](study/runs/README.md), and the human has set the proportions of R1 to R6
  on them ([Decisions](#decisions));
- every `membench-registers` ELF builds in both of `tools/bench/build.py`'s builds and passes its verdict on QEMU, QEMU
  `-icount`, Renode, and Unicorn (`./x bench-reference --benchmark <name>`), polls lines included, and the gate's build
  passes on Unicorn, whose layout is the CPU-only machine's;
- the mix's measured shares of events match the proportions within 0.5 points, as feature 2's check does for accesses
  ([membench-data.md](membench-data.md#the-mixes));
- QEMU `-icount` and Renode give the same output in 5 runs of each ELF, polls included
  ([workloads.md](workloads.md#the-competitors), "To verify");
- `./x tools` builds QEMU with the device and the model's library, and `./x test-tools tools/bench` and `./x gate`
  pass.

## Public API
None. The bench peripherals are test hardware of the benchmarks, not models a user writes against.

## Interfaces
Between the firmware, the tools, and the competitors; each is new:
- **The fixed base.** The bench peripherals' window starts at `0x4040_0000` on every platform: QEMU's `mps2-an505`,
  Renode's STM32L552, Unicorn, and sim's bench machine (6b). The peripherals sit at bench-board.md's offsets from it:
  `BenchFlag` +0x1000, `BenchCounter` +0x2000, `BenchFifo` +0x3000, `BenchPort` +0x4000, the second `BenchPort`
  +0xD000. The window up to `0x4040_DFFF` is free on every platform: the spike's table finds nothing at `0x4040_xxxx`
  on `mps2-an505` (whose SSE-200 and FPGA end at `0x4030_2FFF`) or on the L552, and the Unicorn runner and sim's
  machine map only flash and SRAM.
- **The firmware's view.** `bench/firmware/membench/bench_regs.h` defines the base as a constant and one `volatile`
  register struct per peripheral at its offset. It replaces bench-board.md's earlier `bench_plat.h`, never built.
  No `memory.ld` changes, and no linker symbol names the window.
- **The C model.** `tools/bench/peripherals/bench_peripherals.h` and `.c`, with no dependency, so QEMU, Unicorn, and
  Renode share it, as the spike's `bench_model.h`. Its API is four functions on one state, the five peripherals and
  their clock: `struct bp *bp_create(void)`, the state at reset; `void bp_reset(struct bp *)`, the state back at
  reset in place, the count 0, for a simulator's reset of the machine (the diff read: Renode's `Reset` called
  `bp_create` and leaked the old state); `int bp_read(struct bp *, uint32_t offset, uint32_t *value)`; and
  `int bp_write(struct bp *, uint32_t offset, uint32_t value)`. Each takes a word's offset from the fixed base, finds
  the peripheral from the offset's 4 KB block, and returns 0, or `BP_UNMAPPED` for an offset outside the five blocks,
  which it doesn't count as an access. The test seam `struct bp *bp_create_at(uint64_t count)` makes the state at
  reset with the count at `count`; `bp_create` calls it with 0, and only the C model's test calls it otherwise, as
  6b's `BenchPeripherals::at`.
- **An unmapped offset** is a bus error on every emulator, and the run fails at it: QEMU's device returns
  `MEMTX_DECODE_ERROR` from its `read_with_attrs` and `write_with_attrs`, which the core takes as a BusFault, escalated
  to HardFault, which the trigger handler reports as a fault; Unicorn's callback calls `uc_emu_stop` and the runner
  exits with an error that names the address; Renode's peripheral takes its own error path, a `this.Log` at
  `LogLevel.Error` and a pause of the machine, so the adapter sees no `BKPT #0` and fails the run. In sim the window
  is one target, which answers a gap with a BusFault too (6b). No kernel makes such an access.
- **The QEMU device.** `tools/bench/peripherals/qemu-bench-peripherals.c`, GPL-2.0-or-later as QEMU, a `TYPE_DEVICE`
  without a bus named `bench-peripherals`; its `realize` calls `bp_create` and maps one region over the whole window,
  `0xE000` bytes at the fixed base, into the system memory.
- **The model's library.** `libbench_peripherals.so`, the C model built by `./x tools` with the host's `cc` into
  `~/.cache/sim-dev/native/bench-peripherals-<hash>/`, a directory keyed by the model's hash
  (`tools/bench/peripherals/qemu_tree.py`'s `library_dir`), as QEMU's tree is, so another worktree's `./x tools`
  never swaps the model under this checkout; Renode's adapter puts that directory on the library path, and its key
  hashes the library (the diff read).
- **The Renode peripheral.** `tools/bench/peripherals/BenchPeripherals.cs`: one `IDoubleWordPeripheral` over the
  whole window, as the spike's one peripheral over two blocks. Its constructor calls `bp_create` through P/Invoke and
  keeps the handle, and its `Reset` calls `bp_reset`; `ReadDoubleWord` and `WriteDoubleWord` pass their offset to
  `bp_read` and `bp_write`. It holds no
  behavior of its own.
- **The Unicorn runner.** `tools/bench/unicorn/run.c` calls `bp_create` and maps the whole window at the fixed base
  with one `uc_mmio_map` into the C model. A narrower access ends the run with an error, as a bus fault.
- **The tools.** `x`'s `build_qemu`, `build_bench_unicorn`, and a build of the library; the three adapters in
  `tools/bench/sims/`; and `tools/bench/build.py`'s `MEMBENCH_PARTS`, as [How it works](#how-it-works) says.

## What each item becomes
| Today | Becomes |
|---|---|
| `build_qemu` (x:476-497): the archive configured and built as it is; its VERSION the archive's version | the device and the C model copied into `hw/misc/` and one line added to its `meson.build` before `configure`; installed into `native/qemu-11.1.2-bench-<hash>`, keyed by the device's and the model's hash (`tools/bench/peripherals/qemu_tree.py`), its VERSION `11.1.2 bench-peripherals <sha256>` |
| `build_bench_unicorn`, `bench_unicorn_stamp` (x:549-572): the stamp hashes `run.c` | the stamp hashes `run.c` and the C model |
| none | `x`'s build of `libbench_peripherals.so` in `./x tools`, as `build_bench_unicorn` builds `run.c` |
| `tools/bench/sims/qemu.py`'s `command` | adds `-device bench-peripherals`; `qemu_icount.py` inherits it |
| `tools/bench/sims/renode.py`'s `command`, `key_parts` | `run.resc` includes `BenchPeripherals.cs` and adds the one peripheral over the window at the fixed base with `machine LoadPlatformDescriptionFromString`; the library's directory is on Renode's library path; the key hashes the `.cs` and the C model |
| `tools/bench/unicorn/run.c` | maps the whole window at the fixed base |
| `bench_regs.h` (6f5f009a0): `extern char bench_peripherals[] __attribute__((aligned(4096)))`, each block at an offset from the symbol | the constant base `0x4040_0000`, each block at an offset from it |
| the kernels at 6f5f009a0 | the changes of [The kernels at integration](#the-kernels-at-integration), the author's |
| `MEMBENCH_PARTS` (build.py:46-53), `BENCH_MEMBENCH_SCALE` (build.py:60-63) | a `registers` part; the competitor build's scale per part, since Renode bounds `registers` ([Speed](#speed)) |
| `expected.txt` | the lines of `membench-registers-*` and `membench-registers`, polls lines included |
| `tools/bench/test_membench.py` (:73-106) | the drafts of [Tool tests](#tool-tests), uncommitted, which the lead decides |
| none | `tools/bench/peripherals/test_bench_peripherals.c` and its runner in `./x test-tools tools/bench` ([Tool tests](#tool-tests)) |
| bench-board.md's "In the memory-access milestone", which names the set without `BenchMarker` and the fixed base | the behavior this note fixes ([Behavior the models share](#behavior-the-models-share)), moved there by the author |
| `env/README.md`'s "Native builds" | names the device and the library |

## How it works
```text
 bench_regs.h: 0x4040_0000 ──► firmware ──► a word access in the window
            ┌──────────────────────────┬──────────────────────────┬──────────────────────────┐
            ▼                          ▼                          ▼                          ▼
 qemu.py: -device             renode.py: .resc             unicorn.py                 sim (6b):
 qemu-bench-peripherals.c     BenchPeripherals.cs          run.c: uc_mmio_map         Rust models
            │                 P/Invoke: libbench_            │
            │                 peripherals.so                 │
            │                          │                     │
            └────────────────► bench_peripherals.c ◄─────────┘
```
- **One fixed base.** Every platform has room at `0x4040_0000`, so the firmware names one constant and no adapter
  reads an address from the ELF. The kernels are the same instructions on every platform.
- **One C model.** QEMU's device, Unicorn's callbacks, and Renode's peripheral all call `bp_read` and `bp_write`. The
  competitors agree by construction on the model, so their agreement checks the adapters and the firmware; sim's Rust
  models of 6b are the independent check of the behavior.
- **The QEMU device in the pinned build.** `env/versions.toml` keeps pinning QEMU's archive; the device is a source of
  this repository that `./x tools` adds to it, as the spike's `build.sh` does. `build_qemu` builds in its throwaway
  tree as today, so a change of the device or the model rebuilds QEMU whole, about 5 minutes
  ([Decisions](#decisions)). The install tree is keyed by their hash, so a checkout with another device builds its
  own beside it and none rebuilds another's in the shared cache (the lead's, after the first report); the adapter runs
  its checkout's tree, and its key hashes the binary already, so `./x bench-reference` runs every QEMU entry again after a change. No board file of
  QEMU changes: `-device` adds the device to `mps2-an505`, and a Secure access reaches it without a PPC or MPC (the
  spike). Its `MemoryRegionOps` take 4-byte accesses only. Without `-device` the binary behaves as the archive's, so
  the ISA vectors' QEMU oracle is unchanged. The native QEMU of `./x tools` is the only QEMU (612d996ff).
- **Renode.** The `.resc` that `renode.py` writes per run includes the `.cs`, which Renode 1.17.0 compiles at each
  start: 3 s outside the window. The `.cs` loads `libbench_peripherals.so` through P/Invoke from the directory
  `renode.py` puts on the library path. The `.repl` stays the platform's, and the peripheral's one line names the
  fixed base and the window's size. The adapter key hashes the `.cs` and the C model, so a change of either runs
  every Renode entry again.
- **Unicorn.** One `uc_mmio_map` window into the C model, 15 ns over a RAM access (the spike).
- **Time.** The bench peripherals' clock is their own count of accesses, on every platform and in 6b's models: one
  `PCLK` cycle per access to any of the five ([Behavior the models share](#behavior-the-models-share)). No model reads
  a simulator's clock, the guest's or the host's, and none schedules an event. So every competitor, with `-icount`
  or without, makes the same polls, and a polls line has one exact value in `expected.txt`.
- **The kernels** are written by a fresh agent from the report's [register kernels](study/report.md#membench-registers)
  and bench-board.md, as feature 2's were (workloads.md, "The benchmarks"); they are at 6f5f009a0. This feature's
  author integrates them: `bench_regs.h`'s constant base, which is firmware, not a test;
  `MEMBENCH_PARTS["registers"]` with R1 to R6 (`poll`, `timebase`, `status`, `items`, `writes`, `config`); the mix
  `main_registers.c`, the tests, and the tools; and the kernel changes of
  [The kernels at integration](#the-kernels-at-integration), no other. The code rules are feature 2's; a kernel makes
  only word accesses to a register, and prints its checksum line and, where it polls, a line `polls: <n>`, which
  `expected.txt` holds exactly, as any line; `common.verdict` and the Rust benchmark test stay as they are.
- **The mix.** The report's proportions count events, not accesses: a poll loop counts once whatever its iterations.
  The repeat counts follow feature 2's method with events in place of accesses: each kernel's events per call, then
  count = proportion x the target total / events per call. The events come from the spike's plugin
  (`spikes/qemu-access-counts/`) on QEMU `-icount`, run on each kernel's ELF with `window=bkpt` and its site counts:
  a poll loop's entries are the executions of the register access just before the loop (R1's `START` write, R2's
  first `UP` read of `busy_wait`, R3's `START` write), and every other register access site counts each execution
  as one event; the sum over the window, divided by the window's calls. The counts freeze after run 1 and the human's
  proportions.
- **Run 1** of [the weights that need runs](study/report.md#weights-that-need-runs), study code beside runs 2 and 3 in
  `study/runs/zephyr/`: Zephyr samples in their main use, a UART echo and a timer-driven periodic task, not timer
  tests, on QEMU's `mps2-an521` with the spike's plugin and `execs=on`. The samples build in the container
  (`./x env`), where the Zephyr SDK is, from Zephyr v4.4.2 (`corpus/suites.toml`) for the board `mps2/an521/cpu0`,
  a name not yet checked: the author checks it against the pinned Zephyr and QEMU's `-M` list and records it in the
  report. QEMU and the plugin run natively. `runs.py` gains a machine argument, `-M` per program (`mps2-an505` stays
  the default, `mps2-an521` for Zephyr), and a Zephyr program entry that takes the ELF of the container's build. The
  window is the plugin's `window=pc` between two symbols, which `runs.py` already passes: each sample calls an empty
  `noinline` function `run1_start` after its warm-up and `run1_stop` after the measured events, so no `BKPT` reaches
  Zephyr's fault handler. The author first checks that the plugin's counts hold on `mps2-an521` (the spike's three
  checks). Each register site in
  the window is classified by the context of facts §1 (poll, time base, ISR status, data path, periodic, setup) into
  R1 to R6; the counts give register accesses per event, the polls per poll loop, and the time base's share. It needs
  nothing of the bench peripherals, so it comes first. Its polls per event set the `DELAY` of R1's polls: with one
  access per poll, `DELAY` is the polls per event. The author reports run 1's measured shares beside the report's
  **[S]** estimates, and the human sets R1 to R6 before the mix's counts freeze.
- **The expected lines** come from the competitor build on QEMU, QEMU `-icount`, Renode, and Unicorn, the values all
  four agree on, as feature 2's; a gate-scale run on Unicorn confirms the gate's build prints the same.

## Behavior the models share
bench-board.md left these open; two implementations (the C model and 6b's Rust) must agree, so this note fixed them,
and the author moved them into [bench-board.md](bench-board.md#the-behavior-the-models-share), where they are kept.

## Hand-worked cases
The cases both models' tests run, the C model's ([Tool tests](#tool-tests)) and 6b's Rust, worked out by hand from
[Behavior the models share](#behavior-the-models-share). Each starts at reset. `W r v` writes v to the register r,
`R r` reads it, `R16` reads a halfword; a register is `Flag`, `Ctr`, `Fifo`, `Port`, or `Port2` (the second
`BenchPort`) and its name, at bench-board.md's offsets, and `+0x...` is an offset from the fixed base. Each access
that counts takes the next t, from 0; one that faults takes none. A read's expected value is at its t.

| Case | Accesses, in order | Reads |
|---|---|---|
| reset | `R` each register of the five blocks | 0 each, but `Ctr.UP`, which reads its t |
| `F` at `START` plus `DELAY` | `W Flag.DELAY 3`, `W Flag.START 0`, `R Flag.STATUS` x 3 | t2 0, t3 0, t4 `0xFF01` |
| `DELAY` 0 | `W Flag.START 0`, `R Flag.STATUS` | t1 `0xFF01` |
| a W1C before `F` sets | `W Flag.DELAY 3`, `W Flag.START 0`, `W Flag.STATUS 1`, `R Flag.STATUS` x 2 | t3 0, t4 `0xFF01` |
| a W1C after `F` sets | `W Flag.START 0`, `W Flag.STATUS 0x101`, `R Flag.STATUS` | t2 `0xFE00` |
| a `START` while pending | `W Flag.DELAY 2`, `W Flag.START 0` x 2, `R Flag.STATUS` x 2 | t3 0, t4 `0xFF01` |
| `BenchFlag`'s bits | `W Flag.CTRL 0xFFFF_FFFF`, `R Flag.CTRL`, `W Flag.DELAY 0xFFFF_FFFF`, `R Flag.DELAY`, `W Flag.DATA 0x1234_5678`, `R Flag.DATA`, `R Flag.START` | t1 1, t3 `0x01FF_FFFF`, t5 `0x1234_5678`, t6 0 |
| a reload, `WRAP` read once | `W Ctr.RELOAD 2`, `W Ctr.CTRL 1`, `R Ctr.VALUE` x 3, `R Ctr.STATUS` x 2 | t2 1, t3 0, t4 2, t5 1, t6 0 |
| two reloads, one `WRAP` read | `W Ctr.RELOAD 1`, `W Ctr.CTRL 1`, `R Ctr.VALUE` x 3, `R Ctr.STATUS` x 2 | t2 0, t3 1, t4 0, t5 1, t6 0 |
| a `RELOAD` write restarts and clears `WRAP` | `W Ctr.RELOAD 1`, `W Ctr.CTRL 1`, `R Ctr.VALUE` x 2, `W Ctr.RELOAD 5`, `R Ctr.STATUS`, `R Ctr.VALUE` | t2 0, t3 1, t5 0, t6 3 |
| `EN` held, set, and other `CTRL` writes | `W Ctr.RELOAD 5`, `W Ctr.CTRL 1`, `R Ctr.VALUE`, `W Ctr.CTRL 3`, `R Ctr.VALUE`, `W Ctr.CTRL 0`, `R Ctr.VALUE` x 2, `W Ctr.CTRL 1`, `R Ctr.VALUE`, `R Ctr.CTRL` | t2 4, t4 2, t6 1, t7 1, t9 4, t10 1 |
| `UP` modulo 2^32 | from the count 2^32 - 1: `R Ctr.UP` x 2 | t 2^32 - 1 `0xFFFF_FFFF`, t 2^32 0 |
| `READY` and the sequence | `R Fifo.RX`, `R Fifo.STATUS`, `W Fifo.CTRL 0x10`, `R Fifo.STATUS`, `R Fifo.RX` x 2, `W Fifo.CTRL 0x10`, `R Fifo.RX`, `W Fifo.CTRL 0`, `R Fifo.RX`, `R Fifo.STATUS`, `W Fifo.CTRL 0x10`, `R Fifo.RX` | t0 0, t1 0, t3 `0x101`, t4 0, t5 1, t7 2, t9 0, t10 0, t12 3 |
| `BenchFifo`'s bits | `W Fifo.CTRL 0xFFFF_FFFF`, `R Fifo.CTRL`, `W Fifo.PERIOD 0xFFFF_FFFF`, `R Fifo.PERIOD`, `W Fifo.TX 7`, `W Fifo.STATUS 0xFFFF_FFFF`, `R Fifo.STATUS`, `R Fifo.RX` | t1 `0x1F`, t3 `0xFFFF_FFFF`, t6 `0x101`, t7 0 |
| `BenchPort` | `W Port.OUT 0xFFFF_00F0`, `R Port.OUT`, `W Port.SETCLR 0x0001_0003`, `R Port.OUT`, `R Port.SETCLR`, `W Port.CFG5 0xFFFF_FFFF`, `R Port.CFG5`, `R Port2.OUT` | t1 `0xF0`, t3 `0xF2`, t4 0, t6 `0xFFFF_FFFF`, t7 0 |
| faults and offsets with no register | `R +0x0000`, `R +0x5000`, `R16 +0x2010`, `R +0x1014`, `W +0x1FFC 5`, `R Ctr.UP` | the first three a bus error; t0 0, t2 2 |
| one count for the five | `W Flag.DELAY 2`, `W Flag.START 0`, `R Port.OUT`, `R Port2.OUT`, `R Flag.STATUS` | t2 0, t3 0, t4 `0xFF01` |

The C model's test takes no `R16` case, since `bp_read` has no width (each adapter refuses a narrower access), and
starts the `UP` case at the count 2^32 - 1 through `bp_create_at`, as 6b's tests do through `BenchPeripherals::at`.

## The kernels at integration
The changes this feature's author makes to the kernels of 6f5f009a0, as firmware, each from the lead's decisions after
the design read ([Changes after the design read](#changes-after-the-design-read)); no other kernel change:
- **The fixed base** in `bench_regs.h`, and its stale text: `bench_regs.h:5-7` and `:17-19` (the symbol and its
  alignment), `membench.h:41-43`, `registers_poll.c:8` and `:11-12`, `registers_status.c`'s "its reads follow guest
  time", and `registers_timebase.c`'s "whatever its timing" describe guest time; they describe the access count.
- **Each call sets the configuration it depends on**, at its start, so that in the mix each kernel runs with its own
  and its first wait doesn't see a flag set long before: `registers_poll_call` writes `BenchFlag.DELAY` and
  `BenchFifo.CTRL`; `registers_status_call` writes `BenchFlag.DELAY` and then the `START` that arms its first round,
  which moves out of `registers_status_init`; `registers_items_call` writes `BenchFifo.CTRL`;
  `registers_timebase_call` restarts the counter with a `RELOAD` write and takes its `wraps`, `last_time`, and
  `last_up` anew. `writes` and `config` use registers no other kernel writes, so their init stays their only set-up.
- **The constants.** `registers_timebase.c`'s `RELOAD_VALUE` becomes 127: a reload every 128 accesses, above the
  about 70 accesses between two `counter_now` reads (one `UP` read and a busy wait of `WAIT_CYCLES` 64), so no read
  misses a reload, and below the about 324 accesses of a call, so every call of both builds reaches `WRAP` and the
  64-bit composition's high part. `registers_poll.c`'s `DELAY_CYCLES` 32 is R1's until run 1: run 1's polls per event
  may change it, since with one access per poll `DELAY` is the polls of a wait. Every other constant stays:
  `registers_status.c`'s `DELAY_CYCLES` 16, `WAIT_CYCLES` 64, the `TIMEOUT`s, and the rounds.

## Tool tests
- **The C model's test**, new: `tools/bench/peripherals/test_bench_peripherals.c`, compiled with the host's `cc` and
  run by a test of `./x test-tools tools/bench`. It runs the [hand-worked cases](#hand-worked-cases) against
  `bp_create`, `bp_read`, and `bp_write`: each rule of [Behavior the models share](#behavior-the-models-share),
  the edges the kernels don't reach among them (`DELAY` 0, a read at exactly `START` plus `DELAY`, a pending W1C,
  two reloads without a read, `UP` modulo 2^32, an offset that names no register, an offset outside the blocks, a
  `SETCLR` clear that wins, a `READY` write within the sequence). Why: a wrong rule in the C model passes every
  competitor alike.
- **QEMU's tree per device**, new: `tools/bench/test_qemu_tree.py`. Each file of the device and the model keys the
  tree, never the plain one, and `build_qemu`, its build steps stubbed, links the tree the adapters run. Why: an
  adapter running another checkout's QEMU, or a QEMU without this device, would run silently.
- **`membench-registers` in `test_membench.py`**, new, `MembenchRegistersTest`: the ELF list
  (`test_every_kernel_of_the_part_has_its_elf`), since a kernel dropped from the derived list is never built and its
  lines never checked, silently; the mix's line order, polls lines then checksums
  (`test_the_mix_prints_its_kernels_polls_lines_then_their_checksums`), which the data mixes' test no longer covers;
  and the one-bit check of every line (`test_each_line_changed_by_one_bit_fails`), the note's once-check. A line
  format or a list that joins the benchmarks early fails loudly at its first run, so no test guards those (the diff
  read).
- **Other authors' tests**, in `tools/bench/test_membench.py`: the author drafts the edits, uncommitted, and the lead
  decides them, as in features 3 and 4. They are the line count and the `checksum:` pattern of
  `test_every_membench_benchmark_has_its_lines` (:73-79), which a polls line breaks; the mix's lines equal to its
  kernels' first lines in `test_a_mix_prints_its_kernels_lines_in_its_sequence` (:81-85), which polls lines break; the
  one-bit test (:87-102), whose `0x...$` pattern a `polls:` line doesn't match and which flips the polls lines' bits
  too; and the 18 benchmarks of `test_the_benchmarks_hold_membench` (:104-106).

## Tests that decide "done"
- Each `membench-registers` ELF passes its verdict on the four competitors in the competitor build, polls lines
  included, and the gate's build on Unicorn; `./x bench-reference --benchmark <name>` writes its entries.
- Repeatability: 5 runs of each ELF on QEMU `-icount` and on Renode give byte-identical outputs, polls lines included.
- The mix's measured events match its counts within 0.1 %, and each share is within 0.5 points of its proportion.
- Once, in the feature's report (`bench-peripherals-competitors-report.md` in this directory): each checksum and polls
  line changed by one bit fails its verdict; one behavior of the C model changed in a build for the test changes the
  lines on QEMU, Renode, and Unicorn: the `RX` sequence skips one item after every 100th read, which every call of
  `items` (128 reads, its checksum over each item minus the call's first) and so its last call's checksum sees; per
  competitor, the model's access counts equal the firmware's for one kernel, as the spike's, read from a build of the
  model for the test that counts each register's accesses and prints them at a write to `BenchFifo` + `0xFFC`, as the
  spike's model did, with one kernel ELF that writes it after its window; each kernel's disassembly shows the register
  accesses its patterns name (a status read then a W1C write in `status`, a base in a register over two instances in
  `config`) at the fixed base.
- Run 1's three plugin checks on `mps2-an521`: two identical runs, every site's bytes against its executions, and the
  whole run's total against `libmem.so`'s.
- `./x test-tools tools/bench` passes, with the C model's test and the lead's decision on the drafts of
  [Tool tests](#tool-tests). A stale QEMU without the device fails loudly (`-device` unknown), and a stale model
  changes a line, so no other tool test is added.

## Speed
A register access costs about 0.75 µs on Renode, 0.12 µs on QEMU, and 0.03 µs on Unicorn (the spike, on a loaded
machine, with Renode's model in C#). Renode bounds the competitor build: at 10 M register accesses an ELF takes about
7.5 s there, while `MEMBENCH_SCALE` 600 of a kernel sized like feature 2's (about 4 M cycles in the gate's build)
would take minutes, over the 600 s timeout for a mix. So `registers` gets its own competitor scale, set so that its
largest ELF makes about 10 M register accesses. The gate's build stays within a few million cycles. Nothing of sim's
speed changes.

## Risks
- The three competitors share one C model, so their agreement checks the tools, not the model; sim's Rust models of
  6b are the only independent implementation. A behavior misread alike in the C model and the Rust passes.
- Renode's P/Invoke into a native library is untried in the spike: Renode 1.17.0's portable release must resolve the
  library from the `.cs` it compiles at run time. The author checks it first; a call per access may also change
  Renode's cost per access, which the author measures.
- Run 1 runs on CMSDK peripherals, not STM32 ones, and on one RTOS: its counts per event may not carry to other
  drivers. The report marks them **[M]** for Zephyr only.
- A rebuild of QEMU after each change of the device or the model costs about 5 minutes; while writing the device, the
  author builds in a kept tree in its scratchpad, as the spike's `build.sh` did.
- Every `./x bench-reference` entry of QEMU and Renode runs again once, since the binary and the key change.

## Mechanisms added, each with what it replaces
- The fixed base in `bench_regs.h`: the `bench_peripherals` symbol of the kernels at 6f5f009a0, which no
  `memory.ld` defines yet (bench-board.md's `bench_plat.h` was never built).
- The C model, its library, the QEMU device, Renode's peripheral over the library, Unicorn's windows: none; the
  spike's study code stays where it is.
- The access count as the bench peripherals' clock: none.
- The C model's tool test: none.
- The device in `build_qemu` and its stamp: the archive's version as the stamp.
- The mix's counts by events: none; feature 2's counts by accesses stay for its parts.

## What it deletes
Nothing.

## Decisions
The human's on the draft's six questions and the mechanisms they touched, 1 to 4 on 2026-12-02 and 5 to 7 on
2026-12-03:
1. **The fixed base.** The bench peripherals sit at `0x4040_0000` on every platform; the firmware names it in a
   header of constant addresses, and no linker symbol or adapter carries it. Why: every platform has room there, so
   one constant serves them all.
2. **One C model.** QEMU's device, Unicorn's callbacks, and Renode all use it; Renode's C# peripheral calls it as a
   native library through P/Invoke, built by `x`, and the C# twin is gone. Renode's adapter key includes the model's
   hash. Why: one model of the behavior on the competitors; sim's Rust models of 6b are the independent check.
3. **The container's QEMU** is removed (612d996ff): the native QEMU of `./x tools` is the only one, and run 1 runs on
   it with the plugin.
4. **Time is the bench peripherals' access count**, one `PCLK` cycle per access to them, on every platform and in
   sim's models. Every emulator then makes the same polls, and the `polls: <n>` lines have exact expected values;
   neither `common.verdict` nor the Rust benchmark test changes for them. This settles time on Unicorn and the polls
   of a time kernel.
5. **No `BenchMarker`**; `BenchFifo`'s bits other than `READY` are stored without behavior. Why: one
   mechanism per concept, and no behavior without a kernel that reaches it.
6. **QEMU's build tree** is today's throwaway tree. Why: the device changes rarely once built, and a
   kept tree is state that can go stale.
7. **Run 1 into the proportions.** The author reports run 1's measured shares beside the report's **[S]** estimates;
   the human sets R1 to R6 before the mix's counts freeze.

The lead's, 2026-12-03, on the details of decision 4:
8. **One count for the five peripherals.** An access sees the count of the accesses before it, then the count
   rises by one ([Behavior the models share](#behavior-the-models-share)).
9. **The counters advance only on accesses to the bench peripherals.** Why: every kernel's wait loop makes them,
   since each poll is an access.

The human's, 2026-12-03, on the last open question and the details it left:
10. **The polls line per call.** A kernel that polls prints `polls: <n>`, n its total polls divided by its calls,
    and its self-check fails (`r0` = 0) unless the division is exact. Why: every call does the same work under the
    access-count clock, so the line is the same in both builds and `expected.txt` holds one set.
11. **`membench-registers` joins `common.BENCHMARKS` only in 6b.** Its ELFs are built and checked on the
    competitors as a named list that `common.verdict`'s line check covers, as 5a's `membench-code` was until 5b.
12. **No license file now.** The repository is private and nothing is distributed; the C model's license is settled
    before the repository or the QEMU build is shared. The QEMU device carries GPL-2.0-or-later, as QEMU's files do.
13. **Renode's fallback.** If Renode can't call the C model through P/Invoke, its peripheral is a C# copy of the
    model, and the feature's report says so.

The human's, 2026-12-03, on run 1 and the author's report:
14. **The mix keeps the [S] proportions**, version 1; run 1 stays in the report beside them.
15. **The scheduler's ICSR writes count as R5.** A core register is a memory-mapped register like any peripheral's,
    and its PendSV set and clear bits are set and clear writes; run 1's shares are the ones with them.
16. **R1 splits.** `poll` becomes `poll-short` (`DELAY` 32), which keeps R1's whole share in the mix; a new kernel
    ELF, `membench-registers-poll-long` (`DELAY` 2170, about one UART byte at hardware speed), is built and checked
    on the four competitors but stays out of the mix. Why: a wait is one event whatever its length, so any share of
    long waits would swamp the mix's accesses with one spinning read, and no data says how often real firmware waits
    long; a version 2 of the mix can weigh it in after such a study. Both are one source, `registers_poll.h`, with
    their `DELAY`; `build.MEMBENCH_SOLO` names the kernels with an ELF outside their part's mix.

## Changes after the design read
The lead's, 2026-12-03, on the design read's findings that change no public API or architecture choice; the
human decides the others:
- The tool tests of `test_membench.py` that polls lines and the new part break are drafts the author makes
  uncommitted, and the lead decides them, as in features 3 and 4 ([Tool tests](#tool-tests)).
- The once-check's change of the C model is one the kernels see: the `RX` sequence skipping an item, which `items`
  reads ([Tests that decide "done"](#tests-that-decide-done)). Why: no kernel's checksum sees where the sequence
  starts.
- Each kernel's call sets the bench-peripheral configuration it depends on at its start, a kernel change of this
  feature's author ([The kernels at integration](#the-kernels-at-integration)). Why: the mix runs every init before
  any call, so R1 ran at R3's `DELAY`.
- The kernel constants that change, and who changes them: `RELOAD_VALUE` 127, so `WRAP` and the 64-bit high part
  are reached in every call of both builds; R1's `DELAY_CYCLES` from run 1
  ([The kernels at integration](#the-kernels-at-integration)).
- Each open edge of [Behavior the models share](#behavior-the-models-share) has one rule, the simplest consistent
  one: the reset values, a read at exactly `START` plus `DELAY`, the steps from a restart, which `CTRL` writes
  restart, `WRAP` after two reloads, `READY` and the sequence, and Unicorn's narrower access.
- A tool test runs the hand-worked cases against the C model ([Tool tests](#tool-tests)).
- Run 1 names its Zephyr build in the container, the machine argument of `runs.py`, and its window between two
  symbols; QEMU and the plugin run natively ([How it works](#how-it-works)).
- Renode has one peripheral over the whole window, as the spike's, and the C model's API is `bp_create`, `bp_read`,
  and `bp_write` on one state handle; QEMU and Unicorn map the whole window too, and an offset outside the five
  blocks is the same bus error on all three, not counted ([Interfaces](#interfaces)).
- The kernels' stale text is the author's change at integration; bench-board.md has no `BenchMarker` and names the
  fixed base; the mix's events and each competitor's access counts name how they are read.

The lead's, 2026-12-03, from feature 6b's design read
([bench-peripherals.md](bench-peripherals.md#changes-after-the-design-read)):
- The hand-worked cases are one table in this note, worked out from the shared behavior, and both models' tests run
  it ([Hand-worked cases](#hand-worked-cases)); the `RX` sequence starts at 0, as the spike's.
- An offset inside a block that names no register counts as an access with no effect
  ([Behavior the models share](#behavior-the-models-share)).
- The C model's test starts the `UP` case at the count 2^32 - 1 through a test seam, `bp_create_at(count)`, which
  `bp_create` calls with 0, the shape of 6b's `BenchPeripherals::at`, not through 2^32 - 1 accesses
  ([Interfaces](#interfaces)).

## Commits not kept
The commits this note names that neither main nor memory-access holds (ad48561f0, 6f5f009a0 and 612d996ff) were
prototypes, spikes, baselines, or states before a rebase; they weren't kept, and the numbers here stand.
