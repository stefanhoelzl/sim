# Study: large

Status: reader's notes, input to the report

The DMA patterns of the large projects (PX4, ArduPilot, MicroPython, ZMK, MCUboot, TF-M) and the libraries (LVGL,
CMSIS-DSP, CMSIS-NN, TFLite Micro), for [feature 2](../dma-profile.md). Marks as in
[the design note](../dma-profile.md#weights): **[S]** bounded by source (a constant, a parameter or Kconfig default,
an example's configuration), **[E]** estimate with its derivation, "needs [M]" where neither bounds it. Paths are
relative to each project's tree at its pin. A transfer is one programmed block (one start or one list node); a unit
is one beat. ArduPilot is GPL-3.0-or-later: its entries describe what the code does and quote nothing. The fact base
records the catalog's rows F and H (DMA reprogrammed per operation, hardware without the CPU, VESC at 375 k
transfers/s) and DMA2D's flag polls ([firmware.md](../../../facts/firmware.md), lines 50-57), and how firmware learns
a transfer's end (lines 152-156). The steady states are the connections study's (a flight on DShot with the IMU at
its default rate; the MicroPython REPL; ZMK typing; LVGL at rest and animating).

| Suite | Commit | Subsystems read |
|---|---|---|
| px4 | 935addf1d6bec6e955b155494a52e7eb4b750eb3 (v1.18.0) | `platforms/nuttx/src/px4/stm/stm32_common` (`dshot/dshot.c`, `srgbled_dma/srgbled_dma.cpp`, `io_pins/io_timer.c`, `include/px4_arch/dshot.h`), `platforms/nuttx/src/px4/stm/stm32h7` (`include/px4_arch/dshot.h`, `px4io_serial/px4io_serial.cpp`), `platforms/nuttx/src/px4/common/board_dma_alloc.c`, `src/drivers/dshot` (`DShot.cpp`, `DShot.h`, `module.yaml`), `src/drivers/pwm_out/module.yaml`, `src/drivers/px4io/px4io.cpp`, `src/modules/px4iofirmware/protocol.h`, `src/drivers/imu/invensense/icm42688p`, `src/drivers/lights/neopixel/neopixel.cpp`, `src/lib/led/led.h`, `src/lib/mixer_module/mixer_module.cpp`, `src/modules/sensors/vehicle_angular_velocity/imu_gyro_parameters.yaml`, `boards/px4/fmu-v6x` (`nuttx-config/nsh/defconfig`, `nuttx-config/include/board_dma_map.h`, `nuttx-config/scripts/script.ld`, `src/board_config.h`, `src/init.cpp`, `src/timer_config.cpp`), `boards/*/src/board_config.h` (searched for serial LEDs) |
| nuttx (for PX4) | 2b5c0de5e933281c209f954a63b99cf10c132346 (nuttx-13.1.0) | `arch/arm/src/stm32h7/stm32_dma.c`, `arch/arm/src/stm32h7/stm32_serial.c`, `arch/arm/src/stm32h7/stm32_spi.c` |
| ardupilot | d9c5097c3d8333435712ffed86bca8ce00c4bb46 (Copter-4.7.3) | `libraries/AP_HAL_ChibiOS` (`RCOutput.cpp`, `RCOutput.h`, `RCOutput_bdshot.cpp`, `shared_dma.cpp`, `shared_dma.h`, `UARTDriver.cpp`, `UARTDriver.h`, `SPIDevice.cpp`, `I2CDevice.cpp`, `sdcard.cpp`, `AnalogIn.cpp`, `AnalogIn.h`, `hwdef/common/bouncebuffer.c`, `hwdef/common/malloc.c`, `hwdef/common/stm32h7_mcuconf.h`, `hwdef/scripts/dma_resolver.py`, `hwdef/scripts/STM32H743xx.py`), `libraries/SRV_Channel/SRV_Channels.cpp`, `libraries/AP_Motors/AP_MotorsMulticopter.cpp`, `libraries/AP_InertialSensor/AP_InertialSensor_Invensense.cpp` |
| micropython | 0fd6c573ea815774668bbb16b8e197c8822368b2 (v1.29.0) | `ports/stm32` (`dma.c`, `spi.c`, `sdcard.c`, `machine_i2s.c`, `dac.c`, `adc.c`, `uart.c`), `ports/rp2` (`rp2_dma.c`, `machine_spi.c`, `machine_i2s.c`), `ports/mimxrt` (`machine_i2s.c`, `machine_spi.c`, searched), `ports/nrf/modules/machine/spi.c`, `docs/library/machine.I2S.rst` |
| zmk | edf5c0814fd3ea202e43aad2d68fd32e882a518c (v0.3.0) | searched for DMA: `app`; `app/src/split/wired` (`Kconfig`, `wired.c`), `app/boards/arm/glove80/glove80_lh.dts`, `app/src/rgb_underglow.c` |
| mcuboot | 725d63c9d5bc1bb572d802e7a768daf504186daf (v2.5.0) | searched for DMA: whole tree |
| tf-m | 0b40d7806136baadf489febf8e2f91bf87aca63d (TF-Mv2.3.1) | searched for DMA: `platform/ext/target/stm` (outside the vendored HAL), `secure_fw`; `platform/ext/target/stm/common/stm32u5xx/secure/target_cfg.c` |
| lvgl | 80ca777e37a2b176770726a02e07a6fb79ef0b39 (v9.6.0) | `src/draw/dma2d`, `src/draw/sw` (by the DMA2D unit's evaluation only), `src/display/lv_display.c`, `src/core/lv_refr.c`, `src/drivers/display/st_ltdc`, `src/drivers/display/mipi/lv_lcd_generic_mipi.c`, `lv_conf_template.h`, `Kconfig`, `docs/src/integration/external_display_controllers/gen_mipi.mdx`, `docs/src/main-modules/display/setup.mdx` |
| cmsis-dsp, cmsis-nn, tflite-micro | as in `corpus/suites.toml` | searched for DMA: whole trees |

Absent from the trees: PX4's NuttX (`platforms/nuttx/NuttX/nuttx` is empty), so the STM32H7 DMA, serial, and SPI
drivers are read from the `nuttx` suite at its own pin, which is not the revision PX4 pins; where PX4 calls them the
entries say so. ArduPilot's ChibiOS (`modules/ChibiOS` is empty): its DMA stream driver, SPI and I2C drivers, SDMMC
driver, and ADC driver are known only from ArduPilot's calls into them (`dmaStream*`, `spiStartExchangeI`,
`i2cMasterTransmitTimeout`, `sdcStart`, `adcStartConversion`). Zephyr's drivers under ZMK and MCUboot belong to the
RTOS group.

## Patterns

### L1 Motor frames: a timer update requests a DMA burst into the compare registers through the burst register
- **Where:** px4 `platforms/nuttx/src/px4/stm/stm32_common/dshot/dshot.c:53-79` (17 slots per channel, word widths,
  buffer sizes), `:111-114` (static buffer, cache-line aligned), `:388-447` (per frame: timer to burst mode, cache
  clean, stream set-up to the timer's burst register, update request on), `:450-478` (all timers in a loop),
  `:917-966` (16 compare values per motor, interleaved by channel); `io_pins/io_timer.c:522-530` (update request
  bit), `:596-650` (period, prescaler, burst base at the lowest CCR, burst length 1-4); `include/px4_arch/dshot.h:43-110`
  (12-40 timer ticks per bit); `src/drivers/dshot/DShot.h:54-64`, `DShot.cpp:1060-1102` (DShot150, 300, 600 per
  timer); `src/drivers/pwm_out/module.yaml:14-34` (the timer's protocol parameter, default PWM 400 Hz);
  `boards/px4/fmu-v6x/src/timer_config.cpp:60-76` (TIM5 with four motor channels and TIM4 with two have an update
  DMA). ardupilot `libraries/AP_HAL_ChibiOS/RCOutput.h:30-37` (word width, half-word on F1 with bidirectional
  DShot, byte on the IO co-processor), `:325-335` (1 lead-in, 16 data, and 2 trailing slots), `RCOutput.cpp:524-570`
  (frame rate as a multiple of the loop rate), `:228-300` (output thread, one extra frame 1 period after each push),
  `:962-1060` (timer at bit rate times ticks per bit, update request), `:1146-1170` (DShot150-1200),
  `:1632-1660` (buffer fill), `:1654-1752` (lock, clear, fill, send), `:1804-1860` (stream to the burst register,
  burst length 4), `:1862-1909` (complete interrupt, a 50 us guard before unlock), `:2516-2526` (bit rates);
  `libraries/SRV_Channel/SRV_Channels.cpp:200-205` (`SERVO_DSHOT_RATE` default 0);
  `libraries/AP_Motors/AP_MotorsMulticopter.cpp:98` (motor protocol default normal PWM).
- **What firmware and the DMA do:** before each frame the CPU writes one compare value per bit and channel into a
  buffer laid out bit-major (all channels' bit 0, then all channels' bit 1), cleans it from the cache, programs the
  stream (peripheral address = the timer's burst register, memory address, count, mode), and sets the timer's
  update-request bit. Each timer update then requests the DMA, which writes as many words as the burst length into
  CCR1 onwards through the burst register: one bit of every channel per update. PX4 also rewrites the timer's period,
  prescaler, and burst base per frame. The last slot (PX4) or the two trailing slots (ArduPilot) hold zero so the
  pins end low.
- **Endpoints:** plain memory to a timer's DMAR; the timer forwards each beat to CCR1-CCR4 in turn (a register
  range reached through one address).
- **Pacing:** timer update, at the DShot bit rate.
- **Rates [S]:** speeds: PX4 DShot150, 300, 600, no DShot by default; ArduPilot DShot150, 300, 600, 1200, no DShot
  by default. Beats per update: PX4 the timer's channel count including gaps (1-4; 4 on fmu-v6x's TIM5, 2 on TIM4);
  ArduPilot always 4. Updates per frame: PX4 17, ArduPilot 19. Frames per second: PX4 one per mixer update at
  `IMU_GYRO_RATEMAX` 400 Hz (`imu_gyro_parameters.yaml:90-108`); ArduPilot with `SERVO_DSHOT_RATE` 0 one per push
  at the 400 Hz loop plus one from a 1 ms one-shot timer, 800 per second, up to 4 096 per second with the rate
  multiple raised (`RCOutput.cpp:564-569` caps the product at the larger of 4 096 and the loop rate).
- **Burst and average [S]:** at DShot600, 4 channels: 600 000 updates/s x 4 = 2 400 000 beats/s while a frame is
  sent, for 17/600 000 = 28.3 us (PX4) or 19/600 000 = 31.7 us (ArduPilot); at DShot150 600 000 beats/s for 113 us.
  Averaged: PX4 400 x 17 x 4 = 27 200 beats/s per 4-channel timer (fmu-v6x both timers 40 800); ArduPilot
  800 x 19 x 4 = 60 800 beats/s per group, 4 096 x 76 = 311 000 beats/s at the highest rate multiple.
- **Transfers per second, units, bytes [S]:** PX4 400 per timer, 68 units of 4 bytes (272 B), 108 800 B/s;
  ArduPilot 800 per group, 76 units of 4 bytes (304 B), 243 200 B/s.
- **Core accesses while it runs:** none; the next frame's buffer is written only after the guard (ArduPilot waits
  for the unlock; PX4 starts the next frame one mixer period later).
- **Start and finish [E]:** PX4 per timer: 4 timer writes for period, prescaler, update, burst base, 6-8 for the
  channel enable, about 11 stream accesses in `stm32_dmasetup` (NuttX `stm32_dma.c:1246-1430`: SCR read, flag clear,
  PAR, M0AR, NDTR, SCR and FCR read-modify-writes), 2 for the start, 2 read-modify-writes of DIER, 9 cache-line
  cleans, 64 buffer stores; finish one complete interrupt (status read and clear, `stm32_dma.c:1151-1245`);
  300-600 instructions. ArduPilot per group: a request-source write, 6 stream writes, a DCR write, 10 cache-line
  cleans, a 304-byte clear and 76 stores; finish two interrupts (stream complete, then the guard timer);
  300-700 instructions.
- **Completion observed by:** the transfer-complete interrupt (ArduPilot unlocks the stream 50 us later from a
  timer); PX4's non-bidirectional frame needs no completion: the next frame is a mixer period later.
- **Mode:** single, re-armed per frame. **Widths:** word to word, so a 16-bit timer's CCR gets the low half.
- **Buffers lie:** PX4 static, cache-line aligned, in AXI SRAM (`.bss`, `script.ld:110-121`); ArduPilot heap from
  the DMA-safe allocator. No bounce copy.
- **Channels at once:** one stream per timer: PX4 two on fmu-v6x; ArduPilot one per 4-channel group.
- **Polled form:** no.
- **Notes:** the human's VESC rule: both projects show the timer-paced burst at 2.4 M beats/s (DShot600) within a
  frame, above 375 k; averaged over a second neither reaches 375 k at its defaults (27 200 and 60 800 beats/s per
  timer); ArduPilot at its highest rate multiple averages about 311 000 beats/s per group, comparable.

### L2 Bidirectional DShot: the same timer captures the reply's edges, DMA from a capture register into memory
- **Where:** px4 `dshot/dshot.c:65-66, 76` (half-word widths, 32 slots), `:116-118` (static capture buffer),
  `:246-259, 398-414` (stream freed and allocated again per frame), `:310-312` (wait 30 us + frame + 20 us),
  `:520-608` (burst complete: stream freed, buffer cleared and cleaned, one channel to capture, stream allocated to
  that channel's capture request, set up from its CCR, timed callback), `:610-655` (stop, invalidate, decode,
  channels back to output), `:789-860` (edge intervals to bits); `io_timer.c:532-580, 652-690` (capture request and
  mode). ardupilot `RCOutput_bdshot.cpp:78-200` (a capture stream per channel, or the update stream reused),
  `:322-385` (capture through the burst register, burst length 1, 22 words, timer at 16 ticks per reply bit),
  `:500-560` (timer callback: stream off, captured count from NDTR, invalidate, copy, rotate channel),
  `:636-670` (the update-complete interrupt starts the capture); `RCOutput.h:329-335`.
- **What firmware and the DMA do:** when the frame's burst completes, the interrupt handler turns one channel of the
  timer into an input capture on both edges, points a stream at that channel's capture register (PX4 directly, ArduPilot
  through the burst register), and starts it with the capture-request bit; each edge of the ESC's reply makes the
  DMA store the captured counter value. After a fixed time a software timer stops the stream; the CPU turns the
  timestamps into intervals and bits and decodes the eRPM. One channel per timer is captured per frame, round robin.
- **Endpoints:** a timer's CCRx (or DMAR forwarding to it) to plain memory. **Pacing:** timer capture events (edges).
- **Rates [S]:** one transfer per timer per frame: PX4 400/s, ArduPilot 800/s. Units at most 32 half-words (PX4) or
  22 words (ArduPilot), one per edge: the 21-bit reply at 5/4 of the bit rate (750 kbit/s at DShot600) gives at most
  one edge per 1.33 us while it lasts. Averaged at most 12 800 (PX4) and 17 600 (ArduPilot) beats/s per timer;
  25 600 and 70 400 B/s.
- **Core accesses while it runs:** none; the buffer is cleared before (PX4) and read after the stop.
- **Start and finish [E]:** PX4 frees and allocates the stream twice per frame (DMAMUX request change), 8-10 timer
  accesses for capture mode, 11 stream accesses, a 128-byte clear and clean; finish: stream stop, 6-8 timer
  accesses per channel back to output, invalidate; 600-1 200 instructions per frame with decoding. ArduPilot 9 timer
  writes, 6 stream writes, a DCR write; finish: NDTR read, 88-byte copy; 500-1 000 instructions.
- **Completion observed by:** a timer callback at a fixed delay (PX4 76.7 us after the start at DShot600, ArduPilot
  the send time + 40 us); ArduPilot reads the remaining count, PX4 reads up to the first zero slot.
- **Mode:** single. **Widths:** PX4 half-word; ArduPilot word. **Buffers lie:** PX4 static, cache-line aligned;
  ArduPilot the frame's DMA-safe buffer, copied out.
- **Channels at once:** the burst stream and the capture stream per timer, never at the same time.
- **Polled form:** no. **Notes:** a pattern where a transfer starts from the previous transfer's complete interrupt.

### L3 Serial LEDs: one pulse width per LED bit written by DMA into a compare register, or as SPI bytes
- **Where:** px4 `stm32_common/srgbled_dma/srgbled_dma.cpp:318-331` (half-word widths, 1.2 us bit, 24 bits per
  LED), `:339-342` (complete callback stops the timer), `:352` (static bit array plus one zero), `:354-407` (wait,
  fill, set-up, start), `:411-473` (compare-event request, burst length 1 at the channel's CCR);
  `src/drivers/lights/neopixel/neopixel.cpp:200-251`, `src/lib/led/led.h:81-97` (25 ms or 100 ms period);
  boards with `BOARD_HAS_N_S_RGB_LED` 1 (for example `boards/ark/cannode/src/board_config.h`), not fmu-v6x.
  ardupilot `RCOutput.cpp:1100-1145` (NeoPixel 800 kbit/s, 24 bits per LED, 9 padding bits, 4 words per update),
  `:200-218, 1762-1793` (LED thread, send through L1's path). zmk `app/boards/arm/glove80/glove80_lh.dts:64-74`
  (`worldsemi,ws2812-spi`, 4 MHz, 40 LEDs, one SPI byte per LED bit), `app/src/rgb_underglow.c:225` (50 ms effect tick).
- **What firmware and the DMA do:** the CPU turns each colour bit into a pulse width (PX4, ArduPilot) or an SPI
  byte (ZMK) and starts one transfer for the whole strip; PX4's timer requests DMA at each compare event, so the next
  width is in CCRx before the next period; the complete interrupt stops the timer.
- **Endpoints:** memory to a timer's DMAR forwarding to one CCR (PX4), to CCR1-4 (ArduPilot), or to an SPI data
  register (ZMK, in Zephyr's driver). **Pacing:** timer compare event, timer update, or SPI transmit.
- **Rates:** PX4 [S] 833 000 beats/s while sent; 25 half-words per frame for one LED, at most 40 frames/s: 2 000 B/s.
  ArduPilot [S] 800 000 updates/s x 4 beats; frames/s needs [M] (AP_Notify's rate not read). ZMK [S] 20 updates/s
  of 960 bytes while an effect runs: 19 200 B/s.
- **Core accesses while it runs:** none. **Start and finish [E]:** PX4 1 CCR write, EGR, CR1, about 13 stream
  accesses, 25 stores; finish one interrupt and a CR1 write.
- **Completion observed by:** PX4: the next write polls the timer's enable bit with a 1 us sleep per pass
  (`srgbled_dma.cpp:360-362`), the bit the complete callback clears; ArduPilot as L1.
- **Mode:** single. **Widths:** half-word (PX4), word (ArduPilot), byte (ZMK). **Buffers lie:** PX4 static,
  half-word aligned; ArduPilot DMA-safe heap. **Channels at once:** one. **Polled form:** PX4's enable-bit poll.

### L4 Sensor FIFO read: one SPI exchange by a transmit and a receive stream, the caller blocked until both end
- **Where:** px4 `src/drivers/imu/invensense/icm42688p/ICM42688P.cpp:533-545` (one transfer of 20 samples of
  20 bytes plus 4), `ICM42688P.hpp:80-91, 178-179`; `boards/px4/fmu-v6x/nuttx-config/include/board_dma_map.h`
  (SPI1, SPI2, SPI3 on DMA1/DMA2, SPI6 on BDMA), `nsh/defconfig:259-270` (SPI DMA buffers 1 024-4 096 bytes); nuttx
  `arch/arm/src/stm32h7/stm32_spi.c:118-125` (byte and half-word stream modes), `:140-172, 393-394` (static per-bus
  DMA buffers, cache-line sized), `:2049-2262` (exchange: copy in, clean, set up both streams, start, wait on both,
  disable, invalidate, copy out). ardupilot `libraries/AP_InertialSensor/AP_InertialSensor_Invensense.cpp:73-74,
  719-776` (count read of 2 bytes, then up to 8 samples of 14 bytes; 4 per read at 2 kHz), `AP_HAL_ChibiOS/SPIDevice.cpp:173-220,
  289-333` (bounce set-up, start, thread suspended until done, bounce finish), `hwdef/common/bouncebuffer.c:45-153`,
  `hwdef/common/malloc.c:618-640` (on H7 every non-filesystem transfer bounces). micropython
  `ports/stm32/spi.c:586-602, 604-680` (DMA when more than one byte and interrupts on; channel initialised per
  transfer; wait); `ports/rp2/machine_spi.c:264-310` (two channels from 32 bytes on, busy poll); `ports/nrf/modules/machine/spi.c:45-96`
  (SPIM, EasyDMA).
- **What firmware and the DMA do:** per exchange the CPU copies the command bytes into a DMA-capable buffer (NuttX,
  ArduPilot), cleans it, programs a receive stream (SPI data register to buffer) and a transmit stream (buffer to
  data register), enables the SPI's DMA requests, and blocks; the SPI paces both streams byte by byte. The complete
  interrupt wakes the caller, which invalidates the receive buffer and copies it out.
- **Endpoints:** memory to the SPI data register and the data register to memory.
- **Pacing:** SPI transmit and receive. **Rates [S]:** PX4 400 exchanges/s of 404 bytes on 2 streams: 323 200 B/s
  (one IMU; fmu-v6x has three, the other two not read). ArduPilot 2 000 callbacks/s x 2 exchanges (3 and 57 bytes):
  4 000 exchanges/s, 240 000 B/s on 2 streams. MicroPython per call (a script's rate, needs [M]).
- **Core accesses while it runs:** none to the buffers; the copies happen before the start and after the end.
- **Start and finish [E]:** NuttX: 2 x 13 stream accesses, 6-8 SPI accesses, 2 interrupts of 2 accesses, 4 SPI
  accesses after; 404-byte copies in and out; 700-1 400 instructions. ArduPilot: a stream lock (L9), ChibiOS's SPI
  start (not read, about 15-25 accesses), copies of 60 bytes; 400-900 instructions. MicroPython: `HAL_DMA_Init` per
  channel per transfer (20-40 accesses), NVIC set-up, deinit after.
- **Completion observed by:** the complete interrupt waking a thread (NuttX semaphore, ChibiOS thread resume);
  MicroPython's STM32 port loops on `WFI` and a check of the HAL handle's state word in RAM, which the interrupt's
  callback sets; rp2 polls the channel's busy bit.
- **Mode:** single. **Widths:** byte, or half-word for 16-bit frames. **Buffers lie:** NuttX static per-bus buffers
  (bounce); ArduPilot a DMA-safe bounce buffer; the IMU drivers' own buffers on the stack (PX4) or heap (ArduPilot);
  MicroPython the caller's heap object, DMA handle on the stack. **Channels at once:** 2 per bus, 4 buses on fmu-v6x.
- **Polled form:** rp2's busy poll; MicroPython falls back to polled SPI with interrupts off (`spi.c:617, 643`).

### L5 UART receive into a small ring the DMA wraps, read behind it through the remaining count
- **Where:** px4 `boards/px4/fmu-v6x/nuttx-config/nsh/defconfig:298-324` (RX and TX DMA on UART5, UART7, USART3;
  no ring size set), `src/init.cpp:260` (a 1 ms callout polls every RX ring); nuttx `stm32_serial.c:208-238` (ring of
  one cache line, 32 bytes, when unset; circular, byte widths), `:1652-1661` (write position = size - NDTR),
  `:2240-2276` (set-up, half and complete interrupts), `:2530-2540` (line-idle interrupt), `:3150-3227` (read one byte
  behind the DMA, invalidating the cache by range), `:3600-3615`, `:3950-4030` (the poll). ardupilot
  `UARTDriver.h:25-26` (64-byte bounce buffers), `UARTDriver.cpp:319-333` (two, DMA-safe heap), `:549-563` (arm one),
  `:576-600` (line idle: the handler clears the stream's enable, ending the transfer), `:606-640` (complete: count
  from NDTR, re-arm on the other buffer first, copy into the ring), `:1135-1165` (the UART thread's 1 ms check).
- **What firmware and the DMA do:** NuttX: one circular transfer runs from start-up; the reader takes the DMA's
  write position from the remaining count and reads the new bytes behind it, from the half and complete
  interrupts, the idle interrupt, and the 1 kHz poll. ArduPilot: a ping-pong of two 64-byte transfers, each ended by
  a full buffer or by the idle interrupt, re-armed at once on the other buffer, its bytes copied into the read ring.
- **Endpoints:** a USART RDR to plain memory. **Pacing:** UART receive.
- **Rates [S]/[E]:** PX4 telemetry at 57 600 baud: at most 5 760 B/s, one transfer ever (circular), 360 half-ring
  interrupts/s at full line rate, 1 000 NDTR reads/s; a GCS sends about 100 B/s [E]. ArduPilot one transfer per burst
  or per 64 bytes: GPS at 230 400 baud, 5 Hz messages, about 3 000 B/s and 10-20 transfers/s [E].
- **Core accesses while it runs:** NuttX reads every byte once behind the DMA, inside the running transfer
  (5 760 reads/s at most, 1 per unit); ArduPilot none (it copies a finished buffer).
- **Start and finish [E]:** NuttX none per transfer after start-up; per poll an NDTR read and 30-80 instructions.
  ArduPilot per transfer about 6 stream accesses to re-arm, an NDTR read, a 64-byte copy; 150-300 instructions.
- **Completion observed by:** NuttX the remaining count, read from half/complete/idle interrupts and the 1 kHz poll;
  ArduPilot the complete interrupt, with an enable-bit check and NDTR read as the polled fallback.
- **Mode:** circular (NuttX), single ping-pong (ArduPilot). **Widths:** byte. **Buffers lie:** NuttX static, cache-line
  aligned; ArduPilot DMA-safe heap. **Channels at once:** one per UART with RX DMA (3 on fmu-v6x).
- **Polled form:** yes: NuttX's `stm32_serial_dma_poll` reads the count on a timer.

### L6 UART transmit straight from the ring (NuttX) or from a 64-byte bounce buffer (ArduPilot)
- **Where:** nuttx `stm32_serial.c:3339-3465` (transfer from the TX ring, split in two at the wrap, cache clean,
  the next part started from the complete callback). ardupilot `UARTDriver.cpp:858-960` (copy up to 64 bytes, start,
  wait for the complete event with a time-out from the baud rate, NDTR read on time-out), `:96, 341, 876-901` (TX DMA
  given up after repeated contention at 115 200 baud or less).
- **What firmware and the DMA do:** the writer fills the TX ring; when the stream is idle the driver starts a
  transfer over the filled span (NuttX, two transfers when it wraps) or over a 64-byte copy (ArduPilot).
- **Endpoints:** memory to a USART TDR. **Pacing:** UART transmit.
- **Rates [S]/[E]:** telemetry at 57 600 baud saturated: 5 760 B/s; NuttX one or two transfers per write burst
  (50-100/s [E]); ArduPilot 90 transfers of 64 bytes per second.
- **Core accesses while it runs:** NuttX's writer appends to the ring outside the span being sent (writes ahead of
  the channel, never inside the transfer's range); ArduPilot none.
- **Start and finish [E]:** about 13 stream accesses, a CR3 write, one interrupt; 150-300 instructions.
- **Completion observed by:** the complete interrupt. **Mode:** single. **Widths:** byte. **Buffers lie:** NuttX the
  static TX ring, cache-line padded; ArduPilot DMA-safe heap. **Polled form:** ArduPilot's NDTR read after a time-out.

### L7 Request and reply on one serial link: transmit then receive into the same packet, the reply ended by line idle
- **Where:** px4 `platforms/nuttx/src/px4/stm/stm32h7/px4io_serial/px4io_serial.cpp:101` (static packet buffer,
  cache-line padded), `:278-361` (receive stream armed first, circular as a work-around, then transmit; wait up to
  10 ms on a semaphore at 1.5 Mbit/s), `:433-520` (idle interrupt: invalidate, check, wake);
  `src/modules/px4iofirmware/protocol.h:218-228` (68-byte packet); `src/drivers/px4io/px4io.cpp:93, 531-641`
  (outputs at up to 400 Hz, status every 20 ms).
- **What firmware and the DMA do:** the CPU writes a request into the packet, arms a receive stream over the whole
  packet, then a transmit stream over the request's length; the IO co-processor's reply overwrites the same
  packet; the line-idle interrupt ends the exchange and the CPU checks the CRC.
- **Endpoints:** memory to TDR and RDR to the same memory. **Pacing:** UART at 1.5 Mbit/s.
- **Rates [E]:** 400 output writes/s plus 50 polls/s of 3-4 reads: about 600 exchanges/s, 20-68 bytes each way:
  about 30 000 B/s.
- **Core accesses while it runs:** none (the caller sleeps). **Start and finish [E]:** 2 x 13 stream accesses,
  4-6 USART accesses; finish 3-5 USART accesses in the interrupt; 300-600 instructions.
- **Completion observed by:** the UART's idle interrupt, not the DMA's. **Mode:** circular (receive), single
  (transmit). **Widths:** byte. **Buffers lie:** static. **Channels at once:** 2. **Polled form:** no.

### L8 ADC scanning continuously into a circular DMA buffer
- **Where:** ardupilot `libraries/AP_HAL_ChibiOS/AnalogIn.cpp:366-416` (callback: invalidate, sum each slot),
  `:545-600` (circular, 384.5-cycle samples on H7), `AnalogIn.h:40` (8 scans per buffer).
- **What firmware and the DMA do:** the ADC converts its channel list again and again; the DMA writes each result to
  the next slot and wraps; ChibiOS's circular mode calls back at half and full, and the callback adds the slots
  into per-channel sums.
- **Endpoints:** ADC DR to plain memory. **Pacing:** ADC end of conversion.
- **Rates [E]:** the connections study's F4 figure (21 MHz ADC clock, 492 cycles per conversion, 23 us): 43 500
  conversions/s of 2 bytes: 87 000 B/s per ADC, 900-1 800 callbacks/s with 6 channels; the H7 clock needs [M].
- **Core accesses while it runs:** the callback reads each finished half while the DMA fills the other: 1 read per
  unit, behind the channel. **Start and finish:** none after start; 2-4 stream accesses per callback (ChibiOS).
- **Completion observed by:** half and complete interrupts. **Mode:** circular. **Widths:** half-word. **Buffers
  lie:** DMA-safe heap. **Polled form:** no.

### L9 One stream shared between drivers, locked and reprogrammed per transfer
- **Where:** ardupilot `shared_dma.cpp:121-238` (lock: deallocate the other owner's stream, allocate ours, count
  contention), `shared_dma.h:21-59`, `hwdef/scripts/dma_resolver.py:9, 59-70` (I2C, UART TX, SPI, timer update and
  capture requests may share), `RCOutput.cpp:329-364, 1654-1672` (DShot locks the group's stream per frame, the
  output thread unlocks), `I2CDevice.cpp:101-107, 367-423`, `UARTDriver.cpp:876-901`. px4 `dshot.c:398-414, 535-566`
  (bidirectional DShot frees and allocates its stream twice per frame).
- **What firmware and the DMA do:** before each transfer a driver takes the stream's lock; if another driver owned
  it, that driver's release function runs and this driver's allocation function programs the stream's request
  (DMAMUX) and interrupt; after the transfer the lock is released, the stream left configured.
- **Endpoints, pacing, rates:** those of the transfers it guards (L1, L2, L4, L6); no transfer of its own.
- **Start and finish [E]:** uncontended 20-60 instructions; contended a stream free and allocate, 10-20 register
  accesses (request source, flags, interrupt enable).
- **Notes:** a firmware-visible cost per transfer that depends on which driver ran last.

### L10 SD blocks by the SDMMC's DMA, through a bounce buffer when the caller's buffer does not qualify
- **Where:** ardupilot `sdcard.cpp:67-108` (bounce buffer of 4-32 KB in AXI SRAM), `malloc.c:618-640` (filesystem
  buffers need 32-byte alignment and AXI SRAM), `hwdef/common/stm32h7_mcuconf.h:533`; micropython
  `ports/stm32/sdcard.c:557-610, 665-712` (channel initialised per call, cache protected, HAL block read and write
  with DMA, channel deinitialised); px4 `boards/px4/fmu-v6x/nuttx-config/nsh/defconfig:99` (FAT buffers from the DMA
  pool), `platforms/nuttx/src/px4/common/board_dma_alloc.c:57-135`, `boards/px4/fmu-v6x/src/board_config.h:424`
  (5 120-byte pool, 64-byte alignment).
- **What firmware and the DMA do:** a block read or write runs as one transfer between the SDMMC's FIFO and memory;
  where the file system's buffer is unaligned or in a region the SDMMC cannot reach, the driver copies through the
  bounce buffer before (write) or after (read).
- **Endpoints:** the SDMMC FIFO and memory. **Pacing:** SDMMC.
- **Rates:** the flight logger's rate needs [M]; 512 bytes per block [S].
- **Core accesses while it runs:** none. **Completion observed by:** the driver's completion (ChibiOS, not read;
  MicroPython the HAL state). **Mode:** single. **Buffers lie:** AXI SRAM bounce (ArduPilot), the DMA pool (PX4).

### L11 A waveform from a circular buffer into the DAC, paced by a timer; on the U5 by one self-linked list node
- **Where:** micropython `ports/stm32/dac.c:55-65` (example: 100-byte sine at 400 Hz), `:170-205` (byte to word
  widths on U5, stream set-up, DAC enable), `:432-500` (`write_timed`, normal or circular); `dma.c:1758-1855` (U5 and
  H5: one list node, static and 32-byte aligned, pointing to itself for circular, no interrupts), `:1709-1771, 1861-1960`
  (other families: the stream's circular bit).
- **What firmware and the DMA do:** the CPU starts one transfer over the user's buffer into the DAC's holding
  register; a timer's trigger paces each sample; in circular mode the U5's channel reloads from the list node, which
  names itself, so the buffer repeats with no CPU.
- **Endpoints:** plain memory to DAC DHR8R/DHR12R. **Pacing:** timer trigger output (TIM6 or a user's timer).
- **Rates [S]:** the example: 40 000 beats/s, 1 byte each, 400 laps/s of 100 units: 40 000 B/s.
- **Core accesses while it runs:** none by the port; the script may rewrite the buffer (needs [M]).
- **Start and finish [E]:** U5: 1 CCR, 3 channel writes, CLBAR, CLLR, 5 node writes in RAM, CCR enable; no finish.
- **Completion observed by:** none (normal mode's end is not reported). **Mode:** circular through a list node in
  RAM written once before the start. **Widths:** byte or half-word to word (padding). **Polled form:** not needed.

### L12 Audio double buffer: half the buffer refilled while the DMA sends the other half
- **Where:** micropython `ports/stm32/machine_i2s.c:41-60` (256-byte buffer, 128-byte halves, cache-line
  aligned), `:194-260` (empty or fill one half from the ring, duplicate mono, reorder 32-bit samples), `:405-440`
  (half and complete callbacks), `:553-555`; `dma.c:140-152` (I2S: half-word widths, circular);
  `ports/rp2/machine_i2s.c:51-53, 395-490` (two channels chained to each other, one per half, to the PIO FIFO; the
  interrupt refills the finished half and resets its read address); `ports/mimxrt/machine_i2s.c:32-60` (eDMA
  ping-pong); `docs/library/machine.I2S.rst:36` (44 100 Hz example).
- **What firmware and the DMA do:** one circular transfer (STM32) or two chained channels (rp2) send the buffer
  forever; at each half the interrupt copies the next 128 bytes from the application ring into the half just sent
  (or out of the half just received).
- **Endpoints:** memory to the SPI/I2S data register (STM32), a PIO TX FIFO (rp2). **Pacing:** I2S (SPI-I2S or PIO).
- **Rates [S]:** 44 100 Hz, 16-bit stereo: 176 400 B/s, 1 378 half-buffer interrupts/s, 88 200 beats/s of 2 bytes.
- **Core accesses while it runs:** 128 writes of the half not being sent per interrupt (1 per byte, ahead of the
  channel). **Start and finish:** none per half beyond the interrupt's flag clear (STM32) or 2 channel writes (rp2).
- **Completion observed by:** half and complete interrupts. **Mode:** circular, or two chained single transfers.
- **Widths:** half-word (16-bit) or word; 32-bit samples reordered by the CPU. **Polled form:** no.

### L13 Channel initialised per transfer, its controller's clock gated off after idle
- **Where:** micropython `ports/stm32/dma.c:44-48` (8 ticks of 8 ms), `:1460-1517` (clock on at use, idle count
  started at release), `:1522-1640` (`dma_init` with `HAL_DMA_Init` and NVIC set-up, `dma_deinit`), `:1655-1705`
  (systick handler turns a controller's clock off after 64 ms with no channel in use).
- **What firmware and the DMA do:** every SPI, I2C, or SD transfer initialises its channel from scratch and releases
  it; 64 ms after the last release the controller's clock is switched off, and the next use switches it on again.
- **Rates:** those of L4 and L10. No transfer of its own. **Notes:** an RCC write between transfers; the channel
  registers' contents after a clock gate are not relied on.

### LB1 DMA2D fills: register to memory for opaque, memory to memory with blending for translucent
- **Where:** lvgl `src/draw/dma2d/lv_draw_dma2d.c:352-366` (fills taken: no radius, no gradient, RGB565, RGB888,
  XRGB8888, ARGB8888 layers), `:193-276` (14 register writes, DSB, start), `:405-475` (dispatch; without an OS the
  CPU spins on the start bit, `:467`), `:482-506` (with an OS and the interrupt, a semaphore), `:279-336` (cache clean
  and invalidate per line on M7/M55), `lv_draw_dma2d_fill.c:37-84`, `lv_draw_dma2d_private.h:28-38`;
  `src/draw/dma2d/Kconfig:1-22` and `lv_conf_template.h:538-547` (off by default, interrupt off by default).
- **What firmware and the DMA do:** an opaque fill writes one colour over a rectangle of the draw buffer (register to
  memory). A translucent fill reads the rectangle, blends a fixed colour with the given opacity, and writes it back
  to the same place (foreground a fixed A8 colour, background and output the same address).
- **Endpoints:** plain memory (the draw buffer) on both sides; registers only for set-up. **Pacing:** memory to memory.
- **Rates [E]:** see the LVGL steady state: per animated frame 3 fills of 19 584 px total at 30.3 frames/s: 91
  transfers/s, units of 2 bytes (RGB565), 1 187 000 B/s written.
- **Core accesses while it runs:** none; the CPU waits. **Start and finish [S]:** 14 writes and a DSB; finish a
  start-bit poll (the fact base's 1 200 polls per fill, `firmware.md`:50) and a cache invalidate on M7.
- **Completion observed by:** a poll of DMA2D CR.START; with an OS the TC interrupt. **Mode:** single, 2D.
- **Widths:** output pixel size; fills convert the colour to the output format in registers. **Buffers lie:** the
  draw buffer (the display's partial buffer). **Polled form:** yes, the default.

### LB2 DMA2D image blends and pixel-format conversions
- **Where:** lvgl `lv_draw_dma2d.c:367-393` (images taken: no transform, no recolour, normal blend, variable source,
  ARGB8888, XRGB8888, RGB888, RGB565, ARGB1555), `lv_draw_dma2d_img.c:60-135` (blend with the destination as
  background, or a plain conversion when the image is opaque).
- **What firmware and the DMA do:** the DMA2D reads the image (foreground) and the draw buffer (background), blends
  with the image's alpha times the opacity, converts to the output format, and writes the draw buffer; an opaque
  image at full opacity is only converted and copied.
- **Endpoints:** memory to memory (two inputs, one output, output = background). **Pacing:** memory to memory.
- **Rates [E]:** one 64 x 64 ARGB8888 icon per animated frame: 30.3 transfers/s of 4 096 px, 2-byte output:
  248 000 B/s written (reads 4 + 2 bytes per pixel).
- **Start and finish:** as LB1 (6 000 polls per blend, `firmware.md`:50). **Widths:** 4- or 3-byte input to 2-byte
  output (conversion). **Completion observed by:** as LB1. **Polled form:** yes.

### LB3 Display flush: the partial buffer copied into the frame buffer by DMA2D or sent by SPI DMA, while the CPU draws the other buffer
- **Where:** lvgl `src/drivers/display/st_ltdc/lv_st_ltdc.c:144-226` (partial: clean the whole cache, wait for the
  start bit, 7 register writes, start with the complete interrupt; direct double-buffered: new layer address,
  reload at vertical blanking), `:77-85` (without an OS the wait spins on a RAM flag), `:228-234, 254-284` (wait,
  reload and complete handlers set the flag); `src/drivers/display/mipi/lv_lcd_generic_mipi.c:169-174, 277-291`
  (column and page commands, then the pixels to the user's send callback);
  `docs/src/integration/external_display_controllers/gen_mipi.mdx:89-96, 125-127, 202-214` (send by DMA and call
  `lv_display_flush_ready` from the complete interrupt; 240 x 320, 60-line buffer); `src/core/lv_refr.c:1401-1440`
  (flush, swap buffers), `:1486-1502` (wait: the flush-wait callback or a spin on the display's flushing word);
  `src/display/lv_display.c:125` (refresh timer at `LV_DEF_REFR_PERIOD`), `:750-754` (flush ready clears the word);
  `lv_conf_template.h:153` (33 ms); `docs/src/main-modules/display/setup.mdx:80` (a tenth of the screen per buffer).
- **What firmware and the DMA do:** for each rendered area the core starts one transfer of the partial buffer: a
  DMA2D copy with format conversion into the LTDC's frame buffer, or an SPI transfer to the panel's memory (in the
  user's callback). With two buffers the core renders the next area into the other buffer while the transfer runs,
  then waits for the flushing word before handing it over.
- **Endpoints:** memory to memory (LTDC frame buffer), or memory to an SPI data register. **Pacing:** memory to
  memory (DMA2D) or SPI transmit.
- **Rates [S]/[E]:** 240 x 320 SPI, 28 800-byte buffer: a full redraw is 6 transfers (5 of 60 lines, one of 20),
  153 600 bytes per frame, at 30.3 frames/s 182 transfers/s and 4 654 000 B/s; an animated tenth of the screen
  30.3 transfers/s of 15 360 bytes, 465 000 B/s [E]. 480 x 272 LTDC, 26 112-byte buffer: an animated tenth 30.3 DMA2D
  copies/s of 13 056 px, 791 000 B/s [E]; a full redraw 10 copies per frame, 7 912 000 B/s.
- **Core accesses while it runs:** none to the buffer in flight; writes to the other buffer (double buffering), and
  repeated reads of one RAM word (the flushing flag) while waiting.
- **Start and finish [S]/[E]:** DMA2D 7 writes, a start-bit poll, a whole-cache clean on M7; finish one interrupt
  (IFCR write, flag store). SPI: two command transfers (column, page) and the user's stream set-up.
- **Completion observed by:** the complete interrupt setting a RAM flag (or a semaphore); the core polls the flag.
- **Mode:** single. **Widths:** DMA2D converts the render format to the layer's. **Buffers lie:** user-provided
  render buffers (static or heap); the frame buffer in external or internal RAM. **Polled form:** the RAM-flag spin.
- **Not with LB1 and LB2:** LVGL refuses a build with both the DMA2D draw unit and the DMA2D flush
  (`lv_st_ltdc.c:18-21`, `src/drivers/display/st_ltdc/Kconfig:9-15`): with the flush the core draws, and with the draw
  unit the core copies the flush.
- **Notes:** in direct mode no copy runs; the LTDC, a display-paced bus master firmware programs once, reads the
  frame buffer continuously (480 x 272 x 2 bytes at a 60 Hz panel: about 15.7 MB/s) and applies a new address at the
  next vertical blanking. It is left out of the shares: no transfer firmware starts.

## Each program's steady state

Shares are bytes per second (transfers per second x units per transfer x bytes per unit) over the program's sum.

| Program | Steady state | DMA bytes per second | Shares |
|---|---|---|---|
| PX4 | fmu-v6x flight: DShot600 on TIM5's 4 channels, ICM42688P at 400 Hz, telemetry at 57 600 baud, PX4IO link | L4 323 200, L1 108 800, L7 30 000 [E], L6 5 760, L5 100 [E]; sum 467 860 | L4 0.691, L1 0.233, L7 0.064, L6 0.012, L5 0.000 |
| ArduPilot | H7 copter: 400 Hz loop, DShot600 on one 4-channel group (`SERVO_DSHOT_RATE` 0), IMU at 2 kHz, telemetry, GPS | L1 243 200, L4 240 000, L8 87 000 [E], L6 5 760, L5 3 000 [E]; sum 578 960 | L1 0.420, L4 0.415, L8 0.150, L6 0.010, L5 0.005 |
| MicroPython | the REPL at rest | none: `uart.c` and `adc.c` use no DMA (`adc.c:712`), nothing else runs | none; a script with the DAC example: L11 1.0 (40 000 B/s) |
| ZMK | typing at 5 keystrokes per second | none: ZMK's own code starts no transfer (the matrix scan is GPIO) | none; Glove80 with an underglow effect: L3 1.0 (19 200 B/s, Zephyr's SPI) |
| MCUboot | a normal boot | none: the only match is an mbedTLS option name; flash access is in Zephyr's drivers | none |
| TF-M | the B-U585I-IOT02A target | none: GPDMA1 channel 0 is set secure and unprivileged at start-up with the application RoT, no transfer (`target_cfg.c:554-582`) | none |
| LVGL | at rest; animating a tenth of a 480 x 272 RGB565 LTDC screen, with the DMA2D draw unit or with the DMA2D flush | at rest none; animating with the draw unit LB1 1 187 000, LB2 248 000, sum 1 435 000; with the flush LB3 791 000 | at rest none; animating, the mean of the two builds (LB3): LB3 0.500, LB1 0.414, LB2 0.086; on a 240 x 320 SPI panel LB3 1.0 |
| CMSIS-DSP, CMSIS-NN, TFLM | inference or filtering | none: CMSIS-DSP's matches are DMA vectors in example startup files; CMSIS-NN and TFLM have none | none |

Derivations: PX4 L4 = 400 x 404 x 2 streams; L1 = 400 x 68 x 4; L7 = 600 exchanges x about 50 bytes; L6 the line rate.
With bidirectional DShot PX4 adds L2's 25 600 B/s (0.052 of 493 460). ArduPilot L1 = 800 x 76 x 4; L4 = 2 000 x 60 x
2; L8 from the F4 estimate. LVGL per animated frame, in the build with the draw unit fills 13 056 px (background) +
6 528 px (two widget rectangles, an estimate) = 19 584 px x 2 bytes x 30.3; one 4 096-px blend, so LB1 .827 and LB2
.173; in the build with the flush one 13 056-px copy, LB3 1.0; the shares are the mean. A full redraw (screen change)
of the same screen: 10 background fills, 10 copies, 303 of each per second.

## Interrupt or polled, per voting program
What each voting pattern's handler does, and what the core does until it runs; the exception's entry and return apart.
NuttX is read at its suite's own pin; PX4 builds a NuttX of its own, so what it does there is **[E]**.

| Program, pattern (vote) | Form | Handler | The core meanwhile |
|---|---|---|---|
| PX4 L4 (.691) | interrupt, two per exchange | the receive stream's: 1 R + 1 W (nuttx `stm32_dma.c:1151-1236`), the result, and a semaphore (`stm32_spi.c:1217-1240`); the SPI's end: 1 read of `SR`, the interrupt off, a semaphore (`:1093-1117`) | the thread waits on both semaphores (`stm32_spi.c:2225-2226`). Whether the idle loop sleeps is **[E]**: in the `nuttx` suite `up_idle`'s `WFI` is compiled out (`arch/arm/src/common/arm_idle.c:59-63`; the STM32H7 port has none of its own), but PX4 builds its own NuttX, not in the cache, and says of an STM32H743 board that "NuttX up_idle() executes WFI" (px4 `boards/corvon/743v2/src/init.c:117`) |
| PX4 L1 (.233) | interrupt, with no effect | the stream starts without a callback (`dshot.c:435-437`), but the `nuttx` suite's driver enables the complete interrupt all the same (`stm32_dma.c:1481-1482`): 1 R + 1 W, **[E]** for PX4's own NuttX | nothing waits for it; the next frame is a mixer period later |
| PX4 L7 (.064) | interrupt, the UART's idle line | a status read and clear, the residual count, both streams stopped, a semaphore (`px4io_serial.cpp:431-455, 471-535`) | the caller waits on the semaphore with a 10 ms limit (`:361`) |
| PX4 L6 (.012) | interrupt | 1 R + 1 W, and the next part's set-up where the ring wrapped (`stm32_serial.c:3339-3383`) | nothing waits for it |
| ArduPilot L4 (.415), L6 (.010) | interrupt | ChibiOS's, not in the tree, which resumes the thread (L4); the stream off and an event (L6, `UARTDriver.cpp:819-834`) | the thread is suspended until the exchange's end (`SPIDevice.cpp:195-210`) or the event (`UARTDriver.cpp:924`). The idle hook is empty (`hwdef/common/chconf.h:789-791`) and nothing in the tree turns on ChibiOS's `WFI`, so the idle loop doesn't sleep **[E]** |
| ArduPilot L1 (.420) | interrupt | the stream off and a one-shot timer armed (`RCOutput.cpp:1889-1909`, `RCOutput_bdshot.cpp:636-675` for boards with bidirectional DShot); the timer's interrupt sends the output thread an event (`RCOutput.cpp:1871-1883`) | the output thread waits for the event before it frees the stream (`:329-366`), and starts the next frame at its period |
| ArduPilot L8 (.150) | interrupt, half and full | the callback reads each unit of the finished half and adds it to a sum (`AnalogIn.cpp:366-416`) | nothing waits for it |
| ArduPilot L5 (.005) | interrupt | line idle: the stream off, which raises the complete interrupt; there the count, the stream re-armed on the other buffer, and the copy (`UARTDriver.cpp:576-642`) | the UART thread's 1 ms check |
| LVGL LB1, LB2 (.500) | polled | none | a read of `CR` per pass until `START` clears (`lv_draw_dma2d.c:467`); the interrupt needs an operating system and is off by default (`lv_draw_dma2d_private.h:28-32`, `lv_conf_template.h:543-547`) |
| LVGL LB3 (.500) | interrupt, then a RAM flag | the HAL's DMA2D handler, 3 R + 2 W (hal.md, H13), then a write of `IFCR` and the flag (`lv_st_ltdc.c:275-284`) | the core draws the next area into the other buffer, then spins on the flag (`lv_st_ltdc.c:83, 228-234`, `lv_refr.c:1486-1502`) |

## Properties that distinguish these programs
- **Register endpoints at burst rates:** the timer's burst register (L1, L2, L3) takes 4 beats per update at
  600 k updates/s for under 32 us, then nothing for a mixer period: a duty cycle of 1-3 %; averaged the rate is
  27-61 k beats/s per timer, 311 k at ArduPilot's highest rate multiple.
- **A transfer started from the previous one's complete interrupt,** with the stream's request moved between timer
  update and capture in between (L2, L9).
- **Bounce copies everywhere on H7:** ArduPilot bounces every non-filesystem transfer; NuttX's SPI copies into
  per-bus buffers; so the core touches each byte twice outside the transfer, never inside it (L4, L6, L10).
- **Reads behind a running transfer** occur only in circular forms (L5 NuttX, L8, L12 refills ahead), one access per
  unit.
- **Completion by things other than the DMA:** the UART's idle interrupt (L5, L7), a software timer at a fixed delay
  (L2), the timer's enable bit (L3), a RAM flag (LB3, MicroPython's SPI).
- **List descriptors:** only MicroPython's U5 path writes one, once, before the start (L11); none is written while a
  channel runs.
- **Per-transfer set-up costs vary:** NuttX's 13-access stream set-up, ArduPilot's lock that may reallocate a stream
  (L9), MicroPython's full `HAL_DMA_Init` per transfer and clock gating after 64 ms idle (L13).
- **No DMA into memory code runs from** in any of these programs.

## Not read, or left out
- NuttX at PX4's own revision and ChibiOS: their stream and peripheral drivers' accesses are from the `nuttx` suite
  or **[E]** from ArduPilot's calls.
- PX4's other IMUs on fmu-v6x (ICM-20649 on SPI1, BMI088 on SPI3, `board_dma_map.h`), which add L4 transfers; the
  logger's SD rate (L10) for PX4 and ArduPilot, needs [M] and is left out of the shares; ArduPilot's AP_Notify LED
  rate (L3); I2C transfer rates (compass, barometer) in both stacks; ArduPilot's IO co-processor link and CAN.
- ArduPilot's ADC clock on H7 (L8), needs [M]; the F4 estimate stands in.
- MicroPython's `rp2_dma.c` (a script-level DMA object with chaining, byte swap, rings, and DMA timers,
  `rp2_dma.c:145-290`): its use is a script's, not the port's; mimxrt's eDMA SPI path and nrf's SPIM beyond their
  includes.
- ZMK's wired split in its asynchronous (DMA) UART mode (`app/src/split/wired/Kconfig:12-24`, `wired.c:145-229`):
  a non-default option; Zephyr's ws2812-spi and SPIM drivers.
- LVGL's other GPU draw units and display drivers (`nxp_elcdif`, `renesas_glcdc`, NuttX); `src/draw/sw` is read only
  as what stays on the CPU: radii, gradients, borders, text, masks, transforms, shadows. The widget mix of the
  animated frame is an estimate.
