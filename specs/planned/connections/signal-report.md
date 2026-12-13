# Report: the signal patterns of open firmware

Status: agreed by the human (2026-12-09), its questions decided ([Decisions](#decisions)); since 2026-12-13 its
kernels are those of internal connections only, K3 and K5's pin matrix out (Decisions, 9). Feature 1 of
[connections](README.md), design note [signal-profile.md](signal-profile.md). It sets the milestone's benchmark and
its kernels, each traced to the patterns below, and the interrupt kernels it hands to `A-irqbench-kernels`.

Four readers read the 30 pinned suites of `corpus/suites.toml`, 29 programs (TensorFlow Lite Micro with CMSIS-NN is
one), in the subsystems where firmware meets timers, clocks, serial lines, converters, pins, and sleep, and wrote 75
patterns. This report merges them into 25, decides which count, weighs them by votes, and groups the polled ones into
six kernels. Every weight is **[S]** or **[E]**; the **[M]** figures are the fact base's and memory-access's run 1,
quoted where they bear. No run was made ([Weights that need runs](#weights-that-need-runs)).

## Sources and marks
- The readers' notes: [study/rtos.md](study/rtos.md) (IDs `R`), [study/hal.md](study/hal.md) (`H`),
  [study/stacks.md](study/stacks.md) (`P`), [study/large.md](study/large.md) (`L` and `LB` for the libraries). Each
  ID there carries its citations: project, file and lines, and the commit in the note's table. This report cites by
  ID. The fact base is [facts/firmware.md](../../facts/firmware.md) ("facts §n", its register patterns A to K);
  memory-access's report is [study/report.md](../memory-access/study/report.md) ("MA"), its runs
  [study/runs/README.md](../memory-access/study/runs/README.md) ("MA run 1").
- Marks as in [the design note](signal-profile.md#weights): **[M]** measured, **[S]** from source, **[E]** estimate
  with its derivation. A rate marked "example" is a sample's configured value, not a deployed one
  ([Risks](signal-profile.md#risks)).
- Kinds as in memory-access: rtos, hal, stack (with Mbed TLS, FatFs, LittleFS), lib, large.
- Absent from the cache: PX4's NuttX submodule and ArduPilot's ChibiOS submodule are empty, so their interrupt
  dispatch, serial and DMA drivers, and idle loops are **[E]** from their callers (large.md, "Not read").

## Prior work
The rehosting and fuzzing papers that memory-access's study read (MA, "Prior work") also fire interrupts; each is
pinned in `sources/manifest.toml` under the ID in backticks, pages are the PDF's. None of them reports how often
firmware's interrupt sources fire or how far ahead their instants are known: they choose the instants to drive a
fuzzer.
- P2IM (`usenix-sec20-feng-p2im`) treats an interrupt as an input of the firmware and fires the enabled ones in turn
  every 1 000 basic blocks; it counts time in basic blocks, not clock ticks, so that a sequence replays exactly
  (§3.2, p. 7). It tracks which interrupts are enabled through QEMU's NVIC, since firing a disabled one stalls the
  firmware in a default handler (§4.3, pp. 8-9).
- Fuzzware (`usenix-sec22-scharnowski-fuzzware`) fires the enabled interrupts in a rolling order after a number of
  basic blocks and measures elapsed time in executed basic blocks; it added the NVIC and SysTick to Unicorn for that
  (§4.5, p. 8).
- SAFIREFUZZ (`usenix-sec23-seidel-safirefuzz`) fires an interrupt every n "ticks", where a tick is an indirect
  call or a hook, and updates its timers at hooks; it names SysTick as the source RTOSes use (§4.5, p. 6).

What carries over: all three count time in guest execution, not in host time, for determinism. That is the choice
[for feature 2](#for-feature-2) offers the competitors: memory-access's access count or the guest's instructions.
None models a timer's compare, a clock, a link between peripherals, or a serial line's timing; the patterns below are
this study's.

## Patterns
Each row says what firmware and the hardware do. "Projects" gives the kind in brackets. The rate is events per second
of guest time in a steady state; the work per event is the firmware's register accesses and instructions, with an
exception's entry and return left out unless a row says so. Properties per pattern are in
[Properties](#properties-that-distinguish-firmware).

### Time
| Pattern | IDs | Projects | What firmware and the hardware do | Rate | Work per event |
|---|---|---|---|---|---|
| `periodic-tick` | R1, H1, H4, L14, L20, LB1 | FreeRTOS, ThreadX, NuttX (rtos); Cube, ESP, NXP, MSPM0 (hal); MicroPython (large); LVGL (lib) | a timer reloads at a fixed period and interrupts; the handler adds one to a RAM count, checks the head of a wake-up list, toggles a pin, or runs a callback; delays poll the RAM count | **[S]** 100 /s (ThreadX, NuttX, ESP), 1 000 /s (Cube, MicroPython, LVGL's 1 ms tick); FreeRTOS's is the application's, 1 000 /s **[E]**; example timers 1-10 /s | **[E]** 6-10 instructions and no register access (Cube), 20-50 (ThreadX, FreeRTOS), 200-400 with the context save (NuttX); a periodic timer's handler 1-2 status accesses and 15-80 instructions |
| `deadline-compare` | R2, R3, R4, R17, H5, H6, L1, L4, P9, P12, P13, P15, L17 | Zephyr, Embassy, FreeRTOS tickless (rtos); pico, ESP, Cube example, nrfx (hal); NimBLE, OpenThread (stack); PX4, ArduPilot, ZMK (large) | every software timeout is a node of a sorted list in RAM; firmware writes one hardware timer's compare or reload for the earliest, clamped to the counter's width; the match interrupts, firmware runs the expired nodes and writes the next | **[S]** floor 9.6 /s (SysTick at 160 MHz), 0.5 /s (LPTIM on 32.768 kHz), 30.5 /s (16-bit timer at 1 MHz); NimBLE 20-33 /s; Cube example 3 000 /s; **[E]** 500-1 500 /s (PX4), 6-10 k/s (ArduPilot) | **[S]** 10-11 SysTick accesses per expiry (Zephyr; **[M]** 11 per period in MA run 1), 6-9 (LPTIM, general-purpose timer), 5-8 (PX4); **[E]** 60-600 instructions with the list walk |
| `time-read` | R18, H1 (pico), H6 (tail), P1, P12, P16, L1 | Zephyr, Embassy, NuttX (rtos); pico (hal); lwIP, OpenThread, coreMQTT (stack); PX4 (large) | firmware reads a free-running counter, wrap-safe, and compares it with a target: a busy wait, a main loop that checks the head of its timeout list, a keep-alive check | **[M]** 135 000 VAL and 68 000 CTRL reads per 100 ms in Zephyr's timer tests (facts §2); others per main-loop pass | **[S]** 3 reads, 15-30 instructions per check (facts §1, B) |
| `deferred-write` | R3, H4 (ARR preload), LB2, L5 (PX4's period per frame) | Zephyr, Embassy (rtos); Cube (hal, the LPTIM driver's `ARROK` and `CMPxOK` waits); LVGL (lib) | a configuration write takes effect at a later instant of the block: 2-3 cycles of a 32.768 kHz clock later with an acknowledgment flag, at the next update event, or at the next vertical blank; firmware polls the flag or waits for the interrupt | **[S]** one per compare write of a low-power timer; LVGL one per frame at 30 /s | **[E]** Embassy polls `CMPOK` for 61-92 µs, about 10 000-15 000 core cycles per alarm at 160 MHz |

### Clocks
| Pattern | IDs | Projects | What firmware and the hardware do | Rate | Work per event |
|---|---|---|---|---|---|
| `clock-switch` | H2, H3, R8, R9, L15, P10 | Zephyr, Embassy (rtos); Cube, ESP, pico, MSPM0, NXP (hal); MicroPython (large); NimBLE (stack, off by default) | firmware switches the core clock's source or divider, polls the switch's status and the oscillators' ready flags, and recomputes the tick's reload; peripherals on a kernel clock of their own keep their rate; peripherals on the bus clock change rate without being told (UART dividers and timer prescalers are not recomputed) | **[E]** 0 in most steady states; up to 200 /s with ESP's frequency scaling; one restore per Stop wake-up with Zephyr's power management (same frequency after it); per button press in Cube's example | **[E]** 30-60 register accesses with the polls, 300-800 instructions; a Stop restore polls each ready flag for tens of µs |

### Serial lines and buses
| Pattern | IDs | Projects | What firmware and the hardware do | Rate | Work per event |
|---|---|---|---|---|---|
| `byte-interrupt` | R10, H7, L11 | NuttX, Embassy (rtos); Cube, NXP, ESP, MSPM0 (hal); MicroPython (large) | the UART interrupts per received or sent byte, or at a FIFO threshold (7 of 8, 120 of 128); the handler reads status and moves the bytes between the data register and a RAM ring | **[S]** at 115 200 baud and full load 11 520 /s per byte, 1 650 /s at 7 per interrupt, 96 /s at 120; Cube example 960 /s at 9 600 baud during a 90-byte burst | **[S]** 3-5 status accesses and 1 data access per byte; **[E]** 50-300 instructions |
| `byte-poll` | R12, H7 (polled forms) | Zephyr, NuttX, Embassy (rtos); Cube, pico, NXP, MSPM0 (hal) | firmware reads the status register until TX empty or RX not empty, then writes or reads one byte; the console of test images prints this way | **[S]** up to the line rate, 11 520 /s at 115 200 baud; consoles tens to hundreds of bytes per second **[E]** | **[S]** one data access and about 2 400 status reads per byte at 160 MHz (facts §1, A) |
| `burst-ring` | R11, H8, L10, L12 | Zephyr, Embassy (rtos); Cube, nrfx (hal); PX4, ArduPilot (large) | the UART requests a DMA transfer per byte into a circular RAM buffer; the DMA interrupts at half and full, the UART at line idle one character after a burst; firmware reads the DMA's remaining count for the write position; telemetry goes out in bursts the same way | **[S]** Embassy test 500 000 baud into 256 bytes: half and full 390 /s, idle 300-400 /s; Cube example 1 152 /s; MAVLink 288 bursts /s | **[S]** 2-5 accesses per event (status, clear, one count read); **[E]** 100-250 instructions |
| `line-reconfigure` | R13, L13 | Zephyr, NuttX, Embassy (rtos); PX4, ArduPilot (large) | firmware disables the UART, recomputes the divider from its kernel clock, writes format and inversion, and enables it; RC and GPS drivers do it while probing for the peer's speed | **[S]** 0 in a steady state; 0.8-2 /s while probing (500 ms, 1 s, 1.2 s per setting) until the peer is found; Embassy's test runs seven rates | **[S]** 5-10 accesses; **[E]** 100-300 instructions |
| `transfer-interrupt` | P2, P3, P8, P17 | lwIP, TinyUSB, NimBLE, OpenThread, FatFs (stack) | a bus or radio controller interrupts per frame, packet, or transfer; the handler reads status, services an endpoint or a buffer, reprograms the radio's channel and addresses per event, and queues work for a thread | **[S]** USB full speed up to 19 000 packets /s; BLE 3 interrupts per connection event at 20-33 events /s; Ethernet set by traffic, 230-345 frames /s at 1 Mbit/s **[E]** | **[E]** 1 500 (USB) to 2 500 (Ethernet) instructions; radio about 4 400 per connection event |

### Converters and links
| Pattern | IDs | Projects | What firmware and the hardware do | Rate | Work per event |
|---|---|---|---|---|---|
| `sampling-ring` | H9, H10, R15, L8 | Embassy (rtos); Cube, nrfx, ESP, MSPM0, pico (hal); ArduPilot (large) | a timer's update event or the converter's own clock starts each conversion; each result is a DMA request into a circular buffer; the core sees half and full interrupts or reads the DMA's count | **[S]** Cube examples 1 000 conversions /s (15.6 interrupts /s) and 43 000 /s **[E]** (2 700 interrupts /s); ESP 20 000 /s (312 frames /s); nrfx 10 000 /s **[E]** | **[S]** 0 per conversion; per half buffer 2-10 DMA status accesses, **[E]** 80-700 instructions with the conversion of the results |
| `sampling-poll` | R14, L9 | Zephyr, Embassy (rtos); PX4, MicroPython (large) | firmware starts a conversion by software, polls or waits for end of conversion, reads the result; a kernel timer paces the repeats | **[S]** Zephyr sample 1 /s, test 10 /s; PX4 board ADC 100 /s | **[S]** 3-4 converter accesses; **[E]** 60-150 instructions |
| `event-chain` | H12, P7, L5, L7, LB2, R15 (note) | nrfx, ESP, MSPM0, pico (hal); NimBLE (stack); PX4, ArduPilot (large); LVGL (lib) | firmware connects an event of one block to an action of another once, or re-arms the chain per frame; afterwards hardware runs it with no CPU: a low-power timer's compare starts a timer that enables the radio (3-6 blocks), a timer's update requests a DMA that writes four compare registers per bit (DShot), a pin's edge is captured by DMA, a timer alarm starts a comparator scan | **[S]** DShot 6 800 updates and 27 200 compare writes /s per timer at 400 frames /s; ESP 20 000 /s; NimBLE 20-33 chains /s | **[S]** 0 per hardware event; **[E]** per frame 15-30 accesses and 200-500 instructions to re-arm (DShot) |
| `pin-edge` | R16, H11, L2, L16 (interrupt) | Zephyr, NuttX, Embassy (rtos); Cube, nrfx (hal); PX4, ZMK (large) | a pin's edge or level sets a pending bit and interrupts; the handler clears it and wakes a task; a sensor's data-ready pin, a key's level held masked while it is down | **[S]** PX4 400 /s (IMU data-ready); buttons under 10 /s; ZMK one per keystroke burst | **[S]** 2-4 accesses; **[E]** 40-250 instructions to the task's wake-up |
| `pin-scan` | L16 (scan), H11 (polled form) | ZMK (large); Cube (hal, `BSP_PB_GetState`) | firmware drives one output of a key matrix at a time and reads the inputs, every millisecond while any key is active, then re-arms the pins' interrupts | **[E]** about 500 scans /s while typing at 5 keystrokes /s; 100 /s at rest in polling mode | **[E]** 10-30 GPIO accesses and 1 000-3 000 instructions per scan |

### Sleep and masking
| Pattern | IDs | Projects | What firmware and the hardware do | Rate | Work per event |
|---|---|---|---|---|---|
| `sleep-wake` | R5, R6, H13, H14, H6, L14 | FreeRTOS, ThreadX, Zephyr, Embassy (rtos); Cube, MSPM0, pico, ESP (hal); MicroPython (large) | the core sleeps in `WFI` with interrupts masked, or in `WFE` with them unmasked; the waking interrupt pends while masked and is taken after the unmask, or is taken at once and its handler executes `SEV` | **[S]** one per idle period: the sum of the interrupt rates while idle; floor 9.6 /s (Zephyr) | **[S]** 6-12 instructions around the sleep, 0-3 register writes (SCR, SysTick) |
| `line-mask` | P5, P4 | TinyUSB (stack) | without an RTOS, every main-loop pass masks and unmasks the USB line in the NVIC around the event queue's read; the start-of-frame flag rises every millisecond with its interrupt off | **[E]** 1-2 M mask pairs /s in the example's loop; SOF 1 000 /s | **[E]** 2 NVIC writes, about 30 instructions per pass |
| `flag-poll` | P6 | NimBLE, TinyUSB, FatFs (stack) | firmware spins on a peripheral's status or event bit with no sleep: the radio's first header byte, the cipher's end, a random value ready | **[S]** per received packet, 40-130 /s | facts §1, A |

### Reported, without a weight in a kernel
| Pattern | IDs | Projects | Why |
|---|---|---|---|
| `event-wait` | H15 | NXP (hal) | `WFE` ended by a coprocessor's completion event with no interrupt ([The event input](#the-event-input)); one project, on an LPC55S6x |
| `pending-wait` | R7 | Zephyr (rtos) | `WFE` with SEVONPEND while the line is masked or disabled in the NVIC; needs the interrupt controller's pending state; rare (busy-wait entropy, single-thread builds) |
| `core-to-core` | H16 | pico (hal) | `SEV` and `WFE` between two cores and around lock release; several cores are out of scope |
| `compare-update` | L6 | PX4, MicroPython (large) | pulse widths written once per control cycle (facts §1, G); one kind, under a quarter of each |
| `watchdog-feed`, `boot-pin` | L19 | MCUboot (large) | per chunk of boot work; boot only, no steady state |
| `secure-handoff` | L18 | TF-M (large) | none routed on the U585 target |
| `pending-timer` | P11, P14 | NimBLE, OpenThread (stack) | timers armed only while a procedure runs, or off by default; their expiries are `deadline-compare`'s |

## The questions of the milestone
**Clocks.** Firmware sets its clocks at start-up and rarely changes them in a steady state (`clock-switch`): ESP's
frequency scaling switches up to 200 times per second, Zephyr with power management restores the whole tree after
every Stop wake-up at the same frequency, MicroPython's `machine.freq()` and Cube's example switch on request, NimBLE
can start its crystal per radio event (off by default). A change reaches 1-2 blocks the firmware tells: the core and
its tick. Peripherals on a kernel clock of their own keep their rate (the U585's USART and ADC4 on HSI, LPTIM on LSE;
pico's UART on the USB PLL; ESP's systimer on the crystal, H17). Peripherals on the bus clock change rate untold:
no HAL recomputes a UART's divider or a timer's prescaler after a switch (H2, L15).

**Interrupt lines.** The sources in a steady state: a tick of 100-1 000 /s (`periodic-tick`); a tickless timer at its
timeouts, from a floor of 0.5-9.6 /s to 10 k/s in a flight controller (`deadline-compare`); UART per byte up to
11 520 /s, per FIFO threshold, or per burst (`byte-interrupt`, `burst-ring`); DMA half and full from 15.6 to 2 700 /s
(`sampling-ring`); a sensor's data-ready pin at 400 /s (`pin-edge`); USB up to 19 000 packets /s and the radio's 3
per connection event (`transfer-interrupt`). Lines rise while masked as the rule, not the exception: every idle
wake-up of the RTOSes pends under PRIMASK and is taken a few instructions later (`sleep-wake`); USB's start-of-frame
flag rises 1 000 /s with its interrupt off, TinyUSB masks its line 1-2 M times /s (`line-mask`); ZMK's key level and
MicroPython's full receive ring keep a line raised and masked (L16, L11). The work per interrupt runs from 6
instructions (Cube's tick) through 200-400 (NuttX's tick) to 1 500-4 400 (USB, radio).

**Serial lines.** Rates from 9 600 to 2 000 000 baud, 115 200 the common console; bursts of 1-256 bytes with gaps,
a 90-byte string, a 20-byte line. Transmit is polled in every project's console (`byte-poll`); receive is per byte or
per FIFO threshold by interrupt (`byte-interrupt`) or by DMA into a ring ended by the idle line (`burst-ring`).
Firmware reconfigures a line's speed or format only while it searches for its peer, 0.8-2 /s until found
(`line-reconfigure`).

**Links between peripherals.** A timer's update starts an ADC conversion (Cube, MSPM0's event channels, Embassy); a
timer's update requests DMA that writes the timer's own compare registers per bit (DShot, 6 800 /s); a low-power
timer's compare starts a timer that enables the radio through PPI (NimBLE, 3-6 blocks per event); a timer alarm
starts a comparator scan (ESP, 20 000 /s); a pin's edge reaches EXTI and the NVIC. Firmware sets each up once, or
re-arms it per frame (DShot, NimBLE); `event-chain`, `sampling-ring`, `pin-edge`.

**Analog inputs.** Polled after a software start (`sampling-poll`: Zephyr, PX4, MicroPython, 1-100 /s), started by a
timer into circular DMA (`sampling-ring`: Cube 1 000 /s, Embassy), or converting back to back into circular DMA
(Cube 43 000 results /s, ESP 20 000 /s, nrfx 10 000 /s, ArduPilot).

**Idle.** RTOSes sleep until their timer's next instant or an I/O line (`sleep-wake`); Cube's superloop never sleeps
(facts §2). The next wake-up lies at most 104.7 ms ahead with SysTick at 160 MHz, 2 s with LPTIM on LSE, 49.2 ms with a
16-bit timer at 1 MHz; a BLE connection 7.5 ms to 4 s ahead; an OpenThread sleepy device 236 s; LVGL up to 33 ms;
PX4 at most 50 ms; MicroPython 1 ms; ZMK 1 s. A longer wait takes intermediate wake-ups at the clamp. Every such
sleep ends by an interrupt; [The event input](#the-event-input) has the one exception.

## The event input
The check of [Open](signal-profile.md#open): does firmware sleep in `WFE` until an event with no interrupt, the core's
event input driven by another block? Each reader searched every tree for `WFE`, `SEV`, SEVONPEND, `PWR_SLEEPENTRY_WFE`,
`PWR_STOPENTRY_WFE`, and the EXTI's event mode, and read each hit. The cases: (a) `WFE` woken by an interrupt that is
then taken; (b) `WFE` with SEVONPEND, the line pending and not taken; (c) `WFE` ended by an event-only source with no
interrupt; (d) `WFE` and `SEV` between cores or tasks.

| Case | Where | How often |
|---|---|---|
| (a) | Embassy's executor (R6); MSPM0's examples, 472 files (H14); Cube's two Stop 2 examples by `WFE`, woken by I2C and SPI interrupts (H14); pico's `sleep_until` and `best_effort_wfe_or_timeout` (H6, H14); MicroPython's alif, rp2, mimxrt, samd, and nrf ports (large.md) | once per idle period |
| (b) | Zephyr's `arch_cpu_atomic_idle` and its STM32 RNG wait with the line disabled in the NVIC (R7); Embassy's NXP MCX-A deep sleep (R7, not the U585) | rare |
| (c) | NXP's PowerQuad driver: the coprocessor's event output ends `WFE` per DSP operation, 41 call sites; CAU3 as an option (H15) | per operation, one project |
| (d) | pico's multicore FIFO, lock wait and notify, the alarm handler's `SEV`; on RP2350 the exclusive monitor sets the event register (H16); Embassy's task-to-task `SEV` on one core (R6) | per message or lock |

On the U585 the EXTI's event mode is supported by every library (Cube's `GPIO_MODE_EVT_*` and `EXTI_MODE_EVENT`,
Zephyr's `STM32_EXTI_MODE_EVENT`, NuttX's `stm32_gpiosetevent`) and no caller sleeps on it: no file of Cube's
`Projects/`, `Middlewares/`, `Utilities/`, or BSP uses it or `PWR_SLEEPENTRY_WFE`; NuttX sets EMR beside IMR for some
board drivers, but its U5 idle runs `WFI` and its `WFE` Stop entries sit behind a Kconfig symbol no file defines;
Embassy writes EMR only on STM32WL5x; TF-M's vendored `PWR_STOPENTRY_WFE` path has no caller (R7, R16, H11, H15,
large.md "The event input").

**Answer: the pattern doesn't count.** Case (c) occurs in one project of one kind, on a chip other than the U585, far
under a quarter of that program's work. So this milestone has no idle kernel; the idle question is answered by
`sleep-wake` above, its kernel waits for `A-irqbench-kernels` with an interrupt, and feature 5 builds no event input
([Decisions](#decisions), 3).

## Which patterns count
The rule ([Weights](signal-profile.md#weights)): a pattern counts when it occurs in two projects of different kinds, or
when it has a significant share of one program's vote.

**Significant: a quarter of one program's vote**, as memory-access decided (MA, Decisions 2), for the same reason: a
quarter of one program is 0.25 of the 12.17 votes of the polled kernels, 2.1 %, about the milestone's 2 %; below it,
a pattern can't move the benchmark past the target, at and above it, it can.

- Counted by kinds: `periodic-tick`, `deadline-compare`, `time-read`, `deferred-write`, `clock-switch`,
  `byte-interrupt`, `byte-poll`, `burst-ring`, `line-reconfigure`, `sampling-ring`, `sampling-poll`, `event-chain`,
  `pin-edge`, `pin-scan`, `sleep-wake`, `flag-poll` (facts A, in `membench-registers`).
- Counted by share alone: `transfer-interrupt` (stacks only; lwIP .99, NimBLE .65), `line-mask` (TinyUSB .75).
- Not counted: the last table of [Patterns](#patterns).

## Properties that distinguish firmware
What distinguishes firmware's use, per pattern, and so what the kernels must cover:

| Pattern | Known ahead | Blocks one change reaches | Configuration changes while running |
|---|---|---|---|
| `periodic-tick` | from start-up: every instant a multiple of the period | 1 (the timer to the core) | none; the reload only at a clock switch |
| `deadline-compare` | to firmware, the whole list; to the hardware, the earliest, at most the counter's range (104.7 ms, 2 s, 49.2 ms) | 1 timer for the whole kernel | the compare per expiry and per new earliest deadline, earlier or later; 0.5-10 k/s |
| `time-read` | the target, at entry | 1 | none |
| `deferred-write` | 2-3 cycles of the slow clock, or the next update or blank | 1, across two clocks | per compare write |
| `clock-switch` | firmware's decision | the core and the tick; untold, every bus-clocked peripheral; 0 on their own clocks | the switch itself |
| `byte-interrupt`, `byte-poll` | one character time once a byte starts; a burst's start not at all | 1 | none |
| `burst-ring` | half and full from the baud rate once bytes flow; idle one character after the last | 2-3 (UART, DMA, RAM) | Zephyr's next buffer per complete; none in a ring |
| `line-reconfigure` | firmware's decision | 1 | per probe, 0.8-2 /s while searching |
| `transfer-interrupt` | radio one interval ahead; USB and Ethernet not at all | 1-2 | radio channel and addresses per event; endpoint per transfer |
| `sampling-ring` | every instant one timer or conversion period ahead | 3 (timer, ADC, DMA), the core per half buffer | none |
| `sampling-poll` | one conversion time after the start | 1 | the sequence per read call |
| `event-chain` | a frame's bits before it starts; a chain's instants one period ahead | 2-6 | the DMA and timer per frame (DShot), the radio per event (NimBLE) |
| `pin-edge`, `pin-scan` | not known (an outside edge); scans 1 ms ahead | 2-3 (pin, EXTI, NVIC) | the line's mask per press burst |
| `sleep-wake` | the waking source's | the core | SLEEPDEEP per idle with power management |

Across patterns:
- **Rates** span five decades: 0.5 /s (an idle tickless timer) to 43 000 /s (ADC results) and 27 200 /s (DShot's
  compare writes); the CPU-visible rate is the hardware rate over a buffer of 16 to 256.
- **Known ahead** is the rule for what the chip produces (periods, compares, frames, conversions) and the exception for
  what comes from outside (received bytes, edges, USB, Ethernet).
- **Reach** is one block for most changes; the chains of 3-6 blocks run with no CPU.
- **Reconfiguration** concentrates in two places: a timer's compare per deadline, and a DMA re-armed per frame.
- **Clocks of their own:** the 32.768 kHz clock beside a 160 MHz core (a period of 30 517 578.125 ps, not a whole
  picosecond), 4 096 and 131 072 Hz tick clocks, and kernel clocks that a core switch doesn't reach.

So the benchmarks cover: periodic instants known from start-up and deadlines moved both ways per event; counters read
at any instant; a write that takes effect cycles of a slow clock later; a clock switch that one timer follows and
another doesn't; bytes at a baud rate with gaps, idle detection, and a rate changed at run time; conversions triggered
by a timer with no CPU; a chain of three blocks; edges from outside, sampled by a scan and captured with a timestamp.

## Weights
Each program has one vote, split among its patterns by rate times work per event over the program's sum (the
readers' "steady state" sections, all **[E]**). The 22 programs whose main use has a signal pattern vote; LittleFS,
nanopb, CMSIS-DSP, TFLM with CMSIS-NN, Mbed TLS (a handshake reads the time a few times), MCUboot (boot only), and
TF-M (nothing routed on the U585) have none ([Decisions](#decisions), 7). Cube's vote is the mean of three examples,
since a HAL has no single deployment ([Decisions](#decisions), 6).

| Program (kind) | Shares | Derivation |
|---|---|---|
| FreeRTOS (rtos) | `periodic-tick` 1.00 | the default build is not tickless |
| ThreadX (rtos) | `periodic-tick` .85, `sleep-wake` .15 | 100 ticks of about 30 instructions, one wake per tick |
| NuttX (rtos) | `periodic-tick` .75, `byte-interrupt` .20, `sleep-wake` .05 | nsh: 100 ticks of 300 instructions, 10-20 console bytes /s |
| Zephyr (rtos) | `time-read` .60, `byte-poll` .25, `deadline-compare` .12, `sleep-wake` .02, `sampling-poll` .005, `pin-edge` .005 | the timer tests' **[M]** 2 M reads /s (facts §2); console 100 bytes /s |
| Embassy (rtos) | `burst-ring` .35, `deadline-compare` .25, `byte-interrupt` .20, `sleep-wake` .10, `sampling-poll` .05, `pin-edge` .05 | the U585 tests |
| Cube (hal) | `periodic-tick` .37, `byte-interrupt` .32, `sampling-ring` .31 | the mean of three examples: ADC_DMA_Transfer (.08, 0, .92), UART_TwoBoards_ComIT sending (.03, .97, 0), GPIO_IOToggle (1.00, 0, 0; facts §2) |
| NXP (hal) | `byte-interrupt` .93, `periodic-tick` .07 | LPUART at 115 200 baud with a 1 kHz PIT |
| nrfx (hal) | `burst-ring` .64, `sampling-ring` .27, `deadline-compare` .09 | UARTE into 64-byte buffers, SAADC at 10 kHz, an RTC compare at 32 Hz |
| pico (hal) | `deadline-compare` .62, `byte-poll` .38 | `sleep_ms(250)` and a polled UART |
| ESP (hal) | `clock-switch` .77, `periodic-tick` .19, `byte-interrupt` .04 | frequency scaling at 200 /s, 100 Hz tick |
| MSPM0 (hal) | `periodic-tick` 1.00 | a periodic timer with sleep-on-exit |
| lwIP (stack) | `transfer-interrupt` .99, `deadline-compare` .01 | 1 Mbit/s received |
| TinyUSB (stack) | `line-mask` .75, `transfer-interrupt` .25 | CDC in a superloop at 8 000 packets /s |
| NimBLE (stack) | `transfer-interrupt` .65, `deadline-compare` .30, `flag-poll` .04, `clock-switch` .01 | one connection, empty PDUs |
| OpenThread (stack) | `deadline-compare` .97, `transfer-interrupt` .03 | a sleepy end device: the 1 s tick and the timer lists |
| FatFs (stack) | `transfer-interrupt` .50, `periodic-tick` .50 | the SD driver's DMA-complete flag polled against the tick |
| coreMQTT (stack) | `time-read` 1.00 | one time read per process-loop call |
| PX4 (large) | `deadline-compare` .30, `sampling-poll` .25, `pin-edge` .20, `event-chain` .15, `burst-ring` .07, `line-reconfigure` .03 | a flight, DShot, IMU at 400 Hz |
| ArduPilot (large) | `deadline-compare` .74, `sampling-ring` .13, `event-chain` .11, `burst-ring` .02 | a copter flight; the bus threads' period wakes and the tickless kernel |
| MicroPython (large) | `periodic-tick` .97, `byte-interrupt` .03 | the REPL at rest |
| ZMK (large) | `pin-scan` .98, `pin-edge` .01, `deadline-compare` .01 | typing at 5 keystrokes /s: 500 scans /s against 5 interrupts |
| LVGL (lib) | `periodic-tick` .60, `deferred-write` .20, `event-chain` .20 | animating: the 1 ms tick and timers, the frame's address swap, the DMA2D copy |

| Pattern | Votes | Kernel |
|---|---:|---|
| `periodic-tick` | 6.30 | `A-irqbench-kernels`; K1 runs its polled form without its votes |
| `deadline-compare` | 3.41 | K2 (polled form), and `A-irqbench-kernels` |
| `transfer-interrupt` | 2.42 | `A-irqbench-kernels` |
| `byte-interrupt` | 1.72 | `A-external-connections` (K3's before the cut, 2026-12-13), and `A-irqbench-kernels` |
| `time-read` | 1.60 | K1 |
| `burst-ring` | 1.08 | `A-external-connections` (K3's before the cut, 2026-12-13) |
| `pin-scan` | 0.98 | `A-external-connections` (K5's before the cut, 2026-12-13) |
| `clock-switch` | 0.78 | K6 |
| `line-mask` | 0.75 | `A-irqbench-kernels` (NVIC writes) |
| `sampling-ring` | 0.71 | K4 |
| `byte-poll` | 0.63 | `A-external-connections` (K3's before the cut, 2026-12-13) |
| `event-chain` | 0.46 | K5 |
| `sleep-wake` | 0.32 | `A-irqbench-kernels` |
| `sampling-poll` | 0.305 | K4 |
| `pin-edge` | 0.265 | `A-external-connections` (K5's polled capture before the cut, 2026-12-13), and `A-irqbench-kernels` |
| `deferred-write` | 0.20 | K2 |
| `flag-poll` | 0.04 | `membench-registers` R1 |
| `line-reconfigure` | 0.03 | `A-external-connections` (K3's before the cut, 2026-12-13) |
| **Sum** | **22.00** | the polled kernels 7.465 (12.17 before the cut); `A-external-connections` 4.705; `A-irqbench-kernels` and `membench-registers` 9.83 |

## Benchmarks and kernels
One benchmark, `sigbench`, built as membench's parts are: one ELF per kernel, `sigbench-<kernel>`, and a mix
`sigbench` in the proportions below (MA, Decisions 3; [Decisions](#decisions), 8). Each kernel polls; none takes an
exception or runs `WFI` or `WFE`: sim has no interrupt controller in this milestone ([Done when](signal-profile.md)).
Each observes its signals only through registers its bench models set at their instants, and checks itself.

A kernel's proportion is its patterns' votes over the polled kernels' sum, 7.465. The votes of `periodic-tick`, a
pattern firmware runs by its interrupt, don't go to K1, which runs its polled form without them; they go, with the
interrupt-only votes, 9.83 in all, to `A-irqbench-kernels` and `membench-registers` ([Decisions](#decisions), 2). The
milestone keeps internal connections only, signals between models of one chip, levels and clocks
([Decisions](#decisions), 9): the patterns whose signals cross a chip's pins, 4.705 votes, go to
`A-external-connections`, and the polled kernels' sum went from 12.17 to 7.465.

| Kernel | Patterns (votes) | Proportion **[E]** |
|---|---|---:|
| K1 `periodic` | `time-read` 1.60; `periodic-tick`'s polled form, no votes | 1.60 / 7.465 = 21.4 % |
| K2 `deadline` | `deadline-compare` 3.41, `deferred-write` 0.20 | 3.61 / 7.465 = 48.4 % |
| K4 `sampling` | `sampling-ring` 0.71, `sampling-poll` 0.305 | 1.015 / 7.465 = 13.6 % |
| K5 `chain` | `event-chain` 0.46 | 0.46 / 7.465 = 6.2 % |
| K6 `clocks` | `clock-switch` 0.78 | 0.78 / 7.465 = 10.4 % |

The proportions sum to 100.0 %. Moved out to `A-external-connections` (the human, 2026-12-13; why: external
connections, a UART line and a pin input among them, are a concern of their own, handled in their own milestone):

| Was | Patterns (votes) | Why external |
|---|---|---|
| K3 `serial` | `byte-interrupt` 1.72, `burst-ring` 1.08, `byte-poll` 0.63, `line-reconfigure` 0.03 | two UARTs over a line between them |
| K5's matrix | `pin-scan` 0.98, `pin-edge` 0.265 | a pin matrix and a pin's edges, inputs from outside the chip |

The proportions before the cut (12.17 votes): K1 13.1 %, K2 29.7 %, K3 28.4 %, K4 8.3 %, K5 14.0 %, K6 6.4 %.

The proportions weigh firmware's work, as membench's do; each kernel runs its hardware events at the rates the study
found, so that sim's cost per hardware event shows in the window ([Decisions](#decisions), 1):

| Kernel | The rates it runs |
|---|---|
| K1 | periods of 1 ms and 10 ms (the 1 000 /s and 100 /s ticks), a 32-bit counter read between |
| K2 | deadlines from 0.5 /s to 10 000 /s, at most the 16-bit range ahead; the slow timer at 32.768 kHz beside the bus clock |
| K4 | a timer trigger at 1 000 /s and 20 000 /s; back to back at 43 000 results /s; the ring's half every 16 results |
| K5 | DShot600: a bit every 1.67 µs, 16 bits per frame, 400 and 800 frames /s, so 6 800 to 13 600 timer updates /s and a capture per edge |
| K6 | source switches up to 200 /s, between 48 MHz and 120 MHz |

| Kernel | What it does | Firmware's polled form | What firmware observes, and how | Guest time | Keeps of its context |
|---|---|---|---|---|---|
| K1 `periodic` | a timer on the bus clock reloads at its period; firmware counts periods by polling its wrap flag (cleared by the read), reads the counter wrap-safe (value, flag, value) into a 64-bit time every few periods, and every N periods changes the period with a forced update | Cube LL's `LL_mDelay` polls SysTick's COUNTFLAG (`stm32u5xx_ll_utils.c:233-255`, 47 call sites in the LL examples); `LL_TIM_IsActiveFlag_UPDATE` (H4); Zephyr's and Embassy's busy waits (R18) | the wrap flag the model sets at each wrap's instant; the counter's value at the read's instant. It checks that the periods counted equal the counter's elapsed time over the period, exactly | yes; the result doesn't depend on it while a poll is shorter than a period | the tick's count without its handler; time base as facts B |
| K2 `deadline` | a sorted list of 8-32 deadlines in timer ticks; firmware writes the earliest into a compare, clamped to a 16-bit range (far ones take intermediate matches), polls the match flag, runs the due nodes, adds nearer ones (the compare moves earlier) and cancels (later); a quarter go to a second timer on a 32.768 kHz clock, whose compare write sets an acknowledgment flag 2-3 slow cycles later, polled, and whose bus clock firmware gates off while its list is empty | the head against a counter in lwIP's `NO_SYS` loop, OpenThread's main loop, pico's `busy_wait_until` (P1, P12, H6); Cube's LPTIM driver polls `ARROK` and `CMPxOK` (`stm32u5xx_hal_lptim.c:303-447`); Embassy polls `CMPOK` (R3); Cube's USB PD port sets a compare at now plus a delay and reads its flag (`usbpd_devices_conf.h:100-119` of the B-U585I-IOT02A USB PD applications; the caller is in an absent library) | the match flag and a match capture register the model latches at the match's instant; the acknowledgment flag. It checks that each capture equals its deadline and that the deadlines ran in order | yes, through the counter only | no interrupt: a match is a polled flag |
| K4 `sampling` | a timer's update triggers a converter at 1 000 /s and 20 000 /s, which samples an analog input (a piecewise-linear ramp and a 64-entry table, in µV) and pushes each code into a 32-entry ring with a count and half and full flags; firmware polls the count and folds the new codes; a second phase starts conversions by software and polls end of conversion; a third converts back to back on the converter's own clock, 43 000 results /s | `HAL_ADC_PollForConversion` (H9), `HAL_DMA_PollForTransfer` (H10), Embassy's `blocking_read` (R14), the ring's count (R15) | the codes and the count, set at each conversion's end; it checks the codes against the input's value at each sampling instant, which the firmware computes from the period | yes; codes depend only on the instants in timer ticks | the DMA ring as a FIFO with a count |
| K5 `chain` | per frame, 400 or 800 frames /s, firmware loads a table of 16 pulse widths, a bit every 1.67 µs; a timer's update steps a second timer through the table (DShot's DMA to the compare registers), whose output pin is captured with a timestamp per edge by a third timer; firmware polls the capture count and checks every width | input capture flags (`TIM_InputCapture_Init`, H11) | the captured timestamps; widths must equal the table exactly | yes | the chain runs with no CPU between frames; no DMA model, the timer steps its own table |
| K6 `clocks` | a clock model with two sources and a divider feeds the core and the bus; timer A runs on the bus clock, timer B on a kernel clock of its own; firmware switches the source every few hundred periods, polls the switch's status, recomputes A's reload, and leaves B; after switching back it checks A's phase | the switch's status polls of every `clock-switch` site (H2, R8) | A's and B's counts at reads; it checks that B's rate stays and A's follows the switch, and that A keeps its phase on the source's grid | yes: the core's clock itself changes in sim | firmware recomputes only the tick, as the HALs do |

What none keeps: interrupts, their handlers' work, and sleep (`A-irqbench-kernels`, below); the RTOS's scheduling
around the timer; a DMA controller (the FIFOs with counts stand in); a signal that crosses the chip's pins
(`A-external-connections`: K3's line between two UARTs, K5's former pin matrix).

### For A-irqbench-kernels
The interrupt versions, for the NVIC's milestone: `periodic-tick` at 100 and 1 000 /s with its handler's work;
`deadline-compare` with its match interrupt and the list's re-arm; `byte-interrupt` per byte and per FIFO threshold;
`burst-ring`'s half, full, and idle interrupts; `transfer-interrupt` at 1 500-4 400 instructions per event;
`pin-edge`; `sleep-wake` (`WFI` under PRIMASK, `WFE` with the interrupt taken); `line-mask`'s NVIC writes per loop
pass. They carry 9.79 votes: `periodic-tick` 6.30, `transfer-interrupt` 2.42, `line-mask` 0.75, and `sleep-wake`
0.32; `flag-poll`'s 0.04 stay with `membench-registers` R1. The interrupt versions of `deadline-compare`,
`byte-interrupt`, `burst-ring`, and `pin-edge` take their weights in that milestone; their votes here stay with the
polled kernels, since firmware has their polled forms.

## Weights that need runs
None was made, and the marks stay **[S]** and **[E]** ([Decisions](#decisions), 5): no weight a proportion depends on
is unbounded where QEMU's mps2 machines could count it. Ordered by how far a proportion moves:

| # | Weight | Moves | On mps2 |
|---|---|---|---|
| 1 | Cube's main use: which examples stand for the HAL | K3 and K4 by up to 3 points | no: the B-U585I-IOT02A's peripherals |
| 2 | PX4's and ArduPilot's deadline rates (L1, L4) | K2 by about ±2 points | no: their boards; their kernels' submodules are empty |
| 3 | the Zephyr test images' timeout rate | `deadline-compare` against `time-read`, inside Zephyr's vote | yes: `mps2/an521/cpu0`, as MA run 1; MA run 1 measured 11 SysTick accesses per expiry |
| 4 | the RTOS ticks' work per interrupt | none while each RTOS's vote is mostly one pattern | yes: FreeRTOS on `mps2-an505`, Zephyr on `mps2-an521` |
| 5 | TinyUSB's mask pairs per loop pass | `line-mask` against `transfer-interrupt` | no: no USB controller |

Runs 3 and 4 would follow MA run 1's method (`-icount shift=6,sleep=off`, two runs giving the same counts); none is
planned.

## For feature 2
What a bench model needs on each competitor to run each kernel. One C model per bench peripheral, as memory-access's
6a hosted one on QEMU, Renode, and Unicorn (`bench-peripherals-competitors.md`:12-14); every model here needs time.
The table is feature 2's, before the cut of 2026-12-13 ([Decisions](#decisions), 9): K3's UARTs and K5's pin matrix
have moved to `A-external-connections`.

| Kernel | Bench models | Needs time | QEMU, Renode, Unicorn |
|---|---|---|---|
| K1 | a timer: counter, period, wrap flag cleared on read, forced update | yes | the C model computes the counter from its time base at each access; the same on all three |
| K2 | two timers: compare, match flag, match capture, a 16-bit range; the slow one's write acknowledgment 2-3 of its cycles later and a clock gate | yes | as K1; the acknowledgment is a later instant of the model's own time |
| K3 (before the cut; now `A-external-connections`) | two UARTs with a line between them: divider, format, a 16-byte receive FIFO with a count, TX empty, idle, framing and parity errors | yes | both ends in one C model: the receiver samples the transmitter's edges at its own divider, so a mismatch gives the same errors everywhere |
| K4 | a timer with a trigger output, a converter with an analog input table and a ring with a count | yes | the converter's instants are the timer's, in the model's time |
| K5 | three timers: one steps a second through a width table, the third captures its pin; before the cut, a pin matrix driven by an edge list, now `A-external-connections` | yes | all in one C model |
| K6 | a clock model with two sources and a divider, two timers | yes | the competitors can't change their core's clock; the model changes only its timers' rates, and the kernel's result must not depend on the core's |

The time base, which feature 2's note decides ([Risks](signal-profile.md#risks)):
- **6a's access count** (`bench-peripherals-competitors.md`:127-129): every competitor, plain QEMU and Unicorn
  included, makes the same accesses, so the models' instants are the same everywhere and need no instruction hook. A
  model's time advances only when firmware accesses a bench model, so a kernel must poll (each does).
- **The guest's instructions:** QEMU with `-icount` and Renode count them; plain QEMU's device sees host time, and
  Unicorn needs a hook per instruction or runs bounded by a count. The rehosting papers count time in executed blocks
  this way ([Prior work](#prior-work)).

The kernels' rates ([Benchmarks and kernels](#benchmarks-and-kernels)) are guest time in sim; on a competitor each is
the same count of bench clock cycles on the time base feature 2 chooses.

In sim the bench models run on clocks of rational period, so a kernel's checksum comes from the firmware's own check,
never from a count one simulator gave (`FAILED_APPROACHES.md`, "A per-timer event-count tolerance from one
simulator"): each kernel's printed values are counts, captures, and codes in its bench clock's units, which are
the same under either time base, and never the number of polls. The cycle budget, per platform clock
(`FAILED_APPROACHES.md`, "A timer workload that saturates the core"): each event's period must exceed the firmware's
poll and handling per event, about 10-40 instructions or 2-6 accesses here, with a margin of 4; with the access count
an event's period (K5's: a DShot600 bit's time) is at least 24 accesses; the competitor build checks every rate against
it before a run.

## The milestone's uses of the kernels
Each item of the milestone that rests on the kernels, and the kernels that exercise it:

| Item | Kernels |
|---|---|
| the level value type (flags, pins, trigger lines) | K1, K2, K4, K5 |
| the clock value type: a rational period, an anchor | K1, K2, K4, K5, K6; a 32.768 kHz clock in K2 |
| clock gating | K2 (the slow timer's bus clock off while idle) |
| a divider on its source's grid, a mux that keeps its sources anchored | K6 |
| a core clock of 48 MHz or 120 MHz | K6 (the two sources) |
| the core consuming its clock; a revision of it ending a run | K6 |
| an analog form: piecewise linear, a sample table | K4; not built since the human dropped analog forms (2026-12-11): K4's converter holds its input itself |
| a UART frame's edges known ahead | none since K3 moved to `A-external-connections` (2026-12-13): a line between two UARTs is external |
| a replayed edge list | none since K5's pin matrix moved to `A-external-connections` (2026-12-13): a pin input is external |
| a run-time decoder: a UART's, reconfigured at a divider or format write | none: not built since the human dropped decoders (2026-12-11), and K3 moved to `A-external-connections` (2026-12-13) |
| a static decoder on the wiring | none: not built, stays design in the concept |
| a clock's run-time reconfiguration | K6; K1 (a period change) |
| the sample before an edge; a cascade a cycle per stage; the order at one instant | K4 (trigger and conversion), K5 (three timers in a chain) |
| a callback that moves a slot earlier, or later | K2 (every compare write) |
| the run's end at the agenda's head | every kernel |
| feature 5's wake per revision against a slot update | K5 (a chain per pulse), K4 (a trigger per sample) |
| host instructions per wake-up | every kernel |
| host instructions per revision | K4, K5, K6 |
| host instructions per callback's check | K2 (each register write) |
| the core's event input; a sleeping core woken by a core input | none: not built, stays design with `A-nvic-scb-systick` |
| interrupt lines as core inputs | none: not built, stays design with `A-nvic-scb-systick` |

The items with "none" are dropped from the milestone's build and stay design in the concept ([Decisions](#decisions),
4), or go with the external connections to `A-external-connections` ([Decisions](#decisions), 9).

## What bears on the concept
For features 3 to 6; none of it shapes a kernel.
- **Lines rise while masked as the rule.** Every idle wake-up of the RTOSes pends under PRIMASK (R5); USB's
  start-of-frame flag rises 1 000 /s with its interrupt off (P4); TinyUSB masks its line 1-2 M times /s (P5); ZMK holds
  a level masked for a key's hold (L16). If a revision of a core input ends the core's run, its cost is paid per rise,
  masked or not ([the core](concept.md#the-core)).
- **Deadlines move both ways at up to 10 k/s** (L1, L4): a compare written per expiry and per new earliest timeout,
  earlier or later, through a callback. The check on the callback path and the slot's update cost per compare write
  ([timed events](concept.md#timed-events-and-the-core)); a scan per deadline cost +2.9 k host instructions per
  interrupt in legacy.
- **Far deadlines wake at the counter's clamp** (104.7 ms, 2 s, 49.2 ms): a model's own wake-up with no change firmware
  sees, until the deadline is in range.
- **Chains of 3-6 blocks with no CPU, at 6 800 to 43 000 events /s** (L5, H10, H12, P7): each event is a change of a
  line between models, so the cost of a wake per revision against a slot update ([signals](concept.md#signals)) is
  paid at these rates; a chain takes a cycle per stage by the sample before the edge.
- **Writes that take effect later:** the LPTIM's 2-3 slow cycles, a timer's preload at its next update, LTDC's address
  at the next blank (R3, H4, LB2). Each is a consumer's latency on its own clock, as the concept places it.
- **A clock change reaches its consumers untold:** UART dividers and timer prescalers stay, so their rates change
  (H2, L15); with a baud mismatch the receiver must give framing errors, as the concept's UART symbol carries them
  ([conversions](concept.md#conversions)).
- **Clocks that aren't whole picoseconds:** 32.768 kHz (30 517 578.125 ps), with 4 096 and 131 072 Hz ticks beside a
  160 MHz core (R3, R4): the rational period of [clocks](concept.md#clocks) is needed by firmware's own clocks, not only
  by 48 and 120 MHz.
- **What comes from outside isn't known ahead:** received bytes, edges, USB, Ethernet. In this milestone a bench model
  produces them, known ahead; host input waits for `A-host-input`.
- **The core's event input:** no firmware here needs it (see [The event input](#the-event-input)). Where it occurs, a
  coprocessor drives it (H15), or another core, or the exclusive monitor on RP2350 (H16).

## Decisions
The human's, 2026-12-09, on this draft's eight questions:
1. Shares stay by firmware's work, as membench's; each kernel runs its hardware events at the rates the study found.
   Why: sim's cost per hardware event then shows in the window, without a second weight.
2. Votes of a pattern firmware runs by its interrupt don't go to a polled kernel: `periodic-tick`'s 6.30 go to
   `A-irqbench-kernels`, and the polled kernels share 12.17. Why: a polled kernel weighs only what firmware polls.
3. The event-input check's answer is agreed: no idle kernel here, and feature 5 builds no event input. Why: the
   pattern occurs in one project, on another chip.
4. The uses no kernel exercises are dropped from the milestone's build and stay design in the concept: a static
   decoder on the wiring; a sleeping core woken by a core input and the event input, and interrupt lines as core
   inputs, both with `A-nvic-scb-systick`. Why: only what the kernels use is built.
5. No runs; the marks stay **[S]** and **[E]**. Why: no proportion moves by more than about 3 points on a weight an
   mps2 run could count.
6. Cube's vote is the mean of three examples. Why: a HAL has no single deployment.
7. 22 votes: the seven programs without a signal pattern in their main use have none. Why: they have no work to split.
8. One benchmark, `sigbench`, with six kernels and a mix. Why: as membench's parts, one ELF per kernel and their mix.

The human's, 2026-12-13:

9. The milestone keeps internal connections only, signals between models of one chip (levels and clocks), so
   `sigbench` keeps only kernels whose signals are internal: K3 `serial` goes, and K5 keeps its timer chain without
   the key matrix; the votes of `byte-interrupt`, `burst-ring`, `byte-poll`, `line-reconfigure`, `pin-scan`, and
   `pin-edge`, 4.705, go to `A-external-connections`, and the proportions are the remaining patterns' votes over 7.465.
   Why: external connections, a UART line among them, are a concern of their own, handled in their own milestone.
