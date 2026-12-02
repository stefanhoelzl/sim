# Study: stacks

Status: reader's notes, input to the report

Paths are relative to each project's tree at the pinned commit. Weights are per unit the code names (per packet,
per byte, per tick); "MSS" is lwIP's default `TCP_MSS` 536 (`src/include/lwip/opt.h:1353`).

## Projects read

| Suite | Commit | Subsystems read |
|---|---|---|
| lwip | 77dcd25a72509eb83f72b033d219b1d40cd8eb95 (STABLE-2_2_1) | `src/core/pbuf.c`, `inet_chksum.c`, `memp.c`, `mem.c`, `timeouts.c`; what they serve: `ipv4/ip4.c` input, `tcp_in.c` header and PCB lookup, `tcp_out.c` copy, `netif/ethernet.c`, `include/lwip/prot/*.h`, `opt.h` defaults |
| tinyusb | dae3f9a366bfcddbf9dcf1b48d7500286a849539 (0.21.0) | `src/common/tusb_fifo.c`, `tusb_common.h`; `src/device/usbd.c`; called directly: `src/tusb.c` endpoint stream, `osal/osal_none.h` queue, `class/cdc/cdc_device.c`, `tusb_option.h` hardware FIFO settings, `portable/synopsys/dwc2` and `portable/st/stm32_fsdev` call sites |
| nimble | a7a156f28954819e158b62dd613008f22f9cf73b (1.10.0) | `porting/nimble/src/os_mbuf.c`, `os_mempool.c`, `endian.c`; `nimble/host/src/ble_att_svr.c`; `nimble/controller/src/ble_ll_sched.c`, `ble_ll.c` PDU callbacks; `nimble/drivers/nrf5x/src/ble_phy.c` PDU copy (read for its C and inline assembly) |
| openthread | bc967cb5ef3f9a5cc880d2327b1c7a222768bb99 (v2026.12.0) | `src/core/common/message.cpp/.hpp`, `pool.hpp`, `frame_data.cpp`, `encoding.hpp`, `timer.cpp`; `src/core/mac/mac_frame.cpp`, `mac_types.cpp`, `sub_mac.cpp`; `src/core/crypto/aes_ccm.cpp` (called by the MAC) |
| coremqtt | 04845c6a8e5f9cf2d232f1c6e80baeb81302e690 (v5.0.2) | `source/core_mqtt.c` receive loop and topic match, `core_mqtt_serializer.c`, `core_mqtt_serializer_private.c`, `core_mqtt_state.c` |
| nanopb | 93550bb52a6216a7396d0a168a42b3a88223d811 (0.4.9.3) | `pb_encode.c`, `pb_decode.c`, `pb_common.c` (the field iterator both call) |

Licenses at the commit, from the trees' license files: lwIP BSD-3-Clause (`COPYING`), TinyUSB MIT, NimBLE Apache-2.0,
OpenThread BSD-3-Clause, coreMQTT MIT, nanopb zlib; as `firmware-profile.md` lists them.

## Patterns

### P1 Internet checksum over a byte run
Sums a packet's bytes as 16-bit words, from any start address, into a 32-bit accumulator.
- **Where:** lwip `src/core/inet_chksum.c:133-173` (algorithm 2, the default, `:56-60`): one byte to reach an even
  address, then a halfword loop `:149-152`; `:188-255` (algorithm 3): halfword to reach a word, then two 32-bit loads
  per iteration with carry add-back `:213-225`; per pbuf of a chain `:266-279`, `:575-580`; IP header check
  `src/core/ipv4/ip4.c:534`; copy and sum `inet_chksum.c:603-606`.
- **Accesses:** RAM, read only, sequential; 16-bit (algorithm 2) or 32-bit (algorithm 3) loads; the run starts at
  any byte (an odd start is one byte load, then halfwords); one dangling byte at the end.
- **Weight:** [S] per received or sent TCP/UDP segment, every byte of header and payload once: an MSS segment is
  20 + 556 bytes, 288 halfword loads or about 145 word loads; per received IP packet a further 20-byte header sum.
  With hardware checksum offload (`CHECKSUM_CHECK_*`/`CHECKSUM_GEN_*` options) it disappears.
- **Time:** none.
- **Working set:** the packet, up to `PBUF_POOL_BUFSIZE` (MSS + 40 + 14 = 590 bytes by default) per pbuf.
- **Notes:** the algorithm is a port option (`LWIP_CHKSUM_ALGORITHM`, `LWIP_CHKSUM`); many ports supply their own
  assembler sum. GCC may combine the halfword loop's loads only at -O3.

### P2 Chained-buffer walk with per-segment copy
Copies a byte range into or out of a packet that is a linked list of fixed-size buffers: skip whole buffers by
length, then `memcpy` each contiguous piece.
- **Where:** lwip `src/core/pbuf.c:1061-1090` (`pbuf_copy_partial`), `:1236-1270` (`pbuf_take`), `:989-1020`;
  nimble `porting/nimble/src/os_mbuf.c:454` (`os_mbuf_copydata`), `:278-342` (`os_mbuf_append`, walk to the tail,
  then fill and allocate); openthread `src/core/common/message.cpp:540-594` (`GetFirstChunk`: walk buffers to an
  offset), `:623-638` (`ReadBytes`), `:738-754` (`WriteBytes`, `memmove` per chunk); nimble controller TX
  `nimble/controller/src/ble_ll.c:1312-1326` (copy of an mbuf chain into the radio's PDU buffer).
- **Accesses:** RAM. The walk: pointer chasing over buffer headers (next pointer, 16-bit length, payload pointer;
  2-4 loads per buffer). The copy: sequential reads and writes, by `memcpy`, so word or multi-register transfers
  where both ends share alignment, byte or misaligned word otherwise; the payload offset inside a buffer is usually
  not a multiple of 4 (lwIP TCP data starts 54 bytes into the frame, 54 mod 4 = 2).
- **Weight:** [S] per packet, once per copy, every payload byte read and written once: lwIP copies a received
  segment's payload to the application once (`pbuf_copy_partial` from netconn/sockets) and a sent one once
  (`tcp_out.c:104` `MEMCPY` into the segment); OpenThread reads every header field through `ReadBytes` (P10) and
  writes each frame through it. Chain length: lwIP pool pbufs hold one MSS, so a segment is 1-2 buffers; NimBLE
  `MSYS_1_BLOCK_SIZE` 292 (`porting/nimble/include/syscfg/syscfg.h:359`) holds one 251-byte PDU; OpenThread
  buffers are 128 bytes on a 32-bit target (`config/misc.h:224`, minus a header), so a 127-byte 802.15.4 frame or a
  1280-byte IPv6 message is 2 to 11 buffers.
- **Time:** none.
- **Working set:** the chain: 1-11 buffers of 128-600 bytes, plus the flat buffer.
- **Notes:** each project's walk restarts from the head on every random-offset read (OpenThread `GetFirstChunk`),
  so reading N fields of a long message walks the chain N times.

### P3 Fixed-block pool, free list as a stack
Allocates and frees equal-size blocks by popping and pushing the head of a singly linked free list, under a
critical section.
- **Where:** lwip `src/core/memp.c:245-305` (pop `:268`, `*desc->tab = memp->next`), `:359-394` (push); nimble
  `porting/nimble/src/os_mempool.c:328-364`, `:367-394`; openthread `src/core/common/pool.hpp:71,81`
  (`LinkedList` pop and push), used by `message.cpp:111-158` (`NewBuffer`, `FreeBuffers` walking a chain).
- **Accesses:** RAM, 32-bit, natural alignment: load head, load the block's next word, store head (3 accesses);
  free: store next, store head; plus a counter read-modify-write (`mp_num_free`, statistics). The blocks are reused
  LIFO, so the most recently freed block, still in the program's recent working set, comes back first.
- **Weight:** [S] per packet: lwIP 1 pool pbuf per received frame of up to one MSS, plus a `MEMP_TCP_SEG` per sent
  segment; NimBLE 1-2 mbufs per PDU; OpenThread 1 buffer per 128 bytes of message. Small (5-10 accesses) against
  P1/P2's hundreds per packet.
- **Time:** none.
- **Working set:** the pool: lwIP 16 pbufs of 590 bytes by default (`opt.h:593,1617`), NimBLE 12 x 292
  (`syscfg.h:355-359`), OpenThread 44 x 128 (`config/misc.h:205`); 3-10 KB.
- **Notes:** the critical section is an interrupt mask (`SYS_ARCH_PROTECT`, `OS_ENTER_CRITICAL`) around 3-5
  accesses.

### P4 First-fit heap with index-linked headers
Allocates from a byte array by walking headers that link by 16-bit index, splitting the first big-enough free
block; freeing merges with both neighbors.
- **Where:** lwip `src/core/mem.c:818-960` (`mem_malloc`: walk `:858-860`, split `:877-890`), `:461-500`
  (`plug_holes`), struct `:336-347`.
- **Accesses:** RAM; pointer chasing by index (16-bit `next`/`prev`, 8-bit `used`) through the heap, forward;
  4-6 header writes per split or merge; header fields 16- and 8-bit at natural alignment.
- **Weight:** [S] per `PBUF_RAM` allocation (sent packets in most ports, one per segment or reply); the walk length
  depends on fragmentation, from `lfree`: needs [M] for its length under traffic (bounded by `MEM_SIZE`/header size).
- **Time:** none.
- **Working set:** `MEM_SIZE`, 1 600 bytes by default (`opt.h:308`), set per port to several KB.
- **Notes:** `MEM_LIBC_MALLOC` or `MEM_USE_POOLS` replace it.

### P5 Header room by moving the payload pointer
Prepends or strips a protocol header by moving a buffer's payload pointer into reserved space in front of the data,
then writes the header fields there.
- **Where:** lwip `src/core/pbuf.c:478-550` (`pbuf_add_header_impl`: checks, then `payload`, `len`, `tot_len`
  stores `:546-548`), `:587` (remove); nimble `porting/nimble/src/os_mbuf.c:662` (`os_mbuf_prepend`), `:489`
  (`os_mbuf_adj`); openthread `src/core/common/message.cpp:425-458` (`PrependBytes`, allocating a new head buffer
  and copying when the reserve is short), `:460-536`.
- **Accesses:** RAM: 2-3 header loads and stores of the buffer descriptor (pointer, two 16-bit lengths); then the
  header writes of P6/P7 at the new front, descending through the layers (TCP, IP, Ethernet each write in front of
  the last).
- **Weight:** [S] once per layer per packet, 3-4 layers.
- **Time:** none.
- **Working set:** the buffer descriptor and up to 54 bytes of headers.

### P6 Packed protocol header read and written in place at a 2-mod-4 offset
Reads and writes the fields of a packed header struct laid over the received bytes, where the struct starts at an
offset that leaves its 32-bit fields only 2-byte aligned.
- **Where:** lwip `src/include/lwip/prot/ip4.h:73-97` (packed, `src/include/lwip/arch.h:323-326`), read in
  `src/core/ipv4/ip4.c:479-500`, addresses copied `:549-550`; Ethernet header 14 bytes
  (`include/lwip/prot/ethernet.h:76-83`, `ETH_PAD_SIZE` 0 by default, `opt.h:716-717`), so the IP header sits at
  payload + 14 and its addresses at + 26 and + 30, TCP's at + 34 with `seqno`/`ackno` at + 38 and + 42
  (`prot/tcp.h:56-65`); `src/core/tcp_in.c:230-231` byte-swaps `seqno` and `ackno` in place.
- **Accesses:** RAM; 8-, 16- and 32-bit loads; the 32-bit ones (addresses, sequence numbers) unaligned on purpose
  (2 mod 4) when `ETH_PAD_SIZE` is 0; in-place read-modify-write of two unaligned words per TCP segment; random
  order within the header.
- **Weight:** [S] per packet: about 15-25 field accesses for IP + TCP input, of them 4-6 unaligned words.
- **Time:** none.
- **Working set:** the first 54 bytes of the frame.
- **Notes:** compiler-dependent: on Armv8-M Mainline GCC emits single `ldr`/`str` for packed 32-bit fields (unaligned
  access allowed); with `-mno-unaligned-access` or on v6-M/v8-M Baseline it emits byte loads and shifts. A port that
  sets `ETH_PAD_SIZE` 2 makes the words aligned.

### P7 Endian field assembled from single bytes
Reads or writes a multi-byte field of a wire format one byte at a time with shifts, at any offset, instead of one
wide access.
- **Where:** nimble `porting/nimble/src/endian.c:23-30` (`put_le16`), `:72-80` (`get_le16`), `:99-108`, used e.g.
  `nimble/host/src/ble_att_svr.c:1660,1748`; openthread `src/core/common/encoding.hpp:125,134-138` (big-endian),
  `:297,319` (little-endian); coremqtt `UINT16_DECODE` (`source/core_mqtt_serializer.c:874,1891,2071`), `*pIndex =
  UINT16_HIGH_BYTE` then low byte (`core_mqtt_serializer_private.c:102,463`); nanopb `pb_decode.c` `pb_decode_fixed32`
  byte form unless `PB_LITTLE_ENDIAN_8BIT`.
- **Accesses:** RAM; byte loads or stores, 2 per 16-bit and 4 per 32-bit field, ascending addresses; no alignment
  assumption.
- **Weight:** [S] per field of a header: an ATT request 1-3 fields, an MQTT packet 1-3, a MAC header see P10.
- **Time:** none.
- **Working set:** the header, under 32 bytes.
- **Notes:** GCC at -O2 merges the byte loads of a little-endian read into one unaligned `ldrh`/`ldr` on Armv8-M
  Mainline (the bswap/load-merge pass), not for the big-endian form without `rev`; so the access widths depend on the
  compiler.

### P8 Byte ring with free-running indices and split copy
Writes and reads a byte array as a circular FIFO with two 16-bit indices that run over twice the depth; a transfer
of n bytes is one or two `memcpy` (before and after the wrap).
- **Where:** tinyusb `src/common/tusb_fifo.c:382-396` (`ff_push_n`), `:398-417` (`ff_pull_n`), `:420-441`
  (index advance), `:518-597` (`tu_fifo_write_n_access_mode`), `:656-680` (one byte); struct
  `src/common/tusb_fifo.h:119-132`; used as the device event queue of 16 x 12-byte events
  (`src/osal/osal_none.h:189-227`, `src/device/usbd.c:41-42,419`) and per CDC direction (`src/tusb.c:401-432,469`).
- **Accesses:** RAM; index loads and stores (16-bit, `volatile`), a copy of n bytes sequential in each piece;
  single-byte write for `tu_fifo_write`. The queue copies each 12-byte event in and out (`memcpy` of 12).
- **Weight:** [S] per USB packet: a CDC OUT packet of 64 bytes (full speed) is copied once into the ring and once out
  to the application; per USB event 2 x 12-byte copies (an event per transfer completion, per SOF if enabled at
  1 kHz).
- **Time:** SOF events at 1 per ms when a class asks for them; otherwise per transfer.
- **Working set:** the ring: CDC default `TUD_EPSIZE_BULK_MAX` (64 at full speed, `class/cdc/cdc_device.h:48`) per
  direction, the event queue 192 bytes.

### P9 Copy relay through a device's packet window
Moves a packet between RAM and a peripheral's data window: words to one fixed address (a FIFO), or halfwords to
consecutive addresses with a 4-byte step (a packet memory), with a word-assembling tail for the last 1-3 bytes.
- **Where:** tinyusb `src/common/tusb_fifo.c:152-215` (`tu_hwfifo_write`), `:222-262` (`tu_hwfifo_read`),
  `:264-374` (ring to window across the wrap, a 4-byte stack temporary for the odd bytes); settings
  `src/tusb_option.h:333-358`: DWC2 (the U585's OTG_FS) 32-bit at a fixed address, STM32 FSDEV packet memory 16-bit
  data at a 4-byte address step (512-byte PMA) or 32/32 (2 KB PMA); call sites
  `src/portable/synopsys/dwc2/dcd_dwc2.c:879-882,945-947`, `src/portable/st/stm32_fsdev/dcd_stm32_fsdev.c:306,363,736`.
- **Accesses:** peripheral registers or packet memory, 16- or 32-bit, one direction per transfer; the RAM side is
  read or written with unaligned word loads (`tu_unaligned_read32`, `tusb_common.h:262-330`); the window side is a
  fixed address (fact base pattern D, facts/firmware.md §1) or a strided address walk (new: an address that
  advances by 4 while the data is 2 bytes).
- **Weight:** [S] per USB packet: 16 accesses per 64-byte packet at 32 bits, 32 at 16 bits; the CDC path copies each
  byte three times (application to ring P8, ring to endpoint buffer `src/tusb.c:411`, buffer to window), so 2 RAM
  copies per window copy.
- **Time:** none in the copy; the packet rate is the host's (one bulk packet per frame slot).
- **Working set:** one packet, 64 bytes (full speed) or 512 (high speed).

### P10 Header field read out into a stack copy
Copies a fixed-size header object out of a (chained) message into a local variable, by `memcpy`, then reads the
fields from the copy.
- **Where:** openthread `src/core/common/message.hpp:940,958` (`Read<ObjectType>` through `ReadBytes`),
  `src/core/common/frame_data.cpp:43-73` (`ReadUint`: `memcpy` 2/4/8 bytes to the caller's variable, then swap),
  `src/core/mac/mac_frame.cpp:256-330` (MAC header parse: FCF, sequence number, PAN IDs, addresses, each a
  `ReadUint`); tinyusb `src/device/usbd.c:1080-1086` (8-byte SETUP request copied into the control state);
  openthread `mac_frame.cpp:881-910` (`TxFrame::CopyFrom`: `memcpy(this, ...)` then the PSDU).
- **Accesses:** RAM: a short `memcpy` (2-40 bytes) from an arbitrary offset to the stack, then naturally aligned
  loads from the stack; the source side unaligned in general.
- **Weight:** [S] per received 802.15.4 frame: 5-8 `ReadUint`/`ReadBytes` calls in the MAC parse; per message the
  MLE/IPv6/UDP layers read their headers the same way (needs [M] for the count per message, many call sites).
- **Time:** none.
- **Working set:** the header (up to about 40 bytes) and a stack slot.

### P11 Length-prefixed record walk
Steps through a sequence of variable-length records where each record's length byte gives the address of the next.
- **Where:** tinyusb `src/common/tusb_common.h:370-378` (`tu_desc_next`), `src/device/usbd.c:1251-1300`
  (`process_set_config` over the configuration descriptor), `:1336,1358` (16-bit total length read unaligned from
  the descriptor); openthread `src/core/mac/mac_frame.cpp:799-826` (`FindHeaderIe`); coremqtt properties
  (`source/core_mqtt_prop_deserializer.c`, length-tagged), nanopb skips unknown fields by wire type and length
  (`pb_decode.c:280` `pb_skip_string`).
- **Accesses:** byte loads at data-dependent addresses, forward; TinyUSB reads the descriptors from flash (`const`
  arrays the application returns from `tud_descriptor_*_cb`), the others from RAM.
- **Weight:** [S] TinyUSB: once per enumeration (SET_CONFIGURATION, GET_DESCRIPTOR), a configuration of about
  10-100 records; a cold path. OpenThread: per received frame with IEs, 1-4 IEs.
- **Time:** none.
- **Working set:** the descriptor set, under 512 bytes; a frame's IEs, under 127 bytes.

### P12 Field-descriptor table in flash, decoded per field
Encodes or decodes a struct by iterating a generated table of packed 32-bit descriptor words in flash, extracting
bit-fields (tag, type, data offset, size) and then storing the value at that offset in the struct with the width
the descriptor gives.
- **Where:** nanopb `pb_common.c:8-90` (`load_descriptor_values`: 1-5 word loads, shifts and masks), `:195-240`
  (`pb_field_iter_find`: scan of descriptor words for a tag, wrapping), `pb_decode.c:1529-1590` (`pb_dec_varint`:
  store of 1, 2, 4 or 8 bytes at `field->pData` by `data_size`), `pb_decode.c:1088` (`pb_decode_inner`).
- **Accesses:** flash: 32-bit loads, sequential through the table with occasional wrap-around scans; RAM: stores of
  8/16/32/64 bits at struct offsets in tag order, natural alignment (the struct is the compiler's), random within
  the struct; the iterator itself (about 40 bytes) on the stack, read and written per field.
- **Weight:** [S] per field of a message: 1-5 descriptor loads plus about 10 iterator accesses, against 1-10 data
  bytes per field, so descriptor and iterator traffic outweighs the payload for small scalar fields [E].
- **Time:** none.
- **Working set:** the message's descriptor table (4-32 bytes per field) and the struct.
- **Notes:** `PB_PROGMEM_READU32` is a plain load on Cortex-M.

### P13 Variable-length integer, one byte per step
Encodes or decodes an integer 7 bits per byte, the top bit marking continuation.
- **Where:** nanopb `pb_decode.c:174-238` (`pb_decode_varint32_eof`), `pb_encode.c:582-614` (`pb_encode_varint_32`,
  into a 10-byte stack buffer, then `pb_write`); coremqtt `source/core_mqtt_serializer_private.c:415-445`
  (`encodeVariableLength`), `source/core_mqtt_serializer.c:1116-1168` (`getRemainingLength`: one transport
  `recv` call per length byte).
- **Accesses:** byte loads (decode) or byte stores (encode), sequential; nanopb's encoder writes to the stack then
  copies 1-10 bytes.
- **Weight:** [S] nanopb: every tag and every integer field, 1-10 bytes each; coreMQTT: 1-4 bytes per packet.
- **Time:** none.
- **Working set:** under 10 bytes per value.

### P14 Byte input through an indirect callback
Reads the input one byte per call through a function pointer that copies one byte and advances a state pointer.
- **Where:** nanopb `pb_decode.c:125-140` (`pb_readbyte` calls `stream->callback(stream, buf, 1)`), `:69-80`
  (`buf_read`: `memcpy` of `count` bytes), `pb_encode.c:53-70`; coremqtt `getRemainingLength` (above, a `recv`
  per byte).
- **Accesses:** per input byte: an indirect call and return (link register, a few stack stores and loads if the
  callee is not a leaf), loads of `stream->state` and `bytes_left`, a store of each back, and a 1-byte copy.
- **Weight:** [S] per varint byte decoded, so per tag and integer: about 8-10 RAM and stack accesses per input
  byte. `PB_BUFFER_ONLY` replaces the call with a direct load (`:133-135`).
- **Time:** none.
- **Working set:** the stream struct (16-20 bytes) and the stack frame.

### P15 Two-pass encode of nested messages
Encodes each submessage twice, first into a sizing stream that writes nothing, then for real, so its length can
precede it.
- **Where:** nanopb `pb_encode.c:733-772` (`pb_encode_submessage`).
- **Accesses:** the descriptor and struct reads of P12 twice per nesting level; output stores only on the second
  pass.
- **Weight:** [S] a field at nesting depth d is read 2^d times.
- **Time:** none.
- **Working set:** the struct and descriptors; the recursion's stack (P20).

### P16 Time-ordered list insertion with wrap-safe compare
Inserts a timer or a scheduled item into a linked list sorted by expiry time, comparing 32-bit times by signed
difference, walking from the head.
- **Where:** nimble `nimble/controller/src/ble_ll_sched.c:240-321` (`LL_TMR_LEQ`/`LL_TMR_GT` on `start_time`,
  `end_time`, with overlap checks and preemption), `:387`; openthread `src/core/common/timer.cpp:155-182`
  (`Timer::Scheduler::Add`, `DoesFireBefore` against now); lwip `src/core/timeouts.c:181-220`
  (`sys_timeout_abs`), `:327-332` (expiry scan).
- **Accesses:** RAM; pointer chasing (TAILQ or singly linked), 2-3 loads per node (next, start, end), then 2-4
  stores to link; natural alignment.
- **Weight:** [S] NimBLE: once per connection event per connection (every connection interval, 7.5 ms to 4 s) and per
  advertising event; OpenThread: per timer start (CSMA backoff, ACK timeout, `sub_mac.cpp:565-581,640`, per frame
  sent); lwIP: per cyclic timer firing (TCP every 250 ms, `include/lwip/priv/tcp_priv.h:117`). The list is short:
  a few to 20 nodes.
- **Time:** yes: the order depends on the current time (`ble_ll_tmr_get()`, `AlarmGetNow()`, `sys_now()`); which
  item comes first changes as time passes and wraps.
- **Working set:** the list nodes, 20-40 bytes each.

### P17 Linear search of a small table or list by key
Finds an entry by comparing a 16-bit key (handle, packet id, port) against each element in turn.
- **Where:** nimble `nimble/host/src/ble_att_svr.c:157-171` (`ble_att_svr_find_by_handle`, singly linked list of
  attribute entries, struct `ble_att_priv.h:148-157`); coremqtt `source/core_mqtt_state.c:440-466` (`findInRecord`
  over an array of 4-byte records); lwip `src/core/tcp_in.c:250,286` (PCB list by ports and addresses).
- **Accesses:** RAM; NimBLE and lwIP: pointer chasing, one next pointer and one or more key loads per node;
  coreMQTT: array with a 4-byte stride, a 16-bit load per element.
- **Weight:** [S] per request or packet: NimBLE per ATT read or write, up to the number of attributes (a GATT
  database of tens to a few hundred entries, mean half); coreMQTT per ack, up to `outgoingPublishRecordMaxCount`
  (application-set, `include/core_mqtt.h:321`); lwIP per segment, the active PCBs (a handful).
- **Time:** none.
- **Working set:** NimBLE 20 bytes per attribute (a few KB); coreMQTT 4 bytes per record; lwIP PCBs of about 160 bytes,
  of which the key fields are read.

### P18 Front-shift of the unconsumed bytes
Moves the bytes left in a receive buffer, or the live entries of an array, down to its start after the first part
is consumed.
- **Where:** coremqtt `source/core_mqtt.c:2513-2521` (`memmove` of the rest of the network buffer after each
  packet), `source/core_mqtt_state.c:472-505` (`compactRecords`, element by element).
- **Accesses:** RAM; an overlapping copy downward (sequential, ascending), widths by `memmove`; the record version
  16- and 8-bit loads and stores per field.
- **Weight:** [S] per received MQTT packet, the bytes that followed it in the buffer (0 to the buffer size, the
  application's network buffer); per removed record, the record count.
- **Time:** none.
- **Working set:** the network buffer (application-sized, often 1-4 KB).

### P19 Byte-wise counter-mode and MAC over a payload
Encrypts and authenticates a frame byte by byte: XOR with a 16-byte key-stream block, XOR into a 16-byte MAC block,
and a block cipher call every 16 bytes.
- **Where:** openthread `src/core/crypto/aes_ccm.cpp:370-434` (`AddPayload`), over a message's chunks `:83`; called
  by `src/core/mac/mac_frame.cpp:489` (`PerformAesCcm`) on every secured frame. The block cipher is
  `otPlatCryptoAesEncrypt` (Mbed TLS or PSA, `crypto/crypto_platform_mbedtls.cpp:130`), outside this group.
- **Accesses:** RAM; per payload byte: one byte load, one byte store, one byte load of the pad, one byte
  read-modify-write of the MAC block, plus index loads and stores of the engine object (`mCtrLength`,
  `mBlockLength`); a 16-byte counter increment per block.
- **Weight:** [S] per secured 802.15.4 frame, every payload byte (up to about 100); about 6-8 accesses per byte
  plus 2 block encryptions per 16 bytes.
- **Time:** none.
- **Working set:** the frame and 64 bytes of engine state.
- **Notes:** a radio with AES hardware (`OPENTHREAD_CONFIG_..._TX_SECURITY` in the radio) takes the TX side.

### P20 Call depth per packet and per message
The stack grows by one frame per protocol layer on the way in, and per nesting level in a decoder.
- **Where:** lwip input `netif/ethernet.c:100` -> `ipv4/ip4.c:479` -> `tcp_in.c:138` -> `tcp_process` ->
  `tcp_receive` -> the application's receive callback; nimble host ATT `ble_att_svr.c:482-490` (handle lookup, then
  `ble_att_svr_read` -> the access callback); nanopb `pb_decode_inner` (`pb_decode.c:1088`) recursing through
  `pb_dec_submessage` per nesting level.
- **Accesses:** the stack; pushes and pops of callee-saved registers (multiple-register transfers, `push {r4-r7,lr}`
  and the like) per call, sequential descending then ascending; local buffers (nanopb's 10-byte varint buffer, a
  16-byte skip buffer `pb_decode.c:91`, the iterator).
- **Weight:** [E] lwIP: 7-9 frames per received TCP segment, about 4-6 saved registers each, so about 80-110 stack
  word accesses per segment; nanopb: one `pb_decode_inner` frame (iterator, fields-seen bitmap, about 100 bytes
  [E]) per nesting level, the call-and-return accesses of P14 per input byte. Needs [M] for the share against the
  packet's data accesses (compiler-dependent).
- **Time:** none.
- **Working set:** 0.5-2 KB of stack [E].

### P21 Descending word copy from a radio buffer into a buffer chain
Copies a received PDU from a word-aligned radio buffer into a chain of mbufs, words from the last toward the first
in each piece, then the 0-3 tail bytes the same way.
- **Where:** nimble `nimble/drivers/nrf5x/src/ble_phy.c:520-600` (`ble_phy_rxpdu_copy`, inline assembly
  `ldr r3, [src, len]; str r3, [dst, len]; subs len, #4` at `:565-575`), radio buffers `:174-179`.
- **Accesses:** RAM; 32-bit loads and stores, both word-aligned (asserted `:531`), descending addresses; then byte
  loads and stores, descending.
- **Weight:** [S] per received PDU, up to 257 bytes (`controller/include/controller/ble_phy.h:79`), so up to 64 word
  pairs; per connection event 1 or more PDUs.
- **Time:** the copy runs in the radio's end-of-packet interrupt, before the next radio event; the deadline is the
  inter-frame space of 150 us.
- **Working set:** the 260-byte radio buffer and 1-2 mbufs.
- **Notes:** nRF only (read only); the other `ble_phy` drivers copy with `memcpy`.

### P22 Byte-reversed copy
Copies a fixed-size field reversing its byte order, one byte per step, the source walked backwards.
- **Where:** openthread `src/core/mac/mac_types.cpp:124-129` (8-byte extended address, `kReverseByteOrder`), used
  in `mac_frame.cpp:458-486` for every extended source or destination address.
- **Accesses:** RAM; byte loads descending, byte stores ascending.
- **Weight:** [S] per frame with extended addressing: 8 loads and 8 stores per address, 1-2 addresses.
- **Time:** none.
- **Working set:** 16 bytes.

### P23 Byte-by-byte comparison of two strings
Compares a received topic name with a subscription filter character by character, branching on wildcards.
- **Where:** coremqtt `source/core_mqtt.c:860-905` (`matchTopicFilter`); lwip `src/core/pbuf.c:1474,1516`
  (`pbuf_memcmp`, `pbuf_memfind`, byte reads across a chain); nimble `os_mbuf.c:565,606` (`os_mbuf_cmpf`,
  `os_mbuf_cmpm`).
- **Accesses:** RAM; two byte-load streams in lockstep, ascending, stopping at the first difference.
- **Weight:** [S] coreMQTT: per received PUBLISH, per subscription the application checks, up to the topic length
  (tens of bytes).
- **Time:** none.
- **Working set:** two strings of 10-100 bytes.

## Properties that distinguish these programs' accesses
- **Byte granularity at any offset.** Most data accesses are bytes or halfwords at offsets the wire format sets
  (P1, P6, P7, P11, P13, P14, P19, P22, P23); whole-word naturally aligned data accesses are the minority outside
  copies and buffer descriptors.
- **Deliberately unaligned wide accesses.** Packed headers at 2 mod 4 (P6), unaligned helpers in USB (P9,
  `tu_unaligned_read16/32`), payload copies whose source and destination differ in alignment (P2), and the compiler's
  merged little-endian reads (P7).
- **Copies dominate the bytes moved.** Each payload byte is read and written 1-3 times per direction (P2, P8, P9,
  P21) and summed once (P1); copies run through `memcpy`/`memmove`, so the width and multiple-register form come
  from the C library and the relative alignment.
- **Pointer chasing over short chains and lists.** Buffer chains (P2), free lists (P3), heap headers (P4), timer and
  schedule lists (P16), handle lists (P17): 1-20 nodes, 2-4 loads per node, nodes allocated from pools so not
  adjacent.
- **Read-only tables in flash, read as 32-bit words or bytes.** nanopb's descriptors (P12) and TinyUSB's
  descriptors (P11).
- **Direction.** Receive paths read more than they write (header parse, checksum, search); the stores are copies and
  buffer descriptor updates.
- **Time enters only through ordering.** Of these patterns only the time-ordered lists (P16) and the radio copy's
  deadline (P21) depend on time; the data patterns are pure functions of the bytes.
- **Indirect calls per item.** nanopb's per-byte callback (P14) and the stacks' per-packet callbacks make
  call-and-return stack traffic a share of the accesses (P20).

## Patterns significant in one project alone
- **P12 and P15 (nanopb):** the descriptor-table decode is the whole of nanopb's work per field; its descriptor and
  iterator accesses outnumber the payload bytes for scalar fields [E], and nested messages multiply them (2^d).
- **P14 (nanopb, coreMQTT's length bytes):** in a stream-callback build every input byte costs an indirect call; this
  is nanopb's dominant overhead per byte of input [E].
- **P19 (OpenThread):** every secured frame's payload goes byte-wise through the CCM loop, about 6-8 accesses per
  byte, more than all other per-byte work in the MAC [E].
- **P1 (lwIP):** the checksum is the only pass over every byte besides the copies; without offload it is one load
  per two bytes on every packet [S].
- **P9's strided window (TinyUSB on FSDEV):** halfword data at a 4-byte address step into packet memory, a shape the
  fact base's catalog (fixed-address FIFO, pattern D) does not have.

The three heaviest by weight, per byte of traffic, are P2 (chained copies), P1 (checksum), and P8/P9 (USB ring and
window relay); per field of a serialized message, P12-P14.

Not read: the lwIP TCP state machine beyond header parse and PCB lookup, OpenThread above the MAC (MLE, 6LoWPAN,
mesh forwarding), NimBLE's link-layer connection state machine beyond the scheduler and PDU copy, coreMQTT's
property serializer in detail; the block ciphers (Mbed TLS, the other group). No run was made; no weight is [M].
