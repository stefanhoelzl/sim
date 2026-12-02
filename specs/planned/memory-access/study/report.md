# Report: the memory patterns of open firmware

Status: agreed by the human (2026-12-02); its open questions decided (Decisions); the prior work read; runs 2 and 3
measured. Feature 1 of [memory-access](../README.md), design note [firmware-profile.md](../firmware-profile.md). It
proposes the memory benchmarks of [workloads.md](../workloads.md): their parts, their kernels, and the kernels'
proportions.

Five readers read 30 pinned suites, 29 programs (TensorFlow Lite Micro with CMSIS-NN is one), and wrote 122 patterns.
This report merges them into 45 patterns, decides which count, groups them into four benchmarks, and derives each
kernel's proportion from the weights. Every weight is **[S]** or **[E]**, except the fact base's **[M]** figures it
quotes and runs 2 and 3 of [the weights that need runs](#weights-that-need-runs), which measured four programs.

## Sources and marks
- The readers' notes: [rtos.md](rtos.md) (IDs `R`), [hal.md](hal.md) (`H`), [stacks.md](stacks.md) (`P`),
  [libraries.md](libraries.md) (`MT`, `FF`, `LF`, `DS`, `NN`, `LV`), [large.md](large.md) (`L`). Each ID there carries
  its citations: project, file and lines, and the commit in the note's table. This report cites by ID, so every
  citation stays in one place. The fact base is [facts/firmware.md](../../../facts/firmware.md) ("facts §n"), its
  register patterns A to K.
- Marks as in [the design note](../firmware-profile.md#weights): **[M]** measured, **[S]** from source, **[E]**
  estimate with its derivation, "needs [M]" where neither bounds it.
- Kinds are the design note's table: Mbed TLS, FatFs, and LittleFS are stacks (their reader was the libraries
  reader); CMSIS-DSP, TFLM with CMSIS-NN, and LVGL are libraries.

## Prior work
The works the design note names, read for how firmware and embedded benchmarks access memory. Each is pinned in
`sources/manifest.toml` under the ID in backticks; pages are the PDF's. No work measures what this report
weighs: the share of a firmware program's data accesses per pattern. The benchmark studies count instruction
classes of desktop-sized or kernel benchmarks; the rehosting studies classify registers to feed a fuzzer, and
count models and coverage, not accesses.

**Benchmark characterizations.**
- MiBench (`mibench-2001`), 35 programs traced on a StrongARM model. Memory operations range from very few
  (bitcount, ADPCM encode) to over 50 % of instructions (GSM encode, tiff2rgba, typeset); SPEC2000 sits near
  40 %. Telecommunications and security programs are over 50 % integer ALU, ADPCM about 80 %; the office programs
  do many memory operations through string library calls (§4.1, Figure 1, pp. 6-7). Data segments are a few KB,
  text 175-200 KB, mostly the C library; miss rates fall under 2 % at 4-8 KB of cache (§4.3, p. 8). This confirms
  the report's split ([Parts](#parts)): array code is ALU-heavy streams, string and system code is memory-heavy,
  and one mix would average them. It also confirms the small working sets of the kernels.
- BEEBS (`arxiv-1308.5174-v2`) rates each of its 10 benchmarks low, medium, or high for memory intensity, from
  source and traces (Table 1, p. 2). It traces instruction classes on Cortex-M0 only: memory instructions are
  6-34 % per benchmark (Table 6, p. 7). Arm has fewer memory instructions than XMOS and Epiphany because `LDM`
  and `STM` save and restore registers in prologues and epilogues ("Benchmark Analysis", p. 7). That confirms the
  multiple-register width and `call-frames` ([Properties](#properties-that-distinguish-these-accesses)). Cortex-M3
  is only built and run (Table 3, p. 3).
- EEMBC's characterization (`eembc-characterization`, 2007) traces MIPS, PowerPC, x86, and PISA, not Arm. Its
  findings are qualitative: the suites differ in instruction mix and cache need, and no suite is homogeneous
  (pp. 2-4). AutoBench's `pntrch` (pointer chasing) has a high share of memory accesses and needs little cache; the
  packet benchmarks' cache activity grows with packet size (p. 4). This confirms that pointer chasing and packets
  are kinds of their own, as `membench-system`'s S3 and S5 have them.

**Rehosting and fuzzing.**
- P2IM (`usenix-sec20-feng-p2im`) sorts Cortex-M peripheral registers into control, status, data, and
  control-status by how code accesses them (§3.1, pp. 6-8): control registers by read-modify-write, written at
  set-up and rarely changed after; status registers read first and tested, and polled; data registers read only
  after a status test, or written on first access; control-status registers rare. These are the fact base's F, A,
  and D. One peripheral operation of its unit tests touches 3-15 peripherals and 9-68 registers, 30-47.5 on
  average (Table 2, p. 12); its 10 real firmware read 18-61 registers each (Table 4, p. 14).
- Fuzzware (`usenix-sec22-scharnowski-fuzzware`) models each MMIO access context, the pair of program counter and
  register address (§4.2, p. 7), as constant (a status value a poll waits for), passthrough (configuration),
  bitextract (a 32-bit read of which code keeps a byte), set (a status or ID compared against a list), or
  identity (Table 1, §4.4, pp. 8-9). A serial read of one byte reads 12 or more bytes of registers: the status
  poll, a GPIO read-modify-write, and a 4-byte data read masked to one byte (§3.1, Example 1, p. 5). Over the 10
  targets of its input-overhead experiment it built 623 models, 62 per image on average (§6.1, p. 11). This
  confirms that register reads are wider than the data they carry, and that a site's behavior is a property of
  its context (`register-width`, `one-site-two-targets`).
- ES-Fuzz (`arxiv-2403.06281-v4`) models data registers whose consecutive reads form one chunk: commands and
  frames read a byte at a time from a UART data register, sensor readings (six I2C reads per reading for the
  drone), software clocks from timer counters, pin events (§5.1, Table 2, p. 9). Firmware either stores a chunk in
  an array and consumes it later, or updates state with the latest value. That is `byte-ring` behind facts D, and
  facts B. Its premise: start-up code is control- and status-intensive, application code data-intensive (§1,
  p. 1).
- Reactive Peripheral Modeling (`arxiv-2608.29737-v1`) states the same three register types, control, status, and
  data, with combined control-status fields (§2.1, p. 3), and models peripherals as rules that tie MMIO,
  interrupts, and DMA together.

**Static analysis.** MINION (`ndss2018-kim-minion`) finds by backward slicing every load and store whose address
is a constant in the peripheral range (§IV-A3, Fig. 5, pp. 5-6). It names three forms in the firmware it
studied: an address returned by a query function and used by its caller; a constant dereferenced directly, "the
most commonly adopted"; and a loop over adjacent registers. Its examples are NuttX's; it evaluates ArduPilot with
PX4's drivers on NuttX (§V, p. 8). Firmware tasks access registers directly, not through the kernel, because
privilege switches on every access broke a drone's deadlines (§II-C, Fig. 3, pp. 3-4).

**Against the report.**
- No work gives a figure that contradicts a proportion here; none measures one.
- P2IM's "rarely changed after configuration" and ES-Fuzz's start-up premise bear against R6 `config`'s 12.2 %
  ([membench-registers](#membench-registers)). That share counts set-up sites as if each ran once per event; in
  a window after start-up, configuration runs less often. The
  [first weight that needs a run](#weights-that-need-runs) settles it.
- MINION's most common form, a constant address, agrees with the fact base: A to E are constant-address
  (facts §1). Its query-function form is `register-config`'s base held in a pointer, and its loop is facts F.

## Patterns
Each row says what code does with memory. "Projects" gives the kind in brackets: rtos, hal, stack, lib, large.
Per-unit weights are the readers' **[S]** bounds; each project's share of its accesses is in
[the proportions](#kernels-and-proportions).

### Queues, rings, and handles
| Pattern | IDs | Projects | What code does | Weight | Time | Working set |
|---|---|---|---|---|---|---|
| `record-queue` | R1, L11, L13 (push, copy out), P8 (event queue) | FreeRTOS, Zephyr, ThreadX, Embassy (rtos); TinyUSB (stack); PX4, ArduPilot (large) | copies a fixed-size record (4 B to 700 B) into the slot at a write index and out at a read index; 5-10 word accesses of a header (count, indices, end) read and written per message; Zephyr and ThreadX copy straight to a waiting receiver, once instead of twice; ThreadX copies 1-16 words in a loop, the others by `memcpy` | **[S]** per message 2 x size bytes plus 10-20 header accesses; messages per second needs [M] | no; the blocking calls take tick timeouts | N x size plus 40-80 B; PX4 topics up to 700 B x queue depth |
| `byte-ring` | R2, R3, H2, P8, R14 | FreeRTOS, Zephyr, NuttX, Embassy (rtos); NXP (hal); TinyUSB (stack) | a byte array with head and tail indices (free-running, or wrapped by a compare or a modulo); a put or get of n bytes is one copy, or two at the wrap; per character from an interrupt, one byte store and 2-6 index accesses; FreeRTOS writes a 4-byte length at any offset; Zephyr's logger packs words into a word ring and formats later, reading the format string from flash a byte at a time | **[S]** per operation n bytes plus 6-10 header accesses; per character 1 byte plus 4-10 | the rate is the line rate; the code has none | 256 B to 1 KB per ring; Zephyr's log ring 1 KB |
| `item-handle` | H1, R3, P14, P19 (engine indices) | Cube, NXP, pico, MSPM0, ESP (hal); NuttX, Embassy (rtos); nanopb, coreMQTT (stack) | per data item, reads and writes back a buffer pointer, a remaining count, and a state in a RAM struct, fields of 8, 16, and 32 bits at fixed offsets from one base, `volatile` in Cube; nanopb and coreMQTT fetch each input byte through a function pointer that advances such a struct | **[S]** Cube 5-7 handle accesses per byte; handle-less loops 2; nanopb 8-10 per input byte | item rate is the peripheral's | 64-150 B handle plus the transfer buffer |
| `atomic-update` | R13, H7 (lock word), L11 (fetch-add) | Zephyr, Embassy (rtos); ESP (hal); PX4 (large) | updates a counter, flag, or list head shared with interrupts by an exclusive load and an exclusive store to the same word, retried on failure; Embassy mixes byte-wide and word-wide exclusives on one word | **[S]** one pair per reference change, wake, log character, critical section | no; ESP's lock times out in CPU cycles | one word |

### Linked structures, tables, and allocation
| Pattern | IDs | Projects | What code does | Weight | Time | Working set |
|---|---|---|---|---|---|---|
| `sorted-list` | R4, R5, P16, L13 (search), L12 (thread list) | FreeRTOS, Zephyr, ThreadX, NuttX, Embassy (rtos); NimBLE, OpenThread, lwIP (stack); TF-M, PX4, ArduPilot (large) | unlinks a node with 4-6 stores to three nodes; inserts by walking from the head, loading a next pointer and a key per node (pointer chasing) until the key passes; keys are wake-up times, 32-bit compared by signed difference or 64-bit read as word pairs; Zephyr decrements each walked key; a tick checks only the head | **[S]** per block, wake, or timer: 10-15 accesses plus 2-3 per node walked; walk length needs [M] (5-20 nodes **[E]**) | keys are times: the order depends on when items were added | 8-40 B per node, a few hundred bytes |
| `key-search` | P17, L12, R6, R16, H10, FF3 (scan), L8 (ZMK keymap) | NimBLE, coreMQTT, lwIP, FatFs (stack); FreeRTOS, NuttX (rtos); NXP, Cube (hal); TF-M, ZMK (large) | finds an entry by comparing a key with each element of a list (pointer chasing) or an array (a stride of 4-32 B), from flash or RAM; FreeRTOS scans per-priority list heads at a 20-byte stride; TF-M moves a hit to the front | **[S]** per request, packet, or switch: up to the table length (tens to hundreds), 1-2 loads per element | no | 20 B per element; a few KB |
| `block-pool` | R9, P3, L12 (pools) | ThreadX, Zephyr (rtos); lwIP, NimBLE, OpenThread (stack); TF-M (large) | pops and pushes equal-size blocks on a free list threaded through the free blocks' first word; the last freed block comes back first | **[S]** 3-5 word accesses per allocation and per release | no | the pool, 3-10 KB |
| `heap-walk` | R10, P4, MT7 | FreeRTOS, ThreadX, Zephyr, NuttX (rtos); lwIP, Mbed TLS (stack) | allocation walks free-block headers (size and next, 8 B, or 16-bit index links) until one fits and splits it; release inserts in address order and merges neighbors; FreeRTOS keeps a flag in the size word's top bit | **[S]** 2 loads per block visited plus 6-10; blocks visited needs [M] | no | headers spread over the heap, 1.6 KB to tens of KB |
| `bit-table` | L2 (marks), L3, LF4, L18, L19, H22 | MicroPython, ZMK (large); LittleFS (stack); nrfx, pico, Cube (hal) | sets, clears, and tests fields of 1, 2, or 16 bits at an index computed from a number (block, key, pin): a byte or halfword read-modify-write; scans for free entries from a remembered start | **[S]** one RMW per block, key, or pin event; ZMK 48-100 RMWs per scan | ZMK's counters count milliseconds | 8 B to 4 KB |

### Packets and wire formats
| Pattern | IDs | Projects | What code does | Weight | Time | Working set |
|---|---|---|---|---|---|---|
| `packet-chain` | R12, P2, P5, P10 | Zephyr (rtos); lwIP, NimBLE, OpenThread (stack) | a packet is a chain of 1-11 buffers with descriptors (data pointer, 16-bit lengths, next, reference count); headers are pushed and pulled by moving the data pointer; a byte range is copied in or out by walking the chain, then one copy per contiguous piece; OpenThread copies each header field out to the stack this way, walking from the head each time | **[S]** per packet 2-4 descriptor accesses per header, every payload byte read and written once per copy | no | 1-11 buffers of 128-600 B |
| `wire-fields` | R11, P7, P22, FF1, LF3, L9, H3 | Zephyr, NuttX (rtos); NimBLE, OpenThread, coreMQTT, nanopb, FatFs, LittleFS (stack); PX4, ArduPilot (large); Cube, NXP (hal) | reads or writes a 16- to 64-bit field one byte at a time, with shifts, at any offset, little or big endian, or byte-reversed; PX4 unpacks 20-byte packed sensor samples into int16 arrays this way | **[S]** 2-8 byte accesses per field; PX4 18 per sample, 8 000 samples/s | PX4's sample count follows time | under 64 B per header; PX4 644 B |
| `unaligned-words` | P6, H4, P9 (RAM side), MT2, DS1, NN3, NN6, R2 (length word) | lwIP, TinyUSB, Mbed TLS (stack); Cube (hal); CMSIS-DSP, CMSIS-NN (lib); FreeRTOS (rtos) | 32-bit loads and stores at addresses that are not multiples of 4, on purpose: packed headers at 2 mod 4 (lwIP after the 14-byte Ethernet header), byte buffers read as words, int8 weight rows of odd length | **[S]** lwIP 4-6 per segment; Mbed TLS 3 per 4 bytes XORed; CMSIS-NN 0.375 loads per MAC | no | the buffer |
| `length-records` | P11, P13, L8, L1 (operands) | TinyUSB, OpenThread, coreMQTT, nanopb (stack); MCUboot, TF-M, MicroPython (large) | steps through variable-length records whose length byte or header gives the next address; integers of 7 bits per byte with a continuation bit | **[S]** per descriptor set, frame, field, or image: 1-10 byte loads per record | no | under 512 B |
| `descriptor-decode` | P12, P15 | nanopb (stack) | decodes a struct by iterating a generated table of packed 32-bit words in flash and storing each value at the offset and width the word gives; nested messages encoded twice | **[S]** per field 1-5 table loads and about 10 iterator accesses; 2^d passes at depth d | no | 4-32 B of table per field |
| `byte-compare` | P23, R16 (names), FF3 (names), L5 (interning), L12 (`memcmp`) | coreMQTT, lwIP, NimBLE, FatFs (stack); NuttX (rtos); MicroPython, TF-M (large) | two byte streams loaded in lockstep, ascending, to the first difference | **[S]** per name or topic, up to its length | no | 10-100 B |
| `checksum` | P1 | lwIP (stack) | sums a packet as 16-bit (or 32-bit) words from any start, one byte to reach alignment | **[S]** every byte of every segment once: 288 halfword loads per MSS segment | no | one packet, 590 B |

### Copies and fills
| Pattern | IDs | Projects | What code does | Weight | Time | Working set |
|---|---|---|---|---|---|---|
| `block-copy` | R17, H13, L15, L6, L7, MT5, MT10, FF4, LF1, LV4, P18, P21 | every kind: NuttX (rtos); nrfx, ESP (hal); FatFs, LittleFS, Mbed TLS, coreMQTT, NimBLE (stack); LVGL (lib); MCUboot, ArduPilot (large) | copies a byte range of run-time size (4 B to 16 KB) and run-time alignment of each end: through a staging buffer in chunks (256 B, 512 B, 1 KB), from flash to RAM, overlapping downward (front shift), descending (NimBLE's radio copy), byte by byte through a `volatile` pointer (FatFs RAM disk), or byte by byte when the two ends differ in alignment (LVGL) | **[S]** per transfer, every byte once per copy, 1-3 copies per byte per direction | no | the buffers, 256 B to 16 KB |
| `fill` | H16, MT8, L3 (zero tail), LV3, L12 (0xFF), R8, L17 | every kind | stores one value over a range, sequentially: zero `.bss`, zeroize keys and contexts after use, clear new blocks, paint stacks; R8 and L17 also read 4 guard words per switch or scan up to the first changed word | **[S]** the object's size per release; 4 loads per switch with the option | no | the object |

### Calls and the stack
| Pattern | IDs | Projects | What code does | Weight | Time | Working set |
|---|---|---|---|---|---|---|
| `call-frames` | R20, P20, H9 (depth), L4 | every kind | each non-leaf call stores 2-9 registers with one store-multiple and loads them with one load-multiple, descending, word-aligned; locals at small offsets from the stack pointer; 3-9 frames per operation; MicroPython's interpreter recurses once per Python call | **[E]** 20-50 words each way per kernel call, 80-110 per lwIP segment; the share needs [M] | no | the active top of a stack, 0.5-2 KB |
| `context-save` | R7, L16, L4 (register buffer), L2 (root capture) | FreeRTOS, ThreadX, Zephyr, NuttX (rtos); TF-M, MicroPython (large) | stores 8-10 core registers (and 16 FP registers if used) with one store-multiple to the outgoing task's save area and loads the next task's; NuttX does it on every interrupt; MicroPython stores 10 registers per protected region | **[S]** 20-52 words per switch; NuttX 12 words each way per interrupt | switches follow ticks and events | 40-160 B per task |
| `pointer-dispatch` | R15, H9, R18, P14, NN7, L1 (table jump), L11 (callbacks) | Zephyr, NuttX, Embassy (rtos); Cube, NXP, ESP, pico (hal); nanopb, coreMQTT (stack); TFLM (lib); MicroPython, PX4 (large) | loads a chain of 2-4 dependent pointers (device, operations table, function, configuration) from flash or RAM, then calls indirectly; ESP walks a list of handlers per interrupt | **[S]** 1-3 per interrupt, per driver call, per poll, per input byte (nanopb) | no | tens of bytes per device |

### Library computation over arrays
| Pattern | IDs | Projects | What code does | Weight | Time | Working set |
|---|---|---|---|---|---|---|
| `coefficient-stream` | DS1, NN3, NN5, NN6, NN2 | CMSIS-DSP, CMSIS-NN (lib) | dot products of a constant stream (filter taps, int8 weights, read in place from flash) against a data stream in RAM that is re-read many times (FIR state, activations); 2 or 4 values per word load; weight sums by byte loads first | **[S]** FIR f32 `taps x block / 4` loads; CMSIS-NN 0.375 loads per MAC plus 1 byte per weight | no | coefficients KB to hundreds of KB (flash), data a few KB |
| `biquad-chain` | DS2, L10 | CMSIS-DSP (lib); PX4, ArduPilot (large) | runs an array through a chain of second-order filters in place: per stage 7 loads and 2 stores of state, then one load and one store per sample | **[S]** `stages x block` x 2; PX4 about 50 000 sample-passes/s | PX4's rate is the sensor's | 32 floats per axis, 36 B per stage |
| `strided-2d` | DS3, DS4, L14, NN4, NN6 | CMSIS-DSP, CMSIS-NN (lib); PX4, ArduPilot (large) | read-modify-write of 2-D data at strides: FFT butterflies over 8 values `n2` apart with twiddles from flash, a permutation from a table, a 24 x 24 float matrix swept by rows and columns (96-byte stride) with mirrored stores, patches gathered into a scratch row | **[S]** 1 024-point FFT about 19 000 + 9 000 accesses; covariance 576 RMWs per scalar fusion, 400-600 fusions/s **[E]** | flight controllers run at the estimator's rate | 8 KB FFT data; 2.3 KB per matrix |
| `table-lookup` | MT1, MT3, LF2, LV5, P19, MT2 (XOR), L7 (XOR) | Mbed TLS, LittleFS, OpenThread (stack); LVGL (lib); MCUboot (large) | indexes a small table (16 entries to 1 KB) by a data byte or nibble: AES rounds, GHASH, CRC-32, glyph opacity; combines a keystream into data by XOR, a byte or a word at a time | **[S]** AES-128 about 212 accesses per 16 B; GCM 500-650; CRC 3 per byte; CCM 6-8 per byte | no | 64 B to 8.5 KB of tables (RAM by default in Mbed TLS, flash in the others) |
| `hash-schedule` | MT4, L6, MT5 | Mbed TLS (stack); MCUboot (large) | per 64-byte block, 16 big-endian word loads, a 64-word schedule on the stack with back-references, 64 loads of a constant table in flash, the stack area zeroed after | **[S]** about 450 accesses per block | no | 288 B stack, 256 B table |
| `limb-mac` | MT6 | Mbed TLS (stack); MCUboot (large, its signature check) | multiplies one limb array into an accumulator array: two sequential word streams read, one written back, single loads by design | **[S]** 3 per limb product, 6 n^2 per n-limb Montgomery multiply; P-256 scalar multiply about 1 M **[E]** | no | 2-3 arrays of 8-64 limbs |
| `pixel-stream` | LV1, LV2, LV3, LV6 | LVGL (lib) | fills rectangles with word stores (two RGB565 pixels each, 8 per pass, a halfword at row ends); blends by halfword read-modify-write per pixel; builds A8 mask rows by byte RMW; redraws a band several times (overdraw) | **[S]** fill 0.5 stores per pixel, blend 2-3 accesses per pixel; overdraw 2-4 **[E]** | refresh from a 33 ms timer | a band, 15-150 KB |

### Interpretation
| Pattern | IDs | Projects | What code does | Weight | Time | Working set |
|---|---|---|---|---|---|---|
| `bytecode-dispatch` | L1 | MicroPython (large) | loads an opcode byte, jumps through a 256-entry table in flash, moves object words between a value stack and locals at negative offsets; reads one or two RAM flags per backward branch | **[E]** the bulk of interpreted code; share needs [M] | the flags are set by interrupts | 1 KB table, a frame of tens of bytes |
| `hash-probe` | L5 | MicroPython (large) | probes 8-byte key and value pairs linearly from `hash % size`; object to type (flash) to method slot | **[E]** one per global, attribute, method access | no | hundreds of B to a few KB |
| `conservative-mark` | L2 | MicroPython (large) | scans RAM words, follows every word that falls in the heap to an unmarked block, marks it in the 2-bit table, pushes it on a 64-entry stack | **[S]** one load per live word per collection; collections per second need [M] | no | the live heap, tens to hundreds of KB |

### Code
| Pattern | IDs | Projects | What code does | Weight | Time | Working set |
|---|---|---|---|---|---|---|
| `code-in-ram` | H15, R19, LV7, H16 (`.text` copy) | pico, NXP, MSPM0, ESP, Cube (hal); Embassy (rtos, its test images); LVGL (lib, off by default) | functions, their literal pools, and constant tables are copied to RAM at start-up and run there: flash routines that run while flash is unavailable, watchdog sequences with a deadline, interrupt paths (ESP's IRAM), pixel loops, whole images | **[S]** pico, NXP, MSPM0: flash operations only; ESP: needs [M]; Embassy test images: every fetch | NXP's watchdog window in bus clocks | 1 KB to tens of KB |
| `code-written` | H14 | pico (hal) | stores instruction halfwords into RAM, then executes them: interrupt-chain slots, boot2 copied and called, a PIO program relocated into the PIO's memory | **[S]** once per handler added; executed per shared interrupt | no | 8 B per slot, 256 B boot2 |
| `flash-stores` | H17, L7 (program), L12 (ITS) | Cube, MSPM0 (hal); MCUboot, TF-M (large) | programs flash by plain stores of consecutive words to flash addresses (4 or 32 per operation), then polls the controller; later loads see the new data | **[S]** per 16 B programmed; only on an upgrade or a write of stored data | the controller's busy time | the data written |
| `ram-flag-poll` | facts §2 (`uwTick`), L1 (pending flags) | Cube (hal); MicroPython (large) | loads a RAM word in a loop until an interrupt handler changes it, with a time compare | **[M]** Cube's idle is almost all of it (facts §2) | yes: the loop ends when time has passed | one word |

### Registers
The fact base's catalog A to K stands (facts §1). The readers add these shapes, all of them from source:

| Pattern | IDs | Projects | What code does | Weight | Time | Working set |
|---|---|---|---|---|---|---|
| `register-config` | H6, H11 (NXP install), facts F | Cube, MSPM0, ESP, NXP (hal); Zephyr (rtos, facts F) | reads a register, changes a field, writes it back, the register a constant offset from a base held in a pointer (one driver, several instances); GPIO set-up indexes a register array by pin; DMA set-up writes 12-30 registers per transfer | **[S]** 5-7 RMWs per pin at set-up; 12-30 per DMA transfer | no | 10-40 register words per peripheral |
| `register-width` | H5 | Cube, ESP (hal) | a byte or halfword store to a 32-bit data register pushes one or two bytes; ESP forbids any access narrower than 32 bits | **[S]** per tail byte (CRC), per item in 8-bit SPI | no | one register |
| `register-exclusive` | H7 (registers) | Cube (hal) | an exclusive load and store pair on a peripheral register | **[S]** 2 per interrupt transfer | no | one register |
| `register-alias` | H8 | pico (hal) | sets, clears, or toggles bits by writing a mask to an alias 4-12 KB above the register | **[S]** set-up and control writes | no | one register at four addresses |
| `one-site-two-targets` | H12 | NXP, ESP, nrfx (hal) | one function stores to a RAM struct or to registers, by the pointer passed; or reads a register whose address it loaded from RAM | **[S]** per transfer set-up, per shared interrupt | no | 32 B |
| `peripheral-arithmetic` | H18 | pico, MSPM0 (hal) | divides by writing operands to registers and reading results, pico after a fixed 8 cycles without a poll | **[S]** per division (RP2040: every C division) | 8 CPU cycles assumed | 5 registers |
| `write-readback` | H20 | nrfx, Cube (hal) | writes a register and reads it back at once, only to order the write | **[S]** per event cleared, per clock enable | no | one register |
| `event-scan` | H21 | nrfx, MSPM0 (hal) | reads one event register per event (12 on nRF), or one index register that clears what it returns | **[S]** per interrupt | no | 1-12 words |
| `strided-window` | P9 | TinyUSB (stack) | copies a packet into packet memory as halfwords at a 4-byte address step; on DWC2 to one fixed FIFO address (facts D) | **[S]** 16-32 accesses per 64 B packet | no | one packet |
| other single-project shapes | H19, H23, L18 (port read) | ESP; MSPM0; ZMK | an indirect window behind one control register; registers saved to RAM and restored around low power; a GPIO input read per scan row | **[S]** rare or small | ZMK per scan | 2-64 B |

Dropped as separate rows, kept inside another: H11's RAM side (descriptor stores) in `register-config`'s DMA set-up;
NN1 (arena set-up, none after start-up); MT9 (a constant-time full read of a table, Mbed TLS only, about 5 % of a
scalar multiply **[E]**: 512 loads and stores per comb step against about 1 M accesses in `limb-mac`).

## Which patterns count
The rule ([the design note](../firmware-profile.md#weights)): a pattern counts when it occurs in two projects of
different kinds, or when it is a significant share of one project's accesses.

**Significant: a quarter or more of the project's accesses after start-up, in the project's main use.** Why:
- The benchmarks give each of the 29 programs one vote ([the proportions](#kernels-and-proportions)). A pattern that
  is a quarter of one program is 0.25 of the 21.26 votes of `membench-system`, 1.2 %. Below that, even at twice its
  cost it moves the benchmark by less than the milestone's 2 % target; at and above it, it can. In
  `membench-arrays` (7.74 votes) a quarter is 3.2 %.
- The readers proposed three thresholds. "A few per cent" (hal) counts nearly every per-item path, pico's code slots
  included, and so admits the single-project shapes the rule means to keep out. "A third" (large) and "over a
  quarter" (libraries) are close; a quarter is taken because every share here is **[E]** within a factor of about 2,
  and the lower bound keeps a pattern near the line in.
- "Main use" is what the project is deployed for, in steady state: a TLS connection for Mbed TLS (handshake and a
  few KB), a normal boot for MCUboot, a flight for PX4, typing for ZMK.

Counted by kinds (two or more): every pattern above with projects of two kinds, except where the next list says
otherwise. Counted by share alone (one kind): `checksum` (lwIP, about 40 % of a received segment **[E]**: 290 of
about 700 accesses, with the copy 268, header fields 25, frames 100); `descriptor-decode` (nanopb, about 75 % of a
field **[E]**); `coefficient-stream` (CMSIS-NN over 80 % **[E]**; the two projects are both libraries);
`pixel-stream` (LVGL, the bulk of rendering **[E]**); `bytecode-dispatch`, `hash-probe`, `conservative-mark`
(MicroPython, together the interpreter's run **[E]**; their split needs [M]); `block-copy`'s descending form
(NimBLE's radio copy, about 28 % of a PDU's accesses **[E]**: 128 of 450).

Not counted, reported without a weight in a kernel:

| Pattern | Why |
|---|---|
| `code-written` (H14) | pico only; a few fetches per shared interrupt, far under a quarter |
| `register-width` (H5) | Cube and ESP, both HAL; per item only in 8-bit SPI and OCTOSPI modes, under a quarter **[E]** |
| `register-exclusive`, `register-alias`, `write-readback`, `event-scan` as its own shape | one kind each, small shares; `event-scan` is facts C in another layout and counts as C |
| `one-site-two-targets` (H12) | HAL only, per set-up; it bears on the fast path ([below](#what-bears-on-the-fast-path)) |
| `peripheral-arithmetic` (H18) | HAL only; RP2040's share needs [M] on an RP2040, which no run in reach has |
| `strided-window` (P9 on FSDEV) | TinyUSB only, about 20 % of a CDC packet's accesses **[E]**; its fixed-address form is facts D |
| H19, H23, L18's port read, H11's RAM side, NN1, MT9 | one project, rare or under 5 % |
| R18 (task state in static memory) | Embassy only; its accesses are ordinary loads and stores of `call-frames`' kind, in `.bss` |

Counted, but with no kernel:
- `flash-stores`: its weight in every main use is 0 in the window (only an upgrade or a stored write runs it), and
  it needs a flash controller, which no bench peripheral is.
- `ram-flag-poll`: it needs an interrupt to end the loop, and interrupts are out of the milestone's scope; see the
  [decisions](#decisions).
- `fill`'s stack paint and guard check (R8, L17): its weight rounds to 0; the switch in `membench-system` keeps the 4
  guard loads.

## Properties that distinguish these accesses
From the readers' closing sections and the merge. Each is a property of an access that firmware has and that a
benchmark without it would misstate:

| Property | Values the corpus has | Where | So the benchmarks cover |
|---|---|---|---|
| Region | RAM data, flash data (tables, weights, strings, literal pools), RAM code, flash code, registers | every group; flash data large in `coefficient-stream`, `table-lookup`, `descriptor-decode`, `pixel-stream` glyphs | flash data loads in both data benchmarks; code fetched from RAM; registers in one benchmark |
| Width | 8, 16, 32, 64-bit (word pairs), multiple-register (2-26 words) | bytes dominate wire formats, rings, bit tables, masks; halfwords in q15 and RGB565; words in crypto and matrices; multiple-register in frames and switches | all widths, with byte and halfword shares near the corpus's, and store-multiple and load-multiple |
| Alignment | natural; unaligned words on purpose (2 mod 4, any) | `unaligned-words`, `block-copy` with mismatched ends | unaligned word loads and stores, and copies at all four relative alignments |
| Address formation | constant; base from a pointer plus offset; index from data; pointer chasing; stride; sequential up and down | `item-handle`, `register-config` (base); `table-lookup`, `bytecode-dispatch` (data index); lists, pools, heaps, chains (chasing); `strided-2d` | each kind of address formation, and register bases from a pointer over two instances |
| Read-modify-write | plain, exclusive and retried, sub-word fields | `atomic-update`, `bit-table`, `pixel-stream`, `limb-mac`, `register-config` | RMW at every width, exclusive pairs in RAM |
| Order and reuse | long sequential streams; short scattered nodes; small hot tables; data re-read many times | arrays group (streams, reuse); system code (scattered) | both, in separate benchmarks, so that each one's cost shows |
| Effects | reads and writes that act (pop, push, clear, start) | registers only | effects only in `membench-registers` |
| Time | per event almost everywhere; per time for ticks, polls, sensor rates, refresh | `sorted-list` keys, `ram-flag-poll`, facts A and B | guest time only in `membench-registers`; time keys elsewhere come from the kernel's own counter |

## Parts
Proposed, in place of the three of [workloads.md](../workloads.md#the-benchmarks):

| Benchmark | Part | Patterns | Replaces |
|---|---|---|---|
| `membench-system` | what RTOS, driver, protocol, and interpreter code does with RAM and flash data: queues, rings, handles, lists, pools, packets, wire fields, copies, calls | queues, rings, and handles; linked structures; packets and wire formats; copies and fills; calls; interpretation | half of `membench-data` |
| `membench-arrays` | what library code does over arrays: filters, matrix products, transforms, cipher and hash rounds, big numbers, pixels | library computation over arrays | half of `membench-data` |
| `membench-code` | `membench-system`'s kernels linked to RAM, copied there at start-up, and run there | `code-in-ram` | `membench-code` without "written again" |
| `membench-registers` | the bench peripherals' registers | facts A to F, `item-handle`'s register side, `register-config` | `membench-registers` |

- **Why two data benchmarks.** The two groups differ in every property above: system code is scattered, pointer
  chasing, byte-granular, and call-heavy; array code is long streams, words, flash constants, and reuse. One benchmark
  would average them, and feature 7 could not tell which costs what. Both have today's translator as baseline.
- **Why `membench-code` is a build of `membench-system`.** The corpus runs from RAM the interrupt paths, critical
  sections, and driver work (ESP), whole images (Embassy's tests, pico's `PICO_COPY_TO_RAM`), and flash routines that
  poll registers (left to `membench-registers`'s rule). That is system code. The same kernels in flash and in RAM give
  feature 7 the cost of the code's region alone. LVGL's pixel loops in RAM are off by default and stay out.
- **"Written again" is out:** `code-written` doesn't count. Feature 5's oracle tests (RAM-loaded and self-modifying
  firmware) still test it.
- **`membench-registers` needs** `BenchMarker`, `BenchFlag`, `BenchCounter`, `BenchFifo` with `READY` and without
  wires, and both `BenchPort` instances: the set of [bench-board.md](../bench-board.md#in-the-memory-access-milestone),
  unchanged. No kernel needs `BenchDma`, interrupts, or SysTick.

## Kernels and proportions
A kernel's proportion is its share of the benchmark's accesses in the window. It is the sum, over the 29 programs,
of the shares of the program's accesses that the kernel's patterns take, over the sum for all the benchmark's kernels
([the design note](../firmware-profile.md#weights)). Each program has one vote: its shares sum to 1 over the four
benchmarks' memory accesses, registers apart. Every share is **[E]**, derived from the readers' **[S]** per-unit
counts, except the shares of FreeRTOS, lwIP, nanopb, and Mbed TLS that runs 2 and 3 measured **[M]**; the derivations
are in the tables' last column.

Both sizes have the same working sets and the same proportions; the competitor build runs more iterations. Every
benchmark's data fits under 192 KB with its stack; `membench-code` adds its code, about 24 KB **[E]**.

### membench-system
Program shares **[E]**, and **[M]** where marked, per kernel (S1 to S8 below). Run 2 measured S6 for FreeRTOS,
lwIP, and nanopb ([runs/README.md](runs/README.md#run-2-call-frames-and-context-saves)); each row keeps its other
kernels in their estimated ratio over the rest, 1 minus S6:
- FreeRTOS: S6 = .42; S1 = .58 x .20 / .33 = .35, S3 = .58 x .13 / .33 = .23 (estimated .20, .13, .67).
- lwIP: S6 = .09; S3 = S4 = .91 x .01 / .86 = .011, S5 = .91 x .84 / .86 = .888 (estimated .01, .01, .84, .14).
- nanopb: S6 = .57; S5 = .43 (estimated .75, .25).
- ThreadX, by the human (Decisions 10): S6 = .42 as FreeRTOS measured; S1 = .58 x .25 / .40 = .3625, S3 = .58 x .10
  / .40 = .145, S4 = .58 x .05 / .40 = .0725 (estimated .25, .10, .05, .60).

| Program (kind) | S1 | S2 | S3 | S4 | S5 | S6 | S7 | S8 | Derivation |
|---|---|---|---|---|---|---|---|---|---|
| FreeRTOS (rtos) | .35 | | .23 | | | .42 **[M]** | | | measured: per message with four switches 1 060 accesses, 446 of them frames and saves (SP-relative 342, switch code 104) |
| Zephyr (rtos) | .15 | .20 | .10 | | .10 | .45 | | | message queue, deferred logging, timeouts, `net_buf`, frames |
| ThreadX (rtos) | .3625 | | .145 | .0725 | | .42 | | | as FreeRTOS measured, word-loop copy, block pool per message |
| NuttX (rtos) | | .50 | | | | .50 | | | per character 6 ring accesses, 3 dispatch loads, 24 saved words per interrupt |
| Embassy (rtos) | .25 | .30 | .10 | | | .35 | | | channels, buffered UART ring, timer queue, polls through pointers |
| Cube (hal) | | .15 | | | | .85 | | | per byte 8 handle accesses against about 56 for dispatch, frames, stacking |
| NXP (hal) | | .40 | | | | .60 | | | per byte 8-10 ring accesses, 3 table loads, frames |
| pico (hal) | | .70 | | | | .30 | | | handle-less loops, 2 RAM accesses per item |
| MSPM0 (hal) | | .70 | | | | .30 | | | as pico |
| ESP (hal) | | .30 | .20 | | | .50 | | | locks, handler list walk per interrupt, frames |
| nrfx (hal) | | | | .10 | | .40 | .50 | | bounce copy per byte sent, pin flags |
| lwIP (stack) | | | .011 | .011 | .888 | .09 **[M]** | | | measured: per 1 KB echoed 13 282 accesses, 1 203 SP-relative; byte copies 63 %, checksum 17 % |
| TinyUSB (stack) | .15 | .40 | | | | .25 | .20 | | per 64 B packet: events 24, ring 64, copy 32, frames 40 |
| NimBLE (stack) | | | .26 | .02 | .30 | .14 | .28 | | per PDU: radio copy 128, chain copy and fields 138, attribute walk and schedule 115, frames 60 |
| OpenThread (stack) | | | .016 | .005 | .138 | .101 | | | 0.26 of a secured frame (250 of 950); the rest is `table-lookup` |
| coreMQTT (stack) | | | .03 | | .18 | .13 | .66 | | per PUBLISH: front shift of 500 B 250, topic compare 60, fields 10, frames 50 |
| nanopb (stack) | | | | | .43 | .57 **[M]** | | | measured: per 260-byte message 27 000 accesses, 15 300 SP-relative: iterator and stream in locals, a call per byte |
| FatFs (stack) | | | | | .20 | .10 | .70 | | file reads: partial-sector copies, byte fields of the FAT |
| LittleFS (stack) | | | | | .38 | .07 | | | 0.45 of a metadata fetch; CRC (0.55) is `table-lookup` |
| Mbed TLS (stack) | | | | .01 | | | .04 | | record copies, big-number allocation; the rest is arrays |
| MCUboot (large) | | | | | .01 | | .07 | | the 256 B staging copy; hash and signature are arrays |
| PX4 (large) | .11 | | .01 | | .12 | .03 | | | 0.27: frames .03 **[E]**; of the other .97, sample unpack 360 and topic copies 330 per transfer at 400/s, 690 x 400 = 276 000/s, against 850 000 array accesses/s: .97 x 276 000 / 1 126 000 = .238, rounded .24 (the arrays .97 x 850 000 / 1 126 000 = .732, rounded .73) |
| ArduPilot (large) | .05 | | .01 | | .06 | .015 | .015 | | 0.15; EKF matrices (0.85) are arrays |
| TF-M (large) | | | .15 | .10 | | .45 | .30 | | per secure call: context, iovec checks, service lookup, payload copies |
| MicroPython (large) | | | | .10 | | .10 | | .80 | the interpreter; block-table scans; register save per call |
| ZMK (large) | | | .15 | .70 | | .15 | | | per scan 48-100 bitfield RMWs; keymap search per event |
| **Sum** | **1.4225** | **3.65** | **1.412** | **1.1185** | **2.806** | **7.286** | **2.765** | **0.80** | total 21.26 |
| **Proportion** | **6.7 %** | **17.2 %** | **6.6 %** | **5.3 %** | **13.2 %** | **34.3 %** | **13.0 %** | **3.8 %** | sum / 21.26 |

| Kernel | Patterns | What it does | Proportion **[E]** | Guest time | Working set | Keeps of its context |
|---|---|---|---|---|---|---|
| S1 `queue` | `record-queue`, `atomic-update` | four queues of 16 slots, records of 4, 12, 32, and 220 B; copy in, copy out, header RMW, half the sends straight to a waiting receiver | 6.7 % | no | 4.4 KB | no blocking: a full or empty queue is a branch |
| S2 `stream` | `byte-ring`, `item-handle`, `atomic-update` | per item a byte through a `volatile` handle into a 1 KB ring, bulk gets with the two-part copy, a 4-byte length at any offset, words packed into a word ring and formatted from flash a byte at a time | 17.2 % | no | 3 KB RAM, 1 KB flash | the item source is a RAM array, not a register |
| S3 `lists` | `sorted-list`, `key-search` | 32 nodes inserted and removed by 32-bit wrap-safe and 64-bit keys, the head checked per tick, a 64-entry list and a 4-byte-stride array searched by 16-bit key, list heads scanned at a 20-byte stride, move to front | 6.6 % | no: keys from the kernel's own counter | 3 KB | time is a counter the kernel advances |
| S4 `alloc` | `block-pool`, `heap-walk`, `bit-table` | a 16 x 128 B pool, an 8 KB first-fit heap (8-byte headers, 16-bit index links, a flag in the size's top bit), a 2-bit block table, 96 16-bit key counters | 5.3 % | no | 11 KB | a fixed sequence of sizes fragments the heap |
| S5 `packets` | `packet-chain`, `wire-fields`, `unaligned-words`, `length-records`, `descriptor-decode`, `byte-compare`, `checksum` | packets of 1-11 buffers: headers pushed and pulled, fields at 2 mod 4 swapped in place, a 16-bit checksum from any start, byte-assembled fields, varints and length records, a table-driven decode from flash, a topic compare, packed samples unpacked | 13.2 % | no | 12 KB RAM, 2 KB flash | packets built by the kernel, no network |
| S6 `calls` | `call-frames`, `context-save`, `pointer-dispatch`, `fill` (guard words) | S1 to S5's operations called 3-6 frames deep through a device table in flash and function pointers in RAM; a switch stores 10 words to a save area, loads the next, checks 4 guard words | 34.3 %, most of it by S1 to S5's own call structure; FreeRTOS, lwIP, and nanopb measured **[M]** | no | 4 KB of stacks | a switch is a call, without an exception |
| S7 `copies` | `block-copy`, `fill` | copies of 4 B to 4 KB at all four relative alignments, a front shift, a descending copy, chunks through 256 B and 1 KB staging buffers, a source in flash, a byte loop through a `volatile` pointer; zero fills of released blocks; every copy and fill a loop of the kernel's own, never a C library routine (Decisions 11) | 13.0 % | no | 9.5 KB | none needed |
| S8 `interpreter` | `bytecode-dispatch`, `hash-probe`, `conservative-mark`, `bit-table` | a bytecode loop (opcode table in flash, value stack, locals, 7-bit operands), a probed map, allocation from a 2-bit table, a conservative mark of a 16 KB heap | 3.8 % | no | 20 KB | a fixed bytecode program |

Total data about 67 KB, under 192 KB with stacks.

### membench-arrays
| Program | A1 | A2 | A3 | A4 | A5 | A6 | A7 | Derivation |
|---|---|---|---|---|---|---|---|---|
| CMSIS-DSP (lib) | .50 | .20 | .30 | | | | | a filter-then-transform pipeline; the reader: either can dominate |
| TFLM with CMSIS-NN (lib) | .85 | | .15 | | | | | NN3 over 80 %; im2col the rest |
| Mbed TLS (stack) | | | | .02 **[M]** | .005 **[M]** | .925 **[M]** | | measured: one TLS 1.3 handshake 25.7 M accesses, 4 KB of AES-GCM 0.63 M; the .95 split as below |
| OpenThread (stack) | | | | .74 | | | | the CCM loop, 700 of 950 per secured frame |
| LittleFS (stack) | | | | .55 | | | | CRC, 3 loads per metadata byte |
| MCUboot (large) | | | | | .55 | .37 | | a 100 KB image hash (1 600 blocks x 450) and an RSA-2048 verify (17 x 24 000) |
| PX4 (large) | | .129 | .601 | | | | | of 0.73, filters about 150 000/s and covariance about 700 000/s: .73 x 150 / 850 = .129, .73 x 700 / 850 = .601 |
| ArduPilot (large) | | .13 | .72 | | | | | 2-3 EKF cores, of 0.85 |
| LVGL (lib) | | | | .10 | | | .90 | glyph lookups against fills and blends |
| **Sum** | **1.35** | **0.459** | **1.771** | **1.41** | **0.555** | **1.295** | **0.90** | total 7.74 |
| **Proportion** | **17.4 %** | **5.9 %** | **22.9 %** | **18.2 %** | **7.2 %** | **16.7 %** | **11.6 %** | sum / 7.74 |

The 26 system rows' sums and these 7.74 make 29.00, one per program.

Run 3 measured Mbed TLS's split ([runs/README.md](runs/README.md#run-3-mbed-tlss-handshake-against-its-bulk-data)):
one handshake and 4 KB, `-Os`, 26 366 903 accesses. The kernels' groups: A4 589 359, A5 141 442, A6 16 463 780 plus
the handshake's `memcpy` and `memset`, 8 542 086, whose calls come 93 % from the big-number code; all of the
library's accesses are given to A6, so A6 25 005 866 (with 93 % of them A6 is .922 and rounds the same way to .925).
Their sum, 25 736 667, gets the row's .95 (its system row keeps .05): A4 = .95 x 589 359 / 25 736 667 = .022,
A5 = .95 x 141 442 / 25 736 667 = .005, A6 = .95 x 25 005 866 / 25 736 667 = .923; rounded so they sum to .95,
.02, .005, and .925 (estimated .24, .05, .66).

| Kernel | Patterns | What it does | Proportion **[E]** | Guest time | Working set | Keeps of its context |
|---|---|---|---|---|---|---|
| A1 `dot` | `coefficient-stream`, `unaligned-words` | a q15 and an f32 FIR (64 taps, blocks of 64, state copied back); an int8 layer with 16 KB of weights in flash, rows of 27 bytes, a 2 KB activation re-read per row pair, weight sums by bytes, depthwise reads at a channel stride | 17.4 % | no | 6 KB RAM, 18 KB flash | fixed data, a checksum of the outputs |
| A2 `biquad` | `biquad-chain` | 3 axes of 32 floats through 6 stages in place; a q15 cascade | 5.9 % | no | 1 KB | none needed |
| A3 `strided` | `strided-2d` | a 1 024-point complex FFT in place with twiddles and a permutation table from flash; a 24 x 24 covariance predict, rank-one updates with mirrored stores; a 3 x 3 patch gather widened to int16 | 22.9 % | no | 14 KB RAM, 12 KB flash | none needed |
| A4 `cipher` | `table-lookup`, `unaligned-words`, `fill` | AES-128 by tables generated into RAM; GCM with a nibble table and XOR at record offsets 5 and 13; byte-wise CCM; CRC-32 by a 16-word flash table; glyph opacity through a 16-entry table after a binary search; contexts zeroed after | 18.2 % | no | 11 KB RAM, 4 KB flash | a fixed key and data |
| A5 `hash` | `hash-schedule`, `block-copy` | SHA-256 over 4 KB from flash and from RAM, partial blocks staged, the stack area zeroed | 7.2 % | no | 0.5 KB plus the 4 KB input | none needed |
| A6 `bignum` | `limb-mac` | Montgomery multiplies of 8, 32, and 64 limbs | 16.7 % | no | 1 KB | no allocation per operation |
| A7 `pixels` | `pixel-stream`, `block-copy` (byte fallback) | a 320 x 24 RGB565 band: opaque fills, blends at opacity, rounded-corner mask rows, A8 glyph masks, an image row at odd x; overdraw 3 | 11.6 % | no | 15 KB RAM, 6 KB flash | no flush, no timer |

Total data about 49 KB.

### membench-code
S1 to S8 at `membench-system`'s proportions, the image linked to RAM: the start-up code copies `.text`, its literal
pools, and `.rodata` to RAM before the window, as `PICO_COPY_TO_RAM` and Embassy's RAM images do (H15, H16, R19). No
guest time. Working set: `membench-system`'s 67 KB plus about 24 KB of code and constants **[E]**, under 192 KB.

### membench-registers
Proportions per event, not per access: a poll loop counts once whatever its iterations, as the design note asks
for polls ([Risks](../firmware-profile.md#risks)). The weights are the fact base's site contexts **[S]** (facts §1,
"Site contexts": 579 sites, some in two contexts, 588 in all), on the assumption **[E]** that each site runs once
per event.

| Kernel | Patterns | What it does | Sites | Proportion | Guest time | Bench peripheral |
|---|---|---|---|---|---|---|
| R1 `poll` | facts A | start, then poll a status bit until set, then a data write; a timeout counted in iterations | 102 + 88 = 190 | 190 / 588 = 32.3 % | with time: the iterations; without: one read | `BenchFlag` (`START`, `DELAY`, `STATUS`, `DATA`); without time `BenchFifo` `READY` |
| R2 `timebase` | facts B, R4's 64-bit keys | a wrap-safe read (value, status, value), a 64-bit composition, a busy wait until the up-counter passes a target | 29 | 29 / 588 = 4.9 % | yes; the checksum covers only that time never goes backwards | `BenchCounter` |
| R3 `status` | facts C, `event-scan` | reads status once and eight times, branches per set flag, clears with a W1C write; called as a function | 166 | 166 / 588 = 28.2 % | no: read after R1 saw the flag | `BenchFlag` `STATUS` (`AUX`) |
| R4 `items` | facts D, `item-handle` | per item, status read, pop or push, buffer pointer, count, and state in a `volatile` RAM handle | 85 | 85 / 588 = 14.5 % | no | `BenchFifo` `RX`, `TX`, `STATUS` with `READY` |
| R5 `writes` | facts E | an 8-bit bus by set and clear writes: data, strobe low, strobe high | 46 | 46 / 588 = 7.8 % | no | `BenchPort` `SETCLR` |
| R6 `config` | facts F, `register-config` | bursts of 12-30 writes and field RMWs at a base held in a pointer, alternating two instances | 72 | 72 / 588 = 12.2 % | no | both `BenchPort`s, `CFG0` to `CFG5` |

Working set: a 150 B handle and a 256 B buffer in RAM. The measured RTOS runs put 95 % of the register volume in
facts B (facts §2) against 4.9 % here: the [first weight that needs a run](#weights-that-need-runs).

## Weights that need runs
Ordered by how far a proportion moves. "On an505": whether the program can run on QEMU's `mps2-an505` with the
spike's plugin ([spikes/qemu-access-counts.md](../spikes/qemu-access-counts.md)). None of the pinned projects has an
`mps2-an505` board; "own program" means a program of the study built on the bench's `qemu-an505` runtime
(`tools/bench/build.py`).

| # | Weight | Moves | Program | On an505 |
|---|---|---|---|---|
| 1 | register accesses per event in steady state, and the time base's share | all of R1 to R6; B from 4.9 % toward the 95 % of the test images | Zephyr samples with a UART and timers on `mps2/an521/cpu0` (Zephyr has no an505 board), polls per event from `execs=on` | no: QEMU's `mps2-an521`, same plugin (to check); CMSDK peripherals, not STM32 |
| 2 | the share of call frames and context saves | **[M]** FreeRTOS 42.1 %, lwIP 9.1 %, nanopb 56.6 % of their accesses (`-Os`, newlib-nano; `-O2` 39.1, 8.1, 52.1 %; the full newlib 45.3, 17.0, 59.0 %); FreeRTOS at most 45.5 % with the exception stacking the plugin doesn't see (an upper bound: a tail-chained entry stacks nothing); S6 35.0 % to 35.1 %, S1 5.5 % to 6.2 %, S3 6.0 % to 6.4 %, S5 14.5 % to 13.2 %; then with ThreadX at .42 (Decisions 10) S6 34.3 %, S1 6.7 %, S3 6.6 %, S4 5.3 % | FreeRTOS's CM33 port with three tasks passing messages through two queues, lwIP's TCP echo over loopback, a nanopb message encoded and decoded; SP-relative sites from the disassembly, the port's switch code by function; `uv run --no-project python -I specs/planned/memory-access/study/runs/runs.py all freertos lwip nanopb` ([runs](runs/README.md)) | yes, own program; exception stacking added as an upper bound **[S]** |
| 3 | Mbed TLS's handshake against its bulk data | **[M]** the handshake 97.6 % of the accesses, 4 KB of AES-GCM 2.4 % (`-Os`; `-O2` 98.0 %); of the three kernels' accesses A4 2.3 %, A5 0.5 %, A6 97.2 %; A4 21.1 % to 18.2 %, A5 7.8 % to 7.2 %, A6 13.3 % to 16.7 % | a TLS 1.3 client and server in one image over two rings, ECDHE and ECDSA on P-256, AES-128-GCM, one handshake and 4 KB; `uv run --no-project python -I specs/planned/memory-access/study/runs/runs.py all mbedtls` ([runs](runs/README.md)) | yes, own program |
| 4 | the flight controllers' filter, matrix, and unpack rates | A3 (22.9 %), A2 (5.9 %), S1 and S5 by about ±6 points | PX4 or ArduPilot in flight | no: their boards only; stays **[E]** |
| 5 | CMSIS-DSP's FIR against FFT | A1 and A3 by about ±4 points | CMSIS-DSP's FIR and FFT examples | yes, own program |
| 6 | the copies: coreMQTT's front shift, FatFs's partial sectors | S7 by about ±4 points | coreMQTT over a memory transport; FatFs on a RAM disk | yes, own program |
| 7 | CMSIS-NN's share in an inference | A1 by about ±3 points | TFLM's keyword-spotting example | yes, own program |
| 8 | pool and heap walk lengths under traffic | S4 by about ±2 points | lwIP loopback traffic; FreeRTOS `heap_4` | yes, own program |
| 9 | Zephyr's logging share | S2 by about ±2 points | a Zephyr sample with logging on | no: `mps2-an521`, as row 1 |
| 10 | MicroPython's dispatch, allocation, and lookup split | inside S8 only | MicroPython's QEMU port | no: its boards are AN385, AN500, AN547 |
| 11 | ESP-IDF's share of fetches from RAM | none while `membench-code` copies `membench-system` whole | an interrupt-heavy ESP-IDF program | no: Xtensa or RISC-V |

## What bears on the fast path
For feature 7; none of it shapes a kernel.
- **One site, several targets:** H12's function stores to RAM or to registers by its argument; ESP reads a register
  whose address comes from RAM; Cube reaches every instance of a peripheral through one site and a base in the handle
  (`register-config`); `memcpy` and `memset` sites read flash or RAM (H13 copies strings from flash, L6, MCUboot's
  reads); CMSIS-NN's loads reach flash weights and RAM activations from one function.
- **Code written then run:** pico writes interrupt-chain slots and copies boot2 before calling it (H14); a slot's
  literal load reads code in RAM. MicroPython's native emitter and Zephyr's loadable extensions were not read.
- **Code in RAM:** while flash is being erased no fetch or literal load may go to flash (H15); a fetch path that
  touches flash then is wrong. Whole images run from RAM (R19).
- **Stores to flash addresses:** they are not errors and change later loads (H17, L7); code translated from flash
  meets a write into flash.
- **Width and effects on registers:** a narrower store than the register is not a masked word store (H5); an
  exclusive pair targets a register (H7); one register sits at four addresses (H8); reads claim a lock or clear an
  index (H7, H21); a read only orders a write (H20).
- **Unaligned on purpose:** word accesses at 2 mod 4 and at any byte (P6, MT2, NN3, H4) cross word boundaries and can
  cross a region's end; Embassy mixes byte and word exclusives on one word (R13).
- **Long runs on one site:** polls of one register with one value (facts A), time-base triples (B), and the byte
  loops of copies through a `volatile` pointer (FF4).
- **Cycle assumptions:** pico reads the divider after 8 cycles (H18); NXP's watchdog sequence has a window in bus
  clocks (H15); ESP's lock times out in CPU cycles (H7).
- **Measurement:** the plugin does not see exception stacking or vector fetches (spike §2); counts of `context-save`
  on interrupts need them added.
- **How SAFIREFUZZ makes accesses cheap** (`usenix-sec23-seidel-safirefuzz`): it runs Cortex-M firmware as a Linux
  process on an AArch32 core, up to 690 times HALucinator's throughput and 147 times Fuzzware's (§1, p. 3).
  - Memory: it maps the device's layout at the same addresses in the process, the image at 0 and RAM at
    `0x20000000`, so a load or store runs natively with no dispatch; it names the SoftMMU dispatch of QEMU-based
    rehosting a roadblock (§3 R2, p. 4; §4.1, pp. 4-5; Figure 2, p. 8). Unmapped accesses fault through the host
    MMU and guard pages (§6, p. 12).
  - Literal pools: a PC-relative load becomes an absolute load from the original image, since the rewritten
    blocks live elsewhere (§5.1 "Memory Accesses", p. 7). Most other instructions run unchanged (§4.2, p. 5).
  - Peripherals: no register access is modeled. It hooks HAL functions (high-level emulation), so firmware never
    reaches MMIO; entering a hook costs five instructions (§4.4, pp. 5-6). STM32 targets need 18 generic HAL
    functions, at most 10 each (§7, p. 13). Interrupts fire after a count of indirect calls (§4.5, p. 6; §5.1,
    p. 7).
  - Code: blocks are rewritten once, cached, and chained by patching the jump back into the engine; a jump table
    load is resolved by overwriting the table entry in memory (§4.2, p. 5; §5.1, p. 7).
  - What carries over and what does not: the flat mapping of RAM and flash at fixed host offsets is the cheap
    path for the data benchmarks. Its peripheral path does not carry over: hooking the HAL skips the register
    accesses `membench-registers` measures, and firmware without a HAL, or with the patterns of facts A to F
    inline, has nothing to hook. Overwriting a jump table changes data the firmware can read, and the paper does
    not say how a store into the image reaches rewritten code; `code-in-ram` and `flash-stores` above need both.

## Decisions
The human's, 2026-12-02, on this draft's nine open questions:
1. Each of the 29 programs gets one vote; deployment figures exist only for RTOSes.
2. A pattern of one project counts at a quarter of that project's accesses in its main use.
3. Four benchmarks: `membench-system` and `membench-arrays` in place of `membench-data`, both on today's translator
   in feature 2; `membench-code` is `membench-system` linked to RAM; `membench-registers`. Each part is one ELF per
   kernel, `membench-<part>-<kernel>`, and one mix of its kernels in these proportions, `membench-<part>`.
4. `membench-code` has no write into code: `code-written` is pico's alone. Feature 5's oracle tests keep the behavior.
5. `ram-flag-poll` stays out of this milestone, since it needs an interrupt to end; it goes to the milestone that
   brings interrupts.
6. Runs 2 and 3 of [Weights that need runs](#weights-that-need-runs) come before the kernels are frozen; run 1 waits
   for feature 6, which brings `membench-registers`; the others stay **[E]**.
7. Mbed TLS, FatFs, and LittleFS are stacks, as the design note's table has them.
8. The main uses: Mbed TLS one handshake and a few KB, MCUboot a normal boot with RSA-2048, LVGL its default build.
9. The prior work is read, cited in this report, and pinned in `sources/manifest.toml` before the human agrees it.
10. ThreadX's share of `calls` is FreeRTOS's measured .42, not the estimate .60 that measurement contradicts.
11. Copies and fills in every kernel are loops of the kernel's own, never a C library routine: run 2 showed that the
    C library decides a program's copies (newlib-nano's byte loop was 63 % of lwIP's accesses).
12. The report is agreed (2026-12-02).
