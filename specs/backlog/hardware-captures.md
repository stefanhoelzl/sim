# Milestone: hardware-captures
Goal: settle the HW-CHECK questions on a real STM32U585 through the capture boards.

## Topic: fw-bridge
The thin bridge of the driver-module firmware (hardware/fw/README.md), its Rust host tool, and the probe features left
out of hardware-capture-fw, so a PC drives every
capture: the firmware knows only the driver module, the host tool the SoC board and its test units.

- `A-fw-failsafe`: probe lockout during a capture without a debugger (SWD floats, the bridge refuses), fail-safe power-down on heartbeat loss, USB suspend or detach, or watchdog (lines high impedance, clocks off, pull-ups off, rails off through the driver-part TCA9535), no line driven before SDA and SCL read high, GPIO 47 never driven (human 2026-11-13)
- `A-fw-ina226`: INA226 sampling on a firmware timer during a capture, timestamped into a buffer (human 2026-11-13)
- `A-fw-usb-scripted`: OTG_FS captures as scripted PIO sequences: the host tool encodes packets (CRC, bit stuffing, NRZI, SOF) and decodes captures; a PIO program waits for end of packet, then sends; no USB stack in the firmware (human 2026-11-13)
- `A-fw-swo`: SWO capture on GPIO 18 (UART mode): needs a host-loaded PIO UART program on the bridge, one bridge channel in write-ring mode with TRANS_COUNT TRIGGER_SELF and a lap counter (the bridge's `Stream` has no ring mode yet), and the host's SWO setup through probe-rs; no capture needs it yet (human 2026-11-13)
- `A-fw-embassy-main`: move to the embassy-rp release with pio 0.4 (human 2026-11-13); with pio 0.4 in, remove the two pio advisory ignores of hardware/fw/deny.toml, RUSTSEC-2024-0436 (paste, through pio-core 0.3) and RUSTSEC-2026-0173 (proc-macro-error2, through pio-proc 0.3) (human 2026-11-14)
- `A-fw-probe-rs-bincode`: remove the advisory ignore RUSTSEC-2025-0141 of hardware/fw/deny.toml (bincode 2.0.1, unmaintained, through probe-rs 0.32.0's `builtin-targets`) once a probe-rs release drops bincode, and move fw-host and fw-host-cli to that release (human 2026-11-16)
- `A-fw-led-target-powered`: an LED pattern for "target powered" (hardware/fw/README.md "LED and watchdog"; the slow blink now means a bridge session is open, so it needs another pattern), once the capture board lets the module sense the target's VDD; the pattern joins fw-core's `led` module (human 2026-11-14)
- `A-fw-reset-cause`: report why the module last restarted (watchdog timeout after a hang, panic, or normal) over USB, not on the LED (it shows only what the module can't report over USB, hardware/fw/README.md "LED and watchdog"). Notes from phase 3: watchdog scratch register 0 holds a mark, RUNNING written at boot, PANIC_MARK by the panic handler before `Watchdog::trigger_reset`, REBOOTING just before `reset_to_usb_boot` and RUNNING back if the boot ROM refuses; the boot ROM uses only scratch 2 to 7 and scratch 0 reads 0 after power-on (RP2350 Datasheet release 8 §5.2.4); embassy-rp's `start` selects a PSM reset, so REASON and the scratch registers survive (§7.2, §7.4.1, §12.9.5); the cause: PANIC_MARK with any REASON is a panic, REASON TimedOut with RUNNING a hang, every other combination normal (a boot ROM reboot leaves TimedOut with REBOOTING); read REASON and scratch 0 before writing RUNNING, right after `embassy_rp::init` (human 2026-11-14)

## Topic: hardware-captures
How values measured on a real STM32U585 settle the HW-CHECK deviations. The process keeps only the HW-CHECK tag
and specs/hardware/capture-queue.md (.claude/agents/reconciler.md).

- `A-hw-capture-design`: the capture design: which board and probe, how a capture is recorded, cited and turned into a test; input: the questions in specs/hardware/capture-queue.md but the ISA items 1, 4, 5, 6, 9, 10, 11, and 23, which the hw-oracle milestone answers on a NUCLEO-U575ZI-Q (specs/planned/hw-oracle/README.md): the peripheral and timing captures (TIM, GPDMA, RCC, ICACHE, cycle costs, USART) and the characterization of the core's system blocks (SysTick, DWT, FPB, the security registers; item 8 and the values specs/planned/hw-oracle/spikes/board.md read with a debugger) (human 2026-11-02 Hardware captures, 2026-12-06)
- `A-vectors-fuzz`: `./x vectors fuzz SECONDS`: random instruction words and states into a scratch inputs file, recorded on the board, the simulator's ISA-test comparison on them, and the first divergence printed as an input line to add as a fixed row, like `./x fuzz`; the safety net for a plan that takes the ISA from the decoder it tests (specs/planned/hw-oracle/plan-from-decoder.md, the human 2026-12-06)
