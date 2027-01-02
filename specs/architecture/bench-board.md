# The bench board

Crates: `sim-model-bench`
Read first: [benchmarks](benchmarks.md), [signals](signals.md), [the agenda](agenda.md)

The bench board is the test hardware of the one bench machine, on which every benchmark runs: a window of slots, a
[bench peripheral](bench-peripherals.md) in each that isn't empty, one clock, and the connections between them. The
peripherals belong to the board and not to a benchmark: any benchmark may use any of them, and
[bench-peripherals.md](bench-peripherals.md) has a section for each, with its registers, its rules, and its
hand-worked cases, but for `BenchDma`, which has [a file of its own](bench-dma.md). Two models implement one
specification: a C model that the competitors all call, and Rust models on sim's bench machine. One clock serves the
board, the bench clock, on which each access takes its instant from [the guest's time](#the-guests-time); sim builds
it on its clocks, signals, and agenda. The competitors agree on every line the kernels print, and sim prints the same
lines. On the competitors the board also acts between the core's accesses: it moves the machine's memory as a second
master of the bus, and raises ten interrupt lines ([the board on the competitors](bench-competitors.md)). A window of
a benchmark holds the same instructions on every simulator ([the guest's time](#the-guests-time)), so the wall-time
comparison compares like work.

```text
 firmware ──► a word access in 0x4040_0000 .. 0x4041_FFFF, 32 slots of 4 KB
     │
     ├──► QEMU -icount: qemu-bench-peripherals.c (instant: virtual ns) ─────────────────┐
     ├──► Renode: BenchPeripherals.cs, P/Invoke (instant: executed and slept) ───────────┤
     │      each host's timer, at the board's next instant ──► bench_board_advance ─────┤
     │                                                                                  ▼
     │      bench_board.c: instant x rate = bench cycle t ──► events up to t fire ──► the slot's read or write at t
     │                     (the ELF's rate: bench/rates.toml)   next, fire: in time order    │
     │                                                                                       ▼
     │            flag.c  counter.c (3)  fifo.c (2)  port.c (2)  timer.c (4)  converter.c  clock_block.c
     │            uart.c (2)  gpio.c
     │            dma.c, dma_2d.c ──► the host's bus function, or a slot's read or write
     │                                                                                       │
     │      after each: the lines ──► interrupts 100 to 109; the next instant ──► the host's timer
     │
     └──► sim: BenchMachine, a target per peripheral ──► BenchFlag, BenchCounter x 3, BenchFifo x 2,
                                                         BenchPort x 2, Timer x 4, Converter, ClockBlock,
                                                         BenchDma, a master of the bus, Uart x 2 (board.rs),
                                                         Gpio (gpio.rs), and outside the chip Keyboard (keyboard.rs)
                                                          │ outputs set
                                                          ▼
                     waves along the chip's 47 connections, ten into the core's lines, and the
                     board's 41; slots in the agenda
```

## Concepts
- **The bench machine:** `sim-model-bench`'s `BenchMachine`, a [board](signals.md#boards): its chip, `BenchChip`, the
  two nets that join the port's pins, and the keyboard with its 11 nets. The chip holds the memories of the CPU-only
  machine, the dummy windows of the STM32U585's peripherals, and the bench window. QEMU and Renode present the window to
  every benchmark; plain QEMU answers it with a bus error, and Unicorn has none ([the guest's time](#the-guests-time)).
  Flash and SRAM stay each board's: the platform layers place them, and no benchmark's output depends on them.
- **The bench window:** 32 slots of 4 KB at the fixed base `0x4040_0000`, to `0x4041_FFFF`, where no platform has
  anything, neither QEMU's `mps2-an505`, Renode's STM32L552, nor sim's bench machine. Each peripheral fills a slot, but
  the port, which ends after its registers. An access to an empty slot is a bus error. A narrower access than a word is
  a bus error on QEMU and sim, and Renode ignores it; no kernel makes either.

  | Slot | Peripheral | Offset from the base |
  |---|---|---|
  | 0 | `BenchFlag` | +0x0000 |
  | 1, 13, 14 | `BenchCounter`, three times | +0x1000, +0xD000, +0xE000 |
  | 2, 12 | `BenchFifo`, twice | +0x2000, +0xC000 |
  | 3, 4 | `BenchPort`, twice | +0x3000, +0x4000 |
  | 5 to 8 | the timers `TIM0` to `TIM3` | +0x5000 to +0x8000 |
  | 9 | the converter, `ADC` | +0x9000 |
  | 10 | the clock block, `CLK` | +0xA000 |
  | 11 | `BenchDma` | +0xB000 |
  | 15, 16 | the UARTs `UART0` and `UART1` | +0xF000, +0x10000 |
  | 17 | the GPIO port, `PORTA` | +0x11000 |
  | 18 to 31 | none | +0x12000 to +0x1F000 |

- **The firmware's view:** `bench/firmware/common/bench_regs.h` names the base as the constant `BENCH_PERIPHERALS` and
  each peripheral as a `volatile` register struct at its slot (`BFLAG`, `BCOUNTER`, `BFIFO`, `BPORT0`, `BPORT1`, `TIM0`
  to `TIM3`, `ADC`, `CLK`, `BCOUNTER1`, `BCOUNTER2`, `BFIFO1`, `BDMA(n)`, `BDMA2D`, `UART0`, `UART1`, `PORTA`). No
  linker symbol and no adapter carries the base, so a kernel is the same instructions on every platform. Each register
  is a `volatile uint32_t`, so each access in the source is one word `LDR` or `STR`.
- **The bench clock:** 160 MHz, a period of 6 250 ps; the time of the board is its cycles since reset.

## The guest's time
The time of the board is the guest's. The bench clock is sim's clock of a window (`common.CLOCK_HZ`), and its cycles
fix a window's length. sim's cost table charges a load 2 cycles and a taken branch 3, so sim executes fewer
instructions than cycles. A competitor counts instructions, so its bench clock advances by the ELF's rate, sim's
cycles per instruction of that ELF's window, 1.25 to 2.00. Asleep, a competitor's core executes nothing, and its clock
jumps by itself; an exception's entry and return are no instruction there either. So the rate is over the cycles in
which sim's core executes instructions, without those asleep and in entries and returns. A window then holds sim's
instructions on each competitor within 1 %, but for [six ELFs of `dmabench`](#limits); K1's 1 ms period, 160 000
cycles, is about 95 000 instructions of polling and handling on every simulator.
- **The rates' table,** `bench/rates.toml`, holds per ELF of `membench-registers`, `sigbench`, and `dmabench`
  (`build.BENCH_BOARD`) its hash, as `bench/numbers.toml` does, and between the triggers of the gate's build sim's
  `cycles`, those of them without an instruction, `idle`, and `instructions`. The rate is `cycles - idle` over
  `instructions`. A kernel's calls are alike, so its rate holds at every scale. `uv run --no-project python -I
  tools/bench/rates.py --write` writes the table, and without `--write` compares it.
- **The count:** the example `instructions` of `sim-model-bench` runs the window in runs of one clock period, and
  sorts each by the core's state around it: a cycle asleep, an entry or a return, or one instruction, since every cost
  is a cycle at least. IPSR shows an entry, but not one that chains into the handler just left; that one starts, as
  the return before it, with an `EXC_RETURN` value as its pc (`examples/shared/count.rs`, with its unit test).
- **What keeps the table current** is a benchmark test (`rates.rs`) for the ELFs and the windows: the table names each
  ELF of the three lists and no other, each with its hash in `[elfs]`, with the cycles of its stored window, and with
  no more instructions than cycles that aren't idle. A changed kernel fails it until `rates.py --write` runs, and so
  does a cost that moves a window's cycles. In a window that sleeps, awake work moves `idle` alone and no test fails,
  so `rates.py` runs without `--write` after each change of the cost table, of an exception's cost, of the instants at
  which a bench peripheral acts, or of when a sleeping core wakes, and with `--write` where it differs.
- **A tick follows the rate:** a competitor's SysTick counts instructions, so the reload of a `dmabench` kernel is the
  tick's bench cycles over the rate of the ELF it's built into, the mix's in the mix, over the instructions of a count
  (`build.systick_reload`). A tick is right to half a count, 25 instructions on QEMU and 50 on Renode. The
  reloads are in the build's sizes, so a changed rate changes the key of a competitor's build.
- **The C model** brings an access after n instructions to the bench cycle floor(n × cycles / instructions), held at
  the largest 64-bit value. The rate is 1 to 1 until `bench_board_rate` sets it, and `bench_board_reset` keeps it, since
  QEMU resets the machine once after it makes the device.
- **The adapters** pass an ELF's rate (`build.bench_rate`) to QEMU's device as the properties `cycles` and
  `instructions`, and to Renode's peripheral as the constructor's parameters of the same names. Every other ELF runs
  without them, at 1 to 1. A reference entry's key holds the rate it ran at.
- **QEMU** at `-icount shift=0`: each instruction is 1 ns of virtual time. The device reads the virtual clock at each
  access, less its value at the device's reset, as instructions. Under `-icount` an I/O access ends its translation
  block, so the clock is exact at it. QEMU `-icount` is the checksum oracle.
- **Renode** at its default block size: an access's instant is `cpu.ExecutedInstructions`, which stands still while
  the core sleeps, and the time slept so far ([the hosts](bench-competitors.md#the-hosts)). It's the count at the
  start of the access's translation block, short of the exact instant by the instructions before the access in its
  block, a few tens, and by up to twice as many bench cycles. That error changes the work per event by well under
  1 %, and a kernel prints only values its models fix at their own instants ([What a kernel
  prints](benchmarks.md#what-a-kernel-prints)), so its lines equal QEMU's. A kernel whose lines differ on Renode
  prints a value the firmware's timing decides, a defect of the kernel.
- **sim:** the bench machine's core runs at 160 MHz in every kernel; an access's instant is a bench edge.
- **Plain QEMU** sees host time, and Unicorn has no instant without a hook per instruction, so neither runs
  `membench-registers`, `sigbench`, or `dmabench` (`reference.simulators_of`). Without `-icount`, QEMU's device
  answers every access to the window with a bus error. `./x bench-reference` checks that once per command, before any
  run (`reference.sig_guard`): one call of K1 built for the AN505 must stop at its first access to the window, with no
  output.

A kernel's checksum is in the bench clock's units, so the same on every platform and at every rate; the instructions
between two events can differ, never a printed value (`FAILED_APPROACHES.md`, "A per-timer event-count tolerance from
one simulator").

## Time and clocks
- **The bench clock:** 160 MHz; an instant is its cycles since reset, from 0.
- **Each clock is an exact ratio p/q of the bench clock**, ticks per bench cycle, anchored at reset: its count at the
  instant t is floor(t × p / q), so its k-th tick is at ceil(k × q / p). The clocks: the bench clock 1/1; 32.768 kHz
  16/78125 (a tick every 4 882.8125 cycles); 48 MHz 3/10; 120 MHz 3/4.
- **DShot600's bit** is a count of a clock, as firmware writes it: 80 ticks of 48 MHz, exactly 1/600 000 s.
- **A start or a switch keeps a source's grid:** a timer started at s counts the ticks of its anchored source after s,
  floor(t × p / q) − floor(s × p / q); a switch selects another anchored source, whose next tick is on its own grid
  (`FAILED_APPROACHES.md`, its entry on a clock mux over helper forms with no anchor).
- **One instant, in order:** a model event at the instant t is visible to an access at t; accesses at one instant act
  in their order; a trigger between peripherals acts at its source event's instant. With a second master there is more
  to order, [below](#the-order-at-one-instant).

## The order at one instant
```text
 the edge of cycle t: arrivals, idle events, wraps, a timer's update, a conversion's end
      ▼
 the accesses of cycle t: the beats of channels 0 to 7, the 2D unit's, then the core's
      ▼
 after the last access of t: what still asks is a request of t ──► beats from t + 4 on
```
| Rule | Whose |
|---|---|
| A peripheral's own state changes at the edge, and every access of that cycle, a beat's as the core's, comes after it and sees it. So an item that arrives at a full `BenchFifo` gets lost, though a beat at that instant takes one out | hardware's |
| Two arrivals or wraps at one edge don't see each other. An arrival at the very edge at which an idle time ends wins, since the time counts from the last item | hardware's; the last a convention |
| Among the accesses of one cycle: channel 0 to 7, the 2D unit, the core | a convention; on hardware the arbiter decides |
| A flag raises its line, to the NVIC or as a request, in its own cycle | hardware's: [the timing convention](../hardware/stm32u585/ref/timing-convention.md), item 2 |
| A channel sees a request raised at r from its next slot, never at r itself | hardware's: the GPDMA sees a rise at t from the next slot (GPDMA-072; [chip.md](../facts/chip.md), GPDMA1, (c)) |
| So the board judges the requests of a cycle after its last access, the core's included: [what the core takes in that cycle](bench-dma.md#beats), the channel never sees | hardware's, from the first row and the preceding one: the access comes in the cycle after the edge, and the slot after the access |
| A channel's slot is the 4 cycles after the request or after its last beat, with the beat's two accesses in the last of them, so at r + 4 | the bench's; the GPDMA's beat is a read slot and a write slot (GPDMA-050 to -052) |
| A channel holds a wrap until it takes it, one per channel | hardware's for one: a timer holds its update request until the acknowledge (TIM-060 to -064) |

No convention remains in when the board judges a request. The order among the masters is one, but the requests come
after all of them.

No event leads to another at its own instant, but for a list's next descriptor and a start.

**A start acts at the instant of its write:** `CTRL.EN` at t loads a list's descriptor at t, and what's wrong with
the start or the descriptor sets `ERR` at t. An access of a register after it, also at t, sees that.

## The lines
Line n is the interrupt 100 + n on every platform: lines 0 to 7 are the channels of
[`BenchDma`](bench-dma.md), line 8 its 2D unit, and line 9 the idle event of the second `BenchFifo`.
The AN505 has these interrupts as its expansion inputs 68 to 77, and uses none past interrupt 67 (QEMU 11.1.2
`hw/arm/mps2-tz.c:362-382`, `:945-988`, `:1332`). The highest that Renode 1.17.0's `stm32l552.repl` drives is 99, and
its NVIC takes up to 512 (`NVIC.cs:2780`).

`bench/firmware/common/vectors_lines.c` holds the vectors of the interrupts 0 to 109, `LineN_Handler` for each line.
Only firmware that takes a line's interrupt links it, so the vector table of every other ELF stays 16 words.

## What a core sees of memory
Registers are exact at every access. Memory isn't: the board moves the beats that are due when the core accesses it or
when its timer fires. So a core that reads a destination between the two sees older bytes than on hardware, and one that
writes a source late may still change a beat that was due. Firmware on the competitors keeps two rules:
- It reads a buffer behind the channel only after a read of that channel's `COUNT` or `STATUS`, or after its interrupt.
- It writes a source ahead of the channel only after the same.

## The models in sim
`sim-model-bench`'s module `board` has a module per peripheral: `BenchFlag`, `BenchCounter`, the `BenchFifo`s (`Fifos`),
`BenchPort`, `Timer`, `Converter`, `ClockBlock`, `BenchDma`, and `Uart`, each a `MemoryView` with a 4 KB target of
`BenchMachine`. Port A of the GPIO model of its module `gpio` ([pads](pads.md)) is a target of 24 bytes, and the
external model behind its pins is `Keyboard` of its module `keyboard`. The two `BenchFifo`s are one model behind two targets,
the two ends of one wire. They have the C model's form in sim's terms, and no mechanism of their own:

| Part | C model | sim |
|---|---|---|
| reads and writes at t | `read`, `write` | the peripheral's `MemoryView` |
| the next event | `next`, `fire` | its slot in the agenda, `View::wake_at`, and its wake-up |
| an effect on another | a function between files | an `Output`, a connection, a reaction |
| a beat, a pixel, a descriptor | `bench_board_master_read`, `_write` | a [master's](masters.md#a-masters-wake-up) `Step`s |

In sim `BenchFlag` and `BenchCounter` count t from the core's cycle ([a count at an
access](signals.md#a-count-at-an-access)). The models' design is in the rustdoc of the private modules `board` and
`machine`.

### The UARTs in sim
- **The transmitter** puts each frame onto its line as one `Digital::bits`, and wakes at the frame's end, where the
  next one starts.
- **The receiver** is a decoder, `Receiver`, of a line with no clock: after a fall only time counts, so it finds
  the samples ahead and takes them all at the stop sample, its one wake-up per byte. A line known ahead and one
  that firmware toggles so cost the same. A start that the line takes back before its sample costs one wake-up more, at
  that sample. The idle line costs none: only `SR`'s read sees it, and follows the line up to its instant.

### The keyboard in sim
`Keyboard` works out its columns anew at each reaction and wake-up, from what the rows,
play, and the list hold from the instant on, so the order of two changes at one instant changes nothing. It wakes at
the list's next entry, once per instant of the list, and at the next edge of a row with a key down, where the row's
signal tells an edge ahead, such as a clock's. Play holds a level between its changes: an edge ahead starts nothing.

### `BenchDma` in sim
`BenchDma` is the machine's one master beside the core. No model reads the state of another: a request is a line.

```text
 BenchFifo 0, 1 ── ITEM: a level ─┐                                 ┌─ a rise: a beat 4 cycles on, for each idle channel
                ── PLACE: a level ┼─► BenchDma's inputs: reactions ─┤  a fall: takes back a request of its own cycle
 BenchCounter 0, 1, 2 ── WRAP: ───┘                                 └─ a pulse: the same beat, or held, or `OVR`
          ▲          a pulse
          └── LISTENS: a level ── BenchDma: a channel that is on has this counter as its request
```
- **Lazy between plain bytes** ([lazy transfers](interceptors.md#lazy-transfers)): the framework moves these units where
  something looks, and the wake-ups are those of the flags. The rest is eager, each beat and each pixel at its own
  instant. Either way memory is exact at every access of the core, without [the rules of the
  competitors](#what-a-core-sees-of-memory).

  | Transfer | Kind |
  |---|---|
  | a block by software whose two addresses advance, each a multiple of `SIZE`, a circle's lap too | lazy, a copy |
  | a block at a request, one with an address that stands still, or one of a list | eager |
  | an operation of the 2D unit whose lines go forwards, each address a multiple of a pixel, and whose inputs share no byte with the output or are the output's own pixels in its format | lazy, by the unit's transform |
  | any other operation | eager |

  Each is eager where its bytes aren't plain, such as a register, a write into flash, or a beat past a memory's end, and
  where it conflicts with another.
- **The plan of a list's block** names its status word and the next descriptor too, since a plan must name what a wake-up
  reaches before the wake-up's instant.
- **A request judged after the last access of its cycle** needs no wake-up of its own: the last change of the line in
  that cycle decides, whoever made it. A request that a fall takes back leaves the master one wake-up that finds nothing
  due.
- **Only a line that time alone changes is an event:** the next arrival at a `BenchFifo` that holds nothing, the next
  place that frees while all 8 hold an item, the idle event with its enable, and a counter's wrap while a channel
  listens.
- **The memories that a beat reaches** are a constant that the compiler takes from the chip's description, since a
  master can't ask the bus what it routes. A write into flash is no error: the bus routes it, and flash stores
  nothing.

## Overrun
The timers, the UARTs, the converter, and the clock block each set an overrun flag when firmware misses an event: a
timer's `UIF` or `CCIF` set again before a read, or a capture into a full FIFO; a byte into a full receive FIFO, or a
`TDR` write into a full transmit FIFO; a code into a full ring, or a conversion start during
one; `SWF` set again before a read, or an update of a timer on the bus clock while `SWF` holds 1. Each kernel fails its
self-check on any `OVR`, on every platform, sim's included. A rate that misses the budget goes to the human, not into a
tolerance (`FAILED_APPROACHES.md`, "A timer workload that saturates the core").

## Events
An event is a model event the firmware consumes: a wrap (a timer's update, not a forced one), a match, a code, a
capture, a switch, a byte (one that enters a receive FIFO). Each model counts them per kind: the C model's
`bench_board_events`, and `BenchMachine::events`, whose `BoardEvents::kinds` lists them in the C model's order. Both
count too the beats of `BenchDma`, over all channels and per channel, and their bytes, `SIZE` once per beat, the 2D
unit's pixels and their output's bytes, and the blocks, halves, marks, and idle events: sim in
`BenchMachine::dma_events`, whose `DmaEvents::kinds` has the C model's order. It takes an instant, since the model notes
an idle event that no enable waits for at its next operation only. A refused beat counts as no beat, and a block whose
status word the bus refuses as no block. No kernel prints them. A kernel's events are the kinds it consumes, K1 wraps;
K2 matches; K3 bytes; K4 codes; K5 captures and `TIM3`'s wraps; K6 switches and wraps. The mix's shares of events come
from QEMU `-icount`: a debug build of the C model (`BENCH_BOARD_PRINT_EVENTS`) prints its counts at a write to `CLK` +
0xFFC. Only a debug build of firmware makes that write (`BENCH_EVENTS`): `sigbench`'s mix after its window, and
[`dmabench`](benchmarks.md#dmabench) at both ends of the window. Each `sigbench` kernel's events per call are in [the
kernels' README](../../bench/firmware/sigbench/README.md#one-call-of-each-kernel).

## The connections
`Chip::CONNECTIONS` holds 47, in the order of their producers' bases, each from a line of a `Producer` to a
`Consumer`; a reaction acts as the C model acts inside the source event, at its instant.

| Producer's line | Consumer's input | Signal | The consumer's reaction |
|---|---|---|---|
| `TIM0`..`TIM2` `UPDATE` | `TIM1`..`TIM3` `trigger` | a pulse | `EN` and `TRGEN`: a start; with `CAPSEL` 2, in a wake-up at the instant ([Two changes in one wave](#two-changes-in-one-wave)) |
| `TIM0` `UPDATE` | `ADC` `trigger` | a pulse | `EN` and mode 1: a conversion |
| `TIM0` `START` | `ADC` `origin` | a pulse | none: mode 1's τ counts from the input's last change |
| `TIM0`..`TIM2` `OUTPUT` | `TIM1`..`TIM3` `edge` | a level | counting with `CAPSEL` 2: a capture of `CNT` |
| `TIM0`..`TIM3` `BUS_UPDATE` | `CLK` `bus_updates` | a pulse | `SWF` set before the instant: `OVR` |
| `TIM3` `UPDATE` | `CLK` `switch` | a pulse | a write pending: the switch, `SWF`, the bus clock set |
| `CLK` `BUS` | `TIM0`..`TIM3` `bus` | a clock | on `CKSEL` 3: the edges after the switch on the new clock, the slot again |
| `CLK` `ENR0` + n | `TIMn` `gate` | a level | none: the timer's callbacks read the input |
| `BenchFifo` 0, 1 `ITEM`, `PLACE` | `BenchDma` `levels` | a level | a rise is a request, and a fall takes back one of its own cycle |
| `BenchCounter` 0 to 2 `WRAP` | `BenchDma` `wraps` | a pulse | a request, held by a busy channel |
| `BenchDma` `LISTENS` + n | `BenchCounter` n `listened` | a level | the counter's slot: its next wrap, or none |
| `BenchFifo` 0, 1 `SENDS` | the other's `sent_to` | a pulse | that end's slot, where it waits for an arrival |
| `BenchDma` `LINE0` + n, `BenchFifo` 1 `IDLE_LINE` | the core's interrupts 100 to 109 | a level | [the record of the core's lines](interrupts.md#interrupt-lines) |
| `UARTn`'s transmit line | the port's signal `n` that leaves the chip | a frame | each pin of the signal drives it |
| the port's signal `n` that enters the chip | `UARTn` `rx` | a frame, or a level per write | the decoder's `on_line`, the slot again |

A pulse is high for one bench cycle from its event's instant (`BenchCycle::trigger`), and a reaction to one acts on the
pulse's rise (`Change::edge`). A timer pulses `BUS_UPDATE` at an update only while `CKSEL` is 3.

`Board::CONNECTIONS` holds 41. Of each of the UARTs' two nets, four: what its two pins do to it, and what it gives both.
A byte so reaches the other UART in the waves of the write that sends it: the transmit line, the pin, the net, the other
pin, the receive line. Of each of the keyboard's 11 nets, three: what the pin does to it, what it gives the pin, and the
keyboard's end, which reads a row or play and drives a column. A scan of K5's so reads the keys in the waves of its
write: the row's pin, the net, the keyboard, the column's net, the pin.

## Two changes in one wave
A consumer that takes two changes in one wave takes them in the list's order, which `reactions-are-local`
([signals](signals.md#invariants-not-enforced-by-types)) makes invisible only where its reactions commute. The C
model fires one event at a time in a fixed order, so two of its rules hear the order; the Rust models state each so
that its result is the same in either order:
- **`CLK`'s bus update and switch at one instant.** When `TIM3` runs on the bus clock, its update pulses `BUS_UPDATE`
  and `UPDATE` in one wave. The C model checks `OVR` before the switch, and fires `TIM0` to `TIM3` in order at one
  instant, so a bus timer's update sees `SWF` from before the instant. The rule: a bus update at `t` sets `OVR` only
  where `SWF` rose before `t`; `CLK` keeps the instant of its last switch, and a switch at `t` doesn't count.
- **A trigger and an edge at one instant.** A timer with `TRGEN` and `CAPSEL` 2 gets both at the previous timer's
  update: the previous timer's output rises at its period's start, and the same update triggers the start. The C
  model captures before the restart. The rule: an edge at `t` captures the count of the run before a trigger's start
  at `t`, and nothing where the timer stood still. Such a timer takes a trigger by setting its slot to `t`, as a
  reaction may ([`wake-not-before-now`](agenda.md#invariants-not-enforced-by-types)), and starts in that wake-up,
  after the wave: every edge of the wave sees the run before the start, and an access at `t` sees the started run,
  since the bus wakes the due models before a callback. Every other timer starts in the reaction.

`BenchDma` can take several requests in one wave, and hears no order either: a channel has one request line, so two
lines never meet in one channel, and arming the master's slot takes the earlier of two instants.

## The window's hand-worked cases
The cases that belong to no one peripheral, in [the notation of the others](bench-peripherals.md#the-hand-worked-cases);
a register is `FLAG`, `CTR`, `FIFO`, `PORT`, `PORT2`, `TIM0`, `ADC`, or `CLK` and its name, `R16` reads a halfword, and
`+0x...` is an offset from the base. `test_window.c` checks them against the C model, and `board/tests.rs` against the
Rust models.

| Case | Accesses, in order | Reads |
|---|---|---|
| faults and offsets with no register | `@0 R +0x12000`, `@0 R +0x1F000`, `@0 R16 +0x1010`, `@0 R +0x0014`, `@1 W +0x0FFC 5`, `@2 R CTR.UP` | the first three a bus error; 0, 2 |
| the empty slots | `@0 R` and `@0 W` offsets in the slots 18, 19, 21, and 31 | each a bus error (`BENCH_BOARD_UNMAPPED`) |
| one clock for every peripheral | `@0 W FLAG.DELAY 2`, `@1 W FLAG.START 0`, `@2 R PORT.OUT`, `@3 R PORT2.OUT`, `@4 R FLAG.STATUS` | 0, 0, `0xFF01` |
| time that passes without an access | `@0 W FLAG.DELAY 100`, `@10 W FLAG.START 0`, `@109 R FLAG.STATUS`, `@110 R FLAG.STATUS`, `@199 W CTR.RELOAD 9`, `@200 W CTR.CTRL 1`, `@1205 R CTR.VALUE`, `@1205 R CTR.STATUS`, `@1209 R CTR.STATUS`, `@1210 R CTR.STATUS`, `@5000 R CTR.UP` | 0, `0xFF01`, 4, 1, 0, 1, 5000 |
| two accesses at one instant | `@5 W FLAG.START 0`, `@5 R FLAG.STATUS`, `@5 W CTR.RELOAD 2`, `@5 W CTR.CTRL 1`, `@5 R CTR.VALUE`, `@8 R CTR.VALUE`, `@8 R CTR.STATUS` x 2, `@8 R CTR.UP` x 2, `@8 W FIFO.CTRL 0x10`, `@8 R FIFO.RX` x 2 | `0xFF01`, 2, 2, 1, 0, 8, 8, 0, 1 |
| time backwards | `@10 R CTR.UP`, `@9 R` a register of `CTR`, `FLAG`, `FIFO`, and `PORT`, `@10 R CTR.UP` | 10, `BENCH_BOARD_TIME` each, 10 |
| time backwards at a timer | `@10 R TIM0.CNT`, `@9 R TIM0.CNT` | 0; `BENCH_BOARD_TIME` |
| time backwards at another slot | `@10 R CTR.UP`, `@9 R` a register of `TIM0`, `ADC`, and `CLK`, `@12 R TIM0.CNT`, `@11 R` a register of `CTR` and `PORT2`, `@12 R CTR.UP` | 10, `BENCH_BOARD_TIME` each, 0, `BENCH_BOARD_TIME` each, 12 |

The C test takes no `R16` access, since `bench_board_read` has no width and each host refuses a narrower access. The
Rust tests have no form of time backwards, since sim's time never runs back. Beyond the table, the C test checks the end
of the filled slots, unaligned offsets, a write to an empty slot, and `bench_board_reset`.

## Tests
- **The hand-worked cases:** `tools/bench/peripherals/test_*.c`, a file per peripheral, `test_window.c`, `test_rate.c`,
  and `test_events.c`, each compiled with the host's `cc` and run by `tools/bench/test_peripherals.py` in `./x
  test-tools tools/bench`, `bench_board_events` after the wrap, chain, code, and switch cases among them; the same cases
  as unit tests in `sim-model-bench`'s `board/tests/`. A wrong rule in the C model would pass every competitor alike.
- **The keyboard** (`tests/unit/keyboard.rs`) on a board of its own, each script with the connections in both orders and
  the lines of one instant set in one wave and in turn: rows, play, and the list changing 1 ps before, at, and 1 ps
  after each other, and random lists and lines against a reference that looks at each 1 ps, the wake-ups too. The
  traces' scenario `keys` reads every row between every two entries, so a difference of the models' two lists shows.
- **The UARTs** (`board/tests/uarts.rs`): the same bytes by `UART0` and by writes of the port at the instants of the
  same edges, at equal and at different settings, and with `UART1` turned off and on or its `BRR` changed a cycle
  before, at, and a cycle after each edge and sample; a byte of `UART0` that firmware reads from the port's `IDR`; the
  wake-ups per byte. `Receiver` runs against a reference that looks at the line at every cycle, on random lines,
  formats, and changes (`board/uart/tests.rs`).
- **The bound:** `test_rise.c` steps one board cycle by cycle beside a second one that goes from bound to bound, over
  6 000 seeded configurations, with writes and reads of the core between, many in the cycle of a request, and compares
  the cycle at which every line rises.
- **The hosts:** [the probe](bench-competitors.md#the-probe).
- **The rate:** `test_rate.c`, at 7 cycles per 4 instructions: the instants 0, 1, 3, and 4 are the cycles 0, 1, 5, and
  7; `bench_board_reset` keeps the rate, `bench_board_rate` refuses a 0, and the board holds a count past 64 bits.
  `tools/bench/test_rates.py` checks the rate in an adapter's command and in a reference entry's key, and that
  `rates.py` passes only the table it counted; `rates.rs` of the benchmark tests holds the committed table to the ELFs
  and the stored windows. `tools/bench/test_dmabench.py` checks that a reload goes by its ELF's rate, and that a changed
  rate changes the key of each competitor's build.
- **The differential traces:** `tools/bench/peripherals/sig_traces.c` includes the C model's files and prints seeded
  traces of accesses at bench instants over the kernels' configurations, each read's value and the event counts at the
  end; `tools/bench/test_sig_traces.py` checks that `crates/sim-model-bench/tests/data/sig-traces.txt` is its output,
  and a unit test replays each trace on the Rust models, every read and count compared. The traces leave out the [open
  rules](#limits): the driver writes no `CTRL` that changes `CKSEL` or `TRGEN` while `EN` holds 1, and drops a trace in
  which a trigger restarts a timer at the instant of that timer's own event.
- **`BenchDma`'s traces:** `tools/bench/peripherals/dma_traces.c` does the same for the channels, the 2D unit, the
  `BenchFifo`s, and the counters, 16 scenarios of 8 seeds, with the words of memory before the start, the core's reads
  and writes of memory, and the lines. Three steps in ten bring the core to the cycle of an arrival, a freed place, or
  a wrap. `tools/bench/test_dma_traces.py` checks `crates/sim-model-bench/tests/data/dma-traces.txt`, and a unit test
  per scenario replays it. One scenario moves between any two registers and memory, with any `SIZE` and `REQ`, a bad
  `NEXT`, and an `AREA` with a 0. The traces leave out two things, which cases of `board/tests/dma.rs`, `dma/more.rs`,
  and `dma_2d.rs` hold: a refusal by a target's state, which the C board shows at its next advance, and a beat into
  flash, which the C driver's bus doesn't have.
- **The interrupts:** `board/tests/dma_core.rs` wakes a core by each line, out of `WFI` and out of `WFE`, at the line's
  own cycle.
- **The kernels:** every `membench-registers`, `sigbench`, and `dmabench` ELF is an entry of the [benchmark
  tests](benchmarks.md#the-benchmark-tests), its lines in the `expected.txt` of its list the oracle the competitors
  agreed on; the counts of [`dmabench`](benchmarks.md#dmabench) that the data fixes are the C model's;
  `tools/bench/test_membench.py`'s `MembenchRegistersTest` checks that every kernel of the part has its ELF, the mix's
  line order, and that a line changed by one bit fails.
- **QEMU's tree:** `tools/tool/test_qemu.py` checks that another device or model has another tree, and that the build
  installs into the tree the adapters run.

## Limits
- `BenchFlag`'s and `BenchCounter`'s `IE` act on nothing, and the pins of a `BenchPort` reach no other model. The rest
  of the board is a [planned](../planned/bench-board.md) design.
- An unaligned offset is `BENCH_BOARD_UNMAPPED` in the C model and UNALIGNED in sim, a fault either way; no kernel makes
  one.
- Two rules of the timers that no kernel reaches stay open, in both models:
  - A `CTRL` write that changes `CKSEL` or `TRGEN` while `EN` holds 1 stops and restarts in one operation in the C
    model, two edges that sim's `OUTPUT`, a level set twice, delivers as none.
  - A trigger that restarts a counting timer at the instant of its own event: the C model drops it by its fixed order
    (converter, `TIM0` to `TIM3`), and sim fires it, since the wake-ups of an instant come before its waves.
- Firmware that forgets the port's `MODE` passes on the competitors, whose UARTs are always joined and whose
  keyboard is always connected, and hears nothing on sim.
- Play raised at the instant 0 starts the keyboard's list in the C model and not on sim, where a level from reset is no
  edge ([pads](pads.md#how-it-works)). No core writes there, since it runs instructions before its first store.
- The C model and the Rust models are two models of one behavior; the competitors share the C model, so their
  agreement checks the adapters and the firmware, and the Rust models are the independent check. For `BenchFlag`,
  which the traces don't reach, the hand-worked cases and the checksums are the only checks of agreement, the
  checksums only on what the kernels reach. A difference goes to the rule here, not to a test's edit.
- The rates of the bench clock leave three gaps:
  - **In a mix, only the window holds sim's instructions.** `sigbench`'s runs at one rate, its window's average of
    1.654, while its kernels' own rates are 1.25 to 1.86: on a competitor an event of K4 holds 0.76 of sim's
    instructions and one of K6 1.12, on 3.0 % and 10.3 % of the mix's guest time. So does `membench-registers`' mix, at
    1.543 for kernels of 1.32 to 1.69, and `dmabench`'s, at 1.945 for kernels of 1.40 to 2.00.
  - **A window that spins through a fixed time and also computes** has two rates, and its ELF one, their average. The
    computing is as many instructions at any rate, while the spin, which costs sim more cycles per instruction, holds
    more of them at the average. So a competitor executes more instructions than sim: in `dmabench-message-poll`,
    whose polls cost 2.0 cycles an instruction and whose sums 1.38, 5.3 %, in `message-irq` up to 4.0 %, `copy` 1.7 %,
    `head` 1.6 %, `2d-poll` 1.4 %, and in the mix 2.0 %. In the other five it's under 0.4 %. A comparison of wall times
    is off by about that percent, in sim's favor.
  - **A changed cost that moves no cycle of a window** leaves the table stale, and no test shows it. It's the
    normal case: a timer's or a transfer's event ends the window, not the count of polls before it or the work beside
    a sleep. So [`rates.py` runs after such a change](#the-guests-time).

## Decisions
- One bench machine with every bench peripheral for every benchmark, in sim and on the competitors, and no list of
  peripherals per benchmark. Why: a peripheral can serve several benchmarks, and a benchmark on a machine of its own
  hides what a change costs the others, which the speed check shows on a shared one; the bench machine's real route over
  many windows is a cost the CPU-only machine hid.
- One window of contiguous slots. Why: a later peripheral moves no other, so it changes no ELF.
- One fixed base, `0x4040_0000`, on every platform, named by a header of constant addresses. Why: every platform has
  room there, so one constant serves all, and no adapter reads an address from the ELF.
- One way to write a bench peripheral, and a file and a module for each. Why: a peripheral more is a file, a module, and
  a slot, with no second dispatch, state, or test harness.
- One clock for the board, the guest's time, so `membench-registers` too runs only on sim, QEMU `-icount`, and Renode.
  Why: a peripheral that counts its accesses can't act at an instant of its own, raise an interrupt, or move memory.
- The order at one instant follows hardware: the edge's changes, then the cycle's accesses; only the order among the
  masters is a convention. Why: an access on hardware comes after the edge and sees it, and the arbiter's order isn't a
  peripheral's.
- The board judges a request after the last access of its cycle, the core's too. Why: on hardware the core's access
  comes in the cycle after the edge, and the DMA sees a request only from its next slot.
- Ten lines, the interrupts 100 to 109 on every platform. Why: one vector table for all.
- The board counts the bytes moved. Why: a mix's shares are bytes.
- An event at an instant is visible to a core access at that instant. Why: the agenda has it so, and hardware does where
  an access's instant is the edge at which its instruction starts.
- No marker peripheral: the firmware triggers and ends with `BKPT` and reports through `bench_out`. Why: one
  mechanism per concept.
- The board takes each access's instant from the guest's time. Why: firmware then does like work per event on
  every platform, so the wall-time comparison is fair. So only QEMU `-icount` and Renode run `sigbench`, beside sim,
  in `./x bench-reference`.
- A competitor's bench clock advances by sim's cycles per instruction of the ELF, not by a cycle per instruction. Why:
  at one cycle each, a competitor executes up to 2.0 times sim's instructions where a window spins, and the wall-time
  comparison counts that as sim's speed.
- The rate leaves out the cycles asleep and in exceptions' entries and returns. Why: a competitor's core executes no
  instruction in either, so with them the clock would run up to 227 times too fast in a window that sleeps.
- One rate per ELF, the mix's too. Why: a rate per kernel inside the mix needs a word that the firmware writes to the
  board, on sim too.
- The count of sim's instructions is an example of its own, not a mode of the runner `bench`. Why: `./x bench-reference`
  times that runner, and its binary is in every key of sim's entries.
- The core at 160 MHz in every kernel. Why: a core cycle is then a bench cycle, so one rate per ELF turns a
  competitor's instructions into bench cycles; the `clock_input.rs` tests of `sim-model-cortex-m` cover a core clock
  switch's correctness.
- A differential test of seeded traces from a C driver, replayed on the Rust models. Why: the hand-worked cases cover
  each rule once; the traces cover the kernels' configurations, and the committed file keeps the Rust test free of a
  C build.
- The open rules stay open and out of the traces. Why: no kernel reaches them, and Rust models that followed the C
  model's fixed order would hear the order within a wave.
