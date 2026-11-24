# Benchmarking and performance

How the simulator's speed is measured: the gate's instruction counts, the competitor benchmark `./x bench`, and the
profiling tool `./x profile`. Published numbers and what they mean are in [benchmarks](../../docs/benchmarks.md).

Optimizations are general. The scenarios and workloads locate costs; a fix removes the cost for any firmware that has it,
and never recognizes the benchmark or pattern firmware or its code patterns, such as the `cpsid; wfi; cpsie` idle loop of S3,
CoreMark's block shapes, the S2 register sequence, or the loops of the pattern workloads. A performance change states which
general firmware property it targets and checks its gain on at least one firmware that is not a benchmark or pattern image.
A gain that appears only on those images is a reason to reject it.

## Metrics
Primary metrics are deterministic:
- counters inside the simulator: blocks compiled, compile time, exits by reason, indirect-cache hit rate, events, MMIO
  calls, slow-path accesses, invalidations;
- host instruction counts from callgrind, which needs no privileges.

Wall clock is secondary: interleaved A/B runs against main, taking the median and repeating runs made under high load.
"Pay for what you use": a peripheral that is not used costs nothing.

## The gate's speed check
The gate compares callgrind instruction counts per iteration with the committed file `tools/gate/perf-baseline.json` and
fails a workload more than 2 % over it. `./x perf-baseline` captures the file. An agreed slowdown updates it on the branch,
so it shows in the diff, and a toolchain update recaptures it. Wall clock is not in the gate. The legacy runners' last
figures are in `legacy/tools/gate/perf-baseline.json`.

Every scenario has a workload in `machine_perf_runner` with the benchmark's board, clock, and firmware work, but with an
endless loop. The firmware is in `crates/sim-board-stm32u585/tests/firmware`, built by `gen_perf.py` and `gen_s2_ptr.py`.
The remaining differences are by design: instruction counts instead of wall clock, steady-state slices after a warm-up,
and no process start or ELF read. Start-up is S4's workload.

| Scenario | Workload | Firmware | Clock | Unit per iteration |
|---|---|---|---|---|
| S1-coremark | machine/s1_coremark | s1-coremark-endless.elf | CPU-only board, fixed 160 MHz | 0.25 ms = 40 000 guest cycles |
| S2-const | machine/s2_const_mmio | s2-const-endless.elf | bench board, 160 MHz | 1 ms, 49 656 MMIO accesses |
| S2-ptr | machine/s2_ptr_mmio | s2-ptr-endless.elf | bench board, 160 MHz | 1 ms, 36 925 MMIO accesses |
| S3-timer | machine/s3_timer | s3-timer-endless.elf | bench board, 160 MHz | 1 ms, 100 timer interrupts |
| S3-multitimer | machine/s3_multitimer | s3-multitimer-endless.elf | bench board, 160 MHz | 1 ms |
| S3-dma | machine/s3_dma | s3-dma-endless.elf | bench board, 160 MHz | 1 ms |
| S3-timdma | machine/s3_timdma | s3-timdma-endless.elf | bench board, 160 MHz | 1 ms |
| S4-startup | machine/s4_startup | s4.elf | bench board, 160 MHz | one whole start-up: fresh board, 40 functions |
| S5-crc32, S5-matmult-int, S5-huffbench, S5-nbody | machine/s5_crc32, s5_matmult_int, s5_huffbench, s5_nbody | s5-\<kernel\>-endless.elf | CPU-only board, fixed 160 MHz | 0.25 ms = 40 000 guest cycles |

The MMIO counts are guest-side per simulated millisecond, so they are deterministic. The runner's `--list` prints them.

The pattern workloads have no competitor scenario. Each repeats one MMIO access pattern that open-source firmware for
STM32 repeats, written the way those drivers write it, and the gate checks it like the scenario workloads. Their firmware
is in the same directory, built by `gen_perf.py`, with the benchmark firmware's platform layer.

| Pattern | Workload | Firmware | Loop, on the bench board at 160 MHz | Unit per iteration |
|---|---|---|---|---|
| P1-uart-tx | machine/p1_uart_tx | p1-uart-tx-endless.elf | `USART1_BRR` = 1389 (115 200 baud), 8N1, FIFO off: wait for `USART1_ISR.TXE`, write `USART1_TDR` | 1 ms, about 11.5 characters, 26 663 MMIO accesses |
| P2-timebase | machine/p2_timebase | p2-timebase-endless.elf | SysTick on the processor clock, reload 15 999 (10 kHz), `TICKINT` set with a counting handler; TIM2 free-running (`TIM2_ARR` = 0xFFFFFFFF, no interrupt): read `SYST_CVR`, `SYST_CSR`, `SYST_CVR`, then `TIM2_CNT` | 1 ms, 10 SysTick exceptions, 33 618 MMIO accesses |
| P3-isr-status | machine/p3_isr_status | p3-isr-status-endless.elf | TIM2 update interrupt at 100 kHz, WFI between interrupts; the handler follows `HAL_TIM_IRQHandler` of the STM32F1 and STM32F4 HAL: one `TIM2_SR` read per flag (8), a `TIM2_DIER` read for the set flag, then `TIM2_SR` = ~`UIF` | 1 ms, 100 timer interrupts, 1 000 MMIO accesses |
| P4-gpio-bitbang | machine/p4_gpio_bitbang | p4-gpio-bitbang-endless.elf | the 8-bit parallel bus write of a TFT driver: per byte, one `GPIOA_BSRR` write of the 8 data bits, then the write strobe as `GPIOA_BRR` and `GPIOA_BSRR`; no reads | 1 ms, 34 287 MMIO accesses |

P3 runs at S3-timer's rate, so the difference of the two figures per interrupt is the cost of the status reads.

## Competitor benchmark
| Simulator | Platform |
|---|---|
| sim (cell `ours`) | STM32U585 |
| QEMU | mps2-an505 (Cortex-M33) |
| Renode, pinned release | STM32L552 (M33, closest to U5) |
| Unicorn | CPU only, MMIO through hook callbacks |

The firmware in `bench/firmware/` is bare metal: one identical workload and a thin platform layer per target, for
addresses and init, with semihosting for results and exit. Combinations a simulator cannot run are N/A, never approximated.

### Scenarios
- **S1 CoreMark:** a fixed iteration count, CPU throughput, on the CPU-only machine at 160 MHz, the U585 maximum. It calls
  no platform init on any target, so it runs the identical code path everywhere. The guest does the same work at any clock;
  only the simulated time changes.
- **S2 MMIO-heavy:** GPIO toggle, UART status polling, read-modify-write on control registers, with constant-address and
  pointer-based variants.
- **S3 IRQ, DMA, timers:** a 100 kHz timer interrupt with a short handler, memory-to-memory DMA with a completion interrupt,
  timer-triggered DMA, and several timers in parallel.
- **S4 start-up:** time to first instruction and JIT warm-up on a large image.
- **S5 Embench:** the 19 kernels of Embench-IoT 1.0, one row each, with no suite score.

S2 to S4 also run at 160 MHz: the u585 firmware's `plat_init` sets PWR voltage range 1 with the booster, FLASH latency 4, and
PLL1 as SYSCLK.

### N/A cells
| Cell | Reason |
|---|---|
| QEMU, S3-timdma | mps2-an505: CMSDK timers have no DMA request output, and no PL081 request line is connected |
| Renode, S3-dma | STM32LDMA has no memory-to-memory mode, so the transfer never starts |
| Renode, S3-timdma | STM32_Timer: `DIER.UDE` and `CCxDE` are unimplemented, so there is no timer DMA request |
| qemu-icount, S3 rows | identical to qemu, because S3 always runs with `-icount` |
| Unicorn, S3 rows | CPU only: no timers, no DMA, no interrupt delivery |

### Bench metrics
- **Primary:** user-space CPU cycles of the SoC threads, those doing the CPU and the peripheral, DMA, and timer emulation.
  Start-up, UI, monitor, and the sim's background compile worker do not count.
- **Secondary:** user-space CPU cycles of all threads of the process.
- **Real-time column `rt`:** simulated time divided by wall time of the cell's median. The simulated time comes from the sim's
  `SIM-STATS sim_ps` for the same scenario, as the reference duration of the workload.
- **Peak memory:** `VmHWM` of the simulator, polled every 5 ms over the process tree below the run's pid. `ru_maxrss` is not
  used because a forked child inherits the RSS of its parent, so it would carry the Python harness's memory.
- **Also reported:** CPU time, wall time, host instructions, guest MIPS.
- **Main figure per scenario:** the ratio sim / competitor on the primary metric, measured interleaved in one session.

One `perf record -e cycles:u -e instructions:u -c 1000000` per run yields both cycle metrics from one run. A recording that lost
samples fails the run. Without perf, the fallback is schedstat on-CPU time of the SoC threads and rusage CPU time of the
process tree.

Threads are told by thread ID, and a thread matches if any name seen for that ID matches, because QEMU renames its vCPU
thread after creating it. The result stores the rule per simulator:
- sim, Unicorn: the initial thread, where the machine runs;
- QEMU: the vCPU thread (`CPU n/TCG` or `ALL CPUs/TCG`) and the initial thread, whose main loop runs device models, timers,
  and DMA. `call_rcu` does not count;
- Renode: the machine's CPU thread (`bench.cpu[0]`), which runs tlib and the C# models. The initial thread, the shell, the
  second `renode` thread, and the .NET runtime threads are start-up and runtime work. `MasterTimeSourc` hands out quanta but
  runs no peripheral model, so it does not count either.

### Method
- A container with a fixed memory limit (`--memory 8g`), pinned with `taskset` to physical cores without SMT siblings, and
  no CPU quota, because throttling adds jitter.
- Interleaved runs, N repetitions, median and MAD.
- The sim runs with production tiering: the main thread interprets and installs what its compile worker produces, and the
  worker gets the second pinned core. Its counts vary a little between runs. `--lockstep=L` makes them repeatable and slower.
- `/proc/pressure/cpu` is checked before and during runs. Runs under high pressure are discarded and repeated. A coefficient
  of variation above 3 % flags the cell as `!`.
- Host info, load, and versions go with every result.
- Perf counters need `perf_event_open`: `env/seccomp-perf.json` and `--security-opt label=disable`, used only by these
  containers.

### Commands
- `./x bench --build`: build the benchmark firmware only (`bench/build.py`, cached under
  `/cache/bench/<content key>/<target>/<scenario>.elf`).
- `./x bench [--reps 7] [--sims qemu,qemu-icount,renode,unicorn] [--scenarios ...] [--cores 2] [--psi-max 10]
  [--stall-max 0.05] [--no-save]`: the matrix. It writes `bench/results/<UTC timestamp>-<commit>.json` and a `.txt` summary.
  The default is every row except S5, plus the four S5 gate kernels. Published runs pass `--scenarios ...,S5-embench`.
- The sim is `u585-cpu-only --hclk=160MHz` for S1 and S5, and `u585-bench` for the others, built with `--release`. Timed runs do
  not pass `--stats`, because it selects exact block counters. `SIM-STATS` comes from one untimed validation run per cell.
- QEMU runs S3 with `-icount shift=0,align=off,sleep=off`, and Renode with `SetGlobalAdvanceImmediately true`.
- `qemu` is QEMU's fastest mode. `qemu-icount` adds the same `-icount` to S1, S2, and S4, as the deterministic counterpart of
  the sim's exact budget.

After a published run, update `docs/benchmarks.md` with the date and commit of the run.

### Output validation
Every simulator runs identical firmware, and `validate` in `bench.py` checks:
- **S1:** CoreMark's known CRCs plus `crcfinal`, against the value the competitors agree on.
- **S2:** `acc` equals `s2_acc`, the Python reference of the loop, for the status value that simulator returns. The checksum
  is `acc = rotl32(acc + s1 + i, 5) ^ s2`, so every read value and the loop count change it. The sim's status value is derived
  from its specs and checked by `crates/sim-board-stm32u585/tests/bench.rs`.
- **S3:** the event counts equal the workload constants (`S3_EXPECT`), and the firmware's self-checks pass. The GPIO effect of
  S3-timdma is not checked on any simulator.
- **S4:** the result of the chained generated functions equals `matrix.s4_result`.
- **S5:** `BENCH-END ok`, the right kernel's result line, and `correct=1` from `verify_benchmark`, with the expected `cpu_mhz`.

### S5 Embench
- **Source and license:** git tag `embench-1.0`, `sources/manifest.toml` id `embench-iot-git`, GPL-3.0-or-later. It is used as
  benchmark firmware only: `bench/build.py` fetches it into its own cache directory and compiles the sources unmodified into
  guest images. Nothing of it links into a crate, and none of its Python scripts runs.
- **Build:** per kernel `src/<k>/*.c` plus `support/beebsc.c`, with `-mcpu=cortex-m33 -mfloat-abi=soft -O2`. The port
  `bench/firmware/embench-port/port.c` replaces the suite's `main.c`, board, and chip support, and keeps Embench's call sequence.
- **Workload size:** `CPU_MHZ = 160`, so each kernel runs 2.7 to 5.8 s of simulated time. `start_trigger` and `stop_trigger`
  are empty, because the measured quantity is host cost around the whole run.
- **Gate kernels:** `crc32` (one tight byte loop with a table load), `matmult-int` (nested loops with multiplies and indexed
  loads), `huffbench` (short data-dependent branches, pointer chasing, and calls), `nbody` (soft-float library calls and 64-bit
  operations). They differ in the code shape the JIT sees. `nettle-aes`, `nettle-sha256`, and `picojpeg` would measure mostly the
  compiler, because a slice ends inside a huge block.
- **Correctness:** all 19 kernels run on the sim in the gate's firmware statement and must pass `verify_benchmark`.

### Runs that are not published
- `./x bench --ours-only [--baseline <result.json>]` runs only the sim and takes the competitor cells from an earlier full run.
  It refuses unless `competitor_version`, `firmware_hash`, `harness_version`, and `host_fingerprint` match. The result has
  `publishable: false`. Bump `HARNESS_VERSION` in `bench.py` with any change to method or validation that makes older cells
  incomparable.
- `./x bench --ours-config NAME=ARGS`, repeatable, adds a cell `ours[NAME]` of the same binary: an A/B of two configurations in
  one session. Leading `VAR=value` words become environment variables, and the rest are runner arguments. Each round runs the
  pair back to back and alternates the order. The figure `vs_ours` is the per-round ratio, as a median with its
  distribution-free 95 % interval. Combine with `--sims ''` and `--reps 20`.

Published numbers come only from full, interleaved runs alone on the host. Anything that aggregates `bench/results/` reads
only results with `publishable: true`.

### Fidelity sources
[Benchmarks](../../docs/benchmarks.md#fidelity) says what each simulator models underneath the numbers. Its sources:
- QEMU source (`env/versions.toml`): `docs/devel/tcg-icount.rst`, `accel/tcg/icount-common.c`, `accel/tcg/cpu-exec.c`,
  `hw/arm/mps2-tz.c`, `hw/misc/unimp.c`, `hw/char/cmsdk-apb-uart.c`, `hw/dma/pl080.c`, `system/memory.c`,
  `target/arm/tcg/tlb_helper.c`.
- Renode: the Time framework page (manifest `renode-time-framework-20261021`), the release's
  `platforms/cpus/stm32l552.repl`, and `bench/renode/stm32l552-bench.repl`.
- Unicorn: manifest `unicorn-beyond-qemu-20261021`, and `crates/oracle-unicorn/src/{runner,devices}.rs`.
- Sim: `crates/sim-cortex-m/spec/ref/timing-notes.md`, `specs/architecture/time-model.md`,
  `specs/architecture/execution.md`, `crates/sim-board-stm32u585/src/lib.rs`.

## Profiling
`./x profile` (`tools/gate/cgprofile.py`) does the callgrind analysis. It builds the runner, runs it under callgrind at two
iteration counts (`--iters N1,N2`, in parallel), and reports cost per iteration as (Ir(N2) - Ir(N1)) / (N2 - N1), so set-up and
translation cancel. `--prof gate` has no LTO, like the gate; `--prof release` has fat LTO, like `./x bench`.

- `./x profile machine/s3_timer [machine/s2_const_mmio ...] [--prof release] [--top 20]`: the self cost of each function goes to
  the first matching bucket rule (`RULES` in `cgprofile.py`; `0x...` is generated code), so the buckets add up to the total.
- `--events-per-iter K` adds the cost per event, for example per interrupt for `s3_timer`.
- `--rules FILE` (lines `bucket<TAB>sub-label<TAB>regex`, first match wins) replaces the buckets.
- `--config production|compile-first|interpret-only [--lockstep L]` picks the tiering; the default is what the gate runs. A run with
  a worker reports the main thread and each worker separately, and the main-thread figure counts. Without `--lockstep` a worker's
  counts depend on when compiled code arrives.
- `--test <test name>[:<filter>]`: one callgrind run of a cargo test binary. It has no iteration difference, so compare two builds of
  the same test.
- Output goes to `target/profile/<tag>/`: `*.cg` files, logs, `report.md`, and `report.json`. Open a file with `callgrind_annotate`
  for the call tree.
- `machine/fp_helpers` is a profile-only workload: a VADD, VMUL, VDIV loop, one soft-float helper call per instruction. Run
  `./x profile machine/fp_helpers --iters 100,200 --events-per-iter 716.4 --rules crates/sim-board-stm32u585/tests/firmware/fp-helper.rules`.
  It needs `--iters 100,200` because the default counts compilation of new entry points.

`./x perf stat|record|report|annotate ARGS` runs `perf ARGS` in the container `./x bench` uses for counters, with user-space events
only: use the `:u` suffix, because the host's `perf_event_paranoid` is 2. The gate never uses it. See the `profile-performance`
skill for how to use these tools together.

## Build profiles
- `[profile.release]`: `lto = "fat"`, `codegen-units = 1`. Used by `./x bench` and for any measurement of speed.
- `[profile.gate]`: inherits release with `lto = false`, `codegen-units = 16`, to keep the gate's builds short. Instruction counts
  compare only between builds with identical settings.
- Criterion uses `[profile.bench]`, which inherits release.
