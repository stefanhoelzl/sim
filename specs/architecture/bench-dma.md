# The bench DMA

Crates: `sim-model-bench`
Read first: [the bench board](bench-board.md#the-order-at-one-instant), its order at one instant;
[the bench peripherals](bench-peripherals.md#the-rules-of-every-peripheral), the rules of every one

`BenchDma` is a master of the bus beside the core, one of [the bench peripherals](bench-peripherals.md): eight channels
that move beats, by software or at the pace of a peripheral, and a 2D unit that fills, copies, and blends. This file is
its specification: its registers, its rules, and its hand-worked cases, in [the notation of the
others](bench-peripherals.md#the-hand-worked-cases). Two models keep it: the C model, `dma.c` and `dma_2d.c` of
`tools/bench/peripherals/`, and [sim's](bench-board.md#benchdma-in-sim).

```text
 BenchCounter x 3 ──a request per wrap──────┐
 BenchFifo x 2 ──a request per item held────┤             the two BenchFifos: one wire, both ways
               ──a request per free place───┤
                                            ▼
 memory ◄──reads, writes──► BenchDma: channels 0 to 7 ──► lines 0 to 7
 (the machine's bus)          │       the 2D unit ──────► line 8
                              ▼
        the registers of the window                       BenchFifo, slot 12: idle ──► line 9
```

A line is an interrupt ([the board's lines](bench-board.md#the-lines)).

## The channels
Slot 11, +0xB000: the channel n at +0x20 x n, n from 0 to 7, [the 2D unit](#benchdmas-2d-unit) at +0x100. A master of
the bus beside the core.

| Offset | Register | Access | Behavior |
|---|---|---|---|
| +0x00 | `CTRL` | read/write, acts | [below](#a-channels-ctrl) |
| +0x04 | `SRC` | read/write | the address the next beat reads |
| +0x08 | `DST` | read/write | the address the next beat writes |
| +0x0C | `COUNT` | read/write | the beats left of the block |
| +0x10 | `STATUS` | read, W1C | [the flags](#flags-and-the-line) |
| +0x14 | `NEXT` | read/write | in list mode the address of the descriptor to load next |
| +0x18 | `MARK` | read/write | `STATUS.MARK` sets when the block has moved this many beats; 0 is never |

`SRC`, `DST`, and `COUNT` are the progress: a read at t has every beat up to and at t. While `EN` is 1, the channel
ignores a write to any register but `CTRL` and `STATUS`.

### A channel's `CTRL`
| Bits | Field | Meaning |
|---|---|---|
| 0 | `EN` | starts the channel; the channel clears it when it ends |
| 1, 2, 3, 4 | `DONEIE`, `HALFIE`, `ERRIE`, `MARKIE` | an enable per flag |
| 5 | `CIRC` | at the block's end the channel starts the same block again |
| 6 | `LIST` | blocks come from [descriptors](#lists); `CIRC` has no effect |
| 7, 8 | `SINC`, `DINC` | `SRC`, `DST` advance by the beat's size |
| 10:9 | `SIZE` | a beat's size: 0 a byte, 1 a halfword, 2 a word |
| 15:12 | `REQ` | 0 software; 1, 2 `BenchFifo` 0, 1 holds an item; 3, 4 `BenchFifo` 0, 1 has a free place to send; 5, 6, 7 `BenchCounter` 0, 1, 2 wraps |
| 19:16 | `BURST` | the beats of a request, less 1 |

The other bits read 0. While `EN` is 1, a write changes the four enables, and a 0 clears `EN`; the other fields keep
their values.

### Beats
- **A beat** reads `SIZE` bytes at `SRC` and writes them at `DST`, two bus accesses at one instant, then counts. An
  address in the board's window names a register: the beat accesses it as the core does at that instant with all its
  effects, as a word: zeros extend a write, and a read keeps the size's low bits. Any other address is the machine's
  bus.
- **The pace:** a beat takes 4 cycles. By software, a block started at s has its k-th beat at s + 4k. For a request at
  r, the beats are at r + 4, r + 8, and so on, `BURST` + 1 of them, or fewer where the block ends.
- **A level request,** `REQ` 1 to 4: the channel looks at the level when it starts, when it loads a descriptor, after
  a request's last beat, and whenever the level changes, each time [after the last access of the
  cycle](bench-board.md#the-order-at-one-instant). So a `BenchFifo` that holds items moves one every 4 cycles.
- **The core in the cycle of a request,** r, comes first, and what it leaves decides the request:
  - A read of `RX` at r that takes the only item takes the request with it. The channel waits for the next item.
  - A write of `TX` at r that fills the only free place does the same to a channel that sends. It waits for the next
    free place.
  - A write of the `BenchFifo`'s `CTRL` at r that clears `DMAEN` or sets `READY` ends the level, and the request with
    it.
  - Nothing at the counter takes a wrap's request back: the wrap is an event of the edge, which the channel holds. A
    read of the counter's `STATUS` at r clears `WRAP` alone, and a write of its `CTRL` or `RELOAD` changes later wraps
    alone.
  - A write of the channel's `CTRL` at r that clears `EN` drops every request, a wrap's too. One that sets `EN` at r
    comes after the edge: it finds a level that's high, but no wrap of r.
- **A request once judged stays:** from r + 1 on, its `BURST` + 1 beats come, also where `DMAEN` or the level falls
  before them. So where two channels wait on one `BenchFifo` with one item, both get the request, and the higher
  channel reads 0; a beat into a `BenchFifo` without a free place sends nothing and sets `TXOVR`.
- **An edge request,** `REQ` 5 to 7, is a wrap while `EN` is 1. A channel that's busy with a request, or waits at a
  descriptor, holds one more; a further one gets lost and sets `OVR`. The held one counts as raised at the last beat's
  instant, or at the load that ends the wait. It lives on into a circle's next lap and a list's next block, and goes
  where the channel ends: by its last block, a stop, or an error.
- **No contention:** each channel keeps its own pace whatever the others do, and at one instant the lower channel's
  beat comes first. Why: peripherals pace firmware's patterns, far below what a controller can move.
- **An end:** a block without `CIRC` and `LIST` clears `EN`. In a circle, `SRC`, `DST`, and `COUNT` take their values
  from the start at the last beat's instant, so `COUNT` never reads 0, and by software the next beat comes 4 cycles
  later.
- **A stop:** a write that clears `EN` at t drops every beat after t and a held request. The registers keep the
  progress, and a start without `LIST` goes on from it as a block of its own.
- **An error at a beat:** its `SRC` or `DST` isn't a multiple of `SIZE`, or inside the window of 4; the bus doesn't
  route it; or its register is in an empty slot or `BenchDma`'s own. The beat then neither reads nor writes, doesn't
  count, sets `ERR`, and clears `EN`. So a byte channel whose `DST` advances inside the window fails at its second
  beat.
- **The board plans the instant of an error:** the block's addresses don't change after its start, or after the load
  of its descriptor, so the board knows then at which beat it ends. So no beat starts into a range that the bus
  doesn't route, and no item gets lost to one.
- **A refusal at the access** happens only at a target that has a route and refuses by its state. Both set `ERR` and
  clear `EN` at that instant, with none of the beat's other flags: a refused read moves nothing, and `SRC`, `DST`, and
  `COUNT` stay; a refused write can't undo the read. An item taken out of a `BenchFifo` goes nowhere, `COUNT` is one
  less, `SRC` has advanced where `SINC` is 1, and `DST` stays at the refused address. So the GPDMA's registers read
  too (GPDMA-095, GPDMA-096, [spec.md](../hardware/stm32-periph/gpdma/spec.md), values derived there).
- **An error at the start** of a block, for what no beat shows: `COUNT` 0, `SIZE` 3, or `REQ` over 7 sets `ERR` at
  once and moves nothing. In list mode this check is of the block as loaded, at each load.

### Flags and the line
| Bit | Flag | Sets at the instant of |
|---|---|---|
| 0 | `DONE` | the last beat of a block, also of each lap and each descriptor |
| 1 | `HALF` | the beat that leaves floor(`COUNT` / 2) of the block |
| 2 | `ERR` | an error |
| 3 | `MARK` | the beat that brings the block to `MARK` beats |
| 4 | `OVR` | a lost request; it has no enable, and a kernel checks it |

All are W1C. The channel's line is high while one of `DONE`, `HALF`, `ERR`, and `MARK` is 1 with its enable.
A flag that sets again while it's 1 shows nothing.

### Lists
A descriptor is five words in memory, at a multiple of 4:

| Offset | Word | |
|---|---|---|
| +0x00 | `SRC` | |
| +0x04 | `DST` | |
| +0x08 | `COUNT` | |
| +0x0C | `NEXT` | the next descriptor; 0 ends the list after this block |
| +0x10 | status | bit 31 `OWN`: the channel's; written back at the block's end: bit 0 `DONE`, bits 23:8 the number of the block since the start, from 0, the rest 0 |

- **The start:** `CTRL.EN` with `LIST` loads the descriptor at `NEXT` in the same instant. Where its `OWN` is 1, the
  channel takes the four words into its registers and runs the block; the other fields of `CTRL` hold for every block.
  The register `COUNT` before the start plays no part.
- **The end of a block,** in this order at one instant: the last beat, the status word with `OWN` 0, `DONE`, the load
  of the next descriptor. So whoever sees the line sees the data and the status word.
- **A descriptor with `OWN` 0:** the channel waits, with `EN` 1 and `NEXT` still the address of that descriptor. A
  write to `CTRL` with `EN` 1 makes it look again, as a write to the tail pointer of an Ethernet ring does. To a
  channel that doesn't wait, that write changes the enables and nothing else.
- **A stop in a list** drops the rest of the block; its descriptor keeps `OWN` 1. A start loads the descriptor at
  `NEXT`, so the one after it, with the blocks counted from 0 again; to repeat the stopped one, firmware writes `NEXT`
  first.
- **An error of a descriptor,** at its load: `NEXT` 0 at a start, not a multiple of 4, or in the board's window, or
  five words that the bus refuses to read or, for the status, to write. It sets `ERR` at that instant, at a block's
  end beside `DONE`.
- **A status word refused at the block's end,** by its target's state, since the check at the load covers its route:
  it sets `ERR` in place of `DONE`, and the channel stops, with no load of the next descriptor. The last beat has
  moved, so its `HALF` and `MARK` stand, `COUNT` is 0, and `NEXT` is the address of the next descriptor. As every error
  that only arises during the transfer, it shows at the board's next advance; the end of a list's block is one [the
  host always gets](bench-competitors.md#the-bound-on-a-lines-rise), so its line rises at that instant.
- **Every error** ends the list and leaves the status word of the descriptor alone.

### The channels' cases
`D` is channel 0, `D1` channel 1. `start(c, s, d, n)` is `@0` the writes of `SRC` s, `DST` d, `COUNT` n, then `CTRL` c.

| Case | Accesses, in order | Reads |
|---|---|---|
| a block | `RAM4`, `start(0x583, 0, 0x100, 4)`, `@7 R D.STATUS`, `@8 R D.STATUS`, `@15 R D.COUNT`, `@15 M 0x10C`, `@15 L`, `@16 R D.COUNT`, `@16 R D.STATUS`, `@16 M 0x10C`, `@16 L`, `@16 R D.CTRL` | 0, 2, 1, 0, 0, 0, 3, 4, 1, 0x582 |
| a clear lowers the line | as a block, then `@16 W D.STATUS 1`, `@16 L`, `@16 R D.STATUS` | 0, 2 |
| the half of 5 | `start(0x581, 0, 0x100, 5)`, `@11 R D.STATUS`, `@12 R D.STATUS` | 0, 2 |
| bytes | `M 0 = 0x44332211`, `start(0x181, 1, 0x102, 2)`, `@8 M 0x100` | 0x33220000 |
| a stop, then on | `RAM4`, `start(0x583, 0, 0x100, 4)`, `@9 W D.CTRL 0x582`, `@20 R D.COUNT`, `@20 R D.SRC`, `@20 R D.DST`, `@20 W D.CTRL 0x583`, `@23 M 0x108`, `@24 M 0x108`, `@28 R D.STATUS` | 2, 8, 0x108, 0, 3, 3 |
| a halfword | `M 0 = 0x44332211`, `start(0x381, 2, 0x102, 1)`, `@4 M 0x100`, `@4 R D.SRC`, `@4 R D.DST` | 0x44330000, 4, 0x104 |
| `MARK` | `@0 W D.MARK 1`, `start(0x591, 0, 0x100, 3)`, `@3 R D.STATUS`, `@4 R D.STATUS`, `@4 L` | 0, 8, 1 |
| a refused beat | `start(0x589, 0, 0x2000_0000, 2)`, `@4 R D.STATUS`, `@4 R D.COUNT`, `@4 R D.CTRL`, `@4 L` | 4, 2, 0x588, 1 |
| a write refused by state | `start(0x589, 0, 0xE000, 2)`, `@4 R D.STATUS`, `@4 R D.COUNT`, `@4 R D.SRC`, `@4 R D.DST`, `@8 R D.COUNT` | 4, 1, 4, 0xE000, 1 |
| the same from a `BenchFifo` | `@0 W FIFO.PERIOD 100`, `@0 W FIFO.CTRL 5`, `start(0x1509, FIFO.RX, 0xE000, 2)`, `@103 R FIFO.STATUS`, `@104 R FIFO.STATUS`, `@104 R D.STATUS`, `@104 R D.COUNT`, `@104 R D.DST`, `@104 R D.CTRL`, `@104 L`, `@204 R FIFO.STATUS` | 0x101, 0, 4, 1, 0xE000, 0x1508, 1, 0x101 (the item 0 goes, the item 1 stays) |
| no route for a write | `M 0xC000 = 7`, `start(0x589, 0xC000, 0xBFFC, 2)`, `@4 M 0xBFFC`, `@7 R D.STATUS`, `@8 R D.STATUS`, `@8 R D.COUNT`, `@8 R D.SRC` | 7, 2, 6, 1, 0xC004 (planned: the second beat doesn't read) |
| a refused start | `start(0x583, 0, 0x100, 0)`, `@0 R D.STATUS`, `@0 R D.CTRL` | 4, 0x582 |
| two channels at one instant | `RAM4`, `start(0x401, 0, 0x100, 1)`, the same on `D1` from 4, `@4 M 0x100` | 2 |
| a source that isn't aligned | `start(0x589, 2, 0x100, 1)`, `@3 R D.STATUS`, `@4 R D.STATUS`, `@4 R D.COUNT` | 0, 4, 1 |
| a byte address that advances in the window | `M 0 = 0x2211`, `start(0x189, 0, PORT.CFG0, 2)`, `@4 R PORT.CFG0`, `@4 R D.STATUS`, `@8 R D.STATUS`, `@8 R D.COUNT`, `@8 L` | 0x11, 2, 6, 1, 1 |
| a circle from the source | `@0 W FIFO.PERIOD 100`, `@0 W FIFO.CTRL 5`, `start(0x1527, FIFO.RX, 0x100, 4)`, `@103 R D.COUNT`, `@104 R D.COUNT`, `@204 L`, `@404 R D.COUNT`, `@404 R D.STATUS`, `@404 M 0x10C`, `@504 M 0x100` | 4, 3, 1, 4, 3, 3, 4 |
| a burst per wrap | the words 1 to 8 at 0, `@0 W CTR.RELOAD 99`, `@0 W CTR.CTRL 1`, `start(0x35483, 0, PORT.BURST, 8)`, `@115 R PORT.CFG3`, `@116 R PORT.CFG3`, `@203 R PORT.CFG0`, `@204 R PORT.CFG0`, `@216 L` | 0, 4, 1, 5, 1 |
| the core takes the item of a request | `@0 W FIFO.PERIOD 100`, `@0 W FIFO.CTRL 5`, `start(0x1501, FIFO.RX, 0x100, 2)`, `@100 R FIFO.STATUS`, `@100 R FIFO.RX`, `@100 R FIFO.STATUS`, `@104 R D.COUNT`, `@203 R D.COUNT`, `@204 R D.COUNT`, `@204 M 0x100` | 0x101, 0, 0, 2, 2, 1, 1 (the core gets the item 0, the channel no request; the item 1 moves) |
| the core takes the place of a request | `@0 W FIFO.PERIOD 100`, `@0 W FIFO.CTRL 4`, `@0 W FIFO2.PERIOD 1000`, `@0 W FIFO2.CTRL 8`, `start(0x3083, 0, FIFO.TX, 12)`, `@104 R FIFO.STATUS`, `@104 W FIFO.TX 0x55`, `@104 R FIFO.STATUS`, `@108 R D.COUNT`, `@207 R D.COUNT`, `@208 R D.COUNT`, `@208 R FIFO.STATUS` | 0x7000, 0x8000, 4, 4, 3, 0x8000 (the place free at 104 is the core's, the one free at 204 the channel's) |
| `DMAEN` cleared as a request rises | `@0 W FIFO.PERIOD 100`, `@0 W FIFO.CTRL 5`, `start(0x1501, FIFO.RX, 0x100, 2)`, `@100 W FIFO.CTRL 1`, `@104 R D.COUNT`, `@150 W FIFO.CTRL 5`, `@153 R D.COUNT`, `@154 R D.COUNT` | 2, 2, 1 |
| the core at a wrap | `RAM4`, `@0 W CTR.RELOAD 19`, `@0 W CTR.CTRL 1`, `start(0x5581, 0, 0x100, 2)`, the same on `D1` to 0x200, `@20 R CTR.STATUS` x 2, `@20 W CTR.CTRL 0`, `@20 W D1.CTRL 0x5580`, `@23 R D.COUNT`, `@24 R D.COUNT`, `@24 R D1.COUNT` | 1, 0, 2, 1, 2 (the wrap's request stays on `D`; the stop drops it on `D1`) |
| a start beside a counter that runs | `@0 W CTR.RELOAD 19`, `@0 W CTR.CTRL 1`, `@60` the writes of `start(0x5581, 0, 0x100, 2)`, `@83 R D.COUNT`, `@84 R D.COUNT`, `@103 R D.COUNT`, `@104 R D.COUNT` | 2, 1, 1, 0 (the wraps before the start and that at 60 aren't its requests) |
| `READY` makes no request | `@0 W FIFO.CTRL 0x14`, `start(0x3083, 0, FIFO.TX, 2)`, `start(0x1501, FIFO.RX, 0x100, 2)` on `D1`, `@30 R FIFO.STATUS`, `@30 R D.COUNT`, `@30 R D1.COUNT`, `@30 W FIFO.CTRL 4`, `@33 R D.COUNT`, `@34 R D.COUNT`, `@34 R D1.COUNT` | 0x101, 2, 2, 2, 1, 2 |
| a lost request | `@0 W CTR.RELOAD 19`, `@0 W CTR.CTRL 1`, `start(0xF5581, 0, 0x100, 64)`, `@59 R D.STATUS`, `@60 R D.STATUS`, `@84 R D.COUNT`, `@88 R D.COUNT` | 0, 0x10, 48, 47 (the channel holds the wrap at 40 and loses that at 60) |
| a wrap held over a wait | `RAM4`; at 0x200 the words 0, 0x100, 1, 0x220, 0x8000_0000; at 0x220 the words 8, 0x108, 1, 0x200, 0; `@0 W CTR.RELOAD 29`, `@0 W CTR.CTRL 1`, `@0 W D.NEXT 0x200`, `@0 W D.CTRL 0x55C1`, `@34 M 0x210`, `@89 R D.STATUS`, `@90 R D.STATUS`, `@100 M 0x230 = 0x8000_0000`, `@100 W D.CTRL 0x55C1`, `@104 M 0x108` | 1, 3, 0x13, 3 (the channel holds the wrap at 60 and loses that at 90) |
| a list that waits | `RAM4`; at 0x200 the words 0, 0x100, 2, 0x220, 0x8000_0000; at 0x220 the words 8, 0x108, 2, 0x200, 0; `@0 W D.NEXT 0x200`, `@0 W D.CTRL 0x5C3`, `@7 M 0x210`, `@8 M 0x210`, `@8 R D.STATUS`, `@8 L`, `@99 M 0x108`, `@99 R D.NEXT`, `@99 R D.CTRL` | 0x8000_0000, 1, 3, 1, 0, 0x220, 0x5C3 (the second block isn't moved) |
| and goes on | then `@100 W D.STATUS 3`, `@100 M 0x230 = 0x8000_0000`, `@100 W D.CTRL 0x5C3`, `@100 R D.STATUS`, `@108 M 0x230`, `@108 M 0x10C`, `@108 R D.STATUS` | 0, 0x101, 4, 3 |
| a list that ends | `RAM4`; at 0x200 the words 0, 0x100, 1, 0, 0x8000_0000; `@0 W D.NEXT 0x200`, `@0 W D.CTRL 0x5C3`, `@4 M 0x210`, `@4 R D.CTRL`, `@4 R D.STATUS` | 1, 0x5C2, 3 |
| a list started again | as the case of a list that waits, but the status of the second descriptor 0x8000_0000 and `CTRL` 0x5C1; `@16 M 0x210`, `@16 M 0x230`, `@20 W D.CTRL 0x5C0`, `@20 M 0x210 = 0x8000_0000`, `@20 W D.NEXT 0x200`, `@20 W D.CTRL 0x5C1`, `@28 M 0x210` | 1, 0x101, 1 (the blocks count from 0 again) |
| a list with `CIRC` | as the case of a list that ends, but `CTRL` 0x5E1; `@4 R D.CTRL`, `@4 R D.COUNT`, `@4 R D.SRC` | 0x5E0, 0, 4 |
| a status without a route for its write | `RAM4`; at 0xC000 the words 0, 0x100, 1, 0, 0x8000_0000; `@0 W D.NEXT 0xC000`, `@0 W D.CTRL 0x5C9`, `@0 R D.STATUS`, `@0 R D.CTRL`, `@0 L`, `@8 M 0x100` | 4, 0x5C8, 1, 0 |
| a status refused by state | `RAM4`; at 0xE000 the words 0, 0x100, 2, 0x220, 0x8000_0000; at 0x220 the words 8, 0x108, 2, 0, 0x8000_0000; `@0 W D.NEXT 0xE000`, `@0 W D.CTRL 0x5CB`, `@7 R D.STATUS`, `@8 R D.STATUS`, `@8 R D.CTRL`, `@8 L`, `@8 R D.COUNT`, `@8 R D.NEXT`, `@8 M 0x104`, `@8 M 0xE010`, `@20 M 0x108` | 2, 6, 0x5CA, 1, 0, 0x220, 2, 0x8000_0000, 0 (`HALF` from the first beat; no `DONE`, no second block) |
| a start with `NEXT` 0 | `@0 W D.CTRL 0x5C1`, `@0 R D.STATUS`, `@0 R D.CTRL` | 4, 0x5C0 |
| a list stopped in mid-block | as the case of a list that waits, but the status of the second descriptor 0x8000_0000 and `CTRL` 0x5C1; `@5 W D.CTRL 0x5C0`, `@5 R D.COUNT`, `@5 R D.NEXT`, `@6 W D.CTRL 0x5C1`, `@10 R D.SRC`, `@10 M 0x210` | 1, 0x220, 0xC, 0x8000_0000 |
| a paced list that waits | at 0x200 the words `FIFO.RX`, 0x100, 2, 0x220, 0x8000_0000; at 0x220 the words `FIFO.RX`, 0x108, 2, 0x200, 0; `@0 W FIFO.PERIOD 10`, `@0 W FIFO.CTRL 5`, `@0 W D.NEXT 0x200`, `@0 W D.CTRL 0x1541`, `@24 M 0x210`, `@60 R FIFO.STATUS`, `@60 M 0x230 = 0x8000_0000`, `@60 W D.CTRL 0x1541`, `@63 R D.COUNT`, `@64 R D.COUNT`, `@68 M 0x230`, `@68 M 0x10C` | 1, 0x401, 2, 1, 0x101, 3 (the level is high already at the load) |
| two channels on one item | `@0 W FIFO.PERIOD 100`, `@0 W FIFO.CTRL 5`, `start(0x1501, FIFO.RX, 0x100, 2)`, the same on `D1` to 0x200, `@104 R D.COUNT`, `@104 R D1.COUNT`, `@204 M 0x104`, `@204 M 0x204` | 1, 1, 1, 0 (the item 1 goes to channel 0) |
| a channel that sends | `@0 W FIFO.PERIOD 100`, `@0 W FIFO.CTRL 4`, `@0 W FIFO2.CTRL 8`, `start(0x3083, 0, FIFO.TX, 12)`, `@32 R D.COUNT`, `@32 R FIFO.STATUS`, `@107 R D.COUNT`, `@108 R D.COUNT`, `@408 R D.STATUS` | 4, 0x8000, 4, 3, 3 (8 places full at 32, the first free at 104) |
| an arrival at a beat's instant, full | `@0 W FIFO.PERIOD 10`, `@0 W FIFO.CTRL 5`, `@86` the writes of `start(0x1501, FIFO.RX, 0x100, 2)`, `@89 R FIFO.STATUS`, `@90 R FIFO.STATUS`, `@90 M 0x100`, `@94 M 0x104` | 0x801, 0x703, 0, 1 (the item 8 gets lost, then the beat takes the item 0) |

## `BenchDma`'s 2D unit
| Offset | Register | Behavior |
|---|---|---|
| +0x100 | `CTRL2D` | bit 0 `START`, 1 until the operation ends; bit 1 `DONEIE`, bit 2 `ERRIE`; bits 5:4 `MODE`: 0 fill, 1 copy, 2 blend, 3 blend a constant color; bits 8, 9, 10 the formats of the foreground, the background, and the output: 0 ARGB8888, 1 RGB565 |
| +0x104 | `STATUS2D` | W1C: bit 0 `DONE`, bit 1 `ERR` |
| +0x108 | `AREA` | bits 31:16 the pixels of a line, bits 15:0 the lines |
| +0x10C, +0x110 | `FGADDR`, `FGOFF` | the foreground's first pixel; the pixels skipped after each line |
| +0x114, +0x118 | `BGADDR`, `BGOFF` | the background's, for both blends |
| +0x11C, +0x120 | `OUTADDR`, `OUTOFF` | the output's |
| +0x124 | `COLOR` | a fill's value, in the output's format; the foreground of `MODE` 3, bits 23:0 R, G, B of 8 bits each |
| +0x128 | `ALPHA` | bits 7:0, a blend's factor on the foreground's alpha, and in `MODE` 3 that alpha itself; resets to 0xFF |

- **The order:** the lines from the first, each from its first pixel. A pixel reads its inputs, then writes, so the
  background and the output may be one buffer. `MODE` 3 reads no foreground: it's the translucent fill of the graphics
  library LVGL, in place. Memory only.
- **The addresses:** the pixel x of the line y lies at the surface's first address + (y x (the pixels of a line +
  `...OFF`) + x) x the format's size, all modulo 2^32. So an `...OFF` near 2^32 is a negative one, and the lines go
  backwards.
- **The pace** is 2 cycles per memory access: the k-th pixel is there at s + 2k in a fill, s + 4k in a copy, s + 6k in
  a blend, and s + 4k in a blend of a constant, which reads the background and writes.
- **The end:** the last pixel sets `DONE` and clears `START`. 
- **An error at a pixel:** one of its addresses isn't a multiple of its format's size, lies in the board's window, or
  has no route on the bus. The unit plans it at the start; it sets `ERR`, and clears `START`; the pixels before it
  stay. At the start itself: an `AREA` with a 0, and an RGB565 input with an ARGB8888 output, which no kernel uses.
- **While `START` is 1,** only `STATUS2D` takes a write; nothing stops an operation. The line is high while `DONE` or
  `ERR` is 1 with its enable.

**The arithmetic** is in integers, one for the C model, the Rust model, and the firmware's own computation. `/` rounds
down:
```text
 RGB565 to 8 bits:  R = r << 3 | r >> 2    G = g << 2 | g >> 4    B = b << 3 | b >> 2    A = 255
 8 bits to RGB565:  r = R >> 3             g = G >> 2             b = B >> 3
 copy:   the same format: the pixel's bits, alpha included; else ARGB8888 to RGB565 by the line above
 blend:  a = A_fg * ALPHA / 255            C = (C_fg * a + C_bg * (255 - a)) / 255 for each of R, G, B
         a constant: a = ALPHA, C_fg from COLOR
         the background counts as opaque, and an ARGB8888 output gets A = 255
```
- **From DMA2D's manual,** which gives the choice its reason; the unit is a bench peripheral, not DMA2D: the blender's
  division rounds to the nearest lower integer (RM0456 Rev 7 §19.3.7 p.830, §19.3.13 p.835). With an opaque
  background, its equations give an alpha of 255 and the preceding line for C. RGB565 grows to 8 bits by copying the
  high bits into the low ones, with an alpha of 0xFF (§19.3.5 p.827). The constant foreground is opaque until `ALPHA`
  changes it (§19.3.13 p.835).
- **The unit's own rules,** where the manual says nothing: the product of the two alphas / 255 rounds down, and RGB565
  takes the high bits of 8.

A pixel from RGB565 to 8 bits and back is itself.

`U` is the unit in its cases.

| Case | Accesses, in order | Reads |
|---|---|---|
| a fill of 2 x 2 | `@0 W U.OUTADDR 0x100`, `@0 W U.OUTOFF 1`, `@0 W U.AREA 0x2_0002`, `@0 W U.COLOR 0xF800`, `@0 W U.CTRL2D 0x403`, `@7 R U.CTRL2D`, `@7 M16 0x108`, `@8 R U.CTRL2D`, `@8 R U.STATUS2D`, `@8 L`, `@8 M16 0x100`, `0x102`, `0x104`, `0x106`, `0x108` | 0x403, 0, 0x402, 1, 0x100, 0xF800, 0xF800, 0, 0xF800, 0xF800 |
| a copy to RGB565 | `M 0 = 0xFF12_3456`, `@0 W U.OUTADDR 0x100`, `@0 W U.AREA 0x1_0001`, `@0 W U.CTRL2D 0x411`, `@4 M16 0x100` | 0x11AA |
| RGB565 into ARGB8888 | `@0 W U.OUTADDR 0x100`, `@0 W U.AREA 0x1_0001`, `@0 W U.CTRL2D 0x111`, `@0 R U.STATUS2D`, `@0 R U.CTRL2D` | 2, 0x110 |
| a blend in place | `M 0 = 0x8033_6699`, `M 0x100 = 0xC25C`, `@0 W U.BGADDR 0x100`, `@0 W U.OUTADDR 0x100`, `@0 W U.AREA 0x1_0001`, `@0 W U.CTRL2D 0x621`, `@5 M16 0x100`, `@6 M16 0x100` | 0xC25C, 0x7AB7 (rounded to the nearest it would be 0x7AD8) |
| a blend with `ALPHA` | the same with `M 0 = 0x80FF_8040`, `M 0x100 = 0x07E0`, `@0 W U.ALPHA 0x80` before the start | 0x07E0, 0x46E2 (a = 0x40) |
| the product of the alphas | `M 0 = 0xC0FF_0000`, `@0 W U.ALPHA 0x7F`, `@0 W U.BGADDR 0x100`, `@0 W U.OUTADDR 0x100`, `@0 W U.AREA 0x1_0001`, `@0 W U.CTRL2D 0x21`, `@6 M 0x100` | 0xFF5F_0000 (a = 95; rounded to the nearest it would be 96) |
| alpha 0 | as a blend in place with `M 0 = 0x0012_3456`, `M 0x100 = 0xABCD`, `ALPHA` 0xFF | 0xABCD, 0xABCD |
| a constant over 2 lines, in place | `M 0x100 = 0x1234_07E0`, `M 0x104 = 0xFFFF`, `@0 W U.BGADDR 0x100`, `@0 W U.BGOFF 1`, `@0 W U.OUTADDR 0x100`, `@0 W U.OUTOFF 1`, `@0 W U.COLOR 0xFF_8040`, `@0 W U.ALPHA 0x80`, `@0 W U.AREA 0x1_0002`, `@0 W U.CTRL2D 0x633`, `@3 M16 0x100`, `@4 M16 0x100`, `@8 M16 0x104`, `@8 M16 0x102` | 0x07E0, 0x85E4, 0xFDF3, 0x1234 |
| a foreground that `MODE` 3 doesn't read | `M 0x100 = 0x07E0`, `@0 W U.FGADDR 0x101`, `@0 W U.BGADDR 0x100`, `@0 W U.OUTADDR 0x100`, `@0 W U.COLOR 0xFF_8040`, `@0 W U.ALPHA 0x80`, `@0 W U.AREA 0x1_0001`, `@0 W U.CTRL2D 0x633`, `@4 R U.STATUS2D`, `@4 M16 0x100` | 1, 0x85E4 |
| a 2D address that isn't aligned | `@0 W U.OUTADDR 0x101`, `@0 W U.AREA 0x1_0001`, `@0 W U.CTRL2D 0x401`, `@1 R U.STATUS2D`, `@2 R U.STATUS2D` | 0, 2 |
| lines that go backwards | `@0 W U.OUTADDR 0x104`, `@0 W U.OUTOFF 0xFFFF_FFFE`, `@0 W U.AREA 0x1_0002`, `@0 W U.COLOR 7`, `@0 W U.CTRL2D 1`, `@2 M 0x104`, `@3 M 0x100`, `@4 M 0x100`, `@4 R U.STATUS2D` | 7, 0, 7, 1 (the step is 1 - 2, -1 pixel) |
| a step around all the addresses | `M 0 = 0x11`, `M 4 = 0x22`, `@0 W U.OUTADDR 0x100`, `@0 W U.FGOFF 0x7FFF_FFFF`, `@0 W U.AREA 0x1_0003`, `@0 W U.CTRL2D 0x11`, `@4 M 0x100`, `@8 M 0x104`, `@12 M 0x108`, `@12 R U.STATUS2D` | 0x11, 0x11, 0x11, 1 (0x8000_0000 pixels of 4 bytes are 0) |
| a 2D error | `@0 W U.OUTADDR 0xFFFE`, `@0 W U.AREA 0x2_0001`, `@0 W U.CTRL2D 0x405`, `@2 R U.STATUS2D`, `@4 R U.STATUS2D`, `@4 L` | 0, 2, 0x100 |

## Decisions
- `BenchDma`'s channels don't contend. Why: peripherals pace firmware's patterns.
- The 2D unit blends a constant color. Why: the translucent fill of LVGL is one, in place.
- The blend's division rounds down. Why: the manual of DMA2D states it for its blender, so the bench unit does like
  work.
- The product of the alphas / 255 rounds down and RGB565 takes the high bits of 8, as the unit's own rules. Why: a
  bench peripheral's behavior is what this file defines, so nothing waits for a capture.
- Beats of 1, 2, or 4 bytes. Why: the study's units are bytes, halfwords, and words, and the shares count bytes.
- A beat accesses a register as a word, zero-extended. Why: the bench peripherals take words only.
- `HALF` sets with floor(`COUNT` / 2) left, and in a circle `COUNT` never reads 0. Why: an odd block needs a rule, and
  the reload is at the last beat's instant.
- A stopped channel resumes from its registers, as a new block. Why: the registers are the progress, so the channel
  keeps no other state.
- One held request, then `OVR` without an enable. Why: a lost request must show, and no firmware form of the study
  takes it by interrupt.
- A descriptor is five words, its status word with `OWN` in bit 31, `DONE` in bit 0, and a 16-bit block number, and
  its load takes no time. Why: `list` prints the numbers, and a load's time would show in no kernel.
- The 2D pace is 2 cycles per memory access. Why: a copied pixel then costs what a beat costs.
- The pixel formats ARGB8888 and RGB565 alone, an opaque background, and no conversion from RGB565 to ARGB8888. Why: the
  kernels use no others.
- The board plans an error's instant at the start or the load. Why: the interrupt of an error then comes at its own
  instant on the competitors too, as a block's end does.
- A refused write leaves the read's effect. Why: a beat is two bus accesses, as on hardware, and the second can't undo
  the first.
- A start acts at the instant of its write, the load of a descriptor and its errors included. Why: the framework lets a
  callback set its master's wake-up at the current instant, so both models can.
- No flag shows that a channel waits at a descriptor. Why: no kernel reads one; a block that isn't moved shows it.
