# Study: rtos

Status: reader's notes, input to the report

Marks as in [dma-profile.md](../dma-profile.md#weights): **[S]** bounded by source (a constant, a Kconfig default, an
example's configuration), **[E]** estimate with its derivation, "needs [M]" where neither bounds it. Read only, nothing
built or run. Paths are relative to each project's tree at its pin (Zephyr's tree is the `zephyr/` directory of its
west workspace; its STM32 HAL and LL are under `modules/hal/stm32/stm32cube/stm32u5xx/drivers`, written "LL" and
"HAL" below). The fact base is [facts/firmware.md](../../../facts/firmware.md). "Start" counts the register accesses
from the driver's entry to the channel enable, "finish" those from the completion interrupt's entry to the channel
being free again; a read-modify-write counts as 1 R + 1 W. The U585 runs at 160 MHz (as in connections' rtos note).

| Suite | Commit | Subsystems read |
|---|---|---|
| zephyr | dccb09599635bdff17633fa7e9dab014b91dce90 (v4.4.2) | `drivers/dma/{dma_stm32u5.c,dma_stm32.c}`, `include/zephyr/drivers/dma.h`, `include/zephyr/dt-bindings/dma/stm32_dma.h`, `drivers/serial/uart_stm32.c`, `drivers/spi/{spi_stm32.c,spi_context.h}`, `drivers/adc/adc_stm32.c`, `drivers/i2s/i2s_stm32_sai.c`, `drivers/i2c/{i2c_stm32.c,i2c_stm32_v2.c,Kconfig.stm32}`, `drivers/disk/sdmmc_stm32.c`, `drivers/flash/flash_stm32_ospi.c`, `drivers/display` and `drivers/pwm/pwm_stm32.c` (a search for DMA and DMA2D), `soc/st/stm32/common/{stm32_cache.c,stm32_cache.h}`, `soc/st/stm32/stm32u5x/Kconfig.defconfig`, `dts/arm/st/u5/stm32u5.dtsi`, `boards/st/b_u585i_iot02a/`, `tests/drivers/dma/{loop_transfer,chan_blen_transfer}`, `tests/drivers/uart/uart_async_api`, `tests/drivers/spi/spi_loopback`, `tests/drivers/adc/adc_api`, `tests/drivers/i2s/i2s_speed`, the U585 overlays of `tests/drivers/uart/uart_elementary`, `tests/subsys/modem/backends/uart`, `samples/drivers/uart/async_api`, `samples/drivers/spi_flash`, `samples/net/cellular_modem`; LL `include/stm32u5xx_ll_dma.h`, HAL `src/{stm32u5xx_hal_dma.c,stm32u5xx_hal_sai.c}` |
| embassy | abf0a528ba34f8d4ef38c4c2539e333453395500 | `embassy-stm32/src/dma/{mod.rs,gpdma/,ringbuffer/mod.rs}`, `embassy-stm32/build.rs` (the ring-buffer descriptor statics), `embassy-stm32/src/usart/{mod.rs,ringbuffered.rs}`, `embassy-stm32/src/spi/mod.rs`, `embassy-stm32/src/i2c/v2.rs`, `embassy-stm32/src/adc/{mod.rs,ringbuffered.rs}`, `embassy-stm32/src/sai/mod.rs`, `embassy-stm32/src/sdmmc/mod.rs`, `embassy-stm32/src/dma2d/mod.rs`, `embassy-stm32/src/timer/low_level.rs`, `tests/stm32/{Cargo.toml,src/common.rs}`, `tests/stm32/src/bin/{usart_dma,usart_rx_ringbuffered,spi_dma,adc}.rs`, `examples/stm32u5/src/bin/{dac_dma,pdm}.rs`, `examples/stm32f4/src/bin/ws2812_pwm.rs` |
| nuttx | 2b5c0de5e933281c209f954a63b99cf10c132346 (13.1.0) | `arch/arm/src/stm32u5/` (`Kconfig`, `Make.defs`, `stm32_spi.c`), `arch/arm/src/common/stm32/` (`Make.defs`, `Kconfig.periph`, `Kconfig.uart`, `Kconfig.have`, `stm32_serial_m3m4_v1v2v3v4.c`, `stm32_serial_m33_v3.c`, `stm32_spi_m3m4_v2v3v4.c`, `stm32_dma_m3m4_v2_stream.c`), `drivers/serial/{serial_io.c,serial_dma.c}`, `boards/arm/stm32u5/b-u585i-iot02a/configs/nsh/defconfig` |
| freertos-kernel | 89592801dd8b73329a7583719b7e3567b50910e5 (V11.3.3) | a search of the whole tree for DMA |
| threadx | b2868c3d2849aab95d04cedcf8885d3f81798c86 (v6.5.2.202603b) | a search of the whole tree for DMA |

Absent from the trees, or absent for the U585:
- **NuttX has no GPDMA driver.** `arch/arm/src/stm32u5/Kconfig:47,67` selects `STM32_HAVE_GPADMA1` and
  `STM32_HAVE_LPDMA1`, and `common/stm32/Kconfig.periph:104-112` offers `STM32_GPADMA1`, but
  `common/stm32/Make.defs:163-175` compiles a DMA driver only for the DMA v1 and v2 stream families, and no file in
  `arch/arm/src/stm32u5` or `common/stm32` programs a GPDMA. The U5 SPI driver carries DMA code
  (`stm32u5/stm32_spi.c:1106-1141`, `:1782-1870`) that calls `stm32_dmasetup` and `stm32_dmastart`, which nothing on
  the U5 provides; the board's only configuration, `nsh`, enables no DMA (`configs/nsh/defconfig`, searched). NuttX's
  DMA patterns below come from its STM32F2/F4/F7 drivers (the `m3m4` files), for comparison only. Its DMA2D driver
  (`common/stm32/Make.defs:337-341`) is built for `STM32_HAVE_IP_DMA2D_M3M4_V1`, which the U5 does not select.
- **FreeRTOS:** none. `grep -rli '\bdma'` finds 8 files: `History.txt`, the AT91SAM7 register headers of two ports
  (`portable/GCC/ARM7_AT91SAM7S/`, `portable/IAR/AtmelSAM7S64/`), and the ESP32 port's reservation of a DMA-capable
  heap pool (`portable/ThirdParty/GCC/Xtensa_ESP32/port_common.c:109-117`). No driver, and no stream buffer fed by a
  DMA interrupt in the tree (`stream_buffer.c` and `queue.c` have no hit).
- **ThreadX:** none. The same search finds 48 files, all in example builds of other cores (RISC-V CSI driver headers
  under `ports/risc-v32/gnu/example_build/xuantie_smartl_fpga/`, the module examples' vector tables under
  `ports_module/*/example_build/`); none in `common/`, `ports/cortex_m33/`, or `utility/`.
- **Zephyr on the U585:** no DMA2D driver (the `drivers/display` search finds none; the LTDC driver does not use one);
  the SDMMC driver uses the SDMMC's own internal DMA when `idma` is set (`drivers/disk/sdmmc_stm32.c:525-541`), not
  the GPDMA, and the board enables no SDMMC; `drivers/pwm/pwm_stm32.c` has no DMA. The board enables `gpdma1`
  (`boards/st/b_u585i_iot02a/b_u585i_iot02a.dts:91-93`) but assigns no channel itself; the SoC file assigns SAI1 A and
  B to channels 1 and 0 (`dts/arm/st/u5/stm32u5.dtsi:537-550`), and every other assignment is a test's or sample's
  overlay.

## Patterns

### R1 Memory-to-memory copy, one block per start, the next block started from the completion interrupt
- **Where:** zephyr `tests/drivers/dma/loop_transfer/src/test_dma_loop.c:33-38` (8 192-byte source, four 8 192-byte
  destinations, 32-byte alignment), `:46-63` (the completion callback configures and starts the next block),
  `:108-158` (first start, then a 250 ms sleep), `tests/drivers/dma/loop_transfer/Kconfig:21-23` (size),
  `boards/b_u585i_iot02a.conf` (channel 2); `tests/drivers/dma/chan_blen_transfer/src/test_dma.c:46-120` and
  `test_buffers.h:9-10` (48 bytes, bursts of 8 and 16 beats, channels 5 and 10 per its U585 `.conf`, a semaphore
  given by the callback). Driver: `drivers/dma/dma_stm32u5.c:384-660` (configure), `:695-720` (start), `:282-332`
  (interrupt). Embassy: none; its GPDMA `configure` panics on memory to memory
  (`embassy-stm32/src/dma/gpdma/mod.rs:646`), and the `mem2mem` test needs a feature the U585 lacks
  (`tests/stm32/Cargo.toml:32, 253-255`).
- **What firmware and the DMA do:** firmware writes the channel's whole configuration, enables it with a software
  request, and the channel copies the block; the completion interrupt runs the test's callback, which configures the
  same channel for the next destination and enables it again. The thread sleeps meanwhile.
- **Endpoints:** plain memory to plain memory (static arrays).
- **Pacing:** memory to memory.
- **Transfers per second [S]/[E], units, bytes per unit:** 4 blocks back to back per test case, then the 250 ms
  sleep [S]: 16 per second averaged over the case [E]; 8 192 units of 1 byte [S] (byte widths, `:110-113`).
  chan_blen: 1 block of 48 units of 1 byte per case [S].
- **Core accesses while it runs:** none; firmware reads the destinations only after the sleep (`:166-175`).
- **Start and finish:** start 21 R + 35 W (configure 19 R + 27 W: the channel suspend, reset, and enabled check
  3 R + 2 W, 7 flag clears, 2 burst lengths, 2 addresses, 10 field writes each a read-modify-write, 4 interrupt
  enables; then start 2 R + 8 W: enabled check, 7 flag clears, enable) [S]; 300-600 instructions with the API and the
  checks [E]. Finish: 3 R + 1 W in the interrupt (HT enable, TC enable, TC flag, TC clear) [S], 80-150 instructions
  to the callback [E].
- **Completion observed by:** the TC interrupt; the next start runs in the interrupt itself.
- **Mode:** single; Zephyr's U5 driver accepts one block only (`head_block`) and equal source and destination widths
  (`dma_stm32u5.c:431-436`; the older `dma_stm32.c:343-345` the same).
- **Widths:** equal (byte).
- **Buffers lie:** static, aligned to 32 bytes (`DMA_DATA_ALIGNMENT`, `:34`), in plain RAM; no bounce buffer.
- **Channels at once:** 1.
- **Polled form:** none in firmware; the suspend path spins on SUSPF with 800 us busy waits
  (`dma_stm32u5.c:722-742`).
- **Notes:** the test has three cases, each 4 blocks (`test_dma_loop.c:485-514`); the second suspends and resumes the channel mid-block (`:180-324`), the third stops and restarts it (`:360-483`).

### R2 One buffer sent to a data register, one block per write
- **Where:** zephyr `drivers/serial/uart_stm32.c:1736-1880` (`uart_stm32_async_tx`: clear the UART's TC flag, enable
  its interrupt, configure and start the channel, enable DMAT), `:1489-1500` (the UART's TC interrupt ends it),
  `:1640-1660` (the DMA callback reads the remaining count); `drivers/i2c/i2c_stm32_v2.c:132-218` (one block per
  message, experimental, `drivers/i2c/Kconfig.stm32:59-64`). embassy `embassy-stm32/src/usart/mod.rs:628-674` (one
  block per `write`; it waits for the UART's TC only in half-duplex mode, `:651-661`), `embassy-stm32/src/i2c/v2.rs:1211-1240`. nuttx (F4 family)
  `common/stm32/stm32_serial_m3m4_v1v2v3v4.c:3156` (`up_dma_send`, from the serial ring).
- **What firmware and the DMA do:** firmware programs a block from the caller's buffer to the transmit register and
  enables the UART's DMA request; the UART requests one byte per free FIFO slot until the block ends; firmware
  learns the end from the UART's transmit-complete interrupt (Zephyr) or the DMA's TC interrupt (Embassy).
- **Endpoints:** memory to a data register (`USART_TDR`, `I2C_TXDR`); fixed destination address.
- **Pacing:** UART TX (I2C TX for the I2C form).
- **Transfers per second, units, bytes per unit:** Embassy `usart_rx_ringbuffered`: 500 000 baud
  (`tests/stm32/src/bin/usart_rx_ringbuffered.rs:48`), blocks of 1-256 bytes (mean 128.5) separated by a 0-1 ms
  sleep (`:73-83`): 128.5 x 20 us + 0.5 ms = 3.07 ms per block, about 325 per second and 41 800 bytes per second [E].
  Embassy `usart_dma`: 42 blocks of 128 bytes at 115 200 baud (`usart_dma.rs:33, 40-60`; default baud
  `usart/mod.rs:357`): about 90 per second while it runs [E]. Zephyr `uart_async_api`: blocks of 4-10 bytes
  (`tests/drivers/uart/uart_async_api/src/test_uart_async.c:246, 256, 469, 544`) about every 100 ms (its semaphore
  waits): about 10 per second [E]. 1 byte per unit [S].
- **Core accesses while it runs:** none; the caller's buffer is borrowed until the end.
- **Start and finish:** Zephyr start 21 R + 35 W in the DMA driver plus 3-4 UART accesses (TC clear, TC enable, DMAT
  set) [S], 400-700 instructions [E]; finish: the UART ISR's status reads and TC disable (4-6 accesses), the DMA
  interrupt's 3 R + 1 W, one BNDT read [S]. Embassy start 2 R + 11 W (`gpdma/mod.rs:629-778`: an enabled check, a
  reset, the flag clear, LLR, TR1, TR2, TR3, BR1, SAR, DAR, CR, then the enable) [S], 80-150 instructions [E];
  finish: interrupt 1 R + 1 W (`:548-610`), the future's status read per poll (`:1294-1306`), and on drop a pause,
  two status reads, and a reset (4 R + 2 W, `:1282-1289`) [S].
- **Completion observed by:** Zephyr the UART's TC interrupt (`uart_stm32.c:1489`) and the DMA TC interrupt; Embassy
  the DMA TC interrupt, then a read of the channel's status (IDLEF/SUSPF) when the task runs.
- **Mode:** single.
- **Widths:** equal (byte); Embassy programs packing when the widths differ (`gpdma/mod.rs:690-696`), not on this
  path.
- **Buffers lie:** Zephyr: the caller's, which must pass `stm32_buf_in_nocache` (`uart_stm32.c:1769-1772`); on the U5
  the data cache caches only external memory, so any buffer in the image's RAM passes
  (`soc/st/stm32/common/stm32_cache.c:21-29`, `stm32u5x/Kconfig.defconfig:16-17`); the tests use static arrays aligned
  to a pointer. Embassy: locals of an async task, which the executor keeps in the task's static storage.
- **Channels at once:** 1 per direction; with R3 or R4, 2 (USART3 on channels 0 and 1 in every U585 overlay and in
  Embassy's `tests/stm32/src/common.rs:332`).
- **Polled form:** Embassy `Transfer::blocking_wait` spins on the channel status (`gpdma/mod.rs:1267-1274`); the UART
  paths await instead.
- **Notes:** Zephyr's U5 errata option sends the first byte by the CPU and the rest by DMA (`uart_stm32.c:1806-1865`).

### R3 Reception into the caller's buffer, the next buffer swapped in at its end, a partial buffer reported at line idle
- **Where:** zephyr `drivers/serial/uart_stm32.c:1919-1995` (`uart_stm32_async_rx_enable`: block into the first buffer,
  request the next, enable IDLE or the receiver time-out), `:1466-1490` (IDLE interrupt flushes at once or arms a
  timer), `:1324-1391` (flush: the remaining count gives the bytes received), `:1694-1734` (DMA TC: report, swap),
  `:1662-1692` (`dma_reload` onto the next buffer), `:2056` (the application hands the next buffer). embassy
  `embassy-stm32/src/usart/mod.rs:1072-1280` (`read_until_idle`: one block, IDLE interrupt, the remaining count at
  `:1275`).
- **What firmware and the DMA do:** the channel moves each received byte to the current buffer. At line idle (or the
  receiver time-out) the UART interrupts and firmware reads the channel's remaining count to report the bytes so far,
  with the channel still running. When the buffer is full the TC interrupt reports it and reprograms the channel
  onto the next buffer that the application supplied in answer to the buffer request.
- **Endpoints:** a data register (`USART_RDR`) to memory.
- **Pacing:** UART RX.
- **Transfers per second, units, bytes per unit:** Zephyr test: buffers of 5, 10, and 12 bytes
  (`test_uart_async.c:114-116, 391-392, 486`) at 115 200 baud (`boards/st/b_u585i_iot02a/b_u585i_iot02a-common.dtsi:104`
  for USART3), filled by R2's 4-10-byte writes: about 10 blocks per second [E]; Embassy `usart_dma`: 42 blocks of 128
  bytes [S]. 1 byte per unit.
- **Core accesses while it runs:** reads of the destination behind the channel: at each idle event the application's
  callback reads the bytes reported so far (`async_evt_rx_rdy`, `:1215-1238`), while the channel keeps writing the
  rest of the buffer; per byte 1 read, per idle event 1 remaining-count read [S].
- **Start and finish:** Zephyr start 21 R + 35 W plus the UART's RX interrupt disable and IDLE set-up (4-6 accesses)
  [S]; per idle event 2 R + 1 W on the UART and 1 R of BNDT [S]; per swap `dma_reload` 5 R + 6 W (disable 3 R + 2 W,
  2 addresses, BNDT, enable) plus 1 R in `dma_start` and 1 W to clear IDLE [S], 300-500 instructions [E]. Embassy
  as R2, plus the IDLE checks (ISR read, ICR write, CR1 read-modify-write, `usart/ringbuffered.rs:387-410` shares the
  routine).
- **Completion observed by:** the UART's IDLE or receiver-time-out interrupt with a read of the remaining count; the
  DMA TC interrupt for a full buffer.
- **Mode:** double buffer by reprogramming: two caller buffers, one block each, the channel reloaded between them.
  The DMA's own circular mode is the alternative (R4) when the overlay sets the cyclic flag
  (`include/zephyr/dt-bindings/dma/stm32_dma.h:16`); no U585 overlay sets it.
- **Widths:** equal (byte; 16-bit with 9-bit data, `:2204-2215`).
- **Buffers lie:** caller's static arrays aligned to a pointer, in `.bss`.
- **Channels at once:** 2 with R2.
- **Polled form:** none; the flush runs from the IDLE interrupt or a kernel timer's work item (`:2012-2040`).

### R4 Circular reception ring, read behind the channel through its remaining count
- **Where:** embassy `embassy-stm32/src/usart/ringbuffered.rs:112-130` (ring on the RX channel), `:159-181` (IDLE
  interrupt and DMAR on), `:245-282` (read: copy what is there, else wait), `:285-345` (wait for idle, half, or full),
  `embassy-stm32/src/dma/ringbuffer/mod.rs:51-79` (position from the completed-lap count and the remaining count),
  `:227-286` (copy out), `embassy-stm32/src/dma/gpdma/ringbuffered.rs:38-77, 98-140`; test
  `tests/stm32/src/bin/usart_rx_ringbuffered.rs:15, 48, 55-56, 86-152`. zephyr: the same through `cyclic` in
  `uart_stm32.c:1725-1733` and `:1342-1371`, not used by a U585 overlay. nuttx (F4 family)
  `common/stm32/stm32_serial_m3m4_v1v2v3v4.c:174-181` (32-byte ring), `:1527-1534` (position from the residual),
  `:3003-3020` (one byte per call), `:3057-3066`, `:3323-3330` (DMA interrupt drains), `:3640-3660` (a polled drain),
  `drivers/serial/serial_io.c:154-200` (the upper half calls availability and receive per byte),
  `common/stm32/stm32_dma_m3m4_v2_stream.c:854` (the residual is one NDTR read).
- **What firmware and the DMA do:** the channel fills a ring in memory and wraps without stopping. Firmware wakes on
  the half-transfer and transfer-complete interrupts and on the UART's line idle, reads the remaining count to find
  the channel's position, and copies the bytes between its read position and that one.
- **Endpoints:** a data register (`USART_RDR`) to memory.
- **Pacing:** UART RX.
- **Transfers per second, units, bytes per unit:** one endless block of 256 units of 1 byte (Embassy test, `:15`)
  [S], wrapping every 256 bytes: at the test's 41 800 bytes per second (R2's rate, the loopback's) 163 laps per second
  [E]. NuttX: 32 units of 1 byte by default (`common/stm32/Kconfig.uart:859-863`) [S].
- **Core accesses while it runs:** per byte 1 read of the ring behind the channel (`ringbuffer/mod.rs:340-342`); per
  read call 2 register reads (TR1 for the width, BR1 for BNDT, `gpdma/mod.rs:618-624`); read calls: one per wake, the
  wakes being 2 per lap (half and full) plus 1 per idle line: about 2 x 163 + 325 = 650 per second [E]. NuttX: 2
  NDTR reads per byte (availability, then receive, each through the residual) plus 1 per batch [S].
- **Start and finish:** Embassy once: 1 R + 7 W for the list configuration (`gpdma/mod.rs:787-866`) and 1 R + 1 W to
  enable, plus the 6-word descriptor (R11) [S]; per half or full interrupt 1 R + 1 W [S]; per idle event 2 R + 2 W
  on the UART [S]; 100-300 instructions per wake [E].
- **Completion observed by:** a read of the remaining count after the half-transfer interrupt, the TC interrupt, or
  the UART's IDLE interrupt; the count, not the interrupt, gives the position.
- **Mode:** circular, by a one-node linked list (R11) on the GPDMA; by the DMA's CIRC bit on NuttX's F4
  (`stm32_serial_m3m4_v1v2v3v4.c:211, 220`).
- **Widths:** equal (byte).
- **Buffers lie:** a `static mut` array (Embassy test, `:55`); NuttX a static array per UART (`:652-716`).
- **Channels at once:** 2 in the test (CH0 TX for R2, CH1 RX ring).
- **Polled form:** yes: Embassy's `RingBufferedUartRx::read` copies whatever the count shows before it waits, and
  `ReadableRingBuffer::read` is a plain call with no interrupt (`ringbuffer/mod.rs:188-192`); NuttX's
  `stm32_serial_dma_poll` drains every ring from a timer or the power manager
  (`stm32_serial_m33_v3.c:2963` calls it before sleep).
- **Notes:** an overrun is detected when the position computed from the lap count passes the read position
  (`ringbuffer/mod.rs:166-186`).

### R5 SPI exchange on two channels per chunk, a fixed dummy word where a side has no buffer
- **Where:** zephyr `drivers/spi/spi_stm32.c:334-344` (dummy word), `:386-501` (TX and RX block set-up, the dummy with
  a fixed address), `:2035-2180` (`transceive_dma`: per chunk RX then TX configured and started, the SPI's DMA
  requests enabled, then a wait), `:1769-1800` (wait on a semaphore), `:1953-1990` (both callbacks set flags),
  `drivers/spi/spi_context.h:631-640` (chunk = the shorter of the current TX and RX buffers); test
  `tests/drivers/spi/spi_loopback/boards/b_u585i_iot02a.overlay` (SPI1, channels 0 and 1, 500 kHz and 16 MHz),
  `overlay-stm32-spi-dma.conf`, `src/spi.c:84-97` (18, 36, and 8 192-byte buffers), `:604-616`, `:967-1005` (the two
  large transfers). embassy `embassy-stm32/src/spi/mod.rs:1483-1530` (`transfer_inner`: RX and TX joined),
  `:1362-1370` (receive-only by TSIZE on the U5's SPI, one RX channel), `:1445` (older SPIs clock a fixed byte);
  test `tests/stm32/src/bin/spi_dma.rs:33, 65-80` (1 MHz, 9-word buffers). nuttx `stm32u5/stm32_spi.c:1782-1870`
  (dummies `rxdummy`, `txdummy`, a DMA threshold), unbuildable on the U5 (see above); the F4 driver
  `common/stm32/stm32_spi_m3m4_v2v3v4.c:1087-1190`.
- **What firmware and the DMA do:** per chunk firmware programs the RX channel from the data register into the receive
  buffer and the TX channel from the transmit buffer into the data register, enables both DMA requests and the SPI,
  and sleeps until both completion interrupts arrive. With no transmit buffer the TX channel sends one zero word from
  a fixed address; with no receive buffer the RX channel writes every word to one fixed address.
- **Endpoints:** memory to `SPI_TXDR`, `SPI_RXDR` to memory; the dummy is a fixed memory address (no increment).
- **Pacing:** SPI TX and RX.
- **Transfers per second, units, bytes per unit:** 2 blocks per chunk. Zephyr test: per test case one or a few
  transceives of 18-36 bytes, two of 8 192 bytes at 16 MHz (4.1 ms each) [S]; Embassy test: about 40 transfers of 9
  words of 1, 2, or 4 bytes [S]. Rates per second are a test's sequence; 1 byte per unit for 8-bit frames.
- **Core accesses while it runs:** none; firmware sleeps on the semaphore or the future.
- **Start and finish:** Zephyr per chunk 2 x (21 R + 35 W) in the DMA driver plus 3-6 SPI accesses [S], 800-1 200
  instructions [E]; finish 2 x (3 R + 1 W) in the interrupts, a busy-flag poll on the SPI (`:564-590`), and the
  requests disabled [S]. Embassy per chunk 2 x (2 R + 11 W), finish as R2 [S].
- **Completion observed by:** both TC interrupts (Zephyr flags then a semaphore; Embassy two futures joined), then a
  poll of the SPI's busy or end-of-transfer flag.
- **Mode:** single, two channels.
- **Widths:** equal (the frame size, `spi_stm32.c:1020-1026`).
- **Buffers lie:** the test's static arrays in `.nocache` when the cache needs it (`spi.c:70-74`), else plain; the
  dummy a static word aligned to 32 bytes (`spi_stm32.c:344`).
- **Channels at once:** 2.
- **Polled form:** none on the DMA path.

### R6 ADC sequence into memory, the channel configured, started, and stopped per sequence
- **Where:** zephyr `drivers/adc/adc_stm32.c:329-382` (block of one sequence, DR to the buffer), `:1298-1326` (each
  sampling configures and starts the channel before the conversion), `:914-968` (TC callback stops the channel and
  completes the sampling), `:303-327` (ADC's DMA request mode); test
  `tests/drivers/adc/adc_api/boards/b_u585i_iot02a.overlay` (ADC1, channel 0, 16-bit both sides, 15 inputs),
  `testcase.yaml:32-36`. embassy `embassy-stm32/src/adc/mod.rs:984-1027` (`read_sequence`: one block per call), test
  `tests/stm32/src/bin/adc.rs:177-233` (4-sample sequences, 4 calls; 2-sample configured sequences).
- **What firmware and the DMA do:** per sequence firmware programs a block of one word per channel, starts the ADC,
  and the ADC requests one transfer per conversion; at the block's end the TC interrupt stops the channel and wakes
  the reader; a repeated sampling programs the channel again.
- **Endpoints:** `ADC_DR` to memory.
- **Pacing:** ADC end of conversion.
- **Transfers per second, units, bytes per unit:** one block per sequence, units = channels per sequence (up to 15 in
  the overlay) [S], 2 bytes per unit [S]; sequences per second are the test's, at `interval_us` 0 or 100 ms
  (connections' rtos note R14): a few to tens per second while the test runs [E].
- **Core accesses while it runs:** none.
- **Start and finish:** Zephyr per sequence start 21 R + 35 W, finish 3 R + 1 W in the interrupt and 8 R + 13 W in
  `dma_stop` (enabled check, 4 interrupt disables, 7 clears, suspend and reset): 32 R + 49 W per sequence in the DMA
  driver [S], plus the ADC's OVR check (`:928-932`) [S]; 600-1 000 instructions [E]. Embassy 9 R + 14 W per sequence
  (R2's figure) [S].
- **Completion observed by:** the TC interrupt.
- **Mode:** single, reprogrammed per sequence.
- **Widths:** equal (16-bit) in the overlay; Embassy reads 16 bits from the 32-bit DR.
- **Buffers lie:** the caller's sequence buffer (static in the test); Zephyr assumes non-cacheable RAM (`:941-942`).
- **Channels at once:** 1.
- **Polled form:** none on the DMA path (the polled ADC form has no DMA; connections' R14).

### R7 A streaming peripheral into a circular ring (ADC, SAI, MDF), read by a task
- **Where:** embassy `embassy-stm32/src/adc/mod.rs:1143-1180` and `adc/ringbuffered.rs:30-60, 178` (ADC ring, reads
  aligned to the sequence, `read_latest` drops old data), `embassy-stm32/src/sai/mod.rs:448-491, 781-810` (SAI ring,
  readable or writable), `examples/stm32u5/src/bin/pdm.rs:34-36, 63, 85-95` (MDF, 256-word ring at 2 MHz PDM clock,
  read once per second); `examples/stm32u5/src/bin/dac_dma.rs:45-56` (DAC at 10 kHz from a timer, one write per
  sample).
- **What firmware and the DMA do:** as R4, with the peripheral paced by its own clock or a timer instead of a line:
  the channel fills (or drains) a ring endlessly; a task reads (or writes) through the remaining count after the
  half and full interrupts.
- **Endpoints:** `ADC_DR`, `SAI_xDR`, `MDF_DFLTxDR` to memory, or memory to `SAI_xDR`.
- **Pacing:** ADC (continuous or timer-triggered), SAI frame clock, MDF.
- **Transfers per second, units, bytes per unit:** one endless block; units = the ring's length [S]; no U585 test runs
  it; rates are the application's (for example 48 000 stereo 16-bit frames per second, 192 000 bytes per second, for
  SAI audio [E]).
- **Core accesses while it runs:** reads behind the channel (or writes ahead of it for SAI TX), 1 per unit, and 2
  register reads per call [S], as R4.
- **Start and finish:** once, as R4.
- **Completion observed by:** the remaining count after the half or full interrupt.
- **Mode:** circular (one-node list, R11).
- **Widths:** equal; the ADC ring is 16-bit from the 32-bit DR.
- **Buffers lie:** the caller's (a static or a task's local).
- **Channels at once:** 1 per stream.
- **Polled form:** yes, `read_latest` and the ring's plain `read` [S].

### R8 Audio block per transfer through the vendor HAL, restarted from the completion interrupt
- **Where:** zephyr `drivers/i2s/i2s_stm32_sai.c:116-170` (RX complete: queue the block, take a new one from the
  slab, start the HAL's receive by DMA), `:172-235` (TX complete: free the block, start the next), `:300-330` and
  `:394` (the HAL's DMA handle, normal mode, the Zephyr channel marked as overridden by the HAL), HAL
  `src/stm32u5xx_hal_sai.c:1524-1640` (`HAL_SAI_Transmit_DMA`: start the channel, enable the SAI's interrupts and
  DMAEN, poll the SAI FIFO level until it is not empty, enable the SAI), `src/stm32u5xx_hal_dma.c:525-575`
  (`HAL_DMA_Start_IT`), `:1587-1604` (BNDT, flag clear, SAR, DAR), `:897` (its interrupt handler);
  `tests/drivers/i2s/i2s_speed/src/test_i2s_speed.c:20-55, 271-373` (20 blocks of 64 stereo 16-bit samples, 8 to 96
  kHz).
- **What firmware and the DMA do:** each block is one DMA transfer; the completion interrupt runs the HAL's handler,
  which calls the driver's callback, which starts the next block. Between the end of one block and the start of the
  next the SAI runs from its FIFO.
- **Endpoints:** memory to `SAI_xDR`, `SAI_xDR` to memory.
- **Pacing:** SAI frame clock.
- **Transfers per second, units, bytes per unit:** 256-byte blocks (64 frames x 2 channels x 2 bytes) [S]: 750 per
  second at 48 kHz, 1 500 at 96 kHz [E]; 128 units of 2 bytes (16-bit, `stm32u5.dtsi:538`) [S].
- **Core accesses while it runs:** none to the running block; the next TX block is written by the application into a
  different slab block before it is queued.
- **Start and finish:** start about 6 R + 8 W in the HAL (BNDT read-modify-write, flag clear, SAR, DAR, interrupt
  enables, channel enable) plus 3-5 SAI accesses and at least 1 FIFO-level read [S]; finish: Zephyr's wrapper 3 R,
  the HAL's handler 8-12 status and enable reads and 2-3 clears [S/E]: about 20-25 R + 12-14 W per block, which
  agrees with the fact base's 27 R + 12 W ([firmware.md](../../../facts/firmware.md):55) within the HAL's branch
  choices; 500-900 instructions [E].
- **Completion observed by:** the TC interrupt through the HAL.
- **Mode:** single, restarted per block (`hdma.Init.Mode = DMA_NORMAL`, `:324`).
- **Widths:** equal (16-bit).
- **Buffers lie:** a memory slab; the test puts it in `__nocache` when the cache needs it (`:44-46`).
- **Channels at once:** 2 for full duplex (SAI1 A on channel 1, B on channel 0).
- **Polled form:** none.
- **Notes:** the U585 board enables no SAI, so no U585 test runs this path.

### R9 Timer compare registers written by DMA at each update event
- **Where:** embassy `embassy-stm32/src/timer/low_level.rs:1187-1258` (one compare register per update, memory 8 or 16
  bits to a 16- or 32-bit CCR with zero extension), `:1274-1329` (burst through DMAR: DCR set to the first CCR and the
  count, all selected CCRs per update), `:1149-1185` (a circular ring into one CCR, R11);
  `examples/stm32f4/src/bin/ws2812_pwm.rs:63, 74-105` (800 kHz updates, 25-value frames, 50 us between frames).
  zephyr, nuttx (U5): none.
- **What firmware and the DMA do:** firmware fills a table of pulse widths and programs the channel to the timer's
  CCR (or DMAR); each update event requests one transfer (or one burst of N), which the timer applies to the next
  period.
- **Endpoints:** memory to a timer's `CCRx` (a register with effect on the next period) or to `TIMx_DMAR`, whose
  writes the timer redirects to N consecutive registers.
- **Pacing:** timer update.
- **Transfers per second, units, bytes per unit:** the F4 example: one block of 25 units of 2 bytes per frame, a
  frame each 31.25 us + 50 us + set-up, about 12 000 blocks and 300 000 units per second while it runs [E]; on the
  U5 no example or test [S].
- **Core accesses while it runs:** none for a block; for the ring, writes ahead of the channel (R7's writable form).
- **Start and finish:** per block 2 R + 11 W in the DMA driver plus 2-4 timer accesses (UDE or CCDE, DCR twice for a
  burst) [S]; finish as R2.
- **Completion observed by:** the TC interrupt; the timer then keeps the last width.
- **Mode:** single per frame; circular for the ring.
- **Widths:** differ: 8- or 16-bit memory to a 16- or 32-bit CCR, zero extended (`:1229`, `:1169`).
- **Buffers lie:** the caller's (a const table or a task's local).
- **Channels at once:** 1 per timer.
- **Polled form:** none.

### R10 External flash data through OCTOSPI by the HAL's DMA
- **Where:** zephyr `drivers/flash/flash_stm32_ospi.c:48-54, 73-122` (DMA when the node has `dmas`), `:2244`
  (channel overridden by the HAL), `:2276` (normal mode), `:221-280` (read and write by `HAL_OSPI_Receive_DMA` and
  `HAL_OSPI_Transmit_DMA`, then a semaphore); `samples/drivers/spi_flash/boards/b_u585i_iot02a.overlay` (OCTOSPI2,
  channel 12, request 41).
- **What firmware and the DMA do:** per read or page program the HAL programs one block between the OCTOSPI's data
  register and the caller's buffer and the thread sleeps until the completion interrupt.
- **Endpoints:** `OCTOSPI_DR` to memory and back.
- **Pacing:** OCTOSPI.
- **Transfers per second, units, bytes per unit:** one block per flash read or page write (page 256 bytes) [S]; the
  sample's sequence sets the rate (a few per run) [S].
- **Core accesses while it runs:** none.
- **Start and finish:** as R8's HAL path [E].
- **Completion observed by:** the TC interrupt through the HAL.
- **Mode:** single. **Widths:** equal. **Buffers lie:** the caller's. **Channels at once:** 1.
- **Polled form:** none on the DMA path; the non-DMA form is interrupt-driven (`:230`, `:271`).

### R11 A one-node descriptor in RAM that makes a channel circular
- **Where:** zephyr `drivers/dma/dma_stm32u5.c:27` (2 words per channel), `:576-611` (the node holds only the source
  or destination address; the channel reloads it at each block end, and the node does not link onward), `:901-905`
  (a static array of nodes, one pair per channel, `__nocache_noinit`). embassy `embassy-stm32/build.rs:2927-2958`
  (one static descriptor slot per channel), `embassy-stm32/src/dma/gpdma/linked_list.rs:195-262` (a 6-word item: TR1,
  TR2, BR1, SAR, DAR, LLR), `:314-328` (circular: the item links to itself), `:333-354` (ping-pong: two items),
  `gpdma/mod.rs:787-866` (LBAR, LLR, empty first block).
- **What firmware and the DMA do:** firmware writes the node before it enables the channel; at each block end the
  channel reloads its address registers (Zephyr) or its whole configuration (Embassy) from the node, which points at
  itself, so the block repeats forever.
- **Endpoints:** none of its own; the DMA reads the node from RAM at each block end.
- **Pacing:** that of the channel it serves.
- **Transfers per second, units, bytes per unit:** no transfer of its own; the DMA reads 1-2 words (Zephyr) or 6
  words (Embassy) per lap of R4 or R7 [S].
- **Core accesses while it runs:** none: neither project writes a node while its channel runs; Embassy rewrites a
  table only through `restart_linked_list`, which resets the channel first (`gpdma/mod.rs:1117-1139`).
- **Start and finish:** Zephyr 2 W of RAM and 3 R + 3 W more in configure (LBAR, link update, step mode) [S];
  Embassy 6 W of RAM and 1 R + 7 W [S].
- **Completion observed by:** n/a (the served channel's).
- **Mode:** linked list of one node (two for ping-pong), circular.
- **Buffers lie:** static; Zephyr's in the non-cacheable section when one exists; Embassy's LBAR holds the upper 16
  address bits, so all nodes of a channel lie in one 64 KB region.
- **Channels at once:** one node per circular channel. **Polled form:** n/a.

### R12 DMA2D fill, copy, and blend awaited through its interrupt
- **Where:** embassy `embassy-stm32/src/dma2d/mod.rs:424-438` (fill: color, register to memory), `:439-460` (copy),
  `:462-520` (blend), `:520-560` (start, then an interrupt wakes the task, which reads ISR and clears TCIF). zephyr:
  none; nuttx (U5): none (see above).
- **What firmware and the DMA do:** firmware writes the layer and output addresses, sizes, offsets, and pixel formats,
  sets START, and the task sleeps until the transfer-complete interrupt.
- **Endpoints:** memory to memory (frame buffers), or a register color to memory.
- **Pacing:** memory to memory.
- **Transfers per second, units, bytes per unit:** no U5 example or test; the examples are for F4, H735, and N6 [S].
- **Core accesses while it runs:** none in the driver.
- **Start and finish:** 8-15 register writes and the start [S]; finish 1 R + 1 W [S].
- **Completion observed by:** the DMA2D's TC interrupt, then a read of ISR.
- **Mode:** single 2D block. **Widths:** pixel-format conversion when the formats differ.
- **Polled form:** none.

## Each program's steady state

Main uses as connections' rtos note defined them. A pattern's share is its bytes per second over the program's, all
**[E]**. The test programs run one after another, so bytes per second over a suite's run is in proportion to the
bytes each test moves in one run; the shares below divide those.

| Program | Main use | DMA patterns | Shares |
|---|---|---|---|
| FreeRTOS | kernel only | none: no driver in the tree | none |
| ThreadX | kernel only | none: no driver in the tree | none |
| NuttX | nsh on b-u585i-iot02a, USART1 console by interrupt | none: no GPDMA driver, no DMA in `nsh` | none |
| Zephyr | the driver tests and samples on the board | R1, R5, R2, R3, R6 (R8, R10, R11 not in a U585 test) | R1 .732, R5 .260, R6 .004, R2 .002, R3 .002 |
| Embassy | the U585 tests (`usart_dma`, `usart_rx_ringbuffered`, `spi_dma`, `adc`) | R2, R4, R11, R3, R5, R6 | R2 .497, R4 .472 (with R11), R3 .025, R5 .005, R6 .001 |

Derivations:
- **Zephyr**, bytes per suite run: `loop_transfer` 3 cases x 4 x 8 192 = 98 304 bytes, `chan_blen_transfer` 4 x 48 =
  192 (R1: 98 496); `spi_loopback` 2 large transfers x 8 192 bytes x 2 channels = 32 768 plus about 27 small cases x
  about 36 bytes x 2 = about 2 000 (R5: about 35 000); `uart_async_api` about 300 bytes each way (R2 and R3: 300
  each); `adc_api`'s DMA case about 500 bytes (R6). Total about 134 600.
- **Embassy**, bytes per suite run: `usart_rx_ringbuffered` until 100 000 bytes are received
  (`usart_rx_ringbuffered.rs:148`): 100 000 by R4 and about 100 000 sent by R2; `usart_dma` 42 x 128 = 5 376 each
  way (R2 and R3); `spi_dma` about 1 000 (R5); `adc` about 100 (R6). Total about 211 800. R11 moves no bytes and
  shares R4's.
- In a steady state of the ring test alone (the longest Embassy run), R2 sends 41 800 bytes per second in about 325
  blocks and R4 receives the same in an endless block, its ring read 650 times per second.

## Interrupt or polled, per voting program
What each voting pattern's handler does, and what the core does until it runs. Registers of the driver only; the
exception's entry and return apart.

| Program, pattern (vote) | Form | Handler | The core meanwhile |
|---|---|---|---|
| Zephyr R1 (.732) | interrupt | 3 R + 1 W **[S]** (`drivers/dma/dma_stm32u5.c:282-332`), then for the first three of four blocks the next block's configure and start, 21 R + 35 W **[S]** (`tests/drivers/dma/loop_transfer/src/test_dma_loop.c:46-63`); 400-750 instructions **[E]**, R1's two figures added | the thread sleeps (`k_sleep`, `:154`) and the idle thread runs `WFI` with PRIMASK set, then unmasks (`kernel/idle.c:51, 75`, `arch/arm/core/cortex_m/cpu_idle.c:61-106`) |
| Zephyr R5, R6, R2 (.266) | interrupt | per channel 3 R + 1 W **[S]**; R5's callback sets a done bit per channel and gives a semaphore (`drivers/spi/spi_stm32.c:1953-1972`), R6's stops the channel, 8 R + 13 W (`drivers/adc/adc_stm32.c:915-947`), R2's end is the UART's own interrupt (`drivers/serial/uart_stm32.c:1489-1493`) | the thread waits on the semaphore until both done bits are set (`spi_stm32.c:1769-1801`); the idle thread's `WFI` |
| Zephyr R3 (.002) | interrupt | as R3 | as above (`tests/drivers/uart/uart_async_api/src/test_uart_async.c:249-250`) |
| Embassy R2, R5, R6 (.503) | interrupt | 1 R + 1 W **[S]**, a count, and the waker, which runs `SEV` (`embassy-stm32/src/dma/gpdma/mod.rs:548-610`, `embassy-executor/src/platform/cortex_m.rs:9-21`); 60-120 instructions **[E]**, from the counted source | the executor polls its tasks, then runs `WFE` (`cortex_m.rs:110-116`) |
| Embassy R4, R3 (.497) | interrupt | half and full: as R2's; line idle: 4 R + 1 W **[S]** on the UART (`embassy-stm32/src/usart/mod.rs:44-87`), and the waker | `WFE`; the woken task, not the handler, reads the count and the ring (`usart/ringbuffered.rs:245-354`) |

## The fact base, checked
- **Zephyr SAI 27 R + 12 W per block** (`firmware.md`:55): consistent with my count of the HAL path (R8: about 20-25 R
  + 12-14 W); the exact figure depends on the HAL handler's branches; needs [M] to settle.
- **Zephyr ADC 28 R + 38 W per sample** (`firmware.md`:55): the unit is one sequence (one DMA block), not one sample;
  my count of the U5 driver path is 32 R + 49 W per sequence with its stop (R6), 21 R + 35 W without the stop and the
  interrupt. Same order; needs [M].
- **Circular RX rings read BNDT** (`firmware.md`:152-156): confirmed for Embassy, but per read call, not per byte:
  2 register reads (TR1 and BR1) per call, about 650 calls per second in the ring test (R4). NuttX reads the count per
  character, twice (availability and receive), but only in its F2/F4/F7 serial driver; on the U585 NuttX has no DMA.
  Zephyr reads BNDT once per idle event (R3), not per character.

## Not read, or left out
- Zephyr's other U585 overlays with DMA (`samples/net/cellular_modem`, `tests/subsys/modem/backends/uart`,
  `samples/drivers/uart/async_api`): read only for their channel assignments; they use R2 and R3 on USART2 or USART3.
- Zephyr's RTIO paths for SPI and I2C (`spi_stm32.c:349-384`, `i2c_stm32_v2_rtio.c`) and the GPDMA's 2D and
  secure-channel settings.
- Embassy's examples beyond the three cited; its `hash_dma`, `i2s_dma`, `sdmmc`, and `mem2mem` tests, which the U585
  feature set does not build (`tests/stm32/Cargo.toml:32, 253-320`).
- NuttX's F2/F4/F7 DMA driver beyond the residual read; its `drivers/serial/serial_dma.c` upper half (`:99-310`,
  read only for its entry points).
- Rates that need [M]: Zephyr's ADC sequences per second; the instruction counts of every start and finish (all [E]);
  the loop-transfer suspend case's poll count.
