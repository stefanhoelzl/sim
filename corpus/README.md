# Firmware corpus

Upstream firmware test suites, pinned in `suites.toml`, built inside the pinned dev image and cached as ELF
files plus a manifest. Agents only read the cache; a rebuild happens only through a version-bump work item
(env/README.md).

## Build

```
./x corpus                    # all suites, the source-only ones too (about 5 GB once); cached keys are skipped
./x corpus zephyr embassy     # some suites
./x corpus --keys             # print suite -> cache dir for this checkout (no fetch, no build)
./x corpus --jobs 8           # parallel jobs per suite (default: all cores)
./x corpus embassy --lock     # re-resolve overlays/embassy/Cargo.lock (only for an Embassy bump)
```

`./x corpus` runs `corpus/build.py` in the dev container and passes the image (`./x env --tag`) in as
`SIM_ENV_IMAGE`. A cold build of everything takes about 30-45 min on this machine (Zephyr ~20 min, Embassy ~5 min plus a one-off toolchain install, the rest seconds); network is needed for
the first fetch only.

## Cache layout (`/cache` = `cache/` of the host's [tool cache](../env/README.md#tool-cache))

| Path | Content |
|---|---|
| `src-aside/<suite>-<fetch key>/` | Upstream source at exactly the pinned commit (shallow). Zephyr: a west workspace (`zephyr/` + modules `hal_stm32`, `cmsis_6` only). Cube: plus submodules HAL driver, CMSIS device, BSP B-U585I-IOT02A, BSP Components/Common. A source-only suite: plus the `submodules` it lists. Never modified. |
| `corpus/<cache-key>/manifest.json` | Manifest (below). |
| `corpus/<cache-key>/<suite-dir>/*.elf` | ELFs (`zephyr/`, `embassy/`, `cmsis6/`, `cube/`). Zephyr also keeps each scenario's `.config`. |
| `corpus/<cache-key>/logs/` | `build.log` plus one log per failed target (and per CMSIS/Cube target). |
| `corpus/<cache-key>/twister.json` | Zephyr only: twister's report, including filtered scenarios. |
| `build/<suite>-<key16>/` | Intermediate build tree; deleted after a successful build (`--keep-build` keeps it). |
| `rustup-homes/<channel>/`, `cargo/` | Toolchain from Embassy's `rust-toolchain.toml` and the cargo registry (the image's own `RUSTUP_HOME` is not persistent). |
| `cmsis-pack-roots/<hash>/` | CMSIS packs (`CMSIS_PACK_ROOT`). |
| `ccache/` | ccache for Zephyr builds. |
| `pyextra-aside/<hash>/` | Python packages twister needs that the image lacks (see "Decisions"). |

A cache entry is written to `corpus/.tmp-<key>-<random>/` and renamed into place when complete, so a
`manifest.json` means the entry is final. Build failures of single targets are part of the entry (they are
recorded, not retried); only a suite-level error (fetch, toolchain) leaves no entry.

## Cache key

`cache-key = sha256(json({suite, repo, commit, config, env_image}, sort_keys))`, full hex digest, where

- `commit` is the pinned upstream commit from `suites.toml`;
- `config` is the suite's build config from `build.py` (recipe version, board/target/features, scope, build
  types, flags) **including the sha256 of the suite's overlay directory** `overlays/<suite>/`;
- `env_image` is the dev image (`localhost/sim-env:<tag>`), i.e. the hash of the environment definition.

A source-only suite's `config` is its kind's recipe version and its `submodules`; its source directory's fetch key does
not hold the image, so a new image writes a new manifest and fetches nothing.

Changing a pin, an overlay, the recipe or the image gives a new key; nothing is rebuilt otherwise. When the
build logic in `build.py` changes in a way that changes outputs, bump that suite's `recipe`.

## Manifest (`manifest.json`)

A source-only suite's manifest (below, "Source-only suites") is `suite, repo, ref, commit, cache_key, env_image,
kind ("source"), submodules[], source` (the source directory, relative to `/cache`). A built suite's:

```
suite, repo, ref, commit, cache_key, env_image, build_config, tools{arm-none-eabi-gcc, cbuild, zephyr_sdk},
<suite extras: zephyr filtered[], embassy rustc/toolchain_channel/enabled_features, cmsis6 memory_map>,
tests[]: {
  name, suite, commit, path (upstream dir), elf (relative to the entry), sha256 (of the ELF),
  build_config {...per target...},
  entry, load_segments[{vaddr, paddr, filesz, memsz, flags}], loads_to ["flash" | "sram" | "other (...)"],
  pass_fail {channel, pass, fail, ...}     # how the target reports its result
  (zephyr: testcases[], kconfig)
},
build_failures[]: {name, reason (first error line), log, ...}
```

## Overlays policy

Upstream trees are never modified. Everything we need lives in `overlays/<suite>/` and is applied from
outside; suites whose build writes into the source tree (CMSIS cbuild, Embassy's `Cargo.lock`) are built
from a copy under `/cache/build`.

| Overlay | Purpose |
|---|---|
| `overlays/zephyr/snippets/semihost-console/` | Zephyr snippet (`-DSNIPPET_ROOT=… -DSNIPPET=semihost-console`, passed through twister `-x`): `CONFIG_SEMIHOST=y`, `CONFIG_SEMIHOST_CONSOLE=y`, `CONFIG_UART_CONSOLE=n`. Console output = semihosting `SYS_WRITEC`. |
| `overlays/zephyr/snippets/hw-stack-protection/` | Zephyr snippet, applied together with `semihost-console` to the variant builds (`build.py` `ZEPHYR_VARIANTS`): `CONFIG_HW_STACK_PROTECTION=y` (MSPLIM/PSPLIM armed). |
| `overlays/zephyr/twister-requirements.txt` | Pinned twister deps missing from the image. |
| `overlays/embassy/Cargo.lock` | Lock file for `tests/stm32` (upstream commits none); builds use `--locked`. |
| `overlays/cmsis6/Validation.cbuild-pack.yml` | Pack lock: `ARM::Cortex_DFP@1.2.0` (`--frozen-packs`). Must stay comment-free: cbuild rewrites the file and `--frozen-packs` rejects any difference. |
| `overlays/cube/Makefile` | Generic headless gcc build of one example. `build.py` feeds it the sources, include paths, defines, linker script and `-O` level read from the example's upstream STM32CubeIDE project (`.project` / `.cproject`, Debug configuration). |
| `overlays/cube/examples.toml` | Which Cube examples are built and what each one visibly does (pass/fail criteria). |

## Built tests (env image `localhost/sim-env:c952ba006caf67ab`)

| Suite | Cache key (prefix) | Built | Build failures | Filtered by twister |
|---|---|---|---|---|
| zephyr | `84d3e30f99022c5c` | 81 | 0 | 64 |
| embassy | `dfbf439339f9ee38` | 18 | 0 | - |
| cmsis6 | `f71c58ac130ee18d` | 4 | 0 | - |
| stm32cubeu5 | `3054ea16cd1eca58` | 5 | 0 | - |

### Zephyr v4.4.2, `b_u585i_iot02a` (TrustZone off) + `semihost-console` snippet

All ELFs link to flash (0x08000000). Pass/fail: ztest prints `PROJECT EXECUTION SUCCESSFUL` / `PROJECT EXECUTION FAILED` over semihosting `SYS_WRITEC`; `sample.basic.helloworld` uses the console harness (regex `Hello World! (.*)`). Scenarios marked `ignore_faults` in the manifest provoke faults on purpose.

- `samples/hello_world`: sample.basic.helloworld; variant build with the `hw-stack-protection` snippet: sample.basic.helloworld.hw_stack_protection (`ZEPHYR_VARIANTS`)
- `tests/arch/arm/arm_custom_interrupt`: arch.arm.custom_interrupt
- `tests/arch/arm/arm_hardfault_validation`: arch.arm.interrupt.hardfault_validation
- `tests/arch/arm/arm_interrupt`: arch.arm.interrupt, arch.arm.interrupt.no_optimizations
- `tests/arch/arm/arm_irq_advanced_features`: arch.arm.irq_advanced_features
- `tests/arch/arm/arm_irq_vector_table`: arch.arm.irq_vector_table
- `tests/arch/arm/arm_irq_zero_latency_levels`: arch.arm.irq_zero_latency_levels
- `tests/arch/arm/arm_runtime_nmi`: arch.arm.interrupt.nmi
- `tests/arch/arm/arm_sw_vector_relay`: arch.arm.sw_vector_relay, arch.arm.sw_vector_relay.sram_vector_table
- `tests/arch/arm/arm_thread_swap`: arch.arm.swap.common, arch.arm.swap.common.no_optimizations, arch.arm.swap.common.fpu_sharing, arch.arm.swap.common.fpu_sharing.no_optimizations
- `tests/arch/arm/arm_tz_wrap_func`: arch.arm.tz_wrap_func
- `tests/arch/arm/arm_user_stack_test`: arch.arm.user.stack, arch.arm.user.stack.float
- `tests/arch/common/interrupt`: arch.interrupt, arch.interrupt.minimallibc, arch.shared_interrupt, arch.shared_interrupt.lto, arch.shared_interrupt.lto.speed
- `tests/kernel/common`: kernel.common, kernel.common.tls, kernel.common.misra, kernel.common.minimallibc, kernel.common.nano32, kernel.common.nano64, kernel.common.picolibc, kernel.common.lto, kernel.common.lto.singlethreaded
- `tests/kernel/sched/deadline`: kernel.scheduler.deadline, kernel.scheduler.deadline.scalable
- `tests/kernel/sched/metairq`: kernel.scheduler.metairq
- `tests/kernel/sched/preempt`: kernel.scheduler.preempt
- `tests/kernel/sched/schedule_api`: kernel.scheduler, kernel.scheduler.no_timeslicing, kernel.scheduler.slice_perthread, kernel.scheduler.multiq, kernel.scheduler.multiq_no_timeslicing, kernel.scheduler.simple_timeslicing, kernel.scheduler.simple_no_timeslicing
- `tests/kernel/sched/wraparound`: kernel.scheduler.wraparound
- `tests/kernel/timer/cycle64`: kernel.timer.cycle64
- `tests/kernel/timer/starve`: kernel.timer.starve
- `tests/kernel/timer/timeout`: kernel.timer.timeout
- `tests/kernel/timer/timepoints`: kernel.timer.timepoints
- `tests/kernel/timer/timer_api`: kernel.timer
- `tests/kernel/timer/timer_behavior`: kernel.timer.timer
- `tests/kernel/timer/timer_error_case`: kernel.timer.error_case
- `tests/kernel/timer/timer_monotonic`: kernel.timer.monotonic
- `tests/kernel/timer/timer_observer`: kernel.timer.timer_observer
- `tests/kernel/semaphore/semaphore`: kernel.semaphore
- `tests/kernel/mutex/mutex_api`: kernel.mutex, kernel.mutex.scalable
- `tests/kernel/mutex/sys_mutex`: kernel.mutex.system.nouser
- `tests/kernel/threads/dynamic_thread_stack`: kernel.threads.dynamic_thread.stack.no_pool.no_alloc.no_user, kernel.threads.dynamic_thread.stack.no_pool.no_alloc.user, kernel.threads.dynamic_thread.stack.no_pool.alloc.no_user, kernel.threads.dynamic_thread.stack.no_pool.alloc.user, kernel.threads.dynamic_thread.stack.pool.no_alloc.no_user, kernel.threads.dynamic_thread.stack.pool.no_alloc.user, kernel.threads.dynamic_thread.stack.pool.alloc.no_user, kernel.threads.dynamic_thread.stack.pool.alloc.user
- `tests/kernel/threads/thread_apis`: kernel.threads.apis
- `tests/kernel/threads/thread_init`: kernel.threads.init
- `tests/kernel/threads/thread_stack`: kernel.threads.thread_stack
- `tests/kernel/threads/tls`: kernel.threads.tls
- `tests/kernel/context`: kernel.context, kernel.context.minimallibc
- `tests/kernel/fpu_sharing/float_disable`: kernel.fpu_sharing.float_disable
- `tests/kernel/fpu_sharing/generic`: kernel.fpu_sharing.generic.arm
- `tests/kernel/msgq/msgq_api`: kernel.message_queue, kernel.message_queue.put_front
- `tests/kernel/msgq/msgq_usage`: kernel.message_queue.usage
- `tests/kernel/events/event_api`: kernel.events
- `tests/kernel/workq/critical`: kernel.workqueue.critical
- `tests/kernel/workq/work`: kernel.workqueue.api
- `tests/kernel/workq/work_queue`: kernel.workqueue, kernel.workqueue.work_timeout

Filtered (not built, twister's own platform/arch/Kconfig filters; full list with reasons in the manifest):

- runtime filter: arch.arm.interrupt.extra_exception_info, arch.arm.irq_advanced_features.secure_fw, arch.arm.irq_zero_latency_levels.secure_fw, arch.arm.mem_protect.syscalls, arch.arm.mpu.write_through, arch.arm.swap.tz, arch.arm.swap.tz_off, arch.interrupt.multilevel, arch.interrupt.multilevel_l3, kernel.timer.cycle64.grtc, kernel.timer.timer_behavior_external, kernel.semaphore.usage, kernel.mutex.error, kernel.mutex.system, kernel.threads.dynamic, kernel.threads.error.case, kernel.threads.armv8m_mpu_stack_guard, kernel.threads.tls.userspace, kernel.events.usage, kernel.workqueue.user
- Not in testsuite platform allow list: arch.arm.pxn_with_userspace, arch.arm.pxn_without_userspace, arch.arm.no-mt, arch.arm.pacbti.standard, arch.arm.switch, arch.interrupt.qemu_cortex_m0, arch.interrupt.qemu_cortex_m0.minimallibc, arch.interrupt.gen_isr_table.arm_baseline, arch.interrupt.gen_isr_table.arm_baseline.linker_generator, arch.interrupt.gen_isr_table.arm_mainline, arch.interrupt.gen_isr_table.disabled, arch.interrupt.gen_isr_table_local.arm_baseline, arch.interrupt.gen_isr_table_local.arm_baseline.linker_generator, arch.interrupt.gen_isr_table_local.arm_mainline, arch.interrupt.gen_isr_table.bit_shift_2nd_level, arch.interrupt.gen_isr_table.bit_shift_3rd_level, kernel.common.toolchain, kernel.timer.sys_clock_hw_cycles_update, kernel.timer.no_multitheading, kernel.timer.monotonic.apic.tsc, kernel.timer.monotonic.icount_off, kernel.threads.no-multithreading, linker.linker_generator, kernel.fpu_sharing.float_disable.x86.fpu, kernel.fpu_sharing.float_disable.x86.fpu.sse, kernel.fpu_sharing.float_disable.x86.sse, kernel.fpu_sharing.generic.x86.fpu, kernel.fpu_sharing.generic.x86.fpu.sse, kernel.fpu_sharing.generic.x86.sse
- Not in testsuite platform type list: arch.common.semihost
- Not supported by the toolchain: host: kernel.common.toolchain
- No hardware support for {'smp'}: kernel.threads.apis.pinonly
- Not in testsuite arch allow list: arc/riscv/x86/sparc/xtensa/arm64-only variants (12)

### Embassy `abf0a528ba34`, tests/stm32 `--features stm32u585ai`, `thumbv8m.main-none-eabihf`, release

Toolchain from `rust-toolchain.toml`: channel `1.97` -> `rustc 1.97.1 (8bab26f4f 2026-07-14)` (installed in `/cache/rustup-homes/1.97`, target `thumbv8m.main-none-eabihf` + `rust-src`/`llvm-tools` only).

All ELFs link to SRAM (`link_ram.x`, entry in 0x2000xxxx): the runner loads the image into RAM and starts it, as teleprobe does. Pass = defmt `Test OK` then `BKPT`; fail = panic-probe message then UDF/HardFault, or timeout. Output is defmt over RTT, so the harness needs an RTT reader and a defmt decoder.

- `adc`, `cordic`, `crypto_aes` (60 s), `crypto_ec` (60 s), `crypto_ecdh` (120 s), `crypto_ecdsa` (60 s), `crypto_hash` (60 s), `gpio`, `hash`, `rng`, `rtc`, `saes`, `spi`, `spi_dma`, `timer`, `usart`, `usart_dma`, `usart_rx_ringbuffered`

Wiring these tests expect (teleprobe board `iot-stm32u585ai`, `src/common.rs`): USART3 TX PD8 <-> RX PD9 (also used by `gpio`), SPI1 MOSI PE15 <-> MISO PE14 (SCK PE13), ADC1 on PC0, ADC4 on PC1. DMA: GPDMA1 CH0/CH1.

### CMSIS-6 v6.4.0 CoreValidation, Cortex-M33, TrustZone off, GCC

Context `Validation.<type>+CM33` of `CMSIS/CoreValidation/Project/Validation.csolution.yml` for build types none, balanced, size, speed: `CoreValidation-CM33-GCC-none`, `CoreValidation-CM33-GCC-balanced`, `CoreValidation-CM33-GCC-size`, `CoreValidation-CM33-GCC-speed`.

Pass = XML report on semihosting stdout with `<tres>PASSED</tres>` (and `<fail>0</fail>`); then `exit(0)` -> `SYS_EXIT`. Output goes through newlib rdimon, so the semihosting layer needs the file-style calls rdimon uses at startup and for stdout (e.g. `SYS_OPEN(":tt")`, `SYS_WRITE`, `SYS_ISTTY`, `SYS_HEAPINFO`, `SYS_EXIT`), not only `SYS_WRITEC`.

**Runs on the generic `ARMCM33` machine, not on the STM32U585.** The target is the generic `ARMCM33` device with the FVP memory map: ROM0 at 0x00000000 (2 MB), RAM0 at 0x20000000 (128 KB); code at 0x00000000 is not mapped on the U585. The firmware tests run the images on the `armcm33` binary (`sim_board_armcm33::Armcm33`, crate `sim-board-armcm33`: Cortex-M33 with FPU and DSP, 8 MPU regions, 3 priority bits, 32 interrupts, VTOR 0, 25 MHz fixed clock, ROM0 + RAM0, no peripherals; tools/gate/l4.py). The manifest `pass_fail.harness` is `cmsis-corevalidation`: the XML report must be complete, its summary `<fail>0</fail>` and `<tres>PASSED</tres>`, and no test case `<res>FAILED</res>`. Each image reports 53 test cases: 49 PASSED and 4 NOT EXECUTED by the suite itself (`TC_CoreInstr_WFI`, `TC_CoreInstr_WFE`, and the `_NS` limit cases `TC_CoreFunc_PSPLIM_NS`, `TC_CoreFunc_MSPLIM_NS`, which need TrustZone). The CM33 build is Armv8-M Mainline with FPv5 and the DSP extension (`readelf -A`); the suite has no variant without them.

### STM32CubeU5 v1.9.0, Projects/B-U585I-IOT02A

Built from each example's STM32CubeIDE project (Debug configuration, `-O0 -g3`, newlib-nano). All link to flash. None prints anything; the expected behavior (from `overlays/cube/examples.toml`, based on the upstream README and main.c) is:

| Example | Observable | Pass/fail |
|---|---|---|
| `Examples/GPIO/GPIO_IOToggle` | HCLK 160 MHz (PLL from MSI). Forever: toggle PH7 (LED7), HAL_Delay(100), toggle PH6 (LED6), HAL_Delay(100). Pass = both pins toggle with ~100 ms spacing (SysTick 1 ms). | pin trace: PH6/PH7 toggle, 200 ms period each; no self-check |
| `Examples/GPIO/GPIO_EXTI` | HCLK 160 MHz. PC13 configured as EXTI13 falling-edge interrupt; each falling edge on PC13 (USER button) toggles PH7 (LED7) once in the ISR. | stimulus: drive PC13 high then low; expect one PH7 toggle per falling edge; no self-check |
| `Examples/RCC/RCC_ClockConfig` | SYSCLK 160 MHz via PLL from MSI, SYSCLK/1 output on MCO1 = PA8 (AF0); LED7 (PH7) toggles every 100 ms (HAL_Delay). Each USER button EXTI13 (PC13, BSP_PB_Init EXTI mode) switches the PLL source MSI <-> HSI in the ISR and re-enables MCO. | pin/register trace: PH7 toggles every 100 ms; after a PC13 edge RCC_PLL1CFGR.PLL1SRC flips MSI<->HSI and toggling continues at the same rate; Error_Handler = LED6 (PH6) on |
| `Templates_LL/TrustZoneDisabled` | LL template: clock tree to 160 MHz (PLL from MSI, voltage scaling, flash latency) then empty forever loop. | reaches main's infinite loop with RCC/PWR/FLASH configured (SYSCLK = PLL1R = 160 MHz); no pins |
| `Examples/CRYP/CRYP_AES_GCM` | AES peripheral (HAL CRYP) AES-128-GCM encrypt + decrypt of a fixed vector, compares ciphertext, plaintext and tag against expected buffers. | self-checking: PH7 (LED7) on = pass; PH6 (LED6) on via Error_Handler = fail |

Why these: the board's example set has no UART-printf, TIM or ADC examples (only BSP, CRYP, DLYB, GPIO, MDF, OCTOSPI, OTFDEC, PKA, PWR, RCC, RTC). These five cover GPIO, EXTI/NVIC, RCC clock switching, and one self-checking peripheral (AES).

## Source-only suites

A suite with `kind = "source"` in `suites.toml` is a project only read: `./x corpus <suite>` fetches it at its pinned
commit, shallow, with the `submodules` it lists, into `src-aside/` like a built suite's source, and builds nothing; its
`manifest.json` names the source directory. `uses` lists the subsystems read. These are the projects of feature 1 of
the memory-access milestone (`specs/planned/memory-access/firmware-profile.md` at `53b89502d`, "The projects");
Zephyr, Embassy and STM32CubeU5 are read from their built suites' sources.

Fetched 2026-12-02 (env image `localhost/sim-env:c952ba006caf67ab`), every tree at its pinned commit; size without
`.git`:

| Suite | Ref | Commit | Source (`/cache/src-aside/`) | Size |
|---|---|---|---|---|
| freertos-kernel | V11.3.3 | `89592801dd8b` | `freertos-kernel-468f8c760d671941` | 22 MB |
| threadx | v6.5.2.202603b_rel | `b2868c3d2849` | `threadx-86f0f02711c9cceb` | 107 MB |
| nuttx | nuttx-13.1.0 | `2b5c0de5e933` | `nuttx-ddf0ddb32984ccd7` | 392 MB |
| mcuxsdk-core | release/26.09.00 (branch; the SDK's tag v26.09.00 is in mcuxsdk-manifests) | `c6f4223f45fd` | `mcuxsdk-core-b7e709bc627b0ffc` | 124 MB |
| nrfx | v4.7.1 | `5822caf07442` | `nrfx-8fbf1634b3d28206` | 384 MB |
| pico-sdk | 2.3.1 | `079c6f390236` | `pico-sdk-284ccd38e71dd208` | 28 MB |
| esp-idf | v6.1.1 | `051e4c4eb203` | `esp-idf-2ba70efae0c5f1ad` | 316 MB |
| mspm0-sdk | mspm0_sdk_2_11_00_07 | `e6793f41ce46` | `mspm0-sdk-a9f1629221dafa7a` | 2069 MB |
| lwip | STABLE-2_2_1_RELEASE | `77dcd25a7250` | `lwip-4f7bfb979ad0bc84` | 9 MB |
| tinyusb | 0.21.0 | `dae3f9a366bf` | `tinyusb-189eb20aa1efa5a4` | 23 MB |
| mbedtls | v4.3.0, submodule `tf-psa-crypto` (`1161f3fc92b0`) | `eafb4a72592a` | `mbedtls-9fcda65fdaa15cf2` | 34 MB |
| nimble | nimble_1_10_0_tag | `a7a156f28954` | `nimble-dabb7f5f8a4e4ac6` | 12 MB |
| openthread | v2026.12.0 | `bc967cb5ef3f` | `openthread-b61f746268fbe11a` | 34 MB |
| fatfs | r0.16_stm32cube_20261120 | `620520d23f72` | `fatfs-9461e1fe0e8356e0` | 6 MB |
| littlefs | v2.11.3 | `6cb4e86540ec` | `littlefs-d98a62123f16ea32` | 2 MB |
| coremqtt | v5.0.2 | `04845c6a8e5f` | `coremqtt-7ad5bf0bd8c9b102` | 5 MB |
| nanopb | nanopb-0.4.9.3 | `93550bb52a62` | `nanopb-26843c6ca6e7b6cf` | 5 MB |
| cmsis-dsp | v1.18.0 | `4b6f26593e9d` | `cmsis-dsp-05a727b208806ca4` | 208 MB |
| tflite-micro | main (no tags upstream) | `57bd10c0305c` | `tflite-micro-b17517c10cb41de7` | 31 MB |
| cmsis-nn | v8.0.0 | `13c97dbb6f78` | `cmsis-nn-143f849dab1647b2` | 46 MB |
| lvgl | v9.6.0 | `80ca777e37a2` | `lvgl-dbb0cca6aea69a03` | 201 MB |
| mcuboot | v2.5.0 | `725d63c9d5bc` | `mcuboot-eb7d85cf0dae334c` | 9 MB |
| px4 | v1.18.0 | `935addf1d6be` | `px4-4d9a57553177d430` | 409 MB |
| ardupilot | Copter-4.7.3 | `d9c5097c3d83` | `ardupilot-7d4d82f3720aab6b` | 462 MB |
| tf-m | TF-Mv2.3.1 | `0b40d7806136` | `tf-m-833a4dbb4622d89c` | 120 MB |
| micropython | v1.29.0 | `0fd6c573ea81` | `micropython-60742de25ac01126` | 51 MB |
| zmk | v0.3.0 | `edf5c0814fd3` | `zmk-5761ea3df837e655` | 18 MB |

- FatFs has no upstream repository (ChaN publishes archives on elm-chan.org): the pin is ST's redistribution,
  `stm32-mw-fatfs`, FatFs R0.16 with patch 2.
- No submodule or west module is fetched except Mbed TLS's `tf-psa-crypto`: since Mbed TLS 4.0 the AES, SHA, and bignum
  code is there (`drivers/builtin/src`).

## Known build failures

None in the current entries (Zephyr 0/81, Embassy 0/18, CMSIS-6 0/4, Cube 0/5). Twister applies its usual
warnings-as-errors. Problems found along the way, all handled without touching upstream:

- `tests/kernel/interrupt` no longer exists in v4.4.2. Its tests are now in `tests/arch/common/interrupt`,
  which is in scope.
- `arch.common.semihost` (`tests/arch/common/semihost`) is filtered by twister because its platform type is
  `sim` only. It is not built.
- CMSIS CoreValidation does not build without `--update-rte`: the upstream layer lacks the DFP config files
  (`ARMCM33_gcc.ld`, `*.base@…`). Upstream CI also passes `--update-rte`, against Cortex_DFP git main.
  Here cbuild populates the RTE files in the build copy, against the pinned release Cortex_DFP 1.2.0.
- Embassy commits no `Cargo.lock`. Its dependencies were resolved once (2026-10-15, Rust 1.97.1) into
  `overlays/embassy/Cargo.lock`.

## Decisions / follow-ups

- **Image defects found here (worked around in the corpus, should be fixed in `env/`):**
  - `env/python-requirements.lock` lacks twister's build-test deps (`junitparser`, `pytest`, `python-dotenv`).
    `overlays/zephyr/twister-requirements.txt` installs them into `/cache/pyextra-aside`.
  - `./x env` mounted `/cache` and the repo with `:Z` (private SELinux label). A second container relabels
    the volume and kills I/O in the running one. Fixed in `x` by switching to `:z`.
- `tests/drivers/*` is listed in `suites.toml` `uses` but is not built yet.
