# Study: rtos

Status: reader's notes, input to the report.

Read only, nothing built or run. Paths are relative to each project's root at the commit given (Zephyr's root is the
`zephyr/` directory of its cache tree). The fact base is [facts/firmware.md](../../../facts/firmware.md), cited as
"facts §n"; memory-access's reader note on the same projects is
[memory-access/study/rtos.md](../../memory-access/study/rtos.md), cited as "MA R<n>". Clock figures assume the
B-U585I-IOT02A's 160 MHz system clock (Zephyr `boards/st/b_u585i_iot02a/b_u585i_iot02a-common.dtsi:79-81`, NuttX
`boards/arm/stm32u5/b-u585i-iot02a/include/board.h:46`) unless a line says otherwise.

| Suite | Commit | Subsystems read |
|---|---|---|
| freertos-kernel | 89592801dd8b73329a7583719b7e3567b50910e5 (V11.3.3) | `tasks.c` (tick, idle task, expected idle time, `vTaskStepTick`), `timers.c` (timer task), `include/FreeRTOS.h`, `portable/GCC/ARM_CM33_NTZ/non_secure/{port.c,portasm.c,portmacro.h,portmacrocommon.h}` |
| threadx | b2868c3d2849aab95d04cedcf8885d3f81798c86 (v6.5.2.202603b) | `ports/cortex_m33/gnu/src/{tx_timer_interrupt.S,tx_thread_schedule.S}`, `ports/cortex_m33/gnu/example_build/tx_initialize_low_level.S`, `common/inc/tx_api.h`, `utility/low_power/tx_low_power.c` |
| nuttx | 2b5c0de5e933281c209f954a63b99cf10c132346 (13.1.0) | `arch/arm/src/stm32u5/`, `arch/arm/src/common/stm32/` (U5's `*_m33_*` timer ISR, idle, serial, EXTI; the legacy `*_m3m4_*` idle and PM), `arch/arm/src/armv8-m/arm_systick.c`, `sched/sched/sched_processtick.c`, `sched/wdog/`, `sched/Kconfig`, `sched/clock/clock_delay.c`, `drivers/serial/serial_io.c`, `boards/arm/stm32u5/b-u585i-iot02a/`, `boards/arm/common/stm32/src/` |
| zephyr | dccb09599635bdff17633fa7e9dab014b91dce90 (v4.4.2) | `kernel/{timeout.c,idle.c,timer.c,busy_wait.c,Kconfig}`, `drivers/timer/{cortex_m_systick.c,stm32_lptim_timer.c}`, `arch/arm/core/cortex_m/cpu_idle.c`, `subsys/pm/pm.c`, `soc/st/stm32/{Kconfig.defconfig,stm32u5x/power.c,common/poweroff_common.c}`, `drivers/serial/uart_stm32.c`, `drivers/adc/{adc_stm32.c,adc_context.h}`, `drivers/clock_control/clock_stm32_ll_u5.c`, `drivers/interrupt_controller/{intc_exti_stm32.c,intc_gpio_stm32.c}`, `drivers/gpio/gpio_stm32.c`, `drivers/entropy/entropy_stm32.c`, `drivers/spi/spi_context.h`, `dts/arm/st/u5/stm32u5.dtsi`, `boards/st/b_u585i_iot02a/` |
| embassy | abf0a528ba34f8d4ef38c4c2539e333453395500 | `embassy-executor/src/platform/cortex_m.rs`, `embassy-stm32/src/{executor.rs,low_power.rs,time_driver/,exti/mod.rs,usart/,adc/{mod,v3,ringbuffered}.rs,timer/ringbuffered.rs,rcc/mod.rs}`, `embassy-stm32/build.rs`, `embassy-time/src/delay.rs`, `embassy-time-driver/`, `embassy-mcxa/src/{clocks/sleep.rs,clocks/operator.rs,executor.rs}`, `tests/stm32/` |

## Patterns

### R1 Periodic kernel tick from SysTick
SysTick reloads at a fixed period and its interrupt advances the kernel's tick count, checks the head of the wake-up
list, and counts down the running task's time slice.
- **Where:** freertos-kernel `portable/GCC/ARM_CM33_NTZ/non_secure/port.c:847-872` (set-up), `:1077-1101` (handler),
  `tasks.c:4831-5070` (`xTaskIncrementTick`); threadx `ports/cortex_m33/gnu/example_build/tx_initialize_low_level.S:28-29,97-105`,
  `ports/cortex_m33/gnu/src/tx_timer_interrupt.S:71-160`; nuttx
  `arch/arm/src/common/stm32/stm32_timerisr_m33_v1.c:54,77-82,98-122`, `sched/sched/sched_processtick.c:169-200`.
- **What firmware and hardware do:** firmware writes LOAD once at start-up (FreeRTOS `port.c:870`, NuttX `:111`);
  SysTick counts down from the core clock and raises its exception at every wrap. The handler touches no register of
  SysTick (COUNTFLAG is not read); FreeRTOS writes ICSR's PendSV bit when a task of higher priority wakes
  (`port.c:1093`).
- **Rate [S]/[E]:** ThreadX 100 /s (`TX_TIMER_TICKS_PER_SECOND` default, `common/inc/tx_api.h:271-272`; the example
  port divides a 6 MHz clock by 100, `tx_initialize_low_level.S:28-29`) [S]; NuttX 100 /s (`USEC_PER_TICK` default
  10 000 µs without tickless, `sched/Kconfig:102-105`; the board's nsh configuration keeps it) [S]; FreeRTOS: the
  kernel has no default, `configTICK_RATE_HZ` is the application's; 1 000 /s is the usual demo value [E].
- **Work per event [S]/[E]:** ThreadX: about 20-30 instructions and 0 register accesses when nothing expires,
  counted from `tx_timer_interrupt.S:76-125` (clock increment, time-slice decrement, one wheel-slot load,
  `_tx_timer_expired` test). FreeRTOS: BASEPRI set and restore (`portasm.c:255-280`) plus the no-wake path of
  `xTaskIncrementTick`, about 30-50 instructions [E], 0 register accesses, 1 ICSR write when a switch follows. NuttX:
  the full context save on every interrupt (MA R7), `arm_doirq`, then wall time, a critical section, the round-robin
  check, `hrtimer_process`, and `wd_timer` (`sched_processtick.c:169-200`), about 200-400 instructions [E], 0
  register accesses.
- **Known ahead:** each instant is a fixed multiple of the period from start-up; the next is known one period ahead
  by firmware and exactly by the hardware.
- **Reach:** one block, SysTick; a clock change would change the period (none in these ports at run time).
- **Reconfiguration while running:** none.
- **Polled form:** ThreadX's idle loop without `TX_ENABLE_WFI` spins reading `_tx_thread_execute_ptr` with
  interrupts toggled (`tx_thread_schedule.S:252-321`), so ticks arrive as interrupts during a RAM poll; NuttX
  `up_udelay` counts a calibrated loop (`sched/clock/clock_delay.c:59-81`, `CONFIG_BOARD_LOOPSPERMSEC=4230` in the
  board's nsh defconfig).
- **Notes:** FreeRTOS time slicing requests a switch on every tick while another task of equal priority is ready
  (`tasks.c:4967-4975`); NuttX's round-robin interval is 200 ms in the board configuration (`CONFIG_RR_INTERVAL=200`).

### R2 One-shot SysTick, LOAD rewritten to the next timeout
In a tickless kernel firmware rewrites SysTick's LOAD so that the next wrap falls on the earliest timeout, clamped to
the 24-bit counter; the interrupt announces the elapsed ticks and firmware writes LOAD again.
- **Where:** zephyr `drivers/timer/cortex_m_systick.c:17,37-39` (clamp), `:296-342` (`elapsed`), `:349-409` (ISR),
  `:412-537` (`sys_clock_set_timeout`), `kernel/timeout.c:73-86,88-145,223-277`; freertos-kernel
  `portable/GCC/ARM_CM33_NTZ/non_secure/port.c:628-843` (`vPortSuppressTicksAndSleep`, only with
  `configUSE_TICKLESS_IDLE=1`, default 0 in `include/FreeRTOS.h:2739-2740`), `tasks.c:5985-6010`, `:4665-4701`.
- **What firmware and hardware do:** Zephyr: on every change of the earliest timeout and after every announcement
  firmware reads VAL, CTRL, and VAL (COUNTFLAG and wrap race, `:298-320`), reads VAL twice more, writes LOAD and
  VAL (`:497-530`); the wrap raises the exception, whose handler reads VAL, CTRL, VAL again and calls
  `sys_clock_announce`, which runs the expired timeouts and programs the next (`timeout.c:264`). FreeRTOS: the idle
  task, when the next unblock is 2 or more ticks away (`FreeRTOS.h:2731-2732`), stops SysTick, reads VAL and ICSR,
  writes LOAD for the whole idle span, clears VAL, restarts, sleeps, then reads CTRL and VAL to find how far it got,
  rewrites LOAD twice, and steps the tick count by the ticks slept (`port.c:659-835`, `tasks.c:4665-4701`).
- **Rate [S]/[E]:** Zephyr on the board without `CONFIG_PM`: 10 000 ticks /s (`kernel/Kconfig:826-830`, tickless
  default; `soc/st/stm32/Kconfig.defconfig:77-79` lowers it only under 32 MHz), but interrupts come only at timeouts:
  the rate is the application's timeout rate, with a floor of 1 per 104.7 ms (9.6 /s) when no timeout is pending
  (`MAX_TICKS` = 16 777 215 / 16 000 - 1 = 1 047 ticks, `:37`, since `next_timeout` returns `INT_MAX`,
  `include/zephyr/drivers/timer/system_timer.h:26-27`) [S]. The corpus's timer tests run at 10 000 ticks /s
  (facts §2); their timeout rate needs [M]; 100-1 000 /s [E]. FreeRTOS: one entry per idle period of 2 or more ticks,
  at most tick rate / 2 [S], clamp `0xFFFFFF / (SysTick Hz / tick Hz)`, 104 ticks at 160 MHz and 1 kHz
  (`port.c:852-853`) [S].
- **Work per event [S]/[E]:** Zephyr per expiry: about 10-11 SysTick accesses (3-4 in the ISR's `elapsed`, 7 in
  `sys_clock_set_timeout`) [S], 250-600 instructions with one timeout's callback [E]. FreeRTOS per idle entry: 14-16
  SysTick and ICSR accesses [S], 150-250 instructions [E].
- **Known ahead:** the next expiry is known to firmware from the head of the sorted timeout list (`timeout.c:73-86`)
  as soon as a timeout is added; the hardware knows it once LOAD is written, at most 104.7 ms ahead, so a longer wait
  takes several intermediate wraps.
- **Reach:** SysTick alone; every timeout of the kernel (thread sleeps, `k_timer`, the ADC's sampling timer in R14)
  goes through it.
- **Reconfiguration while running:** LOAD and VAL are written on every expiry and on every add or abort that changes
  the earliest timeout (`timeout.c:133-140,151-160`); in a tickless kernel that is the dominant register write.
- **Polled form:** Zephyr `k_busy_wait` reads the same counter in a loop (R18).
- **Notes:** Zephyr rescales SysTick at a clock change (R8). With `CONFIG_PM` the U5 uses R3 instead.

### R3 Low-power timer one-shot on the 32.768 kHz LSE
A 16-bit LPTIM clocked from LSE keeps time through Stop modes; firmware writes its autoreload or compare to the next
timeout, and the write is acknowledged by the timer only after a few cycles of its own slow clock.
- **Where:** zephyr `drivers/timer/stm32_lptim_timer.c:53-56` (range), `:226-268` (ISR), `:270-303` (write and
  counter read), `:305-443` (`sys_clock_set_timeout`), enabled by `boards/st/b_u585i_iot02a/b_u585i_iot02a-common.dtsi:88-92`
  and `drivers/timer/Kconfig.stm32_lptim:9-15` (needs `CONFIG_PM`); embassy
  `embassy-stm32/src/time_driver/lptim.rs:82-98` (compare write), `:237-256` (ISR), `:207-225` (autonomous mode).
- **What firmware and hardware do:** Zephyr reads the counter until two reads agree (`:288-303`), reads ARR and
  ISR, computes the next ARR on the tick grid, clears ARROK, and writes ARR (`:270-286`); the timer raises ARROK when
  the write lands, and the ISR writes a pending second value if one queued (`:233-242`); ARRM (counter reached ARR)
  raises the interrupt that announces the ticks (`:245-267`). Firmware gates the LPTIM's bus clock off when no
  timeout is pending and on again for the next (`:376,385`). Embassy writes CCR and busy-waits for CMPOK
  (`lptim.rs:93-97`).
- **Rate [S]/[E]:** Zephyr ticks: 4 096 /s with LSE and prescaler 1 (`soc/st/stm32/Kconfig.defconfig:84-90`) [S];
  interrupts: 2 per timeout (ARRM, then ARROK of the next ARR write), floor 1 per 2 s with nothing pending
  (0xFFFF / 32 768, `:53-54`) [S]. Embassy: only where the `_lp-time-driver` is chosen; the U585 tests use a TIM
  (R4) [S].
- **Work per event [S]/[E]:** Zephyr: ISR 6-8 LPTIM accesses, set-up 6-9 (two or more counter reads, ARR, ISR, ICR,
  ARR) [S], 200-400 instructions [E]. Embassy: one CCR write and a CMPOK poll that lasts 2-3 LSE cycles, 61-92 µs,
  about 10 000-15 000 core cycles at 160 MHz, so hundreds to thousands of ISR reads per alarm [E].
- **Known ahead:** as R2, at most 2 s ahead at prescaler 1 (256 s at 128).
- **Reach:** the LPTIM and its kernel clock (LSE); RCC's autonomous-mode bits keep it running in Stop
  (`lptim.rs:207-225`).
- **Reconfiguration while running:** ARR per timeout, plus a clock enable and disable per idle with nothing pending.
- **Polled form:** Embassy's CMPOK wait and Zephyr's read-until-equal counter loop are polls of this block.
- **Notes:** the 32.768 kHz kernel clock is the one block in these projects that runs on a clock of its own for time
  keeping; the counter read crosses clock domains, hence the double read.

### R4 Free-running timer, half-period interrupts, and one compare for the next alarm
A general-purpose timer counts at the tick rate from reset; an interrupt at the wrap and one at the half-way compare
extend it to 64 bits in RAM, and a second compare channel, enabled only when the alarm is within three quarters of a
wrap, fires at the next alarm.
- **Where:** embassy `embassy-stm32/src/time_driver/tim.rs:83-90` (constants), `:147-190` (set-up), `:194-221`
  (ISR), `:224-249` (`next_period`), `:253-293` (`set_alarm`), `:370-375` (`now`), `embassy-stm32/build.rs:370-410`
  (timer choice).
- **What firmware and hardware do:** the ISR reads SR and DIER, writes SR's complement, and on the wrap or the
  half-way compare increments the period count and enables the alarm compare if due; on the alarm it takes the
  next expiry from the queue and writes CCR, then reads CNT twice to close the race (`:262-289`).
- **Rate [S]/[E]:** the U585 tests select TIM5, a 32-bit timer (`build.rs:383-410`), at 131 072 ticks /s
  (`tests/stm32/Cargo.toml:134`): half-period interrupts every 2^31 ticks, 16 384 s, so none in a test [S]; alarms
  at the tasks' timer rate (100 ms in `tests/stm32/src/bin/timer.rs:23`, 0-1 ms in
  `usart_rx_ringbuffered.rs:82,143`) [S]. A 16-bit timer at the default 1 MHz
  (`embassy-time-driver/Cargo.toml:31`) takes 30.5 half-period interrupts /s [S].
- **Work per event [S]/[E]:** 3-4 timer accesses for a period interrupt; 6-9 for an alarm (SR, DIER, CCR, two or
  three DIER writes, two CNT reads) [S]; 60-200 instructions plus the queue walk (MA R4) [E].
- **Known ahead:** the alarm is written to CCR when it becomes the earliest, but armed only within 3 x 2^(bits-2)
  ticks (49.2 ms for 16 bits at 1 MHz); the half-period instants are known from reset.
- **Reach:** the timer alone; `rcc::reinit` (R8) does not reprogram the prescaler.
- **Reconfiguration while running:** CCR and DIER per alarm; the 16-bit form toggles DIER per half period.
- **Polled form:** `embassy_time::block_for` spins on `Instant::now()` (`embassy-time/src/delay.rs:14-17`), which
  reads CNT (R18).

### R5 Sleep with interrupts masked, the wake-up interrupt taken after unmasking
The idle code masks interrupts with PRIMASK, runs `WFI`, and unmasks; the pending interrupt wakes the core but runs
only at the unmask, so firmware can check state and reprogram the timer between the wake and the handler.
- **Where:** zephyr `arch/arm/core/cortex_m/cpu_idle.c:60-108` (`arch_cpu_idle`: PRIMASK set, BASEPRI 0, `WFI`),
  `kernel/idle.c:30-75`; freertos-kernel `port.c:641-724` (`cpsid`, `WFI` at `:712-714`, `cpsie` at `:722`);
  threadx `tx_thread_schedule.S:259-305` (`TX_ENABLE_WFI`; with `TX_PORT_USE_BASEPRI` PRIMASK set and BASEPRI 0 around
  `WFI`); embassy `embassy-stm32/src/executor.rs:137-160` with `low_power.rs:444-463` (`WFI` inside a critical
  section, PRIMASK by `critical-section-single-core`, `tests/stm32/Cargo.toml:156`). NuttX's U5 idle runs a plain
  `WFI` with interrupts enabled (`arch/arm/src/common/stm32/stm32_idle_m33_v1.c:79-101`).
- **What firmware and hardware do:** the core sleeps until an interrupt pends; PRIMASK keeps it from being taken,
  so the core resumes after `WFI`, firmware runs its post-sleep code (FreeRTOS's SysTick bookkeeping, Embassy's
  `on_wakeup`), and the handler runs at the unmask.
- **Rate [S]/[E]:** once per idle period, so the sum of all interrupt rates while the system is otherwise idle:
  R1's or R2's rate plus the I/O interrupts; Zephyr's floor 9.6 /s (R2).
- **Work per event [S]/[E]:** 6-12 instructions around the `WFI` [S]; 0 register accesses in Zephyr and ThreadX, the
  FreeRTOS post-sleep accesses of R2, and Embassy's PWR and SCB accesses of R8 when it stops.
- **Known ahead:** the wake-up is the timer's next instant (R1-R4) or an unannounced I/O interrupt.
- **Reach:** the core and whichever block raised the interrupt.
- **Reconfiguration while running:** none of a block; SCB's SLEEPDEEP is set or cleared per idle in Embassy and
  Zephyr with PM (`low_power.rs:401-427`, `soc/st/stm32/stm32u5x/power.c:104`).
- **Polled form:** none.
- **Notes:** every wake-up here is an interrupt line rising while masked: 100 % of idle wake-ups pend before they are
  taken.

### R6 Executor idle in `WFE`, the waker's `SEV` as the work flag
The thread-mode executor polls its ready tasks, then runs `WFE`; any waker, in an interrupt handler or in another
task, executes `SEV`, so a wake that happens during the poll makes the next `WFE` return at once.
- **Where:** embassy `embassy-executor/src/platform/cortex_m.rs:8-20` (pender: `SEV` for the thread executor),
  `:107-117` (poll, then `WFE`).
- **What firmware and hardware do:** an interrupt wakes the core from `WFE` and is taken (interrupts are not masked);
  its handler wakes a task, whose waker sets the event register with `SEV`; after the handler the loop polls and
  the next `WFE` clears the event register and returns at once, then the loop sleeps on the second `WFE`. A task
  that wakes another task in thread mode sets the event register with no interrupt at all.
- **Rate [S]/[E]:** one `WFE` per poll round; `SEV` per wake: the interrupt rate plus the task-to-task wake rate
  (channel sends, MA R1) [E].
- **Work per event [S]/[E]:** 1 instruction for `SEV`, the poll loop 20-60 instructions per round with no task ready
  [E]; 0 register accesses.
- **Known ahead:** a timer wake is known to the time driver (R4); a task-to-task wake is known to the core only.
- **Reach:** the core's event register.
- **Reconfiguration while running:** none.
- **Polled form:** the poll round itself.
- **Notes:** the STM32 low-power executor replaces it with R5 and a RAM work flag (`embassy-stm32/src/executor.rs:39-52,145-154`);
  the U585 tests use the plain executor unless they enable `low-power`.

### R7 `WFE` with SEVONPEND while the interrupt is masked or disabled
Firmware sets SCR.SEVONPEND, then waits in `WFE` while the interrupt it waits for cannot be taken (PRIMASK set, or
the line disabled in the NVIC); the line's pending transition sets the event register and ends the `WFE`, and the
handler runs only later, or never.
- **Where:** zephyr `arch/arm/core/cortex_m/cpu_idle.c:22-28` (SEVONPEND set once at boot), `:112-145`
  (`arch_cpu_atomic_idle`: PRIMASK set, BASEPRI 0, `WFE`), called from `kernel/timer.c:315-340`
  (`k_timer_status_sync` only without `CONFIG_MULTITHREADING`) and `drivers/spi/spi_context.h:223-232` (slave mode
  without multithreading); zephyr `drivers/entropy/entropy_stm32.c:461-498` (RNG's NVIC line disabled,
  `:444-446,807-814`, pending bit cleared, then `WFE`, `SEV`, `WFE` until DRDY); embassy
  `embassy-mcxa/src/clocks/sleep.rs:27-47` with `clocks/operator.rs:1553-1557` (NXP MCX-A deep sleep, `WFE` inside a
  critical section, SEVONPEND set), called from `embassy-mcxa/src/executor.rs:157`.
- **What firmware and hardware do:** the RNG or the timer raises its interrupt line; the NVIC marks it pending; with
  SEVONPEND the pending transition sets the event register and the core leaves `WFE`. Zephyr's RNG path clears the
  pending bit and reads DR with the interrupt never taken; the atomic idle takes it at the unmask.
- **Rate [S]/[E]:** rare in these images: the RNG path runs only for `entropy_get_entropy_isr` with
  `ENTROPY_BUSYWAIT` (`entropy_stm32.c:794-798`), a few RNG words per call, each about 50-100 µs [E]; the atomic idle
  only in single-thread builds; the MCX-A path per idle on that chip, not on the U585.
- **Work per event [S]/[E]:** RNG: 1 NVIC ICPR write, 1-2 RNG SR reads, 1 DR read per word [S], 20-40 instructions
  [E].
- **Known ahead:** not known to firmware; the RNG's ready time is the peripheral's.
- **Reach:** one peripheral's line and the core's event input.
- **Reconfiguration while running:** the RNG's NVIC enable is cleared for the wait and restored after.
- **Polled form:** the same loop polls DRDY between `WFE`s (`entropy_stm32.c:470-471`).
- **Notes:** the `SEV`, `WFE` pair clears a stale event before sleeping. Zephyr's `poweroff_common.c:48-64` runs
  `SEV`, `WFE`, `WFE` with SEVONPEND cleared to enter a final low-power state, once.

### R8 Stop-mode entry and a full clock-tree restore on every wake
Idle enters a Stop mode when the next timeout is far enough; Stop stops the PLLs and HSE, so on every wake firmware
re-runs the start-up clock configuration: PLL set-up, voltage scaling, and the wait for each ready flag.
- **Where:** zephyr `subsys/pm/pm.c:175-235`, `soc/st/stm32/stm32u5x/power.c:40-109,111-147` (`pm_state_set`, then
  `stm32_clock_control_init` in `pm_state_exit_post_ops`), `drivers/clock_control/clock_stm32_ll_u5.c:453-541,563-641,897-955`,
  `dts/arm/st/u5/stm32u5.dtsi:42,50-79` (Stop 0/1/2 at 100, 500, 900 µs minimum residency); embassy
  `embassy-stm32/src/low_power.rs:257-275` (`exit_stop`: `rcc::reinit_saved`, and the GPTIM time driver re-set-up
  after Stop 2), `:399-430`.
- **What firmware and hardware do:** firmware writes PWR's low-power mode and SCB.SLEEPDEEP, sleeps (R5), and after
  the wake the core runs on MSI or HSI (`power.c:25-27,43`); firmware enables the PLL, sets VOS and the EPOD booster,
  switches SYSCLK, and polls VOSRDY, BOOSTRDY, PLL1RDY, and SWS until each is set (`clock_stm32_ll_u5.c:482,500,536,641,935`).
- **Rate [S]/[E]:** one per idle period longer than 100 µs, only with `CONFIG_PM` (Zephyr) or the `low-power`
  feature (Embassy; the U585 tests set `not-stop`, `tests/stm32/Cargo.toml:32`) [S]; an idle application wakes at
  its timeout rate, at least every 2 s with R3 [S].
- **Work per event [S]/[E]:** 40-80 RCC, PWR, and FLASH accesses plus the ready polls, each lasting the oscillator's
  or the PLL's lock time (tens of µs [E]), so hundreds to thousands of poll reads per wake [E]; 300-800 instructions
  besides the polls [E].
- **Known ahead:** the Stop entry is decided from the next timeout; the exit is the timer's instant (R3) or a wake-up
  line.
- **Reach:** SYSCLK and every bus clock; the frequency after restore equals the one before, so no UART BRR or tick
  is recomputed; LPTIM on LSE (R3) is not touched.
- **Reconfiguration while running:** the whole clock tree once per wake.
- **Polled form:** the ready-flag polls (facts §1 pattern A).
- **Notes:** with Stop 2 Embassy re-initializes its general-purpose time-driver timer (`low_power.rs:270-274`).

### R9 Run-time core-clock change rescaling the tick
A clock change at run time publishes the new core frequency, and the system timer driver rescales its cycle counts
and rewrites SysTick's LOAD so the kernel's time stays continuous.
- **Where:** zephyr `drivers/timer/cortex_m_systick.c:100-150` (`z_sys_clock_hw_cycles_per_sec_update`), called only
  from `soc/nxp/mcx/mcxn/cpu_freq_scale.c:32` and `tests/kernel/timer/sys_clock_hw_cycles_update/src/main.c:15-32`;
  embassy `embassy-stm32/src/rcc/mod.rs:650-667` (`rcc::reinit`, public).
- **What firmware and hardware do:** Zephyr reads VAL, scales the remaining count by the frequency ratio with 64-bit
  arithmetic, and writes LOAD, VAL, and CTRL (`:126-148`). Embassy's `reinit` reprograms RCC and stores the new
  frequencies; drivers created before keep the BRR and prescalers they computed from the old ones.
- **Rate [S]/[E]:** on the U585, 0 in steady state: no STM32 code calls either at run time [S].
- **Work per event [S]/[E]:** Zephyr 4-5 SysTick accesses and 2-3 64-bit divisions, 100-200 instructions [E].
- **Known ahead:** firmware decides it.
- **Reach:** in Zephyr one block, SysTick; no UART or other peripheral is told. In Embassy none beyond RCC.
- **Reconfiguration while running:** LOAD per change.
- **Polled form:** none.
- **Notes:** the only run-time clock change in these projects that reaches a second block, and it reaches only the
  tick.

### R10 UART receive by interrupt, per character or per FIFO threshold
The USART raises its interrupt per received character (RXNE) or when its 8-byte FIFO reaches a threshold; the handler
reads status, drains the data register into a RAM ring (MA R2, R3), and wakes the reader.
- **Where:** nuttx `arch/arm/src/common/stm32/stm32_serial_m33_v3.c:1755-1810` (handler, up to 256 passes),
  `drivers/serial/serial_io.c:154-200`; embassy `embassy-stm32/src/usart/buffered.rs:35-110` (U5 FIFO drain at
  `:70-83`), `:515-533`, `usart/mod.rs:391-393` (TX threshold 6, RX 4 = 7/8 full); zephyr
  `drivers/serial/uart_stm32.c:1401-1430` (the user callback per interrupt), `:974-1013` (FIFO read).
- **What firmware and hardware do:** each received character sets RXNE (or the FIFO threshold flag); the handler reads
  ISR, reads RDR until empty, writes ICR on errors. Embassy also enables IDLE to wake the reader at a burst's end
  (`buffered.rs:96-98`).
- **Rate [S]/[E]:** NuttX: 1 interrupt per character, 11 520 /s at full line load at 115 200 baud
  (`drivers/serial/Kconfig-usart:161-163`) [S]; an nsh console is idle between keystrokes, so the average is a few
  per second, with output bursts at line rate [E]. Embassy U5: 1 per 7 characters plus 1 per burst, about 1 650 /s at
  115 200 baud full load [S/E].
- **Work per event [S]/[E]:** NuttX per character: 4 ISR reads and 1 RDR read (`:1787`, `:2355-2360`, `:2264-2290`)
  [S] plus the full context save; 150-300 instructions [E]. Embassy per interrupt: 2 + 2 x n reads for n characters,
  1-2 writes [S]; 80-200 instructions [E].
- **Known ahead:** not to firmware; the remote sender sets it. At a known baud rate the character instants follow
  from the first start bit.
- **Reach:** the USART and the core; with PM in Zephyr, a UART wake-up line through EXTI
  (`uart_stm32.c:169-187`).
- **Reconfiguration while running:** Embassy masks RXFTIE when the ring is full (`buffered.rs:80`); TX interrupts are
  enabled per write and disabled when the ring empties (`:111-160`).
- **Polled form:** NuttX's `up_putc` and Embassy's `blocking_read` poll the flags (R12).

### R11 UART receive by DMA with idle-line detection
The USART requests a DMA transfer per character into a RAM buffer; the DMA's half and complete interrupts and the
USART's idle-line interrupt tell firmware how much arrived, and firmware reads the DMA's remaining count for the write
position.
- **Where:** embassy `embassy-stm32/src/usart/ringbuffered.rs:160-200` (IDLEIE on), `:245-340` (wait for idle or
  half or full); zephyr `drivers/serial/uart_stm32.c:1468-1484` (IDLE in the ISR), `:1694-1720` (DMA callback),
  `:1919-1990` (`async_rx_enable`), `:2145-2146` (cyclic from devicetree); nuttx
  `arch/arm/src/common/stm32/stm32_serial_m33_v3.c:1004-1020` (remaining count), `:1531-1582` (circular RX DMA,
  32-byte buffer by default, `:153-158`), `:3136-3180` (`stm32_serial_dma_poll`, "from a timer").
- **What firmware and hardware do:** the DMA fills the buffer without the core; the IDLE flag rises one character
  time after the last character of a burst; firmware clears it, reads the DMA's remaining count (facts §1 pattern B),
  and hands the bytes on. Zephyr in normal mode swaps to the next buffer at each complete; in cyclic mode the DMA
  reloads itself.
- **Rate [S]/[E]:** Embassy test: 500 000 baud (`tests/stm32/src/bin/usart_rx_ringbuffered.rs:48`), 50 000 characters
  /s into a 256-byte ring (`:15`): half and complete about 390 /s, idle about 300-400 /s for bursts of 1-256 bytes with
  0-1 ms gaps [E]; a configured test rate. NuttX: the U5 port has no DMA driver, so this path does not build there
  (`arch/arm/src/stm32u5/Make.defs` lists none) [S].
- **Work per event [S]/[E]:** 2-4 USART and DMA accesses per interrupt (ISR or flag clear, one remaining-count read)
  [S], 100-250 instructions with the waker [E].
- **Known ahead:** half and complete instants follow from the baud rate once a burst starts; the idle instant is one
  character time after the burst's end, unknown to firmware.
- **Reach:** USART to DMA to RAM; one USART line drives the DMA channel.
- **Reconfiguration while running:** Zephyr in normal mode writes the next buffer's address and length per complete
  (12-30 DMA accesses, facts §1 pattern F); Embassy's ring needs none.
- **Polled form:** NuttX's `stm32_serial_dma_poll` reads the remaining count from a periodic context; Embassy's
  `read` returns at once when the ring already holds data.

### R12 UART transmit polled per character
Firmware waits for TXE by reading the status register in a loop, then writes one character; the console of Zephyr's
test images prints this way.
- **Where:** zephyr `drivers/serial/uart_stm32.c:771-818` (`poll_out`, a TXE loop with an interrupt lock); nuttx
  `arch/arm/src/common/stm32/stm32_serial_m33_v3.c:2783-2790` (`txready`); embassy `blocking_write` in
  `embassy-stm32/src/usart/mod.rs` (not traced line by line).
- **What firmware and hardware do:** the USART shifts one character per 10 bit times; TXE (or TXFNF with the FIFO)
  rises when the data register frees.
- **Rate [S]/[E]:** at 115 200 baud 11 520 characters /s at most; a Zephyr test prints tens to hundreds of
  characters per second on average [E].
- **Work per event [S]/[E]:** one TDR write per character and, at 160 MHz, about 13 900 core cycles of polling per
  character, about 2 400 ISR reads (facts §1 pattern A) [S/E].
- **Known ahead:** each TXE instant is one character time after the previous write.
- **Reach:** the USART alone.
- **Reconfiguration while running:** none.
- **Polled form:** this is the polled form.

### R13 UART speed or format change at run time
Firmware disables the USART, recomputes BRR from the kernel clock's rate, writes the format bits, and enables it
again.
- **Where:** zephyr `drivers/serial/uart_stm32.c:218-325,582-716` (`uart_configure`); nuttx
  `stm32_serial_m33_v3.c:1040-1100` (BRR), `:2123` (`TCSETS`); embassy `usart/ringbuffered.rs:148-152`
  (`set_config`), `tests/stm32/src/bin/usart.rs:99-120` (seven baud rates from 300 to 2 000 000 in one test).
- **Rate [S]/[E]:** a test's sequence or a user's `stty`; 0 in steady state [E].
- **Work per event [S]/[E]:** 5-10 USART accesses and one clock-rate query [S]; 100-300 instructions [E].
- **Known ahead:** firmware decides it.
- **Reach:** one USART; the clock it reads is not changed.
- **Polled form:** none.

### R14 ADC conversion started by software, completed by interrupt or poll, paced by a kernel timer
Firmware starts each conversion sequence by writing ADSTART; the end-of-conversion interrupt (or a poll) reads DR per
channel; a repeated sequence is paced by a kernel timer, not by a hardware trigger.
- **Where:** zephyr `drivers/adc/adc_stm32.c:1996` (software trigger), `:485-487` (start), `:1341-1428` (ISR), with
  `drivers/adc/adc_context.h:88-135` (`k_timer` at `interval_us`); embassy `embassy-stm32/src/adc/` `blocking_read`
  and `read` used by `tests/stm32/src/bin/adc.rs:124-175`.
- **What firmware and hardware do:** the ADC converts for its sampling plus conversion time, sets EOC, and raises
  its interrupt; the handler reads ISR and DR and, at the sequence's end, completes the context.
- **Rate [S]/[E]:** Zephyr's ADC test uses `interval_us` 0 by default (`tests/drivers/adc/adc_api/Kconfig:10-12`)
  and 100 ms in one case (`test_adc.c:405`); the `adc_dt` sample reads once per second
  (`samples/drivers/adc/adc_dt/src/main.c:109`) [S]; configured sample values.
- **Work per event [S]/[E]:** Zephyr per conversion: OVR check, EOC read, DR read, 3-4 ADC accesses [S], 60-150
  instructions [E]; with `CONFIG_ADC_STM32_DMA`, 28 reads and 38 writes per sample to reprogram the DMA (facts §1
  pattern F).
- **Known ahead:** the conversion end follows from the sampling time and the ADC clock once started.
- **Reach:** the ADC; with the timer, R2's SysTick.
- **Reconfiguration while running:** the channel sequence per read call.
- **Polled form:** Embassy's `blocking_read` polls EOC; Zephyr polls ADRDY, ADSTART, and calibration flags at set-up
  (`adc_stm32.c:434,510,704`).

### R15 Timer-triggered ADC into circular DMA
A timer's trigger output starts each conversion, and the ADC requests a DMA transfer per result into a circular RAM
buffer; the core sees only the DMA's half and complete interrupts.
- **Where:** embassy `embassy-stm32/src/adc/mod.rs:984-1010` (`read_sequence` with a trigger), `:1043-1063`,
  `:1143-1165` (`into_ring_buffered`), `adc/v3.rs:510-549` (CFGR: DMACFG circular, EXTSEL, EXTEN),
  `adc/ringbuffered.rs`; Zephyr's STM32 ADC driver has no hardware trigger (R14).
- **What firmware and hardware do:** firmware writes the sequence, EXTSEL and EXTEN once; each trigger edge starts a
  conversion; each result goes to RAM by DMA; firmware reads the remaining count to find new samples.
- **Rate [S]/[E]:** the trigger timer's rate, set by the application; the U585 test uses software-started sequences
  only (`tests/stm32/src/bin/adc.rs:236-250`) [S]; facts §1 pattern H gives the products' rates.
- **Work per event [S]/[E]:** 0 core instructions per sample; per half buffer 2-4 DMA accesses and 100-200
  instructions [E].
- **Known ahead:** every sample's instant is the timer's period from the start.
- **Reach:** three blocks per sample: timer, ADC, DMA.
- **Reconfiguration while running:** none until stopped.
- **Polled form:** the ring's read polls the remaining count.
- **Notes:** `timer/ringbuffered.rs` is the converse link: the timer's update requests a DMA transfer that writes
  its compare register per period (`timer/low_level.rs:822-823`).

### R16 EXTI edge interrupt to a callback, re-armed per wait
A GPIO edge sets the EXTI line's pending bit and raises its interrupt; the handler clears the pending bit and calls the
pin's callback or wakes the task waiting on it.
- **Where:** zephyr `drivers/interrupt_controller/intc_gpio_stm32.c:109-131`, `:196-210`,
  `intc_exti_stm32.c:72-110`, `drivers/gpio/gpio_stm32.c:44-50`; nuttx
  `arch/arm/src/common/stm32/stm32_exti_gpio_m33_v1.c:70-94` (ISR), `:123-205` (set-up); embassy
  `embassy-stm32/src/exti/mod.rs:57-71`.
- **What firmware and hardware do:** the edge detector sets RPR or FPR; the handler reads and clears them. Embassy
  masks the line in IMR in the handler and unmasks it at the next `wait_for_*`, so every edge costs a set-up write.
- **Rate [S]/[E]:** a button or a sensor's data-ready line, application rate; none in the U5 board files read [E].
- **Work per event [S]/[E]:** Zephyr 4 EXTI accesses (RPR, FPR read; write), NuttX 2 writes, Embassy 1 pending read, 1
  IMR read-modify-write, 1 pending write [S]; 40-120 instructions [E].
- **Known ahead:** not known to firmware.
- **Reach:** GPIO to EXTI to NVIC.
- **Reconfiguration while running:** Embassy's IMR per edge.
- **Polled form:** reading the GPIO input register; none of these drivers does it for an EXTI pin.
- **Notes:** NuttX's `stm32_gpiosetevent` sets EMR as well as IMR when `event` is true
  (`stm32_exti_gpio_m33_v1.c:200-205`), and several board drivers pass true
  (`boards/arm/common/stm32/src/stm32_mpr121.c:121`, `stm32_apds9960.c:105`); no NuttX U5 code waits in `WFE`
  ([The event input](#the-event-input)).

### R17 One hardware timer multiplexing all software timeouts
Every software timer and sleep is a node in a sorted list or a wheel in RAM (MA R4, R5); only the earliest reaches the
hardware.
- **Where:** freertos-kernel `timers.c:760-830` (the timer task blocks on its queue until the next expiry); threadx
  `utility/low_power/tx_low_power.c:278-366` (`tx_timer_get_next` walks the 32-slot wheel), `:76-152,197-235` (a
  separate timer set through `TX_LOW_POWER_TIMER_SETUP`, the slept ticks added back); nuttx
  `sched/wdog/wd_start.c:107-160,358-372`; zephyr `kernel/timeout.c:73-86`; embassy `embassy-time-queue-utils` (MA R4).
- **What, rate, and work:** an add or a cancel that changes the earliest expiry writes the timer (R2-R4), the others
  touch RAM only (MA R4); the timer writes are the subset of the application's timeout rate that changes the head [E].
- **Known ahead:** the whole list is known to firmware; the hardware holds one entry. **Reach:** one timer for the
  whole kernel.

### R18 Busy-wait on the time base
Firmware delays by reading the system timer's counter in a loop until a computed instant, without sleeping.
- **Where:** zephyr `kernel/busy_wait.c:29-90` (`k_cycle_get_32`, SysTick VAL, CTRL, VAL per iteration via
  `cortex_m_systick.c:296-320`); embassy `embassy-time/src/delay.rs:14-17` (`Instant::now()`, TIM CNT, R4); nuttx
  `sched/clock/clock_delay.c:59-81` (a calibrated instruction loop, no counter).
- **Rate [S]/[E]:** Zephyr's timer tests: 135 000 SysTick VAL and 68 000 CTRL reads per 100 ms of guest time [M]
  (facts §2, from `k_busy_wait(250000)` in `tests/kernel/timer/timer_behavior/src/tick_timer_train.c:108`).
- **Work per event [S]/[E]:** 3 SysTick reads and 15-30 instructions per iteration [E].
- **Known ahead:** the end instant is computed at entry.
- **Reach:** the timer alone.
- **Polled form:** this is the polled form; facts §1 pattern B.

## Each project's steady state
Shares are rate x work per event over the project's sum, in instructions with register accesses folded in at about
10 instructions each [E]; all [E].
- **FreeRTOS** (kernel only, no drivers; a 1 kHz tick and default `configUSE_TICKLESS_IDLE=0`): R1 tick 1.00. With
  tickless idle and a mostly idle system, R2 replaces most ticks: R2 .70, R1 .25, R5 .05.
- **ThreadX** (100 Hz tick, `TX_ENABLE_WFI`): R1 tick .85 (100 x about 30 instructions), R5 idle .15 (one wake per
  tick, about 10 instructions with the exception's overhead); with `TX_LOW_POWER`, R17's wheel walk of 32 slots per
  idle entry joins.
- **NuttX** (nsh on b-u585i-iot02a: 100 Hz tick, USART1 console by interrupt): R1 tick .75 (100 x about 300
  instructions), R10 console .20 (an average of 10-20 characters per second of typing and output at about 300
  instructions each), R5 idle .05.
- **Zephyr** (tests and samples on the board, no `CONFIG_PM`): R18 busy-wait on SysTick .60 (from the timer tests'
  measured 2 M reads per second, facts §2), R12 polled console .25 (100 characters per second x about 2 400 reads),
  R2 tickless SysTick .12 (about 500 expiries per second x 600), R5 .02, R14 and R16 .01. With `CONFIG_PM`, R3 and R8
  replace R2.
- **Embassy** (the U585 tests: TIM5 time driver, thread executor): R11 ring-buffered UART .35, R4 alarms .25 (one
  per `Timer::after`, up to 1 000 per second in the UART test), R10 buffered UART .20, R6 executor `WFE` .10, R14 ADC
  polls .05, R16 EXTI .05.

## The event input
No project here sleeps in `WFE` until an event that another block sends with no interrupt at all (case c).
- **Case a, `WFE` woken by an interrupt that is then taken:** Embassy's thread executor
  (`embassy-executor/src/platform/cortex_m.rs:114`), once per idle period; interrupts are not masked, so the waking
  interrupt runs before the loop continues. Its waker's `SEV` (`:19`) is a flag in the core's event register
  between a handler or a task and the executor loop, and a task-to-task wake uses it with no interrupt at all, on the
  core alone.
- **Case b, `WFE` with SEVONPEND and the interrupt masked or disabled:** Zephyr's `arch_cpu_atomic_idle`
  (`arch/arm/core/cortex_m/cpu_idle.c:112-145`, SEVONPEND set at boot `:22-28`), reached only from single-thread
  builds (`kernel/timer.c:333`, `drivers/spi/spi_context.h:229`) and nRF drivers; Zephyr's STM32 RNG wait
  (`drivers/entropy/entropy_stm32.c:470-490`), where the RNG's NVIC line is disabled, so the pending transition ends
  the `WFE` and the handler never runs, per busy-wait entropy request, rare; Embassy's NXP MCX-A deep sleep
  (`embassy-mcxa/src/clocks/sleep.rs:41`), per idle on that chip, not on the U585.
- **The `WFI` form of b, interrupt pending under PRIMASK:** FreeRTOS tickless idle, ThreadX with `TX_ENABLE_WFI`,
  Zephyr's `arch_cpu_idle`, and Embassy's STM32 low-power executor (R5), once per idle period: the common idle of
  these kernels.
- **Case c, an event-only source:** none waits on one. EXTI event mode exists in Zephyr's API
  (`intc_exti_stm32.c:261-306`, `STM32_EXTI_MODE_EVENT`) and no driver or SoC file passes it (the callers at
  `rtc_stm32.c:179`, `comparator_stm32_comp.c:130`, `uart_stm32.c:183` pass `MODE_IT`). NuttX sets EMR beside IMR
  for some board drivers (`stm32_exti_gpio_m33_v1.c:200-205`), but its U5 idle uses `WFI`; its `WFE` Stop entries
  (`stm32_pmsleep_m3m4_v1.c:89-97`, `stm32_pmstop_m3m4_v1.c:98-106`) sit behind `CONFIG_PM_WFE`, which no Kconfig
  defines, on the legacy STM32 parts only. Embassy writes EMR only for STM32WL5x's LPTIM wake-up line, together with
  IMR (`embassy-stm32/src/time_driver/lptim.rs:185-200`).

## Properties that distinguish these programs
- **Rates:** a periodic tick of 100 /s (ThreadX, NuttX) or 1 000 /s (FreeRTOS) against tickless kernels whose
  interrupt rate is the timeout rate with a floor of 9.6 /s (SysTick) or 0.5 /s (LPTIM); UART at 1 interrupt per
  character (NuttX), per 7 characters (Embassy FIFO), or a few hundred per second for 50 000 characters (DMA).
- **How far ahead a change is known:** a tick's instant is known from start-up; a tickless expiry is known to firmware
  from its sorted list but reaches the hardware at most 104.7 ms (SysTick at 160 MHz), 2 s (LPTIM at 32.768 kHz), or
  49.2 ms (16-bit TIM at 1 MHz) ahead, so long waits take intermediate wake-ups; received characters and EXTI edges
  are not known ahead.
- **Reach:** most changes reach one block. The multi-block chains are USART to DMA (R11), timer to ADC to DMA (R15),
  timer to DMA to timer (R15's note), GPIO to EXTI (R16), and the clock tree restored on every Stop wake (R8), which
  changes no frequency. The one run-time frequency change that reaches a second block reaches the tick only (R9).
- **Reconfiguration while running:** the timer of a tickless kernel is rewritten per expiry and per change of the
  earliest timeout (R2, R3, R4); the whole clock tree per Stop wake (R8); Zephyr's UART DMA buffer per complete (R11);
  Embassy's EXTI mask per edge (R16). The periodic tick, the circular DMA, and the triggered ADC are written once.
- **Asynchronous acknowledgments:** LPTIM's ARR and compare writes complete only after 2-3 cycles of its 32.768 kHz
  clock (R3); firmware waits by a second interrupt (Zephyr) or a poll (Embassy).
- **Masked wake-ups:** every idle wake-up in R5 is a line that pends while PRIMASK is set and is taken a few
  instructions later; Zephyr's and FreeRTOS's critical sections mask by BASEPRI
  (`include/zephyr/arch/arm/asm_inline_gcc.h:55-58`, `portasm.c:255-280`), Embassy's by PRIMASK.

## Not read, or left out
- Zephyr `drivers/counter`, `drivers/pwm`, `drivers/dma/dma_stm32*`, the I2C and SPI drivers' interrupt paths, the
  shell's UART backend; NuttX `stm32_tim.c` and its lower half (not in the nsh configuration), `drivers/timers/arch_alarm.c`,
  `arch_timer.c`, `arm_systick.c` beyond its clamp; Embassy `embassy-stm32/src/dma/` beyond the rings, `rcc` per
  family, `usart/mod.rs` blocking paths line by line.
- Rates of timeouts per second in the Zephyr and Embassy test images need runs; every instruction count is [E].
- FreeRTOS and ThreadX ship no drivers, so their UART, ADC, and EXTI patterns live in the vendors' HALs (the HAL
  study).

## Subsystems read beyond memory-access's
- **freertos-kernel:** `tasks.c`, `timers.c`, `include/FreeRTOS.h`, `portable/GCC/ARM_CM33_NTZ`.
- **threadx:** `ports/cortex_m33/gnu`, `common/inc/tx_api.h`, `utility/low_power`.
- **nuttx:** `arch/arm/src/stm32u5`, `arch/arm/src/common/stm32`, `arch/arm/src/armv8-m`, `arch/arm/include/armv8-m`,
  `sched/sched`, `sched/wdog`, `sched/clock`, `sched/Kconfig`, `boards/arm/stm32u5/b-u585i-iot02a`,
  `boards/arm/common/stm32`.
- **zephyr:** `kernel`, `drivers/timer`, `drivers/serial/uart_stm32.c`, `drivers/adc`, `drivers/clock_control`,
  `drivers/interrupt_controller`, `drivers/gpio/gpio_stm32.c`, `drivers/entropy/entropy_stm32.c`,
  `drivers/spi/spi_context.h`, `arch/arm/core/cortex_m`, `include/zephyr/arch/arm`,
  `include/zephyr/drivers/timer`, `subsys/pm`, `soc/st/stm32`, `dts/arm/st/u5`, `boards/st/b_u585i_iot02a`,
  `samples/drivers/adc`.
- **embassy:** `embassy-executor/src/platform`, `embassy-stm32/src`, `embassy-stm32/build.rs`, `embassy-time/src`,
  `embassy-time-driver`, `embassy-time-queue-utils`, `embassy-mcxa/src`.
