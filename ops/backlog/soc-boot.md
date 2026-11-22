# Milestone: soc-boot
Goal: boot the full STM32U585 SoC: unmodified Zephyr samples and STM32CubeU5 examples run on the u585 machine.

## Topic: boot-u585
Peripheral work the boot path still needs. Items that change a requirement's status run the spec pipeline first.

- `A-rcc-prescalers`: promote RCC-060-hpre-decode, RCC-061-ppre-decode and RCC-062-timer-clock-x2 from stub to modeled (HPRE/PPRE1-3 decode on CFGR2/CFGR3 writes, +1 hclk latency, recomputed hclk/pclk and gated lines, x2 timer clock for TIM2..4), new L3 file tests/rcc_prescalers.rs; spec pipeline first (human 2026-11-01 rcc-prescalers (a))
- `A-rcc-sysreset`: software reset through RCC (SYSRESETREQ, RCC-075, a stub today) and the reset-cause flags that survive it (RCC-074 retention); spec pipeline first; the protected bench.rs and full_wiring.rs pin rcc.sysresetreq as an open input and change with it (human 2026-10-30 board-sysresetreq (a))
- `acceptance-boot-aes`: acceptance-boot steps S12-S14, the AES peripheral (Cube example CRYP_AES_GCM); the rest of acceptance-boot is on main (9d45ccf8) (human 2026-10-30 acceptance-boot-scope)
- `A-flash-full`: the full FLASH peripheral: program/erase and wait-state timing with an ICACHE hit/miss model; design question: where on the access path the wait states are charged, and the JIT fetch cost (human 2026-10-25 option (d))
- `A-hw-checks`: collect every HW-CHECK deviation (spec conflicts settled by the unclear-source rule) in crates/sim-periph-stm32/spec/hw-checks.md: id, peripheral, question, our choice, evidence, the board test that settles it; first entries CONFLICT-RCC-15/-17/-18/-19, PWR-023/026/030/031; it waited for acceptance-boot, now on main; check the overlap with ops/hw-capture-queue.md first (human 2026-10-29)
- `A-usart-rx-dma-test`: an L3 test that USART3/UART4 RX DMA request lines 28/30 fire on received data (today they are tested only as must-not-fire); host input now exists (A-machine-2); spec pipeline (old NOTES.md debt, docs_sync_pending)
- `A-full-register-windows`: the Full board places GPIOx and USARTx with addr(), so their windows are the register block (0x34) instead of the 1 KB of RM0456 (USART-001-register-windows, GPIO-001-port-windows); accesses 0x40004834..0x40004BFF fall outside the window; spec pipeline first (decentralized-process, A-docs-text-2)
- `A-rcc-backup-reset`: RCC_BDCR.BDRST drives a backup-domain reset output that the boards wire to PWR's `backup_reset` input (PWR-035, PWR-036); today nothing drives that input and the boards list `("pwr", "backup_reset")` as an open input; spec pipeline first (human 2026-11-14, reactive-state phase 3 reconciler 2)
- `A-gpio-gated-access-test`: the L3 test `rcc_054_gated_bus_access` for GPIOA: an access to GPIOA behind RCC's gate while GPIOAEN is clear; USART1 and FLASH have theirs (`usart1_gated_by_usart1en`, `flash_gating`); deferred in crates/sim-periph-stm32/tests/DEFERRED.md; spec pipeline (reactive-state 4.13b2 reconciler)
- `A-usart-subword-test`: the L3 test `usart_118_subword` of USART-118 (the same subword middleware in front of the USART in its harness), planned and not written (crates/sim-periph-stm32/tests/usart/DEFERRED.md); spec pipeline (reactive-state 4.13b2 reconciler)

## Topic: firmware-suite
Open steps of A-firmware-suite (state.json on main 8625e2a6; the earlier steps are on main):
- S6: Zephyr latency_measure and thread_metric (human 2026-10-28).
- S7: CMSIS-DSP kernels with reference outputs; Zephyr tests/arch/arm as fidelity regression tests (human 2026-10-28).
- S8: harness for the Embassy and Zephyr driver tests: RAM loader (ELF entry in SRAM), RTT reader and defmt decoder,
  loopback PD8-PD9/PE15-PE14, Zephyr tests/drivers/* build, arch.common.semihost --force-platform (human 2026-10-30
  D-embassy-zephyr-drivers).
- S9: Twister dependencies into env/python-requirements.lock and drop /cache/pyextra (with the next env change; image
  and corpus rebuild about 25 min); CMSIS CoreValidation U585 memory-map overlay, Target layer (human 2026-10-30).

- `A-firmware-suite`: Zephyr samples for b_u585i_iot02a and STM32CubeU5 examples (FreeRTOS, HAL TIM/UART, CMSIS-DSP, mbedTLS), unmodified, pinned by hash, fetched by git and recorded in sources/manifest.toml; run in ./x profile as a set outside the speed baseline, one Zephyr and one CMSIS-DSP workload in gate statement 5 (tools/gate/perf-baseline.json); re-measure the perf items against it; decide S4 vs Zephyr boot (human 2026-10-26, 2026-10-28)

## Topic: memory-access
- `bus-filter-enforcement` (hold: parked): bus-filter enforcement (GTZC/MPCBB) together with MPU enforcement (A-mpu-enforce, a backlog note only); trigger: the first firmware that enables the MPU (human 2026-10-28)
- `A-ppb-ns-alias`: the core window non-secure alias 0xE002_xxxx (privileged RAZ/WI, unprivileged BusFault): the core declares extra alias windows (Cpu::ALIASES style) that the builder places and that answer by privilege, across sim-machine and sim-cortex-m; comes with TrustZone (human 2026-10-30 board-ppb-ns-alias (a))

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
and `ops/hw-capture-queue.md` (.claude/agents/reconciler.md).

- `A-hw-capture-design`: the capture design: which board and probe, how a capture is recorded, cited and turned into a test; input: the questions in ops/hw-capture-queue.md (human 2026-11-02 Hardware captures)
