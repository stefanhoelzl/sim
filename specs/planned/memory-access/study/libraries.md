# Study: libraries

Status: reader's notes, input to the report.

Paths are relative to each suite's tree (`~/.cache/sim-dev/cache/src-aside/<suite>-<hash>/`); Mbed TLS's crypto is in
its `tf-psa-crypto` submodule, written `TPC/` below (`TPC/drivers/builtin/src/` as `TPC/src/`). Marks as in
[facts/firmware.md](../../../facts/firmware.md): **[S]** bound from source, **[E]** estimate with its derivation.
Configuration is the shipped default unless an entry says otherwise; the Cortex-M33 path is the one with
`ARM_MATH_DSP` and without `ARM_MATH_MVEI` (no Helium).

| Suite | Commit | Subsystems read |
|---|---|---|
| mbedtls (+ tf-psa-crypto) | eafb4a72592addfd5ba1326caad2f3e9adef49ad | `TPC/src/aes.c`, `gcm.c`, `sha256.c`, `bignum.c`, `bignum_core.c`, `bn_mul.h`, `ecp.c`, `ecp_curves.c`; `TPC/core/alignment.h`, `tf_psa_crypto_common.h`; `TPC/utilities/constant_time.c`, `TPC/platform/platform_util.c`; `library/ssl_msg.c` |
| fatfs | 620520d23f72b49503f7cd030a14197a3598a36a | `source/ff.c`, `ff.h`, `ffunicode.c`, `ffconf_template.h`, `drivers/sd/sd_diskio_dma_rtos.c`, `drivers/sram/sram_diskio.c` |
| littlefs | 6cb4e86540eca0d9ba62500a298385c9d863c8be | `lfs.c` (block device layer, allocator, directory fetch/traverse, CTZ lists), `lfs_util.c`, `lfs.h` |
| cmsis-dsp | 4b6f26593e9d3b24a9bc93b3646a3a859238eae2 | `Source/FilteringFunctions` (FIR q15/f32, biquad df1 q15, df2T f32), `Source/TransformFunctions` (CFFT radix-8, bit reversal), `Include/arm_math_memory.h`, `Include/arm_common_tables.h` |
| tflite-micro | 57bd10c0305c00b8d2a7df3d6c84bb6bf5fd5703 | `tensorflow/lite/micro`: `arena_allocator/`, `micro_allocator.cc`, `micro_interpreter_graph.cc`, `micro_arena_constants.h`, `kernels/cmsis_nn/conv.cc` |
| cmsis-nn | 13c97dbb6f781d4aab38ed34e6e441f42b79aff4 | `Source/ConvolutionFunctions` (conv s8, 1x1 fast, depthwise s8 opt, mat-mult kernel s8_s16), `Source/NNSupportFunctions` (vec/mat mult s8), `Include/arm_nnsupportfunctions.h` |
| lvgl | 80ca777e37a2b176770726a02e07a6fb79ef0b39 | `src/draw/sw` (fill, mask, blend to RGB565), `src/display`, and what they call: `src/core/lv_refr.c`, `src/stdlib/builtin/lv_string_builtin.c`, `src/font/fmt_txt/lv_font_fmt_txt.c` |

None of these libraries touches a peripheral register itself: storage, display, and crypto hardware are behind ports
(`disk_read`, `cfg->read`, `flush_cb`, `MBEDTLS_*_ALT`). Their register traffic is the fact base's (§1, patterns D,
F, H); what follows is memory.

## Patterns

### Mbed TLS

**MT1 Table-lookup cipher rounds.** AES encrypts a 16-byte block by indexing four 256-entry word tables with the
bytes of the state, XORed with round keys read in order.
- **Where:** mbedtls `TPC/src/aes.c:878-924` (round macros), `:931-981` (encrypt), tables `:108-394`, generated at
  `:409-494`.
- **Accesses:** per round 16 word loads from the tables at data-dependent indices (random within 1 KB each) and 4
  sequential word loads of round keys; the last round 16 byte loads from a 256-byte S-box. Input and output read and
  written as 4 words at whatever alignment the caller's buffer has (MT2). State in a 32-byte stack struct, zeroed
  after (MT8). Tables in RAM by default (generated at first key set-up into `.bss`); in flash with
  `MBEDTLS_AES_ROM_TABLES`.
- **Weight:** **[S]** AES-128 per 16-byte block: 4 input + 44 key + 144 table + 16 S-box loads + 4 stores, about
  212 accesses; AES-256 about 290. Per TLS record of 16 KB: 1 024 blocks.
- **Time:** no.
- **Working set:** 8.5 KB of tables (FT0-3, RT0-3, FSb, RSb; 2.5 KB with `MBEDTLS_AES_FEWER_TABLES`, which rotates
  in registers instead) plus 240 bytes of round keys.
- **Notes:** CBC adds a 16-byte copy and XOR per block (`aes.c:1143-1174`); CTR and GCM add MT2's XOR.

**MT2 Word access at byte-granular addresses.** Byte buffers (packets, keys, records) are read and written as
32-bit words at any address, on purpose, without aligning first.
- **Where:** mbedtls `TPC/core/alignment.h:54-110,183-196` (`mbedtls_get_unaligned_uint32` through a packed type or
  a 4-byte `memcpy`), `:464-468` (`MBEDTLS_GET_UINT32_LE`); `TPC/core/tf_psa_crypto_common.h:229-300`
  (`mbedtls_xor`, 4 bytes per step); `TPC/utilities/constant_time.c:169-210`. Same pattern in cmsis-dsp
  `Include/arm_math_memory.h:97-116` and cmsis-nn `Include/arm_nnsupportfunctions.h:1142-1189` (below, DS1, NN3).
- **Accesses:** word loads and stores, sequential, at the buffer's alignment (record payload offsets are 5, 13, or
  21 bytes into the TLS buffer, so often unaligned); byte tail for the last `n % 4`.
- **Weight:** **[S]** 3 accesses per 4 bytes XORed (two loads, one store); every byte of TLS bulk data passes it at
  least once (GCM: counter block XOR and GHASH input XOR, `gcm.c:450,584-586`).
- **Time:** no. **Working set:** the record (up to 16 KB plus header and tag).
- **Notes:** `MBEDTLS_EFFICIENT_UNALIGNED_ACCESS` (from `__ARM_FEATURE_UNALIGNED`, on for Armv7-M/v8-M Mainline)
  selects the word form; without it the compiler emits byte loads. Armv8-M Baseline gets bytes.

**MT3 Nibble-table field multiply (GHASH).** GCM multiplies by H with a 16-row table of 16-byte entries, indexed by
each nibble of the 16-byte input, shifting an accumulator held in memory.
- **Where:** mbedtls `TPC/src/gcm.c:330-368` (`gcm_mult_smalltable`), table built at `:125-180`, `last4` `:322`.
- **Accesses:** per nibble one 16-byte row read (4 words at a data-dependent row of the 256-byte table in the
  context, RAM), one halfword load from a 32-byte flash table, and a 16-byte XOR into a stack accumulator (4 loads,
  4 stores, or registers if the compiler keeps it).
- **Weight:** **[S]** 32 nibbles per 16-byte block, so about 290-420 accesses per block, more than AES on the same
  block (MT1).
- **Time:** no. **Working set:** 256 + 32 bytes of tables, 16-byte accumulator.
- **Notes:** `MBEDTLS_GCM_LARGE_TABLE` (off by default) uses a 4 KB table, one row per byte (`gcm.c:279-314`).

**MT4 Hash block with schedule on the stack.** SHA-256 expands each 64-byte block into a 64-word schedule in a stack
struct, mixes it with a 64-word constant table in flash, and zeroes the struct after.
- **Where:** mbedtls `TPC/src/sha256.c:475-555` (`process_c`), `K` at `:299`, update `:623-673`.
- **Accesses:** 16 big-endian word loads of input (MT2, unaligned allowed); schedule words 16-63 each read 4 earlier
  schedule words and store 1 (stack, sequential back-references at -2, -7, -15, -16); 64 sequential loads of `K`;
  288-byte stack struct zeroed at the end (MT8).
- **Weight:** **[S]** per 64-byte block about 16 + 48 x 5 + 64 + 64 (W reads in rounds) + 72 (zeroize), about 450
  accesses if the compiler keeps the 8 working variables in registers; more if it keeps `A[8]` in memory
  (`MBEDTLS_SHA256_SMALLER` loops instead of unrolling, so it does).
- **Time:** no. **Working set:** 288 bytes of stack, 256 bytes of `K`, 64-byte context buffer.
- **Notes:** HMAC in the record layer (CBC suites) and every handshake transcript hash run it.

**MT5 Block-staging buffer.** Input arriving in arbitrary lengths is copied into a block-sized buffer until it fills;
whole blocks are processed straight from the input.
- **Where:** mbedtls `TPC/src/sha256.c:635-673`; same shape in fatfs `source/ff.c:4023-4088` (partial sectors through
  `fp->buf`), littlefs `lfs.c:44-125` (MLF1), lvgl's band rendering (LV7).
- **Accesses:** `memcpy` of the partial head and tail into the context (sequential, RAM to RAM), then direct reads of
  the input.
- **Weight:** **[S]** at most one block (64 bytes) copied per call; zero for block-multiple inputs.
- **Time:** no. **Working set:** one block.

**MT6 Multiply-accumulate over limb arrays.** Big-number multiply streams one limb array against an accumulator
array, loading a limb of each, multiplying-accumulating with carry, and storing the accumulator limb back.
- **Where:** mbedtls `TPC/src/bignum_core.c:465-497` (`mbedtls_mpi_core_mla`), `:530-555` (`montmul`, two `mla`
  per limb); `TPC/src/bn_mul.h:752-773` (Armv6+ with DSP: `ldr`, `ldr`, `umaal`, `str` per limb), `:797-806`
  (two limbs per step).
- **Accesses:** two sequential word streams read, one of them written back (read-modify-write, post-increment);
  the asm avoids `ldm` and same-register back-to-back post-increment loads on purpose (comment at
  `bn_mul.h:787-796`), so these are single loads.
- **Weight:** **[S]** 3 accesses per limb product: an n-limb Montgomery multiply is 2n^2 limb products, so 6n^2
  accesses (RSA-2048 CRT half, n = 32: about 6 100 per multiply; P-256 field multiply via `mbedtls_mpi_mul_mpi`,
  n = 8: 64 products, 192 accesses, plus reduction). **[E]** One P-256 scalar multiply needs a few thousand field
  multiplies (256 doublings and about 64 additions with the comb, each about 10 multiplies), so about 1 M accesses,
  most of them this pattern; needs [M] for the exact share.
- **Time:** no. **Working set:** 2-3 arrays of n limbs (96 bytes for P-256, 768 bytes for RSA-2048 halves).

**MT7 Heap allocation per big-number operation.** Each big-number operation grows its result through `calloc` and
frees temporaries with a zeroing free.
- **Where:** mbedtls `TPC/src/bignum.c:218,266` (grow), `:1198-1250` (`mbedtls_mpi_mul_mpi`: two temporaries
  initialized and freed), `:1654,1789-1817`; `ecp.c` has 48 init/free sites.
- **Accesses:** allocator metadata reads and writes (free-list walk; the allocator is the platform's) and a zeroing
  pass over each freed array.
- **Weight:** **[E]** one or more allocations per field multiply that grows its result; how many grow is
  data-dependent: needs [M].
- **Time:** no. **Working set:** the heap's free list and n-limb blocks.

**MT8 Zeroing on release.** Key material, stack temporaries, and contexts are overwritten with zeros through a call
the compiler cannot remove.
- **Where:** mbedtls `TPC/platform/platform_util.c:82-97` (`explicit_bzero`, `memset_s`, or `memset` through a
  volatile function pointer); callers `aes.c:983`, `sha256.c:555`, `bignum.c:176`.
- **Accesses:** sequential stores of the object's size, word or byte as the libc `memset` does.
- **Weight:** **[S]** 32 bytes per AES block, 288 bytes per SHA-256 block, n limbs per freed number.
- **Time:** no. **Working set:** the object.

**MT9 Constant-time whole-table read.** A secret index selects one entry, but the code reads every entry and merges
each with a mask, so the access sequence does not depend on the index.
- **Where:** mbedtls `TPC/src/ecp.c:1915-1937` (`ecp_select_comb`), `TPC/src/bignum_core.c:601-611`
  (`ct_uint_table_lookup`), `TPC/utilities/constant_time.c:169-230` (`ct_memcpy_if`, `ct_memcpy_offset`: one masked
  copy per possible offset), `library/ssl_msg.c:1664-1685` (CBC padding check over the last 256 bytes, through a
  `volatile` pointer), `:1757-1767`.
- **Accesses:** sequential word loads over the whole table and of the destination, masked store of the destination
  per entry (read-modify-write).
- **Weight:** **[S]** `ecp_select_comb`: T_size entries x 2 coordinates x n limbs per comb step (P-256 with the
  default window: up to 32 x 2 x 8 = 512 loads and as many stores per step); `ct_memcpy_offset`: (max - min + 1)
  copies of the MAC length (up to 256 x 32 bytes per CBC record).
- **Time:** no. **Working set:** the table (P-256 comb table: 16-32 points of 64 bytes).

**MT10 Record buffer moves.** The record layer keeps one input and one output buffer and moves record contents
within them and out to the caller with `memmove`/`memcpy`.
- **Where:** mbedtls `library/ssl_msg.c:1903` (next record in the same datagram moved to the buffer start),
  `:3125` (handshake fragment reassembly), `:4527`, `:5632` (application data to the caller), `:5906` (caller's data
  into the output record), `:946,1129,1233` (MAC and IV placed beside the payload).
- **Accesses:** sequential copies within one buffer (overlapping, forward) and between buffers; alignment of source
  and destination differ (header lengths 5, 13 bytes).
- **Weight:** **[S]** each application byte copied once in and once out (`ssl_read`, `ssl_write`) plus the cipher's
  passes; fragments copied once more.
- **Time:** no (DTLS retransmission timers are outside the record copy). **Working set:** `MBEDTLS_SSL_IN_CONTENT_LEN`
  and `OUT_CONTENT_LEN`, 16 KB each by default (`include/mbedtls/ssl.h:405-409`), commonly set to 2-4 KB on a
  microcontroller.

### FatFs

**FF1 Sector window with byte-assembled fields.** All FAT and directory access goes through one 512-byte buffer
holding one sector; multi-byte little-endian fields in it are read and written one byte at a time.
- **Where:** fatfs `source/ff.c:622-672` (`ld_16`, `ld_32`, `st_16`, `st_32`), `:1060-1111` (`sync_window`,
  `move_window`), `:1179-1256` (`get_fat`), `:1257-1320` (`put_fat`), `ff.h:188` (`win[FF_MAX_SS]`).
- **Accesses:** byte loads (4 per 32-bit field) and byte stores at computed offsets in the window (RAM); FAT12
  entries straddle sector boundaries and need two window moves. A window change writes the dirty sector (twice with
  2 FATs) and reads the new one through the driver (FF4).
- **Weight:** **[S]** 4 byte loads per FAT32 entry read, 4 byte stores (plus 4 loads to keep the top bits) per write;
  one sector transfer per 128 FAT32 entries crossed.
- **Time:** no. **Working set:** 512 bytes (`FF_MAX_SS`, up to 4 KB) per volume.
- **Notes:** the code avoids word access on purpose (portable to any alignment and endianness); a compiler may merge
  the 4 byte loads into one word load on Armv7-M and later (GCC does for this idiom at -O2) **[E]**.

**FF2 Cluster chain walk.** Finding a file position follows the FAT chain one link at a time: each cluster number
is the index of the next.
- **Where:** fatfs `source/ff.c:4023-4050` (`f_read` cluster step via `get_fat`), `:1542-1645` (`create_chain`
  scanning for a free cluster), `:1647-1680` (`clmt_clust`, the fast-seek table alternative).
- **Accesses:** pointer chasing through a table on disk, seen through the window: one FF1 field read per link, a
  sector transfer whenever the link leaves the window's sector.
- **Weight:** **[S]** one link per cluster crossed (cluster size 512 B to 64 KB); `create_chain` scans linearly from
  the last allocated cluster, up to the whole FAT in the worst case.
- **Time:** no. **Working set:** the window.

**FF3 Directory scan with name compare.** Opening a path scans 32-byte directory entries in the window, comparing
names; long names are 13 UTF-16 characters per entry at irregular offsets, each upcased through a compressed table
in flash.
- **Where:** fatfs `source/ff.c:2415-2520` (`dir_find`), `:1905-1932` (`cmp_lfn`), `:520` (`LfnOfs`, the 13 offsets),
  `source/ffunicode.c:15464-15590` (`ff_wtoupper`: linear walk of `cvt1`/`cvt2`, halfword tables in flash).
- **Accesses:** strided byte reads (32-byte stride) of the entry's first byte and attribute; per long-name character
  one table-indexed offset (flash), a byte-assembled halfword (FF1), and a linear search of up to tens of halfword
  pairs in the upcase table (flash, sequential).
- **Weight:** **[S]** per entry 2-3 byte loads; per long-name entry 13 characters x (offset load + 2 byte loads + the
  upcase walk). **[E]** the upcase walk is 2-20 halfword loads per character for Latin names (the table's first
  blocks cover Basic Latin), so name compare dominates `f_open` on long-name volumes.
- **Time:** no. **Working set:** the window, the 1-3 KB upcase tables in flash, the name buffer.
- **Notes:** with `FF_USE_LFN == 2` the name buffer, `(FF_MAX_LFN + 1) x 2` = 512 bytes, is on the stack of each
  path function (`ff.c:533-545`); `== 3` puts it on the heap, `== 1` in `.bss`.

**FF4 Sector transfer to and from the caller.** Whole sectors move between the medium and RAM; partial sectors are
copied between the sector buffer and the caller's buffer.
- **Where:** fatfs `source/ff.c:4053-4088` (`f_read`: whole sectors straight into the caller's buffer, partial ones
  through `memcpy` from `fp->buf` or `fs->win`), `:4102-4200` (`f_write`); `drivers/sram/sram_diskio.c:70-101`
  (RAM disk: one volatile byte load and one byte store per byte); `drivers/sd/sd_diskio_dma_rtos.c:176-234` (DMA
  straight into the caller's buffer when it is 32-byte aligned, else DMA into a 512-byte `scratch` and `memcpy`
  per sector).
- **Accesses:** sequential copies, 512 bytes per sector; the RAM-disk driver is a byte loop through a `volatile`
  pointer, so 1 024 byte accesses per sector the compiler may not widen.
- **Weight:** **[S]** per 512 bytes of file data: one sector transfer (driver) and up to one 512-byte `memcpy` when
  the access is not sector-aligned or the buffer is misaligned for DMA. The SD path's register and DMA side is the
  fact base's pattern H (512 B per block) and C (facts/firmware.md §1).
- **Time:** the SD driver waits with timeouts (`SD_check_status_with_timeout`, `:172`); the copy itself does not.
- **Working set:** 512 bytes per open file (`fp->buf`, `ff.h:233`) plus the volume's window.

### LittleFS

**LF1 Small reads through a read cache.** Every metadata read, even a 4-byte tag, goes through a function that
checks two cache descriptors and copies the bytes out of a cache buffer; comparisons and CRCs read in 8-byte chunks
into the stack.
- **Where:** littlefs `lfs.c:44-125` (`lfs_bd_read`), `:128-153` (`lfs_bd_cmp`, 8-byte stack chunk), `:155-175`
  (`lfs_bd_crc`), `:228-270` (`lfs_bd_prog` into the program cache).
- **Accesses:** per call 6-10 word loads of cache descriptors (block, off, size of `pcache` and `rcache`) and a
  `memcpy` of 4-8 bytes from an arbitrary offset of the cache buffer (unaligned source) into a stack or struct
  destination; a cache miss reads `cache_size` bytes through `cfg->read`.
- **Weight:** **[S]** one call per tag read (LF3) and per 8 bytes compared or CRCed. **[E]** a directory fetch of a
  metadata block with k tags makes about 2k calls, so descriptor reads and small copies outnumber the data bytes
  read for small tags.
- **Time:** no. **Working set:** `cache_size` bytes per cache (read, program, one per open file; a multiple of
  `read_size`/`prog_size`, typically 16-256 bytes), plus descriptors.

**LF2 Nibble-table CRC.** CRC-32 over every byte of metadata, two lookups per byte in a 16-word table.
- **Where:** littlefs `lfs_util.c:17-34` (`lfs_crc`, `rtable[16]` in flash); callers `lfs.c:155-175` and the fetch
  at `lfs.c:1161-1240`.
- **Accesses:** sequential byte loads of the data (from LF1's 8-byte stack chunk), two word loads per byte from a
  64-byte flash table at data-dependent indices.
- **Weight:** **[S]** 3 loads per byte of every metadata commit read at mount and fetch, and of every commit written
  (validation).
- **Time:** no. **Working set:** 64-byte table, 8-byte chunk.

**LF3 Backward XOR-chained tag walk.** Looking up an attribute walks a metadata log from its end to its start, each
32-bit big-endian tag XORed with the next to recover it.
- **Where:** littlefs `lfs.c:719-783` (`lfs_dir_getslice`), forward walk in `lfs_dir_traverse` `:912-1100`.
- **Accesses:** one 4-byte read through LF1 per tag at a decreasing, data-dependent offset (backward, variable
  stride: the previous tag's data size), byte swap, compare.
- **Weight:** **[S]** up to one read per tag in the block's live commits per lookup; a block is `block_size` (often
  4 KB), so tens to hundreds of tags.
- **Time:** no. **Working set:** the read cache, the metadata block it windows.
- **Notes:** `lfs_dir_traverse` is recursive by nature but uses an explicit stack of
  `LFS_DIR_TRAVERSE_DEPTH - 1` = 2 frames on the C stack (`:889,920`), so call depth stays bounded.

**LF4 Bitmap allocator with a full scan.** Free blocks are found by testing bits in a lookahead bitmap; when it runs
out, the whole file system is traversed to set the bits of blocks in use.
- **Where:** littlefs `lfs.c:627-638` (set a bit per block seen), `:641-662` (`lfs_alloc_scan`: zero the bitmap,
  traverse),
  `:666-717` (`lfs_alloc`: test bits in order).
- **Accesses:** byte read-modify-write at a computed index (`off / 8`), sequential bit tests, `memset` of the bitmap.
- **Weight:** **[S]** one bit set per block reference in the traversal (every metadata pair and every CTZ list
  block); one bit test per candidate block. The scan reads all metadata through LF1-LF3, so it is the heavy part:
  **[E]** once per `8 x lookahead_size` allocations.
- **Time:** no. **Working set:** `lookahead_size` bytes (8-64 typically).
- **Notes:** this is the wear leveling's mechanism with the start offset seeded from CRCs (`lfs.c:1219`); erase-cycle
  relocation (`block_cycles`) only changes which block a compaction writes.

**LF5 Skip-list pointer chase across blocks.** Seeking in a file follows back-pointers stored at the start of each
data block, skipping powers of two.
- **Where:** littlefs `lfs.c:2887-2916` (`lfs_ctz_find`), `:2922-` (`lfs_ctz_extend` writes them).
- **Accesses:** one 4-byte little-endian read through LF1 per step from a different block each time (pointer
  chasing), at offset 4 x skip.
- **Weight:** **[S]** at most log2(file blocks) steps per seek.
- **Time:** no. **Working set:** the read cache.

### CMSIS-DSP

**DS1 FIR sliding window.** Each output is the dot product of the coefficients with the newest numTaps samples; the
samples live in a state buffer the block's input is appended to, and the last numTaps - 1 samples are copied to its
start after the block.
- **Where:** cmsis-dsp `Source/FilteringFunctions/arm_fir_q15.c:461-730` (4 outputs per pass, 2 samples per word
  via `read_q15x2`), `arm_fir_f32.c:916-1260` (8 accumulators), state copy `arm_fir_q15.c:691-726`, `arm_fir_f32.c`
  after `:1242`; `Include/arm_math_memory.h:97-116`.
- **Accesses:** two sequential streams per pass, state (RAM) and coefficients (flash or RAM), the state stream
  advancing by 4 or 8 samples per pass so passes overlap (reuse of the same samples); q15 reads two samples per word
  (`memcpy` of 4 bytes, halfword-aligned in the 1-output tail); the append and the copy back are sequential
  word or halfword copies.
- **Weight:** **[S]** f32: 2 loads per tap per 8 outputs, so `numTaps x blockSize / 4` loads; q15: 3 word loads per 2
  taps per 4 outputs; plus `blockSize` loads and stores in, `blockSize` stores out, `numTaps - 1` loads and stores of
  state copy per block.
- **Time:** no in the function; the caller runs it per audio or sensor block (a rate). **Working set:** state
  `(numTaps + blockSize - 1)` samples, coefficients `numTaps`, both often a few hundred bytes to a few KB.

**DS2 Biquad cascade.** Each second-order stage reads its 5 coefficients and 2 state words once, then runs the block
with one load and one store per sample; the next stage reads the previous stage's output buffer.
- **Where:** cmsis-dsp `Source/FilteringFunctions/arm_biquad_cascade_df2T_f32.c:351-650`,
  `arm_biquad_cascade_df1_q15.c:334-520` (q15 pairs per word).
- **Accesses:** sequential load of the input, sequential store of the output (in place across stages, the output
  buffer reused); 7 loads and 2 stores per stage.
- **Weight:** **[S]** per stage `blockSize` loads + `blockSize` stores + 9; `numStages x blockSize` each.
- **Time:** as DS1. **Working set:** the block (4 x blockSize bytes for f32), 20 bytes of coefficients and 8 of
  state per stage.

**DS3 Strided in-place butterflies.** A radix-8 (or 4, 2) FFT reads 8 complex values spaced n2 apart, combines them
with twiddle factors read from a constant table at a stage-dependent stride, and writes them back in place; n2
shrinks by 8 per stage.
- **Where:** cmsis-dsp `Source/TransformFunctions/arm_cfft_radix8_f32.c:58-280`, `arm_cfft_f32.c:963-1245`
  (`radix8by4`, four pointers walking in parallel), tables `Include/arm_common_tables.h:77`
  (`twiddleCoef_4096[8192]`, flash).
- **Accesses:** read-modify-write of 16 words per butterfly at stride `2 x n2` words (large strides in the first
  stage, sequential in the last); 14 twiddle loads per butterfly at stride `2 x twidCoefModifier x k` (flash).
- **Weight:** **[S]** an N-point complex FFT: log8(N) stages x N/8 butterflies x (16 loads + 16 stores + 14 twiddle
  loads); N = 1 024: about 3.3 stages, about 19 k accesses.
- **Time:** no. **Working set:** 8N bytes of data, up to 32 KB of the shared twiddle table (a fraction for small N).

**DS4 Table-driven permutation.** The bit-reversal reorder reads pairs of indices from a constant table and swaps the
two complex values they name.
- **Where:** cmsis-dsp `Source/TransformFunctions/arm_bitreversal2.c:84-110`, table lengths
  `Include/arm_common_tables.h:199-206`.
- **Accesses:** sequential halfword loads from flash; 4 word loads and 4 word stores per swap at those
  data-independent but scattered indices (random-looking order).
- **Weight:** **[S]** `bitRevLen / 2` swaps (N = 1 024: 900 swaps, 1 800 table loads, 7 200 data accesses).
- **Time:** no. **Working set:** 8N bytes of data, `2 x bitRevLen` bytes of table (3.6 KB for N = 1 024).

### TensorFlow Lite Micro with CMSIS-NN

**NN1 Arena bump allocation.** One static byte array holds every tensor and scratch buffer; persistent allocations
take from its tail, planned and temporary ones from its head, all 16-byte aligned, and temporaries reset after each
operator.
- **Where:** tflite-micro `tensorflow/lite/micro/arena_allocator/single_arena_buffer_allocator.cc:93-135`,
  `micro_arena_constants.h:25`, `micro_interpreter_graph.cc:285` (`ResetTempAllocations`),
  `kernels/cmsis_nn/conv.cc:123-164`
  (per-channel multipliers persistent, im2col scratch requested).
- **Accesses:** a few word loads and stores of pointers per allocation; activations of different layers share arena
  bytes by lifetime (the memory planner's offsets), so the same RAM is written by one layer and read by the next.
- **Weight:** **[S]** allocation at set-up only; per inference zero allocations, one temp reset per operator.
- **Time:** no. **Working set:** the arena, tens to hundreds of KB (sized per model).

**NN2 Weights read in place from flash.** Weights and biases are never copied: tensors point into the model's
flatbuffer, which lies in flash.
- **Where:** tflite-micro `micro_allocator.cc:194-212` (`GetFlatbufferTensorBuffer`: the data pointer is the
  flatbuffer's), `:240,354`.
- **Accesses:** every weight read is a flash load (NN3, NN4, NN5); model metadata reads at set-up follow flatbuffer
  offsets (vtable, then field; pointer chasing).
- **Weight:** **[S]** each weight read once per inference for fully connected layers and once per output pixel group
  for convolutions (NN3).
- **Time:** no. **Working set:** the model, tens of KB to about 1 MB.

**NN3 Int8 matrix multiply with word loads of 4 weights.** Convolutions (after NN4) and fully connected layers
multiply int8 weight rows by activation vectors, two weight rows (stride = row length) against one or two activation
columns, loading 4 int8 per word load at whatever alignment the row has.
- **Where:** cmsis-nn `Source/ConvolutionFunctions/arm_nn_mat_mult_kernel_s8_s16.c:61-210`;
  `Source/NNSupportFunctions/arm_nn_vec_mat_mult_t_s8.c:179-235` (fully connected),
  `arm_nn_mat_mult_nt_t_s8.c:225-412` (1x1 convolutions); `Include/arm_nnsupportfunctions.h:1142-1149`
  (`arm_nn_read_s8x4_ia`, a 4-byte `memcpy`).
- **Accesses:** weight rows in flash, sequential, word loads at byte-granular addresses (row length
  `kernel_x x kernel_y x input_ch` is often not a multiple of 4, so every other row is unaligned); activations in the
  arena (RAM), re-read in full for every pair of weight rows; per output channel one load each from the per-channel
  multiplier, shift, and bias arrays; outputs one byte store each.
- **Weight:** **[S]** `arm_nn_mat_mult_kernel_s8_s16`: per 4 columns 2 weight words + 4 activation words for 16
  multiply-accumulates, so 0.375 loads per MAC; `vec_mat_mult_t_s8`: per 4 columns 2 weight words + 1 activation
  word for 8 MACs. **[E]** Convolution and fully connected layers carry over 90 % of a CNN's MACs (e.g. MobileNet,
  the keyword-spotting DS-CNN), so this pattern is most of an inference's accesses.
- **Time:** no. **Working set:** one layer's weights (KB to hundreds of KB, flash) and two activation buffers
  (arena).

**NN4 Patch gather (im2col).** For each output pixel the input window's rows are copied into a scratch buffer (runs
of `kernel_ch` bytes from rows `input_x x input_ch` apart), padding filled with a constant, then widened to int16.
- **Where:** cmsis-nn `Source/ConvolutionFunctions/arm_convolve_s8.c:141-206` (gather, `arm_memcpy_s8`,
  `arm_memset_s8`), `:242-250` (widen to int16 into the column buffer).
- **Accesses:** strided reads of the input activation (RAM: runs of `kernel_ch x kernel_x` bytes at stride
  `input_x x input_ch`), sequential writes of the scratch (byte), then sequential byte reads and halfword writes.
- **Weight:** **[S]** per output pixel `kernel_x x kernel_y x input_ch` bytes copied and as many widened: each input
  byte gathered up to `kernel_x x kernel_y / stride^2` times (9 times for 3x3 stride 1).
- **Time:** no. **Working set:** the scratch, `2 x (rhs_cols x 2 + rhs_cols)` bytes (two columns).
- **Notes:** 1x1 convolutions skip it and read the input in place (`arm_convolve_1x1_s8_fast.c:176`).

**NN5 Weight-sum pre-pass.** Before each pair of weight rows the kernel sums each row's int8 values byte by byte to
fold the input offset into the bias.
- **Where:** cmsis-nn `Source/NNSupportFunctions/arm_nn_mat_mult_nt_t_s8.c:238-242`.
- **Accesses:** two sequential signed-byte load streams over flash, a row apart.
- **Weight:** **[S]** one byte load per weight per call, against 0.5 word loads per weight in the main loop of
  NN3, so about two thirds of the weight loads of a 1x1 convolution are bytes.
- **Time:** no. **Working set:** two weight rows.

**NN6 Channel-last depthwise reads.** Depthwise convolution reads 4 channels of weights and of the int16 column
buffer at a stride of `input_ch` per kernel tap.
- **Where:** cmsis-nn `Source/ConvolutionFunctions/arm_depthwise_conv_s8_opt.c:212-330` (`row_pos += input_ch << 1`,
  `col_pos += input_ch << 1`).
- **Accesses:** strided word loads from flash (weights, stride `input_ch` bytes, unaligned when `input_ch % 4 != 0`)
  and from the arena (column buffer, halfwords, stride `2 x input_ch` bytes); im2col as NN4 per output pixel.
- **Weight:** **[S]** per output pixel and 4 channels: `kernel_x x kernel_y` x (2 weight + 2 column) word loads.
- **Time:** no. **Working set:** `kernel_x x kernel_y x input_ch` x 3 bytes.

**NN7 Operator dispatch loop.** The interpreter walks the operator array and calls each operator's function through
its registration's pointer.
- **Where:** tflite-micro `micro_interpreter_graph.cc:245-290`.
- **Accesses:** sequential struct reads (node, registration), an indirect call per operator.
- **Weight:** **[S]** a few dozen accesses per operator, negligible against NN3 (tens of operators per inference).
- **Time:** no (the optional profiler reads a timer per operator). **Working set:** the node array in the arena.

### LVGL

**LV1 Solid fill as a word store stream.** Filling an opaque rectangle stores two RGB565 pixels per word, eight words
per loop pass, after storing one halfword to reach word alignment, row by row at the buffer's stride.
- **Where:** lvgl `src/draw/sw/blend/lv_draw_sw_blend_to_rgb565.c:296-325`.
- **Accesses:** sequential aligned word stores (an 8-store unrolled body a compiler may turn into `stm`), a halfword
  store at each row's head or tail; rows at `dest_stride` apart, treated as one row when the stride equals the
  width.
- **Weight:** **[S]** half a store per pixel filled. **[E]** a background redraw of a 320 x 240 screen is 38 400
  stores; widget backgrounds repaint every invalidated area.
- **Time:** no. **Working set:** the draw buffer band (LV7).

**LV2 Pixel blend (read-modify-write).** Drawing with opacity, a mask, or an image reads each destination pixel,
mixes it with the source, and writes it back.
- **Where:** lvgl `src/draw/sw/blend/lv_draw_sw_blend_to_rgb565.c:334-440` (color with opacity: reads two pixels,
  writes one word when equal, remembers the last result), `:883-1035` (RGB565 image: `lv_memcpy` per row when opaque,
  mix per pixel otherwise), `:922-945` (mask bytes tested 4 at a time with a word load once aligned).
- **Accesses:** halfword loads and stores of the destination, halfword loads of the source image (flash or RAM),
  byte loads of the A8 mask row (word loads when aligned and the row is 32 wide or more), sequential per row.
- **Weight:** **[S]** per pixel 1 destination load + 1 store (+ 1 source load, + 1 mask byte); skipped pixels (mask 0)
  cost the mask read only.
- **Time:** no. **Working set:** the band, a source image row, a mask row.

**LV3 Per-row mask generation.** Rounded corners, lines, and arcs compute an A8 coverage row: the row buffer is
filled with the opacity, then each active mask multiplies its coverage into the bytes it touches; circle coverage
comes from per-radius tables computed once into the heap.
- **Where:** lvgl `src/draw/sw/lv_draw_sw_fill.c:85,157-158,242-247` (`lv_malloc(clipped_w)`, `lv_memset`, apply),
  `src/draw/sw/lv_draw_sw_mask.c:89-118` (apply all masks), `:401-640` (line masks), `:860-900` (radius: bytes
  written outward from both edges), `:1034-1060` (`circ_calc_aa4`, the radius tables), `:119`
  (`LV_DRAW_SW_CIRCLE_CACHE_SIZE` entries).
- **Accesses:** `memset` of a byte row, byte read-modify-write over the masked span, halfword loads of
  `opa_start_on_y`/`x_start_on_y` and byte loads of `cir_opa` (heap, RAM) per row.
- **Weight:** **[S]** per drawn row `clipped_w` bytes set plus the masked span's bytes per mask; only rows within the
  radius of a corner (the middle rows are filled as LV1, `lv_draw_sw_fill.c:259-290`).
- **Time:** no. **Working set:** one row (`clipped_w` bytes), circle tables of about `6 x radius` bytes each.

**LV4 Copy that falls back to bytes on mismatched alignment.** LVGL's own `memcpy` aligns the destination and copies
words when source and destination share their alignment, and copies byte by byte, 32 per pass, when they do not.
- **Where:** lvgl `src/stdlib/builtin/lv_string_builtin.c:61-130` (`lv_memcpy`), `:137-170` (`lv_memset`); used by
  LV2's image rows and by `lv_draw_buf_copy` (`src/core/lv_refr.c:782-784`).
- **Accesses:** sequential word loads and stores (8 per pass) when aligned alike; sequential byte loads and stores
  otherwise. RGB565 images drawn at an odd x have source and destination 2 bytes out of step, so they take the byte
  path.
- **Weight:** **[S]** per row of w pixels: w/2 word loads and stores, or 2w byte loads and stores.
- **Time:** no. **Working set:** a row.
- **Notes:** only with `LV_USE_STDLIB_STRING == LV_STDLIB_BUILTIN`; with the C library's `memcpy` the behavior is
  that library's.

**LV5 Glyph unpack and code-point search.** Text drawing finds each glyph by binary search of the font's code-point
list in flash and expands its 1-4 bit-per-pixel bitmap into an A8 buffer through a small table.
- **Where:** lvgl `src/font/fmt_txt/lv_font_fmt_txt.c:331-380` (`get_glyph_dsc_id`, `lv_utils_bsearch` over
  `unicode_list`), `:395-416` (kerning pair search), `:139-185` (4 bpp: one byte, two lookups in `opa4_table[16]`,
  two byte stores), `:478-560` (RLE-compressed fonts).
- **Accesses:** halfword loads at halving distances (binary search, flash); sequential byte loads of the bitmap
  (flash), byte loads from a 16-byte table, sequential byte stores into the A8 buffer (RAM); the A8 buffer is then
  the mask of LV2.
- **Weight:** **[S]** per glyph log2(list length) compares, `box_w x box_h / 2` bitmap bytes at 4 bpp (a 16-pixel
  font: about 60-120 bytes per glyph).
- **Time:** no. **Working set:** the font (KB to tens of KB, flash), one glyph's A8 buffer.

**LV6 Band rendering into a partial frame buffer.** The screen is redrawn per invalidated area, in bands of as many
rows as fit in the draw buffer; each band is drawn by all overlapping widgets back to front, then handed to the flush
callback, alternating between two buffers if given.
- **Where:** lvgl `src/core/lv_refr.c:638-676` (join invalidated areas, up to `LV_INV_BUF_SIZE` = 32,
  `src/display/lv_display_private.h:30`), `:796-850` (bands of `max_row` rows), `:1353-1390` (`get_max_row`),
  `:677-790` (direct mode: copy areas between the two full buffers), `src/display/lv_display.c:505-575`
  (buffers, render modes).
- **Accesses:** each band's pixels written several times (overdraw: background LV1, then LV2 per layer), sequential
  within rows; the buffer then read by the flush (DMA or the CPU: the fact base's patterns F and H, about 300 KB per
  frame, facts/firmware.md §1).
- **Weight:** **[S]** pixels written per frame = sum over widgets of their visible area within invalidated areas;
  **[E]** overdraw 2-4 for typical screens (background, widget body, border, text), needs [M] on a demo.
- **Time:** yes: the refresh runs from a timer (`LV_DEF_REFR_PERIOD`, 33 ms by default) on the tick
  `lv_tick_inc` the port drives.
- **Working set:** the draw buffers, 1/10 of the screen to the full screen each (320 x 240 RGB565: 15-150 KB).

**LV7 Hot draw code placed in RAM.** Pixel loops carry an attribute meant to place them in fast memory (ITCM or SRAM).
- **Where:** lvgl `lv_conf_template.h:2511-2514` (`LV_ATTRIBUTE_FAST_MEM`, empty by default), applied at
  `src/draw/sw/blend/lv_draw_sw_blend_to_rgb565.c:266,445,502-1434`, `src/draw/sw/lv_draw_sw_mask.c:89,401,518`,
  `src/stdlib/builtin/lv_string_builtin.c:61,137`.
- **Accesses:** instruction fetch from RAM for the functions of LV1-LV4 when configured; copied there by the startup
  code (not LVGL's).
- **Weight:** **[S]** all instructions of LV1-LV4 when set; zero by default.
- **Time:** no. **Working set:** those functions' code (a few KB).

## Properties that distinguish these accesses

- **Width:** bytes dominate where data is a stream of octets (FatFs fields FF1, littlefs CRC LF2, masks LV3, glyphs
  LV5, the NN weight sums NN5, im2col NN4); halfwords in q15 DSP and RGB565 blending; words in crypto, f32 DSP, and
  the int8 kernels' main loops, which pack 4 bytes per load.
- **Alignment on purpose:** word loads at byte-granular addresses are a design choice in Mbed TLS (MT2), CMSIS-DSP
  (DS1) and CMSIS-NN (NN3, NN6), all through a 4-byte `memcpy` or packed type that becomes an unaligned `ldr` on
  Armv7-M/v8-M Mainline. LVGL instead aligns before word access (LV1 head store, LV4 fallback) and FatFs avoids word
  access altogether (FF1).
- **Region:** read-only data in flash is a large share where a library is table- or weight-driven: model weights
  (NN2-NN3), DSP twiddles and bit-reversal tables (DS3, DS4), fonts (LV5), CRC and upcase tables (LF2, FF3), AES
  tables with `MBEDTLS_AES_ROM_TABLES` (MT1).
- **Order:** sequential streams dominate (DS1, DS2, NN3, LV1, LV2, copies); data-dependent table lookups into small
  tables (MT1, MT3, LF2, LV5) are the second kind; strided (DS3, NN4, NN6), permutation (DS4), backward (LF3), and
  pointer-chasing (FF2, LF5, flatbuffer metadata) occur but carry less volume.
- **Read-modify-write of the same address:** accumulator limbs (MT6), FFT in place (DS3), pixel blending (LV2), mask
  rows (LV3), bitmaps (LF4), constant-time selects (MT9).
- **Reuse distance:** FIR state and NN activations are re-read many times within a call (DS1 passes overlap, NN3
  re-reads the activation per row pair); weights in flash are read once per inference (fully connected) or per
  pixel group (convolution).
- **Data-independent access order on purpose:** MT9 reads whole tables regardless of the secret, which makes it a
  full scan where a lookup would do.
- **Stack:** fixed-size work areas rather than deep recursion: SHA-256's 288 bytes (MT4), AES's 32 (MT1), littlefs's
  8-byte chunks and 2-frame explicit traversal stack (LF1, LF3), FatFs's 512-byte name buffer with `FF_USE_LFN == 2`
  (FF3); each zeroed after use in Mbed TLS (MT8).
- **Heap per operation:** Mbed TLS big numbers (MT7) and LVGL mask rows (LV3) allocate and free inside a hot path;
  TFLM never allocates after set-up (NN1).
- **Copies:** every library moves buffers whole (MT5, MT10, FF4, LF1, LV4); their alignment cases differ (LV4's byte
  fallback, FatFs's DMA bounce buffer when not 32-byte aligned).
- **Multiple-register transfers:** likely in unrolled stores and copies (LV1's 8 words, LV4, `memcpy`, FIR's
  unrolled state append); explicitly avoided in Mbed TLS's limb loop (`bn_mul.h:787-796`).
- **Code in RAM:** only LVGL marks it (LV7), and off by default.
- **Time:** none of these patterns depends on guest time except LVGL's refresh timer (LV6) and the storage drivers'
  timeouts (FF4); DSP and NN run at the rate their caller sets.
- **Peripheral registers:** none in the libraries themselves; their ports reach the fact base's patterns.

## Patterns significant in one project alone

Proposed threshold: a pattern counts alone when it carries over a quarter of its project's accesses in the
project's main use, because then a benchmark without it misrepresents that project however the rest is weighted.

- **NN3 int8 multiply with word loads of 4 weights from flash** (CMSIS-NN): **[E]** over 80 % of an inference's
  accesses (0.375 loads per MAC; convolution and fully connected hold over 90 % of the MACs). Its unaligned flash
  loads and activation reuse appear nowhere else at this volume. Needs [M] for the share.
- **MT6 limb multiply-accumulate** (Mbed TLS handshake): **[E]** most of the accesses of an ECDHE/ECDSA or RSA
  handshake (3 accesses per limb product, thousands of field multiplies). MT1-MT3 take its place in the data phase
  (about 500-650 accesses per 16-byte AES-GCM block).
- **DS1 FIR and DS3 FFT** (CMSIS-DSP): **[S]** each is the whole of its call; which one dominates depends on the
  application's pipeline.
- **LV1/LV2 pixel streams** (LVGL): **[E]** the bulk of rendering, times the overdraw (LV6); needs [M] on a demo.
- **LF1 small reads and LF2 CRC** (littlefs): **[E]** most of a mount or a directory lookup; the descriptor checks
  per 4-8 bytes read are particular to it.
- **FF1/FF4 sector window and copies** (FatFs): **[S]** a sector transfer per 512 bytes of data and byte-assembled
  fields for all metadata.

## What could not be read

- The flatbuffers headers are not in the tflite-micro tree at this commit (fetched at build time), so the model
  metadata reads (NN2) are described from `micro_allocator.cc` only.
- `SRAM_DISK_BASE_ADDR` (FatFs RAM disk) is the board's, not in the suite; the region is external or internal RAM
  by configuration.
- Every **[E]** share above that says "needs [M]" needs a run; these are source-only suites, so none was made.
