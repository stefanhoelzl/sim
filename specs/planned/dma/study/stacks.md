# Study: stacks

Status: reader's notes, input to the report

The DMA patterns of the communication and storage stacks: their buffers as a DMA sees them, for
[feature 2](../dma-profile.md). Marks as in [the design note](../dma-profile.md#weights): **[S]** bounded by source
(a constant, a configuration default, an example's configuration), **[E]** estimate with its derivation, "needs [M]"
where neither bounds it. Paths are relative to each project's tree at its pin. A transfer is one programmed block
(one start or one list node); a unit is one beat. The fact base already records the SD driver's completion flag and
the circular-ring count reads ([firmware.md](../../../facts/firmware.md), lines 152-156) and the catalog's DMA rows
F and H (lines 55-57). The rates the connections study took for these stacks
(`specs/planned/connections/study/stacks.md` at `caefe55d3`, P2, P3, P8, P13) are reused here: USB full speed up
to 19 000 packets/s per direction, BLE 20-33 connection events/s, Ethernet about 230 received frames/s at
1 Mbit/s.

| Suite | Commit | Subsystems read |
|---|---|---|
| lwip | 77dcd25a72509eb83f72b033d219b1d40cd8eb95 (STABLE-2_2_1) | `src/core/pbuf.c`, `src/core/mem.c` (`ram_heap`), `src/include/lwip/opt.h`, `src/include/lwip/arch.h`, `src/include/lwip/memp.h`, `contrib/examples/ethernetif/ethernetif.c`, `doc/ZeroCopyRx.c`, `doc/doxygen/main_page.h` (cache and DMA notes), `contrib/ports` (searched) |
| tinyusb | dae3f9a366bfcddbf9dcf1b48d7500286a849539 (0.21.0) | `src/portable/synopsys/dwc2` (`dcd_dwc2.c`, `dwc2_common.c`, `dwc2_stm32.h`), `src/portable/st/stm32_fsdev/dcd_stm32_fsdev.c`, `src/common/tusb_fifo.c`, `src/common/tusb_types.h`, `src/common/tusb_mcu.h`, `src/common/tusb_private.h`, `src/tusb.c` (endpoint streams), `src/tusb_option.h`, `src/class/cdc/cdc_device.c`, `src/class/msc/msc_device.c`, `src/class/audio/audio_device.c`, `examples/device/cdc_msc`, `examples/device/audio_test` |
| nimble | a7a156f28954819e158b62dd613008f22f9cf73b (1.10.0) | `nimble/drivers/nrf5x/src/ble_phy.c`, `nimble/drivers/nrf5x/src/phy_priv.h`, `nimble/controller/include/controller/ble_phy.h`, `nimble/controller/syscfg.yml`, `nimble/controller/src/ble_ll.c` (receive start, transmit copy), `nimble/controller/src/ble_ll_conn.c` (transmit call, receive copy), `porting/nimble/src/os_mbuf.c` |
| fatfs | 620520d23f72b49503f7cd030a14197a3598a36a (r0.16 STM32Cube) | `source/drivers/sd` (`sd_diskio.c`, `sd_diskio_dma_standalone.c`, `sd_diskio_dma_rtos.c`), `source/drivers/template/sd_diskio_config.h`, `source/drivers/usb_host/usbh_diskio.c` (alignment check), `source/ff.c` (`disk_read`, `disk_write` callers), `source/ff.h` (`FATFS`, `FIL`), `source/ffconf_template.h` |
| stm32cubeu5 | as in `corpus/suites.toml` | `Drivers/STM32U5xx_HAL_Driver/Src/stm32u5xx_hal_sd.c` (`HAL_SD_ReadBlocks_DMA`, `HAL_SD_IRQHandler`), `Drivers/STM32U5xx_HAL_Driver/Src/stm32u5xx_ll_sdmmc.c` (`SDMMC_ConfigData`), for FatFs's driver path only |
| openthread | bc967cb5ef3f9a5cc880d2327b1c7a222768bb99 (v2026.12.0) | `include/openthread/platform/radio.h`, `examples/platforms/simulation/radio.c`, `examples/platforms/zephyr`, `src/core/config/mac.h` |
| mbedtls | eafb4a72592addfd5ba1326caad2f3e9adef49ad (v4.3.0) | searched for DMA: `include`, `library`, `programs`, `tf-psa-crypto` |
| littlefs | 6cb4e86540eca0d9ba62500a298385c9d863c8be (v2.11.3) | `lfs.c` (block device calls, buffer set-up), `lfs.h` (configuration), `lfs_util.h` (`lfs_malloc`) |
| coremqtt | 04845c6a8e5f9cf2d232f1c6e80baeb81302e690 (v5.0.2) | searched for DMA: `source` |
| nanopb | 93550bb52a6216a7396d0a168a42b3a88223d811 (0.4.9.3) | searched for DMA: whole tree |

Absent from the trees: an Ethernet MAC driver for lwIP (`contrib/ports` holds only `freertos`, `unix`, and `win32`,
none with a MAC; the STM32U585 has no Ethernet MAC), so the descriptor ring is recorded from the driver template and
the zero-copy example, not from a driver; OpenThread's hardware radio platforms (`examples/platforms` holds only
`simulation` and a `zephyr` build stub); the SDMMC's own DMA programming beyond the HAL calls FatFs makes.

## Patterns

### P1 Ethernet frames received by the MAC's DMA into buffers named by a descriptor ring
- **Where:** lwip `contrib/examples/ethernetif/ethernetif.c:185-249` (`low_level_input`: take the length, allocate a
  `PBUF_POOL` chain, read the frame into it, acknowledge; the comment at `:211-217` names the other form, pbufs
  handed to a DMA MAC ahead and trimmed to the received length), `:256-275` (hand the frame to `netif->input`);
  `doc/ZeroCopyRx.c:1-45` (zero copy: the receive interrupt wraps the descriptor's buffer in a custom pbuf with
  `pbuf_alloced_custom`, and the pbuf's free function invalidates the cache and returns the descriptor to the MAC);
  `src/core/pbuf.c:237-274` (`PBUF_POOL` chains), `:364-390` (`pbuf_alloced_custom`, payload in caller memory);
  `doc/doxygen/main_page.h:189-209` (lwIP writes into received pbufs, so a buffer must be cleaned or invalidated
  before it goes back to the DMA; cache-line alignment).
- **What firmware and the DMA do:** the MAC's DMA writes each received frame into the buffer that the next RX
  descriptor it owns points to, sets the descriptor's length and status, and clears its owner bit. The driver,
  woken by the receive interrupt, reads the descriptor, then either copies the frame into pool pbufs and gives the
  buffer back at once, or passes the buffer itself up the stack as a `PBUF_REF` custom pbuf and gives it back when
  the stack frees it.
- **Endpoints:** MAC receive FIFO (inside the MAC) to plain memory.
- **Pacing:** the MAC's receive path, frame by frame as the wire delivers.
- **Transfers per second [E]:** one per received frame: about 230 frames/s for a TCP stream at 1 Mbit/s with the
  default MSS of 536 (`opt.h:1353`), the connections study's figure; a full 100 Mbit/s link of 1514-byte frames is
  about 8 100 frames/s, the upper bound.
- **Units per transfer, bytes per unit [S]/[E]:** a 590-byte frame for MSS 536 (`PBUF_POOL_BUFSIZE`, `opt.h:1617`:
  MSS + 20 + 20 + 14), 1514 bytes at most; units of 4 bytes **[E]** (a 32-bit bus master), so 148 units per
  590-byte frame.
- **Core accesses while it runs:** none to the frame being written; the core reads only descriptors the MAC has
  released and frames already complete. Per frame after completion it reads the whole frame once (the copy, or the
  stack's header parsing in the zero-copy form) and writes into it in the TCP path (`main_page.h:194-203`).
- **Start and finish [E]:** no start per frame: the ring runs continuously once enabled. Finish: the port's 5-20
  register accesses (status read and clear, the ring's tail pointer or a poll-demand write) as in the connections
  study, plus 2-4 descriptor words read and 1-2 written (P3); 150-400 instructions in the driver before
  `netif->input`.
- **Completion observed by:** the receive interrupt, then a read of each descriptor's owner bit; or the same owner
  bit read from a polled main loop (`NO_SYS`).
- **Mode:** linked list (a descriptor ring, P3).
- **Widths:** same on both sides; with `ETH_PAD_SIZE` (default 0, `opt.h:717`) the driver offsets the frame by 2
  bytes so the IP header lands word-aligned.
- **Buffers lie:** in the copy form, in the driver's own receive buffers (a section of the port's choosing), copied
  into `PBUF_POOL` pbufs from a static `memp` pool (`memp.h:95-96`, 16 pbufs of 590 bytes, `opt.h:593`); in the
  zero-copy form the DMA writes the pbuf payload directly. `MEM_ALIGNMENT` defaults to 1 (`opt.h:300`), so neither
  form is cache-line aligned unless the port raises it (`arch.h:266-294`).
- **Channels at once:** one receive ring, beside P2's transmit ring.
- **Polled form:** yes: the `NO_SYS` main loop polls the interface (the connections study's P2).
- **Notes:** a frame longer than one pool pbuf spans a chain, so a DMA writing pool pbufs directly needs one
  descriptor per pbuf (3 for 1514 bytes).

### P2 Ethernet frames sent by the MAC's DMA from a pbuf chain, one descriptor per pbuf
- **Where:** lwip `contrib/examples/ethernetif/ethernetif.c:126-180` (`low_level_output`: start, one send per pbuf in
  the chain, signal the end; the note at `:130-134` asks the driver to wait for space in the DMA queue rather than
  drop); `src/include/lwip/opt.h:485-492` (`MEMP_NUM_FRAG_PBUF`: fragments stay referenced while a DMA MAC still
  sends them after `netif->output` returns), `:1475-1488` (`TCP_OVERSIZE` 1 for scatter-gather DMA that needs aligned
  fragments), `:1726-1748` (`LWIP_NETIF_TX_SINGLE_PBUF` for a MAC without scatter-gather, at the cost of a copy).
- **What firmware and the DMA do:** the driver writes one TX descriptor per pbuf of the chain (address, length, first
  and last flags), hands them to the MAC by setting their owner bits, and writes the MAC's transmit poll or tail
  register. The DMA reads the pbufs in order and sends one frame. The driver keeps a reference to each pbuf until a
  later pass finds its descriptor released.
- **Endpoints:** plain memory to the MAC's transmit FIFO.
- **Pacing:** the MAC's transmit path.
- **Transfers per second [E]:** one frame per transmitted segment or ACK: about 115 ACKs/s for P1's 1 Mbit/s receive
  stream (one per two segments); a sending stream mirrors P1's rates.
- **Units per transfer, bytes per unit [E]:** a 54-byte ACK (14 + 20 + 20), padded by the MAC to 60 bytes on the
  wire; 1-3 descriptors per frame (Ethernet, IP and TCP headers in one `PBUF_RAM` pbuf, the payload in another or a
  `PBUF_REF`); 4-byte units.
- **Core accesses while it runs:** none to the pbufs sent (the stack keeps them unchanged until released); the core
  reads earlier descriptors' owner bits to reclaim them while the MAC may be sending later ones.
- **Start and finish [E]:** 3-4 descriptor words written per pbuf, one register write to start; reclaim reads one
  word per descriptor; 100-300 instructions per frame.
- **Completion observed by:** an owner-bit read on a later send or a transmit interrupt (the port's choice).
- **Mode:** linked list (P3).
- **Widths:** same on both sides; scatter-gather from several buffers into one frame.
- **Buffers lie:** `PBUF_RAM` pbufs in lwIP's heap, a static array `ram_heap` (`src/core/mem.c:366`, 1600 bytes by
  default, `opt.h:308`), aligned to `MEM_ALIGNMENT`; `PBUF_REF` and `PBUF_ROM` payloads anywhere, application data
  included (`pbuf.c:329-345`).
- **Channels at once:** one transmit ring beside P1's.
- **Polled form:** yes (the transmit path runs in the caller's context; reclaim needs no interrupt).

### P3 Descriptor rings in RAM, written by the core while the MAC's DMA runs
- **Where:** lwip `doc/ZeroCopyRx.c:9-23` (the free function returns a descriptor to the MAC from whatever context
  frees the pbuf), `:25-45` (the receive interrupt takes a descriptor);
  `contrib/examples/ethernetif/ethernetif.c:211-217`, `:130-134`. lwIP bounds only the ring's indirect sizes: pool
  pbufs (16, `opt.h:593`) and in-flight fragments (15, `opt.h:485-492`).
- **What firmware and the DMA do:** both rings live in RAM. The DMA reads the next descriptor it owns, moves the
  frame, writes status and length back, and clears the owner bit. The core reads released descriptors and writes
  fresh ones (buffer address, length, owner bit set) while the DMA works on others of the same ring.
- **Endpoints:** descriptors are plain memory read and written by both the core and the DMA.
- **Pacing:** that of P1 and P2.
- **Transfers per second [E]:** no transfer of its own: one descriptor fetch and one write-back per frame, about
  345 descriptor round trips/s for P1's and P2's 1 Mbit/s rates, about 8 100 per direction at 100 Mbit/s.
- **Units per transfer, bytes per unit [E]:** a 16-byte descriptor (4 words, the common layout of STM32's and most
  MACs' rings; lwIP defines none) read and 16 bytes written back per frame.
- **Core accesses while it runs:** per frame, 2-4 descriptor words read and 3-4 written, in descriptors next to the
  ones the DMA is using; in the zero-copy form the return happens whenever the stack frees the pbuf, so the core
  rewrites receive descriptors at a time unrelated to the frame the DMA is writing.
- **Start and finish:** counted in P1 and P2.
- **Completion observed by:** the owner bit, a RAM word the DMA writes.
- **Mode:** linked list, circular, typically 4-16 descriptors per direction **[E]**, written by the driver at start and
  after each frame.
- **Buffers lie:** a section of the port's choice (often non-cacheable, since descriptors are shared word by word).
- **Polled form:** yes: the owner bit is itself a RAM word the core polls.

### P4 USB OUT data written by the controller's DMA into a static endpoint buffer, one transfer per request
- **Where:** tinyusb `src/portable/synopsys/dwc2/dcd_dwc2.c:366-431` (`edpt_schedule_packets`: size and packet count
  into the endpoint's size register, the buffer address into its DMA address register, then enable),
  `:1021-1073` (`handle_epout_dma`: on transfer complete, read the remaining size, invalidate the buffer, post the
  event), `:1089-1129` (endpoint scan of `DAINT`), `:1264-1270` (OUT interrupt only in DMA mode), `:130-135` (DMA only
  when built in and the core reports internal DMA in `GHWCFG2`), `:258-264` (buffer DMA only; scatter/gather not
  supported); `dwc2_common.c:236-239` (DMA enabled at core reset, INCR4 bursts); `src/class/cdc/cdc_device.c:64-77`,
  `:254-263` (CDC's endpoint buffers when the endpoint has no dedicated hardware FIFO), `:470-511` (on completion
  copy into the FIFO, re-arm); `src/common/tusb_private.h:168-172` (the copy), `src/tusb.c:444-473` (re-arm for as
  much as the FIFO has room, in whole packets, at most the endpoint buffer); `src/class/msc/msc_device.c:91-93`.
- **What firmware and the DMA do:** the class asks the driver for a transfer of N bytes into its endpoint buffer; the
  driver writes the size, packet count, and buffer address, and enables the endpoint. The controller's internal DMA
  writes each received packet into the buffer and raises transfer complete when the count is reached or a short
  packet ends it. The interrupt handler reads the remaining size, invalidates the cache, and queues an event; the
  class, in `tud_task`, copies the data into its software FIFO (CDC) or processes it in place (MSC) and starts the
  next transfer.
- **Endpoints:** the controller's receive FIFO to plain memory.
- **Pacing:** USB OUT packets from the host.
- **Transfers per second [S]/[E]:** at full speed one transfer per 64-byte packet for CDC (the endpoint buffer is
  one packet, `cdc_device.h:53-62`): up to 19 000/s, about 8 000/s for a 500 KB/s stream **[E]**; MSC one transfer
  per 512-byte block (`examples/device/cdc_msc/src/tusb_config.h:112`); isochronous audio one per 1 ms frame, 1 000/s.
- **Units per transfer, bytes per unit [S]:** CDC 64 bytes at full speed, 512 at high speed (example
  `tusb_config.h:103-104`); MSC 512; 4-byte units (INCR4 bursts of words, `dwc2_common.c:238`).
- **Core accesses while it runs:** none; the class touches the buffer only after the completion event.
- **Start and finish [E]:** start 4-5 register accesses (size write, control read, DMA address write, control write;
  frame number read for isochronous) plus a cache clean on cached parts, 40-100 instructions inside a critical
  section; finish: `GINTSTS` and `GINTMSK` reads, one `DAINT` read per endpoint scanned (4-9), the endpoint's
  interrupt read and write, a size read, about 10-15 accesses and 150-300 instructions to the queued event.
- **Completion observed by:** the endpoint's transfer-complete interrupt; the remaining size gives the length.
- **Mode:** single (buffer DMA).
- **Widths:** same on both sides.
- **Buffers lie:** static arrays in `CFG_TUD_MEM_SECTION` (default none, `tusb_option.h:519`, `:567`), aligned to
  4 bytes (`tusb_option.h:525`) or padded to a 32-byte cache line when cache maintenance is on
  (`tusb_types.h:38-54`, `tusb_mcu.h:280-284`); the STM32 port refuses DTCM (`dwc2_stm32.h:401-416`).
- **Channels at once:** one per active OUT endpoint: CDC data and MSC bulk in `cdc_msc`, 2.
- **Polled form:** no; the stack learns of completion only through the interrupt handler's event.
- **Notes:** DMA is off by default (`tusb_option.h:299-313`), and with it off the core moves every word through the
  FIFO window (the slave path, the connections study's P3). STM32's FSDEV controller has no DMA: the core copies
  packet memory in the interrupt (`src/portable/st/stm32_fsdev/dcd_stm32_fsdev.c:76-80`, `:306`, `:360-366`;
  `src/common/tusb_fifo.c:152`, `:222`).

### P5 USB IN data read by the controller's DMA from a static endpoint buffer, refilled from a FIFO before each start
- **Where:** tinyusb `src/portable/synopsys/dwc2/dcd_dwc2.c:407-418` (clean the cache, write the DMA address, enable),
  `:1075-1087` (`handle_epin_dma`); `src/tusb.c:401-422` (copy from the software FIFO into the endpoint buffer, then
  start), `:425-435` (a write starts a transfer once a packet's worth is queued); `src/class/cdc/cdc_device.c:513-520`
  (on completion, start the next from the FIFO); `examples/device/cdc_msc/src/main.c:108-116` (the example echoes
  what it reads); `src/class/audio/audio_device.c:79-145` (isochronous IN and OUT endpoint buffers);
  `examples/device/audio_test/src/tusb_config.h:109-116` (48 kHz, 2 bytes, 1 channel).
- **What firmware and the DMA do:** the class copies up to one endpoint buffer's worth from its FIFO into the endpoint
  buffer, cleans the cache, and the driver writes size, address, and enable; the DMA reads the buffer as the host
  polls the endpoint, and transfer complete arrives after the last packet. The application keeps writing into the
  software FIFO, not the endpoint buffer, while the transfer runs.
- **Endpoints:** plain memory to the controller's transmit FIFO.
- **Pacing:** USB IN tokens from the host.
- **Transfers per second [S]/[E]:** as P4: up to 19 000/s at full speed for CDC; the echo of P4's 8 000/s **[E]**;
  audio 1 000/s.
- **Units per transfer, bytes per unit [S]:** CDC up to 64 bytes (512 at high speed); audio 96 bytes plus one sample
  of margin per frame (48 samples of 2 bytes); 4-byte units.
- **Core accesses while it runs:** none to the endpoint buffer; the core writes the separate software FIFO.
- **Start and finish [E]:** as P4, plus the copy from the FIFO (64 bytes, about 30-60 instructions).
- **Completion observed by:** the transfer-complete interrupt.
- **Mode:** single.
- **Buffers lie:** as P4.
- **Channels at once:** one per active IN endpoint (CDC data, CDC notification, MSC): 2-3.
- **Polled form:** no.

### P6 USB SETUP packets received back to back by DMA, located through the DMA address register
- **Where:** tinyusb `src/portable/synopsys/dwc2/dcd_dwc2.c:76-85` (a 24-byte buffer for 3 SETUP packets in DMA mode),
  `:137-149` (`dma_setup_prepare`: SETUP count 3, the buffer address, enable), `:1024-1043` (on SETUP done the handler
  reads the endpoint's DMA address register and takes the 8 bytes before it as the last SETUP packet).
- **What firmware and the DMA do:** endpoint 0 is armed for up to three SETUP packets; the DMA writes each one after
  the last and advances its address register; the handler reads that register to find the newest packet.
- **Endpoints:** receive FIFO to plain memory.
- **Pacing:** host SETUP packets.
- **Transfers per second [S]:** during enumeration and class requests only (tens per connection); 0 in a steady
  stream.
- **Units per transfer, bytes per unit [S]:** 8-24 bytes, 4-byte units.
- **Core accesses while it runs:** none; after completion the core reads the DMA's current address register, a read
  of the channel's progress instead of a remaining count.
- **Start and finish [E]:** start 3-4 accesses (`dcd_dwc2.c:141-148`); finish as P4 plus the address read.
- **Completion observed by:** the SETUP-done interrupt and a read of the DMA address register.
- **Mode:** single, multi-packet.
- **Buffers lie:** static, `CFG_TUD_MEM_SECTION` (`dcd_dwc2.c:83-85`).
- **Polled form:** no.

### P7 BLE PDUs moved by the radio's EasyDMA through `PACKETPTR`, the header read while the rest still arrives
- **Where:** nimble `nimble/drivers/nrf5x/src/ble_phy.c:174-180` (static, word-aligned transmit, receive, and
  encryption buffers of 257 bytes, `nimble/controller/include/controller/ble_phy.h:79`), `:969-1049` (receive set-up:
  `PACKETPTR` to the receive buffer plus 3, byte-count compare after the first byte), `:1924-2010` (`ble_phy_tx`: the
  link layer copies the PDU into the transmit buffer, the driver writes the 3 RAM header bytes, then `PACKETPTR`),
  `:1358-1470` (receive start: spin until the first byte has arrived, `:1422-1440`, then read the header byte the
  radio wrote and pass it to the link layer, `:1466-1468`; with privacy also `:1448-1456`), `:1224-1355` (receive
  end: move two header bytes in the buffer, `:1346-1350`, pass up), `:520-560` (copy into mbufs, word-aligned);
  `nimble/controller/src/ble_ll.c:1102-1108` (the link layer reads the PDU type from the header byte),
  `:1312-1330` (transmit: copy from an mbuf into the radio's buffer), `:1269`;
  `nimble/controller/src/ble_ll_conn.c:1451`, `:3950`; `porting/nimble/src/os_mbuf.c:454`.
- **What firmware and the DMA do:** for transmit, the core copies the PDU from its mbuf into the static transmit
  buffer and writes the buffer address; the radio's EasyDMA reads it as the radio sends, started by a timer through
  PPI. For receive, the core points the radio at the receive buffer; the EasyDMA writes the header, length, and
  payload as bits arrive. At the address event the core spins on the byte-count event, then reads the header byte
  already in RAM while the radio still writes the payload; at the end the core shifts the header so the payload is
  word-aligned and copies the PDU into an mbuf chain.
- **Endpoints:** plain memory to the radio and the radio to plain memory.
- **Pacing:** the radio's bit clock (1 or 2 Mbit/s), the start set by TIMER0 through PPI.
- **Transfers per second [S]/[E]:** one per PDU: at the default 30-50 ms interval, 20-33 connection events/s, each
  with at least one PDU each way (40-66 transfers/s); more PDU pairs per event as data flows (the connections
  study's P8).
- **Units per transfer, bytes per unit [S]:** 3 RAM header bytes plus 0-27 payload bytes by default
  (`BLE_LL_CONN_INIT_MAX_TX_BYTES` 27, `nimble/controller/syscfg.yml:140-145`), up to 251 (`:131-133`), plus a 4-byte
  MIC when encrypted; byte units **[E]**.
- **Core accesses while it runs:** per received PDU, a spin on the radio's byte-count event register (a few to tens
  of reads, the connections study's P6), then 1-2 reads of the header byte in the destination while the EasyDMA
  still writes the rest (`ble_phy.c:1448-1468`, `ble_ll.c:1108`); with privacy, one write of the address-resolution
  block's pointer into the same buffer (P9). None on transmit.
  The link layer takes the PDU type from that byte while it advertises or scans; in a connection the byte only goes
  to a trace call (`ble_ll.c:1108-1117`), empty by default (`syscfg.yml:51-54`,
  `nimble/controller/include/controller/ble_ll_trace.h:80-83`), so the compiler may drop the read.
- **Start and finish [E]:** start about 4-8 radio register writes per PDU (pointer, event clears, shortcuts,
  interrupt enable) inside the 10-30 of the connections study's P8; finish a few event reads and the copy, 300-1 200
  instructions.
- **Completion observed by:** the radio's DISABLED interrupt (the end event shortcut to disable); the address event
  interrupt and a byte-count event spin for the header.
- **Mode:** single, one buffer per direction, reused for every PDU.
- **Widths:** same on both sides; the RAM layout carries a byte (S1) the air does not.
- **Buffers lie:** static, word-aligned arrays; the receive pointer is deliberately 3 bytes past a word boundary.
- **Channels at once:** one radio EasyDMA, plus P8's CCM and P9's AAR when on.
- **Polled form:** no; the radio interrupts carry the timing.

### P8 BLE encryption by the CCM's EasyDMA, chained to the radio's
- **Where:** nimble `nimble/drivers/nrf5x/src/ble_phy.c:976-990` (receive: the radio writes the encryption buffer, the
  CCM reads it and writes the decrypted PDU into the receive buffer, started at the address event through PPI),
  `:1957-1968`, `:1985-2004` (transmit: the CCM reads the encryption buffer the core filled, writes the transmit
  buffer, key-stream then crypt by shortcut, the radio reads the result), `:1256-1278` (receive end: spin on the CCM's
  end event, read MIC status), `:330-349` (a 268-byte static scratch area, the 33-byte key, counter, and IV block the
  CCM reads through `CNFPTR`), `:1797-1800` (counter set per packet), `:1562-1574` with `phy_priv.h:28-30` (the
  nRF52840 header-mask workaround); `nimble/controller/syscfg.yml:241-245` (encryption on for any role).
- **What firmware and the DMA do:** for transmit, the core writes the plaintext PDU into the encryption buffer and the
  CCM's three pointers, then starts the key stream; the CCM writes the ciphertext and MIC into the transmit buffer,
  which the radio reads as it sends. For receive, the radio writes ciphertext into the encryption buffer while the
  CCM, started at the access address, decrypts it into the receive buffer behind the radio. At the receive end the
  core spins until the CCM reports done. With the workaround, the core fills the transmit buffer's first word with
  0xFF, and on the key-stream interrupt spins on that RAM byte until the CCM has written it, then overwrites it with
  the true header.
- **Endpoints:** plain memory to plain memory (CCM), with the scratch area and the configuration block as further
  memory inputs.
- **Pacing:** memory to memory, started by the radio's address event through PPI (receive) or by the core (transmit).
- **Transfers per second [S]/[E]:** one per non-empty encrypted PDU, at P7's rates when the link is encrypted
  (empty PDUs carry no MIC and pass through).
- **Units per transfer, bytes per unit [E]:** in: 3 + payload bytes, out: 3 + payload + 4, plus the 33-byte
  configuration block read; the scratch area's traffic is not bounded by the source (needs [M]); byte units.
- **Core accesses while it runs:** receive: P7's read of the header byte, which with encryption lies in the CCM's
  output, not the radio's (`:978-980`, `:1371`, `:1467`), and in a connection is unused (P7); a spin on the CCM's end
  event register at the radio's end; with the
  workaround, transmit: a spin on a RAM byte the CCM writes, then a write of that byte while the radio has yet to
  send it, once per transmitted PDU with a header mask other than the data one.
- **Start and finish [E]:** 7-9 register writes per PDU (three pointers, mode, configuration pointer, shortcuts, event
  clears, task); finish 2-3 event and status reads.
- **Completion observed by:** a poll of the CCM's end-crypt event flag; the key-stream interrupt for the workaround.
- **Mode:** single, chained to P7 by PPI and shortcuts.
- **Widths:** the output is 4 bytes longer than the input (the MIC).
- **Buffers lie:** static, word-aligned.
- **Channels at once:** two EasyDMA masters on one PDU (radio and CCM).
- **Polled form:** the end-crypt spin is the driver's own poll.

### P9 BLE address resolution by the AAR's EasyDMA, reading the address out of the receive buffer mid-packet
- **Where:** nimble `nimble/drivers/nrf5x/src/ble_phy.c:996-1008` (enable, IRK list and scratch pointers),
  `:1444-1463` (on a random address, point the AAR at the address's place in the receive buffer, move the byte-count
  compare to its last bit, and start the AAR from it through PPI), `:2298`.
- **What firmware and the DMA do:** the AAR reads the advertiser address from the receive buffer as soon as the radio
  has written its last byte, and the IRK list from RAM, while the radio still receives the PDU's rest.
- **Endpoints:** plain memory to the AAR (result in its registers, scratch in RAM).
- **Pacing:** the radio's byte-count event through PPI.
- **Transfers per second [S]:** one per received advertising PDU with a random address while privacy is on; 0 in a
  connection.
- **Units per transfer, bytes per unit [E]:** 6 address bytes and 16 bytes per IRK.
- **Core accesses while it runs:** the pointer write into the radio's live buffer (`ble_phy.c:1456`).
- **Completion observed by:** the AAR's events, read at receive end.
- **Mode:** single. **Buffers lie:** static. **Polled form:** no.

### P10 SD blocks moved by the SDMMC's DMA straight to or from FatFs's buffer, completion polled in RAM
- **Where:** fatfs `source/drivers/sd/sd_diskio_dma_standalone.c:127-175` (read: when the buffer is 32-byte aligned,
  one DMA read of all sectors, poll a RAM flag against the tick, then poll the card state, invalidate),
  `:226-277` (write: clean, one DMA write, the same polls), `:63-76` (card-state poll), `:375-389` (the HAL callbacks
  set the flags); `sd_diskio_dma_rtos.c:177-200`, `:273-290`, `:398-416` (the RTOS form waits on a message queue
  instead); `source/drivers/template/sd_diskio_config.h:35` (30 s timeout), `:51` (cache maintenance on);
  `source/ff.c:4048-4053` (`f_read` reads whole sectors straight into the caller's buffer, clipped at the cluster),
  `:4168` (`f_write` likewise); stm32cubeu5 `Drivers/STM32U5xx_HAL_Driver/Src/stm32u5xx_hal_sd.c:1238-1334` (data
  path set-up, the SDMMC's internal DMA address and single-buffer mode, the read command, interrupts on),
  `:1533-1640` (data end: disable, stop command for multi-block, DMA off, callback).
- **What firmware and the DMA do:** FatFs asks for N sectors; the driver starts the SDMMC's internal DMA on the
  caller's buffer and the card command, then spins on a RAM flag the SDMMC interrupt's callback sets, checking the
  millisecond tick for a timeout. It then polls the card with status commands until it is back in transfer state.
- **Endpoints:** the SDMMC's data FIFO to plain memory, and back.
- **Pacing:** the SDMMC's bus clock and the card.
- **Transfers per second [E]:** one per `disk_read` or `disk_write` that reaches this path; a file system's use,
  tens to hundreds per second while it writes a file (the connections study's P17); needs [M] for a given workload.
- **Units per transfer, bytes per unit [S]/[E]:** 512-byte sectors (`ffconf_template.h:208-209`), 1-128 per call
  (the driver's own comment, `:124`), a whole cluster at most in `f_read`; 4-byte units **[E]**.
- **Core accesses while it runs:** none to the buffer; the core spins on the RAM flag (one load and one tick read per
  iteration) for the whole transfer.
- **Start and finish [E]:** start about 15-20 register accesses (`DCTRL`, `DTIMER`, `DLEN`, `DCTRL`, the command
  transfer bit, the DMA address and control, the command's argument and control, the response wait, the interrupt
  mask, `stm32u5xx_ll_sdmmc.c:420-445`) plus a polled command response of tens of status reads; finish 10-15 in the
  interrupt (status, clear, mask, `DCTRL`, DMA control) plus a stop command for multi-block; then one or more
  status commands (CMD13), each about 6 accesses and a response poll, repeated while the card is busy; 300-800
  instructions in the HAL.
- **Completion observed by:** the SDMMC's data-end interrupt, seen by firmware as a poll of a RAM word (standalone)
  or a message from the interrupt (RTOS), then a poll of the card state by command.
- **Mode:** single (the HAL's single-buffer mode).
- **Widths:** same on both sides.
- **Buffers lie:** the caller's buffer, anywhere (static, heap, or stack), when 32-byte aligned; cache cleaned before a
  write and invalidated after a read (on a Cortex-M7, the template's note, `sd_diskio_config.h:44-51`).
- **Channels at once:** one.
- **Polled form:** yes: the RAM-flag spin is the standalone driver's form, and `sd_diskio.c:105-131` reads and writes
  with the blocking HAL calls instead of DMA.
- **Notes:** FatFs's USB host driver applies the same test with 4-byte alignment for the host controller's DMA
  (`source/drivers/usb_host/usbh_diskio.c:108`, `:179`).

### P11 SD blocks bounced through a 512-byte static scratch buffer when FatFs's buffer is unaligned
- **Where:** fatfs `source/drivers/sd/sd_diskio_dma_standalone.c:29-33` (the static scratch sector, 32-byte aligned
  with cache maintenance), `:176-214` (read: one DMA read per sector into scratch, invalidate, copy out), `:278-316`
  (write: copy in, one DMA write per sector); `sd_diskio_dma_rtos.c:34-37`, `:209-233`, `:307-317`;
  `source/ff.h:188` (`win[]` at the end of `FATFS`, no alignment), `:233` (`buf[]` in `FIL`, no alignment);
  `source/ff.c:1068-1071`, `:1095` (the window's reads and writes, one sector each), `:4072-4076`, `:4156` (the file
  buffer's).
- **What firmware and the DMA do:** for each sector the driver runs one DMA transfer on the scratch buffer and copies
  512 bytes between it and the caller's buffer, before a write or after a read. FatFs's own sector buffers (the
  volume's FAT and directory window, each file's data buffer) are byte arrays inside structures the application
  places, so they take this path unless the structure happens to be 32-byte aligned.
- **Endpoints, pacing, completion, mode, widths:** as P10.
- **Transfers per second [E]:** one per sector: every FAT and directory access through the window, and every partial
  sector of file data; needs [M] for a workload.
- **Units per transfer, bytes per unit [S]:** one 512-byte sector; 4-byte units **[E]**.
- **Core accesses while it runs:** none; a 512-byte copy after each read or before each write.
- **Start and finish [E]:** as P10 per sector, so an N-sector request costs N starts instead of one.
- **Buffers lie:** the scratch sector is static; the caller's `FATFS` and `FIL` objects lie where the application puts
  them (static in ST's examples, possibly on the stack).
- **Polled form:** yes, as P10.

### P12 IEEE 802.15.4 frames in the radio platform's buffers, written before transmit and read after receive
- **Where:** openthread `include/openthread/platform/radio.h:70` (127-byte PSDU), `:269-275` (the frame holds a pointer
  to its PSDU, the platform's memory), `:1217` (`otPlatRadioGetTransmitBuffer`: the platform supplies the transmit
  frame), `:1257` (`otPlatRadioTransmit`), `:1285` (`otPlatRadioTxDone`), `:1192` (`otPlatRadioReceiveDone`: the
  platform hands its receive frame up), `:1070`; `src/core/config/mac.h:327-345` (poll periods);
  `examples/platforms/simulation/radio.c:66-72`, `:108-110`, `:1293-1303` (static per-direction messages, exchanged
  over UDP sockets: no DMA).
- **What firmware and the DMA do:** the MAC writes the next frame into the platform's transmit buffer, then asks the
  platform to send it; a hardware radio's DMA reads that buffer. Received frames arrive in a platform buffer that the
  stack reads in the receive-done callback, after the radio has finished.
- **Endpoints:** plain memory to and from the radio (platform's driver, absent).
- **Pacing:** the radio at 250 kbit/s.
- **Transfers per second [S]:** a sleepy end device with defaults polls its parent about once per 236 s (two or three
  frames: data request, ACK, data); 10 polls/s while attaching (`mac.h:327`); a router's traffic sets its rate.
- **Units per transfer, bytes per unit [S]:** at most 127 bytes; an ACK 5 bytes.
- **Core accesses while it runs:** none in the interface's contract; the stack writes the transmit buffer before the
  call and reads the receive buffer after the callback.
- **Completion observed by:** the platform's callbacks (`otPlatRadioTxDone`, `otPlatRadioReceiveDone`).
- **Mode:** single. **Buffers lie:** the platform's static buffers (the simulation's are static arrays).
- **Polled form:** the platform's process loop calls the callbacks (the simulation's main loop does).

## Each program's steady state

Bytes per second are transfers per second x units per transfer x bytes per unit, with the values above; all shares
are **[E]**.

| Program | Steady state | DMA bytes/s | Shares |
|---|---|---|---|
| lwIP | a TCP connection receiving 1 Mbit/s on a MAC with a descriptor ring | about 153 000 | P1 0.89, P3 0.07, P2 0.04 |
| TinyUSB | `cdc_msc` echoing a CDC stream of 8 000 packets/s on a DWC2 core with internal DMA built in | 1 024 000 | P4 0.50, P5 0.50, P6 0 |
| TinyUSB | the same with the default build (DMA off), or on FSDEV | none | the core moves every word |
| NimBLE | one encrypted connection at 30-50 ms, one 27-byte data PDU per event one way and an empty PDU back | 3 500-5 700 | P8 0.79, P7 0.21, P9 0 |
| NimBLE | the same unencrypted | 650-1 100 | P7 1.0 |
| FatFs | a logger appending 100 sectors/s through `FIL.buf` with the DMA driver | about 52 000 | `FIL` 32-byte aligned: P10 0.97, P11 0.03; unaligned: P11 1.0 |
| OpenThread | a sleepy end device | below 1 | P12 1.0, on a platform with a radio DMA (none in the tree) |
| Mbed TLS, coreMQTT, nanopb, LittleFS | their main use | none | no DMA in the tree |

- **lwIP:** P1 230 frames x 590 bytes = 135 700 bytes/s; P2 115 ACKs x 54 bytes = 6 210; P3 (230 + 115)
  descriptors x 32 bytes (fetch and write-back) = 11 040; sum about 153 000. At a full 100 Mbit/s receive link P1
  rises to about 12.3 MB/s and P3 to about 0.26 MB/s; P1 stays near 0.9. P3 has no transfer of its own; its share
  counts the descriptor bytes its channels move. With no traffic the program has no DMA.
- **TinyUSB:** 8 000 OUT transfers x 64 bytes = 512 000 bytes/s, the echo the same on IN. MSC traffic adds 512-byte
  transfers to P4 or P5 by direction; audio adds 1 000 transfers/s of about 98 bytes. SETUP traffic (P6) happens at
  enumeration only. The U585's `OTG_FS` is reached through the DWC2 driver, which uses DMA only when the build turns
  it on and the core reports internal DMA (`dcd_dwc2.c:130-135`); the default build does not.
- **NimBLE:** per event, transmit: P8 reads 30 plaintext bytes and the 33-byte configuration block and writes 34,
  P7 reads 34; receive of the empty PDU: P7 writes 3, P8 passes 3 in and 3 out with the configuration block, 33 more.
  P7 37 bytes, P8 136 bytes per event, at 20-33 events/s. The scratch area's traffic is left out (needs [M]); it
  would raise P8's share. Unencrypted: P7 3 + 30 + 3 = 33 bytes per event.
- **FatFs:** 100 data sectors x 512 bytes = 51 200 bytes/s through the file buffer; a FAT and second-FAT window write
  per cluster (64 sectors at 32 KB clusters) and a directory write per sync add about 3 window sectors/s
  (1 500 bytes/s) through the unaligned `win[]` (P11). Which data path the file buffer takes turns on where the
  application puts its `FIL`; the rate itself needs [M].
- **OpenThread:** a data request (about 12-18 bytes), an ACK (5), and a data frame (up to 127) per 236 s.
- **Mbed TLS:** `grep -ril dma` finds `include/mbedtls/ssl.h`, `library/ssl_msg.c`, `library/ssl_tls.c`, three
  programs, `ChangeLog`, and a test script, all for the identifier `badmac` (`dtls_badmac_limit`); `tf-psa-crypto`
  has no match as a word. None.
- **coreMQTT:** the matches in `source` are `incomingPublishRecordMaxCount` and `outgoingPublishRecordMaxCount`; the
  rest are CBMC proof makefiles. None.
- **nanopb:** the matches are `FieldMaxSize` in the generator, a `-Dmain` flag in an AVR test script, and the logo.
  None.
- **LittleFS:** no match. Its buffers as a block device driver's DMA sees them: a read cache and a program cache of
  `cache_size` bytes each, a lookahead buffer, and one file cache per open file of `cache_size`, each from
  `lfs_malloc` (the heap) unless the configuration supplies a static buffer (`lfs.h:244-254`, `:348-350`;
  `lfs.c:4280-4311`, `:3191-3194`). LittleFS states no alignment requirement (`lfs_util.h:240-243`), so a driver
  whose DMA needs one must bounce or the application must supply aligned static buffers. Reads of at least
  `read_size` at an aligned offset bypass the cache and go straight to the caller's buffer (`lfs.c:90-103`); other
  reads fill the read cache with up to `cache_size` bytes (`:108-117`); programs come from the program cache
  (`:182`).

## Interrupt or polled, per voting program
What each voting pattern's handler does, and what the core does until it runs; the exception's entry and return apart.

| Program, pattern (vote) | Form | Handler | The core meanwhile |
|---|---|---|---|
| lwIP P1-P3 (1.00), read in NuttX's STM32H7 driver (nuttx `arch/arm/src/stm32h7/stm32_ethernet.c`), since lwIP's is a template | interrupt, then the owner bits | 1 read of the status, the interrupt disabled at the NVIC, and the work queued (`:2767-2804`); 80-150 instructions **[E]** | a worker thread reads the status and the enables, clears the receive flag, and only then takes every descriptor whose owner bit is clear (`:2643-2697, 2015-2018, 2263`); per frame it sets the owner bit, writes the tail pointer, and reads the status (`:1784-1819`); at its end it enables the interrupt at the NVIC (`:2747`). The line was still high at the handler's return, which pends the interrupt again, and nothing clears that (`stm32_irq.c:453-482`), so one more entry follows, which reads a status of 0 and returns (`:2774-2775`). The idle loop doesn't sleep: `up_idle`'s `WFI` is compiled out (`arch/arm/src/common/arm_idle.c:59-63`), and the STM32H7 port has none of its own |
| NimBLE P7 (1.00 with P8) | interrupt, with a register poll inside it | the address event: 3 R + 3 W before the poll (`INTENSET`, the event, `CC[1]`; the event's and the interrupt's clear, a PPI channel off), 2 reads per pass, `STATE` and the byte-count event, until the first byte is there, then the link layer's start function (`ble_phy.c:1486-1516, 1358-1483`). The disabled event: about 10 R + 8 W, the CRC and RSSI, the transmit timer, then the copy into an mbuf and an event for the link layer's task (`:1522-1541, 1224-1355`, `ble_ll_conn.c:3947-3952`, `ble_ll.c:1016-1023`) **[S]** | the operating system's idle loop, not in the tree |
| NimBLE P8 | started by PPI; a poll inside the disabled event's interrupt | a spin on `EVENTS_ENDCRYPT`, then `MICSTATUS` and `EVENTS_ERROR` (`ble_phy.c:1257-1277`) | as P7 |
| FatFs P10, P11 (1.00) | interrupt, then a RAM flag | the SDMMC's data end: 2 status reads, the flag's clear, the interrupts and the command path off (3 read-modify-writes), 3 writes that end the data path (`stm32u5xx_hal_sd.c:1533-1632`), and the callback's store to the flag (`sd_diskio_dma_standalone.c:375-389`); 80-160 instructions **[E]** | a spin on the flag and the tick (`:144-147`), then status commands to the card (`:156-172`); the RTOS driver waits on a message queue instead (`sd_diskio_dma_rtos.c:181, 285`) |

## Properties that distinguish these programs
- **The core reads a DMA's destination while it is still being written** only in NimBLE: the header byte after the
  first-byte event (P7), and with privacy the AAR's pointer into the same buffer (P9); with the nRF52840 workaround
  the core polls a RAM byte the CCM writes and then overwrites it before the radio sends it (P8). Every other stack
  waits for completion before it touches a buffer.
- **List descriptors written by the core while the DMA runs** occur only in the Ethernet rings (P3), once per frame
  per direction, at times set by the stack's frees in the zero-copy form.
- **Two DMA masters chained on one buffer** occur in NimBLE (radio and CCM, P8): the CCM runs behind the radio on
  receive and ahead of it on transmit.
- **Completion** is the transfer-complete interrupt in TinyUSB and NimBLE's radio, the owner bit (a RAM word) in
  Ethernet, a RAM flag polled against the tick in FatFs's standalone driver, an event-register spin for NimBLE's CCM,
  and a read of the DMA's address register for TinyUSB's SETUP packets (P6).
- **Bounce buffers** appear where a buffer's alignment is the caller's: FatFs's scratch sector (P11), lwIP's copy
  form (P1), TinyUSB's endpoint buffers between the software FIFO and the DMA (P4, P5). Every stack's DMA buffers
  are static except lwIP's heap pbufs and LittleFS's caches.
- **Rates:** USB thousands of transfers per second of 64 bytes; Ethernet hundreds of frames per second at the
  connections study's rate, thousands at line rate; BLE tens of PDUs per second of 3-34 bytes; SD tens to hundreds
  of 512-byte blocks per second.
- **Endpoints** are always plain memory and one peripheral's FIFO, or memory to memory for the CCM; no stack's DMA
  writes peripheral registers.

## Not read, or left out
- An Ethernet MAC driver for lwIP (none in the tree): P1-P3's descriptor counts and per-frame accesses are **[E]**
  from the template and the common ring layout.
- TinyUSB's host stack (`hcd_dwc2.c`), its other DMA-capable controllers (ChipIdea, MUSB, SAM), and the RTOS OSALs.
- NimBLE's nRF5340 variant (`nrf53/`), extended and periodic advertising, ISO, and the scanner beyond P9's pointer.
- OpenThread's hardware radio platforms (separate repositories): P12's DMA is the platform's.
- The SDMMC card's busy time after a write and the number of status commands it costs, and the CCM's scratch
  traffic: both need [M].
- FatFs's SRAM disk driver (`source/drivers/sram`), which copies with the core.
