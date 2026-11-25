# Milestone: soc-boot
Goal: boot the full STM32U585 peripheral by peripheral (NVIC and SysTick, RCC and PWR, TIM, GPIO, USART, GPDMA, FLASH and ICACHE): unmodified Zephyr samples and STM32CubeU5 examples run.
Depends on: cortex-m-core

## Topic: core-exceptions
- `A-bfhfnmign-resume`: an ignored precise BusFault with CCR.BFHFNMIGN resumes after the instruction, and DDI0553 §E2.1.294 still performs the base write-back and the later beats of LDM/POP/STM, which legacy skipped: the core resumes such a bus fault mid-instruction (human 2026-10-30)
- `A-exc-return`: exception return through EXC_RETURN in Handler mode, from BX, POP, LDM, and LDR into the pc (DDI0553 §B3.22, BXWritePC, LoadWritePC); sim-isa-armv8m treats every EXC_RETURN value as an address until the exception model (cortex-m-core feature 2 diff read)
- `A-stack-limit-check`: the MSPLIM and PSPLIM check, which raises STKOF, with the 400 `stkof.json` L1 vectors; sim-isa-armv8m stores the limits only (cortex-m-core feature 2)
- `A-vector-table-data-read`: TakeReset and exception entry read the vector table as a data access (`Vector[]`, AccType_VECTABLE, DDI0553 §E2.1.426 line 9); sim-isa-armv8m reads it through `Code::fetch`, so a vector table moved into SRAM by VTOR would lock up (cortex-m-core feature 3 diff read)
- `A-thumb-fp-move`: the FPU feature takes the FP pseudocode and the TestFloat oracle from `legacy/crates/sim-isa-thumb/` into sim-isa-armv8m and deletes that legacy crate (cortex-m-core feature 6 kept it for this)
- `A-ppb-exclusives`: the M33 TRM §C.9 rule for exclusive accesses to the PPB, with the PPB (cortex-m-core feature 2 diff read)

## Topic: peripheral-specs
Spec work every peripheral feature meets. Spec-pipeline files change only through a fresh reconciler
(.claude/agents/reconciler.md).

- `A-svd-instance-requires`: the SVD reader's register list takes the union of the instances' fields, so a field one instance lacks (a `peripheral = ..` `remove`) reaches that instance's model unless the override file also gives it a `requires`, and a reset the instance's own override sets on that field's bits is lost (legacy's demo fixture: DEMO1 `CTRL.PRESC` and CTRL reset 0); every U585 removal (GPIOI pins 8..15, UART4/5) has its `requires` today: the SVD reader emits the `requires` of the block's `parameter` for a field one instance lacks, or refuses a removal without one (reactive-state sub-plan E, X3a)
- `A-docs-sync-peripheral-specs`: each peripheral feature's reconciler brings its spec in specs/hardware/stm32-periph/ to the rebuild's model API: legacy's attribute names (`#[input]`/`#[timer]` for `#[on(self.x)]`, `req.value` for `req.value()`) in gpio/decisions.md and gpdma/conflicts.md:98-100; GPIO reset as a system reinit, not `*self = Self::new()` (gpio/decisions.md, spec.md, tests.md); the RCC-077 note of rcc/spec-acceptance-boot.md (S7 added gpiob..gpioi_rst, usart3_rst, uart4_rst, and PWR, FLASH and ICACHE use the system reset with no RSTR bit; where the specs cite the boot trace of acceptance-boot S0, the corpus hello_world prints through semihosting, not USART3/UART4); port tables, RCC scope, and stale references inside requirements that no longer match the code; the protected Cite lines that still name builder-and-ports.md and uart.md rule numbers; and the old file name "hw-capture-queue N" in requirement notes (gpdma/spec.md:135, rcc/spec.md:120, 393) becomes "hardware-capture queue entry N" (merges A-docs-sync-on-attr, A-docs-sync-gpio-reset, and A-docs-sync-rcc-boot; decentralized-process, A-docs-text-2; feature 5 review)

## Topic: boot-u585
Peripheral work the boot path still needs. Items that change a requirement's status run the spec pipeline first.

- `A-rcc-prescalers`: promote RCC-060-hpre-decode, RCC-061-ppre-decode and RCC-062-timer-clock-x2 from stub to modeled (HPRE/PPRE1-3 decode on CFGR2/CFGR3 writes, +1 hclk latency, recomputed hclk/pclk and gated lines, x2 timer clock for TIM2..4), with their L3 tests; spec pipeline first (human 2026-11-01 rcc-prescalers (a))
- `A-rcc-sysreset`: software reset through RCC (SYSRESETREQ, RCC-075, a stub in legacy) and the reset-cause flags that survive it (RCC-074 retention); spec pipeline first; legacy's protected board tests pinned rcc.sysresetreq as an open input (human 2026-10-30 board-sysresetreq (a))
- `acceptance-boot-aes`: acceptance-boot steps S12-S14, the AES peripheral (Cube example CRYP_AES_GCM); legacy built the rest of acceptance-boot (human 2026-10-30 acceptance-boot-scope)
- `A-flash-full`: the full FLASH peripheral: program/erase and wait-state timing with an ICACHE hit/miss model; design question: where on the access path the wait states are charged, and the JIT fetch cost (human 2026-10-25 option (d))
- `A-hw-checks`: collect every HW-CHECK deviation (spec conflicts settled by the unclear-source rule) in one file beside the peripheral specs in specs/hardware/stm32-periph/: id, peripheral, question, the model's choice, evidence, the board test that settles it; first entries CONFLICT-RCC-15/-17/-18/-19, PWR-023/026/030/031; check the overlap with specs/hardware/capture-queue.md first (human 2026-10-29)
- `A-usart-rx-dma-test`: an L3 test that USART3/UART4 RX DMA request lines 28/30 fire on received data (legacy tested them only as must-not-fire); spec pipeline (old NOTES.md debt, docs_sync_pending)
- `A-full-register-windows`: legacy's full board placed GPIOx and USARTx with their register block (0x34) as their windows instead of the 1 KB of RM0456 (USART-001-register-windows, GPIO-001-port-windows), so accesses 0x40004834..0x40004BFF fell outside the window: the board places each window at its RM0456 size; spec pipeline first (decentralized-process, A-docs-text-2)
- `A-rcc-backup-reset`: RCC_BDCR.BDRST drives a backup-domain reset output that the boards wire to PWR's `backup_reset` input (PWR-035, PWR-036); in legacy nothing drove that input and the boards listed `("pwr", "backup_reset")` as an open input; spec pipeline first (human 2026-11-14, reactive-state phase 3 reconciler 2)
- `A-gpio-gated-access-test`: the L3 test `rcc_054_gated_bus_access` for GPIOA: an access to GPIOA behind RCC's gate while GPIOAEN is clear; USART1 and FLASH had theirs in legacy (`usart1_gated_by_usart1en`, `flash_gating`), this one was deferred; spec pipeline (reactive-state 4.13b2 reconciler)
- `A-usart-subword-test`: the L3 test `usart_118_subword` of USART-118 (the same subword middleware in front of the USART in its harness), planned and deferred in legacy; spec pipeline (reactive-state 4.13b2 reconciler)

## Topic: firmware-suite
- `A-firmware-suite`: Zephyr samples for b_u585i_iot02a and STM32CubeU5 examples (FreeRTOS, HAL TIM/UART, CMSIS-DSP, mbedTLS), unmodified, pinned by hash, fetched by git and recorded in sources/manifest.toml; profiled as a set outside the speed baseline, one Zephyr and one CMSIS-DSP workload in gate statement 5 (tools/gate/perf-baseline.json); re-measure the speed items against it; decide S4 vs Zephyr boot (human 2026-10-26, 2026-10-28)
- `A-firmware-suite-s6`: step S6 of A-firmware-suite (legacy built the earlier ones): Zephyr latency_measure and thread_metric (human 2026-10-28)
- `A-firmware-suite-s7`: step S7 of A-firmware-suite: CMSIS-DSP kernels with reference outputs; Zephyr tests/arch/arm as fidelity regression tests (human 2026-10-28)
- `A-firmware-suite-s8`: step S8 of A-firmware-suite: harness for the Embassy and Zephyr driver tests: RAM loader (ELF entry in SRAM), RTT reader and defmt decoder, loopback PD8-PD9/PE15-PE14, Zephyr tests/drivers/* build, arch.common.semihost --force-platform (human 2026-10-30 D-embassy-zephyr-drivers)
- `A-firmware-suite-s9`: step S9 of A-firmware-suite: Twister dependencies into env/python-requirements.lock, so the pinned environment needs no extra Python path of its own (with the next env change; image and corpus rebuild about 25 min); CMSIS CoreValidation U585 memory-map overlay, Target layer (human 2026-10-30)

## Topic: memory-access
- `bus-filter-enforcement` (hold: parked): bus-filter enforcement (GTZC/MPCBB) together with MPU enforcement (A-mpu-enforce, a backlog note only); trigger: the first firmware that enables the MPU (human 2026-10-28)

## Topic: pins-and-interfaces
- `pin-trace-observation`: architecture question for the human: how board tests observe pins and traces (legacy couldn't observe the GPIO BSRR writes of its S3-timdma scenario), likely through the pin interfaces
- `v2-uart-mechanism`: pin and UART design questions: the same signal on two pins (TX both, RX rule and trace), line-net parties when routing changes mid-character, the AF table per chip package, future-timestamped emits to nets (deferred by the human 2026-10-25); plus from A-usart-debt 2: MSBFIRST with parity (USART-029) and erratum e2_21_7 start-bit noise need the Symbol frame in transmission order
- `A-chip-muxes`: the chip's mux models: the GPIO alternate function mux (GPIO-060, GPIO-061), the EXTI, COMP and OPAMP muxes, and the I2C path through the GPIO mux; legacy built only the mechanism a mux needs (polled inputs, a value output over selection cells, the derivation-cycle check) and tested it with test mux models; spec pipeline first, since none of these models exists (human 2026-11-13 `DP3-mux-scope`)
- `A-bench-s2-bitbang`: software UART TX over GPIO (later SPI, I2C and UART RX with a pin partner) as a bench scenario for all simulators, edges validated through the pin view; comes with the pin interfaces
