# The bench peripherals

Crates: `sim-model-bench`
Read first: [the bench board](bench-board.md), their window, their clock, and their two models

The bench peripherals are the test hardware of [the bench board](bench-board.md): each holds exactly the register
behavior that a kernel of [the benchmarks](benchmarks.md) needs, and any benchmark may use any of them. This file is
their one specification: a section per peripheral, with its registers, its rules, and its hand-worked cases, which the C
model and the Rust models both keep. `BenchFlag`, the first
`BenchCounter` and `BenchFifo`, and the two `BenchPort`s serve the kernels of
[`membench-registers`](benchmarks.md#membench), which poll a flag, read a time base, re-read a status register, move
items through a FIFO, stream set and clear writes, and reprogram a port; the four timers, the converter, and the clock
block serve [`sigbench`](benchmarks.md#sigbench), whose kernels poll their signals, and so do the two UARTs and the GPIO
port that carries their lines and those of a keyboard. `BenchDma` is a second master of the
bus, with two more `BenchCounter`s and a second `BenchFifo` to pace it, in [a file of its own](bench-dma.md).

```text
 BenchFlag   BenchPort x 2                                 no connection: a function of the access's instant

 BenchCounter x 3 ──a request per wrap──► BenchDma         the two BenchFifos: one wire, both ways
 BenchFifo x 2 ──requests──► BenchDma                      BenchFifo, slot 12: idle ──► line 9

 TIM0 ──update, output──► TIM1 ──update, output──► TIM2 ──update, output──► TIM3
  │ update, start                                                            │ update
  ▼                                                                          ▼
 ADC                         CLK ──bus clock, a gate each──► TIM0 to TIM3    CLK: the switch

 UART0 ──transmit──► PORTA: PA0 ──► a net ──► PA3 ──► UART1, and back by PA1, a net, and PA2
                     PORTA ──rows, play──► a keyboard outside the chip ──columns──► PORTA
```

`TIM0` to `TIM3` are the timers, `ADC` is the converter, and `CLK` is the clock block; [the
connections](bench-board.md#the-connections) lists each arrow of the timers, the converter, the clock block, and the
UARTs. A line
is an interrupt ([the board's lines](bench-board.md#the-lines)).

## The rules of every peripheral
- A register is a 32-bit word. An offset inside a slot that names no register reads 0 and ignores a write,
  but in [the port](#the-gpio-port).
- Every register reads 0 at reset, but those that a section names.
- Each access happens at the bench cycle t of its instant ([the guest's time](bench-board.md#the-guests-time)). Every
  rule below reads its time as t, and an access at t sees what happens at t ([one
  instant](bench-board.md#time-and-clocks)).
- "W1C": a written 1 clears the bit. A flag's enable, a bit `...IE` of `CTRL`, raises a line together with its
  flag; a line is a level, and a clear of the flag or of the enable lowers it at once.

### The hand-worked cases
Each case starts at reset, the C model at a rate of 1 to 1. `@t W r v` writes v to the register r at the instant t,
and `@t R r` reads it; `x n` makes an access n times. A read's expected value stands in the last column, in the order
of the reads. The machine's bus is 64 KB of RAM at 0, all 0, which refuses each write from 0xE000 to 0xEFFF by its
state: the range has a route, so no check at a start shows it. From 0xC000 to 0xCFFF a write has no
route. `@t M a` reads the word (`M16` the halfword) at its
address a, `@t L` the board's ten lines as a mask; `M a = v` is the RAM before, or with `@t` a write by the core.
`RAM4` is the words 1, 2, 3, 4 at 0. A case of two peripherals stands at the one that consumes the other's signal, and
the cases that belong to none are [the window's](bench-board.md#the-windows-hand-worked-cases).
`tools/bench/peripherals/test_<peripheral>.c` checks each case against the C model, and `sim-model-bench`'s
`board/tests/<peripheral>.rs` against the Rust models, with the RAM at SRAM's base. sim's bench machine has no range
that takes a read and has no route for a write, so a case of one runs there at the RAM's end, which has no route at
all.

## `BenchFlag`
Slot 0, +0x0000. Registers: +0x00 `CTRL`, +0x04 `START`, +0x08 `DELAY`, +0x0C `STATUS`, +0x10 `DATA`.
- `CTRL` keeps bit 0 (`IE`, which acts on nothing), `DATA` 32 bits, `DELAY` bits 24:0; `START` reads 0.
- `STATUS`: bit 0 `F` and bits 15:8 `AUX`, eight flags that set with `F`. A `START` at t clears all nine and sets them
  for every access at t + `DELAY` or later, the `DELAY` of that moment: a read at exactly t + `DELAY` sees them set,
  and `DELAY` 0 sets them at the `START` itself. A `START` while they're pending moves the moment.
- A write to `STATUS` clears the written bits already set (W1C); a bit not yet set stays pending.

| Case | Accesses, in order | Reads |
|---|---|---|
| reset | `@0 R` each register, a cycle apart | 0 each |
| `F` at `START` plus `DELAY` | `@0 W DELAY 3`, `@1 W START 0`, `@2 R STATUS`, `@3 R STATUS`, `@4 R STATUS` | 0, 0, `0xFF01` |
| `DELAY` 0 | `@0 W START 0`, `@1 R STATUS` | `0xFF01` |
| a W1C before `F` sets | `@0 W DELAY 3`, `@1 W START 0`, `@2 W STATUS 1`, `@3 R STATUS`, `@4 R STATUS` | 0, `0xFF01` |
| a W1C after `F` sets | `@0 W START 0`, `@1 W STATUS 0x101`, `@2 R STATUS` | `0xFE00` |
| a `START` while pending | `@0 W DELAY 2`, `@1 W START 0`, `@2 W START 0`, `@3 R STATUS`, `@4 R STATUS` | 0, `0xFF01` |
| `BenchFlag`'s bits | `@0 W CTRL 0xFFFF_FFFF`, `@1 R CTRL`, `@2 W DELAY 0xFFFF_FFFF`, `@3 R DELAY`, `@4 W DATA 0x1234_5678`, `@5 R DATA`, `@6 R START` | 1, `0x01FF_FFFF`, `0x1234_5678`, 0 |

## `BenchCounter`
Slots 1, 13, and 14, `CTR` at +0x1000, `CTR2` at +0xD000, and `CTR3` at +0xE000: counters 0, 1, and 2.
Registers: +0x00 `CTRL`, +0x04 `RELOAD`, +0x08 `VALUE`, +0x0C `STATUS`, +0x10 `UP`.
- `CTRL` keeps bits 1:0: bit 0 `EN`, bit 1 `IE`, which acts on nothing.
- A restart happens at a write of `RELOAD` and at a `CTRL` write that sets `EN` from clear; a restart at w sets
  `VALUE` to `RELOAD` and clears `WRAP`.
- While `EN`, a read at t sees n = t - w steps since the restart: `VALUE` is `RELOAD` - (n mod (`RELOAD` + 1)), and a
  reload happens at each n that's a multiple of `RELOAD` + 1 greater than 0.
- A `CTRL` write that clears `EN` holds `VALUE`, and `WRAP`, at their values then; any other `CTRL` write leaves the
  counting alone.
- `STATUS` bit 0 `WRAP` reads 1 when a reload happened since the restart or since the last `STATUS` read that returned
  it set, however many; that read clears it.
- `UP` is t modulo 2^32.
- Each reload is a request to every channel of [`BenchDma`](bench-dma.md) that waits for that counter.

| Case | Accesses, in order | Reads |
|---|---|---|
| reset | `@5 R CTRL`, `@6 R RELOAD`, `@7 R VALUE`, `@8 R STATUS`, `@9 R UP` | 0, 0, 0, 0, 9 |
| a reload, `WRAP` read once | `@0 W RELOAD 2`, `@1 W CTRL 1`, `@2 R VALUE`, `@3 R VALUE`, `@4 R VALUE`, `@5 R STATUS`, `@6 R STATUS` | 1, 0, 2, 1, 0 |
| two reloads, one `WRAP` read | `@0 W RELOAD 1`, `@1 W CTRL 1`, `@2 R VALUE`, `@3 R VALUE`, `@4 R VALUE`, `@5 R STATUS`, `@6 R STATUS` | 0, 1, 0, 1, 0 |
| a `RELOAD` write restarts and clears `WRAP` | `@0 W RELOAD 1`, `@1 W CTRL 1`, `@2 R VALUE`, `@3 R VALUE`, `@4 W RELOAD 5`, `@5 R STATUS`, `@6 R VALUE` | 0, 1, 0, 3 |
| `EN` held, set, and other `CTRL` writes | `@0 W RELOAD 5`, `@1 W CTRL 1`, `@2 R VALUE`, `@3 W CTRL 3`, `@4 R VALUE`, `@5 W CTRL 0`, `@6 R VALUE`, `@7 R VALUE`, `@8 W CTRL 1`, `@9 R VALUE`, `@10 R CTRL` | 4, 2, 1, 1, 4, 1 |
| `UP` modulo 2^32 | `@0xFFFF_FFFF R UP`, `@0x1_0000_0000 R UP` | `0xFFFF_FFFF`, 0 |

## `BenchFifo`
Slots 2 and 12, `FIFO` at +0x2000 and `FIFO2` at +0xC000: `BenchFifo` 0 and 1, the two ends of one wire. Each holds 8
items to read and 8 to send. Registers:

| Offset | Register | Behavior while `READY` is 0 |
|---|---|---|
| +0x00 | `CTRL` | bit 0 `SRC`: the source runs; bit 1 `IE`: the enable of `IDLE`; bit 2 `DMAEN`: the requests of both sides; bit 3 `WIRE`: items come from the other `BenchFifo`, and `SRC` has no effect; bit 4 `READY` |
| +0x04 | `PERIOD` | 32 bits, the cycles per item of the source and of the sending side, and the unit of the idle time; 0 acts as 1 |
| +0x08 | `RX` | a read takes the oldest item, 0 when empty |
| +0x0C | `STATUS` | bit 0 `NE`; W1C bits 1 `OVR`, 2 `IDLE`, 3 `TXOVR`; bits 11:8 the items held, 0 to 8; bits 15:12 the items not yet sent, 0 to 8 |
| +0x10 | `TX` | a write sends an item |

- **`READY`** is a mode without time, `membench`'s. While it's 1, each `RX` read returns the next item of a 32-bit
  counting sequence and advances it, `STATUS` reads `0x101` (`NE`, the level 1), and the peripheral ignores writes to
  `TX` and `STATUS`. The sequence starts at 0, and a write of `READY` neither restarts nor advances it. The rest of
  the block, the timed side, is then at reset: a write that sets `READY` stops the source, drops the items held and
  those on their way out, ends a running idle time, and clears `OVR`, `IDLE`, and `TXOVR`; `CTRL`'s other bits and
  `PERIOD` keep their values. A write that clears it starts from there.
- **The source** runs while `SRC` is 1 and `WIRE` and `READY` are 0. Started at s, by the write that brings this
  about, also one that clears `WIRE` or `READY`, it delivers the item k, from 0, at s + (k + 1) x `PERIOD`. A
  write that ends it drops the next item; one that leaves it running changes nothing. Each start counts from 0; the
  count of `READY`'s sequence is another.
- **Sending:** an item written at w arrives at the wire's other end at max(w, the arrival of the item before) +
  `PERIOD`, the sender's. It holds one of 8 places until then. A write with all 8 taken sends nothing and sets `TXOVR`.
  An item whose other end has `WIRE` 0 or `READY` 1 at its arrival ends there: no `OVR`, and no arrival for `IDLE`.
- **The wire** joins the two `BenchFifo`s in both directions.
- **An arrival** at a `BenchFifo` with 8 items gets lost and sets `OVR`.
- **`IDLE`** sets once, two of the receiver's `PERIOD`s after the last arrival, a dropped one included, if no other
  comes up to and at that instant. An arrival starts the time anew, and `READY` ends it; nothing else does, neither a
  write to `WIRE`, `SRC`, or `IE` nor a read.
- **The requests:** with `DMAEN`, one while it holds an item, and one while a place is free.
- **The line** is high while `IDLE` and `IE` are both 1. Only `BenchFifo` 1's reaches the interrupt controller, as
  line 9.
- **A `PERIOD` write** acts on what starts after it: the source's next item, every item already written to `TX`, and a
  running idle time keep their instants.

| Case | Accesses, in order | Reads |
|---|---|---|
| reset | `@10 R` each register, a cycle apart | 0 each |
| `READY` and the sequence | `@0 R RX`, `@1 R STATUS`, `@2 W CTRL 0x10`, `@3 R STATUS`, `@4 R RX`, `@5 R RX`, `@6 W CTRL 0x10`, `@7 R RX`, `@8 W CTRL 0`, `@9 R RX`, `@10 R STATUS`, `@11 W CTRL 0x10`, `@12 R RX` | 0, 0, `0x101`, 0, 1, 2, 0, 0, 3 |
| `BenchFifo`'s bits | `@0 W CTRL 0xFFFF_FFFF`, `@1 R CTRL`, `@2 W PERIOD 0xFFFF_FFFF`, `@3 R PERIOD`, `@4 W TX 7`, `@5 W STATUS 0xFFFF_FFFF`, `@6 R STATUS`, `@7 R RX` | `0x1F`, `0xFFFF_FFFF`, `0x101`, 0 |
| the source | `@0 W FIFO.PERIOD 100`, `@0 W FIFO.CTRL 1`, `@99 R FIFO.STATUS`, `@100 R FIFO.STATUS`, `@200 R FIFO.STATUS`, `@200 R FIFO.RX` x 3, `@200 R FIFO.STATUS` | 0, 0x101, 0x201, 0, 1, 0, 0 |
| an overrun | `@0 W FIFO.PERIOD 10`, `@0 W FIFO.CTRL 1`, `@89 R FIFO.STATUS`, `@90 R FIFO.STATUS`, `@90 W FIFO.STATUS 2`, `@90 R FIFO.STATUS` | 0x801, 0x803, 0x801 |
| a source rewritten and stopped | `@0 W FIFO.PERIOD 100`, `@0 W FIFO.CTRL 1`, `@50 W FIFO.CTRL 5`, `@100 R FIFO.STATUS`, `@150 W FIFO.CTRL 0`, `@250 R FIFO.STATUS`, `@250 W FIFO.CTRL 1`, `@250 R FIFO.RX`, `@349 R FIFO.STATUS`, `@350 R FIFO.STATUS`, `@350 R FIFO.RX` | 0x101, 0x101, 0, 4, 0x105, 0 |
| a new `PERIOD` and queued items | `@0 W FIFO.PERIOD 100`, `@0 W FIFO2.PERIOD 1000`, `@0 W FIFO2.CTRL 8`, `@0 W FIFO.TX` x 2, `@0 W FIFO.PERIOD 10`, `@0 W FIFO.TX 3`, `@199 R FIFO2.STATUS`, `@200 R FIFO2.STATUS`, `@209 R FIFO2.STATUS`, `@210 R FIFO2.STATUS` | 0x101, 0x201, 0x201, 0x301 |
| the idle event | `@0 W FIFO.PERIOD 100`, `@0 W FIFO2.PERIOD 100`, `@0 W FIFO2.CTRL 0xA`, `@0 W FIFO.TX 7`, `@99 R FIFO2.STATUS`, `@299 R FIFO2.STATUS`, `@300 R FIFO2.STATUS`, `@300 L`, `@300 W FIFO2.STATUS 4`, `@300 L`, `@900 R FIFO2.STATUS` | 0, 0x101, 0x105, 0x200, 0, 0x101 |
| an item at the idle instant | as the idle event to `FIFO.TX 7`, `@200 W FIFO.TX 8`, `@300 R FIFO2.STATUS`, `@499 R FIFO2.STATUS`, `@500 R FIFO2.STATUS` | 0x201, 0x201, 0x205 |
| nine items sent at once | `@0 W FIFO.PERIOD 100`, `@0 W FIFO.TX` x 9, `@0 R FIFO.STATUS`, `@100 R FIFO.STATUS`, `@800 R FIFO.STATUS` | 0x8008, 0x7008, 8 |
| `READY` stands apart | `@0 W FIFO.CTRL 0x10`, `@0 W FIFO.TX 7`, `@0 R FIFO.STATUS`, `@0 R FIFO.RX` x 2, `@0 W FIFO.CTRL 0`, `@0 R FIFO.STATUS` | 0x101, 0, 1, 0 |
| an item at an end with `READY` | `@0 W FIFO.PERIOD 10`, `@0 W FIFO2.PERIOD 10`, `@0 W FIFO2.CTRL 0x18`, `@0 W FIFO.TX 7`, `@9 R FIFO.STATUS`, `@10 R FIFO.STATUS`, `@20 W FIFO2.CTRL 8`, `@20 R FIFO2.STATUS`, `@100 R FIFO2.STATUS` | 0x1000, 0, 0, 0 |
| `READY` ends a running idle time | `@0 W FIFO.PERIOD 100`, `@0 W FIFO.TX 7`, `@0 W FIFO2.PERIOD 100`, `@0 W FIFO2.CTRL 0xA`, `@100 R FIFO2.STATUS`, `@150 W FIFO2.CTRL 0x1A`, `@150 W FIFO2.CTRL 0xA`, `@150 R FIFO2.STATUS`, `@400 R FIFO2.STATUS` | 0x101, 0, 0 |

## `BenchPort`
Slots 3 and 4, `PORT` at +0x3000 and `PORT2` at +0x4000. Registers: +0x00 `OUT`, +0x04 `SETCLR`, +0x08 to +0x1C `CFG0`
to `CFG5`, +0x40 `BURST`, +0x44 `BINDEX`.
- `OUT` keeps bits 15:0, the pins; `SETCLR` sets the pins of its bits 15:0, then clears those of its bits 31:16, so a
  clear wins, and reads 0; `CFG0` to `CFG5` store 32 bits each.
- **`BURST`:** a write goes to `CFG[n]`, and n steps through 0, 1, 2, 3, and 0 again; it reads 0. As a timer's burst
  register, one address forwards to four registers. `BINDEX` reads n, and a write sets it to its bits 1:0.
- The two ports are apart: a write to one changes nothing of the other.

| Case | Accesses, in order | Reads |
|---|---|---|
| reset | `@15 R` each register of both, a cycle apart | 0 each |
| `BenchPort` | `@0 W PORT.OUT 0xFFFF_00F0`, `@1 R PORT.OUT`, `@2 W PORT.SETCLR 0x0001_0003`, `@3 R PORT.OUT`, `@4 R PORT.SETCLR`, `@5 W PORT.CFG5 0xFFFF_FFFF`, `@6 R PORT.CFG5`, `@7 R PORT2.OUT` | `0xF0`, `0xF2`, 0, `0xFFFF_FFFF`, 0 |
| the burst's index | `@0 W PORT.BURST 1`, `@0 W PORT.BURST 2`, `@0 R PORT.BINDEX`, `@0 W PORT.BINDEX 0`, `@0 W PORT.BURST 3`, `@0 R PORT.CFG0`, `@0 R PORT.CFG1`, `@0 R PORT.BURST` | 2, 3, 2, 0 |

## The timers
Slots 5 to 8, `TIM0` to `TIM3` at +0x5000, +0x6000, +0x7000, and +0x8000. Registers: +0x00 `CTRL`, +0x04 `PSC`, +0x08
`ARR` (reset `0xFFFF_FFFF`), +0x0C `CNT`, +0x10 `SR`, +0x14 `EGR`, +0x18 `CCR`, +0x1C `CAPT`, +0x20 `CAPN`, +0x24
`BURST`, +0x40 to +0x7C `TABLE[0..15]`.
- `CTRL`: bit 0 `EN`; bits 2:1 `CKSEL`, the source (0 the bench clock, 1 32.768 kHz, 2 48 MHz, 3 the clock block's bus
  clock); bit 3 `TRGEN`, start at the previous timer's update instead of at `EN`; bits 5:4 `CAPSEL` (0 none, 1 each
  match, 2 each edge of the previous timer's output).
- `EN` falling stops the timer, `CNT` holding the count of the source it ran on, also where the same write changes
  `CKSEL`.
- The count rises by one every `PSC`+1 source ticks from the start; at `ARR`+1 an update: `CNT` back to 0, `UIF` set.
  An `ARR` write while `EN` holds 1 takes effect at the next update; while clear, at once. `EGR` bit 0 forces an update
  now without `UIF`, and triggers nothing. Firmware only reads `CNT`.
- A match is `CNT` reaching `CCR` at a tick: `CCIF` set. A `CCR` write at or below `CNT` matches after the next update.
  A `CCR` of 0 never matches.
- A compare write sets `CMPOK` at the third tick of the timer's source after the write (2 to 3 slow cycles on
  32.768 kHz).
- `SR`: bit 0 `UIF`, 1 `CCIF`, 2 `CMPOK`, 8 `OVR`; a read returns them and clears them all; writes do nothing.
- Captures go into a 32-entry FIFO: `CAPT` pops the oldest `CNT` captured (0 when empty), `CAPN` is its count.
- `BURST` n > 0: the timer loads `CCR` from `TABLE[i]` at its start and at each update, `i` from 0, and after n updates
  stops and waits for its next start. Each timer's output is high from each period's start to its match, low after and
  while stopped. `TIM0`'s update is the trigger of `TIM1` and of the converter; `TIM1`'s output is `TIM2`'s input.
- While the clock block's `ENR` bit of a timer is clear, its registers read 0 and ignore writes, and it keeps counting.

`CTRL` values of the cases: 1 `EN` on the bench clock; 3 on 32.768 kHz; 5 on 48 MHz; 7 on the bus clock.

| Case | Accesses, in order | Reads |
|---|---|---|
| reset | `@0 R` each register | 0, but `ARR` `0xFFFF_FFFF` |
| a wrap | `@0 W TIM0.ARR 99`, `@0 W TIM0.CTRL 1`, `@99 R TIM0.CNT`, `@100 R TIM0.CNT`, `@100 R TIM0.SR`, `@101 R TIM0.SR` | 99, 0, 1, 0 |
| an overrun | as a wrap, then `@200 R TIM0.SR` without the reads at 100 | `0x101` |
| a forced update | `@0 W TIM0.ARR 99`, `@0 W TIM0.CTRL 1`, `@50 W TIM0.ARR 9`, `@50 W TIM0.EGR 1`, `@59 R TIM0.CNT`, `@60 R TIM0.CNT`, `@60 R TIM0.SR` | 9, 0, 1 |
| 32.768 kHz | `@1000 W TIM3.CTRL 3`, `@4882 R TIM3.CNT`, `@4883 R TIM3.CNT`, `@14649 R TIM3.CNT` | 0, 1, 3 |
| `CMPOK` | `@1000 W TIM3.CTRL 3`, `@1000 W TIM3.CCR 5`, `@14648 R TIM3.SR`, `@14649 R TIM3.SR`, `@24415 R TIM3.SR` | 0, 4, 2 |
| 48 MHz, `PSC` 2 | `@0 W TIM1.PSC 2`, `@0 W TIM1.CTRL 5`, `@9 R TIM1.CNT`, `@10 R TIM1.CNT`, `@30 R TIM1.CNT` | 0, 1, 3 |
| a start between ticks | `@5 W TIM1.CTRL 5`, `@6 R TIM1.CNT`, `@7 R TIM1.CNT`, `@10 R TIM1.CNT` | 0, 1, 2 |
| a compare moved earlier | `@0 W TIM0.CTRL 0x11`, `@0 W TIM0.CCR 500`, `@10 W TIM0.CCR 300`, `@300 R TIM0.SR`, `@300 R TIM0.CAPN`, `@300 R TIM0.CAPT` | 6 (`CMPOK` and `CCIF`), 1, 300 |
| a compare moved later | `@0 W TIM0.CTRL 1`, `@0 W TIM0.CCR 300`, `@100 W TIM0.CCR 500`, `@300 R TIM0.SR`, `@500 R TIM0.SR` | 4, 2 |
| a compare behind the count | `@0 W TIM0.ARR 999`, `@0 W TIM0.CTRL 1`, `@310 W TIM0.CCR 200`, `@400 R TIM0.SR`, `@1200 R TIM0.SR` | 4, 3 |
| the chain | `@0 W TIM2.CTRL 0x25`, `@0 W TIM1.ARR 79`, `@0 W TIM1.TABLE[0] 30`, `@0 W TIM1.TABLE[1] 60`, `@0 W TIM1.BURST 2`, `@0 W TIM1.CTRL 0xD`, `@0 W TIM0.ARR 999`, `@0 W TIM0.CTRL 1`, `@1600 R TIM2.CAPN`, `@1600 R TIM2.CAPT` x 4 | 4; 300, 330, 380, 440 (edges at 1000, 1100, 1267, 1467) |
| a gate | `@0 W CLK.ENR 7`, `@0 W TIM3.ARR 5`, `@0 R TIM3.ARR`, `@0 W CLK.ENR 0xF`, `@0 R TIM3.ARR` | 0, `0xFFFF_FFFF` |
| a full capture FIFO | `@0 W TIM1.CTRL 0x21`, `@0 W TIM0.ARR 9`, `@0 W TIM0.CCR 5`, `@0 W TIM0.CTRL 1`, `@155 R TIM1.SR`, `@155 R TIM1.CAPN`, `@160 R TIM1.SR`, `@160 R TIM1.CAPN` | 0, 32, `0x100`, 32 (an edge every 5 cycles from 0: the thirty-third at 160) |
| a stop on another source | `@0 W TIM0.CTRL 5`, `@100 W TIM0.CTRL 0`, `@200 R TIM0.CNT`, `@300 W TIM0.CTRL 3`, `@14649 W TIM0.CTRL 0`, `@20000 R TIM0.CNT` | 30, 3 (the counts of 48 MHz to 100 and of 32.768 kHz to 14 649) |
| no trigger at a forced update | `@0 W TIM1.CTRL 9`, `@0 W TIM0.CTRL 1`, `@50 W TIM0.EGR 1`, `@60 R TIM1.CNT` | 0 (no trigger) |

The chain: `TIM1` starts at `TIM0`'s update at 1000, 48 MHz count 300; its match at 330 (instant 1100), its update at
380 (1267), the next match at 440 (1467), its update at 460 (1534), where its burst ends.

## The converter
Slot 9, `ADC` at +0x9000. Registers: +0x00 `CTRL` (bit 0 `EN`; bits 2:1 `MODE`: 0 a `START` write, 1 `TIM0`'s update, 2
back to back; bit 3 `LEVEL`, the input held at `LVL`), +0x04 `START`, +0x08 `DR`, +0x0C `COUNT`, +0x10 `SR`, +0x14 `LVL`
(µV).
- A conversion samples the input at its start and pushes its code into a 32-entry ring 3 721 cycles later (42 999
  results /s back to back); the converter drops a start during a conversion and sets `OVR`. `DR` pops (0 when
  empty). When `EN` clears, a conversion in flight still ends into the ring, and no more start.
- The input, unless `LEVEL`: a 64-entry table T in µV, T[j] = 50 000 × j for j < 32 and 50 000 × (64 − j) after, one
  entry per 160 000 cycles, linear between: at τ, j = (τ / 160 000) mod 64 and r = τ mod 160 000, the value is
  T[j] + floor((T[j+1] − T[j]) × r / 160 000), T[64] = T[0]. τ counts from the start of what times the samples:
  `TIM0`'s start in mode 1, the `EN` write otherwise.
- The code: floor(value × 4 096 / 3 300 000), at most 4 095.
- `SR`: bit 0 `EOC` (a code entered the ring), 1 `HALF` (the count reached 16), 2 `FULL` (32), 8 `OVR` (a code into
  a full ring, dropped); a read clears them.

| Case | Accesses, in order | Reads |
|---|---|---|
| reset | `@0 R` each register | 0 each |
| triggered codes | `@0 W ADC.CTRL 3`, `@0 W TIM0.ARR 7999`, `@0 W TIM0.CTRL 1`, `@11720 R ADC.COUNT`, `@19721 R ADC.COUNT`, `@19721 R ADC.DR` x 2 | 0, 2, 3, 6 |
| back to back | `@0 W ADC.CTRL 5`, `@11162 R ADC.COUNT`, `@11163 R ADC.COUNT`, `@11163 R ADC.DR` x 3 | 2, 3, 0, 1, 2 |
| a held level | `@0 W ADC.LVL 1650000`, `@0 W ADC.CTRL 9`, `@0 W ADC.START 1`, `@3721 R ADC.DR` | 2048 |
| a start during a conversion | `@0 W ADC.CTRL 1`, `@0 W ADC.START 1`, `@100 W ADC.START 1`, `@100 R ADC.SR`, `@3721 R ADC.SR`, `@3721 R ADC.COUNT` | `0x100`, 1, 1 |
| a full ring | `@0 W ADC.CTRL 5`, `@59535 R ADC.SR`, `@59536 R ADC.SR`, `@119071 R ADC.SR`, `@119072 R ADC.SR`, `@122793 R ADC.SR`, `@122793 R ADC.COUNT` | 1, 3, 1, 5, `0x100`, 32 (codes at 3 721 k: the sixteenth at 59 536, the thirty-second at 119 072, the thirty-third dropped) |
| `EN` falling | `@0 W ADC.CTRL 5`, `@100 W ADC.CTRL 0`, `@3720 R ADC.COUNT`, `@3721 R ADC.COUNT`, `@7442 R ADC.COUNT` | 0, 1, 1 |
| the clamp | `@0 W ADC.LVL 3400000`, `@0 W ADC.CTRL 9`, `@0 W ADC.START 1`, `@3721 R ADC.DR` | 4095 |
| the falling half | `@0 W ADC.CTRL 1`, `@5122420 W ADC.START 1`, `@5126141 R ADC.DR` | 1984 (τ 32 × 160 000 + 2 420: 1 600 000 + floor(−50 000 × 2 420 / 160 000) = 1 599 243 µV) |

The codes: sample k at 8 000 k is 2 500 k µV, code floor(k × 3.103); back to back, sample k at 3 721 k is 0, 1 162, and
2 325 µV.

## The clock block
Slot 10, `CLK` at +0xA000. Registers: +0x00 `SRC` (0 48 MHz, 1 120 MHz), +0x04 `DIV`, +0x08 `SR`, +0x0C `ENR` (bit n
`TIMn`'s register interface, reset 0xF).
- The bus clock is every (`DIV`+1)-th tick of the source, counted from reset. A `SRC` or `DIV` write takes effect at
  `TIM3`'s next update, the switch: the bus clock counts the old source's ticks up to the switch's instant and the
  new source's after it, on its grid.
- `SR`: bit 0 `SWF`, set at the switch; bit 1 the source in use; bit 8 `OVR`. A read clears `SWF` and `OVR`.

| Case | Accesses, in order | Reads |
|---|---|---|
| reset | `@0 R` each register | 0, but `ENR` 0xF |
| a switch | `@0 W TIM0.CTRL 7`, `@0 W TIM3.ARR 99`, `@0 W TIM3.CTRL 1`, `@50 W CLK.SRC 1`, `@99 R CLK.SR`, `@100 R CLK.SR`, `@200 R TIM0.CNT` | 0, 3, 105 (30 ticks at 48 MHz to 100, 75 at 120 MHz after) |
| a divider | `@0 W TIM0.CTRL 7`, `@0 W TIM3.ARR 99`, `@0 W TIM3.CTRL 1`, `@0 W CLK.DIV 1`, `@100 R CLK.SR`, `@200 R TIM0.CNT` | 1, 45 (30 ticks at 48 MHz to 100, then every second, 15 of 30) |
| `SWF` again | `@0 W TIM3.ARR 99`, `@0 W TIM3.CTRL 1`, `@0 W CLK.SRC 1`, `@150 W CLK.SRC 0`, `@200 R CLK.SR` | `0x101` (switches at 100 and 200) |
| a bus timer's update under `SWF` | `@0 W TIM0.ARR 29`, `@0 W TIM0.CTRL 7`, `@0 W TIM3.ARR 49`, `@0 W TIM3.CTRL 1`, `@0 W CLK.DIV 0`, `@100 R CLK.SR` | `0x101` (the switch at 50, `TIM0`'s update at 100) |

## The UARTs
Slots 15 and 16, `UART0` at +0xF000 and `UART1` at +0x10000; `UART0`'s transmit line is `UART1`'s receive line, and the
other way round, once [the port](#the-gpio-port) joins them; a transmit line is high at reset and between frames.
Registers: +0x00 `CR` (bit 0 `EN`, bit 1 `PCE`, even parity), +0x04 `BRR`, the bench cycles of a bit (below 16 acts as
16), +0x08 `TDR`, +0x0C `RDR`, +0x10 `SR` (reset 0x3), +0x14 `RXCNT`, +0x18 `TXCNT`.
- A frame: a start bit 0, 8 data bits, the lowest first, the parity bit with `PCE`, a stop bit 1. A `TDR` write pushes
  into a 16-entry transmit FIFO; an idle transmitter starts a frame at the instant of the write, a busy one at the end
  of the previous stop bit. `TXCNT` is the FIFO's count.
- The receiver takes a fall of the line at e as a start, and samples the line at e + floor(`BRR` × (2i + 1) / 2) for
  each bit i. A start sample of 1 ends the frame unheard. At the stop sample the byte enters the 16-entry receive FIFO,
  with `FE` (bit 8) if the stop sample is 0 and `PE` (bit 9) if the parity differs. The next fall then starts a frame.
  `RDR` pops (0 when empty), and `RXCNT` is the FIFO's count.
- The line is idle once it stays high for the length of the last frame (10 bits, 11 with `PCE`) after that frame's stop
  sample, or after its rise where later. Each byte has one idle line at most, and a false start before it counts as a
  frame: the length is then its format's.
- `SR`: bit 0 `TXE` (the transmit FIFO not full), 1 `TC` (that FIFO empty and the transmitter idle), 2 `IDLE`, 8 `OVR`;
  a read clears `IDLE` and `OVR`.
- A frame keeps the format, `BRR` and `PCE`, that it starts with, at both ends; a write acts on the next one.
- `TDR` does nothing while `EN` is clear. `EN` falling drops the receiver's current frame and an idle line not yet
  reached, but no `IDLE` already set. The transmitter's current frame goes on to its end, and the bytes behind it drop
  there if `EN` is clear then.
- **At one instant t**, in order:
  1. The work due on the line as it was before t: a sample, which sees the level just before t, the stop sample's byte,
     and the idle line.
  2. The line's own edge at t, with the format from before t. A fall at a frame's last sample so starts the next frame.
  3. The accesses at t in their order, each with the edge that it makes: a fall after a write that turns the receiver
     on at t counts.

Each register reads 0 at reset, but `SR` 3. The other cases each start with `@0 W PORTA.MODE 0xAA`, then a write of each
`BRR`, `UART0`'s first, and of each `CR`, all at 0. With `BRR` 16 the frame that starts at e has its stop sample at e +
152, or e + 168 with parity, its end at e + 160 or e + 176, and its idle line at e + 312 or e + 344. T is `UART0.TDR`;
`RXCNT`, `RDR`, and `SR` are `UART1`'s.

| Case | `BRR`; `CR` | Accesses, in order | Reads |
|---|---|---|---|
| a byte at a matching baud | 1389; 1 | `@1000 W T 0x55`, `RXCNT` at 14194 and 14195, `@14195 R RDR`, `SR` at 28084 and 28085 | 0, 1, `0x55`, 3, 7 |
| a byte at a faster receiver | 1389 and 320; 1 | `@1000 W T 0x00`, `RXCNT` at 4039 and 4040, `@4040 R RDR`, `SR` at 16700 and 16701 | 0, 1, `0x100`, 3, 7 (the line rises at 13 501) |
| a full receive FIFO | 16; 1 | `@0 W T` 17 times, `@2712 R SR`, `@2712 R RXCNT` | `0x103`, 16 |
| a parity error | 1389; 1 and 3 | `@1000 W T 0x00`, `RXCNT` at 15583 and 15584, `@15584 R RDR` | 0, 1, `0x200` (the parity sample is the stop bit's 1) |
| a full transmit FIFO | 16; 1 | `@0 W T` 17 times, `@0 R UART0.SR`, `@0 W T 0`, `@0 R UART0.SR`, `@0 R UART0.TXCNT` | 0, `0x100`, 16 |
| a start sample of 1 | 16 and 100; 1 | `@1000 W T 0xFF`, `@3000 R RXCNT` | 0 (the start sample at 1 050) |
| `BRR` below 16 | 1; 1 | `@0 W T 0x55`, `RXCNT` at 151 and 152, `@152 R RDR` | 0, 1, `0x55` |
| writes during a frame | 16; 1 | `@0 W T 0x00`, `@10 W UART0.BRR 1000`, `@10 W UART0.CR 3`, `@10 W UART1.BRR 1000`, `@152 R RXCNT`, `@152 R RDR`, `@160 R UART0.SR`, `@5000 R RXCNT` | 1, 0, 3, 0 |
| both errors | 16; 1 and 3 | `@0 W T 0` twice, `@168 R RDR`, `SR` at 479 and 480 | `0x300`, 3, 7 (the line rises at 304) |
| a false start before the idle line | 100; 1 | `@0 W T 0xFF`, `@1000 W UART0.BRR 16`, `@1200 W T 0xFF`, `SR` at 2215 and 2216 | 3, 7 (the line rises at 1 216) |
| a read inside a false start | 100 and 16; 1 | `@0 W T 0xFA`, `@250 W UART1.BRR 1000`, `SR` at 600, 10399, and 10400 | 3, 3, 7 (the line rises at 400) |
| the idle line of a false start | 16; 1 | `@0 W T 0x55`, `@160 W UART1.BRR 100`, `@200 W T 0xFF`, `SR` at 1215 and 1216 | 3, 7 (the line rises at 216) |
| a fall at the last sample | 19 and 16; 1 | `@0 W T 0x7F`, `RXCNT` at 152, 303, and 304 | 1, 1, 2 |
| a rise at the start sample | 16 and 32; 1 | `@0 W T 0xFF`, `RXCNT` at 303 and 304 | 0, 1 |
| a receiver on after the fall | 16; 1 and 0 | `@0 W T 0xFF`, `@0 W UART1.CR 1`, `@1000 R RXCNT` | 0 |
| the receiver off at the stop sample | 16; 1 | `@0 W T 0`, `@152 W UART1.CR 0`, `@152 R RXCNT`, `@152 W UART1.CR 1`, `@1000 R SR` | 1, 3 |
| the receiver off at the idle line | 16; 1 | `@0 W T 0x55`, `@312 W UART1.CR 0`, `@1000 R SR` | 7; off at 311, 3 |
| the transmitter off in a frame | 16; 1 | `@0 W T 0x55` twice, `@50 W UART0.CR 0`, `UART0.SR` at 159 and 160, `@160 R UART0.TXCNT` | 1, 3, 0 |

The tests of both models hold a few more: even parity, the other direction, each order of two accesses at one instant,
and the registers.

## The GPIO port
Slot 17, `PORTA` at +0x11000, a port of the bench GPIO. +0x00 `MODE` holds two bits a pin, 2 its alternate function,
which is for `PA0` `UART0`'s transmit line, for `PA1` `UART1`'s, for `PA2` `UART0`'s receive line, and for `PA3`
`UART1`'s. One net joins `PA0` with `PA3`, and one `PA1` with `PA2`, so a `MODE` of `0xAA` joins the UARTs. +0x10
`SETCLR` sets the pins of its lower half and clears those of its upper half, which wins; +0x14 `IDR` holds the pins'
levels. sim has the whole port, 24 bytes ([pads](pads.md)), and a bus fault past it. The C model has these three
registers, and the slot's other offsets are a bus error there; `MODE` keeps its value and does nothing in it, since its
UARTs are always joined and its keyboard's pins always outputs. Its `SETCLR` keeps the rows and play alone, and its
`IDR` gives those and the columns, and 0 for every other pin, where sim's has the level of each. Two kernels use the
port, so each changes its own pins' bits of `MODE` alone. sim's port alone answers a narrow read, and faults a narrow
write.

| Case | Accesses, in order | Reads |
|---|---|---|
| the port | `@0 R PORTA.MODE`, `@0 W PORTA.MODE 0xAA`, `@0 R PORTA.MODE`, and in the C model `@0 R` +0x11004 and +0x11018 and `@0 W` +0x1100C | 0, `0xAA`, each a bus error |
| past the port's registers | `@0 R` +0x11018 and +0x11FFC, and a beat of `BenchDma` from +0x11018 | each a bus error, and `ERR` |

## The keyboard
An external model behind the port: four rows by six columns, with a key at each crossing. `PA4` to `PA7` drive its rows,
`PA14` its play line, and `PA8` to `PA13` read its columns, so a `MODE` of `0x1000_5500` joins it.
- A column is high where a high row has a key down on it, else low, by the board's pull.
- A rise of play starts a list of key changes with every key up, and a low of play lets go of every key. A write
  that sets a play already high starts nothing.
- The list, a key's row and column: (1, 3) down for the scan 2 and up for 4; (0, 5) down for 5; (1, 1), (1, 4), and (2,
  0) down for 6; (3, 4) down for 7; and all of them up for 8. The entries for the scan n lie (2n − 1) × 80 000 cycles
  after play's rise, half a millisecond before the scan at n ms, so no simulator's timing decides what K5 reads.
- A read of `IDR` at the instant of an entry comes before it.
- A write of `SETCLR` counts at once in the C model, also for a read at its instant, since two accesses can share one on
  Renode. On sim the pins show it from the next instant on, and no core makes both accesses at one.

| Case | Accesses, in order | Reads |
|---|---|---|
| a key | `@0 W PORTA.MODE 0x10005500`, `@1 W PORTA.SETCLR 0x4020`, `PORTA.IDR` at 240001, 240002, 560001, and 560002 | `0x4020`, `0x4820`, `0x4820`, `0x4020` (row 1, column 3 down at 240 001 and up at 560 001) |
| every row | the same, then `@880003 W PORTA.SETCLR 0xF0`, `PORTA.IDR` at 1040001 and 1040002, 1200001, and 1200002 | `0x73F0`, `0x73F0`, `0x73F0`, `0x40F0` (columns 0, 1, 4, and 5; row 3, column 4 joins row 1's) |
| play falls and rises | the same, `@300000 W PORTA.SETCLR 0x40000000`, `@900000 R PORTA.IDR`, `@1000000 W PORTA.SETCLR 0x4000`, `PORTA.IDR` at 1240000 and 1240001 | `0x0020`, `0x4020`, `0x4820` |

## Decisions
- One specification for both models, a section per peripheral and no list of peripherals per benchmark. Why: a
  peripheral can serve several benchmarks, and a peripheral more adds a section without a change to the others.
- A stop that also changes `CKSEL` holds the count of the source the timer ran on, in both models. Why: the other
  reading mixed the new source's count with the old one's base.
- The keyboard is a model that replays one list; there is no player of recorded lines. Why: nothing else would use one.
- K5 starts the list by a play line. Why: the list then starts when firmware is ready, on every simulator, and a call
  doesn't depend on the instant it starts at.
- K5's list has three copies, in K5, in the C model, and in `BenchMachine`. Why: sharing it by a header changes five
  build files of the tools. The traces fail where the two models' differ, and K5's self-check where its own differs in a
  key that a scan reads.
- The C model has only `MODE`, `SETCLR`, and `IDR` of the port. Why: the kernels use no other register, and a line
  always joined needs no model of pins.
- The UARTs' lines go through pins and nets on sim. Why: the kernel then measures an external connection, and a byte
  that firmware makes with the port reaches the receiver like one of a UART.
- `READY` puts `BenchFifo`'s timed side at reset. Why: `membench`'s kernels and cases don't change, and a kernel can
  end a call with nothing left behind.
- 8 places to send, and an item keeps its place until it arrives. Why: one rule then gives the level, the request, and
  the arrival.
- Only `BenchFifo` 1's idle event has a line. Why: no kernel needs the other's.
- `BINDEX` sets the burst's first register, and `BURST` is at +0x40. Why: a call starts at `CFG0` whatever ran before,
  and a test of sim checks that +0x20 names no register.
