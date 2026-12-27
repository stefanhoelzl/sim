# Feature 3e: `dmabench`'s kernels

Status: built; [the report](dmabench-report.md) has the measurements, and [As built](#as-built) what differs from the
note as agreed (2026-12-25). Milestone: [dma](README.md). Builds on [feature 3d](dmabench-device.md), its registers
([bench-dma.md](../../architecture/bench-dma.md)), and [the study's
kernels](dmabench-competitors.md#the-kernels). No public API, nothing of sim. **[E]** marks an estimate from the
constants below, **[U]** what nobody verified.

## Goal
`dmabench` as firmware: the study's ten kernels, each an ELF, and their mix, with the same output on QEMU with
`-icount` and on Renode. Done when:
- `bench/firmware/dmabench/` holds the ten kernels, each in the form [the study](dmabench-competitors.md#the-kernels)
  gives it, each source opening with the patterns it compiles and their citations;
- each kernel keeps [the rules](#rules), checks itself against values it computes without the DMA, and prints only
  what counts and data fix;
- `expected.txt` holds the lines, its values from a computation without a DMA, `tools/bench/dmabench_lines.py`, and not
  from a run; both
  competitors print them, 5 of 5 runs each through `core.run_adapter`;
- the mix's shares of bytes are within 0.6 points of the study's proportions, by the C model's count, at about 4.3 s
  of guest time;
- the kernels and the mix are in a list of their own, `build.DMABENCH`, outside `common.BENCHMARKS`;
- no existing ELF's loaded segments change, by `common.elf_hash` over both builds before and after;
- every kernel fits its RAM budget, and the mix 160 KB;
- `dmabench-report.md` has each kernel's bytes, units, events, and instructions per call on each competitor, the mix's
  shares and its measured guest time, the seconds the gate gains, each size or rate that differs from the study's with
  its reason;
- `./x gate` passes.

Out: sim, the rates, `common.BENCHMARKS`, and `./x bench` (feature 5); `./x bench-reference`, which runs once at the
milestone's end; the correctness tests of the cases no firmware has (features 6 and 7).

**One bench cycle per instruction** in this feature: no entry in the rates' table. [Feature 5c](dmabench-list.md)
measures the rates on sim, leaving out sleep and exception entries and returns, and with them whatever is counted in
instructions per event, [SysTick's reloads](#ticks-and-pauses) included.

## Rules
Those of [`irqbench`'s interrupt kernels](../../architecture/benchmarks.md#irqbenchs-interrupt-kernels), and:
- **A call is whole.** The kernel stops every channel, `BenchFifo`, counter, and SysTick it started. `verify` checks
  CONTROL, PRIMASK, PENDSV and PENDST, and the pending bits of interrupts 100 to 109 at the NVIC. It doesn't check
  SysTick's `ENABLE`: an external line sets it on Renode ([the spike](spikes/renode-interrupts.md)).
- **Nothing stays on the wire.** Each ring and each call ends in this order: the channels and the source stop; the
  kernel waits until bits 15:12 of the sender's `STATUS` are 0 and the receiver has given its last item; then it
  writes `READY` and after it 0 to `CTRL` of both `BenchFifo`s, which ends a running idle time and clears the flags
  ([`READY`](../../architecture/bench-peripherals.md#benchfifo)). `verify` checks that `CTRL` and `STATUS` of both
  read 0.
- **A `WFI` sleeps with PRIMASK set** around its test, and the interrupt is taken after the unmasking.
- **A `WFE` sleeps unmasked,** in a loop on the flag, with `SEV` in the handler: an interrupt that PRIMASK masks
  doesn't end a `WFE` without SEVONPEND (DDI0553 rB.z §B2.1.1 p.63). `message-irq` and `ring-in` use it. An `ISB`
  stands between a store that can raise a line and the `WFE`.
- **A handler acknowledges first,** as firmware does. `list` is the exception: its line stays high until `main` clears
  `DONE`, as in NuttX. A line held high costs nothing on Renode while the core is awake.
- **Memory behind a channel** is read after a read of its `COUNT` or `STATUS`, or in or after its handler, and a
  source ahead of it written only then ([what a core sees of memory](dmabench-device.md#what-a-core-sees-of-memory)).
  The study's kernels do so already, except that `list` may read an owner bit late: it then takes the descriptor at
  the next interrupt.
- **A request and the core at one instant:** the board judges a request after the last access of its cycle, the core's
  included ([beats](../../architecture/bench-dma.md#beats)). No kernel depends on it: the core never reads `RX` or
  writes `TX`, turns a `BenchFifo` on while it holds no item and off after its channel ended or stopped, and stops `periph`'s tables at an instant that decides nothing it prints.
- **Two cases no kernel meets:** a descriptor's status word that the bus refuses, since `list`'s ring is in RAM, and a
  beat into flash, which both hosts take as plain memory, since every output is in RAM or a register.
- **A sleep is a 16-bit instruction,** which Renode's guard needs: `wfi.n` and `wfe.n` in the source, which the
  assembler encodes so or refuses, and a tool test on every ELF's disassembly.
- **The exact start:** a kernel whose result needs one puts an `ISB` before it. None does.
- **`OVR`, `TXOVR`, and a channel's `OVR` and `ERR`** read 0 before that last step. `message-irq`'s transmit blocks,
  which nobody receives, go out with the receiver's `WIRE` 0, so their items are lost without `OVR`.

## The kernels' constants
All sizes and rates are the study's, but where a row or the notes say so. Paces are `PERIOD` or `RELOAD` + 1 in bench
cycles at 160 MHz.

| Kernel | A call | Pace | Bytes | Interrupts | Cycles **[E]** |
|---|---|---|---:|---:|---:|
| `copy` | four blocks of 2 048 words, then one of 32 | 4 a beat | 32 896 | 5 | 35 000 |
| `message-irq` | 40 exchanges of 60 bytes, 4 of 404, transmit blocks of 1, 127, and 256 bytes, one block of 128 words | 64 | 8 928 | 92, 68 ticks | 544 000 |
| `message-poll` | exchanges of 60, 404, and 1 500 bytes, back to back | 64 | 3 928 | 0 | 127 000 |
| `ring-in` | blocks of 1, 64, 191, and 256 bytes through a 256-byte ring; then 31 laps of a 32-word ring | 3 200; 3 678 | 4 992 | 4 idle, 66 of the rings | 5 313 000 |
| `ring-out` | a lap of 4 096 halfwords, then two of 512 words, both drained | 3 628; 3 333 | 24 576 | 6 | 18 329 000 |
| `periph` | 4 frames of 17 and 8 of 19 requests, 4 words each, beside the two tables | 267; 5 000 and 160 | about 6 000 | 12, 12 ticks | 96 000 |
| `list` | 16 frames of 148 words and 8 of 14 | 200 | 9 920 | up to 24, and the empty entries | 496 000 |
| `2d-poll` | fills of 13 056 and 3 264 pixels, a constant blended over 3 264 in place, a blend of 64 x 64, a copy of 40 x 32 | the unit's | 52 480 | 0 | 79 000 |
| `2d-irq` | two copies of 128 x 51, the core drawing the other buffer | the unit's | 26 112 | 2 | 80 000 |
| `head` | packets of 3, 10, 27, and 34 bytes | 1 280 | 148 | 8, 4 ticks | 192 000 |

- **Bytes** are the channels' beats times their size, both ends of an exchange and of a loop through the wire counted,
  and the 2D unit's output.
- **`ring-out`'s cycles** hold the wait for the wire after each ring, 8 items: 29 024 and 26 664.
- **Sizes that differ,** each for Renode's 192 KB: `2d-poll`'s ARGB8888 copy of 76 800 pixels each two seconds becomes
  1 280 pixels each frame, 20 pixels skipped per line, the same bytes per second at 30.3 frames; its sources lie in
  flash, as Cube's do. `2d-irq`'s copy of 13 056 pixels becomes 6 528, ARGB8888 to RGB565 with 32 pixels skipped per
  line, at twice the operations.
- **The translucent fill:** the study's 6 528 pixels are two widgets' rectangles (LB1), here one opaque and one
  translucent, half and half **[E]**: the study doesn't split them.
- **Paces the study doesn't give,** **[E]**: 64 cycles a byte for the messages, a line at 20 Mbit/s; 3 200 for the
  byte ring, 50 000 bytes a second within a block, so that with its pauses it comes near the study's 41 800; 200 a
  word for `list`, four times slower than a 100 Mbit/s link, so that `main` keeps ahead of the shortest frame.
- **Where the items come from:** what `BenchFifo` 1 receives over the wire, a transmit channel sends into `BenchFifo`
  0. `head`'s packets come so too, from a table that holds each head's type and length.

### Ticks and pauses
SysTick starts what firmware's own timer starts. The pauses are shortened, since a sleeping core measures nothing; the
transfers aren't.

| Kernel | The study's rate, in cycles | The tick | Counts on QEMU, on Renode | The longest transfer in a tick |
|---|---|---:|---:|---|
| `message-irq` | 40 000 per 60-byte exchange | 8 000 | 160, 80 | 60 bytes, 3 904; the others have a fixed number: 404 bytes 5, the blocks 1, 2, and 3, the sector 2 |
| `periph` | 200 000 and 400 000 per frame | 8 000 | 160, 80 | 19 requests, 5 089 |
| `head` | 4.8 M to 8 M per packet | 48 000 | 960, 480 | 34 bytes, 43 520 |

`ring-in`'s pause is the idle event itself, and `2d-poll`, `2d-irq`, `list`, and `copy` run without one. **The
reload** comes from one function over both tables, `IRQBENCH_TICKS` and a new `DMABENCH_TICKS`:
`build.irqbench_reload` (`build.py:257`) becomes `build.systick_reload(name, target)`, with its two callers
(`build.py:331`, `test_membench.py:275`): a count of SysTick is 50 instructions on QEMU and 100 on Renode, and
Renode's period is its reload, not the reload plus 1 (`build.SYSTICK_COUNTS`). Every tick is a multiple of both, so
both competitors have the same one, at one cycle per instruction. **Feature 5c** gives each ELF, the mix too, a tick of
its cycles over its rate, which changes code of `build.py`: `systick_reload(name, target)` doesn't know the ELF, so it
becomes `systick_reload(name, elf, target)` as [5c's note](dmabench-list.md#systicks-reloads) has it, with its two
callers there and the one in `test_membench.py`, and the reloads join `sizes()`. What is ready: `dmabench_reloads(elf,
target)` gets the ELF already and hands each kernel's reload to the compiler as a define of its own, so no kernel
changes.

**The ticks of a call are fixed:** a kernel waits until its transfer's ticks are over, counted from the call's start,
not for the next tick, and work that outlasts them is a failure. Measured at 1, 1.6, 1.884, 2, and 2.5 cycles per
instruction on both hosts, with the reloads scaled as in 5c: 68, 12, and 4 ticks a call at each. **5c compares** the
ticks per call by the verdict alone, since a late kernel fails, and a call's length on sim with ticks x cycles: 544 000,
96 000, and 192 000.

### The budget of each interrupt
The period against the handler and what follows it (`FAILED_APPROACHES.md`, "A timer workload that saturates the
core"), with Renode's lateness as [the probe](../../architecture/bench-competitors.md#the-probe) measured it, in
instructions: 0 for a core awake or asleep, 1 for a masked `WFI` with the interrupt pending, 0 to 1 around the rise,
3 to 19 for an unmasked sleep with the interrupt pending before, the rest of its block, and up to 327, its bound 502,
where the line rises in the start's own block. On QEMU 0. The soonest line is that of
`message-irq`'s block of 1 byte, 4 cycles, where the `ISB` before the `WFE` ends the start's block; then that of
`copy`'s last block, 128 cycles, on whose flag `main` spins.

| Kernel | Until the next event or the deadline | Work before it **[E]** |
|---|---:|---|
| `head` | 1 280 from `MARK` to the second byte, for which the handler spins; `DONE` of a 3-byte packet 2 560 after `MARK` | about 1 350, the spin included: the tight one |
| `message-irq` | 4 096 from the end of a 60-byte exchange to its tick; 14 080 from that of a 404-byte one to its fifth | the sum of 60 bytes, about 600; of 404 bytes, about 3 640, which is 9 100 cycles at 2.5 each |
| `list` | 2 800 per shortest frame, and 8 descriptors of slack | about 200 per descriptor, 1 500 for a long frame's CRC |
| `periph` | 8 000 per frame, 5 089 of them the transfer | about 500 to fill the frame, and the read of four registers |
| `ring-in` | 58 848 per half of 16 words, 3 678 to the stop after the last; 409 600 per half of 128 bytes | about 100; 1 300 |
| `ring-out` | 853 000 per half of 256 words | 3 000 for the refill, 3 000 for the CRC |
| `copy`, `2d-irq` | none: the next block starts in the handler, the next copy in `main` | |

A kernel whose period is too short on a competitor gets a longer one, in this table and in the report.

### RAM
| | KB |
|---|---:|
| `copy` 17, `message-irq` 2, `message-poll` 3, `ring-in` 1, `ring-out` 20, `periph` 1, `list` 5, `2d-poll` 33, `2d-irq` 67, `head` 1 | 150 |
| the output's buffer and the stack | 10 |
| the mix | 160 |

A buffer above its row's number fails the kernel's own `_Static_assert`; the linker script holds the stack.

## The mix
Its shares are bytes moved. A debug build of a kernel's ELF makes the board print its counts after the window, as
`sigbench`'s mix does, and the calls follow from the bytes per call. With the table's bytes **[E]**:

| Kernel | Share, % | Calls in the mix | Its bytes, % | Calls of its own ELF in a gate window |
|---|---:|---:|---:|---:|
| `copy` | 5.2 | 3 | 5.8 | 114 |
| `message-irq` | 24.8 | 47 | 24.5 | 8 |
| `message-poll` | 7.1 | 31 | 7.1 | 31 |
| `ring-in` | 19.6 | 66 | 19.3 | 1 |
| `ring-out` | 11.0 | 8 | 11.5 | 1 |
| `periph` | 8.2 | 23 | 8.1 | 42 |
| `list` | 7.4 | 13 | 7.5 | 8 |
| `2d-poll` | 6.0 | 2 | 6.1 | 50 |
| `2d-irq` | 3.6 | 2 | 3.1 | 50 |
| `head` | 7.1 | 818 | 7.1 | 21 |

- **The window of a kernel's ELF** is about 4 M cycles, but for `ring-in`, 5.3 M, and `ring-out`, 18.3 M, a call each.
- **The mix's length:** one sequence is 1.71 MB in about 694 M cycles, 4.3 s of guest time, against 3.9 s of
  `sigbench`'s mix. The largest error is 0.54 points, `copy`'s. While awake the core executes about 190 M instructions
  **[E]**, most in `ring-out`'s spin, below the 373 M of `sigbench`'s mix. A call of `copy` and of `2d-poll` is large,
  so half a point would take about 6 s.
- **The handlers.** The ten kernels share the vectors of lines 100 to 109 and of SysTick. In a kernel's own ELF its
  handlers are at the vectors. In the mix, each vector branches through a table of the kernel's handlers, which the
  sequence sets before the kernel's calls, as `main_irqbench.c` does for SVC with one word. It costs 5 instructions
  per interrupt, 2 loads among them, and only in the mix.

## As built
What the kernels' author chose where the note left it open or the numbers asked for it:
- **The checksum** is `membench`'s, `mb_mix`, one step per unit, where the study says CRC. Why: one checksum for all
  benchmarks, and its cost is what the budgets above assume, about 10 instructions per unit.
- **`copy`, `2d-poll`, and the first copy of `2d-irq` sum a sample** of their output, every 61st to 67th pixel or word
  (every 31st of the small copy). Why: a step for each unit of `copy` would take about 57 000 instructions, against the
  35 000 cycles of its call. A unit that didn't move leaves another value than its own, since `copy`'s block n starts at
  the source's word n, for which its RAM grows by 12 bytes, and `2d-poll` alternates two frames. Verify compares the
  last call's whole buffers. [What no check sees](../../architecture/benchmarks.md#dmabench) is listed there per kernel,
  in bytes; `message-irq`'s transmit blocks stay so, since the study sends them to nobody, and so do `periph`'s earlier
  bursts, which the next request overwrites while the core sleeps.
- **Each call's checksum must be that of the call before,** a failure otherwise, so a wrong unit in any call fails the
  run. `2d-poll` compares each of its two frames with its own kind's and prints the first's.
- **The ticks follow their transfer:** the kernel transfers, then sleeps until its ticks are over. The first form slept first
  and spent a tick more per call, so `head`'s was 236 000 cycles in place of 192 000 and the mix 4.55 s.
- **`message-irq` waits until the wire is empty after a transmit block,** as MSPM0's console waits for its UART's end
  after the DMA's. So the blocks take 1, 2, and 3 ticks and the sector 2. The 404-byte
  exchange has 5, where 4 left it 2 440 instructions at one cycle each, too few from about 1.7 on.
- **Each call turns its lines on and off at the NVIC,** so `list`, which turns line 0 off, leaves the others' alone.
- **A scale per kernel in the competitor build,** as `irqbench`'s interrupt kernels have. Why: Renode's time goes with
  the beats, so at one scale for all, 40, a run of `copy` or `2d-poll` would take one to two minutes there **[E]**.
- **What the data fixes** of the counts: every kind in eight kernels. In `periph` the beats of channel 0, 880, and in
  `list` the 24 blocks that `main` takes; the endless channels beside them run until `main` stops them, so the sums
  over all channels don't hold.

## Risks
- **An interrupt kernel over its budget,** `head` first: its handler spins across two bytes 1 280 cycles apart, and
  its `DONE` must not come into the first entry's work. Then the 60-byte exchanges. Both are in the budget's table,
  measured first.
- **`list` stops** where `main` is 8 frames late; then `BenchFifo` overruns and data is lost. The kernel checks `OVR`,
  and its pace has the slack above.
- **Work per event differs** between a competitor, which counts instructions, and sim, which counts cycles; the rates
  of feature 5 close that. The report gives the instructions per event.
- **sim's cost in feature 5:** the mix has about 0.9 M eager units; at legacy's 2 000 host instructions each that is
  1.9 G. Feature 5's note sets the target.

## Mechanisms, and what goes
| Added | Replaces |
|---|---|
| `build.systick_reload` | `irqbench_reload`, by its new name |
| `build.DMABENCH`, `DMABENCH_TICKS`, `dmabench_reloads`, `build_dmabench` | nothing; feature 5c joins the list to `common.BENCHMARKS` |
| `tools/bench/dmabench_lines.py` | nothing: the lines' oracle |
| `BENCH_EVENTS` of `common/bench.h`, in `main_kernel.c` | `SIGBENCH_EVENTS` of `sigbench`'s mix |
| the handlers' table of the mix | nothing; `irqbench`'s one word stays |
| the vectors of the lines, from 3d | nothing; `startup.c` stays as it is |
| `bench/firmware/dmabench/` | the draft `dma` image of `specs/planned/bench-board.md`, which goes |

## Steps
1. The list, the build, the shared rules and helpers, `copy`, and `head`, the tightest; both run on both competitors.
2. The other eight kernels.
3. The debug build's counts, the mix, the shares, and the report.
4. `benchmarks.md` gets `dmabench`: its kernels, its rules, its list; the planned board loses its `dma` image.

## Tests that decide "done"
- **`test_dmabench.py`,** in the form of `test_membench.py`: every kernel has its ELF and its lines; the mix prints
  its kernels' own lines in its sequence's order; a line changed by one bit fails; `build.DMABENCH` and
  `common.BENCHMARKS` share nothing; the vectors of an ELF hold the kernel's handlers at words 116 to 125; the reloads
  per target.
- **The shares:** a test computes them from the mix's counts and the bytes per call that the report measured, within
  0.6 points.
- **The existing ELFs:** their hashes before and after, over `[elfs]` of `bench/numbers.toml` and over the
  competitors' builds.
- **The lines** on both competitors, 5 of 5; `./x test-tools tools/bench`; `./x gate`, which builds the ELFs and runs
  none.

## Decisions
The human's, 2026-12-25.
- One bench cycle per instruction, and outside `common.BENCHMARKS`, until feature 5. Why: a rate is sim's cycles per
  instruction, and sim runs no kernel before it.
- `./x bench-reference` runs once, at the milestone's end.
- The mix's shares are bytes moved, counted by the C model, each within 0.6 points at about 4.3 s of guest time. Why:
  half a point would take about 6 s.
- The 2D buffers shrink to Renode's RAM at the study's bytes per second.
- `2d-poll`'s two widget fills are one opaque and one translucent, half the pixels each **[E]**. Why: the study doesn't
  split them, and both forms are LVGL's.
- Firmware's interrupt forms, a kernel per form that holds a quarter of one program's vote ([the
  study](dma-report.md#benchmarks-and-phases)).
- The call of the reload function in tools/bench/test_membench.py:275 follows its new name, `systick_reload`, one
  function over `irqbench`'s and `dmabench`'s tables; no assertion changes (the human, 2026-12-25).
- The checksum is `membench`'s `mb_mix`, not a CRC (the human, 2026-12-27). Why: one checksum for all benchmarks, at
  the cost that the budgets assume.
- `copy`, `2d-poll`, and the first copy of `2d-irq` sum a sample of their output (the human, 2026-12-27); [the table of
  unchecked bytes](../../architecture/benchmarks.md#dmabench) says what stays unchecked. Why: a sum of every unit would
  take longer than the transfers.
- The competitor build has a scale per kernel (the human, 2026-12-27). Why: Renode's time goes with the beats, not with
  the guest's time.
