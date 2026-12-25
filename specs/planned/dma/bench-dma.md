# The bench DMA's registers: `BenchDma` and what the other bench peripherals add

Status: register specification for features 3d, 3e, and 5 of [dma](README.md), design read done, its findings and the
human's answers in (2026-12-25). The C model ([dmabench-device.md](dmabench-device.md)), the kernels
([dmabench-kernels.md](dmabench-kernels.md)), and feature 5's Rust model are written against it. When 3d has built it,
its sections move to `specs/architecture/bench-peripherals.md`.

It specifies `BenchDma` with its eight channels and its 2D unit, and what `BenchFifo`, `BenchCounter`, and `BenchPort`
gain for it. Where a rule comes from [the study](dmabench-competitors.md#benchdmas-registers) or a decision of the
human's, it stands as it is there; every other rule is in [Decisions](#decisions), with its reason.

```text
 BenchCounter x 3 ── a request per wrap ──────┐
 BenchFifo x 2 ── a request per item held ────┤
              ── a request per free place ────┤
                                              ▼
 SRAM, flash ◄── reads, writes ──► BenchDma: channels 0 to 7 ──► lines 0 to 7 ──► NVIC 100 to 107
 (the host's bus)                      │     the 2D unit ──────► line 8 ───────► NVIC 108
                                       ▼
        BenchFifo RX, TX; BenchPort BURST, SETCLR (inside the board)
 BenchFifo, slot 12: idle ──────────────────────────────────► line 9 ───────► NVIC 109
```

## What holds for all
- **Time:** t is the bench cycle since reset, the board's clock ([the guest's
  time](../../architecture/bench-board.md#the-guests-time)). An event at t is visible to an access of the core at t,
  as everywhere on the board.
- **The order at one instant** is [below](#the-order-at-one-instant): what changes at the clock edge, then the
  accesses of the cycle.
- **Registers** are 32-bit words with word access; each resets to 0 but `ALPHA`. An offset that names no register
  reads 0 and ignores a write. "W1C": a written 1 clears the bit.
- **A line** is a level: high while a flag is set together with its enable. A clear of the flag or of the enable
  lowers it at once.

| Slot | Peripheral | Offset |
|---|---|---|
| 1, 13, 14 | `BenchCounter` 0, 1, 2 | +0x1000, +0xD000, +0xE000 |
| 2, 12 | `BenchFifo` 0, 1 | +0x2000, +0xC000 |
| 3, 4 | `BenchPort` 0, 1 | +0x3000, +0x4000 |
| 11 | `BenchDma` | +0xB000: channel n at +0x20 x n, the 2D unit at +0x100 |

**The interrupts** are 100 to 109 on every platform: line n is interrupt 100 + n. The AN505 has them as its expansion
inputs 68 to 77, and uses none above interrupt 67 (QEMU 11.1.2 `hw/arm/mps2-tz.c:362-382`, `:945-988`, `:1332`). The
highest that Renode 1.17.0's `stm32l552.repl` drives is 99, and its NVIC takes up to 512 (`NVIC.cs:2780`). sim's bench
machine chooses its own, up to 480.

### The order at one instant
```text
 the edge of cycle t: arrivals, idle events, wraps, sigbench's blocks
      ▼
 the accesses of cycle t: the beats of channels 0 to 7, the 2D unit's, then the core's
      ▼
 the levels as they are then ──► the requests of t ──► beats from t + 4 on
```
| Rule | It is |
|---|---|
| A peripheral's own state changes at the edge, and every access of that cycle, a beat's as the core's, comes after it and sees it. So an item that arrives at a full `BenchFifo` is dropped, though a beat at that instant takes one out | hardware's |
| Two arrivals, wraps, or blocks at one edge don't see each other. An arrival at the very edge at which an idle time ends wins, since the time counts from the last item | hardware's; the last a convention |
| Among the accesses of one cycle: channel 0 to 7, the 2D unit, the core | a convention; on hardware the arbiter decides |
| A flag raises its line, to the NVIC or as a request, in its own cycle | hardware's: [the timing convention](../../hardware/stm32u585/ref/timing-convention.md), item 2 |
| A request raised at r is served by the channel's next slot, never at r itself | hardware's: the GPDMA sees a rise at t from the next slot (GPDMA-072; [chip.md](../../facts/chip.md), GPDMA1, (c)) |
| A channel's slot is the 4 cycles after the request or after its last beat, with the beat's two accesses in the last of them, so at r + 4 | the bench's; the GPDMA's beat is a read slot and a write slot (GPDMA-050 to -052) |
| A wrap is held until the channel takes it, one per channel | hardware's for one: a timer's update request is held until its acknowledge (TIM-060 to -064) |

No event leads to another at its own instant, but for a list's next descriptor and a start.

**A start acts at the instant of its write:** `CTRL.EN` at t loads a list's descriptor at t, and what is wrong with
the start or the descriptor sets `ERR` at t. An access of a register after it, also at t, sees that.

**The limit:** one instruction can make several accesses at one instant. In sim a master runs after the access that
starts it, before the next access of a register or at the instruction's end. So a later plain access of the same
instruction, the second word of a store of several, doesn't see what the DMA did at t, and the DMA sees that word. The
C model isn't the same there: it loads the descriptor inside the write, before the second word. No firmware can tell
on `BenchDma`: at a start it only reads, and the words beside `CTRL` are registers, not plain memory.

## `BenchDma`'s channels
| Offset | Register | Access | Behavior |
|---|---|---|---|
| +0x00 | `CTRL` | read/write, acts | [below](#ctrl) |
| +0x04 | `SRC` | read/write | the address the next beat reads |
| +0x08 | `DST` | read/write | the address the next beat writes |
| +0x0C | `COUNT` | read/write | the beats left of the block |
| +0x10 | `STATUS` | read, W1C | [the flags](#flags-and-the-line) |
| +0x14 | `NEXT` | read/write | in list mode the address of the descriptor to load next |
| +0x18 | `MARK` | read/write | `STATUS.MARK` sets when the block has moved this many beats; 0 is never |

`SRC`, `DST`, and `COUNT` are the progress: a read at t has every beat up to and at t. While `EN` is 1, a write to any
register but `CTRL` and `STATUS` is ignored.

### `CTRL`
| Bits | Field | Meaning |
|---|---|---|
| 0 | `EN` | starts the channel; the channel clears it when it ends |
| 1, 2, 3, 4 | `DONEIE`, `HALFIE`, `ERRIE`, `MARKIE` | an enable per flag |
| 5 | `CIRC` | at the block's end the channel starts the same block again |
| 6 | `LIST` | blocks come from [descriptors](#lists); `CIRC` is ignored |
| 7, 8 | `SINC`, `DINC` | `SRC`, `DST` advance by the beat's size |
| 10:9 | `SIZE` | a beat's size: 0 a byte, 1 a halfword, 2 a word |
| 15:12 | `REQ` | 0 software; 1, 2 `BenchFifo` 0, 1 holds an item; 3, 4 `BenchFifo` 0, 1 has a free place to send; 5, 6, 7 `BenchCounter` 0, 1, 2 wraps |
| 19:16 | `BURST` | the beats of a request, less 1 |

The other bits read 0. While `EN` is 1, a write changes the four enables, and `EN` if it is written 0; the other
fields are ignored.

### Beats
- **A beat** reads `SIZE` bytes at `SRC` and writes them at `DST`, two bus accesses at one instant, then counts. An
  address inside the board's window is a register, read and written as the core does at that instant with all its
  effects, as a word: a write is extended with zeros, a read cut to the size. Any other address is the machine's bus.
- **The pace:** a beat takes 4 cycles. By software, a block started at s has its k-th beat at s + 4k. For a request at
  r, the beats are at r + 4, r + 8, and so on, `BURST` + 1 of them, or fewer where the block ends.
- **A level request,** `REQ` 1 to 4, is judged when the channel starts, when a descriptor is loaded, after a request's
  last beat, and whenever the level changes. So a `BenchFifo` that holds items moves one every 4 cycles.
- **A request once taken stays:** its `BURST` + 1 beats come, also where `DMAEN` or the level falls before them. So
  where two channels wait on one `BenchFifo` with one item, both take the request, and the higher channel reads 0; a
  beat into a `BenchFifo` without a free place is dropped there and sets `TXOVR`.
- **An edge request,** `REQ` 5 to 7, is a wrap while `EN` is 1. A channel that is busy with a request, or waits at a
  descriptor, holds one more; a further one is lost and sets `OVR`. The held one counts as raised at the last beat's
  instant, or at the load that ends the wait. It lives on into a circle's next lap and a list's next block, and goes
  where the channel ends: by its last block, a stop, or an error.
- **No contention:** each channel keeps its own pace whatever the others do, and at one instant the lower channel's
  beat comes first. Why: firmware's patterns are paced by peripherals, far below what a controller can move.
- **An end:** a block without `CIRC` and `LIST` clears `EN`. In a circle, `SRC`, `DST`, and `COUNT` take their values
  from the start at the last beat's instant, so `COUNT` never reads 0, and by software the next beat comes 4 cycles
  later.
- **A stop:** a write that clears `EN` at t drops every beat after t and a held request. The registers keep the
  progress, and a start without `LIST` goes on from it as a block of its own.
- **An error at a beat:** its `SRC` or `DST` isn't a multiple of `SIZE`, or inside the window of 4; the bus doesn't
  route it; or its register is in an empty slot or `BenchDma`'s own. The beat then neither reads nor writes, doesn't
  count, sets `ERR`, and clears `EN`. So a byte channel whose `DST` advances inside the window fails at its second
  beat.
- **The instant of an error is planned:** the block's addresses are fixed when it starts, or when its descriptor is
  loaded, so the board knows then at which beat it ends ([a lazy transfer](concept.md#a-lazy-transfer), "Errors"). So
  no beat starts into a range that the bus doesn't route, and no item is lost to one.
- **A refusal at the access** is left for a target that is routed and refuses by its state. Both set `ERR` and clear
  `EN` at that instant, with none of the beat's other flags: a refused read moves nothing, and `SRC`, `DST`, and
  `COUNT` stay; a refused write can't undo the read. An item taken out of a `BenchFifo` is lost, `COUNT` is one less,
  `SRC` has advanced where `SINC` is set, and `DST` stays at the refused address. So the GPDMA's registers read too
  (GPDMA-095, GPDMA-096, [spec.md](../../hardware/stm32-periph/gpdma/spec.md), values derived there).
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

All are W1C. The channel's line is high while one of `DONE`, `HALF`, `ERR`, and `MARK` is set with its enable.
A flag set again while it is set shows nothing.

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
- **A descriptor with `OWN` 0:** the channel waits, with `EN` 1 and `NEXT` still that descriptor's address. A write to
  `CTRL` with `EN` 1 makes it look again, as a write to a MAC ring's tail pointer does. To a channel that doesn't
  wait, that write changes the enables and nothing else.
- **A stop in a list** drops the rest of the block; its descriptor keeps `OWN` 1. A start loads the descriptor at
  `NEXT`, so the one after it, with the blocks counted from 0 again; to repeat the stopped one, firmware writes `NEXT`
  first.
- **An error of a descriptor,** at its load: `NEXT` 0 at a start, not a multiple of 4, or in the board's window, or
  five words that the bus refuses to read or, for the status, to write. It sets `ERR` at that instant, at a block's
  end beside `DONE`.
- **Every error** ends the list and leaves the descriptor's status word as it is.

## The 2D unit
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
  background and the output may be one buffer. `MODE` 3 reads no foreground: LVGL's translucent fill, in place (the
  study's `twod-fill`, LB1; `study/large.md`). Memory only.
- **The pace** is 2 cycles per memory access: the k-th pixel is there at s + 2k in a fill, s + 4k in a copy, s + 6k in
  a blend, and s + 4k in a blend of a constant, which reads the background and writes.
- **The end:** the last pixel sets `DONE` and clears `START`. 
- **An error at a pixel:** one of its addresses isn't a multiple of its format's size, lies in the board's window, or
  is refused by the bus. It is planned at the start, sets `ERR`, and clears `START`; the pixels before it stay. At the
  start itself: an `AREA` with a 0, and an RGB565 input with an ARGB8888 output, which no kernel uses.
- **While `START` is 1,** only `STATUS2D` takes a write; an operation can't be stopped. The line is high while `DONE`
  or `ERR` is set with its enable.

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
  background, its equations give an alpha of 255 and the line for C above. RGB565 grows to 8 bits by copying the high
  bits into the low ones, with an alpha of 0xFF (§19.3.5 p.827). The constant foreground is opaque until `ALPHA`
  changes it (§19.3.13 p.835).
- **The unit's own rules,** where the manual says nothing: A_fg x `ALPHA` / 255 rounds down, and 8 bits are cut to
  RGB565.

A pixel from RGB565 to 8 bits and back is itself.

## `BenchFifo` adds
`READY`, `membench`'s mode without time, stays as it is: while `CTRL.READY` is 1, `TX`, `RX`, and `STATUS` behave as
they do today, and the timed side is at reset. So a write that sets it stops the source, drops the items held and
those on their way out, ends a running idle time, and clears `OVR`, `IDLE`, and `TXOVR`, by which the line falls;
`CTRL`'s other bits and `PERIOD` keep their values. A write that clears it starts from there. `membench`'s kernels set
`READY` before they use the block, so nothing of them changes.

| Register | Adds, while `READY` is 0 |
|---|---|
| `CTRL` | bit 0 `SRC`: the source runs; bit 1 `IE`: the enable of `IDLE`; bit 2 `DMAEN`: the requests of both sides; bit 3 `WIRE`: items come from the other `BenchFifo`, and `SRC` is ignored |
| `PERIOD` | the cycles per item of the source and of the sending side, and the unit of the idle time; 0 acts as 1 |
| `RX` | a read takes the oldest item, 0 when empty |
| `STATUS` | bit 0 `NE`; W1C bits 1 `OVR`, 2 `IDLE`, 3 `TXOVR`; bits 11:8 the items held, 0 to 8; bits 15:12 the items not yet sent, 0 to 8 |
| `TX` | a write sends an item |

- **The source** runs while `SRC` is 1 and `WIRE` and `READY` are 0. Started at s, by the write that brings this
  about, also one that clears `WIRE` or `READY`, it delivers the item k = 0, 1, 2, ... at s + (k + 1) x `PERIOD`. A
  write that ends it drops the next item; one that leaves it running changes nothing. Each start counts from 0; the
  count of `READY`'s sequence is another.
- **Sending:** an item written at w arrives at the wire's other end at max(w, the arrival of the item before) +
  `PERIOD`, the sender's. It holds one of 8 places until then. A write with all 8 taken is dropped and sets `TXOVR`.
  An item whose other end has `WIRE` 0 or `READY` 1 at its arrival is lost there: no `OVR`, and no arrival for `IDLE`.
- **The wire** joins the two `BenchFifo`s in both directions.
- **An arrival** at a `BenchFifo` with 8 items is dropped and sets `OVR`.
- **`IDLE`** sets once, two of the receiver's `PERIOD`s after the last arrival, a dropped one included, if no other
  comes up to and at that instant. An arrival starts the time anew, and `READY` ends it; nothing else does, neither a
  write to `WIRE`, `SRC`, or `IE` nor a read.
- **The requests:** with `DMAEN`, one while an item is held, and one while fewer than 8 places are taken.
- **The line** is `IDLE` AND `IE`. Only `BenchFifo` 1's reaches the NVIC, as line 9.
- **A `PERIOD` write** acts on what starts after it: the source's next item, every item already written to `TX`, and a
  running idle time keep their instants.

## `BenchCounter` and `BenchPort` add
- **`BenchCounter`:** each reload is a request to every channel that waits for that counter. No register changes; `IE`
  still acts on nothing. The second and third are copies of the first in slots 13 and 14. So three paces run at once.
- **`BenchPort` +0x40 `BURST`:** a write goes to `CFG[i]`, and i steps through 0, 1, 2, 3, and 0 again; it reads 0. As
  a timer's burst register, one address forwards to four registers.
- **`BenchPort` +0x44 `BINDEX`:** reads i; a write sets it to its bits 1:0.

## Events
The model counts what it does, per kind, beside the board's events (`bench_board_events`): the beats and their bytes,
the 2D unit's pixels and their output bytes, and the blocks, halves, marks, and idle events. A beat's bytes are
`SIZE`, once per beat. [The mix's shares](dmabench-kernels.md#the-mix) are the two sums of bytes.

## Hand-worked cases
Each starts at reset, at a rate of 1 to 1. The machine's bus is 64 KB of RAM at 0, which refuses each write from
0xE000 to 0xEFFF by its state: it is routed, so no check at the start shows it. `@t W r v` writes a register at t,
`@t R r` reads it, `@t M a` reads the word (`M16` the halfword) at address a, `@t L` the ten lines as a mask;
`M a = v` is the RAM before, or with `@t` a write by the core. `D` is channel 0, `D1` channel 1, `U` the 2D unit, `F0`
and `F1` the `BenchFifo`s, `C` counter 0, `P` port 0. `start(c, s, d, n)` is `@0` the writes of `SRC` s, `DST` d,
`COUNT` n, then `CTRL` c. `RAM4` is the words 1, 2, 3, 4 at 0.

| Case | Accesses, in order | Reads |
|---|---|---|
| a block | `RAM4`, `start(0x583, 0, 0x100, 4)`, `@7 R D.STATUS`, `@8 R D.STATUS`, `@15 R D.COUNT`, `@15 M 0x10C`, `@15 L`, `@16 R D.COUNT`, `@16 R D.STATUS`, `@16 M 0x10C`, `@16 L`, `@16 R D.CTRL` | 0, 2, 1, 0, 0, 0, 3, 4, 1, 0x582 |
| a clear lowers the line | as a block, then `@16 W D.STATUS 1`, `@16 L`, `@16 R D.STATUS` | 0, 2 |
| the half of 5 | `start(0x581, 0, 0x100, 5)`, `@11 R D.STATUS`, `@12 R D.STATUS` | 0, 2 |
| bytes | `M 0 = 0x44332211`, `start(0x181, 1, 0x102, 2)`, `@8 M 0x100` | 0x33220000 |
| a stop, then on | `RAM4`, `start(0x583, 0, 0x100, 4)`, `@9 W D.CTRL 0x582`, `@20 R D.COUNT`, `@20 R D.SRC`, `@20 R D.DST`, `@20 W D.CTRL 0x583`, `@23 M 0x108`, `@24 M 0x108`, `@28 R D.STATUS` | 2, 8, 0x108, 0, 3, 3 |
| `MARK` | `@0 W D.MARK 1`, `start(0x591, 0, 0x100, 3)`, `@3 R D.STATUS`, `@4 R D.STATUS`, `@4 L` | 0, 8, 1 |
| a refused beat | `start(0x589, 0, 0x2000_0000, 2)`, `@4 R D.STATUS`, `@4 R D.COUNT`, `@4 R D.CTRL`, `@4 L` | 4, 2, 0x588, 1 |
| a write refused by state | `start(0x589, 0, 0xE000, 2)`, `@4 R D.STATUS`, `@4 R D.COUNT`, `@4 R D.SRC`, `@4 R D.DST`, `@8 R D.COUNT` | 4, 1, 4, 0xE000, 1 |
| the same from a `BenchFifo` | `@0 W F0.PERIOD 100`, `@0 W F0.CTRL 5`, `start(0x1509, F0.RX, 0xE000, 2)`, `@103 R F0.STATUS`, `@104 R F0.STATUS`, `@104 R D.STATUS`, `@104 R D.COUNT`, `@104 R D.DST`, `@104 R D.CTRL`, `@104 L`, `@204 R F0.STATUS` | 0x101, 0, 4, 1, 0xE000, 0x1508, 1, 0x101 (the item 0 is lost, the item 1 stays) |
| a refused start | `start(0x583, 0, 0x100, 0)`, `@0 R D.STATUS`, `@0 R D.CTRL` | 4, 0x582 |
| two channels at one instant | `RAM4`, `start(0x401, 0, 0x100, 1)`, the same on `D1` from 4, `@4 M 0x100` | 2 |
| a source that isn't aligned | `start(0x589, 2, 0x100, 1)`, `@3 R D.STATUS`, `@4 R D.STATUS`, `@4 R D.COUNT` | 0, 4, 1 |
| a byte address that advances in the window | `M 0 = 0x2211`, `start(0x189, 0, P.CFG0, 2)`, `@4 R P.CFG0`, `@4 R D.STATUS`, `@8 R D.STATUS`, `@8 R D.COUNT`, `@8 L` | 0x11, 2, 6, 1, 1 |
| a circle from the source | `@0 W F0.PERIOD 100`, `@0 W F0.CTRL 5`, `start(0x1527, F0.RX, 0x100, 4)`, `@103 R D.COUNT`, `@104 R D.COUNT`, `@204 L`, `@404 R D.COUNT`, `@404 R D.STATUS`, `@404 M 0x10C`, `@504 M 0x100` | 4, 3, 1, 4, 3, 3, 4 |
| a burst per wrap | the words 1 to 8 at 0, `@0 W C.RELOAD 99`, `@0 W C.CTRL 1`, `start(0x35483, 0, P.BURST, 8)`, `@115 R P.CFG3`, `@116 R P.CFG3`, `@203 R P.CFG0`, `@204 R P.CFG0`, `@216 L` | 0, 4, 1, 5, 1 |
| a lost request | `@0 W C.RELOAD 19`, `@0 W C.CTRL 1`, `start(0xF5581, 0, 0x100, 64)`, `@59 R D.STATUS`, `@60 R D.STATUS`, `@84 R D.COUNT`, `@88 R D.COUNT` | 0, 0x10, 48, 47 (the wrap at 40 is held, that at 60 lost) |
| a wrap held over a wait | `RAM4`; at 0x200 the words 0, 0x100, 1, 0x220, 0x8000_0000; at 0x220 the words 8, 0x108, 1, 0x200, 0; `@0 W C.RELOAD 29`, `@0 W C.CTRL 1`, `@0 W D.NEXT 0x200`, `@0 W D.CTRL 0x55C1`, `@34 M 0x210`, `@89 R D.STATUS`, `@90 R D.STATUS`, `@100 M 0x230 = 0x8000_0000`, `@100 W D.CTRL 0x55C1`, `@104 M 0x108` | 1, 3, 0x13, 3 (the wrap at 60 is held, that at 90 lost) |
| a list that waits | `RAM4`; at 0x200 the words 0, 0x100, 2, 0x220, 0x8000_0000; at 0x220 the words 8, 0x108, 2, 0x200, 0; `@0 W D.NEXT 0x200`, `@0 W D.CTRL 0x5C3`, `@7 M 0x210`, `@8 M 0x210`, `@8 R D.STATUS`, `@8 L`, `@99 M 0x108`, `@99 R D.NEXT`, `@99 R D.CTRL` | 0x8000_0000, 1, 3, 1, 0, 0x220, 0x5C3 (the second block isn't moved) |
| and goes on | then `@100 W D.STATUS 3`, `@100 M 0x230 = 0x8000_0000`, `@100 W D.CTRL 0x5C3`, `@100 R D.STATUS`, `@108 M 0x230`, `@108 M 0x10C`, `@108 R D.STATUS` | 0, 0x101, 4, 3 |
| a list that ends | `RAM4`; at 0x200 the words 0, 0x100, 1, 0, 0x8000_0000; `@0 W D.NEXT 0x200`, `@0 W D.CTRL 0x5C3`, `@4 M 0x210`, `@4 R D.CTRL`, `@4 R D.STATUS` | 1, 0x5C2, 3 |
| a start with `NEXT` 0 | `@0 W D.CTRL 0x5C1`, `@0 R D.STATUS`, `@0 R D.CTRL` | 4, 0x5C0 |
| a list stopped in mid-block | as "a list that waits", but the second descriptor's status 0x8000_0000 and `CTRL` 0x5C1; `@5 W D.CTRL 0x5C0`, `@5 R D.COUNT`, `@5 R D.NEXT`, `@6 W D.CTRL 0x5C1`, `@10 R D.SRC`, `@10 M 0x210` | 1, 0x220, 0xC, 0x8000_0000 |
| a paced list that waits | at 0x200 the words `F0.RX`, 0x100, 2, 0x220, 0x8000_0000; at 0x220 the words `F0.RX`, 0x108, 2, 0x200, 0; `@0 W F0.PERIOD 10`, `@0 W F0.CTRL 5`, `@0 W D.NEXT 0x200`, `@0 W D.CTRL 0x1541`, `@24 M 0x210`, `@60 R F0.STATUS`, `@60 M 0x230 = 0x8000_0000`, `@60 W D.CTRL 0x1541`, `@63 R D.COUNT`, `@64 R D.COUNT`, `@68 M 0x230`, `@68 M 0x10C` | 1, 0x401, 2, 1, 0x101, 3 (the level is high already at the load) |
| two channels on one item | `@0 W F0.PERIOD 100`, `@0 W F0.CTRL 5`, `start(0x1501, F0.RX, 0x100, 2)`, the same on `D1` to 0x200, `@104 R D.COUNT`, `@104 R D1.COUNT`, `@204 M 0x104`, `@204 M 0x204` | 1, 1, 1, 0 (the item 1 goes to channel 0) |
| a channel that sends | `@0 W F0.PERIOD 100`, `@0 W F0.CTRL 4`, `@0 W F1.CTRL 8`, `start(0x3083, 0, F0.TX, 12)`, `@32 R D.COUNT`, `@32 R F0.STATUS`, `@107 R D.COUNT`, `@108 R D.COUNT`, `@408 R D.STATUS` | 4, 0x8000, 4, 3, 3 (8 places full at 32, the first free at 104) |
| the source | `@0 W F0.PERIOD 100`, `@0 W F0.CTRL 1`, `@99 R F0.STATUS`, `@100 R F0.STATUS`, `@200 R F0.STATUS`, `@200 R F0.RX` x 3, `@200 R F0.STATUS` | 0, 0x101, 0x201, 0, 1, 0, 0 |
| an overrun | `@0 W F0.PERIOD 10`, `@0 W F0.CTRL 1`, `@89 R F0.STATUS`, `@90 R F0.STATUS`, `@90 W F0.STATUS 2`, `@90 R F0.STATUS` | 0x801, 0x803, 0x801 |
| an arrival at a beat's instant, full | `@0 W F0.PERIOD 10`, `@0 W F0.CTRL 5`, `@86` the writes of `start(0x1501, F0.RX, 0x100, 2)`, `@89 R F0.STATUS`, `@90 R F0.STATUS`, `@90 M 0x100`, `@94 M 0x104` | 0x801, 0x703, 0, 1 (the item 8 is dropped, then the beat takes the item 0) |
| the source, rewritten and stopped | `@0 W F0.PERIOD 100`, `@0 W F0.CTRL 1`, `@50 W F0.CTRL 5`, `@100 R F0.STATUS`, `@150 W F0.CTRL 0`, `@250 R F0.STATUS`, `@250 W F0.CTRL 1`, `@250 R F0.RX`, `@349 R F0.STATUS`, `@350 R F0.STATUS`, `@350 R F0.RX` | 0x101, 0x101, 0, 4, 0x105, 0 |
| a new `PERIOD` and queued items | `@0 W F0.PERIOD 100`, `@0 W F1.PERIOD 1000`, `@0 W F1.CTRL 8`, `@0 W F0.TX` x 2, `@0 W F0.PERIOD 10`, `@0 W F0.TX 3`, `@199 R F1.STATUS`, `@200 R F1.STATUS`, `@209 R F1.STATUS`, `@210 R F1.STATUS` | 0x101, 0x201, 0x201, 0x301 |
| the idle event | `@0 W F0.PERIOD 100`, `@0 W F1.PERIOD 100`, `@0 W F1.CTRL 0xA`, `@0 W F0.TX 7`, `@99 R F1.STATUS`, `@299 R F1.STATUS`, `@300 R F1.STATUS`, `@300 L`, `@300 W F1.STATUS 4`, `@300 L`, `@900 R F1.STATUS` | 0, 0x101, 0x105, 0x200, 0, 0x101 |
| an item at the idle instant | as above to `F0.TX 7`, `@200 W F0.TX 8`, `@300 R F1.STATUS`, `@499 R F1.STATUS`, `@500 R F1.STATUS` | 0x201, 0x201, 0x205 |
| nine items sent at once | `@0 W F0.PERIOD 100`, `@0 W F0.TX` x 9, `@0 R F0.STATUS`, `@100 R F0.STATUS`, `@800 R F0.STATUS` | 0x8008, 0x7008, 8 |
| `READY` stands apart | `@0 W F0.CTRL 0x10`, `@0 W F0.TX 7`, `@0 R F0.STATUS`, `@0 R F0.RX` x 2, `@0 W F0.CTRL 0`, `@0 R F0.STATUS` | 0x101, 0, 1, 0 |
| `READY` ends a running idle time | `@0 W F0.PERIOD 100`, `@0 W F0.TX 7`, `@0 W F1.PERIOD 100`, `@0 W F1.CTRL 0xA`, `@100 R F1.STATUS`, `@150 W F1.CTRL 0x1A`, `@150 W F1.CTRL 0xA`, `@150 R F1.STATUS`, `@400 R F1.STATUS` | 0x101, 0, 0 |
| the burst's index | `@0 W P.BURST 1`, `@0 W P.BURST 2`, `@0 R P.BINDEX`, `@0 W P.BINDEX 0`, `@0 W P.BURST 3`, `@0 R P.CFG0`, `@0 R P.CFG1`, `@0 R P.BURST` | 2, 3, 2, 0 |
| a fill of 2 x 2 | `@0 W U.OUTADDR 0x100`, `@0 W U.OUTOFF 1`, `@0 W U.AREA 0x2_0002`, `@0 W U.COLOR 0xF800`, `@0 W U.CTRL2D 0x403`, `@7 R U.CTRL2D`, `@7 M16 0x108`, `@8 R U.CTRL2D`, `@8 R U.STATUS2D`, `@8 L`, `@8 M16 0x100`, `0x102`, `0x104`, `0x106`, `0x108` | 0x403, 0, 0x402, 1, 0x100, 0xF800, 0xF800, 0, 0xF800, 0xF800 |
| a copy to RGB565 | `M 0 = 0xFF12_3456`, `@0 W U.OUTADDR 0x100`, `@0 W U.AREA 0x1_0001`, `@0 W U.CTRL2D 0x411`, `@4 M16 0x100` | 0x11AA |
| RGB565 into ARGB8888 | `@0 W U.OUTADDR 0x100`, `@0 W U.AREA 0x1_0001`, `@0 W U.CTRL2D 0x111`, `@0 R U.STATUS2D`, `@0 R U.CTRL2D` | 2, 0x110 |
| a blend in place | `M 0 = 0x8033_6699`, `M 0x100 = 0xC25C`, `@0 W U.BGADDR 0x100`, `@0 W U.OUTADDR 0x100`, `@0 W U.AREA 0x1_0001`, `@0 W U.CTRL2D 0x621`, `@5 M16 0x100`, `@6 M16 0x100` | 0xC25C, 0x7AB7 (rounded to the nearest it would be 0x7AD8) |
| a blend with `ALPHA` | the same with `M 0 = 0x80FF_8040`, `M 0x100 = 0x07E0`, `@0 W U.ALPHA 0x80` before the start | 0x07E0, 0x46E2 (a = 0x40) |
| alpha 0 | the same with `M 0 = 0x0012_3456`, `M 0x100 = 0xABCD`, `ALPHA` 0xFF | 0xABCD, 0xABCD |
| a constant over 2 lines, in place | `M 0x100 = 0x1234_07E0`, `M 0x104 = 0xFFFF`, `@0 W U.BGADDR 0x100`, `@0 W U.BGOFF 1`, `@0 W U.OUTADDR 0x100`, `@0 W U.OUTOFF 1`, `@0 W U.COLOR 0xFF_8040`, `@0 W U.ALPHA 0x80`, `@0 W U.AREA 0x1_0002`, `@0 W U.CTRL2D 0x633`, `@3 M16 0x100`, `@4 M16 0x100`, `@8 M16 0x104`, `@8 M16 0x102` | 0x07E0, 0x85E4, 0xFDF3, 0x1234 |
| a 2D address that isn't aligned | `@0 W U.OUTADDR 0x101`, `@0 W U.AREA 0x1_0001`, `@0 W U.CTRL2D 0x401`, `@1 R U.STATUS2D`, `@2 R U.STATUS2D` | 0, 2 |
| a 2D error | `@0 W U.OUTADDR 0xFFFE`, `@0 W U.AREA 0x2_0001`, `@0 W U.CTRL2D 0x405`, `@2 R U.STATUS2D`, `@4 R U.STATUS2D`, `@4 L` | 0, 2, 0x100 |

A stepping model of these rules, written for this file ([spikes/bench-dma/](spikes/bench-dma/): `sim.py`, the cases
`cases2.py`, the bound's check `bound.py`), gives every value of the table. It shares this file's reading of the rules,
so it isn't an independent check; the C model and the Rust model are.

## What it leaves out
Each has no kernel: channels that contend, a sleep mode, priorities, a width that differs between two
memories, a byte exchange, a channel's start by another channel's end, a CLUT, and an end by a length field.

## Decisions
The study and the human's earlier decisions fixed eight channels and a line each, an enable per flag, `DONE` and
`HALF` per lap and descriptor, `MARK`, `COUNT` as progress, 4 cycles a beat, the owner bit and the restart by
`CTRL.EN`, bursts into `CFG0` to `CFG3`, a sink's request, the idle event after two periods with its own line, two
`BenchFifo`s on one wire, and the 2D unit on its own line. The human agreed the rest on 2026-12-25:
- `BenchDma`'s channels don't contend. Why: firmware's patterns are paced by peripherals; the framework's support for
  controllers whose channels do is shown on a test DMA in features 5 and 7.
- The 2D unit blends a constant color. Why: LVGL's translucent fill is one, in place.
- The blend's division rounds down. Why: DMA2D's manual states it for its blender, so the bench unit does like work.
- A x `ALPHA` / 255 rounds down and 8 bits are cut to RGB565, as the unit's own rules. Why: a bench peripheral's
  behavior is what this file defines, so nothing waits for a capture.
- Beats of 1, 2, or 4 bytes. Why: the study's units are bytes, halfwords, and words, and the shares count bytes.
- A beat accesses a register as a word, zero-extended. Why: the bench peripherals take words only.
- `HALF` sets with floor(`COUNT` / 2) left, and in a circle `COUNT` never reads 0. Why: an odd block needs a rule, and
  the reload is at the last beat's instant.
- A stopped channel resumes from its registers, as a new block. Why: the registers are the progress, so no other state
  is kept.
- One held request, then `OVR` without an enable. Why: a lost request must show, and no firmware form of the study
  takes it by interrupt.
- A descriptor is five words, its status word with `OWN` in bit 31, `DONE` in bit 0, and a 16-bit block number, and
  its load takes no time. Why: `list` prints the numbers, and a load's time would show in no kernel.
- The 2D pace is 2 cycles per memory access. Why: a copied pixel then costs what a beat costs.
- Two pixel formats, ARGB8888 and RGB565, an opaque background, and no conversion from RGB565 to ARGB8888. Why: the
  kernels use no others.
- `READY` puts `BenchFifo`'s timed side at reset. Why: `membench`'s kernels and cases stay as they are, and a kernel can
  end a call with nothing left behind.
- 8 places to send, and an item keeps its place until it arrives. Why: one rule then gives the level, the request, and
  the arrival.
- Only `BenchFifo` 1's idle event has a line. Why: ten lines were agreed, and only `ring-in` waits for it, on that one.
- `BINDEX` sets the burst's first register, and `BURST` is at +0x40. Why: a call starts at `CFG0` whatever ran before,
  and a test of sim checks that +0x20 names no register.
- The order at one instant follows hardware: the edge's changes, then the cycle's accesses; only the order among the
  masters is a convention. Why: an access on hardware comes after the edge and sees it, and the arbiter's order isn't a
  peripheral's.
- An error's instant is planned at the start or the load. Why: the interrupt of an error then comes at its own instant
  on the competitors too, as a block's end does.
- A refused write leaves the read's effect. Why: a beat is two bus accesses, as on hardware, and the second can't undo
  the first.
- A start acts at the instant of its write, the descriptor's load and its errors included. Why: the framework lets a
  callback set its master's wake-up at the current instant, so both models can.
- No flag shows that a channel waits at a descriptor. Why: no kernel reads one; a block that isn't moved shows it.
- Interrupts 100 to 109 on every platform. Why: one vector table for all.
