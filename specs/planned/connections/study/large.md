# Study: large

Status: reader's notes, input to the report

Marks as in [signal-profile.md](../signal-profile.md#weights): **[S]** bounded by source (a constant, a parameter
default, a Kconfig), **[E]** estimate with its derivation, "needs [M]" where neither bounds it. Paths are relative to
each project's tree at its pin. ArduPilot is GPL-3.0-or-later: read only, its entries describe what the code does in
this file's words and quote nothing. "Work per event" counts the register accesses and instructions on the firmware
side of one event (handler, wake-up, re-arm), not the data processing that memory-access's
[large.md](../../memory-access/study/large.md) covers (FIFO unpack, filters).

| Suite | Commit | Subsystems read |
|---|---|---|
| px4 | 935addf1d6bec6e955b155494a52e7eb4b750eb3 (v1.18.0) | `platforms/nuttx/src/px4/stm/stm32_common` (`hrt`, `dshot`, `io_pins`, `adc`), `platforms/common/px4_work_queue`, `src/drivers/imu/invensense/icm42688p`, `src/drivers/{dshot,pwm_out,rc_input,gps,adc/board_adc}`, `src/modules/mavlink`, `src/lib/rc`, `src/lib/mixer_module`, `boards/px4/fmu-v6x` |
| ardupilot | d9c5097c3d8333435712ffed86bca8ce00c4bb46 (Copter-4.7.3) | `libraries/AP_HAL_ChibiOS` (`RCOutput`, `AnalogIn`, `UARTDriver`, `Scheduler`, `Device`, `SoftSigReader`, `hwdef/common`), `libraries/AP_InertialSensor`, `libraries/AP_Scheduler`, `libraries/SRV_Channel`, `libraries/AP_RCProtocol`, `libraries/AP_GPS`, `libraries/AP_SerialManager` |
| mcuboot | 725d63c9d5bc1bb572d802e7a768daf504186daf (v2.5.0) | `boot/bootutil/src` (watchdog feed sites), `boot/boot_serial`, `boot/zephyr` (`serial_adapter.c`, `io.c`, `watchdog.c`) |
| tf-m | 0b40d7806136baadf489febf8e2f91bf87aca63d (TF-Mv2.3.1) | `secure_fw/spm/core/interrupt.c`, `secure_fw/spm/core/backend_sfn.c`, `secure_fw/partitions/idle_partition`, `platform/ext/common`, `platform/ext/target/stm` (B-U585I-IOT02A), `platform/ext/target/arm/mps2/an521` |
| micropython | 0fd6c573ea815774668bbb16b8e197c8822368b2 (v1.29.0) | `ports/stm32` (`systick.c`, `uart.c`, `timer.c`, `servo.c`, `adc.c`, `powerctrl.c`, `modmachine.c`, `mphalport.h`, `rfcore.c`), `shared/runtime` (`softtimer.c`, `mpirq.c`); the `WFE` sites of the other ports |
| zmk | edf5c0814fd3ea202e43aad2d68fd32e882a518c (v0.3.0) | `app/module/drivers/kscan`, `app/module/dts/bindings/kscan`, `app/src/activity.c`, `app/Kconfig` |
| lvgl | 80ca777e37a2b176770726a02e07a6fb79ef0b39 (v9.6.0) | `src/misc/lv_timer.c`, `src/misc/lv_anim.c`, `src/tick`, `src/core/lv_refr.c`, `src/display`, `src/indev`, `src/drivers/display/st_ltdc`, `src/drivers/nuttx` |
| cmsis-dsp, cmsis-nn, tflite-micro | as in `corpus/suites.toml` | a search for timers, interrupts, and sleep; TFLM's `micro_speech` example and `cortex_m_generic/micro_time.cc` |

Absent from the trees: PX4's NuttX (`platforms/nuttx/NuttX/nuttx` is empty: its EXTI dispatch, serial driver, and
idle loop are not read) and ArduPilot's ChibiOS (`modules/ChibiOS` is empty: its tickless `ST` driver, ADC, and DMA
drivers are known only from ArduPilot's configuration of them).

## Patterns

### L1 One free-running timer, one compare register reprogrammed for the nearest deadline
A 16-bit timer counts at 1 MHz and wraps; every software deadline of the system goes into a sorted list, and the
compare register always holds the nearest one.
- **Where:** px4 `platforms/nuttx/src/px4/stm/stm32_common/hrt/hrt.c:421-457` (set-up: 1 MHz, full 16-bit span, first
  compare 1 ms out), `:619-659` (interrupt), `:857-908` (run every expired entry, re-enter periodic ones), `:911-947`
  (choose the next compare), `:198-199` (bounds 50 us and 50 ms), `:667-705` (the 64-bit time from the counter and a
  wrap check); its clients `platforms/common/px4_work_queue/ScheduledWorkItem.cpp:47-66`.
- **What firmware and hardware do:** the timer raises the compare flag when the counter equals the compare value. The
  handler reads the counter, reads and clears the status, runs every list entry whose deadline has passed (each one
  posts a work item to its thread), and writes the next deadline's low 16 bits into the compare register. Inserting an
  entry ahead of the list head also rewrites the compare register, outside the interrupt (`hrt.c:829-842`).
- **Rate [E]:** one interrupt per distinct deadline: the periodic work items in a flight (board ADC 100 Hz,
  `src/drivers/adc/board_adc/ADC.hpp:106`; RC input 250 Hz, `src/drivers/rc_input/RCInput.hpp:139`; baro, magnetometer,
  and others at 50-200 Hz each) plus at least 20 Hz from the 50 ms cap: about 500-1 500 Hz. Needs [M] for one board.
- **Work per event [E]:** 5-8 register accesses (counter read 2-4 times through the time function, status read and
  write, compare write); 150-500 instructions: list walk, a critical section per time read, and 1-3 callouts each
  queueing a work item and waking its thread (`platforms/common/px4_work_queue/WorkQueue.cpp:164-170`).
- **Known ahead:** to firmware, each periodic deadline one period ahead (`hrt.c:893-903`); to hardware, only the
  nearest one, at most 50 ms and at least 50 us ahead (`hrt.c:930-946`).
- **Reach:** one timer, one interrupt line; each callout reaches one thread.
- **Reconfiguration while running:** the compare register is rewritten once per interrupt and once per insertion at
  the head: about the interrupt rate, plus the IMU's watchdog re-arm per FIFO read (L2).
- **Polled form:** no; the 64-bit time is read by polling the counter (`hrt.c:667-705`), deadlines need the interrupt.
- **Notes:** the same timer's other channel captures the RC pulse train (L7), so one vector serves both. A latency
  histogram compares the counter at entry with the compare value (`hrt.c:950-965`).

### L2 Sensor FIFO watermark on a data-ready pin, with a timed fallback
The IMU samples at 8 kHz into its own FIFO and raises its data-ready pin when the FIFO holds one control period's worth
of samples; the pin's edge interrupt wakes the reader.
- **Where:** px4 `src/drivers/imu/invensense/icm42688p/ICM42688P.hpp:73-80, 178-179`, `ICM42688P.cpp:207-243`
  (arm the pin or fall back to a fixed period), `:320-331` (period from the rate), `:437-466` (handler and pin set-up
  through `px4_arch_gpiosetevent`, `platforms/nuttx/src/px4/stm/stm32_common/include/px4_arch/micro_hal.h:103`),
  `:533-540` (one SPI transfer per wake).
- **What firmware and hardware do:** the sensor raises the pin, the EXTI latches the edge and interrupts; the handler
  stores the high-resolution time and queues the reader. The reader takes that time as the sample time, re-arms a
  fallback deadline at twice the period (L1), and reads 20 samples of 20 bytes in one SPI transfer of 404 bytes.
- **Rate [S]:** 400 Hz pin edges: `IMU_GYRO_RATEMAX` defaults to 400 Hz
  (`src/modules/sensors/vehicle_angular_velocity/imu_gyro_parameters.yaml:90-108`); 2 500 us / 125 us = 20 samples per
  read, below the 32-sample message limit (`msg/SensorGyroFifo.msg:11`).
- **Work per event [E]:** 3-5 register accesses in the interrupt (EXTI pending read and clear in NuttX, timer counter
  read) and 100-250 instructions to the thread wake-up; then the SPI transfer set-up (DMA or polled, NuttX, not read)
  and 5-10 more for the fallback re-arm.
- **Known ahead:** to the sensor, one period ahead (its watermark); to firmware, approximately (it sets the fallback
  at two periods); the exact instant follows the sensor's own oscillator.
- **Reach:** sensor pin -> EXTI -> interrupt -> thread -> SPI (and its DMA).
- **Reconfiguration while running:** none on the pin; the fallback deadline moves per event.
- **Polled form:** yes: without a data-ready pin the driver reads the FIFO count on a fixed period instead
  (`ICM42688P.cpp:220, 245-270`), the form ArduPilot uses (L3).
- **Notes:** a missed edge is counted when the stored time is older than one period (`ICM42688P.cpp:233-239`).

### L3 Sensor FIFO polled on a fixed period by a bus thread
- **Where:** ardupilot `libraries/AP_InertialSensor/AP_InertialSensor_Invensense.cpp:884-919` (backend rate),
  `:439` (periodic callback), `:513-519` (the data-ready pin, when present, only read as a level);
  `libraries/AP_InertialSensor/AP_InertialSensor.cpp:87-91, 594-600` (fast sampling default), `:2007-2060`
  (the main loop waits for the samples); `libraries/AP_HAL_ChibiOS/Device.cpp:59-98` (bus thread).
- **What firmware and hardware do:** a thread per SPI bus runs every due callback, then sleeps until the nearest next
  one (at least 100 us, at most 50 ms). The IMU callback reads the FIFO count and the FIFO over SPI. No pin interrupt.
- **Rate [S]:** 2 kHz on H7 and F7 boards (`_GYRO_RATE` default 1, a 2^1 multiple of 1 kHz), 1 kHz elsewhere; 8 kHz
  sensor sampling, 4 or 8 samples per read.
- **Work per event [E]:** one sleep and one wake on the kernel timer (L4), an SPI transaction with DMA (ChibiOS, not
  read: about 15-25 register accesses and one DMA-complete interrupt); 400-900 instructions outside the unpack.
- **Known ahead:** to firmware, one period ahead; to hardware, at the kernel timer's next compare (L4).
- **Reach:** kernel timer -> thread -> SPI -> DMA -> DMA interrupt -> thread. **Reconfiguration while running:**
  none. **Polled form:** this is the polled form.

### L4 Threads sleeping to microsecond deadlines on a tickless kernel
- **Where:** ardupilot `libraries/AP_HAL_ChibiOS/hwdef/common/chconf.h:104-115, 142-143` (32-bit, 1 MHz, a minimum
  delta of 10 ticks: the tickless mode), `hwdef/common/stm32h7_mcuconf.h:604-606` (TIM5 as the kernel timer),
  `Scheduler.cpp:162-175` (every delay is a kernel sleep), `:352-361, 372-379, 556-570` (timer, output, and I/O
  threads looping on 1 ms sleeps), `UARTDriver.cpp:120-129` (each UART thread waits for work with a 1 ms timeout).
- **What firmware and hardware do:** each sleep puts the thread on a time-sorted list; the kernel writes the nearest
  wake time into the 32-bit timer's compare register and takes one interrupt there.
- **Rate [E]:** the sum of the threads' wakes: IMU bus 2 kHz (L3), timer, output, and I/O threads 1 kHz each, one 1 kHz
  timeout per UART thread (4-8 on a flight controller), the 400 Hz main loop: about 6-10 kHz in a flight, partly
  merged where deadlines coincide. Needs [M].
- **Work per event [E]:** 3-4 register accesses (status clear, counter read, compare write) and 100-250 instructions
  (list update and a context switch), from the ChibiOS design; its source is absent.
- **Known ahead:** to firmware, 1 ms or one IMU period; to hardware, the nearest wake only.
- **Reach:** one timer, one line, one thread per event. **Polled form:** no.
- **Reconfiguration while running:** the compare register per interrupt and per sleep that becomes the nearest.
- **Notes:** the ChibiOS idle thread is configured with empty hooks (`chconf.h:767-791`); whether it runs `WFI` is a
  ChibiOS port option, not set anywhere in ArduPilot's tree (searched `CORTEX_ENABLE_WFI_IDLE`).

### L5 Motor frames clocked by a timer, its compare registers written by DMA per bit
A timer runs at the motor protocol's bit rate; at each update event it requests DMA, which writes the next bit's pulse
width into the compare registers of all four channels in one burst.
- **Where:** px4 `platforms/nuttx/src/px4/stm/stm32_common/dshot/dshot.c:75, 386-445` (per frame: timer to burst
  mode, DMA set-up to the timer's burst register, update-DMA request on), `:450-477` (all timers per output update),
  `io_pins/io_timer.c:522-578, 596-650` (prescaler, period, burst base and length); `src/drivers/dshot/DShot.cpp:125-170`.
  ardupilot `libraries/AP_HAL_ChibiOS/RCOutput.cpp:524-570` (frame rate), `:236-275` (output thread),
  `:1804-1860` (DMA to the burst register), `:1889-1909` (DMA-complete interrupt and a 50 us guard),
  `RCOutput.h:325-328` (19 bit slots).
- **What firmware and hardware do:** per frame, the CPU fills a buffer of 17 (PX4) or 19 (ArduPilot) slots of four
  widths, programs the DMA stream (peripheral address, memory address, count, mode), and enables the timer's
  update-DMA request. The hardware then sends 16 bits on 4 pins with no CPU: each timer update moves 4 words into
  CCR1-4 through the burst register. Bidirectional variants then switch the same DMA to capture the ESC's reply
  (`dshot.c:520-600`).
- **Rate [S]:** PX4: one frame per output update, at the rate controller's 400 Hz (L2's default) per timer; hardware:
  17 x 400 = 6 800 updates and 27 200 compare writes per second per timer. ArduPilot: with `SERVO_DSHOT_RATE` 0
  (`libraries/SRV_Channel/SRV_Channels.cpp:205-207`) one frame per main-loop push at 400 Hz
  (`libraries/AP_Scheduler/AP_Scheduler.cpp:44, 68`) plus one from a 1 ms one-shot timer (`RCOutput.cpp:247-252,
  290-299`): 400-800 Hz **[E]**; 19 x 4 words per frame. At DShot600 a frame lasts about 28-32 us.
- **Work per event [E]:** 15-30 register accesses per frame and timer (DMA stream 5-8 writes, timer 4-6, request
  enable and disable 2 read-modify-writes, cache clean); 200-500 instructions. ArduPilot adds 2 interrupts per frame
  and group (DMA complete, then the guard timer).
- **Known ahead:** the whole frame's bit pattern is in memory before it starts; each bit's instant is fixed by the timer
  period.
- **Reach:** timer update -> DMA request -> DMA -> timer compare registers -> 4 pins; then DMA complete -> NVIC.
- **Reconfiguration while running:** the DMA stream re-armed per frame; PX4 rewrites period, prescaler, and burst base
  per frame (`dshot.c:396`); bidirectional mode reconfigures a channel from output to capture and back per frame.
- **Polled form:** no.

### L6 Pulse widths written into compare registers once per control cycle
- **Where:** px4 `platforms/nuttx/src/px4/stm/stm32_common/io_pins/pwm_servo.c:65-67, 144-146`,
  `io_timer.c:1128-1147`; `src/drivers/pwm_out/module.yaml:21-22` (400 Hz default). micropython
  `ports/stm32/servo.c:93-124` (ramping servo widths), `timer.c:187-188` (TIM5 at 100 kHz, 50 Hz period).
- **What firmware and hardware do:** the timer generates the pulses alone; the CPU writes one compare value per
  channel when the output changes. MicroPython's servo ramp enables the update interrupt, moves each width one step
  per 20 ms period, and disables the interrupt when every servo has arrived.
- **Rate [S]:** PX4: 400 Hz writes per channel, 400 Hz pulse period. MicroPython: 50 interrupts per second while a
  servo moves, none otherwise.
- **Work per event [E]:** 1 compare write per channel (PX4 4-8 per cycle, plus an update trigger); MicroPython 1-4
  compare writes, 1 interrupt-enable write, 30-80 instructions.
- **Known ahead:** a full pulse period ahead to hardware. **Reach:** CPU -> timer compare -> pin.
- **Reconfiguration while running:** a compare value per cycle; the interrupt enable toggled at the end of a ramp.
  **Polled form:** the PX4 form needs no interrupt.

### L7 A pulse train measured by input capture, per edge or by DMA
- **Where:** px4 `hrt/hrt.c:295-412, 464-612` (PPM on a capture channel of the L1 timer, edge polarity flipped per
  edge on some boards, `:310, 634-639`). ardupilot `libraries/AP_HAL_ChibiOS/SoftSigReader.cpp:29-92` (capture with
  DMA through the burst register, two capture registers per period), `:101-117` (completion handler re-arms).
- **What firmware and hardware do:** PX4: each captured edge interrupts; the handler reads the capture, computes the
  width from the last edge, and steps a sync-gap state machine (start gap at least 2.3 ms, `:359`). ArduPilot: each
  period the timer requests DMA, which stores the period and the width; after 8 words (4 pulses) the DMA-complete
  interrupt copies the buffer, re-arms the stream, and pushes 4 pulses to a ring.
- **Rate [E]:** an 8-channel PPM frame each 20-22.5 ms: about 400 edges per second (800 with both edges); ArduPilot
  about 100 DMA interrupts per second for PPM. Only with a pulse-type receiver; serial receivers use L10-L13.
- **Work per event [E]:** PX4 3-5 register accesses (counter, status, capture, polarity) and 60-150 instructions per
  edge; ArduPilot 6-8 DMA register writes and about 100 instructions per 4 pulses.
- **Known ahead:** not known: edges come from outside.
- **Reach:** pin -> timer capture -> NVIC (PX4); pin -> timer capture -> DMA -> NVIC (ArduPilot).
- **Reconfiguration while running:** PX4 flips the capture polarity per edge; ArduPilot re-arms the DMA per 4 pulses.
- **Polled form:** no.

### L8 ADC converting continuously into a circular DMA buffer
- **Where:** ardupilot `libraries/AP_HAL_ChibiOS/AnalogIn.cpp:545-643` (circular, continuous, completion callback,
  sample time 384.5 or 480 cycles per channel), `:366-416` (callback sums the buffer), `:737-760` (100 Hz consumer),
  `AnalogIn.h:40` (8 sequences per buffer); `hwdef/common/stm32f47_mcuconf.h:273` (ADC clock divider).
- **What firmware and hardware do:** the ADC scans its channel list again and again; DMA writes each result to the
  next buffer slot and wraps; at the buffer's end (and, in ChibiOS's circular mode, its half) an interrupt runs a
  callback that adds each slot into per-channel sums. A 100 Hz task divides the sums by their counts.
- **Rate [E]:** on an F4, 21 MHz ADC clock and 492 cycles per conversion give 23 us per channel; with 6 channels a
  buffer of 8 scans fills in about 1.1 ms: about 900 callbacks per second, 1 800 with half-buffer callbacks.
- **Work per event [E]:** 2-4 DMA status accesses (ChibiOS) and 8 x channels loads and adds: 150-400 instructions.
- **Known ahead:** fixed by the ADC clock and sample times; the CPU never starts a conversion.
- **Reach:** ADC -> DMA -> memory; DMA -> NVIC. **Reconfiguration while running:** none. **Polled form:** no
  (contrast L9).

### L9 ADC started by software and polled for its end of conversion
- **Where:** px4 `src/drivers/adc/board_adc/ADC.cpp:103, 117-119`, `ADC.hpp:106` (100 Hz),
  `platforms/nuttx/src/px4/stm/stm32_common/adc/adc.cpp:198-226` (start, poll with a 50 us time-out on the L1 clock).
  micropython `ports/stm32/adc.c:281-293, 532-533` (start and poll with a 1 ms tick time-out), `:688-760` (sampling at
  a timer's rate by polling the timer's update flag, then starting the ADC and polling it: the CPU does the link).
- **What firmware and hardware do:** per channel: clear the end flag, select the channel, set the start bit, read the
  status until the end flag, read the data register.
- **Rate [S]:** PX4 100 Hz x channels (4-8 per board); MicroPython on demand, or at the user's timer rate.
- **Work per event [E]:** per channel 5 accesses plus the poll: 1-3 us of conversion at 2-5 status reads per
  microsecond, each with a time read (PX4: a counter read): 10-40 reads; per PX4 run 100-300 accesses and
  1 500-4 000 instructions.
- **Known ahead:** the conversion time is fixed by the sample time; firmware polls rather than computes it.
- **Reach:** CPU -> ADC; in MicroPython's timed read, timer flag -> CPU -> ADC.
- **Reconfiguration while running:** the channel select per conversion. **Polled form:** this is the polled form.

### L10 UART reception by DMA into two buffers, cut short by the line-idle interrupt
- **Where:** ardupilot `libraries/AP_HAL_ChibiOS/UARTDriver.cpp:319-333, 405, 454-460` (bounce buffers, idle
  interrupt enable), `:549-564` (arm DMA on the other buffer), `:576-600` (idle interrupt stops the stream),
  `:606-640` (DMA-complete handler: count, re-arm, copy); `UARTDriver.h:25-26` (64 bytes). px4: NuttX RX and TX DMA
  on the telemetry, GPS, and RC ports (`boards/px4/fmu-v6x/nuttx-config/nsh/defconfig:298-307, 321-324`), driver
  absent.
- **What firmware and hardware do:** DMA moves each received byte to a 64-byte buffer. When the line goes idle for
  one character time, the UART interrupts; the handler disables the DMA stream, which raises the DMA-complete
  interrupt; that handler reads the remaining count, re-arms the stream on the other buffer, and copies the bytes
  into a ring. A full buffer ends the same way without the idle step.
- **Rate [E]:** one or two interrupts per burst or per 64 bytes: MAVLink at 57 600 baud
  (`libraries/AP_SerialManager/AP_SerialManager_config.h:87`) receives tens of bursts per second; a GPS at 5-10 Hz
  sends one burst per fix; a serial RC receiver one per frame (SBUS 7-14 ms, CRSF 4-20 ms).
- **Work per event [E]:** 6-10 register accesses (UART status, DMA count, stream disable and 4-5 set-up writes) and
  150-300 instructions plus the copy.
- **Known ahead:** not known: bytes come from outside; the idle instant follows the last byte by one character time.
- **Reach:** UART -> DMA -> memory; UART idle -> NVIC -> CPU -> DMA disable -> DMA complete -> NVIC.
- **Reconfiguration while running:** the DMA stream re-armed per burst.
- **Polled form:** no; L11 is the per-byte form.

### L11 UART reception one byte per interrupt into a ring
- **Where:** micropython `ports/stm32/uart.c:1360-1430` (status read, data read, ring store; receive interrupt
  disabled when the ring is full), `:1292-1345` (transmission polls the empty flag per byte); mcuboot
  `boot/zephyr/serial_adapter.c:219-305, 421-434` (serial recovery through Zephyr's interrupt-driven UART).
- **What firmware and hardware do:** each received byte raises the receive interrupt; the handler reads the status and
  the data register and stores the byte. With the ring full it disables the receive interrupt, leaving the byte in the
  UART; the UART's receive flag then stays set with its interrupt disabled until the ring drains and the interrupt is
  re-enabled.
- **Rate [S]:** one interrupt per byte: at 115 200 baud up to 11 520 per second while a file is pasted into the REPL,
  about 5-10 per second while typing.
- **Work per event [E]:** 2-3 register accesses (status, data, sometimes a flag clear) and 30-60 instructions.
- **Known ahead:** not known. **Reach:** UART -> NVIC -> CPU.
- **Reconfiguration while running:** the receive-interrupt enable toggled when the ring fills and drains.
- **Polled form:** transmission is polled (one empty-flag poll per byte, up to 87 us per byte at 115 200 baud).

### L12 Telemetry sent in bursts from a rate-limited loop
- **Where:** px4 `src/modules/mavlink/mavlink_main.cpp:89-90, 2212-2213, 2498-2504, 2593-2603, 2657` (default 57 600
  baud, data rate half the line's capacity, loop period from the data rate), `:1670-1715` (stream rates of the normal
  mode: 0.1-15 Hz per message), `mavlink_main.h:573` (loop at most 1 kHz); TX DMA on the telemetry port
  (`boards/px4/fmu-v6x/nuttx-config/nsh/defconfig:301-307`).
- **What firmware and hardware do:** a thread wakes on a period, writes every due message into the serial driver's
  transmit buffer, and sleeps; the driver drains the buffer by DMA (or a transmit interrupt per byte without DMA).
- **Rate [S]:** 57 600 / 20 = 2 880 bytes per second; loop period 10 000 x 1 000 / 2 880 = 3 472 us: 288 bursts per
  second of about 10 bytes on average, longer when several streams fall due together.
- **Work per event [E]:** per burst one DMA set-up (5-10 register accesses) and one completion interrupt; without DMA,
  one interrupt per byte (2 880 per second).
- **Known ahead:** the loop's next wake one period ahead; the bytes' instants fixed by the baud rate once started.
- **Reach:** CPU -> DMA -> UART -> pin; DMA complete -> NVIC. **Polled form:** no.
- **Reconfiguration while running:** a DMA re-arm per burst; no baud change.

### L13 Serial line reconfigured while probing for the peer's speed and format
- **Where:** px4 `src/drivers/rc_input/RCInput.cpp:466-534, 283-300` (one protocol per 500 ms: baud, parity, stop bits,
  and the input inverter, until frames parse), `src/lib/rc/sbus.cpp:155-200` (100 000 baud, even parity, 2 stop
  bits), `src/lib/rc/dsm.cpp:436-455` (115 200 baud); `src/drivers/gps/gps.cpp:741-745, 978` (baud set per GPS probe;
  the probe loop lives in the `devices` submodule, absent). ardupilot `libraries/AP_RCProtocol/AP_RCProtocol.cpp:
  338-405` (one serial configuration per second among 115 200 8N1 plain and inverted, 100 000 8E2 inverted, 416 666 and
  2 000 000 8N1), `:325-334` (inversion as a UART option); `libraries/AP_GPS/AP_GPS.cpp:73, 79, 703-715` (one baud of
  eight per 1.2 s).
- **What firmware and hardware do:** the firmware rewrites the UART's baud divider, frame format, and the RX inversion
  (on the UART or an external inverter pin), flushes, and parses what arrives; it stops at the first valid frame.
- **Rate [S]:** while searching: 2 reconfigurations per second (PX4 RC), 1 per second (ArduPilot RC), 0.83 per second
  (ArduPilot GPS); after lock none, except ArduPilot's RC re-probe when a CRSF link drops (`:395-404`). Start-up only in
  a steady flight.
- **Work per event [E]:** 10-30 register accesses (disable, divider, format, inversion, enable, flush) through the
  serial driver.
- **Known ahead:** firmware decides the instant; the peer's bytes are not known.
- **Reach:** one UART, sometimes a GPIO for the inverter.
- **Reconfiguration while running:** this is the pattern: the line's speed and format change while bytes arrive.
- **Polled form:** PX4's RC reader polls the line: it reads whatever bytes arrived every 4 ms (250 Hz,
  `RCInput.hpp:139`, `RCInput.cpp:478`).

### L14 A fixed 1 kHz tick, with sleep until the next interrupt between ticks
- **Where:** micropython `ports/stm32/systick.c:39-71` (tick handler: count, read SysTick's control register to clear
  its count flag, a dispatch slot, the soft-timer check), `:77-91, 94-111, 139-143` (every delay sleeps in `WFI`
  between ticks), `mphalport.h:72-86` (the event-wait hook is `WFI`), `modmachine.c:393-397` (`machine.idle()`);
  `shared/runtime/softtimer.c:45-52, 91-116` (software timers compared against the tick count).
- **What firmware and hardware do:** SysTick interrupts every millisecond whether or not anything is due; idle and
  delays run `WFI`, so the core wakes on every tick and on every other interrupt, checks its condition, and sleeps
  again.
- **Rate [S]:** 1 000 per second, at rest and busy.
- **Work per event [E]:** 1 register read (SysTick control) plus the exception; 20-40 instructions; a soft-timer
  expiry adds a PendSV.
- **Known ahead:** the next tick is always 1 ms ahead; the next due software timer is known to firmware
  (`soft_timer_next`) but the hardware is not reprogrammed for it.
- **Reach:** SysTick -> core. **Reconfiguration while running:** none (the reload changes only with the clock, L15).
- **Polled form:** with interrupts disabled, delays become counted loops (`systick.c:105-111, 115-130`).

### L15 System clock changed at run time on request
- **Where:** micropython `ports/stm32/modmachine.c:356-390` (`machine.freq()`), `powerctrl.c:409-604` (search a PLL
  setting that keeps 48 MHz for USB, switch to HSE or HSI, reconfigure the PLL, switch back, flash wait states,
  voltage scale), `:794-870` (stop mode: SysTick interrupt off, `WFI` with deep sleep, clocks restored on wake).
- **What firmware and hardware do:** the system clock leaves the PLL, the PLL is stopped and reprogrammed, waits for
  lock, and becomes the system clock again; bus dividers change with it. The vendor HAL rewrites the SysTick reload
  for the new frequency. Nothing in this path reprograms a UART's divider or a timer's prescaler; their rates change
  with their bus clock until the user re-initializes them. The USB keeps its 48 MHz.
- **Rate [S]:** per call from a script: none in a steady state; once at boot from the board's configuration.
- **Work per event [E]:** 30-80 register accesses (RCC, PWR, FLASH) including ready-flag polls; 1 000-3 000
  instructions.
- **Known ahead:** firmware decides the instant. **Reconfiguration while running:** this is the pattern.
- **Reach:** every block on the changed bus clocks (all timers and UARTs on APB1 and APB2), SysTick.
- **Polled form:** the PLL lock and clock switch are flag polls.
- **Notes:** the rest of this group changes no clock after start-up (no clock write found in PX4's, ArduPilot's,
  ZMK's, or TF-M's subsystems read).

### L16 Key matrix: a level interrupt while idle, a 1 ms scan while any key is active
- **Where:** zmk `app/module/drivers/kscan/kscan_gpio_matrix.c:153-176` (interrupt on: all outputs driven active,
  inputs set to level-active interrupts; interrupt off: outputs inactive), `:179-192` (handler disables the
  interrupts and queues an immediate scan), `:194-215` (next scan at an absolute time, 1 ms or 10 ms later),
  `:217-290` (scan); `app/module/dts/bindings/kscan/zmk,kscan-gpio-matrix.yaml:22-36` (5 ms debounce, 1 ms scan,
  10 ms poll); `app/module/drivers/kscan/Kconfig:52-65, 105` (waits 0 us, polling off by default).
- **What firmware and hardware do:** at rest the outputs are all active and each input pin's interrupt is set to
  level; a key press drives an input and the GPIO interrupt fires. The handler masks the input interrupts and starts
  a work item that drives one output at a time and reads the inputs, once per millisecond, until all keys are released
  and debounced; then it re-enables the level interrupts.
- **Rate [E]:** while typing at 5 keystrokes per second with 100 ms holds plus 5 ms release debounce, scans run about
  half of the time: about 500 scans per second; 0 at rest. In polling mode, 100 scans per second at rest.
- **Work per event [E]:** per scan, outputs x (2 GPIO writes and 1-2 port reads): 10-30 register accesses for a
  4-6 row board; 1 000-3 000 instructions including the debounce updates.
- **Known ahead:** scan instants 1 ms ahead to firmware (absolute deadlines); presses not known.
- **Reach:** pin -> GPIO interrupt -> work queue; then the kernel timer per scan.
- **Reconfiguration while running:** input interrupts masked and re-armed per press burst; outputs switched between
  all-active and one-at-a-time.
- **Polled form:** yes, `CONFIG_ZMK_KSCAN_MATRIX_POLLING` with a 10 ms period (`kscan_gpio_matrix.c:48-53, 209-215`).
- **Notes:** the level interrupt stays asserted for as long as a key is held; it is masked for that whole time.

### L17 A slow housekeeping timer that ends in power-off after inactivity
- **Where:** zmk `app/src/activity.c:74-106` (1 s periodic timer; idle after 30 s, power-off after 15 min on battery),
  `app/Kconfig:392-410`; `app/Kconfig:139-140, 225-232` (USB HID poll 1 ms; BLE connection interval 7.5-15 ms with
  peripheral latency 30).
- **What firmware and hardware do:** a kernel timer fires each second; the handler compares the last input time
  against the limits and changes the activity state, or suspends devices and powers the SoC off; a key press (the
  matrix's wake-up pins) restarts the board.
- **Rate [S]:** 1 per second at rest and while typing; the radio's connection events (7.5-15 ms, skipped up to 30 at a
  time) are the Bluetooth controller's, below ZMK. **Work per event [E]:** no register access; 50-150 instructions.
- **Known ahead:** at rest the farthest wake-up the keyboard's own code sets is 1 s ahead. **Reach:** kernel timer ->
  work queue. **Reconfiguration while running:** none. **Polled form:** a time comparison on a period.

### L18 A secure interrupt handled at once or masked and handed to a partition
- **Where:** tf-m `secure_fw/spm/core/interrupt.c:199-260` (masked and deferred, or a first-level handler, possibly
  run unprivileged through `:30-110`), `secure_fw/spm/core/backend_sfn.c:192-198` and
  `secure_fw/partitions/idle_partition/idle_partition.c:18-50` (`WFI` until a partition has work);
  `platform/ext/target/arm/mps2/an521/tfm_interrupts.c:20-35` (the test timer's vector, mps2 only).
- **What firmware and hardware do:** for a deferred source the core disables the source's interrupt and sets the
  partition's pending bit; the partition handles it later and re-enables the source. A first-level handler runs at
  once and returns whether to wake the partition.
- **Rate [S]:** the B-U585I-IOT02A target in the tree routes no secure interrupt; the test timer exists on the mps2
  targets only. **Work per event [E]:** 2-4 NVIC accesses and 100-400 instructions, more with the privilege switch.
- **Known ahead:** not known. **Reach:** a peripheral -> NVIC -> partition. **Reconfiguration while running:** the
  source's enable toggled per event in the deferred form. **Polled form:** no.

### L19 Watchdog fed per chunk of boot work, and a boot pin debounced by polling
- **Where:** mcuboot `boot/bootutil/src/bootutil_img_hash.c:200-214` (a feed per hashed chunk),
  `bootutil_priv.h:81-87` (256-byte chunks), `bootutil_area.c:282, 362`, `loader.c:907` (feeds in copy and erase
  loops), `boot/zephyr/watchdog.c:98`; `boot/zephyr/io.c:116-180` (recovery pin read every 1 ms for a debounce delay);
  `boot/boot_serial/src/boot_serial.c:1923-1945` (a feed per recovery-loop pass).
- **What firmware and hardware do:** one key-register write to the watchdog per chunk; a GPIO read per millisecond
  while the pin is checked.
- **Rate [S]:** per boot, image size / 256 feeds (1 024 for 256 KB); none after the jump to the image. **Work per
  event [E]:** 1 register write and 20-50 instructions through the Zephyr watchdog API.
- **Known ahead:** firmware decides the instant. **Reach:** CPU -> watchdog. **Reconfiguration while running:** none.
  **Polled form:** it is one.

### L20 A timer interrupt that runs interpreted user code
- **Where:** micropython `ports/stm32/timer.c:1800-1850` (flag check, clear, dispatch; the interrupt disabled after an
  uncaught exception), `shared/runtime/mpirq.c:68-105` (hard: run the callback in the interrupt with the heap locked;
  soft: queue it for the main loop).
- **What firmware and hardware do:** a timer's update or compare interrupt clears its flag and runs a Python function.
- **Rate [S]:** the script's `Timer(freq=...)`; examples use 1-1 000 Hz. **Work per event [E]:** 2-3 register
  accesses; 1 000-10 000 instructions for a short callback (bytecode dispatch, memory-access L1).
- **Known ahead:** one timer period ahead to hardware. **Reach:** timer -> NVIC -> interpreter. **Reconfiguration
  while running:** the interrupt enable cleared on an exception. **Polled form:** a soft callback runs from the main
  loop's scheduler, still started by the interrupt.

### LB1 Software timers of one period, driven by a 1 ms tick, that report the time to the next one
- **Where:** lvgl `src/tick/lv_tick.c:37-60` (the application's tick interrupt adds milliseconds), `Kconfig:353-357`
  (33 ms default period), `src/display/lv_display.c:125` (refresh timer), `src/indev/lv_indev.c:105` (input read
  timer), `src/misc/lv_anim.c:67, 770-790` (animation timer, paused when no animation runs), `src/core/lv_refr.c:394-401`
  (refresh timer paused until something is invalidated), `src/misc/lv_timer.c:58-153` (run due timers, return the
  time to the nearest), `src/drivers/nuttx/lv_nuttx_entry.c:216-225` (sleep for that time).
- **What firmware and hardware do:** a 1 kHz interrupt counts time; the main loop runs the timer handler, which
  returns the milliseconds until the next due timer, and the port sleeps that long.
- **Rate [S]:** tick 1 000 per second; handler runs at rest about 30 per second (the input read timer alone), while
  animating about 30 per second with the refresh and animation timers due together.
- **Work per event [E]:** tick: 5-15 instructions, no register access; handler: 200-2 000 instructions without
  drawing.
- **Known ahead:** at rest the next timer is up to 33 ms ahead (the input read); a paused refresh is unknown until an
  input or an animation invalidates an area.
- **Reach:** tick timer -> core; none to peripherals.
- **Reconfiguration while running:** none.
- **Polled form:** `lv_timer_periodic_handler` polls the tick count (`lv_timer.c:155-163`).

### LB2 Display update by DMA2D copy or a frame-buffer swap at the next vertical blanking
- **Where:** lvgl `src/drivers/display/st_ltdc/lv_st_ltdc.c:140-205` (direct mode: new layer address, reload at the
  next vertical blanking; partial mode: a DMA2D memory-to-memory transfer with its complete interrupt), `:82-84`
  (wait on a RAM flag the interrupt sets), `:254-263, 274-284` (reload and transfer-complete handlers),
  `src/core/lv_refr.c:1486-1502` (the core waits for the flush to finish).
- **What firmware and hardware do:** the CPU writes the DMA2D's source, destination, offsets, size, and start, or the
  LTDC's shadow address and a reload request; the hardware copies the area or applies the new address at the next
  vertical blanking and interrupts; the handler sets a flag the CPU spins on.
- **Rate [E]:** at rest 0; animating, one swap per refresh (30 per second) or 1-10 DMA2D transfers per refresh.
- **Work per event [E]:** DMA2D 9-10 register writes, a start-bit poll (`:191`), one interrupt; LTDC 2-4 writes and
  one reload interrupt; 100-300 instructions.
- **Known ahead:** the reload instant is the display's next vertical blanking, fixed by the LTDC timing.
- **Reach:** CPU -> DMA2D -> memory -> NVIC; CPU -> LTDC shadow registers -> active at vertical blanking -> NVIC.
- **Reconfiguration while running:** the LTDC layer address per frame, applied by hardware at a later instant.
- **Polled form:** the CPU's wait is a RAM-flag poll, and DMA2D's start bit is polled before each transfer.

## Each project's steady state

Shares are **[E]**: rate x work per event (midpoints above), over the program's sum.

| Project | Steady state | Shares |
|---|---|---|
| PX4 | a flight, DShot, ICM42688P at 400 Hz, telemetry at 57 600 baud | L1 0.30, L9 0.25, L2 0.20, L5 0.15, L12 0.07, L13 0.03 (the RC line's 250 Hz reads) |
| ArduPilot | a copter flight on an H7, 400 Hz loop, DShot | L3 0.40, L4 0.34, L8 0.13, L5 0.11, L10 0.02 |
| MicroPython | the REPL at rest; a script with a 100 Hz hard timer callback | at rest L14 0.97, L11 0.03; with the callback L20 0.90, L14 0.10 |
| ZMK | typing at 5 keystrokes per second | L16 0.99, L17 0.01; at rest L17 1.0 |
| MCUboot | a normal boot | L19 1.0 (boot only) |
| TF-M | the B-U585I-IOT02A target | none routed (L18 where a platform routes one) |
| LVGL | a UI at rest; animating | at rest LB1 1.0; animating LB1 0.6, LB2 0.4 |
| CMSIS-DSP, CMSIS-NN, TFLM | inference or filtering | none |

## The event input

Search: `grep -rnE '__WFE\(|__SEV\(|"\s*wfe|"\s*sev|\bwfe\b|asm::wfe|SEVONPEND|SLEEPENTRY_WFE|STOPENTRY_WFE'` over
`*.c, *.h, *.cpp, *.hpp, *.S, *.s, *.rs` of all ten trees, then each hit read. Cases: (a) `WFE` woken by an interrupt
that is then taken; (b) `SEVONPEND` with the interrupt disabled, pending and not taken; (c) an event-only source with
no NVIC interrupt.
- **PX4, ArduPilot, ZMK, MCUboot, LVGL, CMSIS-DSP, CMSIS-NN, TFLM:** no hit in their trees (their kernels, NuttX,
  ChibiOS, and Zephyr, are absent or belong to the RTOS group).
- **MicroPython `ports/stm32` (this study's port):** `rfcore.c:559-560`, `SEV` then `WFE` on the STM32WB before
  starting the radio core: the pair clears the event register without sleeping. Once per boot; none of (a)-(c). Every
  idle and delay of the port is `WFI` (L14).
- **MicroPython, other ports (all case (a)):** `alif/mphalport.h:51-57` and `alif/system_tick.c:197-213` (WFE with a
  low-power timer interrupt as the time-out; the tick and timer handlers run `SEV`, `system_tick.c:152-163`, so an
  interrupt taken just before the `WFE` still ends it), `alif/machine_adc.c:113-115` (WFE until the ADC-done
  interrupt, whose handler runs `SEV`, `:128-155`), `alif/main.c:197-200` (a fatal-error park), `alif/mpnimbleport.c:71`;
  `rp2/main.c:96-99` sets `SEVONPEND` with the comment that the port is tickless, and `rp2/mphalport.h:60-67` waits
  in `WFE` with interrupts enabled, so a pending interrupt ends the wait and is then taken; `mimxrt/mphalport.h:55`
  with `SEV` in the tick and USB handlers (`mimxrt/ticks.c:72, 88`, `board_init.c:133-143`); `samd/mphalport.h:44-49`;
  `nrf/modules/machine/modmachine.c:196-198` (`lightsleep` as one `WFE`). These run once per idle wait of the event
  loop: up to the port's interrupt rate.
- **TF-M:** `platform/ext/common/tfm_hal_reset_halt.c:29-31` and eight platform copies (for example
  `platform/ext/target/arm/mps3/corstone300/an547/tfm_hal_platform_reset_halt.c:34`): `WFE` in an endless loop with
  interrupts disabled, a halt that never resumes; `platform/ext/target/rpi/rp2350/tfm_hal_multi_core.c:80-83` the same
  on a halt request between cores. Once, on a fatal error; none of (a)-(c). The vendored STM32U5 HAL's stop entry with
  `PWR_STOPENTRY_WFE` (`platform/ext/target/stm/common/stm32u5xx/hal/Src/stm32u5xx_hal_pwr_ex.c:665-676`: `SEV`,
  `WFE`, `WFE`) has no caller in TF-M's own code.

So no program of this group sleeps in `WFE` until an event with no interrupt taken: no case (b) and no case (c). The
only `WFE` idles are case (a), on ports outside the STM32 one.

## Properties that distinguish these programs

- **Few lines, high rates, deadlines reprogrammed:** both flight stacks run every software deadline through one
  hardware compare reprogrammed per deadline (L1, L4): about 1-10 kHz of compare rewrites, each deadline known one
  period ahead to firmware but only the nearest one to hardware. MicroPython and LVGL instead tick at a fixed 1 kHz
  (L14, LB1) and never reprogram the timer.
- **Chains of three or four blocks with no CPU in between:** timer update -> DMA -> timer compare -> pin at 6.8-27 k
  transfers per second (L5); ADC -> DMA -> memory with an interrupt per buffer (L8); pin -> capture -> DMA (L7);
  UART -> DMA with the idle interrupt ending the transfer (L10); LTDC applying an address at vertical blanking (LB2).
- **Per-event re-arming of a block:** a DMA stream per motor frame (L5), per serial burst (L10, L12), per 4 captured
  pulses (L7); PX4's DShot also rewrites the timer's period and prescaler per frame.
- **External instants against internal ones:** sensor watermarks (L2), edges (L7, L16), and received bytes (L10, L11)
  come from outside at instants the firmware does not know; everything else is fixed by a timer the firmware set.
- **Lines that stay raised while masked:** ZMK's level interrupt for a whole key hold (L16), MicroPython's receive
  flag while its ring is full (L11), TF-M's deferred source until its partition runs (L18).
- **Polled forms exist for the sensor (L2 against L3), the matrix (L16), and the ADC (L9 against L8);** none for motor
  output (L5), capture (L7), or the deadline timer (L1, L4).
- **Clocks change at start-up only,** except MicroPython's `machine.freq()` (L15), which reaches every bus-clocked
  block without reprogramming it.
- **Serial reconfiguration happens only while searching:** RC protocol and GPS baud probing (L13), 0.8-2 changes per
  second until lock.
- **Next wake-up at rest:** MicroPython 1 ms (L14), LVGL up to 33 ms (LB1), PX4 at most 50 ms (L1), ArduPilot's bus
  threads at most 50 ms (L3), ZMK 1 s (L17).

## Not read, or left out

- NuttX (PX4's EXTI dispatch, serial and SPI DMA drivers, idle) and ChibiOS (ArduPilot's `ST` driver, ADC and DMA
  drivers, idle): absent from the trees; their work per event is **[E]** from their callers.
- PX4's GPS probe loop (`src/drivers/gps/devices`, an absent submodule), its bidirectional DShot reply decoding, and
  its input-capture driver (`io_pins/input_capture.c`); ArduPilot's bidirectional DShot (`RCOutput_bdshot.cpp`), IOMCU
  co-processor link, and CAN.
- The Bluetooth controller's radio timing under ZMK (Zephyr's, the stacks group) and USB's 1 ms frames.
- TFLM's `micro_speech` names a 16 kHz audio rate (`tensorflow/lite/micro/examples/micro_speech/micro_model_settings.h:21`)
  but reads its audio from test data; `cortex_m_generic/micro_time.cc:39-76` only reads the cycle counter. CMSIS-DSP
  and CMSIS-NN touch no timer or interrupt outside their example startup files.
- Rates needing [M]: L1 and L4 interrupt rates on one board configuration; L8's callback rate on an H7.

## Subsystems read beyond memory-access's

Against each suite's `uses` in `corpus/suites.toml`:
- **px4:** `platforms/nuttx/src/px4/stm/stm32_common`, `platforms/common/px4_work_queue`, `src/modules/mavlink`,
  `src/lib/rc`, `src/lib/mixer_module`, `src/lib/drivers/gyroscope`, `src/modules/sensors`, `boards/px4/fmu-v6x`.
- **ardupilot:** `libraries/AP_Scheduler`, `libraries/SRV_Channel`, `libraries/AP_RCProtocol`, `libraries/AP_GPS`,
  `libraries/AP_SerialManager`.
- **mcuboot:** `boot/boot_serial`, `boot/zephyr`.
- **tf-m:** `platform/ext/common`, `platform/ext/target/stm`, `platform/ext/target/arm/mps2`.
- **micropython:** `ports/stm32`, `shared/runtime`, and the `WFE` lines of `ports/alif`, `ports/rp2`, `ports/mimxrt`,
  `ports/samd`, `ports/nrf`.
- **zmk:** `app/module/dts/bindings/kscan`, `app/src/activity.c`, `app/Kconfig`.
- **lvgl:** `src/misc`, `src/tick`, `src/core`, `src/indev`, `src/drivers`, `Kconfig`.
- **tflite-micro, cmsis-dsp, cmsis-nn:** none beyond.
