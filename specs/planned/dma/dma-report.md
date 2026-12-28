# Report: the DMA patterns of open firmware

Status: first version 2026-12-19, revised after the human's decisions of 2026-12-25, and agreed by the human
(2026-12-25); the decisions are in [Open](#open). Feature 2 of [dma](README.md), design note
[dma-profile.md](dma-profile.md). It sets `dmabench`'s phases, each traced to the patterns below and in the form
firmware has, by interrupt or by poll.

Four readers read the 31 pinned suites of `corpus/suites.toml` in the subsystems where firmware programs a DMA, a
DMA-like engine (EasyDMA, a MAC's or a USB core's own DMA), or DMA2D, and wrote 56 patterns. This report merges them
into 22, decides which count, weighs them by votes, and groups them into eight phases of ten kernels. The revision
changes no vote but LVGL's, now the mean of its two builds; it splits each pattern's votes by how firmware waits.
Every weight is **[S]** or **[E]**; no run was made ([Weights that need runs](#weights-that-need-runs)).

## Sources and marks
- The readers' notes: [study/rtos.md](study/rtos.md) (IDs `R`), [study/hal.md](study/hal.md) (`H`),
  [study/stacks.md](study/stacks.md) (`P`), [study/large.md](study/large.md) (`L`, and `LB` for the libraries). Each ID
  there carries its citations, project, file and lines, with the commit in the note's table; this report cites by ID.
  Each note's section "Interrupt or polled, per voting program" has the handlers and what the core does meanwhile.
  The fact base is [facts/firmware.md](../../facts/firmware.md) ("facts", its register patterns A to K).
- Marks as in [the design note](dma-profile.md#weights): **[M]** measured, **[S]** from source, **[E]** an estimate
  with its derivation. A rate marked "example" is a sample's configured value, not a deployed one
  ([Risks](dma-profile.md#risks)).
- Kinds as in the connections study: rtos, hal, stack, lib, large.
- Absent from the cache: PX4's NuttX and ArduPilot's ChibiOS submodules are empty, so their stream drivers are read
  from the `nuttx` suite at its own pin or are **[E]** from the callers (large.md). The Cube display boards' BSPs are
  empty, so the LCD drivers behind DMA2D's examples are unread (hal.md). MCUXpresso's core, nrfx, and pico-sdk carry
  no examples, so their rates are **[E]**.

## Prior work
The rehosting papers pinned in `sources/manifest.toml`, each under the ID in backticks, pages the PDF's.
- P2IM (`usenix-sec20-feng-p2im`) finds DMA rare: 2 of 70 firmware use it (§2.4, p. 5), 1 of 10 real ones (§6, p. 16).
- Fuzzware (`usenix-sec22-scharnowski-fuzzware`) names DMA as used mainly where throughput is high (§2.3, p. 4).
- DICE (`arxiv-2007.01502-v3`) finds DMA symbols in 88 of 350 ELF files, 25.1 % (§IV, p. 5), and descriptors in RAM
  rare, "used only in some high-end SoCs, which resembles the desktop architectures" (§V-B, p. 7).
- GDMA (`usenix-sec25-scharnowski-gdma`) sorts DMA configuration into three forms in registers and three in RAM (§3.2,
  p. 5), and relies on firmware waiting for a transfer's end before it reads the receive buffer (§4.1, p. 6).
- The legacy DMA spike (`FAILED_APPROACHES.md`:771-783, its `spikes/dma.md` at `6a789924c`): page flags against a run
  end per step, a break-even of about 14 core accesses to a transfer's pages per step; a beat to a peripheral 2.0 k
  host instructions against 6.5 k with a run end; a write cost that grows with the active channels.

What carries over: none of the papers counts how often firmware touches a buffer while its transfer runs; GDMA
assumes it doesn't, and the patterns below agree for transfers between memories (one case aside, NimBLE's CCM), not
for rings ([The milestone's questions](#the-milestones-questions)). DICE's 25 % and the stacks' use of RAM
descriptors match what the readers found.

## Patterns
Each row says what firmware and the DMA do. "Projects" gives the kind in brackets. The columns of
[Weights](#weights) give each pattern's rates and costs; [Properties](#properties-that-distinguish-firmware) its
properties.

### Transfers between memories
| Pattern | IDs | Projects | What firmware and the DMA do |
|---|---|---|---|
| `mem-copy` | R1, H1, H15 | Zephyr (rtos); Cube, MSPM0, pico, MCUXpresso (hal) | firmware writes source, destination, and count and starts the block by software; the DMA copies it; firmware waits by the transfer-complete interrupt (Zephyr starts the next block in it), a RAM flag the interrupt sets, or a poll of the channel's idle or busy flag; it touches neither buffer until the end |
| `twod-fill` | LB1 | LVGL (lib) | DMA2D writes one color over a rectangle of the render buffer (register to memory), or blends a fixed color into it in place; the core spins on DMA2D's start bit |
| `twod-blend` | LB2, H13, R12 | LVGL (lib); Cube (hal); Embassy (rtos) | DMA2D reads an image and the render buffer, blends with alpha, converts the image's format to the buffer's, and writes the buffer; firmware polls the start bit (LVGL) or waits for the interrupt and a RAM flag (Cube) |
| `twod-copy` | LB3, H14 | LVGL (lib); Cube (hal) | DMA2D copies a rectangle into a frame buffer with a line offset, converting the format; LVGL's flush of its partial buffer into the LTDC's frame buffer, Cube's image into a 480-pixel-wide frame buffer; firmware polls `ISR.TCIF` through `HAL_DMA2D_PollForTransfer` (Cube) or waits on a RAM flag the interrupt sets (LVGL) |

### Transfers with a peripheral, started per operation
| Pattern | IDs | Projects | What firmware and the DMA do |
|---|---|---|---|
| `msg-block` | R2, R5, R6, R8, R10, H10, L4, L6, L7, L10, P4, P5, P10, P11 | Zephyr, Embassy (rtos); Cube, MCUXpresso, nrfx, pico, ESP, MSPM0 (hal); TinyUSB, FatFs (stack); PX4, ArduPilot, MicroPython (large) | per message, exchange, or block, firmware programs one channel per direction between a buffer and a peripheral's data register (UART, SPI, I2C, SAI, OCTOSPI, SDMMC, a USB endpoint), enables the peripheral's request, and blocks; the peripheral paces the beats; the end comes by the transfer-complete interrupt, often turned into a RAM flag or a semaphore; the buffer is a bounce copy on H7 boards and where alignment or reach fails (L4, P11, H16) |
| `radio-frame` | P7, P8, P9 | NimBLE (stack) | the radio's EasyDMA writes a received packet into a static buffer as bits arrive; at the address event's interrupt the core spins on the byte-count event and reads the header byte from the buffer while the rest still arrives; a second interrupt at the end takes the packet; with encryption the CCM's EasyDMA copies memory to memory, decrypting, reading the radio's buffer behind the radio while the radio writes it |

### Rings and streams
| Pattern | IDs | Projects | What firmware and the DMA do |
|---|---|---|---|
| `rx-ring` | R3, R4, H7, L5 | Zephyr, Embassy, NuttX (rtos); Cube, nrfx, MCUXpresso (hal); PX4, ArduPilot (large) | a UART's received bytes go into a circular buffer (or two buffers swapped at their end) that the channel wraps without stopping; at the half, full, and line-idle events, or a timer's poll, firmware reads the remaining count for the write position and reads the new bytes behind the channel |
| `stream-in` | R7, H5, H6, L8, L12 (receive) | Embassy (rtos); Cube, nrfx, ESP (hal); ArduPilot, MicroPython (large) | a converter, filter, or audio interface paced by its own clock or a timer fills a ring endlessly; firmware reads each finished half (or frame) behind the channel, or doesn't read it at all (Cube's ADC example) |
| `stream-out` | R7 (transmit), H4, H8, L12 | Embassy (rtos); Cube, ESP, MCUXpresso, nrfx (hal); MicroPython (large) | the channel plays a ring into an audio interface or a PWM endlessly; at each half the core writes the next samples into the half the channel just left, one write per unit ahead of the channel; MCUXpresso appends a descriptor per buffer instead (`desc-ring`) |
| `table-out` | H9, L11 | Cube, MSPM0, nrfx (hal); MicroPython (large) | a constant table goes to a DAC's data register one entry per timer trigger, forever; the core never touches it |
| `timer-burst` | L1, L3, R9 | PX4, ArduPilot (large); Embassy (rtos); nrfx's PWM sequences (hal) | per motor frame the core writes one compare value per bit and channel into a buffer and starts a channel to the timer's burst register; each timer update writes up to four compare registers through that one address, at the DShot bit rate, for 17-19 updates; then nothing until the next frame |

### Descriptors in RAM
| Pattern | IDs | Projects | What firmware and the DMA do |
|---|---|---|---|
| `mac-ring` | P1, P2 | lwIP (stack); NuttX's STM32H7 driver (rtos) | a MAC's DMA moves frames into and out of buffers that a ring of descriptors in RAM names; it writes each descriptor's status back and clears its owner bit; the core takes released descriptors, sets their owner bit, and writes the ring's tail pointer register to hand them back. NuttX's driver is the corpus's real ring (nuttx `arch/arm/src/stm32h7/stm32_ethernet.c:338-342`, 8 receive and 4 transmit descriptors; `hardware/stm32_ethernet.h:768-776`, 4 words each; `:814-817`, static and cache-line aligned; `:2015-2018`, the receive loop reads the owner bit in RAM; `:1774-1806`, a freed descriptor gets its owner bit and the tail pointer advances; `:1365`, `:1495`, the same on transmit); lwIP's `ethernetif` is a skeleton |
| `desc-ring` | P3, H4 | lwIP, NuttX's STM32H7 driver (stack, rtos); MCUXpresso, ESP (hal) | descriptors in RAM that the core writes while the channel runs: the MAC ring's re-armed entries beside those in use (NuttX `stm32_ethernet.c:1774-1806`); eDMA's next TCD linked into the running one, with a read of the channel's registers to see whether the engine took it already |
| `list-static` | H3, R11, L11 | Cube, MCUXpresso, ESP (hal); Zephyr, Embassy (rtos); MicroPython (large) | firmware builds list nodes in RAM before the start, often one node that links to itself to make a channel circular; no core write while the channel runs |

### Reported, without a vote of its own
| Pattern | IDs | Projects | Why |
|---|---|---|---|
| `reg-list` | H11, H12 | Cube's LPBAM, MCUXpresso, ESP (hal) | list nodes move a table of values into a peripheral's control registers between data blocks, with the core in Stop 2 in LPBAM; one kind, no steady rate |
| `timer-capture` | L2 | PX4, ArduPilot (large) | bidirectional DShot captures the reply's edges from a compare register into memory, started from the burst's complete interrupt; one kind, optional, 0.052 of PX4's vote with it on |
| `width-convert` | H2, R9, L11 | Cube, pico, MSPM0 (hal); Embassy (rtos); MicroPython (large) | padding, packing, and byte exchange; a property of transfers with a register endpoint, except Cube's `DMA_DataHandling` example, which runs once ([The milestone's questions](#the-milestones-questions)) |
| `bounce` | H16, L4, L10, P11 | nrfx, ESP (hal); PX4, ArduPilot (large); FatFs (stack) | the core copies a buffer into DMA-capable memory before the start or out after the end; outside the transfer, so a property of `msg-block` |
| `stream-share`, `clock-gate` | L9, L13 | ArduPilot, PX4, MicroPython (large) | a stream locked and reallocated per transfer, or the controller's clock gated after 64 ms idle: set-up costs of `msg-block` |
| `usb-setup`, `thread-radio` | P6, P12 | TinyUSB, OpenThread (stack) | enumeration only; no radio driver in OpenThread's tree |

## The milestone's questions
**Buffer accesses while a transfer runs.** Transfers between memories are touched while they run in one case: NimBLE's
CCM, which copies memory to memory. On receive the radio's EasyDMA writes its source while it runs, and the core's read
of the header byte goes to its output, `g_ble_phy_rx_buf`; in a connection only a trace call takes that byte, empty by
default, so the compiler may drop the read (P7, P8; nimble `nimble/controller/src/ble_ll.c:1108-1117`). On transmit,
with the header-mask workaround, the core spins on a RAM byte the CCM writes, then writes over it (P8; nimble
`nimble/drivers/nrf5x/src/ble_phy.c:1562-1572`; the workaround is off by default,
`nimble/drivers/nrf5x/syscfg.yml:68-75`, on in `apps/auracast/syscfg.yml:146`, for an ISO broadcaster). The CCM holds
.395 of NimBLE's vote, 2.8 % of the 14 (the mean of an encrypted and an unencrypted connection, stacks.md); no voted
steady state enables the workaround. Otherwise `mem-copy` and the three DMA2D
patterns wait on a register or a RAM flag the interrupt sets, and read or write the buffers only after the end (R1, H1,
LB1-LB3, H13, H14). The core touches running transfers in four more places, each with a peripheral on the other side:
- reads of the destination behind the channel: `rx-ring` one read per unit, after 2 register reads per call (Embassy
  about 650 calls/s) or 2 count reads per byte (NuttX's F4 driver) (R4, L5); `stream-in` one read per unit of each
  finished half (ESP's 256-byte frames, ArduPilot's ADC sums; Cube's example none) (H6, L8);
- a read of the destination's head while the rest arrives: `radio-frame`, 1-2 reads after a spin of a few to tens of
  event reads, per received packet, its value used while NimBLE advertises or scans (P7);
- writes of the source ahead of the channel: `stream-out`, one write per unit, 2 048 per half within 46 ms in Cube's
  audio example (H8, L12);
- descriptor writes while the channel runs: `desc-ring`, a descriptor's owner word and the tail pointer per freed
  descriptor in NuttX's MAC ring, about 10 words per buffer in eDMA's queue (P3, H4); the core polls a RAM word a
  master writes only in the MAC ring's owner bit and in NimBLE's CCM workaround (P3, P8).

**Transfers per second and their lengths.** Started per operation: UART blocks of 1-256 bytes at about 325 /s
(Embassy's test), SPI exchanges of 404 bytes at 400 /s (PX4) and 60 bytes at 4 000 /s (ArduPilot), SD blocks of
512 bytes at tens to hundreds per second, DShot frames of 68-76 beats at 400-800 /s per timer, BLE packets of 3-34
bytes at 40-66 /s, DMA2D operations of 4 096-19 584 pixels at about 30-120 /s while LVGL animates. Endless from
start-up: rings of 20-4 096 units wrapping 1-1 359 times per second. Start costs run from 4 register writes (pico)
through 13 (Embassy, NuttX's stream) to 56 accesses (Zephyr's GPDMA driver, 21 R + 35 W), plus a lock or a full
`HAL_DMA_Init` in ArduPilot and MicroPython (L9, L13).

**Endpoints.** Plain memory on both sides: `mem-copy`, the DMA2D patterns, and descriptor fetches. A data register on
one side: every other pattern (`USART_TDR`/`RDR`, `SPI_TXDR`/`RXDR`, `ADC_DR`, `SAI_xDR`, `DAC_DHR12R1`, the SDMMC's
FIFO, a radio). A timer's burst register (`TIMx_DMAR`), one address the timer forwards to up to four compare registers
(L1, R9); a single compare register (PX4's LEDs, L3). Control registers from a list (`reg-list`). No GPIO set or reset
register: no transfer read targets one. No firmware in the corpus crosses from memory into registers in one transfer;
MSPM0's table mode could, since each value goes to an address from the table, but its example writes four SRAM words
(hal.md, H11).

**Memory to memory against paced by a peripheral.** Paced by a peripheral: UART, SPI, I2C, SAI and I2S, ADC, DAC (by
a timer), SDMMC, OCTOSPI, a timer's update (DShot, LEDs), a radio, a MAC, a USB core. Memory to memory: `mem-copy` and
DMA2D, about a seventh of the votes ([Weights](#weights)).

**Channels at once.** Two per exchange (transmit and receive: R2 with R4, R5, L4, L7, H10); one per ring, running from
start-up for good. A flight controller runs about ten together: PX4 on fmu-v6x three UART receive rings, two streams
on each of four SPI buses, and two DShot timers (L1, L4, L5). Per channel: one input range and one output range;
descriptors only in `list-static` (one or two nodes), `mac-ring` and `desc-ring` (8 receive and 4 transmit in NuttX's
ring **[S]**).

**How completion is observed.** By an interrupt in 83 % of the votes, by a poll of a register in 13 %, and not at all
in 4 %; [Interrupt or polled](#interrupt-or-polled) has each program's form per pattern. The handler does one of four
things: it starts the next block (R1); it gives a semaphore, an event, or a waker to a thread (R2, R4-R6, H8's ESP,
L1, L4, L7, P1); it sets a RAM word `main` waits on (H8's Cube, H10's MSPM0, P10, LB3); or it takes the data itself
(H6's ESP, L5, L8, P7). The event is the DMA's own in most, and the peripheral's in some: the UART's idle line (R3,
R4, H7, L5, L7) or its transmission's end (R2 in Zephyr, H10 in MSPM0), the SDMMC's data end (P10), the radio's
address event (P7). In every ring the interrupt says only that something arrived, and a read of the remaining count
says how much (once per event or call, NuttX's F4 driver per byte); in the MAC ring the owner bits in RAM say it (P3).
The polled forms with a vote are pico's `BUSY` (H10), `HAL_DMA2D_PollForTransfer` on `ISR.TCIF` (H14), and LVGL on
DMA2D's start bit (LB1, LB2). `HAL_DMA_PollForTransfer` (H1), Embassy's `blocking_wait` (R2), nrfx's blocking modes,
and ESP's `spi_device_polling_end` (H10) are in the drivers, but no voted steady state calls them.

**Circular and linked-list use.** Circular in every ring, by the channel's circular bit or, on the U5's GPDMA, by one
list node that links to itself (R11, L11, H3). Linked lists of several nodes only in Cube's examples and LPBAM (H3,
H12), MCUXpresso's eDMA queue (H4), ESP's GDMA (H3), and MAC rings (P1-P3). Descriptors the core writes while the
channel runs only in `desc-ring` (P3, H4).

**Widths and byte exchange.** Widths differ only where one end is a register: 8- or 16-bit memory into a 32-bit
compare register (R9), bytes into a word DAC register (L11), two 16-bit results per 32-bit beat (MSPM0), the upper half
of a filter's word (Cube's audio), pico's byte swap on every word to the Wi-Fi chip's PIO (H2). Between memories only
Cube's `DMA_DataHandling` example converts, once at start-up (H2). So a plain copy serves every transfer between
memories that feature 7 can take; DMA2D's blend and conversions are not copies.

**Where DMA buffers lie.** Static in `.bss` or a constant table in flash in most drivers and examples, often aligned to
32 bytes or a cache line, or in a section of their own: Zephyr's `__nocache`, LPBAM's SRAM4, AXI SRAM on H7, PX4's
5 120-byte DMA pool (R1, H10, H12, L1, L10). On the heap: lwIP's pbufs, ESP's `MALLOC_CAP_DMA`, ArduPilot's DMA-safe
allocator, LittleFS's caches (P1, H6, L4). On the stack only where a caller's buffer may lie there: FatFs's aligned
caller buffer (P10) and PX4's IMU driver buffer, which NuttX bounces into a static one (L4). Hot data lies beside them
as `.bss` neighbors; the stack's page rarely does.

**DMA into memory that code later runs from.** Yes, through loaders, by an eager transfer: NuttX's ELF loader reads
an executable segment into the text allocation (nuttx `libs/libc/elf/elf_load.c:365-369`, through
`libs/libc/elf/elf_read.c:104`), and FAT reads whole sectors straight into that buffer
(`fs/fat/fs_fat32.c:1272-1274`), which the STM32H7 SDMMC's DMA fills (`msg-block`, L10); Zephyr's LLEXT file loader
reads a region into its allocation the same way (zephyr `subsys/llext/llext_mem.c:205`, `subsys/llext/fs_loader.c:38`).
Each has a register endpoint, the SDMMC's FIFO, so no lazy transfer writes code; an eager DMA write does reach memory
that code later runs from. None of the projects' DMA paths read for the patterns writes code otherwise (H16; Cube's
`.ramfunc` code is copied by the start-up code).

**DMA2D.** Only Cube and LVGL use it in the corpus (Embassy's driver has no U5 example, R12). LVGL hands DMA2D opaque
and translucent fills, image blends with format conversion, and its flush; per animated frame of a tenth of a 480 x
272 RGB565 screen about 19 584 pixels of fill, one 64 x 64 ARGB8888 blend, and a 13 056-pixel copy, at 30.3 frames/s,
waiting by a spin on the start bit (LB1-LB3). Cube's examples run a 240 x 130 RGB565 blend and a 320 x 240 ARGB8888
copy with an output offset of 160 pixels, each at most every 2 s, waiting on a RAM flag and on `ISR.TCIF` (H13, H14).
No Cube example runs a fill, a pixel format conversion of its own, or a CLUT load. The fact base names the poll as
`CR.START` (facts, A); that holds for LVGL, and the Cube HAL polls `ISR.TCIF` instead (H14).

## Which patterns count
The rule ([Weights](dma-profile.md#weights)): a pattern counts when it occurs in two projects of different kinds, or
when it holds a significant share of one program's vote. **Significant: a quarter of one program's vote**, as the
connections study decided, for its reason: below it, a pattern can't move the benchmark by the milestone's 2 %.
- Counted by kinds: `mem-copy`, `twod-blend`, `twod-copy`, `msg-block`, `rx-ring`, `stream-in`, `stream-out`,
  `table-out`, `timer-burst`, `mac-ring`, `desc-ring`, `list-static` (with no bytes of its own).
- Counted by share alone: `twod-fill` (LVGL .414), `radio-frame` (NimBLE 1.00).
- Not counted: the last table of [Patterns](#patterns).

## Properties that distinguish firmware
| Pattern | Endpoints | Lifetime | Core touches while running | Set-up per transfer |
|---|---|---|---|---|
| `mem-copy` | memory, memory | one block, sometimes chained from the interrupt | nothing | 13-56 accesses |
| DMA2D | memory, memory (fill: a register color) | one operation | nothing; polls a register or a RAM flag | 6-15 writes |
| `msg-block` | memory, data register | one block per message | nothing; bounce copies outside | 13-56 accesses, a lock in ArduPilot |
| `radio-frame` | memory, radio | one packet | the head, mid-transfer | 4-8 writes |
| `rx-ring`, `stream-in` | data register, memory | endless from start-up | reads behind, one per unit | once |
| `stream-out` | memory, data register | endless | writes ahead, one per unit | once |
| `table-out` | memory, DAC register | endless | nothing | once |
| `timer-burst` | memory, timer burst register | one frame of 68-76 beats | nothing | 25-30 accesses and the buffer |
| `mac-ring`, `desc-ring` | memory, MAC FIFO; descriptors in RAM | endless ring of descriptors | descriptors beside those in use | per frame, 3-4 words |

Across patterns, about six sevenths of the votes move between memory and a peripheral. Where the core touches a running
transfer, a protocol keeps it off the units the channel is about to move: behind the count, ahead in the half left,
after the progress event. Rates run from 16 B/s (MSPM0's console) to 2 MB/s (MSPM0's DAC), with bursts of 2.4 M beats/s
inside a DShot frame at a duty of 1-3 %; a start costs 4 to 56 register accesses, and in some programs a lock, a
reallocation, or a clock enable.

So `dmabench` covers: blocks between memories chained in their interrupt; messages reprogrammed per transfer on two
channels at once, waited for asleep, on a RAM flag, and by a register poll; rings read behind and written ahead at the
half, full, and idle events; bursts into a register window at a high rate with gaps; endless tables into a register;
descriptor rings taken by their owner bits after an interrupt and re-armed while running; a packet's head read inside
the interrupt while the rest arrives; DMA2D's fill, blend with conversion, and 2D copy.

## Weights
Each program has one vote, split among its patterns by their share of the program's DMA bytes per second (the notes'
steady states, all **[E]**). 14 programs vote. Those without DMA in their main use have none: FreeRTOS, ThreadX (no
driver), NuttX (no GPDMA driver for the U5, no DMA in `nsh`), TinyUSB (the U585's `OTG_FS` driver uses no DMA in the
default build), OpenThread (no radio driver in the tree), Mbed TLS, coreMQTT, nanopb, LittleFS, MicroPython at rest,
ZMK typing, MCUboot, TF-M, CMSIS-DSP, CMSIS-NN, TFLite Micro (rtos.md, stacks.md, large.md). A HAL's vote is the mean
of its examples, as the connections study's (hal.md); Cube's three are one per kind of pacing, peripheral to memory,
memory to peripheral, and memory to memory (hal.md, "Each program's steady state"), a choice for the human
([Open](#open)).

A pattern with no transfer of its own takes the bytes its channel moves for it, its descriptors' fetches and
write-backs. `desc-ring`'s are counted apart, since the core writes those descriptors while the channel runs and
`list` exercises that. `list-static`'s nodes, fetched once per lap (24 bytes per 256-byte lap in Embassy, R11), the
readers counted inside their channels' shares (rtos.md, R4 "with R11"), and they stay with their channel's phase,
`ring-in`, since the core writes them only before the start; so its column is 0.

| Program (kind) | Shares | Derivation |
|---|---|---|
| Zephyr (rtos) | `mem-copy` .732, `msg-block` .266, `rx-ring` .002 | bytes per run of the U585 driver tests (rtos.md) |
| Embassy (rtos) | `msg-block` .503, `rx-ring` .497 | the U585 tests; the ring test sends and receives 100 000 bytes |
| Cube (hal) | `stream-in` .333, `stream-out` .333, `twod-copy` .333 | the mean of `ADC_DMA_Transfer`, `SAI_AudioPlay`, `DSI_VideoMode_SingleBuffer`, one per kind of pacing |
| MCUXpresso (hal) | `stream-out` .96, `desc-ring` .03, `msg-block` .01 | **[E]** SAI at 48 kHz by the TCD queue, 32 bytes of TCD per 1 024-byte buffer; an LPUART log |
| nrfx (hal) | `stream-in` .94, `rx-ring` .06 | **[E]** SAADC at 8 kHz, UARTE typed input |
| pico (hal) | `msg-block` 1.00 | **[E]** the Wi-Fi chip's PIO bus at 1 Mbit/s |
| ESP (hal) | `stream-in` .75, `stream-out` .25 | the mean of `continuous_read` and `i2s_std` |
| MSPM0 (hal) | `table-out` .50, `msg-block` .50 | the mean of `dac12_dma_sampletimegen` and the console example |
| lwIP (stack) | `mac-ring` .93, `desc-ring` .07 | 1 Mbit/s received; the descriptor bytes as P3's |
| NimBLE (stack) | `radio-frame` 1.00 | one connection, the mean of encrypted (CCM .79) and not; the CCM .395 |
| FatFs (stack) | `msg-block` 1.00 | a logger at 100 sectors/s, aligned or bounced |
| PX4 (large) | `msg-block` .767, `timer-burst` .233 | fmu-v6x: one IMU at 400 Hz, DShot600, PX4IO, telemetry |
| ArduPilot (large) | `msg-block` .425, `timer-burst` .420, `stream-in` .150, `rx-ring` .005 | an H7 copter: IMU at 2 kHz, DShot600 at 800 frames/s, ADC, GPS |
| LVGL (lib) | `twod-copy` .500, `twod-fill` .414, `twod-blend` .086 | animating a tenth of a 480 x 272 screen at 30.3 frames/s, the mean of two builds that exclude each other: with the DMA2D draw unit fills .827 and blends .173, with the DMA2D flush copies 1.000 (LB3; `lv_st_ltdc.c:18-21`) |

Per pattern, its columns: transfers per second; units per transfer and bytes per unit; core accesses to the buffers
while it runs, per transfer and per unit; the register accesses and instructions to start and finish.

| Pattern | Votes | Transfers /s | Units x bytes | Core accesses while running | Start and finish |
|---|---:|---|---|---|---|
| `msg-block` | 4.471 | **[S]** 400 (PX4 IMU), 4 000 (ArduPilot IMU); **[E]** 325 (Embassy UART), 600 (PX4IO), 100 (SD) | **[S]** 1-404 x 1 B; 512-byte sectors x 4 B | **[S]** 0 per transfer and per unit | **[S]** 13-33 (HALs), 56 (Zephyr), 13 (Embassy), 4 (pico); **[E]** 80-1 400 instructions |
| `stream-in` | 2.173 | **[S]** endless; 312.5 frames (ESP); **[E]** 1 359 wraps (Cube ADC) | **[S]** 32 x 4 B (Cube), 256 x 1 B frames (ESP) | **[S]** 0 (Cube); 1 read per unit behind (ESP, ArduPilot) | **[S]** once, about 8 R + 9 W |
| `stream-out` | 1.543 | **[S]** endless; 10.8 wraps (Cube SAI), 66.7 descriptors (ESP); **[E]** 187.5 TCDs (MCUX) | **[S]** 4 096 x 2 B (Cube); **[E]** 256 x 4 B (MCUX) | **[S]** 1 write per unit ahead (Cube); a tenth of the units (ESP) | **[S]** once; the SAI start polls the FIFO level |
| `radio-frame` | 1.000 | **[S]** 40-66 | **[S]** 3-34 x 1 B | **[S]** 1-2 reads of the head per packet, after a spin on the event | **[E]** 4-8 writes, 300-1 200 instructions |
| `mac-ring` | 0.930 | **[E]** 230 received, 115 sent | **[E]** 590 B and 54 B frames, 4-byte units | **[S]** 0 to the frame; descriptors as `desc-ring` | **[S]** per frame the owner word and the tail pointer (NuttX) |
| `twod-copy` | 0.833 | **[E]** 30.3 (LVGL flush); **[S]** 0.5 (Cube) | **[E]** 13 056 x 2 B; **[S]** 76 800 x 4 B | **[S]** 0; a poll of `ISR.TCIF`, **[E]** 6 000-15 000 passes | **[S]** 2 R + 4 W and 3 R + 1 W (Cube), 7 W (LVGL) |
| `mem-copy` | 0.732 | **[E]** 16 (Zephyr's loop test); **[S]** once (Cube, MSPM0) | **[S]** 8 192 x 1 B; 32 x 4 B | **[S]** 0 | **[S]** 21 R + 35 W and 3 R + 1 W (Zephyr); 3 R + 6 W and 11 R + 1 W (Cube); **[E]** 60-600 instructions |
| `timer-burst` | 0.653 | **[S]** 400 (PX4), 800 (ArduPilot) per timer | **[S]** 68 x 4 B, 76 x 4 B | **[S]** 0 | **[E]** 25-30 accesses, 64-76 buffer stores, 300-700 instructions |
| `rx-ring` | 0.564 | **[S]** endless; **[E]** 163 wraps (Embassy) | **[S]** 256, 32, 20 x 1 B | **[S]** 1 read per unit behind; **[E]** 2 register reads per call, 650 calls/s | **[S]** once, 2 R + 8 W and a 6-word node |
| `table-out` | 0.500 | **[S]** endless; 250 wraps (Cube), 15 625 (MSPM0) | **[S]** 128 x 4 B, 64 x 2 B | **[S]** 0 | **[S]** once |
| `twod-fill` | 0.414 | **[E]** 91 | **[E]** 19 584 px per frame x 2 B | **[S]** 0; a spin on the start bit, **[E]** 1 200 reads per fill (facts, A) | **[S]** 14 W and a DSB |
| `desc-ring` | 0.100 | no transfer of its own; **[E]** 345 descriptors (MAC), 187.5 TCDs | **[S]** 16 B per MAC descriptor (NuttX), 32 B per TCD | **[S]** about 10 RAM writes and 2-4 register reads per TCD; the owner word per MAC descriptor | in its channel's |
| `twod-blend` | 0.086 | **[E]** 30.3 (LVGL); **[S]** 0.5 (Cube) | **[E]** 4 096 px, in 4 + 2 B, out 2 B | **[S]** 0; **[E]** 6 000 polls (facts, A) or 30 000-80 000 RAM-flag reads (Cube) | **[S]** 3 R + 6 W and 3 R + 2 W (Cube) |
| `list-static` | 0 | no transfer of its own | **[S]** 1-2 words (Zephyr), 6 (Embassy), 8 (Cube) per node | **[S]** 0 | **[S]** 2-8 RAM writes and 3 R + 3 W |
| **Sum** | **14.000** | | | | |

### Interrupt or polled
The votes above, split by how the voting program learns of progress or completion: **interrupt**, where a handler tells
it, also where the handler or the woken code then reads a register or a RAM word; **polled**, where the core reads a
register until it changes and no interrupt is on; **neither**, where nothing asks. All **[S]**, each cited in its note's
section "Interrupt or polled, per voting program", but three kinds that are
**[E]**: MCUXpresso's and nrfx's, whose configurations the notes assume; ArduPilot's SPI, whose ChibiOS driver isn't in
the tree; and what PX4's own NuttX does, read in the `nuttx` suite.

| Pattern | Interrupt | Polled | Neither |
|---|---|---|---|
| `msg-block` 4.471 | 3.471: FatFs 1.000 (P10, P11), PX4 .767 (L4, L6, L7), Embassy .503 (R2, R5, R6), MSPM0 .500 (H10), ArduPilot .425 (L4, L6), Zephyr .266 (R2, R5, R6), MCUXpresso .010 (H10) | 1.000: pico (H10) | |
| `stream-in` 2.173 | all: nrfx .940, ESP .750, Cube .333 (H6), ArduPilot .150 (L8) | | |
| `stream-out` 1.543 | all: MCUXpresso .960 (H4, H8), Cube .333, ESP .250 (H8) | | |
| `radio-frame` 1.000 | all: NimBLE, with a register poll inside the handler (P7, P8) | | |
| `mac-ring` 0.930 | all: lwIP, through NuttX's driver (P1, P2) | | |
| `twod-copy` 0.833 | .500: LVGL's flush (LB3) | .333: Cube (H14) | |
| `mem-copy` 0.732 | all: Zephyr (R1) | | |
| `timer-burst` 0.653 | all: ArduPilot .420, whose output thread waits for it; PX4 .233, where NuttX takes it and nothing waits (L1) | | |
| `rx-ring` 0.564 | all: Embassy .497 (R3, R4), nrfx .060 (H7), ArduPilot .005 (L5), Zephyr .002 (R3) | | |
| `table-out` 0.500 | | | all: MSPM0 (H9) |
| `twod-fill` 0.414 | | all: LVGL (LB1) | |
| `desc-ring` 0.100 | all: lwIP .070 (P3), MCUXpresso .030 (H4) | | |
| `twod-blend` 0.086 | | all: LVGL (LB2) | |
| **Sum 14.000** | **11.666** (83 %) | **1.833** (13 %) | **0.500** (4 %) |

What the core does until the interrupt, over its 11.666 votes:

| The core | Votes | Programs |
|---|---:|---|
| sleeps: `WFI` in the idle thread (Zephyr, ESP), `WFE` in the executor's loop (Embassy) or on the flag itself (MSPM0) | 3.500 | Zephyr 1.000, Embassy 1.000, ESP 1.000, MSPM0 .500 |
| switches to an idle loop that doesn't sleep: the `nuttx` suite's STM32H7 port has its `WFI` compiled out **[S]**; nothing in ArduPilot's tree turns ChibiOS's on **[E]**; PX4 builds a NuttX of its own, not in the cache, and a comment in its tree says of an STM32H743 board that "NuttX up_idle() executes WFI" (`boards/corvon/743v2/src/init.c:117`), so it may sleep **[E]** | 3.000 | lwIP on NuttX 1.000, ArduPilot 1.000, PX4 1.000 |
| what the application or its operating system does, not in the tree | 3.000 | MCUXpresso 1.000, nrfx 1.000, NimBLE 1.000 |
| spins on a RAM word that the handler sets | 1.833 | FatFs 1.000, LVGL .500, Cube .333 (H8) |
| runs an empty loop | 0.333 | Cube (H6) |

## Benchmarks and phases
One benchmark, `dmabench`, built as `sigbench` is: one ELF per kernel, `dmabench-<kernel>`, and a mix `dmabench` in the
proportions below, over all 14 votes. A phase groups patterns; each of its kernels has one of firmware's forms.

**A phase has a kernel per form where that form holds a quarter of one program's vote in the phase,** 0.25 votes, the
threshold of [Which patterns count](#which-patterns-count) and for its reason: it's 1.8 % of the mix, below which a
form can't move the benchmark by the milestone's 2 %. A pattern with neither form runs beside its phase's others and
takes no interrupt. So pico's polled messages have a kernel, 22.4 % of `message` but at 7.1 % of the mix more than all
of `copy`. `message` and `2d` have two kernels, every other phase one.

| Phase | Kernel | Patterns (votes) | Share of the phase | Proportion **[E]** |
|---|---|---|---:|---:|
| `copy` | `copy` | `mem-copy` 0.732 | 100 % | 0.732 / 14 = 5.2 % |
| `message` | `message-irq` | `msg-block` 3.471 | 77.6 % | 3.471 / 14 = 24.8 % |
| | `message-poll` | `msg-block` 1.000 | 22.4 % | 1.000 / 14 = 7.1 % |
| `ring-in` | `ring-in` | `stream-in` 2.173, `rx-ring` 0.564 | 100 % | 2.737 / 14 = 19.6 % |
| `ring-out` | `ring-out` | `stream-out` 1.543 | 100 % | 1.543 / 14 = 11.0 % |
| `periph` | `periph` | `timer-burst` 0.653 by interrupt, `table-out` 0.500 with neither | 56.6 %, 43.4 % | 1.153 / 14 = 8.2 % |
| `list` | `list` | `mac-ring` 0.930, `desc-ring` 0.100, `list-static` 0 | 100 % | 1.030 / 14 = 7.4 % |
| `2d` | `2d-poll` | `twod-fill` 0.414, `twod-copy` 0.333, `twod-blend` 0.086 | 62.5 % | 0.833 / 14 = 6.0 % |
| | `2d-irq` | `twod-copy` 0.500 | 37.5 % | 0.500 / 14 = 3.6 % |
| `head` | `head` | `radio-frame` 1.000 | 100 % | 1.000 / 14 = 7.1 % |

The rounded column sums to 100.0 %; the votes sum to 13.999, Cube's three thirds rounded. Each kernel runs its
transfers at the rates the study found, so that sim's cost per beat, per transfer, and per interrupt shows in the
window:

| Kernel | The rates it runs |
|---|---|
| `copy` | four blocks of 2 048 words, each started in the interrupt of the one before, then one of 32 words |
| `message-irq` | transmit blocks of 1-256 bytes (mean 128) at about 325 /s; exchanges of 404 bytes at 400 /s and of 60 bytes at 4 000 /s on two channels at once; 512-byte blocks at 100 /s |
| `message-poll` | exchanges on two channels, back to back, of up to a network packet, 1 500 bytes **[E]** (H10) |
| `ring-in` | a 256-byte ring that takes blocks of 1-256 bytes with a pause after each, at about 41 800 B/s and 650 events/s; after it a 32-word ring at 43 500 words/s, read per half |
| `ring-out` | a 4 096-unit ring at 44 100 units/s; after it a 512-unit ring at 48 000 units/s, whose halves are MCUXpresso's 1 024-byte buffers (H4) |
| `periph` | frames of 17 and 19 requests, each a burst of 4 beats to one burst register that forwards them to four registers, at 600 000 requests/s within a frame, 400 and 800 frames/s; an endless 128-word table at 32 000 words/s and a 64-unit table at 1 000 000 units/s |
| `list` | a ring of 8 descriptors, frames of 590 and 54 bytes at 230 and 115 /s |
| `2d-poll` | per frame at 30.3 frames/s: fills of 13 056 and 6 528 RGB565 pixels, a blend of a 64 x 64 ARGB8888 image into RGB565 with line offsets; a copy of 76 800 ARGB8888 pixels with a line offset at 0.5 /s |
| `2d-irq` | a 13 056-pixel copy with conversion and a line offset at 30.3 /s, the next area drawn by the core meanwhile |
| `head` | packets of 3-34 units at 125 000 units/s, the radio's 1 Mbit/s, 20-33 received per second |

Where firmware's own timer starts a transfer (an exchange, a frame, a packet), the kernel sleeps until `SysTick`'s tick,
as `irqbench-systick-wfi` does; feature 3's note sets the ticks and may shorten the pauses between transfers.

[dmabench-competitors.md](dmabench-competitors.md#the-kernels) says of each kernel what it does, firmware's form with
its citation, what firmware observes, what it prints and checks, and why that doesn't depend on where an interrupt
lands.

What none keeps: `reg-list`, which runs in Stop 2 and ends in LPBAM's wake (H12), and `timer-capture`, started from the
burst's complete interrupt (L2), an option of PX4's worth 0.052 of its vote; both are [reported](#patterns) without a
vote. Correctness tests, not phases: a buffer on the stack's page, a read of a 2D output in mid-operation, a DMA write
into code, and NimBLE's CCM ([Open](#open)).

## Verdicts on the drafts
**The `dma` image** ([bench-board.md](../bench-board.md#the-bench-firmware)):
- **H mem: kept in its form,** the `DONE` interrupt and `WFI`, as `copy` (R1): the next block starts in the interrupt,
  and the blocks are 2 048 and 32 words, not 1 024 (R1, H1).
- **H periph: changed** to `periph`: per frame a burst of 4 beats per request into a register window (L1), and an
  endless table at up to 1 M units/s (H9); the burst with its complete interrupt, the table with none.
- **H ring: changed** to `ring-in`: `COUNT` read after the half, full, and idle interrupts, not in a loop, with the
  stream rates beside the UART's (R4, H6, H7).
- **F: changed** to `message`: lengths from the sources (1-512 bytes, not 16), two channels at once (R5, L4,
  H10), and a kernel per form.
- **F list: changed** to `list`: the core re-arms consumed descriptors while the channel runs, reads the owner
  bits after an interrupt instead of polling them, and paces by `BenchFifo` (P1, P3).
- **L: dropped** from `dmabench`: `BenchRam` writes its own RAM window, a message RAM, not a DMA; the concept places
  such models among the later users of watches ([Watches](concept.md#watches)).

**`BenchDma`'s and `BenchFifo`'s registers** change for the interrupts: in `BenchDma` a line per channel and one of the
2D unit's own, an enable per flag, and the flag `MARK`; in `BenchFifo` an idle flag with a line of its own; and as before
for eight channels, the owner bit, the burst register, and a sink's request
([the verdicts](dmabench-competitors.md#benchdmas-registers)).

**The milestone file's feature 3:**
- **2D fill of a 240 x 320 RGB565 frame buffer: changed** to fills of a partial render buffer (13 056 and 6 528
  pixels); a whole-screen fill happens only at a screen change (LB1).
- **2D blend of a 64 x 64 ARGB8888 sprite with line offsets while the CPU polls the busy bit: kept** in `2d-poll`
  (LB2).
- **A CPU read of the frame buffer in the middle of a blend: dropped** as a phase, a correctness test (the human,
  2026-12-19): no firmware touches a DMA2D buffer while it runs (LB1-LB3, H13, H14, R12).
- **A CPU poll on a transfer's output: changed.** No program with a vote spins on a word its DMA writes. `list` reads
  the owner bits after an interrupt, the last one while it's still the DMA's (P3), and `head` polls `COUNT` in its
  handler, then reads the output once while the transfer runs (P7). The spin itself is only NimBLE's CCM workaround,
  in the correctness test (P8).
- **A CPU write to its source ahead of the channel: kept** as `ring-out` (H8, L12).
- **Hot data and the stack beside a DMA buffer: changed**: hot `.bss` data beside every phase's buffers, as firmware
  places them; a buffer on the stack's page has no pattern with a vote, so a correctness test (the human, 2026-12-19).
- **A DMA into code in RAM: dropped** as a phase, a correctness test: loaders do it by an eager transfer, with no
  rate a phase could weigh (NuttX's ELF loader, Zephyr's LLEXT;
  [The milestone's questions](#the-milestones-questions)).
- **Two channels interleaved: kept** in both `message` kernels (transmit and receive at once).

## For feature 3
The interrupt kernels need two things that the competitors' bench device lacks: an output into the interrupt controller,
and a timer at the model's next event, since the device acts only inside an access today.
[dmabench-competitors.md](dmabench-competitors.md#on-the-competitors) has both per kernel, and what changes on QEMU, on
Renode, and in the tools.

## The milestone's uses of the phases
| Item | Phases |
|---|---|
| the eager path (feature 5) | both `message` kernels, `ring-in`, `ring-out`, `periph`, `head`, `list`'s data: every transfer with a register endpoint; and every kernel with lazy transfers off |
| the spike's flush per watch against a check in the context (feature 6) | `copy` (a watch per block), both `2d` kernels (per operation, about 120 /s), `list`'s next descriptor |
| the break-even (feature 7) | **none**: the kernels whose core touches a running transfer (`ring-in`, `ring-out`, `list`, `head`) have a register endpoint, so the concept makes them eager. The human dropped the break-even switch (2026-12-19) |
| the `Model` transform (feature 7) | `2d-poll` (fill, blend with alpha, format conversion), `2d-irq` (format conversion) |
| an interrupt line from a model into the core, the bench machine's first (feature 5) | every kernel but `message-poll` and `2d-poll`; no benchmark of `main` takes an interrupt from a line (`specs/architecture/interrupts.md` at `de57d1f19`, "Limits") |
| the run's end at each change of a line, its rise and its fall in the handler (features 5 and 7) | the same eight, most often `copy` and `message-irq` ([What bears on the concept](#what-bears-on-the-concept)) |
| waking from sleep while a transfer runs | `periph` (the tables run on), `ring-in` (the ring runs on), `message-irq` (the second channel of an exchange), by `WFI` and by `WFE` |
| a transfer touched inside a handler while it runs | `head`, `ring-in` |
| NimBLE's CCM (feature 7) | **none**, a correctness test: a transfer between memories whose source another master writes and whose output the core reads, polls, and writes while it runs (P8) |
| a fetch from a watched output | **none**: no lazy transfer writes code |
| a master's write reaching the core's code tracking (features 4 and 5) | **none** of `dmabench`'s kernels, a correctness test: loaders' eager DMA writes code (NuttX's ELF loader through FAT and the SDMMC, Zephyr's LLEXT) |
| the benchmarks without DMA against which feature 6's target is set | **none** of `dmabench`'s: they are `./x bench`'s others (`membench`, `sigbench`, `irqbench`, the compute benchmarks) |

The items with "none" went to the human, who decided them ([Open](#open)).

## Weights that need runs
None was made, and the marks stay **[S]** and **[E]**: QEMU's mps2 machines map PL081 controllers that no driver read
programs, so a run could count only start and finish costs, which the sources bound **[S]** already
([How](dma-profile.md#how)). Ordered by how far a proportion moves:

| # | Weight | Moves | On mps2 |
|---|---|---|---|
| 1 | which examples stand for Cube and ESP | `ring-in`, `ring-out`, `2d-poll` by up to 2 points each | no: the boards' peripherals |
| 2 | PX4's and ArduPilot's SD logging rate (L10), left out | `message-irq` up by up to 3 points | no |
| 3 | LVGL's widget mix per frame (LB1, LB2), and how often each of its two builds is used (LB3) | within `2d`: the mix between fills and blends, and `2d-irq` between 0 and 7.1 % of the benchmark | no: DMA2D |
| 4 | DMA2D's poll counts per operation (H13, H14) | none: the busy bit is polled until done | no: DMA2D |
| 5 | ArduPilot's ADC clock on H7 (L8) | `ring-in` by under a point | no |
| 6 | the handlers' instructions (the notes' estimates) | none: the kernels' handlers are their own | no |

## Open
Decided by the human, 2026-12-19:
1. **Eager first.** The eager path is the milestone's main speed target; lazy transfers stay for copies and DMA2D's
   operations, with no break-even switch. Why: lazy candidates carry 14.8 % of the votes, and none but NimBLE's CCM
   is touched while it runs.
2. **Worst cases no firmware has are correctness tests, not phases:** a buffer on the stack's page, a CPU read of a
   2D output in mid-operation, and a DMA write into code (loaders do it eagerly, with no rate to weigh).
3. **`BenchDma` gets eight channels.** Why: a flight controller runs about ten at once.
4. **The fact base's three corrections are applied** in [facts/firmware.md](../../facts/firmware.md), each with its
   citation: Cube's DMA2D wait polls `ISR.TCIF`, LVGL's `CR.START`; Zephyr's ADC figure counts a sequence; a ring's
   count is read per event or read call, per byte only in NuttX's F4 driver.

Decided by the human, 2026-12-25, now that sim takes interrupts from a model's line:
5. **NimBLE's CCM is a correctness test** of feature 7, not a phase. It covers its three touches (P7, P8): the radio's
   writes to its source, the core's read of its output's head, and the workaround's spin and write.
6. **The phases take firmware's form,** the interrupt with its handler, flag or semaphore, and sleep, or the poll;
   `radio-frame` is a phase again, `head`; the proportions are over all 14 votes; and nothing of the study goes to the
   backlog's `A-irqbench-kernels`.
7. **`BenchDma` gets an interrupt line per channel,** into the core.
8. **A form gets a kernel of its own** when it holds a quarter of one program's vote, the threshold of a pattern
   ([Benchmarks and phases](#benchmarks-and-phases)).
9. **LVGL's vote is the mean of its two builds,** the DMA2D draw unit and the DMA2D flush, which exclude each other
   (LB3; `lv_st_ltdc.c:18-21`). `2d` keeps its 1.333 votes.
10. **The 2D unit gets an interrupt line of its own,** the ninth, as DMA2D has one.
11. **The idle event lives in `BenchFifo`,** with an interrupt line of its own, the tenth, as a UART's idle interrupt is
    the UART's (R3, R4, H7, L5, L7).
12. **A spike on Renode runs before feature 3's design note:** its time across a `WFI`, its timer's exactness, and the
    cost of one instruction per block ([the competitors](dmabench-competitors.md#on-the-competitors)).

Agreed by the human as proposed, 2026-12-25:
13. **Cube's mean:** `ADC_DMA_Transfer`, `SAI_AudioPlay`, and `DSI_VideoMode_SingleBuffer`, one per kind of pacing
    (hal.md); with the DAC or UART example in place of one, `ring-in`, `ring-out`, `periph`, or `2d-poll` move by up
    to 2 points ([Weights that need runs](#weights-that-need-runs), 1).
14. **The benchmarks without DMA** for feature 6's target: `./x bench`'s others, not a phase of `dmabench`.
15. **VESC: not proposed.** PX4's and ArduPilot's DShot show the timer-paced pattern into timer registers at 2.4 M
    beats/s within each frame, above VESC's 375 k transfers/s; averaged they reach 27 200 and 60 800 beats/s per timer
    at their defaults, and ArduPilot 311 000 at its highest rate (L1). The steady high rate appears in MSPM0's DAC table
    at 1 M units/s (H9). ODrive isn't proposed either.
16. **The `L` draft** leaves the `dma` image; it stays in [bench-board.md](../bench-board.md) for a later milestone.

## What bears on the concept
For features 4 to 7; none of it changes a phase.
- **About a seventh of the votes is plain on both sides.** `mem-copy` and DMA2D, 2.065 of 14 votes (14.8 %), are the
  transfers the concept can make lazy ([Lazy or eager](concept.md#lazy-or-eager)); NimBLE's CCM, 0.395 more,
  encrypts rather than copies. The rest has a data register on one side and is eager by the concept's rule. The
  eager path carries most of firmware's DMA.
- **One lazy candidate is touched while it runs:** NimBLE's CCM reads a buffer the radio's EasyDMA writes, the core
  reads the head of its output, and with the header-mask workaround the core spins on a byte of its output and
  overwrites it (P7, P8). Every other core access to a running transfer's buffer has a peripheral on the other side: a
  ring, a descriptor, or a packet's head; legacy's worst case, a ring on the stack's page, had a FIFO source.
- **Eager DMA writes code:** NuttX's ELF loader and Zephyr's LLEXT read code through a file system whose SDMMC DMA
  writes it ([The milestone's questions](#the-milestones-questions)); a master's write must reach the core's code
  tracking ([The bus leaves the core](concept.md#the-bus-leaves-the-core)), and no lazy transfer writes code.
- **Eager rates:** MSPM0's DAC table at 1 M units/s steady, DShot's bursts at 2.4 M beats/s for 28-32 us at 400-800
  frames/s, Cube's ADC ring at 43 500 units/s (H9, L1, H6). An eager unit at these rates is the cost
  ([Limits](concept.md#limits)).
- **Channels reprogrammed per transfer at up to 4 000 /s** (ArduPilot's IMU, L4; Embassy's UART 325 /s): with a watch
  set and released per transfer, a flush per transfer is paid at these rates, if such channels were lazy; as eager
  channels they pay only their start.
- **A register window forwarding to a range:** the timer's burst register takes 4 beats per request into CCR1-CCR4
  through one address (L1); a target model sees each beat as a write to the burst register.
- **Writes into descriptors while running**: eDMA links the next TCD into the one running and reads the channel's
  registers to resolve the race (H4); a MAC ring re-arms descriptors beside those in use and writes the tail pointer
  per descriptor (NuttX `stm32_ethernet.c:1774-1806`).
- **About ten channels at once** in a flight controller (L1, L4, L5): legacy's write cost grew with the active channels
  (`FAILED_APPROACHES.md`, "Model-wide expiry of a DMA's words").
- **Widths differ only at registers**, so `Copy` serves every lazy candidate but DMA2D, whose blends and conversions
  need `Model` ([Transforms](concept.md#transforms)).

What the interrupts add, at the kernels' rates. On `main` a line's change to the end of its entry takes about 3 090
host instructions, and a run's end with the next run's start about 800
([performance](../../architecture/interrupts.md#performance)). A handler clears its flag, which lowers the line and
ends a second run, so an interrupt costs about 3 900 **[E]**, their sum, before the handler's own work. Beside it
stands legacy's 2.0 k per beat to a peripheral (`FAILED_APPROACHES.md`, "One mechanism for DMA page visibility"), the
only measured figure for an eager unit:

| Kernel | Interrupts per guest second **[E]** | Host instructions for them | Eager units per guest second | At 2.0 k each |
|---|---:|---:|---:|---:|
| `copy` | up to 18 000 | 70 M | none | |
| `message-irq` | 9 200 | 36 M | 858 000 | 1 720 M |
| `ring-in`, the byte ring | 650 | 2.5 M | 83 600 | 167 M |
| `ring-in`, the word ring | 2 700 | 11 M | 43 500 | 87 M |
| `periph` | 1 200 | 5 M | 1 120 000 | 2 240 M |
| `list` | 345, and up to 345 empty entries | up to 2.7 M | 35 500 | 71 M |
| `ring-out`, 4 096 units | 22 | 0.1 M | 88 200 | 176 M |
| `ring-out`, 512 units | 188 | 0.7 M | 96 000 | 192 M |
| `head` | 40-66 | 0.3 M | up to 1 100 | 2 M |
| `2d-irq` | 30 | 0.1 M | none | |

The counts are the [rates](#benchmarks-and-phases) times the events per transfer: two per exchange, per lap, and per
packet, one per idle pause, and one elsewhere; `copy`'s is a block of 2 048 beats of 4 cycles at 160 MHz and its
handler of 400-750 instructions (R1); 512-byte blocks and `list`'s frames count units of 4 bytes. The two rings of a
kernel run one after the other, so each has its row, with the units of its second channel; the other kernels' parts
are added as if they ran at once. `list`'s empty entries come without a change of the line, so 3 900 bounds them.
- **Feature 5:** the units, not the interrupts, set the eager kernels' cost, by a factor of 8 (`head`) to about 2 000
  (`ring-out`'s long ring) at legacy's figure; a unit at 100 host instructions would bring `message-irq`'s interrupts
  to about 40 % of its units' cost.
- **Feature 7:** in `copy` the interrupt per block costs more than a plain copy of 8 KB is likely to, so `copy`
  measures the line's path as much as the transfer; its gain from a lazy transfer shows against its eager run.
- **One instant, one order:** a handler reads the block's last units, so the bytes of a transfer's end, its flag, and
  its status word are there before the line rises (R1, P1, P10).
- **Sleep:** a core asleep executes nothing between the units, so `periph`'s and `message-irq`'s cost while asleep is
  the units' own.
