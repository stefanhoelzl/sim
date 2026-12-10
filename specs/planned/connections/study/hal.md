# Study: hal

Status: reader's notes, input to the report.

Read only, nothing built or run. Paths are relative to each project's root at the commit given. The fact base is
[facts/firmware.md](../../../facts/firmware.md), cited as "facts §n, pattern X"; memory-access's HAL note is
[memory-access/study/hal.md](../../memory-access/study/hal.md), cited as "MA-H<n>". Cube paths shorten
`Drivers/STM32U5xx_HAL_Driver/Src/stm32u5xx_` to `Src/`, `Projects/NUCLEO-U575ZI-Q/` to `NU575/`, and
`Projects/B-U585I-IOT02A/` to `IOT02A/`. MSPM0 examples shorten `examples/nortos/LP_MSPM0G3507/driverlib/` to `ex/`.
Instruction counts are Thumb-2 estimates from the C, at `-O2`, without the 12-cycle exception entry and return.

| Suite | Commit | Subsystems read |
|---|---|---|
| stm32cubeu5 | d88042df24f16799957c24f00c2b234c9e306188 (v1.9.0) | `Src/`: `hal.c`, `hal_rcc.c`, `hal_pwr.c`, `hal_pwr_ex.c`, `hal_gpio.c`, `hal_exti.c`, `hal_tim.c`, `hal_uart.c`, `hal_dma.c`, `hal_adc.c`, `hal_rtc_ex.c`; `Inc/stm32u5xx_hal_{pwr,gpio}.h`; examples `IOT02A/Examples/{PWR,RCC,GPIO}`, `NU575/Examples/{TIM,UART,ADC,LPTIM,RTC,I2C,SPI}`, `NU575/Examples_LL/{TIM,ADC}`, `NU575/Applications/ThreadX/Tx_LowPower`; a search of all `Projects/` for WFE, SEV, and event mode |
| mcuxsdk-core | c6f4223f45fdab59509f25ee3ea63a71bd29d8aa (release/26.09.00) | `drivers/`: `powerquad/`, `cau3/fsl_cau3.{c,h}`, `lpuart/fsl_lpuart.c`, `lpadc/fsl_lpadc.c`, `trgmux/`, `inputmux/`, `ctimer/fsl_ctimer.c`, `pit/`, `smc/fsl_smc.c`; a search of the tree for WFE and SEV |
| nrfx | 5822caf07442042310103c391dd91cbcaaaa1beb (v4.7.1) | `drivers/src/nrfx_{timer,rtc,grtc,gpiote,saadc,uarte,pwm,spim,clock_hfclk}.c`; `helpers/nrfx_gppi*.{c,h}`; `hal/nrf_power.h`, `hal/nrf_regulators.h`; a search of the tree for WFE, SEV, and SEVONPEND |
| pico-sdk | 079c6f39023649b154152db30f1d781e884879bc (2.3.1) | `src/rp2_common/hardware_{timer,clocks,adc,dma,pwm,uart}`; `src/common/pico_time/time.c`, `src/common/pico_sync/{lock_core.c,include/pico/lock_core.h}`; `src/rp2_common/{pico_multicore,pico_runtime_init,pico_flash,pico_clib_interface}` |
| esp-idf | 051e4c4eb20346e043cdd47bc388fde75ff8af63 (v6.1.1) | `components/esp_pm/pm_impl.c`, `esp_hw_support/cpu.c`, `esp_driver_uart/src/uart.c`, `esp_adc/adc_continuous.c`, `esp_timer/src/esp_timer_impl_systimer.c`, `freertos/{port_systick.c,Kconfig}`; `examples/peripherals/{adc/continuous_read,timer_group,analog_comparator/etm_periodic_scan}` |
| mspm0-sdk | e6793f41ce464fe78f03f100e715d5e30b43f25a (2.11.00.07) | `source/ti/driverlib/{dl_timer.h,dl_adc12.h,dl_dma.h,dl_gpio.h,m0p/sysctl/dl_sysctl_mspm0g1x0x_g3x0x.{c,h}}`; `ex/{adc12_triggered_by_timer_event,adc12_max_freq_dma,timx_timer_mode_periodic_sleep,event_input_triggers_output}`; a search of all `examples/` for WFE and SEVONPEND |

## Patterns

### H1 Periodic tick that counts time in RAM
A timer interrupts at a fixed rate and its handler adds one to a RAM counter; delays and timeouts read that counter.
- **Where:** stm32cubeu5 `Src/hal.c:79` (1 kHz default), `:237-275` (`HAL_InitTick` computes SysTick's reload from
  `SystemCoreClock`), `:330-332` (`HAL_IncTick`); ThreadX applications use TIM6 instead
  (`IOT02A/Applications/*/Core/Src/stm32u5xx_hal_timebase_tim.c`). esp-idf `components/freertos/Kconfig:33-37`
  (`FREERTOS_HZ` default 100), `components/freertos/port_systick.c:94-103` (systimer alarm in period mode,
  1 000 000 / `FREERTOS_HZ` µs).
- **What firmware and hardware do:** SysTick counts down from its reload, raises its exception at zero, and reloads;
  the handler increments `uwTick`. No register access in the handler.
- **Rate [S]:** Cube 1 000 /s (`hal.c:79`, the default every example keeps); ESP 100 /s per core (Kconfig default).
  nrfx, MCUXpresso drivers, MSPM0 driverlib, and pico-sdk have no tick of their own (pico is tickless, H6).
- **Work per event [S]/[E]:** Cube 0 register accesses, 1 RAM read-modify-write, 6-10 instructions [E]. ESP: alarm
  clear and status, 2-4 register accesses, plus `xTaskIncrementTick`, 100-300 instructions [E].
- **Known ahead:** fully, to hardware: the reload is fixed until the next clock change (H2).
- **Reach:** one block (the core's timer) to the core.
- **Reconfiguration while running:** only through H2 (`HAL_InitTick` after each clock change) and
  `HAL_SetTickFreq` (`hal.c:366-380`, unused in the examples read).
- **Polled form:** `HAL_Delay` (`hal.c:408-422`) spins on `uwTick`, so it needs the interrupt (facts §2). pico's
  `busy_wait_us` (`hardware_timer/timer.c:90-130`) spins on the 64-bit microsecond counter itself: a poll of a
  counter with no interrupt.
- **Notes:** the polled form a kernel can use without an interrupt is pico's, or a poll of SysTick's COUNTFLAG,
  which no HAL read does.

### H2 System clock changed at run time, the tick reload recomputed
Firmware switches the core clock's source or divider while running; the HAL recomputes the core-clock variable and
the tick's reload; peripherals on their own clocks keep their rate.
- **Where:** stm32cubeu5 `Src/hal_rcc.c:1349-1603` (`HAL_RCC_ClockConfig`; `:1597-1601` recomputes
  `SystemCoreClock`, then `HAL_InitTick`), `:607` (same after an oscillator change); example
  `IOT02A/Examples/RCC/RCC_ClockConfig/Src/main.c:117-131` (the main loop switches HSI-PLL and MSI-PLL when the
  button's EXTI callback, `:281-288`, sets a flag), `:111` (SYSCLK on the MCO pin). esp-idf
  `components/esp_pm/pm_impl.c:541-575` (mode switch on a lock count change), `:585-621` (`on_freq_update`: tick
  divisor and CCOMPARE on both cores), `:633-702` (`do_switch`). pico-sdk
  `src/rp2_common/hardware_clocks/clocks.c:391-425` (`set_sys_clock_pll`), `:380-388` (peripheral clock stays on
  the 48 MHz USB PLL by default), `src/rp2_common/pico_runtime_init/runtime_init_clocks.c:20-29` (the tick
  generators run from `clk_ref`). mspm0-sdk `driverlib/m0p/sysctl/dl_sysctl_mspm0g1x0x_g3x0x.c:134-200` (MCLK
  switches). mcuxsdk-core `drivers/smc/fsl_smc.c:159-300` (RUN, HSRUN, VLPR mode changes).
- **What firmware and hardware do:** Cube: a write sequence to RCC (source, prescalers, flash latency), a poll of the
  switch status, then a SysTick LOAD write. ESP: drivers and the idle hook take and release power-management locks;
  when the highest held lock changes, the CPU frequency switches and the tick compare is rescaled. Peripherals that
  need a stable APB clock hold `ESP_PM_APB_FREQ_MAX` while they run (`esp_driver_uart/src/uart.c:2081-2085`), so the
  switch never reaches them.
- **Rate [S]/[E]:** Cube: per button press in the example, under 1 /s [E]; start-up only in every other example
  read. ESP with dynamic frequency scaling: up to two switches per idle period, so about 2 x the wake-up rate,
  200 /s at the 100 Hz tick [E]; 0 without `CONFIG_PM_ENABLE`. pico, MSPM0, NXP: start-up or a low-power mode
  change, application-defined [E].
- **Work per event [S]/[E]:** Cube 30-60 register accesses including status polls, 300-800 instructions [E]; ESP
  `do_switch` plus `on_freq_update` 200-600 instructions [E].
- **Known ahead:** to firmware only; the instant is a software decision.
- **Reach [S]:** Cube: the core and SysTick (2 blocks); UART baud dividers are not recomputed (`Src/hal_uart.c:3157`,
  `UART_SetConfig` runs only from `HAL_UART_Init`), and timers whose prescaler was computed from
  `SystemCoreClock` (`NU575/Examples/TIM/TIM_OCToggle/Inc/main.h:72`) keep the old divider. ESP: the core and the
  tick compare on Xtensa; on RISC-V parts the systimer runs from the crystal and does not see the change. pico:
  the core and DMA pacing timers (H13); UART, SPI, the microsecond timer keep their clocks. NXP: the caller passes
  the source clock to `LPUART_SetBaudRate` (`drivers/lpuart/fsl_lpuart.c:784`), so it must call it again.
- **Reconfiguration while running:** this pattern is the reconfiguration.
- **Polled form:** the switch itself polls status flags (`SWS`, PLL ready); no interrupt is involved.
- **Notes:** peripherals with a kernel clock of their own (U585 USART, ADC4 on HSI, LPTIM on LSE; pico peri on
  USB PLL; ESP systimer on XTAL) are untouched by a core clock change.

### H3 Clocks stopped before a low-power mode and restored after it
Before Stop or light sleep, firmware disables the tick's interrupt or clocks, and after the wake it re-enables them
and reprograms the system clock, because the chip woke on a default oscillator.
- **Where:** stm32cubeu5 `Src/hal.c:434-454` (`HAL_SuspendTick`, `HAL_ResumeTick`: one bit of SysTick CTRL);
  `IOT02A/Examples/PWR/PWR_SLEEP/Src/main.c:110-127` (5 s delay, suspend, sleep, resume);
  `NU575/Applications/ThreadX/Tx_LowPower/Src/app_threadx.c:271-371` (clocks and GPIO off, Stop 2 by WFI),
  `:379-391` (`SystemClock_Restore`), `Inc/tx_user.h:275` (tickless). esp-idf `components/esp_pm/pm_impl.c:863-900`
  (`vApplicationSleep` enters light sleep for the shorter of the idle ticks and the next timer).
- **What firmware and hardware do:** PLL and the high-speed oscillators stop in Stop 2; on the wake, the core runs on
  MSI or HSI until firmware writes RCC again. Same accesses as H2.
- **Rate [E]:** once per low-power period, which the application sets: Cube PWR_SLEEP once per button press after a
  5 s wait; Tx_LowPower once per button-driven thread wake-up; ESP once per idle period long enough for light sleep.
- **Work per event [E]:** H2's work twice (down and up), 600-1 600 instructions; Tx_LowPower adds about 40 RCC
  enable-register writes and 16 `HAL_GPIO_Init` calls (`app_threadx.c:274-340`).
- **Known ahead:** the wake instant is known to hardware when a timer wakes the chip (RTC wake-up, ESP timer); not
  known when a pin wakes it.
- **Reach:** every block on the stopped clocks; the HAL restores only the core and bus clocks.
- **Reconfiguration while running:** per low-power cycle.
- **Polled form:** none; the wake needs an interrupt or an event (H14, H15).
- **Notes:** MSPM0 and ESP save and restore peripheral registers around the same modes (MA-H23).

### H4 Periodic timer update interrupt
A general-purpose timer counts to its reload, sets its update flag, and interrupts; the handler clears the flag and
does a little work (a pin toggle, a flag for the main loop).
- **Where:** stm32cubeu5 `NU575/Examples_LL/TIM/TIM_TimeBase_Init/Src/main.c:109-113` (prescaler to 10 kHz, reload for
  10 Hz), `Src/stm32u5xx_it.c:242-254` (flag test, clear, callback), `Src/main.c:356-368` (button changes ARR and
  forces an update); `Src/hal_tim.c:3846-4092` (`HAL_TIM_IRQHandler`). mspm0-sdk
  `ex/timx_timer_mode_periodic_sleep/ti_msp_dl_config.c:115` (500 ms at 125 kHz), `.../timx_timer_mode_periodic_sleep.c:54-65`
  (one read of the pending index, one pin toggle). esp-idf
  `examples/peripherals/timer_group/gptimer/main/gptimer_example_main.c:80-94` (1 MHz, alarm every 1 s, auto-reload).
  nrfx `drivers/src/nrfx_timer.c:328-347`, `nrfx_rtc.c:248-268`. mcuxsdk-core `drivers/ctimer/fsl_ctimer.c:574-610`.
- **What firmware and hardware do:** the timer reloads by itself; the handler reads the status (Cube SR and DIER, MSPM0
  IIDX with clear-on-read, nRF one event register per enabled event) and clears it.
- **Rate [S]:** Cube TIM_TimeBase 10 /s; MSPM0 2 /s; ESP gptimer 1 /s; all examples' rates, not deployed ones.
- **Work per event [S]/[E]:** LL handler: 1 read, 1 write, plus a GPIO toggle (1 read, 1 write); 15-25 instructions.
  `HAL_TIM_IRQHandler`: 2 reads, 1 write per set flag, about 12 flag tests, 40-80 instructions [E]. MSPM0: 1 read
  and 1 write, 10-20 instructions. nrfx: 1 read of INTEN, per enabled event a read, a write and a read-back (MA-H20),
  30-60 instructions [E].
- **Known ahead:** fully, to hardware: the reload value; one period ahead.
- **Reach:** timer to core (and a pin, written by firmware).
- **Reconfiguration while running:** Cube example: ARR changed per button press, with a forced update so the new
  period starts at once.
- **Polled form:** `LL_TIM_IsActiveFlag_UPDATE` (`it.c:246`) is a flag read a main loop can poll; no example polls it.
- **Notes:** MSPM0 runs the handler with sleep-on-exit (H14), so the core does nothing else.

### H5 Compare value rewritten in the interrupt to set the next instant
The timer runs freely; each compare interrupt's handler reads the compare value and writes the next one a fixed or
computed distance ahead.
- **Where:** stm32cubeu5 `NU575/Examples/TIM/TIM_OCToggle/Inc/main.h:72-77` (1 MHz count, pulses 625, 1 250, 2 500,
  5 000), `Src/main.c:371-440` (callback reads CCRx and writes CCRx plus the pulse, wrapped at ARR). pico-sdk
  `src/common/pico_time/time.c:159-342` (alarm pool handler; `:290-307` sets the next alarm or a dummy one
  2^31 µs ahead), `hardware_timer/timer.c:146-180` (alarm handler, checks the high word). esp-idf
  `components/esp_timer/src/esp_timer_impl_systimer.c:77-99` (one systimer alarm for all software timers). nrfx
  `drivers/src/nrfx_rtc.c:262-265` (compare interrupt disabled after it fires; firmware re-arms).
- **What firmware and hardware do:** hardware toggles the output pin on each match without the CPU (output-compare
  toggle mode); the CPU's only job is to move the compare.
- **Rate [S]:** Cube example: 1 600 + 800 + 400 + 200 = 3 000 /s. pico and ESP: one per expiring software timer,
  application-defined [E].
- **Work per event [E]:** Cube: `HAL_TIM_IRQHandler` plus callback, 3-4 register accesses, 70-120 instructions. pico:
  4-8 register accesses (alarm, raw high word, intr, spin lock), list walk, 150-400 instructions.
- **Known ahead:** one compare distance, to hardware (625 µs to 5 ms in Cube); pico and ESP: the next timer's whole
  delay.
- **Reach:** timer to core, timer to pin.
- **Reconfiguration while running:** every event rewrites the compare.
- **Polled form:** none in these sources.
- **Notes:** the same shape as the RTOS tickless timer (facts §2, Zephyr).

### H6 Idle until one alarm at the next deadline, then a short busy wait
For a sleep, firmware arms one hardware alarm a little before the deadline, sleeps, and busy-waits the remainder.
- **Where:** pico-sdk `src/common/pico_time/time.c:465-495` (`sleep_until`: alarm at the deadline minus
  `PICO_TIME_SLEEP_OVERHEAD_ADJUST_US`, WFE until reached, then `busy_wait_until`), `include/pico/time.h:41-43`
  (6 µs). esp-idf `components/esp_pm/pm_impl.c:863-900` (light sleep for the shorter of the expected idle ticks and
  the next timer, waking `LIGHT_SLEEP_EARLY_WAKEUP_US` = 100 µs early, `:77`). stm32cubeu5
  `NU575/Applications/ThreadX/Tx_LowPower/Inc/tx_user.h:275` (ThreadX tickless; H3 on each entry).
- **What firmware and hardware do:** the alarm interrupt ends the sleep; pico's alarm handler also executes SEV
  (`time.c:335-341`) so a waiter on the other core wakes (H17).
- **Rate [E]:** one per sleep call; a blink loop with `sleep_ms(250)` makes 4 /s.
- **Work per event [E]:** alarm handler as H5 (150-400 instructions), plus a busy wait of up to 6 µs of counter reads
  (about 25 reads at 125 MHz [E]).
- **Known ahead:** to hardware, the whole sleep length (milliseconds to the 2^31 µs dummy); to firmware, the same.
- **Reach:** timer to core.
- **Reconfiguration while running:** one alarm write per sleep.
- **Polled form:** pico's `busy_wait_until` is the same wait without the alarm.
- **Notes:** this is the HAL-level tickless idle; with no interrupt controller the WFE in it never ends early.

### H7 One interrupt per received or sent UART item, or per FIFO threshold
The UART interrupts when its data register or FIFO needs service; the handler moves one byte (Cube, NXP) or a FIFO's
worth (ESP) between the UART and a RAM buffer.
- **Where:** stm32cubeu5 `Src/hal_uart.c:2349-2372` (dispatcher reads ISR, CR1, CR3), `:4138-4156` (TX, one byte),
  `:4305-4345` (RX, one byte); example `NU575/Examples/UART/UART_TwoBoards_ComIT/Src/main.c:54,355` (9 600 baud,
  a 90-byte string). mcuxsdk-core `drivers/lpuart/fsl_lpuart.c:2250-2300`. esp-idf
  `components/esp_driver_uart/src/uart.c:66-70` (FIFO-full threshold 120 bytes, timeout 10 symbols, TX empty
  threshold 10), `:1308-1440` (handler). mspm0-sdk `ex/uart_echo_interrupts_standby`.
- **What firmware and hardware do:** the line shifts bits at the baud rate; the UART raises RXNE per byte, or the
  FIFO-full or receive-timeout flag; firmware reads the data and clears flags.
- **Rate [S]:** Cube example 960 bytes/s at 9 600 baud, so 960 interrupts/s during a 90-byte burst (94 ms);
  ESP at 115 200 baud: 11 520 / 120 = 96 FIFO interrupts/s while streaming, plus one timeout per burst; all
  examples' rates.
- **Work per event [S]/[E]:** Cube: 3 status reads, 1 data access, 1-2 control writes at the end, 5-7 handle
  accesses (MA-H1); 50-90 instructions [E]. ESP: per interrupt, status read and clear, then up to 120 FIFO reads;
  300-1 500 instructions [E].
- **Known ahead:** to hardware, one character time ahead once a byte starts (1.04 ms at 9 600 baud, 87 µs at
  115 200); the burst's start is not known.
- **Reach:** UART to core.
- **Reconfiguration while running:** none in the examples read; the baud rate is set once at init.
- **Polled form:** yes, in every project: `HAL_UART_Transmit` polls TXE through `UART_WaitOnFlagUntilTimeout`
  (`NU575/Examples/UART/UART_TwoBoards_ComPolling`; facts §1, pattern A); pico `uart_write_blocking` and
  `uart_read_blocking` (`hardware_uart/include/hardware/uart.h:478-501`); `LPUART_WriteBlocking`
  (`fsl_lpuart.c:1175`); MSPM0 `ex/uart_rw_multibyte_fifo_poll`.
- **Notes:** a receive line rises while its interrupt is already pending only at overrun; the handlers clear ORE
  (`fsl_lpuart.c:2260-2263`).

### H8 UART reception into a circular DMA buffer, reported at half, full, and line idle
The UART requests the DMA per received byte; the DMA writes a circular RAM buffer and interrupts at half and full;
the UART interrupts when the line goes idle after a burst; firmware copies out the new bytes.
- **Where:** stm32cubeu5 `Src/hal_uart_ex.c:888` (`HAL_UARTEx_ReceiveToIdle_DMA`), `Src/hal_uart.c:2515-2580` (idle
  branch reads the DMA's remaining count), `:3794`, `:3869` (DMA complete and half callbacks); example
  `NU575/Examples/UART/UART_ReceptionToIdle_CircularDMA/Src/main.c:320` (115 200 baud), `Inc/main.h:63` (20-byte
  buffer), `Src/main.c:463-505` (callback computes the new range). nrfx `drivers/src/nrfx_uarte.c:1347`
  (ENDRX starts the next RX buffer by a hardware short), `:1722` (receive timeout). mcuxsdk-core
  `fsl_lpuart.c:2273` (idle-line flag).
- **What firmware and hardware do:** UART to DMA with no CPU per byte; the CPU sees half, complete, and idle.
- **Rate [S]:** Cube example while streaming: one event per 10 bytes, 1 152 /s at 115 200 baud, plus one idle event
  per burst; the example's traffic is typed by a person, so its deployed rate is much lower [E].
- **Work per event [E]:** UART idle path: 3 status reads, 1 clear, 1 DMA counter read; DMA path: `HAL_DMA_IRQHandler`
  (H11); callback copies 10 bytes; 120-250 instructions.
- **Known ahead:** half and full are 10 character times ahead once bytes flow; idle is one character time after the
  last byte.
- **Reach:** UART to DMA to core: one received byte reaches 2 blocks.
- **Reconfiguration while running:** none; the DMA list is circular.
- **Polled form:** `HAL_UARTEx_ReceiveToIdle` (`hal_uart_ex.c:691`) polls RXNE and IDLE with a timeout.
- **Notes:** ESP's receive timeout plays the idle role (H7).

### H9 A timer's update event starts an ADC conversion
The timer's update (or zero) event is routed to the ADC's trigger input; each event starts one conversion, and the
result goes to RAM by DMA or waits in a result register.
- **Where:** stm32cubeu5 `NU575/Examples_LL/ADC/ADC_SingleConversion_TriggerTimer_DMA_Init/Src/main.c:86`
  (1 kHz), `:504-517` (prescaler, reload, TRGO on update), `:438` (ADC trigger TIM2 TRGO), `:78,391-395` (64
  results, circular DMA list), `:718-731` (TC callback converts 64 values). mspm0-sdk
  `ex/adc12_triggered_by_timer_event/ti_msp_dl_config.c:127-129` (timer zero event published on a channel), `:165`
  (ADC subscribes), `.syscfg:48` (1.125 s). nrfx `drivers/src/nrfx_saadc.c:598-600` (SAADC's own sample timer).
  mcuxsdk-core `drivers/lpadc/fsl_lpadc.c:513` (trigger configuration), `drivers/trgmux/fsl_trgmux.c:37`,
  `drivers/inputmux/fsl_inputmux.c:172` (routing). pico-sdk `hardware_adc/include/hardware/adc.h:195-210` (ADC's
  own divider sets the interval).
- **What firmware and hardware do:** firmware writes the routing once; afterwards timer, ADC, and DMA run with no CPU
  until the buffer completes (facts §1, pattern H).
- **Rate [S]:** Cube 1 000 conversions/s and 1 000 / 64 = 15.6 DMA interrupts/s; MSPM0 0.9 /s, one conversion then
  stop; pico up to 48 MHz / 96 = 500 000 /s; all examples' rates.
- **Work per event [S]/[E]:** per conversion 0 CPU accesses; per DMA complete: LL handler 2 reads, 1 write, plus 64
  conversions to millivolts, 400-700 instructions [E].
- **Known ahead:** to hardware, one timer period (1 ms); the DMA completion 64 periods ahead.
- **Reach:** one timer event reaches 3 blocks (timer, ADC, DMA), and the core every 64th time.
- **Reconfiguration while running:** none in the examples.
- **Polled form:** `HAL_ADC_PollForConversion` (`Src/hal_adc.c:1756`, used in
  `NU575/Examples/ADC/ADC_DifferentialMode/Src/main.c:112`) polls EOC after a software start; a kernel can poll the
  EOC flag or the DMA's count after a timer start.
- **Notes:** MSPM0 publishes events on numbered channels that any subscriber can read (one publisher to several
  subscribers).

### H10 ADC converting continuously into a circular DMA buffer
The ADC converts back to back; each result is a DMA request; the DMA interrupts at half and full buffer.
- **Where:** stm32cubeu5 `NU575/Examples/ADC/ADC_DMA_Transfer/Src/main.c:236-252` (ADC4, asynchronous clock / 4,
  continuous, 79.5-cycle sampling), `Src/stm32u5xx_hal_msp.c:100` (ADC kernel clock HSI 16 MHz), `Src/main.c:63`
  (32 results), `:303-306` (circular list), `:385-400` (half and complete callbacks); `Src/hal_dma.c:897-1121`
  (`HAL_DMA_IRQHandler`). esp-idf `examples/peripherals/adc/continuous_read/main/continuous_read_main.c:28,103,108`
  (20 kHz, 256-byte frames), `components/soc/esp32c3/include/soc/soc_caps.h:112` (4 bytes per result). mspm0-sdk
  `ex/adc12_max_freq_dma/adc12_max_freq_dma.c:35` (1 024 samples, one DMA block). nrfx `nrfx_saadc.c:650-653` (END
  starts the next buffer by a hardware short). pico-sdk `hardware_adc/include/hardware/adc.h:224` (FIFO request to
  DMA).
- **What firmware and hardware do:** the ADC runs from its own kernel clock; the CPU sees only the half and full
  interrupts.
- **Rate [S]/[E]:** Cube: 4 MHz / (79.5 + 12.5 cycles) = 43 000 results/s [E, the 12.5-cycle conversion is the
  12-bit value of the reference manual], 16 results per interrupt, so about 2 700 interrupts/s. ESP: 20 000 / 64 =
  312 frames/s [S]. MSPM0: one interrupt per 1 024 samples, once.
- **Work per event [S]/[E]:** `HAL_DMA_IRQHandler`: 1-2 global flag reads, about 8 status reads of CSR with their CCR
  enable reads, 1 clear write (facts §1, pattern C: GPDMA CxSR 7); 80-150 instructions plus the callback [E].
- **Known ahead:** to hardware, 16 conversion times (0.37 ms) in Cube; fixed by the ADC's clock and sampling time.
- **Reach:** ADC to DMA per result (2 blocks), to the core per half buffer.
- **Reconfiguration while running:** none.
- **Polled form:** a poll of the DMA's half or complete flag; `HAL_DMA_PollForTransfer` (`hal_dma.c:725`) does it with
  a tick timeout.
- **Notes:** the ADC's rate does not follow the core clock (H2).

### H11 Pin edge interrupt
A pin's edge sets a pending bit in the EXTI or GPIOTE and interrupts; the handler clears it and calls back.
- **Where:** stm32cubeu5 `IOT02A/Examples/GPIO/GPIO_EXTI/Src/main.c:245,264-269` (falling edge, LED toggle),
  `Src/hal_gpio.c:780-794` (rising and falling pending registers); `IOT02A/Examples/RCC/RCC_ClockConfig/Src/main.c:281`
  (edge requests a clock switch, H2). nrfx `drivers/src/nrfx_gpiote.c:1596-1630` (IN and PORT events, collected then
  handled).
- **Rate [E]:** a button, under 10 /s; facts §1 pattern I gives 400 000 /s for encoder edges in other projects.
- **Work per event [S]/[E]:** Cube: 2 reads, 1 write, 20-40 instructions plus the callback; nrfx: one read per
  enabled event plus the latch scan (MA-H22), 60-150 instructions.
- **Known ahead:** not known; an outside edge.
- **Reach:** pin to EXTI to core.
- **Reconfiguration while running:** none.
- **Polled form:** a pin read (`BSP_PB_GetState` in `NU575/Examples/I2C/I2C_TwoBoards_ComDMA_LowPower/Src/main.c:137-149`).
- **Notes:** the EXTI can mark the same edge as an event for the core instead of an interrupt (EMR1,
  `Src/hal_gpio.c:340-352`, `Src/hal_exti.c:234-240`); no Cube project uses it (see [The event input](#the-event-input)).

### H12 One peripheral's event routed to another's task with no CPU
Firmware connects an event of one block to a task (an input action) of another; afterwards hardware fires the task on
each event.
- **Where:** nrfx `drivers/src/nrfx_spim.c:130-160` (a GPIOTE IN event on the SCK pin starts the SPIM's STOP task, a
  workaround for one-byte transfers), `helpers/nrfx_gppi_ppi.c:72-83,255-263` (one channel: two address writes and an
  enable). esp-idf
  `examples/peripherals/analog_comparator/etm_periodic_scan/main/ana_cmpr_etm_periodic_scan_main.c:102-112,172-175`
  (timer alarm re-arms itself and starts a comparator scan; comparator edges set and clear a pin), `.../Kconfig.projbuild:18`
  (50 µs); `examples/peripherals/timer_group/gptimer_capture_hc_sr04/main/gptimer_capture_hc_sr04.c:105-117`
  (pin edge captures the timer). mspm0-sdk `ex/event_input_triggers_output/ti_msp_dl_config.c:74-84` (pin event to
  pin). pico-sdk `hardware_dma/include/hardware/dma.h:1106-1122` (DMA pacing timer X/Y of `clk_sys`), PWM wrap as a
  DMA request (`hardware_pwm/include/hardware/pwm.h:89-91`).
- **Rate [S]:** ESP scan example 20 000 timer events/s, each reaching 2 tasks; nrfx SPIM once per one-byte transfer.
- **Work per event [S]:** 0 CPU accesses; set-up 3-6 register writes once.
- **Known ahead:** timer-sourced: one period, to hardware; pin-sourced: not known.
- **Reach [S]:** 1 to 2 target blocks per event (ESP: alarm to 2 tasks; comparator to pin).
- **Reconfiguration while running:** nrfx enables and frees the connection around each affected transfer
  (`nrfx_spim.c:155-182`).
- **Polled form:** none; the point is that no CPU takes part.
- **Notes:** pico's pacing timer is derived from `clk_sys`, so a clock change (H2) changes the DMA's pace.

### H13 Sleep with WFI until an interrupt, tick stopped or sleep-on-exit
The core sleeps in WFI; an interrupt ends the sleep; firmware stops the tick first, or sets sleep-on-exit so that only
handlers run.
- **Where:** stm32cubeu5 `Src/hal_pwr.c:538-553` (WFI entry), `IOT02A/Examples/PWR/PWR_SLEEP/Src/main.c:121-127`.
  mspm0-sdk `ex/timx_timer_mode_periodic_sleep/timx_timer_mode_periodic_sleep.c:44-50` (sleep-on-exit, then WFI);
  `while (1) { __WFI(); }` ends 880 example files. esp-idf `components/esp_hw_support/cpu.c:52-62`,
  `components/esp_pm/pm_impl.c:1088-1103` (idle wait). mcuxsdk-core `drivers/smc/fsl_smc.c:200-205,301-307`.
- **Rate [E]:** one sleep per wake-up: MSPM0 2 /s, Cube one per button press; ESP one per idle period (100 /s with the
  tick).
- **Work per event [S]:** 1-3 register writes (SCR, SysTick CTRL) per entry.
- **Known ahead:** as the waking source (H4, H6, H11).
- **Reach:** core only.
- **Reconfiguration while running:** none.
- **Polled form:** the Cube default never sleeps (facts §2); a spin on a flag is the polled form.
- **Notes:** a pattern for the NVIC's milestone; with no interrupt controller WFI never ends.

### H14 Sleep with WFE until an interrupt handler sets a flag
The main code loops on a RAM flag with WFE inside; an enabled interrupt wakes the core, the handler runs and sets the
flag, and the loop exits.
- **Where:** mspm0-sdk 472 example files (for example `ex/adc12_triggered_by_timer_event/adc12_triggered_by_timer_event.c:42-50`,
  handler `:64-68`; `ex/adc12_max_freq_dma/adc12_max_freq_dma.c:62-63`); `source/ti/comm_modules/i2c/controller/i2c_comm_controller.c:266,391`.
  stm32cubeu5 `NU575/Examples/I2C/I2C_TwoBoards_ComDMA_LowPower/Src/main.c:206` and
  `NU575/Examples/SPI/SPI_FullDuplex_ComDMA_LowPower_Slave/Src/main.c:146` (Stop 2 by WFE, woken by the I2C STOP or
  SPI end-of-transfer interrupt, enabled at each example's `Src/stm32u5xx_hal_msp.c:127` and `:131`); `Src/hal_pwr_ex.c:702-726`
  (Stop 2 entry). pico-sdk `src/common/pico_time/time.c:520-575` (`best_effort_wfe_or_timeout`), `:485`
  (`sleep_until`).
- **What firmware and hardware do:** Cube's WFE entry executes SEV, WFE, WFE: the SEV sets the event register, the
  first WFE clears it and returns at once, the second sleeps (`hal_pwr.c:554-565` for Sleep, unless
  `PWR_SLEEPENTRY_WFE_NO_EVT_CLEAR`; `hal_pwr.c:619-629` for Stop 0; `hal_pwr_ex.c:671-676,720-725,770-775` for
  Stop 1-3, always clearing). An event that arrived before the SEV is lost by design.
- **Rate [S]/[E]:** once per wait: MSPM0 and Cube examples once per run; pico once per `sleep_ms` or lock wait,
  application-defined [E].
- **Work per event [S]:** SEV, WFE, WFE and 2-3 SCR or PWR writes (Cube); 1 RAM flag read per loop (MSPM0).
- **Known ahead:** as the waking interrupt's source.
- **Reach:** interrupt source to core.
- **Reconfiguration while running:** none.
- **Polled form:** the same loop without WFE is the flag poll.
- **Notes:** case (a) of the event-input check: the event is the interrupt's own wake-up, and the interrupt is taken.

### H15 Sleep with WFE until a peripheral's event, with no interrupt
The core starts a coprocessor operation, then loops: WFE, then read the busy bit; the coprocessor's completion drives
the core's event input, with its interrupt never enabled.
- **Where:** mcuxsdk-core `drivers/powerquad/fsl_powerquad_basic.c:64-67` (`PQ_Init` writes EVENTEN: "event used for
  WFE", for completion and the error kinds), `drivers/powerquad/fsl_powerquad.h:1772-1779` (`PQ_WaitDone`: WFE while
  CONTROL's busy bit is set), `drivers/powerquad/fsl_powerquad_cmsis.c:236` and 40 other calls (each CMSIS-DSP
  replacement: FFT, matrix, filter). `drivers/cau3/fsl_cau3.c:838-848` (CAU3 completion by event, chosen by the
  caller's `kCAU3_TaskDoneEvent`, `fsl_cau3.h:86`; the driver's own calls choose polling, `fsl_cau3.c:1214-1243`).
- **What firmware and hardware do:** the PowerQuad (LPC55S6x) sets its event output when an operation ends; the event
  sets the core's event register and ends WFE. No NVIC interrupt is pending or taken.
- **Rate [E]:** one per DSP operation; an audio or sensor pipeline calling a 256-point FFT per 16 ms frame makes
  62 /s; batch use thousands per second. No example is in the pinned tree.
- **Work per event [S]:** 1 register read (CONTROL) per wake, 4-6 instructions per loop pass.
- **Known ahead:** to hardware, the operation's length (fixed by its size); firmware does not compute it.
- **Reach:** coprocessor to core.
- **Reconfiguration while running:** none.
- **Polled form:** yes: the same loop without WFE (CAU3's poll option, `fsl_cau3.c:824-836`, is that form).
- **Notes:** case (c) of the event-input check, the only one in the six projects.

### H16 WFE and SEV between cores and around lock release
One core executes SEV after writing a FIFO or releasing a lock; the other core waits in WFE and re-checks its
condition after each wake.
- **Where:** pico-sdk `src/rp2_common/pico_multicore/include/pico/multicore.h:185-197` (push: write the FIFO, then
  SEV), `:236-243` (pop: WFE while the FIFO is empty), `multicore.c:60,214,243,322`; `src/common/pico_sync/include/pico/lock_core.h:160-173`
  (wait: unlock, WFE to consume the unlock's own event, then WFE again unless notified), `:200-216` (notify:
  increment a counter, unlock, SEV); `src/common/pico_sync/lock_core.c:13-40` (on RP2350 each exclusive store's
  monitor change also sets the event register); `src/common/pico_time/time.c:335-341` (alarm handler SEV for the
  other core); `src/rp2_common/pico_flash/flash.c:126-161`, `pico_clib_interface/cxa_guard.c:36-67`.
- **Rate [E]:** one per message, mutex hand-over, or semaphore release; application-defined.
- **Work per event [S]/[E]:** push: 1 status poll, 1 FIFO write, SEV; pop: 1 status read per wake, 1 FIFO read;
  lock paths 20-60 instructions.
- **Known ahead:** not known; another core's decision.
- **Reach:** core to core.
- **Reconfiguration while running:** none.
- **Polled form:** the loops without WFE (`tight_loop_contents`).
- **Notes:** case (d). RP2350's monitor events mean a WFE right after a lock release returns at once; the SDK adds a
  counter so a waiter tells its own event from a notification (`lock_core.c:36-40`).

### H17 Clock trees that keep a peripheral's rate independent of the core
Not an event pattern but a fact every pattern above depends on: the HALs put timers, UARTs, and ADCs on clocks that the
core clock's changes do not reach.
- **Where:** stm32cubeu5 `NU575/Examples/ADC/ADC_DMA_Transfer/Src/stm32u5xx_hal_msp.c:100` (ADC on HSI),
  `NU575/Examples/LPTIM/LPTIM_PWM_LSE/Src/main.c:291-293` (LPTIM on LSE, period 100 counts: 327.68 Hz PWM), UART
  clock source chosen in `Src/hal_uart.c:3220-3290`. pico-sdk `clocks.c:380-425`, `runtime_init_clocks.c:20-29`.
  esp-idf `port_systick.c:103` (systimer on XTAL on RISC-V parts).
- **Rate:** none of its own; it bounds H2's reach.
- **Reach:** 0 blocks per core clock change for these peripherals.
- **Notes:** listed so that the report can weigh H2's reach against it.

## Each project's steady state
Shares are rate x work per event over the program's sum, all [E]; the work includes the 12-cycle exception entry and
return as 25 instructions' worth.
- **stm32cubeu5, `NU575/Examples/ADC/ADC_DMA_Transfer`:** H1 1 000 /s x 35 = 35 000; H10 2 700 /s x 150 = 405 000.
  Shares: H1 0.08, H10 0.92. In `UART_TwoBoards_ComIT` while sending: H1 0.03, H7 0.97; idle between bursts: H1 1.0.
- **mcuxsdk-core (drivers only, no examples in the tree):** an LPUART receiver at 115 200 baud by interrupt (H7,
  11 520 /s x 80) with a 1 kHz PIT or CTIMER (H4, 1 000 x 50) and a PowerQuad FFT per 16 ms frame (H15, 62 /s x
  about 20 loop passes x 5): H7 0.93, H4 0.07, H15 below 0.01.
- **nrfx (drivers only):** SAADC at 10 kHz into 100-sample buffers (H10, 100 /s x 175), UARTE receiving at 115 200
  baud into 64-byte buffers (H8, 180 /s x 225), an RTC compare at 32 Hz (H5, 32 x 175): H8 0.65, H10 0.28, H5 0.09.
- **pico-sdk, a blink loop with `sleep_ms(250)` and a 20-byte message per pass over a polled UART:** H6 4 /s x 400;
  H7 polled 80 bytes/s x 12: H6 0.62, H7 0.38.
- **esp-idf, a FreeRTOS application with dynamic frequency scaling and the UART driver at low traffic:** H1 100 /s x
  300 = 30 000; H2 200 /s x 600 = 120 000; H7 10 /s x 500 = 5 000: H1 0.19, H2 0.77, H7 0.03 (sum 0.99, rounding).
- **mspm0-sdk, `ex/timx_timer_mode_periodic_sleep`:** H4 alone (2 /s x 40), sleep-on-exit between (H13, no work):
  H4 1.0. In `ex/adc12_triggered_by_timer_event`: H9 and H14 once each, no steady state.

## The event input
The question: does firmware sleep in WFE until an event from another block with no interrupt taken?
- **Case (a), WFE woken by an interrupt that is then taken:** common. MSPM0's examples wait this way in 472 files
  (H14); Cube's two Stop 2 examples by WFE are woken by enabled I2C and SPI interrupts
  (`NU575/Examples/I2C/I2C_TwoBoards_ComDMA_LowPower/Src/main.c:206`,
  `NU575/Examples/SPI/SPI_FullDuplex_ComDMA_LowPower_Slave/Src/main.c:146`), once per run; pico's
  `best_effort_wfe_or_timeout` and `sleep_until` are woken by the alarm interrupt (`time.c:485,558,570`), once per
  sleep.
- **Case (b), WFE with SEVONPEND and the interrupt pending but not taken:** none. Cube has
  `HAL_PWR_EnableSEVOnPend` (`Src/hal_pwr.c:700-704`) and MSPM0 `DL_SYSCTL_enableEventOnPend`
  (`dl_sysctl_mspm0g1x0x_g3x0x.h:926-929`), but no project file calls either; nrfx at this version has no SEVONPEND
  use and no WFE idle (its only WFE is the debug fallback after System OFF, `hal/nrf_power.h:1408-1419`,
  `hal/nrf_regulators.h:566-584`).
- **Case (c), WFE woken by an event-only source:** one project. MCUXpresso's PowerQuad driver enables the
  coprocessor's event output for WFE and waits in WFE for every operation (H15,
  `fsl_powerquad_basic.c:64-67`, `fsl_powerquad.h:1772-1779`, 41 call sites); CAU3 offers the same as an option. On
  STM32, EXTI event mode is supported by the HAL (`GPIO_MODE_EVT_*`, `Inc/stm32u5xx_hal_gpio.h:136-140`; EMR1 at
  `Src/hal_gpio.c:340-352`; `EXTI_MODE_EVENT` at `Src/hal_exti.c:234-240`), but no file in `Projects/`,
  `Middlewares/`, `Utilities/`, or `Drivers/BSP/` uses it, nor `PWR_SLEEPENTRY_WFE`.
- **Case (d), WFE and SEV between cores or between a handler and a thread:** pico-sdk only (H16): the multicore FIFO,
  every lock wait and notify, the alarm handler's SEV, and on RP2350 the exclusive monitor's events.
- **Cube's `HAL_PWR_EnterSLEEPMode(..., PWR_SLEEPENTRY_WFE)`** (`Src/hal_pwr.c:538-566`): clears SLEEPDEEP, then SEV
  and WFE to empty the event register, then WFE to sleep; `PWR_SLEEPENTRY_WFE_NO_EVT_CLEAR` skips the clearing pair.
  Stop 1-3 by WFE always clear (`hal_pwr_ex.c:671-676`).
- **Answer:** in these HALs, a WFE ended by another block's event with no interrupt occurs in one driver (NXP
  PowerQuad), on a chip other than the U585, at a rate per DSP operation; the U585's EXTI event mode is supported and
  unused. As a count across kinds it does not reach two projects.

## Properties that distinguish these programs
- **Rates:** from about 1 /s (timer examples) through 1 000 /s (Cube's tick, a timer-paced ADC) and 3 000 /s (Cube's
  compare toggling) to 20 000 /s (ESP's timer-to-comparator link) and 43 000 /s ADC results handled by DMA alone.
  The CPU-visible rate is the hardware rate divided by a buffer (16 to 64 results, 10 to 120 bytes).
- **How far ahead an instant is known:** to hardware a period or a compare distance (H1, H4, H5, H9, H10), a whole
  sleep (H6), or an operation's length (H15); not known for pin edges, received bytes' first edge, and other cores
  (H7, H11, H16).
- **Reach:** a timer event reaches 1 block (core) to 3 (timer, ADC, DMA); a link reaches 1-2 tasks (H12); a core
  clock change reaches 1-2 blocks because peripherals sit on clocks of their own (H2, H17).
- **Reconfiguration while running:** per event for compares and alarms (H5, H6); per low-power cycle for clocks (H3)
  and ESP's frequency scaling (H2); per button press for a timer's reload or the clock source (H4, H2 examples);
  otherwise set once at start-up.
- **Polled forms that need no interrupt:** UART transmit and receive (H7), ADC end of conversion (H9), DMA flags
  (H10), pico's counter busy wait (H1, H6), the coprocessor's busy bit (H15), the core-to-core FIFO (H16). Cube's
  `HAL_Delay` and every HAL timeout need the tick interrupt.

## Not read, or left out
- NXP device files (`devices/*/drivers/fsl_clock.c`, `fsl_power.c`): outside `drivers/`; the clock change's reach on
  NXP is from the driver APIs only. No NXP examples are in the pinned tree.
- nrfx has no examples; the PPI and DPPI drivers proper (`nrfx_ppi.c`, `nrfx_dppi.c`) are folded into `helpers/` at
  this version; Zephyr's and the nRF MDK's idle code, where nRF's SEVONPEND idiom lives, are other suites.
- pico-examples and ESP-IDF's FreeRTOS port's idle path in full; ESP's light-sleep internals (`esp_sleep`).
- Cube's LPBAM applications (Stop 2 by WFI with DMA chains, facts §2) beyond their entry line; Cube's other boards'
  examples beyond the WFE and event-mode search.
- No weight here is [M].

## Subsystems read beyond memory-access's
- **stm32cubeu5** (`uses`: `Projects/B-U585I-IOT02A`): `Drivers/STM32U5xx_HAL_Driver`, `Projects/NUCLEO-U575ZI-Q`.
- **mcuxsdk-core** (`uses`: `drivers`): none.
- **nrfx** (`uses`: `drivers`): `hal`, `helpers`.
- **pico-sdk** (`uses`: `src/rp2_common/hardware_*`): `src/common/pico_time`, `src/common/pico_sync`,
  `src/rp2_common/pico_multicore`, `src/rp2_common/pico_runtime_init`, `src/rp2_common/pico_flash`,
  `src/rp2_common/pico_clib_interface`.
- **esp-idf** (`uses`: `components/hal`, `components/esp_hw_support`): `components/esp_pm`,
  `components/esp_driver_uart`, `components/esp_adc`, `components/esp_timer`, `components/freertos`,
  `examples/peripherals`.
- **mspm0-sdk** (`uses`: `source/ti/driverlib`): `examples/nortos/LP_MSPM0G3507/driverlib`,
  `source/ti/comm_modules`.
