# Study: rtos

Status: reader's notes, input to the report.

Read only, nothing built or run. Paths are relative to each project's root at the commit given (Zephyr's root is the
`zephyr/` directory of its cache tree). The fact base is [facts/firmware.md](../../../facts/firmware.md), cited as
"facts §n".

| Suite | Commit | Subsystems read |
|---|---|---|
| freertos-kernel | 89592801dd8b73329a7583719b7e3567b50910e5 (V11.3.3) | `queue.c`, `stream_buffer.c`, `list.c`, `portable/MemMang/heap_4.c`; what they call: `tasks.c` (tick, task selection, stack check), `include/list.h`, `include/stack_macros.h`, `portable/GCC/ARM_CM33_NTZ/non_secure/portasm.c` |
| threadx | b2868c3d2849aab95d04cedcf8885d3f81798c86 (v6.5.2.202603b) | `common/src/tx_block_*`, `tx_byte_*`, `tx_queue_*`, `common/inc/tx_queue.h`; `ports/cortex_m33/gnu/src/tx_thread_schedule.S`, `tx_timer_interrupt.S` |
| nuttx | 2b5c0de5e933281c209f954a63b99cf10c132346 (13.1.0) | `drivers/serial/serial.c`, `serial_io.c`, `drivers/pipes/pipe_common.c`, `libs/libc/misc/lib_circbuf.c`, `drivers/syslog/ramlog.c`, `drivers/mtd/ftl.c`; `fs/vfs/fs_read.c`, `fs/inode/fs_inodesearch.c`, `fs/inode/fs_files.c`, `fs/fat/fs_fat32util.c`; `mm/mm_heap/mm_malloc.c`, `sched/sched/sched_addreadytorun.c`, `arch/arm/src/armv8-m/arm_exception.S` |
| zephyr | dccb09599635bdff17633fa7e9dab014b91dce90 (v4.4.2) | `lib/net_buf/buf.c`, `buf_simple.c`, `lib/utils/ring_buffer.c`, `kernel/msg_q.c`, `subsys/logging/log_msg.c`, `log_core.c`, `log_output.c`, `lib/os/mpsc_pbuf.c`, `lib/os/cbprintf_complete.c`; what they call: `kernel/mem_slab.c`, `lib/heap/heap.{c,h}`, `kernel/timeout.c`, `kernel/include/priority_q.h`, `arch/arm/core/cortex_m/swap_helper.S`, `drivers/serial/uart_stm32.c`, `include/zephyr/sys/byteorder.h` |
| embassy | abf0a528ba34f8d4ef38c4c2539e333453395500 | `embassy-executor/src/raw/{mod,run_queue,state_atomics_arm}.rs`, `embassy-sync/src/{channel,pipe}.rs`, `embassy-hal-internal/src/atomic_ring_buffer.rs`, `embassy-time-queue-utils/src/queue_integrated.rs`, `embassy-stm32/src/usart/buffered.rs`, `embassy-stm32/src/dma/ringbuffer/mod.rs`, `tests/stm32/build.rs`, `tests/link_ram_cortex_m.x` |

## Patterns

### R1 Fixed-size message ring, copy in and copy out
A queue of N items of one size in a RAM array: the sender copies the item in at a write pointer, the receiver copies
it out at a read pointer, each pointer wraps at the end.
- **Where:** freertos-kernel `queue.c:2395-2476` (memcpy at 2425, 2439), `:2478-2496`; zephyr `kernel/msg_q.c:189-193`,
  `:315`; threadx `common/src/tx_queue_send.c:134-148` with `common/inc/tx_queue.h:84-92`; embassy
  `embassy-sync/src/channel.rs:687-800` (a `heapless::Deque` under a mutex).
- **Accesses:** RAM. The item copy: FreeRTOS and Zephyr call `memcpy` of the item size (any size, byte-aligned
  buffer; word copies when size and pointers allow, else bytes); ThreadX copies 32-bit words one by one, 1 to 16 words
  (`TX_QUEUE_MESSAGE_MAX_SIZE`, `tx_api.h:279`); Embassy moves `T` by value (word or multi-register copies for
  larger `T`, by the compiler). Around it, 5-10 word accesses to the queue header: read count and length, read and
  write the write pointer, compare with the end, read-modify-write the count. Sequential within the item; the item
  slot advances by the item size per message.
- **Weight:** [S] per message: item size bytes copied twice (in and out) plus about 10-20 header word accesses. When a
  receiver is already waiting, FreeRTOS still goes through the ring; Zephyr and ThreadX copy straight into the waiting
  thread's buffer (`msg_q.c:175`, `tx_queue_send.c:222`), once instead of twice. Messages per second need [M]: set by
  the application.
- **Time:** the send and receive take a timeout in ticks; the copy itself does not depend on time.
- **Working set:** N x item size plus a 40-80 byte header; typical items 4-32 bytes [E].
- **Notes:** ThreadX's word loop is a macro unless `TX_MISRA_ENABLE` (then a call, `tx_api.h:1961`). FreeRTOS "send
  to front" writes before the read pointer and moves it backwards (`queue.c:2439-2445`).

### R2 Byte ring with a two-part copy at the wrap
A byte buffer with head and tail indices: a write of n bytes copies up to the end of the buffer, then the rest from
the start; a read does the same.
- **Where:** freertos-kernel `stream_buffer.c:1488-1530` (write), `:1534-1570` (read); zephyr
  `lib/utils/ring_buffer.c:53-96` (put/get loop over `ring_buf_area_claim` `:12-29`); nuttx
  `libs/libc/misc/lib_circbuf.c:451-479` (used by `drivers/pipes/pipe_common.c:480,575`),
  `drivers/serial/serial.c:274-313`;
  embassy `embassy-sync/src/pipe.rs:301,355`, `embassy-hal-internal/src/atomic_ring_buffer.rs:202-213`.
- **Accesses:** RAM, bytes, sequential, two runs per operation at the wrap; `memcpy` (word copies inside when both
  pointers agree in alignment, bytes otherwise: the ring index is any byte). Header: 4-6 word reads and 1-2 word
  writes (head, tail, size). FreeRTOS message buffers write a 4-byte length (`size_t`) into the ring at any byte
  offset before each message (`stream_buffer.c:1036`), a 4-byte copy unaligned on purpose. Zephyr's item mode writes a
  32-bit header word per item (`ring_buffer.c:133-176`).
- **Weight:** [S] per operation, n bytes plus about 6-10 word accesses. Per character where a UART ISR feeds it (R3).
- **Time:** none in the copy; the blocking callers take tick timeouts.
- **Working set:** the buffer: NuttX pipes 1024 bytes default (`drivers/pipes/Kconfig:21-24`), serial buffers per
  board (typically 256-1024 [E]); Zephyr and Embassy sized by the application.
- **Notes:** NuttX indexes with `head % size` (`lib_circbuf.c:466`), a division per call; Zephyr with free-running
  indices less a base. Embassy's DMA ring finds the write position from the DMA remaining-count register
  (`embassy-stm32/src/dma/ringbuffer/mod.rs:66`): facts §1, pattern B.

### R3 Per-character interrupt into a byte ring
A UART interrupt reads status, reads one data byte, stores it at the ring's head and advances the head; the TX side
takes one byte from the tail and writes the data register, per character.
- **Where:** nuttx `drivers/serial/serial_io.c:57-110` (`uart_xmitchars`, one byte per `uart_send` unless the lower
  half has `sendbuf`), `:154` (`uart_recvchars`); embassy `embassy-stm32/src/usart/buffered.rs:35-53` (RX),
  `:147` (TX); zephyr: UART drivers' interrupt callbacks feeding `ring_buf_put` (not traced to one site).
- **Accesses:** per character: the register reads and writes are facts §1 patterns C and D; in RAM one byte store or
  load at a moving index and 2-4 word reads plus one write of head or tail and size.
- **Weight:** [S] per character: one byte and about 4-6 word accesses in RAM, besides the 2-3 register accesses.
- **Time:** at the line rate (11 520 characters per second at 115 200 baud).
- **Working set:** the ring (R2) and a 20-40 byte device structure.
- **Notes:** NuttX's write path also translates each `\n` to `\r\n` character by character
  (`serial.c:1690`), a byte read and compare per character written.

### R4 Intrusive doubly-linked list: insert, remove, sorted insert by walking
Kernel objects carry list nodes; removing unlinks with four pointer writes, a sorted insert walks the list reading a
key at a fixed offset in each node until it passes the new key.
- **Where:** freertos-kernel `list.c:105-132` (insert at end), `:139-215` (sorted insert, loop at `:192`),
  `:217-246` (remove), used for ready, delayed, and event lists (`tasks.c:5423`, `:8739-8782`); zephyr
  `kernel/include/priority_q.h:113` (ready queue by priority), `kernel/timeout.c:120-131` (delta-time list);
  nuttx `sched/sched/sched_addreadytorun.c:177` (ready list sorted by priority); threadx: suspension lists
  (circular, by FIFO, in `tx_queue_send.c` and friends); embassy
  `embassy-time-queue-utils/src/queue_integrated.rs:128-140`
  (singly-linked timer list, walked whole on every expiry).
- **Accesses:** RAM, 32-bit words. Remove: 2 loads, 4-6 stores to three different nodes (scattered). Sorted insert:
  per step one pointer load and one key load from the next node (pointer chasing), then 4 stores. Zephyr's timeout
  keys are 64-bit (`k_ticks_t`), read and written as word pairs, and each walked node's key is decremented on insert
  (`timeout.c:122-127`, read-modify-write). Embassy's timer key is a `u64` too.
- **Weight:** [S] per block, unblock, or timeout: one remove and one insert, about 10-15 accesses, plus 2 per node
  walked; the walk length is the number of waiting tasks of earlier key, needs [M] (bounded by the task count, 5-20
  in typical applications [E]).
- **Time:** the sorted keys of delayed and timeout lists are wake-up times; the walk length depends on how many
  timeouts are pending.
- **Working set:** 20 bytes per FreeRTOS list item (value, next, previous, owner, container), 8 per Zephyr node, plus
  the key; a few hundred bytes over a typical task set [E].

### R5 Tick processing: count, then check the head of the wake-up list
A periodic timer interrupt increments a tick counter and compares it with the earliest wake-up time; only when due
does it remove tasks from the delayed list (R4) and add them to the ready list.
- **Where:** freertos-kernel `tasks.c:4831-4960`; threadx `ports/cortex_m33/gnu/src/tx_timer_interrupt.S:77-153`
  (32-slot timer wheel `_tx_timer_list`, `common/inc/tx_timer.h:49,95`: one pointer advance and one slot load per
  tick); zephyr `kernel/timeout.c` (`sys_clock_announce`, tickless: runs per programmed expiry, not per tick).
- **Accesses:** RAM: 3-6 word loads and 1-2 stores per tick when nothing is due (tick count RMW, next-unblock time,
  scheduler-suspended flag; ThreadX wheel pointer and slot). When due: R4's remove plus insert per task woken.
- **Weight:** [S] per tick: about 5-8 accesses; 1 000 ticks per second at the usual `configTICK_RATE_HZ` [E].
- **Time:** yes, by definition: the rate is the tick rate.
- **Working set:** under 64 bytes, plus the ThreadX wheel of 128 bytes.

### R6 Highest-priority ready task: scan an array of list heads
The scheduler finds the next task by scanning an array of per-priority list heads downward from a recorded top
priority, then follows the chosen list's index to the next item.
- **Where:** freertos-kernel `tasks.c:197-212` (generic form) and `:238-246` (count-leading-zeros form,
  `configUSE_PORT_OPTIMISED_TASK_SELECTION`), `include/list.h:286-297`.
- **Accesses:** RAM: generic form, one word load per priority level scanned at a 20-byte stride (strided), then 3-4
  dependent pointer loads (index, next, owner); the optimised form replaces the scan by one bitmap word load.
- **Weight:** [S] per context switch: 1 + (levels scanned) loads plus about 4; levels up to `configMAX_PRIORITIES`.
- **Time:** no.
- **Working set:** `configMAX_PRIORITIES` x 20 bytes.
- **Notes:** Zephyr's simple ready queue takes the head of one sorted list (R4); ThreadX keeps a priority bitmap.

### R7 Context save and restore by multiple-register transfers
On a task switch the handler stores the callee-saved registers (and, if the task used the FPU, s16-s31) with one
store-multiple and loads the next task's with one load-multiple, besides the hardware's exception frame.
- **Where:** freertos-kernel `portable/GCC/ARM_CM33_NTZ/non_secure/portasm.c:418-502` (`stmdb r0!, {r2-r11}`,
  `vstmdbeq r0!, {s16-s31}`, `ldmia r0!, {r2-r11}`); threadx `ports/cortex_m33/gnu/src/tx_thread_schedule.S:149-157`,
  `:244-251`; zephyr `arch/arm/core/cortex_m/swap_helper.S:95,107,339` (into the thread structure, not the stack);
  nuttx `arch/arm/src/armv8-m/arm_exception.S:169-180`, `:226-237` (on every interrupt, `exception_common`).
- **Accesses:** to the task stack (Zephyr: the thread object): one store-multiple of 9-10 words and one load-multiple
  of 9-10 words, plus 16 words each way with FP context; the hardware pushes and pops 8 words (26 with FP) per
  exception. Sequential, word-aligned, descending on store.
- **Weight:** [S] per switch about 20 words (no FP) to 52 words (FP) in software and 16-52 by hardware. NuttX saves
  the full set on every interrupt entry whether or not it switches: per interrupt, 12 words stored and loaded
  (`{r2-r12,r14}`) plus FP.
- **Time:** switches follow ticks and events.
- **Working set:** 40-136 bytes per task's saved context.

### R8 Stack fill and guard-word checks
At task creation the stack is filled with a known byte; on every switch the kernel reads the lowest words of the
outgoing stack and compares them with the fill.
- **Where:** freertos-kernel `tasks.c:1835` (memset 0xa5), `include/stack_macros.h:101-118` (4 words read per switch,
  `configCHECK_FOR_STACK_OVERFLOW > 1`), `tasks.c:6474` (high-water mark: byte loop up the stack); threadx
  `common/src/tx_thread_create.c:123` (fill 0xEF); zephyr `kernel/thread.c:333`, `kernel/sched.c:912`
  (`CONFIG_STACK_SENTINEL`).
- **Accesses:** fill: sequential word or byte stores over the whole stack, once per task; check: 4 word loads at the
  stack's low end per switch (a line far from the active top of stack); high-water scan: byte loads until the fill
  ends.
- **Weight:** [S] fill: stack size once; check: 4 loads per switch, only with the option set.
- **Time:** no.
- **Working set:** the stacks (256 bytes to a few KB each [E]); the check touches 16 bytes per task.

### R9 Fixed-block pool: free list threaded through the free blocks
Free blocks of one size hold the pointer to the next free block in their first word; allocation pops the head,
release pushes the block back.
- **Where:** threadx `common/src/tx_block_allocate.c:151-163`, `tx_block_release.c:87-90,183-186` (the word before each
  block holds the pool pointer while allocated); zephyr `kernel/mem_slab.c:104-131,235-250`, and
  `lib/net_buf/buf.c:286-329`
  (free buffers in a LIFO, `k_lifo_get`).
- **Accesses:** RAM, words: alloc 2 dependent loads (head, then the head block's next) and 1-2 stores; release 1-2
  loads and 2 stores. The block addresses are whatever was freed last, so accesses land in different blocks.
- **Weight:** [S] per allocation and release: 3-5 word accesses each. Per packet or per message where the
  application uses pools for them (net_buf per packet).
- **Time:** the allocating call takes a timeout.
- **Working set:** one word per block touched; pools of 4-64 blocks [E].

### R10 Variable-size heap: first-fit walk, split, coalesce
Free blocks carry a header (size and next pointer); allocation walks the free list until a block is large enough and
splits it; release inserts the block in address order and merges with its neighbors.
- **Where:** freertos-kernel `portable/MemMang/heap_4.c:173-350` (walk at `:248-251`), `:504-560` (address-ordered
  insert, walk at `:511`); threadx `common/src/tx_byte_pool_search.c:76-343` (walks every block, free or not, merging
  free neighbors as it goes); zephyr `lib/heap/heap.c:358-410` (size buckets, at most `CONFIG_SYS_HEAP_ALLOC_LOOPS` = 3
  tries, then a bitmap of non-empty buckets), `lib/heap/heap.h:130-141`; nuttx `mm/mm_heap/mm_malloc.c:219-226` (size
  classes, walk within a class).
- **Accesses:** RAM, pointer chasing over block headers spread through the heap: per block visited a size load and a
  next-pointer load; split and merge write 2-4 header words. FreeRTOS keeps the allocated flag in the size word's top
  bit (`heap_4.c:80-84`, read-modify-write). Zephyr's chunk headers are 16-bit fields for heaps under 256 KB and
  32-bit otherwise (`heap.h:136-140`): halfword loads and stores into 8-byte units. ThreadX re-enables and disables
  interrupts between every block visited (`tx_byte_pool_search.c:247-249`).
- **Weight:** [S] per call: 2 loads per block visited plus about 6-10; blocks visited needs [M] (fragmentation,
  unbounded in FreeRTOS and ThreadX; at most 3 plus one bitmap in Zephyr).
- **Time:** no (ThreadX's allocate takes a timeout when it suspends).
- **Working set:** headers only, 8 bytes per block, spread over the heap (whole RAM region of the heap).
- **Notes:** many RTOS applications allocate only at start-up [E]; then this is start-up only.

### R11 Multi-byte fields assembled byte by byte at any offset
Protocol and on-disk fields are written and read one byte at a time, shifted and or-ed, because their offset in the
buffer is not aligned.
- **Where:** zephyr `lib/net_buf/buf_simple.c:88-170` (`add_le16` to `add_be64`), `:193-335` (`remove_*`),
  `include/zephyr/sys/byteorder.h:412-446,593`; nuttx `fs/fat/fs_fat32util.c:281-340` (comment `:297-300`: "the
  address may be unaligned").
- **Accesses:** RAM byte loads or stores, sequential, 2-8 per field, at any byte offset; the buffer pointer and length
  are read and updated per field (2-3 word accesses).
- **Weight:** [S] per field per packet or directory entry; a header of 10-20 fields is 30-80 byte accesses [E].
- **Time:** no.
- **Working set:** the packet's header bytes.
- **Notes:** the compiler may merge the byte accesses into one unaligned halfword or word access on Armv8-M Mainline
  (which allows it); whether it does depends on the compiler and flags.

### R12 Reference-counted packet buffer with a fragment chain
A buffer descriptor (data pointer, length, size, reference count, next fragment) points into a separate data block;
code adjusts the data pointer and length to reserve, push, and pull headers, and walks the fragment chain to copy
the whole packet out.
- **Where:** zephyr `lib/net_buf/buf.c:258-370` (allocate), `:447-500` (release, walks `frags`), `:650-690`
  (`net_buf_linearize`, copy across fragments), `buf_simple.c:56-75,337-355` (add and push).
- **Accesses:** RAM: descriptor word loads and stores (data pointer, len) per add or pull; the reference count is
  decremented atomically (R13) on a word that shares its bytes with flags and pool id (`buf.c:466`); linearize does a
  `memcpy` per fragment, sequential.
- **Weight:** [S] per packet: allocate and free (R9), 2-4 descriptor accesses per header added or removed, one copy of
  the payload where it is linearized.
- **Time:** allocation takes a timeout.
- **Working set:** per buffer a 20-30 byte descriptor plus its data block (sizes set per pool, often 64-1500 bytes
  [E]).

### R13 Atomic read-modify-write by exclusive load and store
Counters, flags, and list heads shared with interrupts are updated with an exclusive load, a modify, and an exclusive
store, retried if the store fails.
- **Where:** zephyr `lib/net_buf/buf.c:466` (`atomic_dec` on the reference count), `subsys/logging/log_output.c:111`
  (`atomic_inc` per output character); embassy `embassy-executor/src/raw/state_atomics_arm.rs:20-81` (four
  `AtomicBool` bytes also viewed as one `AtomicU32`: byte-wide swap and word-wide compare-exchange on the same word),
  `embassy-executor/src/raw/run_queue.rs:73-79,106` (push and take-all on an atomic list head).
- **Accesses:** RAM, word or byte exclusive load then exclusive store to the same address; on one core the retry
  almost never runs [E]. Embassy mixes byte and word exclusive accesses on one word.
- **Weight:** [S] per event: one pair per reference change, per wake, per formatted log character (Zephyr).
- **Time:** no.
- **Working set:** one word each.
- **Notes:** FreeRTOS and ThreadX use interrupt masking (a counter read-modify-write in RAM and a mask register
  write) instead; NuttX on one core likewise [E].

### R14 Deferred logging: package words, then format from flash later
A log call writes a header and the format string's address and the arguments as 32-bit words into a shared word
ring; a log thread later claims the message, reads the format string from flash byte by byte, and emits characters
one at a time to the backend.
- **Where:** zephyr `subsys/logging/log_msg.c:96-131` (package words), `lib/os/mpsc_pbuf.c:341,415,536` (allocate,
  commit, claim in a word ring), `subsys/logging/log_core.c:578`, `lib/os/cbprintf_complete.c:1407` (format loop),
  `subsys/logging/log_output.c:93-114` (per character), `subsys/logging/backends/Kconfig.uart:19-22` (1-byte backend
  buffer by default: one `poll_out` per character); nuttx `drivers/syslog/ramlog.c:327-331` (characters into a RAM
  ring, read back with a two-part copy `:573-574`).
- **Accesses:** producer: 4-8 word stores into the ring and 4-8 index word accesses. Consumer: sequential byte loads
  from the format string in flash, word loads of the arguments, digit conversion on the stack, one byte store and one
  atomic increment per output character, then a register poll per character in the UART backend (facts §1, A and D).
- **Weight:** [S] per log call: about 15 word accesses to package; format string length byte loads from flash and
  2-4 accesses per output character to format. Log calls per second need [M]: set by the application and log level.
- **Time:** none to package; output is paced by the UART when the backend polls.
- **Working set:** the log ring, 1024 bytes by default (`subsys/logging/Kconfig.processing:121-124`); the format
  strings in flash.

### R15 Constant driver tables in flash, read per call
A device is a constant structure in flash holding pointers to its configuration (also in flash), its RAM state, and a
table of operations; each driver call loads the table, then the function pointer, then the configuration's register
base.
- **Where:** zephyr `include/zephyr/device.h:517-521`, `include/zephyr/drivers/uart/uart_internal.h:182-187`,
  `drivers/serial/uart_stm32.c:220-221` and `:2715` (`static const` configuration); nuttx
  `include/nuttx/serial/serial.h:88-90,380` (`dev->ops->send` per character), `fs/vfs/fs_read.c:104`
  (`inode->u.i_ops->read`).
- **Accesses:** flash word loads, 2-4 dependent (pointer chasing) per call, before the register access.
- **Weight:** [S] per driver call; per character where the driver is called per character (R3, R14).
- **Time:** no.
- **Working set:** tens of bytes per device in flash.
- **Notes:** Embassy dispatches statically (generics), so its drivers mostly load register addresses as constants
  (facts §1, "Constant vs run-time address").

### R16 Name lookup and descriptor tables in the file layer
Opening a path walks the inode tree, comparing each path segment with sibling names byte by byte; each read or write
maps the file descriptor to its file structure through a two-level table.
- **Where:** nuttx `fs/inode/fs_inodesearch.c:469-495,616` (siblings `i_peer`, children `i_child`), `:776` (name
  compare); `fs/inode/fs_files.c:215-216` (`fd / CONFIG_NFILE_DESCRIPTORS_PER_BLOCK`, default 8,
  `sched/Kconfig:1390-1392`).
- **Accesses:** RAM: open walks nodes by pointer and compares bytes of names (sequential within a name); per read or
  write 3-4 dependent word loads to reach the file and its inode's operations (then R15).
- **Weight:** [S] per open: nodes visited x (name length + 2); per I/O call about 4-6 loads.
- **Time:** no.
- **Working set:** the inode tree, a few hundred bytes to a few KB [E].

### R17 Read-modify-write of a whole erase block in a RAM buffer
To change part of a flash erase block, the driver reads the whole block into a RAM buffer, erases it, copies the new
data into the buffer, and writes the buffer back.
- **Where:** nuttx `drivers/mtd/ftl.c:499-503` (buffer of `erasesize`), `:640-680` (read, erase, memcpy, write);
  `fs/fat/fs_fat32util.c:1843` (one sector buffer, `fs/fat/fs_fat32.h:880-894`).
- **Accesses:** RAM sequential: the erase block is written by the flash read (a loop or DMA), the user data copied in,
  and the whole buffer read out to the flash write; the flash side is register and memory-window work (facts §1,
  A, D, K).
- **Weight:** [S] per partial-block write: 2-3 x erase size bytes (2-8 KB on STM32U5 pages, up to 128 KB on other
  parts [E]).
- **Time:** the erase and program polls wait on flash status (facts §1, A).
- **Working set:** one erase block in RAM.

### R18 Async tasks: state machines in static memory, polled through a function pointer
Each task's future lives in a static slot; the executor takes the whole list of woken tasks at once and calls each
task's poll function, which reads the future's state number and the variables it keeps across waits from that slot.
- **Where:** embassy `embassy-executor/src/raw/mod.rs:109-120` (task header), `:270-291` (poll), `:487-498` (executor
  loop), `run_queue.rs:99-111`.
- **Accesses:** RAM: per wake an atomic push (R13); per poll 3-5 header word loads, an indirect call, a byte or word
  load of the state number, and loads and stores of the kept variables in the static slot, not on the stack; one copy
  of the whole future into its slot at spawn.
- **Weight:** [S] per wake and poll: about 10 accesses besides the task's own work.
- **Time:** wakes come from interrupts and the timer queue (R4).
- **Working set:** per task its future's size (tens of bytes to a few KB [E]), in `.bss`.
- **Notes:** stacks stay shallow: one stack for all tasks, and a poll returns at each wait.

### R19 Code and constant tables run from RAM
The whole program image, its instructions and its literal pools and constant tables, is linked into SRAM and runs
from there.
- **Where:** embassy `tests/stm32/build.rs:11-46` (`link_ram.x` for every test binary except chips with too little
  RAM), `tests/link_ram_cortex_m.x:3,74-99`.
- **Accesses:** instruction fetches and constant loads from SRAM instead of flash; ordinary data accesses unchanged.
- **Weight:** [S] all fetches and constant loads of the Embassy STM32 test images, including the U585 ones
  (`tests/stm32/Cargo.toml:32,423`).
- **Time:** no.
- **Working set:** the image size.
- **Notes:** a property of the corpus's Embassy images (facts §5, "images linked to RAM"), not of Embassy in
  production, which runs from flash.

### R20 Call frames: register pushes and pops, shallow locals
Every non-leaf call pushes the callee-saved registers it uses and the return address and pops them on return; kernel
paths are 3-6 calls deep with few local arrays.
- **Where:** all five; e.g. freertos-kernel `xQueueGenericSend` (`queue.c:949`) to `prvCopyDataToQueue` to `memcpy`;
  zephyr log call to `z_log_msg_simple_create` to `z_log_msg_alloc` to `mpsc_pbuf_alloc`; the formatter in
  `cbprintf_complete.c` keeps a conversion buffer on the stack.
- **Accesses:** the stack: one store-multiple of 2-9 words per call and one load-multiple per return, descending,
  word-aligned; locals at small offsets from the stack pointer.
- **Weight:** [E] per kernel API call 3-6 frames of 3-8 words each, so 20-50 stack words pushed and popped; the
  share of all accesses needs [M].
- **Time:** no.
- **Working set:** the active top of one stack, under 512 bytes per path [E].

## Properties that distinguish these accesses
- **Pointer chasing over small scattered nodes** (R4, R6, R9, R10, R15, R16, R18): dependent loads whose address
  comes from the previous load, nodes 8-24 bytes, spread over kernel objects.
- **Short copies of run-time size and alignment** (R1, R2, R12, R17): `memcpy` of 4-32 bytes per message, split in
  two at a wrap; the alignment of the ring position is arbitrary.
- **Byte accesses at arbitrary offsets** (R2 message lengths, R3, R11, R14): byte loads and stores into packets and
  rings, and some multi-byte values unaligned on purpose.
- **Multiple-register transfers** (R7, R20): blocks of 8-26 words to and from stacks per switch, interrupt, and call.
- **Read-modify-write of header words** (R1, R2, R5, R10, R13): counts, indices, and flags, often under an interrupt
  mask or with exclusive load and store; mixed widths on one word in Embassy.
- **64-bit time values** (R4 in Zephyr and Embassy): keys read and written as word pairs.
- **Constant loads from flash in the access chain** (R14 format strings, R15 tables), and in the Embassy corpus images
  everything from RAM instead (R19).
- **Per-event, not per-time,** for nearly all: per message, character, packet, switch; only the tick (R5) and
  timeouts depend on time.

## Patterns significant in one project alone
- **R19 (code in RAM), Embassy:** every fetch and constant load of the Embassy corpus images; a whole-image property,
  so it weighs as much as all of that project's code.
- **R7's per-interrupt full save, NuttX:** 12-28 words stored and loaded on every interrupt, not only on switches; on an
  interrupt-heavy NuttX image it is a large share of the stack traffic [E].
- **R14 deferred logging, Zephyr:** where logging is on, a log call costs tens to hundreds of accesses (format bytes
  from flash, per-character atomics and polls), likely more than the kernel work around it [E]; needs [M] for the
  share.
- **R18 static future state, Embassy:** task variables live in static memory, not on stacks; it replaces R7 and much
  of R20 there.

## Not read, or left out
- FreeRTOS `event_groups.c`, `timers.c`, task notifications; ThreadX `tx_event_flags_*`, `tx_mutex_*`, `tx_timer_*`
  beyond the tick; Zephyr networking stacks above `net_buf`; NuttX network, block drivers other than FTL, filesystems
  other than the VFS and FAT helpers; Embassy `embassy-net`, `embassy-usb`, and drivers other than the buffered UART
  and the DMA ring. None is in the rows.
- Zephyr UART interrupt drivers feeding `ring_buf` were not traced to one site (R3).
- No weight is measured; every rate per second needs a run.
