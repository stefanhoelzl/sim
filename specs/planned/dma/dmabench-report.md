# Report: `dmabench` on the competitors

Status: measured for feature 3e of [dma](README.md), design note [dmabench-kernels.md](dmabench-kernels.md). Every
number is **[M]**, from [spikes/dmabench/](spikes/dmabench/run.py), whose output is
[results.txt](spikes/dmabench/results.txt), at one bench cycle per instruction.

## The lines
Each of the eleven ELFs prints its expected line in 5 of 5 runs on QEMU with `-icount` and on Renode, in the
competitor build, and so do the 14 ELFs of the bench peripherals, unchanged. The lines were computed before any run
(`tools/bench/dmabench_lines.py`), and every kernel's first form printed its own on both hosts. The
`checksum:` lines of the gate's build are the same, one run each.

## The faults
On Renode, a model that does one unit wrong in the whole run ([mutate.py](spikes/dmabench/mutate.py), `run.py faults`):
each run fails, by the kernel's verify.

| Fault | In an early call | In the last call |
|---|---|---|
| one bit of one unit flipped | every kernel; the mix in `message-irq` and in `head` | |
| one beat or pixel dropped | | `copy`'s fourth block; `2d-poll`'s background and its copy |
| the last beat of every block dropped | `copy` | `copy` |
| one item lost without `OVR` | `list` | |

A flip in an early call shows where a line covers the unit; [what no check
sees](../../architecture/benchmarks.md#dmabench) has the others, per kernel in bytes.

## A call of each kernel
The bytes and the counts are those of a debug build of the board, over the gate build's calls; awake are the
instructions that the core executed, without its sleep.

| Kernel | Bytes | Units | Interrupts and ticks | Cycles, QEMU | Cycles, Renode | Awake, QEMU | Awake, Renode |
|---|---:|---|---|---:|---:|---:|---:|
| `copy` | 32 896 | 8 224 words | 5 | 34 278 | 34 267 | 1 539 | 1 536 |
| `message-irq` | 8 928 | 8 416 bytes, 128 words | 92, 68 ticks | 544 109 | 544 031 | 48 375 | 48 373 |
| `message-poll` | 3 928 | 3 928 bytes | 0 | 141 616 | 141 611 | 141 616 | 141 611 |
| `ring-in` | 4 992 | 1 024 bytes, 992 words | 70, 4 of them idle events | 5 315 728 | 5 315 677 | 15 536 | 15 494 |
| `ring-out` | 24 576 | 8 192 halfwords, 2 048 words | 6 | 18 326 263 | 18 326 222 | 14 946 220 | 14 946 181 |
| `periph` | 5 996 | 1 499 words, 880 of them the frames' | 12, 12 ticks | 96 170 | 96 039 | 6 962 | 6 962 |
| `list` | 9 924 | 2 481 words | 24, and 24 empty entries | 496 563 | 496 548 | 22 939 | 22 934 |
| `2d-poll` | 52 480 | 24 960 pixels | 0 | 77 485 | 77 481 | 77 485 | 77 481 |
| `2d-irq` | 26 112 | 13 056 pixels | 2 | 87 732 | 87 731 | 87 732 | 87 731 |
| `head` | 148 | 148 bytes | 8, 4 ticks | 192 130 | 192 031 | 6 577 | 6 575 |

- **Per event,** the awake instructions over the interrupts and ticks: `copy` 308, `message-irq` 302, `ring-in` 222,
  `periph` 290, `list` 478 with the empty entries, `head` 548. `ring-out` and the two polled kernels spin, so
  theirs say nothing. `2d-irq` doesn't spin: it draws for 32 640 instructions beside a copy of 26 112 cycles, so its flag
  is up by the first look, and its instructions are its drawing and its sums.
- **The two hosts** execute the same work within 0.3 % per call. So neither counts an instruction for an exception's
  entry or return that the other doesn't, which [feature 5c](dmabench-list.md#the-test-of-the-rates) asks.
- **What the data doesn't fix:** `periph`'s tables, 19 and 600 words on QEMU and 19 and 599.05 in the mean on Renode;
  `list`'s one word of the next frame. In the mix the fast table moves 28 words fewer on Renode, of
  950 778 beats. Every other count is equal on both.

## The handlers
The most instructions of a handler, at its vector's entry and exit, on QEMU; Renode's are 3 or 4 more, since it takes
an access at the start of its block.

| Kernel | Handler | Longest | Until the next event or deadline |
|---|---|---:|---:|
| `copy` | the end of a block | 260 | none |
| `message-irq` | either channel's end; the tick | 22; 8 | 4 096 after 60 bytes; 14 080 after 404 |
| `ring-in` | the byte ring's; the idle event's; the word ring's half | 18; 13; 135 | 409 600; none; 58 848, 3 678 for the stop |
| `ring-out` | the halfword ring's; the word ring's, refill and sum | 26; 2 606 | 3 628; 853 000, 3 333 for the stop |
| `periph` | a frame's end | 22 | 2 400: a tick less the transfer, 5 089, and about 500 to fill the frame before it |
| `list` | a frame's end | 16 | 2 800 |
| `2d-irq` | the copy's end | 16 | none |
| `head` | the first byte's, its spin included | 1 296 | 2 560, the shortest packet's end |

No kernel is over its budget. `message-irq`'s 404-byte exchange got a fifth tick for the rates of feature 5c: with four
it kept them only up to 1.7 cycles per instruction.

**The ticks of a call** with the reloads scaled as in feature 5c, at 1, 1.6, 1.884, 2, and 2.5 cycles per instruction,
are the same on both hosts at each: 68 of `message-irq`, 12 of `periph`, 4 of `head`, with no transfer late.

## The mix
A sequence moves 1 711 320 bytes in 693 675 305 cycles on QEMU, 4.34 s of guest time, and 693 581 445 on Renode. The
core is awake for 134 M instructions of it.

| Kernel | Calls | Bytes a call | Bytes in the mix | Share, % | The study's, % | Points |
|---|---:|---:|---:|---:|---:|---:|
| `copy` | 3 | 32 896 | 98 688 | 5.77 | 5.2 | +0.57 |
| `message-irq` | 47 | 8 928 | 419 616 | 24.52 | 24.8 | -0.28 |
| `message-poll` | 31 | 3 928 | 121 768 | 7.12 | 7.1 | +0.02 |
| `ring-in` | 66 | 4 992 | 329 472 | 19.25 | 19.6 | -0.35 |
| `ring-out` | 8 | 24 576 | 196 608 | 11.49 | 11.0 | +0.49 |
| `periph` | 23 | 5 996 | 137 908 | 8.06 | 8.2 | -0.14 |
| `list` | 13 | 9 924 | 129 012 | 7.54 | 7.4 | +0.14 |
| `2d-poll` | 2 | 52 480 | 104 960 | 6.13 | 6.0 | +0.13 |
| `2d-irq` | 2 | 26 112 | 52 224 | 3.05 | 3.6 | -0.55 |
| `head` | 818 | 148 | 121 064 | 7.07 | 7.1 | -0.03 |

The rows' sum is the mix's own count, 1 711 320. Its data takes 145.9 KB of RAM, and with the stack's 8 KB 153.9 of
the 160.

## Sizes and rates that differ from the study's
| Kernel | The study's | Here | Why |
|---|---|---|---|
| `2d-poll` | a copy of 76 800 pixels each two seconds | 1 280 each frame, the same bytes a second | Renode's 192 KB of RAM |
| `2d-irq` | a copy of 13 056 pixels | 6 528, twice as often | the same |
| `2d-poll` | 6 528 pixels in two widgets' fills | one opaque, one translucent, half each | the study doesn't split them |
| `list` | 230 and 115 frames a second | the frames back to back, 200 cycles a word | a pause measures nothing |
| `message-irq`, `periph`, `head` | 4 000, 400 to 800, 20 to 33 a second | a tick of 8 000, 8 000, and 48 000 cycles | the same |

## What the gate gains
The eleven ELFs take about 5 s to link, once per key of the build's cache, and again in `test_dmabench.py`, which links
the gate's eleven to look at their vectors and their sleeps. No gate check runs one.
