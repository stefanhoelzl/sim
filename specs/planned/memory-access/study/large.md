# Study: large

Status: reader's notes, input to the report

Marks as in [firmware-profile.md](../firmware-profile.md#weights): **[S]** bounded by source, **[E]** estimate with
its derivation, "needs [M]" where neither bounds it. Paths are relative to each project's tree at its pin. ArduPilot
is GPL-3.0-or-later: read only, its entries describe what the code does in this file's words and quote nothing.

| Suite | Commit | Subsystems read |
|---|---|---|
| mcuboot | 725d63c9d5bc1bb572d802e7a768daf504186daf (v2.5.0) | `boot/bootutil/src` (image hash, TLV walk, copy and swap, status scan, encryption); Zephyr's STM32U5 flash write it calls |
| px4 | 935addf1d6bec6e955b155494a52e7eb4b750eb3 (v1.18.0) | `src/drivers/imu/invensense/icm42688p`, `platforms/common/uORB`, `src/modules/ekf2/EKF`, `src/lib/ringbuffer`, the gyro filter chain the FIFO feeds (`src/modules/sensors/vehicle_angular_velocity`, `src/lib/mathlib/math/filter`) |
| ardupilot | d9c5097c3d8333435712ffed86bca8ce00c4bb46 (Copter-4.7.3) | `libraries/AP_InertialSensor` (Invensense backend), `libraries/AP_NavEKF3`, `libraries/AP_NavEKF/EKF_Buffer.*`, `libraries/AP_HAL_ChibiOS` (bounce buffers, heap) |
| tf-m | 0b40d7806136baadf489febf8e2f91bf87aca63d (TF-Mv2.3.1) | `secure_fw/spm/core` (call path, pools, lists, scheduler, Armv8-M context switch, loader, stack watermark), `secure_fw/partitions/internal_trusted_storage`, `platform/ext/common/tfm_hal_isolation_v8m.c` |
| micropython | 0fd6c573ea815774668bbb16b8e197c8822368b2 (v1.29.0) | `py/gc.c`, `py/vm.c`, `py/obj.c`, and what they call: `py/map.c`, `py/qstr.c`, `py/objfun.c`, `py/objlist.c`, `py/nlrthumb.c`, `shared/runtime/gchelper_*`, `ports/stm32/gccollect.c` |
| zmk | edf5c0814fd3ea202e43aad2d68fd32e882a518c (v0.3.0) | `app/module/drivers/kscan` (matrix), `app/module/lib/zmk_debounce`, `app/src/matrix_transform.c`, `app/src/hid.c`, `app/src/keymap.c` |

Not read: the crypto these projects call (Mbed TLS, tinycrypt: SHA-256, AES, bignums) belongs to the stacks group;
the RTOS layers under them (NuttX, ChibiOS, Zephyr) to the RTOS group.

## Patterns

### L1 Bytecode dispatch loop
Fetches one opcode byte, jumps through a table indexed by it, and moves object words between a value stack and a
locals array in RAM.
- **Where:** micropython `py/vm.c:245-252` (`DISPATCH`, computed goto through `entry_table`), `:111-114` (push, pop,
  top), `:376-388` (load a local: `fastn[-n]`), `:1285-1290` (one-byte load/store of locals 0-15), `:59-63`
  (variable-length operand, 7 bits per byte).
- **Accesses:** code bytes: byte loads, sequential with short forward/backward jumps (bytecode in flash when frozen,
  in the GC heap when compiled at run time). Table: one 32-bit load per op at a data-dependent index into a 256-entry
  table in flash. Value stack: 32-bit stores and loads at a moving pointer (push pre-increments, pop post-decrements),
  natural alignment, LIFO. Locals: 32-bit loads/stores at a negative offset from a frame base. Per op 2-6 accesses.
- **Weight:** **[E]** the interpreter's steady state: every Python-level operation passes through it once; on
  interpreted code it is the bulk of the run outside the heap patterns (L2-L4) and the map lookups (L5). Its share
  against those needs [M]: it depends on the script.
- **Time:** no; but every backward branch reads one or two RAM flags (pending exception, scheduler state,
  `vm.c:1341-1370`) that an interrupt may set: a RAM poll per loop iteration of the Python program.
- **Working set:** 1 KB table, code bytes of the running function, a frame of `n_state` words (tens of bytes).
- **Notes:** with `MICROPY_OPT_COMPUTED_GOTO` off (default on in the stm32 port, `ports/stm32/mpconfigport.h:50-51`)
  it is a `switch`: a bounds check and a jump table in flash instead. Object words are tagged (`py/obj.c:56-95`): a
  small int or a qstr is not a pointer; only objects are dereferenced (L5).

### L2 Mark phase: conservative pointer-chasing over a heap
Scans words of RAM; each word that falls in the heap and points to an unmarked block head gets marked and its block
pushed on an explicit stack, then scanned in turn.
- **Where:** micropython `py/gc.c:490-518` (roots), `:526-603` (`gc_mark_subtree`), `:620-640` (on stack overflow, a
  full rescan of the allocation table); `shared/runtime/gchelper_thumb2.s:39-54` and `gchelper_native.c:44` (the CPU
  registers stored to a buffer, then the whole C stack scanned as roots); `ports/stm32/gccollect.c:33-50`.
- **Accesses:** roots: 32-bit sequential loads over the root section of the state struct, the whole C stack (from
  sp to top), and the Python stack. Children: 32-bit sequential loads over each live block (16 bytes per block). Per
  word, a range check; for a heap pointer, a random byte read-modify-write in the allocation table (2 bits per
  block, 4 blocks per byte: shift and mask). Mark stack: 32-bit push/pop of block indices, LIFO, 64 entries
  (`MICROPY_ALLOC_GC_STACK_SIZE`, `py/mpconfig.h:255-256`). Order: pointer chasing, data-dependent.
- **Weight:** **[S]** per collection: one load per word of live heap plus the stack depth in words, one table RMW per
  reachable block. Collections per second need [M]: they run when allocation fails or passes a threshold, so their
  rate follows the script's allocation rate (L3).
- **Time:** no.
- **Working set:** the live heap (port-defined: tens to a few hundred KB) plus its allocation table (1/64 of the pool).
- **Notes:** conservative: any word that looks like a heap address is followed, so the order depends on data values.

### L3 Block allocation over a 2-bit table
Finds a run of free blocks by scanning a table of 2-bit entries from a remembered start, marks head and tails, and
zeroes the unused tail of the new block.
- **Where:** micropython `py/gc.c:891-1030` (`gc_alloc`: 4 entries per table byte tested in an unrolled body,
  `:938-946`; head/tail marking `:996-1003`; zero fill `:1018-1027`); `py/gc.c:1159-1304` (`gc_realloc`, copying
  when it moves, `:1304`); growth by doubling, e.g. `py/objlist.c:228-232`.
- **Accesses:** table: byte loads, sequential from the last free index; byte read-modify-writes for head and tails.
  Block: byte/word stores of zeros (memset), sequential, block-aligned (16 bytes). Realloc: block copy, word-aligned,
  sequential.
- **Weight:** **[E]** per object created (every non-small int, float, string, list growth, bound method, and every
  call whose frame exceeds 44 bytes, see L4): the most frequent heap operation after L1 in allocation-heavy code;
  the scan length depends on fragmentation: needs [M].
- **Time:** no.
- **Working set:** the allocation table (1-4 KB for a 64-256 KB heap) and the new block.
- **Notes:** the sweep (`gc.c:706-760`) is the same table walked once per collection with byte RMWs per block;
  `CLEAR_ON_SWEEP` adds a 16-byte zero fill per freed block.

### L4 Call frames on the heap or the stack, and a register-save buffer per protected region
Each Python call allocates its frame (locals plus value stack) on the heap when it exceeds 11 words, else on the C
stack; each `try` or protected C call stores the callee-saved registers and sp into a buffer.
- **Where:** micropython `py/objfun.c:200-202` (`VM_MAX_STATE_ON_STACK`), `:268-288` (heap or `alloca`);
  `py/nlrthumb.c:50-73` (r4-r11, sp, lr stored to the buffer), `:108-111` (restored on a raise); `py/vm.c:301`
  (`nlr_push` per VM entry with an exception handler).
- **Accesses:** frame: as L3 when on the heap, or a stack adjustment plus word stores. Register save: 10 consecutive
  32-bit stores to consecutive offsets (written as single stores; a compiler or hand edit could make it a
  multiple-store), and as many loads on the raise.
- **Weight:** **[E]** one per Python call and per `try`; the C stack also grows by one interpreter frame per nested
  Python call (the VM recurses).
- **Time:** no.
- **Working set:** 40-50 bytes per save buffer; frame `n_state` words.

### L5 Open-addressed hash lookup and type dispatch
Hashes a key (an interned string's precomputed hash), probes a table of key/value word pairs linearly from
`hash % size`, compares words; small maps are scanned linearly instead.
- **Where:** micropython `py/map.c:156-300` (linear scan of ordered maps `:193-195`, hashed probe
  `:244-298`); `py/vm.c:411-435` (attribute load: instance map lookup); `py/obj.c:56-95` (type of a word: tag bits,
  else a load of the object's first word, the type pointer, then a load of a slot in the type struct in flash);
  `py/qstr.c:262-330` (interning: walk a linked chain of pools, compare hash then bytes).
- **Accesses:** 32-bit loads of 8-byte entries at data-dependent indices, a division (modulo) per lookup, then
  sequential probing; pointer chasing object -> type (flash) -> method slot (flash).
- **Weight:** **[E]** one per global, attribute, and method access in the script: a large share of L1's ops call it;
  the probe length depends on table fill: needs [M].
- **Time:** no.
- **Working set:** globals and module dicts: hundreds of bytes to a few KB; type structs and qstr pools in flash.

### L6 Streaming a flash image through a small buffer into a hash
Reads an image from flash in fixed chunks into a RAM buffer and feeds each chunk to SHA-256 (or hashes flash in
place when it is memory-mapped).
- **Where:** mcuboot `boot/bootutil/src/bootutil_img_hash.c:166-212` (chunk loop, `tmp_buf` of `BOOT_TMPBUF_SZ` =
  256 bytes, `bootutil_priv.h:84-86`), `:145-154` (`MCUBOOT_HASH_STORAGE_DIRECTLY`: the hash reads flash itself).
- **Accesses:** flash: sequential reads of the whole image (a memcpy on internal flash: word loads, aligned).
  Buffer: sequential stores then sequential loads, 256 bytes reused. SHA-256 (stacks group): big-endian 32-bit
  loads of 64-byte blocks, a 64-word schedule on the stack, a 256-byte constant table in flash.
- **Weight:** **[S]** once per boot per image: image size bytes read from flash, written to and read from the
  buffer, hashed. With signature check (bignum or ECC, stacks group) it is the whole of MCUboot's work on a normal
  boot.
- **Time:** no.
- **Working set:** 256-byte buffer, about 300 bytes of hash state and stack; the image streams through once.

### L7 Sector copy and erase-state scans for the swap
Copies regions between flash slots in 1 KB chunks through a RAM buffer, optionally XORing an AES-CTR keystream, and
finds the swap progress by reading status bytes back and comparing them with the erased value.
- **Where:** mcuboot `boot/bootutil/src/loader.c:776-880` (`boot_copy_region`, `buf[BUF_SZ]` 1024 bytes aligned 4,
  `loader.c:81-83`); `swap_move.c:354-436` and `swap_scratch.c:684-870` (per-sector move, erase, status write);
  `swap_move.c:150-180` (status scan: one 1-byte flash read per entry, backward); `bootutil_public.c:196-214`
  (byte compare against the erased value); `encrypted.c:674-690` (counter block from the offset); Zephyr's program
  step for the STM32U5: `drivers/flash/flash_stm32l5x.c:77-130` in the zephyr suite (words stored into the flash
  address space, then a BSY poll, fact base pattern A).
- **Accesses:** flash read: sequential, word. Buffer: 1 KB sequential write then read. XOR: byte loads of buffer
  and keystream, byte stores (AES itself in the stacks group). Flash program: aligned 32-bit stores to flash
  addresses, 4 per 16-byte quad-word on the U5, then a status poll. Status scan: byte loads at a stride of the write
  size, backward.
- **Weight:** **[S]** only on an upgrade: two to three copies of the image size (swap-move: move up one sector, then
  swap; swap-scratch: through the scratch area), plus `BOOT_MAX_IMG_SECTORS * 3` status entries scanned per boot.
- **Time:** yes, through the flash controller's busy time per program and erase (pattern A), not in bootutil itself.
- **Working set:** 1 KB buffer; sector tables `BOOT_MAX_IMG_SECTORS` entries per slot (`bootutil_priv.h:315-316`).
- **Notes:** only MCUboot writes to flash memory as data in this group (TF-M's ITS does too, L12).

### L8 Walking packed records in flash
Iterates variable-length records stored in flash, reading a small header per record to find the next.
- **Where:** mcuboot `boot/bootutil/src/tlv.c:44-160` (image TLVs: 4-byte header, type and length, then skip);
  tf-m `secure_fw/spm/core/rom_loader.c:106-160` (partition load-info records between two linker symbols, the size
  of each computed from its counts); zmk `app/src/matrix_transform.c:82-95` (a constant lookup table indexed by
  row * columns + column) and `app/src/keymap.c:76, 185-197, 257` (a 2-D table of 12-byte bindings indexed by layer
  and key position, searched from the highest active layer down).
- **Accesses:** flash: 16/32-bit loads of headers at data-dependent, increasing offsets (MCUboot reads them into a
  RAM struct through `flash_area_read`); ZMK: one 32-bit table load plus a 12-byte record per key event.
- **Weight:** **[S]** MCUboot: once per image per boot, a handful of TLVs; TF-M: once at boot per partition; ZMK:
  once per key event per layer probed. Small in every project.
- **Time:** no.
- **Working set:** tens to hundreds of bytes per walk; ZMK keymap layers x keys x 12 bytes (a few KB).

### L9 Sensor FIFO unpack: packed bytes to integer arrays
Reads a burst of fixed-size packed samples from a sensor into a byte buffer, checks a header byte per sample, then
assembles big-endian 16-bit values from byte pairs into int16 arrays, one array per axis.
- **Where:** px4 `src/drivers/imu/invensense/icm42688p/ICM42688P.cpp:38` (`combine`), `:533-616` (`FIFORead`: one
  transfer of `4 + 20 * samples` bytes, header check per sample `:568-600`), `:634-730` (`ProcessAccel`,
  `ProcessGyro`: byte loads into `int16 x[32], y[32], z[32]`, then `updateFIFO`); `ICM42688P.hpp:83-91` (the
  transfer buffer, no padding), `InvenSense_ICM42688P_registers.hpp:395-417` (20-byte sample). ardupilot
  `libraries/AP_InertialSensor/AP_InertialSensor_Invensense.cpp:719-800` (FIFO count, then reads in groups of up to 8
  samples into a DMA-safe buffer) and `:578-630` (per sample, byte pairs assembled and accumulated).
- **Accesses:** buffer filled by SPI DMA (fact base pattern H) or by the data register (pattern D); then byte loads
  at a stride of the sample size (20 bytes in PX4) with offsets 1-12 inside, unaligned on purpose (packed); 16-bit
  stores to three arrays at stride 2; one 32-bit header-flag decision per sample.
- **Weight:** **[S]** PX4: 8 kHz sample rate (`ICM42688P.hpp:73-75`), `IMU_GYRO_RATEMAX` 400 Hz default
  (`src/modules/sensors/vehicle_angular_velocity/imu_gyro_parameters.yaml:90-106`), so 20 samples, 404 bytes per
  transfer, 400 transfers/s: about 160 KB/s of packed bytes read, 48 K int16 stores/s per sensor. A flight
  controller has 1-3 IMUs.
- **Time:** yes: scheduled at a rate, and the sample count is derived from the time since the last read.
- **Working set:** 4 + 32 * 20 = 644 bytes of buffer, 2 x 192 bytes of arrays.

### L10 Per-sample IIR filter chains over short arrays
Runs each new sample array through a chain of biquad notch and low-pass filters, each keeping four floats of state.
- **Where:** px4 `src/lib/mathlib/math/filter/NotchFilter.hpp:78-100, 170-185` (`applyArray`); `src/modules/sensors/
  vehicle_angular_velocity/VehicleAngularVelocity.cpp:732-765` (per axis: up to harmonics x ESCs RPM notches, then
  FFT-peak notches, then a static notch and a low-pass, each over the same array in place). ArduPilot's harmonic
  notch in `AP_InertialSensor` has the same shape (read only, not traced further).
- **Accesses:** 32-bit float loads and stores of the array, sequential, in place, repeated once per filter;
  filter coefficients and state (5 + 4 floats) loaded at start and stored back at the end of each pass.
- **Weight:** **[S]** per gyro sample (8 kHz) x 3 axes x active filters (1-2 static, up to 3 x 4 x 4 dynamic RPM
  notches plus 3 FFT peaks per axis when enabled). With only the static filters: about 50 K sample-passes/s.
- **Time:** yes, at the sensor's rate.
- **Working set:** N <= 32 floats per axis; about 36 bytes of state per filter.

### L11 Publish-subscribe by fixed-size copy with a generation counter
A publisher copies a message struct into a slot of a per-topic queue and increments a counter; each subscriber
compares its last-seen counter and copies the newest (or next) slot out.
- **Where:** px4 `platforms/common/uORB/uORBDeviceNode.cpp:186-210` (write: critical section, counter fetch-add,
  memcpy into `_data + size * (generation % queue)`, then a loop over callbacks), `uORBDeviceNode.hpp:198`
  (updated: one subtraction), `:225-260` (copy); `Subscription.cpp:76-98, 172-176` (subscriber -> node pointer ->
  counter). ardupilot's EKF buffers (L13) copy by `memcpy` of a fixed element size the same way.
- **Accesses:** memcpy of 16-700 bytes (struct size; `sensor_gyro_fifo` holds 3 x 32 int16 plus header), word
  aligned, sequential; a modulo to find the slot; per poll two dependent loads (subscription -> node -> counter).
- **Weight:** **[E]** one write per publication and one copy per subscriber that reads it; a module checks every
  subscription each cycle (ekf2 declares 14 plain subscriptions, `src/modules/ekf2/EKF2.hpp`); the gyro FIFO topic
  alone is 400 x 2 copies/s of about 220
  bytes per IMU. Total bytes copied per second needs [M] (topic sizes x rates over the whole system).
- **Time:** the rates are; the copy is not.
- **Working set:** per topic size x queue depth; hundreds of topics.

### L12 Fixed-size records in a small table, linear search by key
Finds a file, service, or thread by walking an array or a singly linked list and comparing a key, with
move-to-front on a hit (TF-M's service list).
- **Where:** tf-m `secure_fw/spm/core/spm_ipc.c:111-123` (service by ID, moved to the head when found),
  `thread.c:45-60, 105-118` (runnable thread: walk a priority-sorted list), `tfm_pools.c:25-102` (fixed-chunk pool:
  free list pop and push, chunk filled with 0xFF on free); `secure_fw/partitions/internal_trusted_storage/flash_fs/
  its_flash_fs_mblock.c:1002-1025` (file by 12-byte ID: read each metadata record from flash, `memcmp`),
  `:1396` (data moved block to block in 256-byte pieces); config `ITS_NUM_ASSETS` 10 (`config/config_base.h:197`).
- **Accesses:** 32-bit pointer chasing through nodes (`next` field), one key load and compare per node; ITS: a
  read of each metadata record (from flash into a stack struct) then a byte compare; pool free: byte stores over
  the chunk.
- **Weight:** **[S]** per PSA call: one service lookup (list length = number of services, tens); per scheduling
  decision: a walk up to the first runnable thread (number of partitions); per ITS operation: up to 10 records.
- **Time:** no.
- **Working set:** list nodes spread over partition data; ITS metadata block (one flash sector).

### L13 Time-stamped ring buffers searched for a delayed sample
Pushes each new sample into a fixed ring of structs and later searches the ring for the newest sample older than a
delayed time horizon, copying it out and clearing its timestamp.
- **Where:** px4 `src/lib/ringbuffer/TimestampedRingBuffer.hpp:75-78, 106-130, 207-260` (push, search backward from
  head comparing 64-bit timestamps); `src/modules/ekf2/EKF/estimator_interface.h:441-442` (IMU ring, 12 entries
  default), `estimator_interface.cpp:588-597` (lengths from the delay over the update period). ardupilot
  `libraries/AP_NavEKF/EKF_Buffer.cpp:34-96` (generic ring of opaque elements: element address = base + index x
  size, `memcpy` in and out, search by time), `:127-200` (IMU ring); `AP_NavEKF3/AP_NavEKF3_core.h:1085-1094`
  (more than ten such rings, one per sensor kind), `AP_NavEKF3_Measurements.cpp:493, 728`.
- **Accesses:** push: struct copy (40-80 bytes) into slot `head`, word stores; search: 64-bit (two 32-bit) timestamp
  loads at a stride of the struct size, backward, wrap-around index; hit: struct copy out and a timestamp store.
- **Weight:** **[S]** one push per sample per sensor (IMU at the EKF rate: 100 Hz in PX4, `EKF2_PREDICT_US` 10 000 in
  `src/modules/ekf2/module.yaml:15-22`; about 83 Hz per core in ArduPilot, `AP_NavEKF3_core.h:58-59`); one search
  per sensor per update, at most the ring length (12 in PX4).
- **Time:** yes: the search key is time, and which entry matches depends on arrival times.
- **Working set:** ring length x struct size: about 0.5-1 KB per ring, about 10 rings.

### L14 Dense float matrix update in place
Updates a 24 x 24 float covariance matrix: a generated straight-line prediction that reads scattered elements and
writes all 300 upper-triangle elements of a new matrix, then a symmetrising copy; and per scalar measurement two
full sweeps of rank-one updates.
- **Where:** px4 `src/modules/ekf2/EKF/covariance.cpp:113-245` (predict, then copy upper to lower half `:239-244`);
  `python/ekf_derivation/generated/predict_covariance.h` (144 scalar intermediates, 300 element assignments, the
  24 x 24 result returned by value); `ekf_helper.cpp:1074-1092, 1127-1145` (Joseph update: `P(i,j) -= K(i) *
  PH(j)` over 576 elements, then the lower triangle with a mirrored store). ardupilot `libraries/AP_NavEKF3/
  AP_NavEKF3_core.cpp:1008-1430` (prediction into a second 24 x 24 matrix, generated terms), `AP_NavEKF3_
  PosVelFusion.cpp:1105-1130` (a third 24 x 24 matrix formed from gain and a row of P, then subtracted; symmetry
  forced and variances clamped), `AP_NavEKF3_core.h:534-561, 1085`.
- **Accesses:** 32-bit float loads/stores (ArduPilot `ftype` may be double on boards with double-precision FPU),
  row-major: row sweeps sequential, column reads at a stride of 96 bytes, the mirrored store `P(j,i)` at a stride of
  96 bytes; the predict reads elements at constant scattered offsets. Many live temporaries: FP register spills to
  the stack likely (compiler-dependent); FP loads/stores of consecutive elements may become multiple-register FP
  transfers.
- **Weight:** **[S]** per predict (100 Hz PX4): about 300 element stores + several hundred scattered loads + a
  2 304-byte matrix copy + 276 mirrored pairs; per scalar fusion: 576 RMW + up to 300 RMW with mirrored store, plus a
  row/column gather of 24. **[E]** fusions per second: GNSS 6 scalars at 5-10 Hz, baro 1 at the EKF rate, magnetometer
  3 at the EKF rate: about 400-600 scalar fusions/s, so about 0.5 M element RMWs/s, in ArduPilot per EKF core (2-3
  cores). The largest steady RAM data load of a flight controller **[E]**.
- **Time:** yes, run at the estimator's rate.
- **Working set:** 2 304 bytes per matrix (4 608 if double), 2-3 matrices live in ArduPilot; one plus a stack copy in
  PX4.
- **Notes:** the result returned by value puts a 2.3 KB matrix on the stack in PX4 (compiler may build it in place).

### L15 Copies through a DMA-capable bounce buffer
Before a peripheral transfer, copies the caller's buffer into a buffer in DMA-reachable memory (and, on cores with a
data cache, cleans or invalidates it by 32-byte lines); after a receive, copies back.
- **Where:** ardupilot `libraries/AP_HAL_ChibiOS/hwdef/common/bouncebuffer.c:48-155`, `Device.cpp:176-205`;
  `hwdef/common/malloc.c:119-205` (every allocation zero-filled, DMA-safe heaps).
- **Accesses:** memcpy of the transfer size, sequential, word or byte; cache maintenance by address (core
  registers, not on the M33 without a data cache).
- **Weight:** **[S]** one copy per bus transfer whose buffer is not DMA-safe; on the IMU path the buffer is
  allocated DMA-safe (`AP_InertialSensor_Invensense.cpp:433`), so the copy is avoided there. Needs [M] for the share.
- **Time:** no.
- **Working set:** the transfer size (bytes to a few hundred).

### L16 Partition entry and context switch: register blocks on the process stack
Stores the callee-saved core registers (and the upper FP registers) to the outgoing thread's stack, loads the
incoming thread's, and swaps the stack pointer and its limit; per PSA call, also copies the argument vectors to a
local array and checks each client buffer's range with the security-attribution test instruction.
- **Where:** tf-m `secure_fw/spm/core/arch/tfm_arch_v8m_main.c:55-92` (SPM entry: push of 4 then 6 registers,
  load of 6 argument registers, PSPLIM swaps), `:108-147` (switch: `vstmdb s16-s31`, `stmdb r4-r11`, load of the
  next context, `ldmia r4-r11`, `vldmia s16-s31`), `:163-218` (PSP and PSPLIM pushed per handler);
  `psa_call_api.c:40-140` (iovec copy, overlap check O(n^2) over at most 4 vectors, per-vector range check);
  `platform/ext/common/tfm_hal_isolation_v8m.c:715-760` (`cmse_check_address_range`), `:570-705` (isolation level 3:
  MPU regions rewritten per partition switch, `ARM_MPU_SetRegion` per asset; MPU registers, beyond the fact base's
  catalog). MicroPython's register save (L4) and GC root capture (L2) store the same register set.
- **Accesses:** multiple-register stores and loads of 8 core words (32 bytes) and 16 FP words (64 bytes), word
  aligned, to the process stack; MPU RNR/RBAR/RLAR writes, 3 per region; argument vectors: memcpy of 8 bytes per
  vector; client buffers then copied by `psa_read`/`psa_write` (`psa_read_write_skip_api.c:76-90, 225-235`, memcpy).
- **Weight:** **[S]** per secure call: one entry and one return; per partition switch (IPC model): one context
  save and restore, plus 3 MPU writes per region at isolation level 3. The rate of secure calls is the
  non-secure application's: needs [M].
- **Time:** no.
- **Working set:** 96-160 bytes per context; iovec copies of the payload size.
- **Notes:** the FP save is conditional on the thread having used FP (EXC_RETURN bit).

### L17 Stack painting and watermark scan
Fills a thread's stack with a constant word at creation and later scans it from the limit for the first changed word
to report the stack's high-water mark.
- **Where:** tf-m `secure_fw/spm/core/stack_watermark.c:24-75` (fill and scan per partition); ardupilot
  `libraries/AP_HAL_ChibiOS/Util.cpp:393-437, 782-795` (free stack per thread reported periodically, from the
  RTOS's fill pattern).
- **Accesses:** 32-bit sequential stores over the whole stack (fill); 32-bit sequential loads until a mismatch (scan).
- **Weight:** **[S]** fill once per thread at start; scan on request or at a slow rate (ArduPilot: per status
  report). Small.
- **Time:** the scan rate is.
- **Working set:** each thread's stack (1-8 KB).

### L18 Keyboard matrix scan with per-key debounce counters
Drives one output pin, waits a few microseconds, reads the input port, and per key updates a 2-byte bitfield
(pressed, changed, 14-bit counter); then walks all keys for changes.
- **Where:** zmk `app/module/drivers/kscan/kscan_gpio_matrix.c:218-290` (scan), `kscan_gpio.c:22-33` (one port read
  per port per row, inputs sorted by port), `app/module/lib/zmk_debounce/debounce.c:30-55`,
  `app/module/include/zmk/debounce.h:13-20` (the bitfield).
- **Accesses:** registers: a GPIO set/reset write per output (fact base pattern E), a busy wait on the time base
  (pattern B, `k_busy_wait`), one input-port data read per port per output (a read of a register that only external
  pins change, sampled at a rate: not in the catalog as its own pattern). RAM: 16-bit bitfield read-modify-write per
  key per scan (load halfword, mask, shift, store), sequential over the key array; then a second sequential pass
  reading each key's flags.
- **Weight:** **[S]** per scan: outputs x inputs bitfield RMWs (about 48-100 keys), outputs x (write + wait + port
  read); scans every `debounce-scan-period-ms` (1 ms default,
  `app/module/dts/bindings/kscan/zmk,kscan-gpio-matrix.yaml:30-33`)
  while any key is pressed or settling, else idle on pin interrupts (or every `poll-period-ms`, 10 ms, in polling
  mode). The keyboard's whole steady load while typing.
- **Time:** yes: the scan period, the busy waits, and the debounce counter counts elapsed milliseconds.
- **Working set:** 2 bytes per key (about 200 bytes).

### L19 Bit-array report built by bit set and clear
Sets or clears one bit per pressed key in a byte array (NKRO), or finds and replaces a byte in a 6-slot array
(HKRO), and converts to a boot report by scanning the bits.
- **Where:** zmk `app/src/hid.c:118, 148-175` (NKRO: `keys[code / 8]` bit RMW), `:179-235` (HKRO: linear search),
  `:120-145` (boot report: scan every byte, then every bit); `app/include/zmk/hid.h:277-285` (packed report body).
- **Accesses:** byte read-modify-write at an index computed from the key code; byte loads, sequential, for the
  conversion; packed struct (no padding) copied to the USB or BLE endpoint.
- **Weight:** **[S]** per key event (press and release); per report sent. Small: tens per second while typing.
- **Time:** no.
- **Working set:** 2 + 13 bytes (NKRO up to usage 0x67) or 8 bytes (boot).

## Properties that distinguish these programs' accesses

- **Byte and halfword data, not only words:** packed sensor samples (L9), bit tables (L2, L3, L19), bitfields
  (L18), bytecode (L1), flash status bytes (L7). Sub-word read-modify-write is common (L3, L18, L19).
- **Unaligned on purpose:** only packed records (L9: 20-byte samples, offsets 1-12; L19's packed report); everything
  else is naturally aligned.
- **Data-dependent addresses:** table jumps indexed by a loaded byte (L1), pointer chasing decided by the loaded
  value (L2, L5, L12), hash probes (L5); against fixed-stride sweeps (L10, L13, L14) and sequential streams (L6, L7,
  L11).
- **Flash as a data source:** constant tables and records read at run time (L1's jump table, L5's type structs,
  L8), whole-image streaming (L6), and in MCUboot and TF-M ITS writes into the flash address space (L7, L12).
- **Float data:** dense 32-bit float sweeps with row and column strides (L14), in-place filter passes (L10). FP
  context saving makes the FP registers part of a context switch (L16).
- **Multiple-register transfers:** context switches and register-save buffers (L16, L4, L2's root capture); likely in
  memcpy of fixed structs (L11, L13) and FP matrix code (L14).
- **Stack use:** deep recursion of the interpreter, one C frame per Python call (L4); a 2.3 KB matrix on the stack
  (L14); the stack itself scanned as data (L2, L17).
- **Copies of fixed-size messages:** 16 bytes to about 1 KB, memcpy-shaped, very frequent in PX4 and TF-M (L11, L13,
  L15, L16).
- **Time-driven work:** rates fix the volume of L9, L10, L13, L14, L18; the interpreter's work (L1-L5) and MCUboot's
  (L6-L8) do not depend on time.

## Patterns that are a significant share of one project alone

Taken as significant: a pattern that is **[E]** a third or more of the project's steady-state data accesses, since
then a benchmark without it would misstate that project by more than the 2 % target many times over.
- **MicroPython, L1-L5:** an interpreter: its run is dispatch, heap allocation, marking, and map lookups; nothing else
  in this group interprets. L2 and L3 together scale with the allocation rate, needs [M] on a script.
- **MCUboot, L6:** a normal boot is one stream of the image through a hash buffer plus the signature check; L7 only
  on an upgrade.
- **PX4 and ArduPilot, L9, L10, L14 (and L11 in PX4):** a flight controller's steady load is sensor unpack and
  filtering at kHz rates and the 24 x 24 covariance update at about 100 Hz; L14 is the largest RAM data volume
  **[E]**. Two projects of the same kind, so it counts only by share.
- **TF-M, L16:** each secure call is register-block saves, range checks, and payload copies; its weight is the
  non-secure caller's call rate.
- **ZMK, L18:** while typing, the matrix scan with its bitfield debounce is the whole load; idle otherwise.
