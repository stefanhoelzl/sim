# Study: stacks

Status: reader's notes, input to the report

Paths are relative to each project's tree at the pinned commit. Rates are events per second of guest time in a
steady state; instruction counts are Thumb-2 instructions on a Cortex-M class core, estimated from the C. "MMIO" counts
peripheral register reads and writes. The radio and Ethernet drivers that a stack's port supplies are outside the
corpus except NimBLE's nRF5x driver; where a port's work is estimated, the pattern says so.

## Projects read

| Suite | Commit | Subsystems read |
|---|---|---|
| lwip | 77dcd25a72509eb83f72b033d219b1d40cd8eb95 (STABLE-2_2_1) | `src/core/timeouts.c`, `src/api/tcpip.c` thread loop, `src/core/tcp.c` `tcp_tmr`, `src/core/ipv4/etharp.c` `etharp_tmr`, the timer intervals in `src/include/lwip/*.h`; `contrib/ports/freertos/sys_arch.c` `sys_now`, `contrib/examples/ethernetif/ethernetif.c`, `contrib/examples/example_app/test.c` main loop |
| tinyusb | dae3f9a366bfcddbf9dcf1b48d7500286a849539 (0.21.0) | `src/device/usbd.c` event queue and `tud_task`, `src/osal/osal_none.h`, `src/portable/synopsys/dwc2/` (`dcd_dwc2.c`, `dwc2_common.c`, `dwc2_stm32.h`), `src/portable/st/stm32_fsdev/dcd_stm32_fsdev.c` ISR, `src/class/cdc/cdc_device.c`, `src/class/audio/audio_device.c` SOF use, `examples/device/cdc_msc`; `hw/mcu/dialog/da1469x/src/da1469x_clock.c` (found by the `WFE`/`WFI` search) |
| nimble | a7a156f28954819e158b62dd613008f22f9cf73b (1.10.0) | `nimble/drivers/nrf5x/src/ble_phy.c`, `ble_hw.c`, `nrf52/phy.c`, `nrf52/phy_ppi.h`; `nimble/controller/src/ble_ll_sched.c`, `ble_ll_conn.c` event start and end, `ble_ll_rfmgmt.c`; `nimble/host/src/ble_hs.c` timer; `porting/nimble/src/hal_timer.c`, `porting/npl/freertos/src/npl_os_freertos.c`; `babblesim/hw` for the nRF52 configuration |
| openthread | bc967cb5ef3f9a5cc880d2327b1c7a222768bb99 (v2026.12.0) | `src/core/common/timer.cpp`, `time_ticker.cpp`; `src/core/mac/data_poll_sender.cpp`, `sub_mac.cpp` timed receive; `src/core/thread/mle.hpp` advertisement constants; `src/core/config/mac.h`, `mle.h`, `misc.h`; `include/openthread/platform/alarm-milli.h`; `examples/apps/cli/main.c`, `examples/platforms/simulation/alarm.c` |
| mbedtls | eafb4a72592addfd5ba1326caad2f3e9adef49ad (v4.3.0) | `library/timing.c`, `library/ssl_msg.c` timer calls, `mbedtls_ms_time` callers in `library/ssl_*.c`; `tf-psa-crypto/drivers/builtin/src/entropy_poll.c` |
| fatfs | 620520d23f72b49503f7cd030a14197a3598a36a (r0.16 STM32Cube) | `source/ff.c` time stamp and disk calls, `source/ffconf_template.h`, `source/drivers/sd/` (`sd_diskio.c`, `sd_diskio_dma_standalone.c`), `source/drivers/template/sd_diskio_config.h` |
| littlefs | 6cb4e86540eca0d9ba62500a298385c9d863c8be (v2.11.3) | `lfs.c`, searched for time and hardware use |
| coremqtt | 04845c6a8e5f9cf2d232f1c6e80baeb81302e690 (v5.0.2) | `source/core_mqtt.c` keep-alive and receive loop, `source/include/core_mqtt_config_defaults.h` |
| nanopb | 93550bb52a6216a7396d0a168a42b3a88223d811 (0.4.9.3) | `pb_encode.c`, `pb_decode.c`, searched for time and hardware use |

## Patterns

### P1 Stack timeouts on a sorted list, checked against a millisecond tick
- **Where:** lwip `src/core/timeouts.c:77-116` (the cyclic timers), `:140-157` (TCP timer restarts itself while PCBs
  exist), `:166-176` (`tcp_timer_needed`), `:232-266` (`lwip_cyclic_timer` re-arms at due time plus interval),
  `:352-395` (`sys_check_timeouts`), `:426-445` (`sys_timeouts_sleeptime`); `src/api/tcpip.c:93-121` (thread waits
  on its mailbox for the sleep time, then checks); `src/core/tcp.c:234-245` (fast timer each call, slow every other);
  `contrib/ports/freertos/sys_arch.c:124-128` (`sys_now` is the RTOS tick count times its period).
- **What firmware and hardware do:** each timeout is a list node with an absolute due time; the head is the next to
  expire. Firmware compares the head against `sys_now()` and runs every expired handler; a cyclic handler re-inserts
  itself one interval after its previous due time. No hardware timer belongs to lwIP: the time base is the RTOS tick
  or a port's millisecond counter.
- **Rate [S]:** periods in ms: TCP 250 (`priv/tcp_priv.h:117`), only while a PCB is active; ARP 1000
  (`etharp.h:64`); IP reassembly 1000 (`ip4_frag.h:56`); DHCP fine 500 and coarse 60 000 (`dhcp.h:65-70`); DNS 1000
  (`dns.h:54`); IGMP 100 (`igmp.h:55`); ND6 1000 (`nd6.h:59`); MLD 100 (`mld6.h:73`); DHCPv6 500 (`dhcp6.h:55`). An
  IPv4 build with TCP, ARP, DHCP, and DNS: 4 + 1 + 1 + 2 + 1/60 + 1, about 9 expiries/s; with IGMP and IPv6 add about
  23/s.
- **Work per event [E]:** 0 MMIO in lwIP (the tick is a RAM word in the FreeRTOS port); 150-600 instructions:
  list pop, pool free and alloc, sorted insert, the handler (`etharp_tmr` walks `ARP_TABLE_SIZE` 10 entries,
  `opt.h:647`; `tcp_fasttmr`/`tcp_slowtmr` walk the active PCBs).
- **Known ahead:** exactly, to firmware: the head's due time, and `sys_timeouts_sleeptime` returns the distance in ms.
  Hardware knows nothing unless the RTOS turns the wait into a timer compare.
- **Reach:** one block, the time base.
- **Reconfiguration while running:** none of hardware; the list head changes at each expiry.
- **Polled form:** yes, the native one with `NO_SYS`: the main loop calls `sys_check_timeouts()` every iteration
  (`contrib/examples/example_app/test.c:665-672`), and sleeps 1 ms only on the serial path (`:680`).
- **Notes:** with `NO_SYS = 0` the tcpip thread blocks on its mailbox for exactly the sleep time, so an RTOS with a
  tickless idle sleeps until the next lwIP timeout or the next received frame.

### P2 Received Ethernet frame handed from the driver to the stack's thread
- **Where:** lwip `contrib/examples/ethernetif/ethernetif.c:185-245` (`low_level_input`: allocate a pool chain, copy
  or attach the frame), `:255-270` (`ethernetif_input` calls `netif->input`); `src/api/tcpip.c:254-304`
  (`tcpip_input` posts the frame to the tcpip thread's mailbox, which runs `ethernet_input`). No STM32 port: the U585
  has no Ethernet MAC and STM32CubeU5's `Middlewares` hold no `ethernetif` (searched).
- **What firmware and hardware do:** the MAC's receive interrupt (in the port) wakes a driver thread or sets a flag;
  the driver reads the frame length from the DMA descriptor, copies or wraps the frame, and posts it to the stack's
  thread, which parses it and may send a TCP ACK back through `low_level_output` (`ethernetif.c:137`).
- **Rate [E]:** set by the traffic, not the stack. A TCP stream of 1 Mbit/s with the default MSS 536 is about 230
  received frames/s and about 115 sent ACKs/s (one ACK per two segments with delayed ACK, sent from the 250 ms timer
  at the latest).
- **Work per event [E]:** the port's 5-20 MMIO (DMA descriptor, status clear, tail pointer); 1500-4000 instructions
  through `ethernet_input`, `ip4_input`, and `tcp_input`, plus the copy (memory-access's P1 and P2).
- **Known ahead:** no; a frame arrives when the peer sends it.
- **Reach:** two blocks, the MAC and its DMA; the thread wake-up reaches the RTOS.
- **Reconfiguration while running:** none (DMA descriptors are recycled, not reconfigured).
- **Polled form:** yes: `default_netif_poll()` from the `NO_SYS` main loop (`test.c:672`).

### P3 USB controller interrupt: read status, service endpoints, queue an event for the main loop
- **Where:** tinyusb `src/portable/synopsys/dwc2/dcd_dwc2.c:1181-1278` (`dcd_int_handler`: status masked by the
  enable mask, then reset, enumeration done, suspend, wake-up, OTG, SOF, IN endpoints, RX FIFO, OUT endpoints),
  `:891-989` (`handle_rxflvl_irq`: pop one status word, read the packet from the FIFO), `:991-1018` (IN transfer
  complete and TX FIFO refill), `:1089-1129` (per-endpoint scan of `DAINT`); `src/device/usbd.c:1391-1484`
  (`dcd_event_handler` queues the event), `:688-833` (`tud_task_ext` drains the queue and calls the class);
  `src/class/cdc/cdc_device.c:460-520` (CDC moves data and re-arms the endpoint);
  `src/portable/st/stm32_fsdev/dcd_stm32_fsdev.c:392-470` (FSDEV: loop while a correct-transfer flag is set, `:441`).
- **What firmware and hardware do:** the controller raises one interrupt line for every source. The handler reads
  the status, clears each handled bit by writing it, moves packet data between the FIFO and RAM, and posts a small
  event into a RAM ring; the class code runs later in `tud_task` from the main loop.
- **Rate [S]/[E]:** [S] bound: full-speed bulk carries at most 19 packets of 64 bytes per 1 ms frame (USB 2.0
  Table 5-10), so at most about 19 000 endpoint events/s per direction. [E] a CDC console moves tens of packets/s; a
  CDC stream at 500 KB/s is about 8000 OUT or IN packets/s, each a transfer of one packet (the CDC endpoint size is 64
  at full speed, `cdc_device.h:48-54`), so one transfer-complete event per packet.
- **Work per event [E]:** OUT packet in slave mode: 2 reads of `GINTMSK`/`GINTSTS`, a status pop per FIFO word group,
  16 FIFO reads for 64 bytes, 2-4 endpoint register accesses, about 25 MMIO; 250-500 instructions in the ISR and
  300-800 in `tud_task` and CDC. IN packet: FIFO fill (16 writes) in the TX-empty interrupt, then a transfer-complete
  interrupt, about 25 MMIO and similar instructions.
- **Known ahead:** no; the host decides when it sends or polls.
- **Reach:** one block (the controller), plus the NVIC line.
- **Reconfiguration while running:** the endpoint's transfer size and enable are rewritten for every transfer (CDC
  re-arms after each packet); the handler masks and unmasks its own sources (P5).
- **Polled form:** no in the stack: the DCD runs only from the interrupt; `tud_task` is the polled half.
- **Notes:** sources enabled at run time: OTG, reset, enumeration done, and wake-up at init (`dcd_dwc2.c:498`), RX
  FIFO non-empty in slave mode (`dwc2_common.c:232-240`), IN endpoints and incomplete isochronous IN after reset
  (`dcd_dwc2.c:803-811`), suspend after enumeration (`:1199-1200`). FSDEV enables reset, expected-SOF, transfer,
  suspend, wake-up, and buffer overrun (`dcd_stm32_fsdev.c:194-195`).

### P4 USB start-of-frame interrupt at 1 kHz, enabled only on demand
- **Where:** tinyusb `dcd_dwc2.c:589-600` (`dcd_sof_enable`), `:1231-1243` (SOF branch: clear, read frame number,
  turn itself off unless explicitly enabled), `:538-540` (enabled for one frame to detect the end of a remote
  wake-up); `src/device/usbd.c:1709-1723` (`usbd_sof_enable` tracks consumers), `:1421-1443` (per-class SOF hook in
  ISR context); `src/class/audio/audio_device.c:1278` (the audio class enables it);
  `dcd_stm32_fsdev.c:396-398` (FSDEV, same gate).
- **What firmware and hardware do:** the host sends a start-of-frame packet every 1 ms at full speed (every 125 µs
  at high speed); the controller sets its SOF flag each time. TinyUSB leaves the SOF interrupt masked unless a class
  (audio feedback) or the application (`tud_sof_cb_enable`, `usbd.c:526-528`) asks for it.
- **Rate [S]:** 1000 events/s at full speed (USB 2.0 §8.4.3.1), 8000 at high speed, when enabled; 0 for CDC.
- **Work per event [E]:** 4 MMIO (status clear, mask read-modify-write, frame-number read); 60-150 instructions.
- **Known ahead:** to the hardware, every 1 ms exactly, locked to the host's frame clock; firmware knows the next is
  1 ms away but not its phase.
- **Reach:** one block.
- **Reconfiguration while running:** the mask bit toggles when a consumer starts or stops.
- **Polled form:** the frame number register can be read at any time; TinyUSB doesn't poll it.
- **Notes:** the SOF flag rises every 1 ms whether or not its interrupt is enabled; for CDC it rises 1000 times/s
  masked.

### P5 Device interrupt masked in the NVIC around each event-queue read
- **Where:** tinyusb `src/osal/osal_none.h:205-213` (`osal_queue_receive` disables the USB interrupt, reads the ring,
  enables it), `src/device/usbd.c:1490-1496` (`usbd_int_set`), `dcd_dwc2.c:514-520` and `dwc2_stm32.h:175-182`
  (`NVIC_DisableIRQ`/`NVIC_EnableIRQ`); `examples/device/cdc_msc/src/main.c:60-63` (main loop calls `tud_task`
  without sleeping); in-ISR masking: `dcd_dwc2.c:1254-1260` (RX FIFO interrupt masked while the FIFO drains).
- **What firmware and hardware do:** without an RTOS, every `tud_task` call masks the USB line in the NVIC, reads
  the event ring, and unmasks it. A USB event in that window stays pending and is taken at the unmask.
- **Rate [E]:** one mask and unmask pair per main-loop iteration. The loop of the example is `tud_task` plus a
  millisecond compare, 80-150 instructions when the queue is empty, so at 160 MHz roughly 1-2 million pairs/s. The
  share of USB events that arrive while masked is the window's share of the loop, about 20-40 % [E].
- **Work per event [E]:** 2 NVIC writes (ICER, ISER) and the barriers; 20-40 instructions.
- **Known ahead:** fully, to firmware (its own loop).
- **Reach:** the NVIC only.
- **Reconfiguration while running:** the NVIC enable bit toggles each iteration.
- **Polled form:** this is the polled half of P3.
- **Notes:** with an RTOS OSAL the task blocks on the RTOS queue and the masking goes away. The DWC2 handler also
  masks RX-FIFO-non-empty for the duration of its drain loop, so further packets in that loop don't re-enter.

### P6 Busy-poll of a peripheral status or event bit, no sleep
- **Where:** tinyusb `dcd_dwc2.c:343-348` (stalling an OUT endpoint: wait for global OUT NAK effective, then for
  endpoint disabled, no timeout); nimble `nimble/drivers/nrf5x/src/ble_phy.c:618-635` (wait while the radio's state
  is RX-disable or TX-disable, at most about 6 µs), `:1422-1440` (in the ADDRESS interrupt, wait for `EVENTS_BCMATCH`,
  the first header byte, or for the radio disabled), `:1258-1260` (wait for `NRF_CCM->EVENTS_ENDCRYPT` before a
  received encrypted packet is checked), `ble_hw.c:426-427` (wait for `NRF_RNG->EVENTS_VALRDY` per random byte);
  fatfs `source/drivers/sd/sd_diskio.c:108-110`, `:131-133` (wait for the SD card's transfer state after a block
  read or write, no timeout).
- **What firmware and hardware do:** the CPU spins on a register read until the peripheral sets a bit, with no
  interrupt, no sleep, and mostly no timeout.
- **Rate [S]/[E]:** NimBLE BCMATCH: once per received packet, 1-4 per connection event (P8); the byte-count compare is
  8 bits after the access address (`ble_phy.c:1036`), 8 µs at 1 Mbit/s, of which the interrupt entry already
  consumes some; ENDCRYPT once per encrypted received packet; RNG per random byte, on demand (the controller keeps a
  pool of 32 bytes, `nimble/controller/syscfg.yml:203-209`); radio state at each disable. TinyUSB: once per OUT
  endpoint stall, rare. FatFs: once per `disk_read`/`disk_write`.
- **Work per event [E]:** NimBLE BCMATCH: 0-8 µs of polling, 2 MMIO per iteration, up to about 100 iterations at
  64 MHz; the others are a few iterations. FatFs: as long as the card is busy, 1-3 ms per block write [E].
- **Known ahead:** to the hardware, yes (the radio's bit timing); firmware knows only an upper bound.
- **Reach:** one block each (RADIO, CCM, RNG, the USB controller, SDMMC).
- **Reconfiguration while running:** none.
- **Polled form:** this is the polled form.
- **Notes:** none of these sleep: no `WFE` is used while waiting on an EVENT register (see
  [The event input](#the-event-input)).

### P7 Hardware chain from a low-power timer compare to the radio through PPI channels
- **Where:** nimble `nimble/drivers/nrf5x/src/nrf52/phy_ppi.h:26-111` (channel enables), `nrf52/phy.c:157-182`
  (channels 26 and 27 always on; 4 and 5 set up), `ble_phy.c:651-773` (`ble_phy_set_start_time`), `:866-940`
  (wait-for-response), `ble_phy.c:1036-1049` and `:2010-2014` (radio shortcuts).
- **What firmware and hardware do:** RTC0 compare 0 starts TIMER0 (channel 31); TIMER0 compare 0 enables the radio's
  transmitter or receiver (channels 20 or 21); the radio's ADDRESS event captures TIMER0 into CC1 (26) and CC3 (4,
  which cancels the wait-for-response); END captures into CC2 (27); TIMER0 compare 3 disables the radio (5, the
  wait-for-response timeout); with privacy, BCMATCH starts the AAR (23); with encryption, ADDRESS starts the CCM's
  crypt (25). Inside the radio, shortcuts chain READY to START, END to DISABLE, ADDRESS to RSSI and bit counter
  start. RTC0 compare 0 has only its event enabled (`EVTENSET`, `ble_phy.c:751`), no interrupt.
- **Rate [S]:** per connection event, one RTC0 compare 0, one TIMER0 start, 2-4 radio enables (TX, then RX after
  150 µs inter-frame space, `ble_phy.c:1113-1135`), 2-4 ADDRESS and END captures, and 0-1 wait-for-response
  timeouts. At the default 30-50 ms interval (P8): 20-33 events/s, about 150-300 hardware links fired/s.
- **Work per event [S]:** 0 instructions: no CPU is involved when a link fires. The CPU's set-up is in P8 and P9.
- **Known ahead:** to the hardware, from the RTC compare write about 3-4 RTC ticks (91-122 µs) before the radio starts
  (`ble_phy.c:724-733` refuses a compare closer than 3 ticks; the scheduler starts `g_ble_ll_sched_offset_ticks`
  early, `ble_ll_sched.c:1196`); TIMER0's compare gives 1 µs resolution within that tick.
- **Reach:** one RTC event reaches TIMER0, then the RADIO, then TIMER0 captures, optionally AAR, CCM, and a GPIO
  through GPIOTE for a front-end module (`nrf52/phy.c:92-139`): 3-6 blocks.
- **Reconfiguration while running:** channels 20, 21, 4, 5, 23, 25, and 31 are enabled and disabled per transmit and
  receive (`ble_phy.c:1113-1193`, `phy_ppi.h`); TIMER0 CC0 and CC3 rewritten each turn-around.
- **Polled form:** no: the radio's timing needs the hardware chain.
- **Notes:** the nRF5340 uses DPPI (`nrf53/phy_ppi.h`), not read.

### P8 Radio interrupts per connection event, the radio reprogrammed each event
- **Where:** nimble `ble_phy.c:1486-1561` (`ble_phy_isr`: ADDRESS, then DISABLED), `:1057-1197` (transmit end: set
  the receive turn-around or the next transmit), `:1358-1484` (receive start), `:1224-1355` (receive end),
  `:2142-2163` (`ble_phy_setchan`), `:1924-2050` (`ble_phy_tx`); `nimble/controller/src/ble_ll_conn.c:1494-1600`
  (connection event start), `:2951-3070` (`ble_ll_conn_event_end` in the LL task), `:2548-2556` (next anchor = this
  anchor + interval), `:2728` (next data channel).
- **What firmware and hardware do:** at each connection event the controller sets the channel (frequency, whitening,
  CRC init, access address), power, and encryption, arms P7, and queues the first PDU. The radio interrupts at the
  end of each transmit (DISABLED), at each received access address (ADDRESS), and at each receive end (DISABLED). At
  the event's end the LL task computes the next anchor and channel and reschedules (P9).
- **Rate [S]:** connection interval 7.5 ms to 4 s (`hci_common.h:1547-1548`, units of 1.25 ms,
  `ble_ll_conn_priv.h:45`); NimBLE's default for a new connection 30-50 ms (`ble_gap.h:121-124`): 20-33 events/s.
  With one empty PDU each way: 3 radio interrupts per event, 60-100/s; each further PDU pair adds 3.
- **Work per event [E]:** event start: about 30 MMIO (channel 6, start time 12, transmit set-up 10), 400-800
  instructions; per radio interrupt 10-20 MMIO and 300-1200 instructions (the receive end copies the PDU and runs the
  LL's receive path); event end in the LL task 800-2000 instructions (next anchor, channel selection, supervision
  check, reschedule), 2-4 MMIO.
- **Known ahead:** the next anchor one interval ahead, to firmware, at the end of the current event; to hardware
  only from P9's compare write.
- **Reach:** RADIO, TIMER0, RTC0, PPI, and with encryption CCM: 4-5 blocks.
- **Reconfiguration while running:** every event: `FREQUENCY`, `DATAWHITEIV`, `CRCINIT`, access address
  (`ble_phy.c:2142-2163`); every transmit and receive: `SHORTS`, `INTENSET`, `PACKETPTR`, `BCC`.
- **Polled form:** no.
- **Notes:** a peripheral role waits in receive first, with a window widened by both clocks' drift
  (`ble_ll_conn.c:2767`).

### P9 One-shot timer list on a 32.768 kHz RTC compare, reprogrammed per expiry
- **Where:** nimble `porting/nimble/src/hal_timer.c:145-216` (`nrf_timer_set_ocmp`: compare more than 2 ticks ahead,
  or the TICK interrupt for 1-2 ticks, or set the interrupt pending by software when late), `:264-305`
  (`hal_timer_chk_queue`: run expired timers, re-arm for the head), `:358-405` (RTC interrupt: clear compare, tick,
  overflow; check the queue), `:597-614` (prescaler 0, overflow interrupt on); `nimble/controller/src/ble_ll_sched.c:205-235`
  (scheduler re-arms its timer when the head changes), `:1057-1090` (`ble_ll_sched_run`);
  `nimble/controller/include/controller/ble_ll_tmr.h:44-48`, `:162-172`; `babblesim/hw/bsp/nrf52_bsim/syscfg.yml:73-74`
  (cputime at 32768 Hz on timer 5, RTC0, `hal_timer.c:521`).
- **What firmware and hardware do:** the controller's timers (scheduler, RF management, and others) sit in one
  sorted list per hardware timer; the RTC's compare 2 holds the head's expiry. When it fires, the ISR runs every
  expired callback and writes the next compare.
- **Rate [S]/[E]:** one expiry per connection event for the scheduler, 20-33/s at the default interval, plus the
  RTC overflow every 512 s (24 bits at 32768 Hz); with RF management on, one more per event (P10).
- **Work per event [E]:** 6-10 MMIO (event clears, COUNTER reads, CC write, INTENSET/INTENCLR); 100-250
  instructions for the queue, plus the callback (P8's event start).
- **Known ahead:** one connection interval ahead, to firmware and, after the compare write, to the hardware.
- **Reach:** one block (RTC0); its compare 0 for P7 is a second, event-only use of the same RTC.
- **Reconfiguration while running:** the compare is rewritten once or twice per expiry (head change, then re-arm).
- **Polled form:** no.
- **Notes:** when the compare would be less than 1 tick ahead, firmware sets its own interrupt pending with
  `NVIC_SetPendingIRQ` (`hal_timer.c:178-183`); for 1-2 ticks it enables the TICK interrupt, one per 30.5 µs tick.

### P10 High-frequency crystal requested before each radio event and released after
- **Where:** nimble `nimble/controller/src/ble_ll_rfmgmt.c:59-82` (enable and disable), `:84-138` (a timer at the
  next scheduled item's start minus the enable time), `:148-178` (release at event end, if nothing is due),
  `:268-284`; `ble_ll_conn.c:2957` (release at each connection event end); `nimble/drivers/nrf5x/src/ble_phy.c:2342-2368`
  (HFCLKSTART/HFCLKSTOP task, or the OS's crystal request); `nimble/controller/syscfg.yml:211-222` (enable time
  default 0: crystal always on); `porting/npl/riot/include/syscfg/syscfg.h:1542-1543` and
  `babblesim/hw/bsp/nrf52_bsim/syscfg.yml:75` (1500 µs).
- **What firmware and hardware do:** with an enable time set, the controller starts the 32 MHz crystal 1.5 ms before
  each scheduled radio item and stops it when the event ends and nothing else is due within reach; the radio runs
  from that crystal.
- **Rate [S]:** 0 with the default (crystal on from init). With 1500 µs: one start and one stop per connection event,
  40-66 clock changes/s at 30-50 ms.
- **Work per event [E]:** 1 MMIO (a clock task) and 30-80 instructions, plus one P9 expiry for the start.
- **Known ahead:** one connection interval, like the event it precedes.
- **Reach:** the clock tree: RADIO and TIMER0's 1 MHz count depend on it, 2-3 blocks.
- **Reconfiguration while running:** this is the clock's on and off.
- **Polled form:** no; the stack doesn't wait for the crystal's started event (it starts it early instead).
- **Notes:** the only run-time clock change found in the stacks.

### P11 Host protocol timers on RTOS software timers, armed only while a procedure is pending
- **Where:** nimble `nimble/host/src/ble_hs.c:395-472` (one host timer: each expiry asks GATT, L2CAP signaling,
  SM, connection, and GAP for their next deadline and re-arms for the earliest, or not at all);
  `porting/npl/freertos/src/npl_os_freertos.c:279-302` (a callout is a FreeRTOS one-shot timer; reset is stop,
  change period, reset).
- **What firmware and hardware do:** the host's protocol timeouts (an ATT transaction's 30 s, an SM pairing's 30 s,
  a GAP procedure's duration) run on one RTOS timer that is armed only while something is outstanding.
- **Rate [E]:** 0 in a connection's steady state with no outstanding procedure; at most a few per procedure.
- **Work per event [E]:** 0 MMIO; 200-600 instructions per expiry plus the RTOS timer reset.
- **Known ahead:** the deadline, from its start (seconds ahead).
- **Reach:** none beyond the RTOS tick.
- **Reconfiguration while running:** re-armed at each expiry or procedure start.
- **Polled form:** no.

### P12 Timer lists multiplexed on one millisecond and one microsecond alarm, serviced from the main loop
- **Where:** openthread `src/core/common/timer.cpp:155-181` (sorted insert; a new head re-arms the alarm),
  `:183-201`, `:203-218` (`SetAlarm`: `otPlatAlarmMilliStartAt(now, remaining)` or stop), `:220-240` (`ProcessTimers`
  fires at most one expired timer per call, then re-arms), `:254-257`, `:287-290` (the platform's fired callbacks);
  `include/openthread/platform/alarm-milli.h:55-92`; `examples/apps/cli/main.c:150-154` (main loop: tasklets, then
  drivers); `examples/platforms/simulation/alarm.c:268-294` (the platform checks the alarm in its driver processing).
- **What firmware and hardware do:** every OpenThread timer lives in one of two sorted lists; the platform holds one
  hardware alarm per list at the head's fire time. When the alarm is due, the platform's driver processing in the
  main loop calls the fired callback, which runs one timer and re-arms the alarm, with a zero delay if more timers are
  already due.
- **Rate [E]:** the sum of P13, P14, and P15's timer expiries plus the MAC's (P14's windows use the microsecond list);
  an idle router about 1-2/s, a sleepy end device about 1/s.
- **Work per event [E]:** the platform's alarm (outside the corpus) 3-6 MMIO per re-arm; 100-250 instructions in
  OpenThread per fire and re-arm.
- **Known ahead:** exactly, to firmware and, after `StartAt`, to the hardware alarm.
- **Reach:** one block (the alarm timer).
- **Reconfiguration while running:** the alarm is rewritten at every fire and at every insertion at the head.
- **Polled form:** yes: the reference platforms poll the alarm in the main loop; an interrupt-driven platform only
  sets a flag and lets the main loop call `otPlatAlarmMilliFired`.
- **Notes:** OpenThread itself never runs from an ISR; it reaches hardware only through the platform API.

### P13 Sleepy end device's periodic data poll
- **Where:** openthread `src/core/mac/data_poll_sender.cpp:457-491` (`CalculatePollPeriod`: minimum of the maximum
  period, attach 100 ms, retransmit 1 s, fast 188 ms, and an external period), `:493-525` (maximum = child timeout
  minus 4 s of retries), `:400-452` (timer restarted from the previous start time);
  `src/core/mac/data_poll_sender.hpp:255-262`; `src/core/config/mle.h:81` (child timeout 240 s),
  `config/mac.h:327-345`, `config/misc.h:430`.
- **What firmware and hardware do:** a sleepy child keeps its radio off and at each period sends a data request to
  its parent, waits for the ACK and, if the ACK says data is pending, for the frame.
- **Rate [S]:** default about 1/236 s (240 s timeout minus 4 × 1 s retries); 10/s while attaching; 5.3/s for fast
  polls after a transmission; an application's external period (often 1-5 s [E]).
- **Work per event [E]:** the radio driver's 2-3 interrupts per poll (transmit done, ACK received, frame received;
  outside the corpus), 20-60 MMIO; 2000-6000 instructions through the MAC and mesh forwarder.
- **Known ahead:** the whole period, to firmware (a P12 timer).
- **Reach:** the radio and the alarm timer, 2 blocks.
- **Reconfiguration while running:** the radio goes from sleep to transmit to receive and back each poll.
- **Polled form:** the timer is serviced from the main loop (P12).
- **Notes:** the next wake-up is minutes ahead with the defaults.

### P14 Timed receive windows scheduled ahead of the next sampled-listening instant
- **Where:** openthread `src/core/mac/sub_mac.cpp:954-1023` (`ReceiveAt`: if the radio can time a receive, hand it
  the start time; otherwise keep it pending on a microsecond timer), `:1353-1390` (`ScheduleTimer`, `ScheduleOnRadio`
  via `otPlatRadioReceiveAt`), `:1413-1437` (the listen scheduler); `sub_mac_csl_receiver.cpp:209-236` (window from
  sample time minus ahead to plus after); `src/core/config/mac.h:435` (CSL receiver off by default), `:474`
  (minimum period 10 ms), `:522` (receive ramp-up 320 µs).
- **What firmware and hardware do:** a CSL receiver opens a short receive window once per CSL period at a time its
  parent knows; the radio is told the start time and duration ahead, or a microsecond timer wakes firmware to start
  it.
- **Rate [S]:** one window per CSL period, at least 10 ms (100/s at most); 0 with the default build.
- **Work per event [E]:** 1-3 radio operations, 10-30 MMIO; 300-800 instructions.
- **Known ahead:** one CSL period, to firmware; to the radio from the `ReceiveAt` call.
- **Reach:** the radio and the microsecond timer.
- **Reconfiguration while running:** channel and window per period.
- **Polled form:** no.

### P15 One-second housekeeping tick and trickle advertisements
- **Where:** openthread `src/core/common/time_ticker.cpp:47-70` (one tick per second with 4 ms jitter, while any module
  is registered), `time_ticker.hpp:62-73`, `:106-107`; `src/core/thread/mle.hpp:1328-1335` (router advertisement
  trickle: I_min 1 s, I_max 12-32 s; REED 570-630 s).
- **What firmware and hardware do:** a timer at 1 s calls the registered modules (mesh forwarder, MLE, address
  resolver, child supervisor, reassembly, network data, MPL, backbone router) to age their tables; a router also
  sends MLE advertisements on a trickle timer.
- **Rate [S]:** 1/s for the tick; advertisements between 1/s right after a change and 1/32 s at rest.
- **Work per event [E]:** 0 MMIO for the tick; 300-1500 instructions per tick (one call per registered module);
  an advertisement is a transmitted frame, 2000-5000 instructions and the radio's interrupts.
- **Known ahead:** 1 s, to firmware.
- **Reach:** none for the tick; the radio for an advertisement.
- **Reconfiguration while running:** none.
- **Polled form:** a P12 timer, so from the main loop.
- **Notes:** like lwIP's P1, a fixed-period software tick on top of a timer list.

### P16 Elapsed-time checks through a time callback in a process loop
- **Where:** coremqtt `source/core_mqtt.c:1435-1490` (`handleKeepAlive`, called from the process loop at `:2411`),
  `:1186-1251` (receive loop stops after `MQTT_RECV_POLLING_TIMEOUT_MS` 10 ms without data),
  `source/include/core_mqtt_config_defaults.h:117`, `:131`, `:143`, `:168`; mbedtls `library/timing.c:16-60`
  (`mbedtls_timing_get_delay` reads `mbedtls_ms_time`), `library/ssl_msg.c:186-206` (DTLS retransmit timer checked
  when the record layer runs), `include/mbedtls/ssl.h:362-363` (1-60 s); `mbedtls_ms_time` for session tickets
  (`library/ssl_tls13_server.c:270`, `:3597`).
- **What firmware and hardware do:** the library reads a millisecond clock through a callback each time the
  application calls it and compares against its deadlines; it owns no timer and arms nothing.
- **Rate [S]:** coreMQTT: one time read per process-loop call (the application's rate); a PINGREQ when 30 s pass
  without a sent packet (`PACKET_TX_TIMEOUT_MS`) or the keep-alive interval if shorter. Mbed TLS: only in a DTLS
  handshake or at ticket use.
- **Work per event [E]:** 0 MMIO in the library (the callback may read a timer); 20-60 instructions per check.
- **Known ahead:** the deadline, to the library; nothing to hardware.
- **Reach:** none.
- **Reconfiguration while running:** none.
- **Polled form:** this is the polled form.
- **Notes:** Mbed TLS's entropy goes through the port's `mbedtls_platform_get_entropy`
  (`tf-psa-crypto/drivers/builtin/src/entropy_poll.c:34-50`); on a chip that is the RNG, outside the library.

### P17 Transfer-complete flag set by an interrupt callback, polled against the millisecond tick
- **Where:** fatfs `source/drivers/sd/sd_diskio_dma_standalone.c:63-73` (wait for the card's transfer state, bounded
  by `HAL_GetTick`), `:134-160`, `:185-195`, `:233-260` (start the DMA read or write, then poll `ReadStatus` or
  `WriteStatus` and the tick), `:375-390` (the HAL's completion callbacks set the flags);
  `source/drivers/template/sd_diskio_config.h:35` (`SD_TIMEOUT` 30 s); `source/ff.c:3858` (`GET_FATTIME()` when a file
  is created or truncated), `ffconf_template.h:252` (time stamps on).
- **What firmware and hardware do:** the driver starts an SDMMC DMA transfer, then spins on a RAM flag that the
  SDMMC's interrupt sets on completion, checking the HAL tick for a timeout; the SysTick interrupt must keep coming
  during the spin.
- **Rate [E]:** one per `disk_read` or `disk_write` call; a file system's use, tens to hundreds per second while
  writing a file.
- **Work per event [E]:** the HAL's SDMMC set-up and interrupt, 20-50 MMIO; the spin itself is RAM reads.
- **Known ahead:** no; the card's busy time varies.
- **Reach:** SDMMC, its DMA, and SysTick, 3 blocks.
- **Reconfiguration while running:** the DMA's address and length per transfer.
- **Polled form:** yes: `sd_diskio.c` uses the blocking HAL calls and P6's card-state spin.
- **Notes:** the same shape as Cube's `UART_WaitOnFlagUntilTimeout` in the fact base (`facts/firmware.md`:96-99).

### P18 Sleep with interrupts masked until a clock-ready interrupt is pending
- **Where:** tinyusb `hw/mcu/dialog/da1469x/src/da1469x_clock.c:74-91` (crystal settle), `:135-150` (PLL lock); called
  at start-up from `system_da1469x.c:53` and `hal_system.c:103`.
- **What firmware and hardware do:** firmware sets PRIMASK, clears the ready interrupt's pending bit, enables it in the
  NVIC, and runs `WFI` until `NVIC_GetPendingIRQ` shows it pending; then it disables the line and restores PRIMASK.
  The interrupt is never taken: the core wakes on a pending interrupt while masked.
- **Rate [S]:** once or twice at start-up; 0 in a steady state.
- **Work per event [S]:** 4-6 NVIC accesses, about 30 instructions.
- **Known ahead:** no; the crystal or PLL decides.
- **Reach:** the clock controller and the NVIC.
- **Reconfiguration while running:** none.
- **Polled form:** yes, the status check (`da1469x_clock.c:28`, `include/mcu/da1469x_clock.h:117`).
- **Notes:** this is vendor BSP code in TinyUSB's tree (from Mynewt's DA1469x port), not the stack.

## Each project's steady state
Shares are of rate × work per event over the program's sum, [E] throughout.
- **lwip**, a TCP connection receiving 1 Mbit/s: P2 about 0.99 (345 frames/s × 2500 instructions), P1 0.01 (9/s × 400).
  With no traffic P1 takes 1.
- **tinyusb**, a CDC device in a no-RTOS superloop streaming 8000 packets/s: P5 0.75 (1.5 M/s × 30 instructions), P3
  0.25 (8000/s × 1500); P4 0 (SOF off for CDC); P6 0. With an RTOS OSAL, P3 takes 1.
- **nimble**, one connection at 30-50 ms with an empty PDU each way, per event: P8 0.65 (event start 600, three radio
  interrupts 2400, event end 1400 of the LL's work), P9 0.30 (two P9 expiries' queue work and the scheduler's
  re-arm), P6 0.04 (the BCMATCH spin), P10 0.01 with a 1500 µs enable time (0 at default), P7 0 (no CPU), P11 0.
- **openthread**, a sleepy end device with defaults: P15 0.70 (1/s × 800), P12 0.27 (1.1/s × 250), P13 0.03 (1/236 s ×
  5000), P14 0. With an application poll period of 1 s, P13 about 0.75. A router adds received frames (traffic set)
  and advertisements to P15; the radio driver's work is outside the corpus.
- **mbedtls**: P16 1, at the application's call rate; negligible apart from DTLS.
- **fatfs**: P17 1 while it writes (P6 in the blocking driver); none when idle.
- **coremqtt**: P16 1, one time read per process-loop call.
- **littlefs**: none (no time or hardware use in `lfs.c`; the block device callbacks are the port's).
- **nanopb**: none.

## The event input
No project sleeps in `WFE` until an event with no interrupt taken. Searched: `__WFE`, `__WFI`, `__SEV`, `SEVONPEND`,
and the inline-assembly forms, in lwIP's `src` and `contrib`, TinyUSB's `src`, `examples`, `hw/bsp`, and `hw/mcu`,
NimBLE's whole tree, and OpenThread's `src` and `examples`. Per case:
- **(a) `WFE` woken by an interrupt, then taken:** none. The stacks have no idle code; the RTOS does (fact base,
  `facts/firmware.md`:86-90). NimBLE's only `WFI` is babblesim's model of it (`babblesim/hw/mcu/nordic/nrf52_bsim/src/hal_os_tick.c:146-151`,
  called from `os_tick_idle` at `:172`), an ordinary tickless `WFI` taken by the RTC interrupt.
- **(b) SEVONPEND with the interrupt pending, not taken:** none with `WFE`. The nearest is P18: `WFI` with PRIMASK set
  until the clock-ready interrupt is pending, not taken (`da1469x_clock.c:80-86`, `:140-146`), at start-up only.
  The Nordic SoftDevice header in TinyUSB's tree documents SEVONPEND for its `sd_app_evt_wait`
  (`hw/mcu/nordic/nrf5x/s140_nrf52_6.1.1_API/include/nrf_soc.h:735`, `:863-864`), a binary API not built here.
- **(c) An event-only source with no NVIC interrupt:** yes, but to another peripheral, not to the core: RTC0 compare
  0 has its event enabled and its interrupt off (`ble_phy.c:751`) and goes through PPI channel 31 to TIMER0's start
  (P7), 20-33 times/s; TIMER0 compare 0 and 3 likewise go only to the RADIO. None ends a core's sleep.
- **(d) A busy-poll of a peripheral EVENT register, no sleep:** yes, P6: `ble_phy.c:1422-1440` (BCMATCH, per received
  packet, 40-130/s at the default interval), `ble_phy.c:1258-1260` (CCM ENDCRYPT, per encrypted received packet),
  `ble_hw.c:426-427` (RNG VALRDY, per random byte on demand), `ble_phy.c:627` (radio STATE, at each disable);
  `dcd_dwc2.c:344`, `:348` (rare); `sd_diskio.c:108`, `:131`.

So the stacks give no evidence for an idle kernel driven by the core's event input.

## Properties that distinguish these programs
- **Where the time base lives.** lwIP, OpenThread, coreMQTT, and Mbed TLS own no timer: they read a millisecond count
  and keep a sorted list (P1, P12, P16); NimBLE's controller owns its RTC and TIMER0 and programs compares per event
  (P7, P9). The distinction matters for a kernel: the first group only needs a readable counter.
- **How far ahead.** A BLE connection's next event is known one interval (7.5 ms to 4 s) ahead and is handed to
  hardware about 100 µs before the radio starts (P7, P8); lwIP's and OpenThread's next timeout is known exactly
  (P1, P12) and is 100 ms to minutes away; USB and Ethernet traffic isn't known ahead at all (P2, P3); USB's SOF is
  periodic at 1 ms but locked to the host (P4).
- **Reach of one event.** Only NimBLE chains blocks without the CPU: one RTC compare reaches TIMER0, the RADIO, and
  captures, 3-6 blocks per event (P7). Every other stack's event reaches one block and the CPU.
- **Reconfiguration per event.** NimBLE rewrites the radio's channel, CRC init, access address, shortcuts, and the
  timer compares at every connection event (P7, P8, P9); TinyUSB rewrites an endpoint's size and enable per transfer
  (P3); timer lists rewrite one alarm per expiry (P9, P12).
- **Lines that rise while masked.** USB's SOF flag rises 1000 times/s masked for CDC (P4); without an RTOS the USB
  line is masked for a fifth to two fifths of the main loop's time (P5); NimBLE pends its own timer interrupt when
  late (P9).
- **Polled forms.** lwIP (`NO_SYS`), OpenThread (main-loop alarm service), coreMQTT, and FatFs's blocking driver have
  native polled forms; the radio and USB interrupts don't.
- **Rates.** Radio events tens per second (P8), USB packets up to thousands per second (P3), stack timers a few to
  tens per second (P1, P12, P15), clock changes 0 or 2 per connection event (P10).

## Not read, or left out
- The radio drivers OpenThread's platforms supply (nRF, EFR32, and others live in separate repositories) and an
  Ethernet MAC driver for lwIP: their per-interrupt work is estimated, not read.
- NimBLE's nRF5340 DPPI variant (`nrf53/`), its other drivers (`dialog_cmac`, `native`), extended and periodic
  advertising, ISO, and the scanner; Mynewt's own OS (not in the tree).
- TinyUSB's DMA mode for DWC2 (`handle_epout_dma`, `handle_epin_dma`), host stack, and the RTOS OSALs other than
  `osal_none`.
- OpenThread's CSL transmitter and wake-up listener, the radio's own CSMA and retransmission (`config/mac.h:354-399`,
  done in hardware or the platform by default), and the posix platform.
- FatFs's RTOS SD driver (`sd_diskio_dma_rtos.c`), USB host, and SRAM drivers.

## Subsystems read beyond memory-access's
At the granularity of each suite's `uses`:
- **lwip:** `src/core/timeouts.c`, `src/api/tcpip.c`, `src/core/tcp.c`, `src/core/ipv4/etharp.c`, `src/include/lwip`,
  `contrib/ports/freertos`, `contrib/examples/ethernetif`, `contrib/examples/example_app`.
- **tinyusb:** `src/portable/synopsys/dwc2`, `src/portable/st/stm32_fsdev`, `src/osal`, `src/class/cdc`,
  `src/class/audio`, `examples/device/cdc_msc`, `hw/mcu/dialog/da1469x/src`.
- **nimble:** `nimble/drivers/nrf5x`, `porting/nimble/src/hal_timer.c`, `porting/npl/freertos`, `porting/npl/riot`
  (its `syscfg.h`), `babblesim/hw`.
- **openthread:** `src/core/common/timer.cpp`, `src/core/common/time_ticker.cpp`, `src/core/thread`, `src/core/config`,
  `include/openthread/platform`, `examples/apps/cli`, `examples/platforms/simulation`.
- **mbedtls:** `library/timing.c`, `include/mbedtls`; `ssl_msg.c` and `tf-psa-crypto/drivers/builtin/src` are in `uses`.
- **fatfs:** `source/drivers/sd`, `source/drivers/template`, `source/ffconf_template.h`.
- **coremqtt:** none beyond `source`.
- **littlefs, nanopb:** none.
