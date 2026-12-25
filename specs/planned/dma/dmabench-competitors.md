# `dmabench`'s kernels, their device, and the competitors

Status: planning, for the human's agreement with [the report](dma-report.md), whose phases, proportions, and rates it
builds on. The study's text for features 3d and 3e of [dma](README.md): their notes, [the device](dmabench-device.md)
and [the kernels](dmabench-kernels.md), and [the registers](bench-dma.md) go before it where they differ. The pattern
IDs, their citations, and the marks are [the report's](dma-report.md#sources-and-marks).

## The kernels
The interrupt kernels keep the rules of [`irqbench`'s](../../architecture/benchmarks.md#irqbenchs-interrupt-kernels):
a call is whole, it takes an exact count of events, and what it prints is fixed by counts and data. An event is a flag
of a channel or of `BenchFifo`, not an entry of a handler: two flags that are up at one entry are two events. The
handler of a call's last event stops the channel and clears its flags; where no handler can, `main` does: in `list`,
and for `periph`'s tables. No kernel prints what an endless channel moved after a call's last event. All handlers have
one priority. A sleep is firmware's: `WFI` with PRIMASK set around the test (Zephyr's idle thread, R1), or `WFE` in a
loop on the flag with `SEV` in the handler (Embassy's waker, R2).

| Kernel | What it does | Firmware's form |
|---|---|---|
| `copy` | SRAM to SRAM by software request; the `DONE` handler starts the next block, and after the fourth sets a flag; `main` sleeps by `WFI` until then; then one block of 32 words, whose flag `main` spins on | Zephyr's callback configures and starts the next block in the interrupt while the thread sleeps (R1, `test_dma_loop.c:46-63, 154`); the RAM flag is Cube's (H1) |
| `message-irq` | per message a channel from a RAM buffer to `BenchFifo.TX` and, for exchanges, a second from `BenchFifo.RX` into a buffer, reprogrammed each time; each `DONE` handler clears its flag and sets a done bit; the buffers static, beside the kernel's hot data | exchanges: both ends give a semaphore, and the thread sleeps or is switched out (R5, L4); transmit blocks: a flag and `WFE` (R2, H10's MSPM0); 512-byte blocks: a spin on a RAM flag (P10) |
| `message-poll` | the same exchanges with the line's enables off; `main` reads the transmit channel's `STATUS`, then the receive channel's, until each shows `DONE` | pico's `dma_channel_wait_for_finish_blocking` on `BUSY`, for each of its two channels (H10, `cyw43_bus_pio_spi.c:280-281`) |
| `ring-in` | two rings, one after the other, on the second of two `BenchFifo`s. The byte ring takes what a transmit channel sends through the first one's wire: two handlers, the channel's at `HALF` and `DONE` and the second `BenchFifo`'s at its idle event, each clear their flag, set a RAM flag, and wake `main` from `WFE`, which reads `COUNT` and takes the bytes behind it; the next block starts after the idle event. The word ring takes the second `BenchFifo`'s own source at its `PERIOD`: the `HALF` and `DONE` handler sums the finished half itself | Embassy's `read` after the DMA's half and full interrupts and the UART's idle interrupt, two handlers that wake one task (R4, `gpdma/mod.rs:548-610`, `usart/mod.rs:44-87`, `usart/ringbuffered.rs:245-354`); ArduPilot's sums and ESP's copy in the interrupt (L8, H6) |
| `ring-out` | two rings, one after the other, into the first `BenchFifo`'s `TX` at its `PERIOD`. The 4 096-unit ring: the `HALF` and `DONE` handler stores the half's start in a RAM word, on which `main` spins, and `main` refills that half. The 512-unit ring: the handler refills the half. A second channel, with no interrupt, drains the second `BenchFifo`, at the wire's other end, into a buffer of the ring's length; at each event the core adds to a CRC the half before the one that just ended, which has left the wire | Cube's `UpdatePointer` (H8, `SAI_AudioPlay/Src/main.c:176-198, 518-532`); MCUXpresso calls the application in the interrupt (H4), and MicroPython refills in it (L12) |
| `periph` | per frame a table into a burst register of `BenchPort` that forwards each request's 4 beats to `CFG0`-`CFG3`, as `TIMx_DMAR` forwards to CCR1-CCR4, a burst per `BenchCounter` wrap; the `DONE` handler stops the channel and flags the frame's end, and `main` sleeps. Beside it the endless tables into `SETCLR`, one beat per wrap, with no interrupt, standing in for a DAC's data register (no firmware DMAs into a GPIO set or reset register); `main` stops them after the last frame's flag | ArduPilot's complete interrupt and its waiting output thread; NuttX's takes it for PX4 without use (L1); MSPM0's table runs on while the core sleeps by `WFI` (H9) |
| `list` | a ring of 8 descriptors paced by `BenchFifo`, each block's status word written into its descriptor with its owner bit cleared; the handler turns its interrupt off at the NVIC and flags `main`, which clears `DONE`, takes each descriptor whose owner bit is clear, sets the bit again, writes `CTRL.EN` as NuttX writes the tail pointer, stops at the first descriptor still the DMA's, and turns the interrupt on; the channel runs the others meanwhile. The line is still high at the handler's return, which pends the interrupt again, so turning it on takes one more entry, which finds no flag and returns. After a call's last block `main` stops the channel, clears `DONE`, and turns the interrupt on, and that entry comes there, before the call returns with nothing pending; then `main` turns it off | NuttX's interrupt, worker, and receive loop (P1-P3, `stm32_ethernet.c:2767-2804, 2643-2748, 2015-2018, 1784-1819`). It clears no pending bit (`stm32_irq.c:453-482`), and its handler returns where the status reads 0 (`stm32_ethernet.c:2774-2775`), so it takes the empty entry too |
| `2d-poll` | a 2D unit in `BenchDma`: fills, one of them translucent, a constant color blended in place, a blend of two inputs with alpha and a format conversion, a copy with line offsets; `main` reads the busy bit until it clears | LVGL's spin on the start bit (LB1, LB2); `HAL_DMA2D_PollForTransfer` (H14) |
| `2d-irq` | the 2D unit's copy of one render buffer into the frame buffer, with its interrupt; meanwhile the core draws the next area into the other buffer, then spins on the RAM flag the handler sets | LVGL's LTDC flush with two buffers (LB3) |
| `head` | a packet from `BenchFifo` into a static buffer; the kernel sets `COUNT` to the packet's length, which it knows from its own table, since `BenchDma` has no end by a length field, as the radio has, and `DONE` would never come for a shorter packet; the handler of the first unit's event reads `STATUS` and `COUNT` until the head is there, reads it while the rest arrives, and decides by its type whether to keep the packet; the handler of `DONE` copies a kept packet into a queue; `main` sleeps | NimBLE's address event, its spin on the byte-count event, the header's read, and the copy at the disabled event (P7, `ble_phy.c:1422-1468, 1522-1541`). The decision by the header's type is the form of advertising and scanning; the voted connection hands the byte only to an empty trace call, so there the read may not even be compiled |

| Kernel | What firmware observes | What it prints, and its self-check | Why it doesn't depend on where an interrupt lands |
|---|---|---|---|
| `copy` | the interrupt, then the blocks | a CRC per block against the source's; the count of blocks | it reads a block after its end only |
| `message-irq` | a done bit per channel | the CRC of the received bytes, the count of messages | it reads a buffer after both ends only |
| `message-poll` | `STATUS.DONE` of both channels | as `message-irq` | no interrupt; a poll count is never printed |
| `ring-in` | the channel's flags and the FIFO's idle flag, then `COUNT`, then the items behind it | the counting sequence's sum, in order, the counts of blocks and of halves, no overrun | how many items one wake finds varies, their sequence doesn't |
| `ring-out` | the half's word | a CRC of the items that arrived at the wire's other end | a refill lands anywhere in the half period; the kernel keeps a margin of 4 and checks, as Cube does, that no second half ended meanwhile |
| `periph` | the frame's flag; nothing of the tables | the values each frame left in `CFG0`-`CFG3`, read back, and the count of frames; of the tables nothing printed, only the check that the pins show an entry | a frame is read after its end; how far a table got depends on when the core looks, so it isn't printed |
| `list` | the owner bits and the status words in RAM | the block numbers in order, each block's CRC | one interrupt may cover several blocks, so blocks are counted, not interrupts; the channel stops at a descriptor the core hasn't handed back, so a late re-arm costs a stop, not data |
| `2d-poll` | the busy bit | a CRC of the frame buffer against one the firmware computes | no interrupt |
| `2d-irq` | the RAM flag | a CRC of the frame buffer and of the drawn buffer | the core draws into the buffer that isn't in flight |
| `head` | the flags and `COUNT`, then the head, then the packet | the heads as read in mid-packet, the CRC of the kept packets, the counts of both | the head doesn't change once it's there, so a late handler reads the same value |

## `BenchDma`'s registers
The verdict on each part of the draft in [bench-board.md](../bench-board.md); the registers that follow from it are in
[bench-dma.md](bench-dma.md#benchdmas-channels):
- **An interrupt line per channel** (the human, 2026-12-25), a level into the core's NVIC: high while a flag of
  `STATUS` is set with its enable. The 2D unit has flags and a line of its own, the ninth, as DMA2D has (LB3, H13, R12).
- **`CTRL.IE`: changed to an enable per flag,** since firmware takes the end without the half: `DONE` with `ERR` (R1,
  R2, H10, L4), `HALF` (R4, H6, H8, L8, L12), and `MARK` (P7). With all off, the channel is the polled form's (H10,
  H14) or nobody's (H9). The flags stay W1C, and a clear lowers the line, as a DMA's handler does it (R1, H1, L4).
- **`DONE` and `HALF` in a ring and a list: kept,** set at each lap's half and end, and at the end of each descriptor's
  block (R4, H6; P1, whose descriptors each ask for an interrupt, `stm32_ethernet.c:1789`).
- **New, `MARK` with a register of its own:** set when the block has moved that many units. `head` sets it to 1, the
  packet's start, where the radio raises its address event one byte earlier, and then reads `COUNT` for the second
  unit, as NimBLE polls the byte-count event (P7).
- **`COUNT` as progress: kept,** the beats left at the instant of the read, in a handler as in `main` (R4, H7, L5, P7).
- **Two channels: changed to eight** (the human, 2026-12-19): firmware runs two per exchange, and a flight controller
  about ten at once (L1, L4, L5).
- **4 `PCLK` cycles per beat: kept.** DShot's 2.4 M beats/s within a frame is a beat per 67 bench cycles, MSPM0's DAC
  one per 160.
- **The descriptor layout: changed**: its status word gets an owner bit, which the channel clears when it writes the
  status and requires set before it loads the descriptor; at a descriptor the core hasn't handed back the channel
  stops, and a write of `CTRL.EN` restarts it, as a MAC ring's tail pointer does (NuttX `stm32_ethernet.c:1774-1806`,
  P3).
- **Changed:** a request that moves a burst of N beats to one address, a burst register of the target that forwards
  them to N registers in turn, as `TIMx_DMAR` forwards to CCR1-CCR4 (L1), for which `BenchPort` gets such a register
  over `CFG0`-`CFG3`; and a request from a sink with space (a `BenchFifo` not full) for `ring-out` and `message`'s
  transmit side.
- **No width conversion:** between memories no steady state converts
  ([The milestone's questions](dma-report.md#the-milestones-questions)).

## `BenchFifo`'s registers
- **New, an idle flag** in `STATUS`, W1C, with an enable in `CTRL`: set once when two `PERIOD`s pass after an item's
  arrival without another, where a stream's next item comes after one. It is a UART's idle line, which wakes the reader
  of a ring between its half and full events (R3, R4, H7, L5, L7).
- **An interrupt line of its own,** the tenth, the second one's alone: the flag AND its enable, a level that the
  handler's clear lowers. The draft's line, high while the FIFO isn't empty, has no kernel here: the channel takes
  each item.
- **Two of them, on one wire:** what goes into the first one's `TX` arrives in the second (R2 and R4 in Embassy's
  loopback test).

## On the competitors
On both competitors `BenchDma` is a bus master in the C model: on QEMU the device reads and writes guest memory
through the core's own address space, since system memory lacks the aliases that the firmware runs from
([why](dmabench-device.md#qemu)); on Renode through the system bus. Its time base is the guest's time, as `sigbench`'s
([the guest's time](../../architecture/bench-board.md#the-guests-time)), so plain QEMU and Unicorn don't run
`dmabench`.

Today's device acts only inside an access. An interrupt has to come at its own instant, while the core sleeps, spins on
a RAM word, or draws, so the interrupt kernels need **an output into the interrupt controller** and **a timer at the
model's next event**:

| Kernel | Timer at | Lines | Beyond that | Checksum, from the firmware's own check |
|---|---|---|---|---|
| `copy` | each `DONE` | 1 | | the CRC of each block |
| `message-irq` | each channel's `DONE` | 2 | `BenchFifo` in the same model | the CRC of the received bytes, the count of messages |
| `message-poll` | none: each `STATUS` read moves the due beats | 0 | `BenchFifo` | the same |
| `ring-in` | the channel's `HALF` and `DONE`, the second `BenchFifo`'s idle event | 2, the channel's and the FIFO's | a second `BenchFifo` and the wire between the two, whose blocks a transmit channel sends, as in Embassy's test (R2, R4) | the sequence's sum, the counts, no overrun |
| `ring-out` | `HALF`, `DONE` | 1 | the second `BenchFifo`, drained by a second channel; the timer reads a half's last beats from RAM before the core may write that half | the CRC of the items that arrived |
| `periph` | a frame's `DONE` | 1 | beats to `BenchPort` stay inside the model; three paces at once, for the frames and two tables, where `BenchCounter` has one wrap | the frames' last values and their count |
| `list` | each block's end | 1 | the status word written to RAM at that instant, before the line | the block numbers and CRCs |
| `2d-poll` | none: each read of the busy bit moves the due pixels | 0 | | the CRC of the frame buffer |
| `2d-irq` | the copy's end | 1, the 2D unit's | | the CRCs of both buffers |
| `head` | `MARK`, `DONE` | 1 | the `COUNT` read moves the due units | the heads, the CRCs, the counts |

What changes in how the device is attached, from reading the files, before the spike on Renode and before the bench
board was unified; each step is **[E]** until feature 3d builds it, and [its note](dmabench-device.md#how-it-works) has
the design:
- **The C model** gains three things beside its reads and writes: the instant of its next event, in instructions
  rounded up from bench cycles; the lines' levels; and calls back into the simulator for its bus accesses. After each
  access and each timer the wrapper brings the model to the instant, sets the lines, and moves its timer.
- **QEMU's line** needs no board change. `realize` can find the AN505's IoTKit by its type and take its named inputs
  `EXP_IRQ`, as the board's own devices do (`hw/arm/mps2-tz.c:360-382`; the IoTKit passes them to the NVIC from
  interrupt 32, `hw/arm/armsse.c:1071-1082`). The AN505 has 92 of them (`mps2-tz.c:1332`), and its device table uses 32
  to 48 and 51 to 67, so the interrupts from 68 are free; the lines take 100 to 109.
- **QEMU's timer** is a `QEMU_CLOCK_VIRTUAL` timer. Under `-icount` the vCPU's budget ends at the next deadline
  (`accel/tcg/tcg-accel-ops-icount.c:37-66`), a timer armed inside an access sends the vCPU out to compute it anew
  (`system/cpu-timers.c:240-253`), and with `sleep=off`, which the adapter sets, a sleeping core's clock jumps to it
  (`qemu-options.hx:5336-5340`). So it should be exact to the instruction. QEMU sleeps in `WFE` on M-profile too
  (`target/arm/tcg/op_helper.c:578-641`).
- **Renode's part rests on a spike** that ran before feature 3d's design note: the time across a `WFI`, the timer's
  exactness, and the cost of one instruction per block. Its report is
  [spikes/renode-interrupts.md](spikes/renode-interrupts.md); the three points below are what the files say before it.
- **Renode's lines** are numbered outputs of the peripheral, wired as the platform's DMA controllers are (`[0-7] ->
  nvic@[29-36]`, Renode 1.17.0 `platforms/cpus/stm32l552.repl:107-108`); `renode.py`'s one-line platform description
  gains them, with numbers no other peripheral of the L552 drives.
- **Renode's time base changes for the kernels that sleep.** The adapter on `main` counts `ExecutedInstructions`. The
  spike on Renode's instant (`specs/planned/connections/spikes/renode-instant.md` at `7363a2d4d`) says that this count
  stands still in `WFI` while the virtual time goes on, so a transfer would never end, and recommends `cpu.SyncTime()`
  with `machine.ElapsedVirtualTime`, 10 ns per instruction. Both are exact only with `cpu MaximumBlockSize 1`; at the
  default block size either gives the count at the start of the access's block. The spike measured `SyncTime` at block
  size 1 at 1.46 times the wall time on its mix, and left the time across a `WFI` unmeasured.
- **Renode's timer:** `machine.ScheduleAction` takes a delay in virtual time
  (`tests/unit-tests/TestPeripheral.cs:39`); how exactly it fires inside a quantum of 10 000 instructions is unknown. No
  line of a kernel depends on it, but the work per event does.
- **The rates** (`tools/bench/rates.py`): the bench clock advances by an ELF's cycles per instruction. A window that
  sleeps has cycles without instructions, which would make the clock run too fast while the core is awake, and the
  example `instructions` counts a run asleep, and an exception's entry and return, as instructions. The rate has to
  leave both out.
- **The firmware:** the interrupts' numbers and vectors join the platform layers, whose vector table has the 16 system
  entries (`bench/firmware/common/startup.c`), and the kernels write `NVIC_ISERn` and, in `list`, `NVIC_ICERn`. The
  priorities keep their reset value, one for all.
- **sim:** the bench machine is the first chip to set `CortexMChip::INTERRUPTS` and `LINES`, ten lines, each a
  connection `Line<T>`, nine from outputs of `BenchDma` and one from `BenchFifo` ([interrupt
  lines](../../architecture/interrupts.md#interrupt-lines)).

Each checksum is in data and bench clock units, never a poll count or a count of handler entries
(`FAILED_APPROACHES.md`, "A per-timer event-count tolerance from one simulator").
