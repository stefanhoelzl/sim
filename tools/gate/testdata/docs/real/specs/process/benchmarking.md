# Competitor benchmarking (approved 2026-10-18)

**Rule: general optimizations only (human, 2026-10-26: "all these optimizations should be general optimizations, not
optimizations tailored to the exact firmware we test against").** The scenarios and perf workloads locate costs; a fix
must remove the cost for any firmware that has it, never recognize the benchmark firmware or its code patterns (e.g.
the `cpsid; wfi; cpsie` idle loop of S3, CoreMark's block shapes, the S2 register sequence). A perf item states which
general firmware property it targets and checks its gain on at least one firmware that is not a benchmark image; a
gain that appears only on the benchmark images is a reason to reject. Until the v1.2 firmware suite (A-firmware-suite:
Zephyr samples, STM32CubeU5 examples) exists, the rule is enforced by review only (no code recognizing benchmark
firmware or patterns; the targeted property named); the measurement on non-benchmark firmware is mandatory from v1.2,
and the v1.1 perf items are re-measured against the suite then (human, 2026-10-26).

## Competitors (pinned versions, in the dev image)
| Simulator | Platform |
|---|---|
| ours | STM32U585 |
| QEMU 11.1 | mps2-an505 (Cortex-M33) |
| Renode (pinned release) | STM32L552 (M33, closest to U5) |
| Unicorn | CPU only, MMIO via hook callbacks |

## Benchmark firmware (`bench/firmware/`)
- Own bare-metal firmware: identical workload + thin platform layer per target (UART/GPIO/timer/DMA addresses
  and init; semihosting for results and exit). Built into the corpus cache like other suites.
- Scenario × simulator matrix; combinations a simulator cannot run are reported as N/A, never approximated.
- S1 (CoreMark) calls no platform init on any target (decided 2026-10-20, human): it measures the CPU only, on
  the identical code path everywhere; output and exit go through semihosting.

## Scenarios
- S1 CoreMark: fixed iteration count, CPU throughput. Runs on the CPU-only machine with the core at **160 MHz**,
  the U585 maximum (decided 2026-10-25, human), so the real-time column `rt` is meaningful (2000 iterations:
  ≈ 5.9 s simulated instead of 236.7 s at 4 MHz). S2 to S4 run at 48 MHz (MSIS) until the PLL exists. S1 needs
  no PLL: its clock is a fixed clock. The guest does the same work at any clock, only the simulated time changes;
  CoreMark reads no clock in the port (`get_time` returns 0), so its validation and output do not depend on it.
- S2 MMIO-heavy: GPIO toggle (ODR/BSRR writes), UART status polling (ISR reads), RMW on control registers;
  constant-address and pointer-based variants.
- S3 IRQ/DMA/timers: high-rate timer IRQ (e.g. 100 kHz) with short ISR; DMA mem-to-mem with completion IRQ;
  timer-triggered DMA; several timers in parallel.
- S4 Startup: time to first instruction / JIT warm-up on a large image.
- S5 Embench: the 19 kernels of Embench-IoT 1.0, one row each (section "S5 Embench" below); the default `./x bench` runs only the 4 gate kernels, all 19 need `--scenarios ...,S5-embench`.
- Later candidates: Zephyr context-switch benchmark, sleep-heavy firmware (faster than real time).

Perf ratchet (human 2026-10-25, A-perf-ratchet-scenarios, A-perf-s1-clock): every scenario has a workload in
`machine_perf_runner` with the benchmark's board, clock and firmware work; only the loop is endless (new add-only
firmware under `crates/sim-board-stm32u585/tests/firmware`, built by `gen_perf.py` / `gen_s2_ptr.py`). Remaining
differences, by design: Ir instead of wall clock, steady-state slices after a warm-up until the engine is quiet (A-perf-steady-state, gates.md; start-up is S4's workload),
no process start or ELF file read.

| benchmark scenario | perf workload | firmware | clock | unit per iteration |
|---|---|---|---|---|
| S1-coremark | machine/s1_coremark | s1-coremark-endless.elf | CPU-only board, fixed 160 MHz (`--hclk=160MHz`) | 0.25 ms = 40 000 guest cycles |
| S2-const | machine/s2_const_mmio | s2-const-endless.elf | bench board, 48 MHz | 1 ms, 14 897 MMIO accesses |
| S2-ptr | machine/s2_ptr_mmio | s2-ptr-endless.elf | bench board, 48 MHz | 1 ms, 11 077 MMIO accesses |
| S3-timer | machine/s3_timer | s3-timer-endless.elf | bench board, 48 MHz | 1 ms (100 timer interrupts) |
| S3-multitimer | machine/s3_multitimer | s3-multitimer-endless.elf | bench board, 48 MHz | 1 ms |
| S3-dma | machine/s3_dma | s3-dma-endless.elf | bench board, 48 MHz | 1 ms |
| S3-timdma | machine/s3_timdma | s3-timdma-endless.elf | bench board, 48 MHz | 1 ms |
| S4-startup | machine/s4_startup | s4.elf (the benchmark file) | bench board, 48 MHz | one whole start-up (fresh board, 40 functions) |
| S5-crc32, S5-matmult-int, S5-huffbench, S5-nbody | machine/s5_crc32, s5_matmult_int, s5_huffbench, s5_nbody | s5-<kernel>-endless.elf | CPU-only board, fixed 160 MHz | 0.25 ms = 40 000 guest cycles |
- Planned with the v2 interfaces (pins/nets; decided 2026-10-21, human): **S2-bitbang**, a software protocol on
  GPIO pins (UART TX first: BSRR writes plus a fixed-count CPU delay loop per bit, checksum of the sent bytes via
  semihosting; later SPI and I2C/UART RX with a pin partner). Validated on our simulator through the pin view
  (edges at the expected instants).

## Metrics
- Primary (decided 2026-10-21, revised 2026-10-25, human): user-space CPU cycles of the **SoC threads**, the
  threads that do SoC work: the CPU and the peripheral / DMA / timer emulation; not start-up, UI / monitor threads or
  our background compile worker. Secondary: user-space CPU cycles of **all threads** of the simulator process. Both
  are measured in every run, stored per run (`cycles`, `cycles_all`; per-run thread breakdown in `threads`, key
  `<pid>/<tid> <comm>[|<comm>...]`, and `wall_s`) and per cell (`primary`, `secondary`), and printed as two tables,
  each with its own ratios (to QEMU, and ours / competitor) and a real-time column `rt`: simulated time / wall time
  of the cell's median, the simulated time taken from ours' `SIM-STATS sim_ps` of the same scenario (identical
  firmware, so the same for every simulator: ours' simulated time is the reference duration of the U585 workload, not a measurement of the competitor's guest time); `-` while ours has none (stored as `realtime_factor`).
  Fallback without perf: schedstat on-CPU time of the SoC threads / rusage CPU time of the process tree.
- Measurement: one `perf record -e cycles:u -e instructions:u -c 1000000` per run (counting events, no
  `--no-inherit`, so threads created later are included); `perf script` gives the samples per thread, a
  thread's cycles are the sum of its samples' periods (short by less than 10^6 cycles per thread, under 0.1 % of
  the smallest S1 cell, 0.5 % of a QEMU S4 run). A recording that lost samples fails the run. One run yields
  both metrics, so they are never from different runs. (`perf stat --no-inherit` counts only the initial thread
  and `perf stat` all threads, but cannot give the vCPU thread of QEMU; nesting the two adds about 29 Mc of
  perf's own start-up to the outer count; measured 2026-10-21.)
- Which threads are SoC threads (`is_soc_thread`; the rule per simulator is stored in the result's
  `method.soc_thread_rule`). Threads are told by thread id, and a thread matches if ANY comm seen for that tid
  matches: QEMU renames its vCPU thread after creating it and perf can attribute all samples of a run to the old
  name `qemu-system-arm` (seen 2026-10-25; the former name-only rule found no thread). A run in which no SoC thread
  got a sample does not fail: its work was below one sample period (10^6 cycles), reported as 0 cycles.
  Per-thread breakdown of one run each (2026-10-25, `--reps 1`, Gc):

  | thread | S3-timer | S3-dma | S4-startup |
  |---|---|---|---|
  | QEMU `ALL CPUs/TCG` (`CPU 0/TCG` in S4) | 2.246 | 3.588 | 0.140 |
  | QEMU initial thread `qemu-system-arm` | 0.593 | 0.051 | 0.048 |
  | QEMU `call_rcu` | 0.002 | 0.003 | 0.002 |
  | Renode `bench.cpu[0]` | 11.342 | N/A | 0.272 |
  | Renode `MasterTimeSourc` | 0.636 | N/A | 0.153 |
  | Renode `Shell thread` / `renode` (initial) / `renode` (2nd) | 3.558 / 3.090 / 1.176 | N/A | 3.489 / 3.081 / 1.167 |
  | Renode `.NET Tiered Com` / `.NET BGC` | 1.971 / 0.168 | N/A | 0.094 / 0.168 |

  - ours, Unicorn: the process's initial thread (tid == pid); the machine runs there (CPU, models, timers, DMA).
    Ours may add a compile worker (tiering); its cycles count only in the secondary metric.
  - QEMU (`qemu`, `qemu-icount`): the vCPU thread (`CPU n/TCG`, or `ALL CPUs/TCG` for round-robin TCG, which is
    what `-icount` uses) executes the guest, plus the initial thread, the main loop, which runs the device models,
    timers and DMA (PL080 in S3-dma). Evidence: the initial thread costs 0.05 Gc when no timer runs (S4, S3-dma)
    and 0.59 Gc in S3-timer, where the 100 kHz timer fires and the main loop services it. `call_rcu` is RCU
    housekeeping (about 0.002 Gc) and is not counted.
  - Renode: the machine's CPU thread (`<machine>.cpu[n]`, here `bench.cpu[0]`) runs tlib and the C# peripheral
    models. The initial thread, `Shell thread` (monitor script), the second `renode` thread and the .NET GC / JIT
    (`Tiered Com`) threads are start-up, platform load and runtime work, with the same cost in S4 and S3-timer
    except the JIT thread, which grows with the run length, and are excluded; S4 therefore differs a lot between the
    two metrics (0.27 vs 8.46 Gc). `MasterTimeSourc` is the virtual-time synchronizer (hands out quanta to the CPU
    thread); it grows with simulated time (0.15 to 0.64 Gc) but runs no peripheral model, as the timers and the
    other models are driven from the CPU thread's time slice. Verified 2026-10-25: in renode-infrastructure
    066a7f1 (pinned by Renode 1.17.0) the dispatcher loop only runs grant/wait phases (TimeSourceBase.cs
    InnerExecute, ExecuteWaitPhase → TimeHandle.WaitUntilDone), while the CPU thread's ReportProgress →
    SynchronizeVirtualTime → BaseClockSource.Advance runs the ClockEntry handlers; a perf call graph of S3-timer
    shows LimitTimer.OnLimitReached only on `bench.cpu[0]` and only spin/wait frames on `MasterTimeSourc` (its
    cost varies between runs). It is excluded (0.64 Gc, 5.6 % of the S3-timer cell, all-thread metric only).
- Also reported: CPU time, wall time (secondary, user-perceived), host instructions, peak memory, guest MIPS.
- Peak memory (A-memory-metrics, human decision 2026-10-31): the peak resident set (`VmHWM`) of the simulator, for
  ours and every competitor (QEMU, QEMU `-icount`, Renode, Unicorn), in every run, stored per run (`peak_rss_kb`)
  and per cell (`peak_rss_kb`: median, MAD, CV), and printed as the third table (`peak RSS: ...`: median in MB, ratio
  to QEMU, CV, then `ours / competitor`; below 1, ours uses less memory; `-` for a cell without a figure).
  - Source: `PeakRss` in `tools/bench/bench.py` polls the process tree below the run's pid every 5 ms and keeps, per
    process, its last `VmHWM` (the kernel's own high-water mark of the process's RSS, so a poll after the peak sees
    it); the peak of the run is the largest of them. Under `perf record` the root of the tree is perf, which is not
    the simulator: only its descendants count. A process that execs after a poll (perf's workload is forked from
    perf, a copy of its memory, then execs) replaces its earlier value.
  - Not `ru_maxrss` of `wait4`, which `bench.py` still reads for CPU time: it is the maximum over the process and
    its waited-for descendants, and a forked child starts with the RSS of its parent (kept across `exec`), so the
    figure carries the memory of the Python harness (and of perf under `perf record`). Measured 2026-10-31: a child
    of a Python process holding 300 MB reports 304 MB for `/bin/true` (11 MB in a fresh one). A single-process
    simulator (all four) has no wrapper that could hide its memory from a `VmHWM` poll.
  - Cross-check (2026-10-31, `./x bench --scenarios S2-const --reps 2 --no-save` on a loaded host, perf available,
    memory figures only): ours 31.5 MB, `machine_perf_runner --workload machine/s2_const_mmio` self-reported 31.8 MB (a
    different build); QEMU 57.9 MB, QEMU `-icount` 56.5 MB, Renode 283.5 MB, Unicorn 6.7 MB.
  - A poll misses growth in the last 5 ms before exit and in a run shorter than one poll; scenarios run for seconds,
    where the peak is reached long before. The perf stage's workloads run for milliseconds, and measure the same
    figure by self-report instead (gates.md "Memory figures").
  - Results from before this (harness version 1) have a `maxrss_kb` per run with the harness's memory in it; they are
    not comparable, and `--ours-only` refuses them as a baseline (`harness_version` 2).
- Main figure per scenario: ratio ours / competitor on the primary metric, measured in the same session (interleaved).
- Results with `schema` 1 (before 2026-10-21) hold all-thread cycles only (`perf stat`, `cycles`); the tables
  below that predate the two-metric method are all-thread numbers. `schema` 2 results (2026-10-21 to 2026-10-25)
  call the primary metric "main thread" (`method.main_thread_rule`; QEMU: vCPU thread only, `realtime_factor` from
  the cell's own `sim_us`) and are not comparable with `schema` 3 (SoC threads, `method.soc_thread_rule`).

## Method
- Container with fixed memory limit; `taskset` pinning to fixed physical cores (no SMT siblings); no CPU quota
  (throttling jitter); cpuset not used (not delegated; no permanent host changes).
- Interleaved runs (A, B, C, D, A, …), N repetitions, median + MAD.
- Ours runs with the production tiering (specs/architecture/execution.md "Concepts": interpreter on, threshold 1, one
  worker; the default of `u585-cpu-only` and `u585-bench`; `--workers=N --interpreter=on|off --threshold=K|never
  --lockstep=L` select another; `--regions=on|off` switches loop regions (default: the engine's), for the A/B
  `./x bench --ours-config regions=--regions=on` (`machine_perf_runner` takes `--regions on|off`), `--mode=` is gone): the main thread interprets and installs the code its compile
  worker produced, and the worker gets the second pinned core (`--cores 2`, the default). When results arrive
  depends on scheduling, so production main-thread counts vary a little between runs and are measured here only
  (`--lockstep=L` makes them repeatable and slower, for reproducing and measuring); the perf gate measures the
  deterministic `jit` and `interpreted` modes (gates.md). The untimed
  validation run (`--stats`) also reports `interpreted` (blocks the interpreter ran).
- Load gating: `/proc/pressure/cpu` checked before/during runs; runs under high pressure are discarded and
  repeated. Coefficient of variation per scenario; above threshold (e.g. 3 %) the result is flagged unreliable.
- Host info, load, versions recorded with every result.
- Perf counters need `perf_event_open` in the container: a seccomp profile file in the repo allowing it plus
  `--security-opt label=disable` (SELinux blocks the counters otherwise), both used only by `./x bench`
  containers (approved 2026-10-18; no permanent host change).

## Commands
- `./x bench --build`: build the benchmark firmware only (`bench/build.py`, cached under
  `/cache/bench/<content key>/<target>/<scenario>.elf`; CoreMark pinned as `coremark-git` in
  `sources/manifest.toml`).
- `./x bench [--reps 7] [--sims qemu,qemu-icount,renode,unicorn] [--scenarios S1-coremark,...] [--cores 2] [--psi-max 10]
  [--stall-max 0.05] [--no-save]`: full matrix (`tools/bench/bench.py`); writes
  `bench/results/<UTC timestamp>-<commit>.json` and a `.txt` summary (ratios relative to QEMU, plus ours /
  competitor where ours runs). Ours is `u585-cpu-only --hclk=160MHz` for S1 and S5 (`--hclk=<n>Hz|kHz|MHz` sets the fixed core clock, default 4 MHz;
  `CPU_ONLY_ARGS` in bench.py, used for S1 and S5) and `u585-bench` (RCC, GPIOA, USART1 models) for
  the other rows (crate `sim-board-stm32u585`), built with `--release`
  (fat LTO, one codegen unit; the gate's perf stage uses `--profile gate`, see gates.md). Timed runs do not pass
  `--stats`, because it selects exact block counters (+1.4 % on S1). The `SIM-STATS` line (simulated time, CPU
  cycles, dispatch and JIT counters) comes from the untimed validation run, which does pass `--stats`, and is
  kept per cell as `sim_stats`. S1 validation
  also checks `crcfinal` (the CRC over all iterations, which CoreMark itself does not check) against the value
  the competitors agree on.
- Output validation per scenario (`bench.py` `validate`; every simulator, identical firmware):
  - S1: CoreMark's known CRCs plus `crcfinal` (above).
  - S2: `acc` must equal `s2_acc` (the Python reference of the loop) for the status value that simulator returns
    (`S2_UART_STATUS`). The workload checksum is `acc = rotl32(acc + s1 + i, 5) ^ s2` per iteration (`s1`, `s2`
    the two status reads, `i` the loop index; changed 2026-10-21, the former `acc += s; acc ^= s` was 0 for any
    constant status), so every read value and the loop count change it, also for a status of 0. The status value
    is derived from our specs only for ours (0x02A0_00C0: USART-007-isr-reset-usart reset value plus TEACK, USART-042-teack-mirror); the
    competitors' values (QEMU CMSDK UART STATE 0, Renode STM32F7_USART 0x2020_00C0, Unicorn runner 0xC0) are
    what the simulator returns, read once with a probe firmware and confirmed by the `acc` of all four. The
    status value of ours is also checked by the board test (`crates/sim-board-stm32u585/tests/bench.rs`).
  - S4: the result of the chained generated functions (`s4_startup.c` prints `funcs=` and `result=`) must equal
    `matrix.s4_result`, a Python implementation of the generated code: it depends on every function having run,
    in order. Same value on all simulators; the board test runs a 40-function build on ours.
  - S3: the event counts in the result line must equal the workload constants (`S3_EXPECT`: timer IRQs, DMA
    blocks and completions, timer-triggered transfers; multi-timer rates 40 % / 16 % of the 100 kHz count, +-1 % of it),
    and the firmware's own self-checks (`data=bad`, `parallel=bad`) fail the cell. `sim_us` is a constant printed by
    the firmware, so simulated time is not checked on any simulator. The GPIO effect of S3-timdma (the waveform written by DMA) is not checked on any simulator.
- Container: `--memory 8g`, no CPU quota, `--security-opt seccomp=tools/bench/seccomp-perf.json` (default
  profile + `perf_event_open`) and `--security-opt label=disable` (SELinux `container_t` may not open perf
  events), only for this command.
- Scenario rows: S1-coremark, S2-const, S2-ptr, S3-timer, S3-multitimer, S3-dma, S3-timdma, S4-startup and the 19
  S5 rows `S5-<kernel>` (`tools/bench/matrix.py`). `--scenarios` also takes the group name `S5-embench` (all 19 rows,
  `matrix.GROUPS`); the default is every non-S5 row plus the 4 S5 gate kernels (S5-crc32, S5-matmult-int, S5-huffbench, S5-nbody); published runs pass `--scenarios ...,S5-embench`. QEMU runs S3 with `-icount shift=0,align=off,sleep=off` (deterministic guest time),
  Renode with `SetGlobalAdvanceImmediately true`.
- Two QEMU variants (decided 2026-10-21): `qemu` is QEMU's fastest mode (no icount; S3 needs guest time and always
  uses icount), `qemu-icount` adds `-icount shift=0,align=off,sleep=off` to S1, S2 and S4, the deterministic-guest-time
  counterpart of our exact budget; `qemu-icount` is N/A for S3 (identical command to `qemu`). Ratios and the
  ours / competitor line include both.

## S5 Embench (A-bench-s5-embench, human decision 2026-10-28)
- What: the 19 kernels of Embench-IoT 1.0 (`aha-mont64 crc32 cubic edn huffbench matmult-int minver nbody nettle-aes
  nettle-sha256 nsichneu picojpeg qrduino sglib-combined slre st statemate ud wikisort`), one scenario row
  `S5-<kernel>` each, so the tables give per-kernel ratios (ours / competitor, `rt`) and no suite score. The simulators
  are those of S1: ours `u585-cpu-only --hclk=160MHz`, QEMU `mps2-an505` (`qemu`, `qemu-icount`), Renode STM32L552,
  Unicorn as the CPU-only reference. Every kernel is CPU only (no peripherals, no timer), so no cell is N/A
  (Unicorn runs them too); the "N/A cells" rules still apply to any future kernel that cannot run.
- Source and license: git tag `embench-1.0` (commit `0466a18e4f6b…`), `sources/manifest.toml` id `embench-iot-git`.
  GPL-3.0-or-later (COPYING; individual kernels carry their own, compatible, licenses). Used as benchmark firmware
  only: `bench/build.py` fetches it into `/cache/src/embench-iot-<commit>` (a directory of its own, never vendored),
  compiles the kernel sources unmodified into guest images that run inside the simulators; nothing of it is linked into
  a crate of ours, and none of its Python build scripts runs (only `arm-none-eabi-gcc` / `ld` / `size`, in the pinned
  container). The images we generate for the perf stage (`tests/firmware/s5-*-endless.elf`) are guest images of the same
  kind; their source is the pinned suite plus our port (`bench/firmware/embench-port/port.c`, ours, same license as the
  repo).
- Build: per kernel `src/<k>/*.c` plus `support/beebsc.c`, compiled one by one without our `-Wall -Wextra -Werror`
  (upstream's warnings; `compile_upstream`), same `-mcpu=cortex-m33 -mfloat-abi=soft -O2` and linker script as S1,
  `-lm` for the soft-float library; the port replaces the suite's `main.c`, board and chip support. Port: the same call
  sequence as Embench's `main` (`initialise_benchmark`, `warm_caches(1)`, `benchmark`, `verify_benchmark`), no
  `plat_init` (CPU only like S1), output and exit by semihosting, one result line
  `BENCH scenario=S5-<k> target=<t> cpu_mhz=<n> correct=<verify_benchmark>`. No guest cycle source: `start_trigger` and
  `stop_trigger` are empty, because a guest cycle counter would differ per simulator and the measured quantity is host
  cost around the whole run (the suite's own time-in-guest metric is not what this benchmark compares).
- Workload size: `CPU_MHZ = 160` (`matrix.EMBENCH_CPU_MHZ`), Embench's rule that the suite is told the core clock, so
  each kernel runs 2.7 to 5.8 s of simulated time at 160 MHz (0.44 to 0.93 G guest cycles on ours; S1 is 0.95 G; at
  `CPU_MHZ = 1` the kernels are 3.2 to 6.9 M cycles, too short to measure). The kernels' own `LOCAL_SCALE_FACTOR`s
  (tuned by the suite to equal run times) are kept.
- Checks (`validate`, `check_s5`): `BENCH-END ok`, the result line of the right kernel, and `correct=1` (the kernel's
  `verify_benchmark`, a known-answer check: > 0 right, 0 wrong, −1 unverified counts as a failure) with the expected
  `cpu_mhz`, on every simulator. A failed `assert_beebs` exits through `_exit` and fails the run.
- Gate subset (perf stage, `machine/s5_*`): `crc32`, `matmult-int`, `huffbench`, `nbody`. Chosen from the 19 by code
  shape (what the JIT sees), measured on ours (`SIM-STATS` at 160 MHz; callgrind per slice, `./x profile`): crc32 is
  one tight byte loop with a table load (9 guest cycles per block); matmult-int nested loops with multiplies and
  indexed loads (10.8, long ALU runs); huffbench short data-dependent branches, heap pointer chasing and calls (7.1);
  nbody double-precision arithmetic through the soft-float library, i.e. libgcc calls, 64-bit integer operations and
  returns (8.8). Not chosen: nettle-aes and nettle-sha256 (a slice ends inside one huge straight-line block, so 85 %
  and 90 % of the slice's cost is compiling the tail block: they would measure the compiler only) and picojpeg (75 %
  compile). Four rather than 19: every workload is two callgrind runs per side per gate; the other 15 are variations
  that the full matrix covers. Each is an endless variant (`CPU_MHZ = 10^6`, `gen_perf.py`), a 0.25 ms (40 000 cycle)
  slice per iteration after a 5 ms warm-up; elements = guest cycles. Cost per iteration (gate profile, `jit` mode,
  2026-10-28): crc32 424 k Ir (49 % generated code, 43 % compile), matmult-int 278 k (77 % / 18 %), huffbench 484 k
  (51 % / 41 %), nbody 843 k (32 % / 58 %); s1_coremark 1 355 k (17 % / 73 %). That compile happens in the
  steady state of every slice workload, S1 included; the cause is not investigated (a guess: stopping at an exact
  cycle inside a block translates the rest of it again; the larger the block, the dearer), so the slice workloads weigh
  compile cost more than a long run does. Reported as a finding for the JIT items, not changed here. How the gate treats the new workloads: the perf stage has no stored baseline, it measures
  base and HEAD with HEAD's runner and firmware on both sides (gates.md), so a new workload is compared with the base
  model code from its first gate on (a base that cannot build the runner is reported, not compared). Nothing is added
  to a baseline file.
- `./x full`: the full competitor matrix of the batch end (`./x bench`) now includes all 19 rows (the default
  `--scenarios` is every row). `./x full` itself (the gate's full run) runs no perf and no benchmark, so it gets a
  stage `embench-verify` (`tools/gate/gate.py`): all 19 kernels run on ours at the benchmark's workload size and must
  pass `verify_benchmark` (`bench.verify_ours`; the gate profile build of `u585-cpu-only`, no timing). That checks
  the JIT and the core model against 19 known answers at every batch end.
- Cost of a `./x bench --scenarios ...,S5-embench` run with all 19 kernels (the default runs 4; smoke, 1 repetition each, ≈ 0.75 G guest cycles per kernel): ours 0.3 to 1.4 s,
  QEMU 0.7 to 1.6 s, Renode 4.6 to 7.8 s, Unicorn 2.5 s per run; 19 kernels × 7 repetitions × 5 simulators is about
  an hour more than the S1 to S4 matrix.

## Ours-only mode: `./x bench --ours-only` (A-bench-ours-only, human 2026-10-25)
Ours-only results are never published or aggregated: every consumer of `bench/results/` that publishes or
aggregates (benchmark page, history, trend charts, A-docs-benchmarks) skips files with `publishable: false`.

- Runs only our simulator (same scenarios, reps, pinning, validation) and takes the competitor cells from the last
  full run, to measure a change of ours without re-running QEMU, Renode and Unicorn. `--baseline <result.json>`
  names the run; by default it is the newest result in `bench/results` that is not an ours-only run and holds a cell
  for every requested competitor and scenario (`find_baseline`).
- The competitor cells are reused only if all four keys match; otherwise it refuses before running anything and
  names the key and field (`reuse_mismatch`): `competitor_version` (the `host.versions` entry of each reused
  competitor: qemu, renode, unicorn crate), `firmware_hash` (`firmware.cache_key`, the content key of the bench
  firmware build), `harness_version` (`HARNESS_VERSION` in `bench.py`, bumped with any change to the method or
  validation that makes older cells incomparable; together with `method.primary`, so a perf run is never compared with
  a CPU-time fallback run) and `host_fingerprint` (`host`: cpu_model, kernel, logical_cpus, pinned_cpus, governor,
  boost, amd_pstate, memory_limit_bytes). Results from before this mode have no `harness_version` and are refused
  with that field: one new full run is the first baseline.
- The result has `mode: "ours-only"`, `publishable: false` and `competitors_from: {run, date}`; the reused cells carry
  `reused: true`; files are named `<UTC timestamp>-<commit>-ours-only.json/.txt`; the text summary starts with
  "NOT PUBLISHABLE (ours-only run): competitors from run <id>, <date> (not a same-session ratio)". The ours /
  competitor figures of such a run compare different sessions, so they are a development aid. Published numbers
  stay full, interleaved and alone: full results have `mode: "full"`, `publishable: true`.

## Configuration cells: `./x bench --ours-config NAME=ARGS` (A-guard-arena-g0, 2026-10-28)
An A/B of two configurations of ours (an engine switch on vs off) in one session, same binary, same method. Used by
the guard-arena go rules (G0, G2b) and the paired bench of A-loop-regions 3e.

- `--ours-config NAME=ARGS` (repeatable) adds the cell `ours[NAME]`. ARGS is split like a shell command line; its
  leading `VAR=value` words are environment variables (passed through `env`, which execs, so the runner keeps its
  pid and the SoC-thread rule "initial thread" still holds), the remaining words are extra arguments of the runner
  (u585-cpu-only or u585-bench, as for ours), placed before the ELF. The binary is the release build of ours.
- Interleaving: every round runs `ours` and each `ours[NAME]` back to back for one scenario before the next
  scenario, so a pair shares the host state of one moment; the order within the pair alternates per round (even
  rounds `ours` then `ours[NAME]`, odd rounds `ours[NAME]` then `ours`; with several configurations the sequence is
  reversed), so neither cell always runs second, and the pairing stays by `rep`; the validation run (with `--stats`, `sim_stats` kept),
  `--psi-max` wait, stall discard and retries, pinning and timeout are those of ours. Combine with `--sims ''` to
  run no competitor and `--reps 20` (or more) for the go rules' >= 20 rounds; with `--ours-only` the competitor
  cells are reused as usual.
- Figure: per scenario and configuration, `vs_ours` = the per-round ratio `ours[NAME] / ours` (paired by `rep`) of
  the primary metric (`cycles:u` of the SoC thread, or its CPU time in the fallback) and of the SoC thread's
  instructions (`soc_instructions`), each as median, `n` and the distribution-free 95 % interval of the median (order
  statistics x(k), x(n+1-k) with the largest k such that P(Binomial(n, 1/2) < k) <= 2.5 %; none below 6 rounds;
  n = 20 gives x(6), x(15)). The text summary prints them in a table "configuration / ours"; configuration cells are
  not competitors, so they are absent from the ours / competitor lines.
- A result with configuration cells has `publishable: false`, `ours_configs: {cell: {env, args}}`, and its summary
  starts with "NOT PUBLISHABLE (configuration cells ...)".

## N/A cells (found 2026-10-18)
| Cell | Reason |
|---|---|
| QEMU / S3-timdma | mps2-an505: CMSDK timers have no DMA request output; no PL081 request line connected |
| Renode / S3-dma | STM32LDMA has no memory-to-memory mode (`CCR.MEM2MEM` "unhandled bits"); the transfer never starts |
| Renode / S3-timdma | STM32_Timer: `DIER.UDE`/`CCxDE` are unimplemented tags; no timer DMA request |
| qemu-icount / S3-* | identical to qemu (S3 always runs with `-icount`) |
| Unicorn / S3-* | CPU only: no timers, no DMA, no interrupt delivery |

## Fidelity comparison (A-bench-fidelity, 2026-10-21)
What each simulator models underneath the numbers, so a reader can judge whether a ratio compares like with like.
Everything below is what the pinned versions do for this firmware, from the sources listed after the tables; "not
exercised" means no S1 to S4 firmware touches it and it was not checked. All four run the same Cortex-M33 code, but
on three different SoCs (U585, AN505, L552: other memory maps, peripherals and register layouts), so S2 to S4 compare
workloads with the same access counts and instruction mix, not the same devices.

| | ours (`u585-cpu-only` / `u585-bench`) | QEMU 11.1.2 `mps2-an505` (`qemu`, `qemu-icount`) | Renode 1.17.0 STM32L552 | Unicorn 2.1.3 (our runner) |
|---|---|---|---|---|
| Guest time / cycle model | simulated time from a cycle model: Cortex-M4 TRM table costs tagged `approx:m4` (the M33 TRM publishes none) plus exception entry 12 / return 10 / tail-chain 6 cycles; exact block budget, deterministic | none. `qemu`: virtual clock follows the host clock (timing-insensitive S1, S2, S4). `qemu-icount` (S3 always): 1 instruction = 2^shift ns = 1 ns, deterministic, "not cycle accurate" | virtual time; every instruction costs 1 / `PerformanceInMips` (default 100 MIPS = 10 ns), independent of instruction class and clock; quantum-synchronized; `SetGlobalAdvanceImmediately true` removes real-time throttling | none (instruction count for calibration only; the runner's semihosting time assumes 1 instruction per 4 MHz cycle) |
| Peripherals | S1 none. S2, S3, S4: register-level models from SVD + specs: RCC, GPIOA, USART1, TIM2..4, GPDMA1 (each access through the model, its timers and outputs; GPDMA1 masters the bus through the same address decoding, a timer's update DMA request is acknowledged by the GPDMA write) | real device models of the AN505 board: CMSDK UART, APB timers, PL081 DMA, FPGAIO. No GPIO model (`gpio0..3` are unimplemented devices, read 0, writes ignored): S2's GPIO writes go to the FPGAIO LED register | C# models of the L552: `STM32_GPIOPort`, `STM32F7_USART`, `STM32_Timer`, `STM32LDMA` + `STM32_DMAMUX`, `STM32L5_RCC`. No mem-to-memory DMA, no timer DMA request (N/A cells) | no models: MMIO hook callbacks (`devices.rs`): GPIO register file with BSRR semantics, USART ISR a constant (TXE, TC), TDR to stdout; no state, no timers |
| Interrupt timing | NVIC in the core model; taken at the first instruction boundary after the event; entry cost charged | checked between translation blocks; with icount the instruction budget of a block ends at the next timer expiry (`tcg-icount.rst`), so timer events are not late by a block | NVIC model; S3-multitimer: the 40 kHz and 16 kHz timers fire 39,861 and 15,906 times per 100,000 of the 100 kHz timer (0.35 % and 0.6 % slow; QEMU 39,999 and 15,999); cause not investigated | none delivered (no NVIC in the runner) |
| Clock tree | S1: fixed HCLK 160 MHz (`--hclk=160MHz`; the CPU-only default is the 4 MHz reset value). S2, S3, S4: RCC model (`plat_init` switches MSIS from 4 to 48 MHz, A-rcc-msi-range) drives HCLK, SysTick reference, bus and kernel clocks (S3: the TIM2..4 kernel clocks at the 48 MHz APB1 timer clock, GPDMA1's slots on `gpdma1_hclk`); a peripheral with its bus clock off reads 0 | fixed `Clock` objects (SYSCLK / MAINCLK 20 MHz); no RCC; the firmware configures no clock | `STM32L5_RCC` register model, but peripheral frequencies are fixed in the platform file (timers 10 MHz, USART 200 MHz marked "to be verified"), not derived from it | none |
| Bus errors | unmapped address or missing window: BusFault with CFSR / BFAR; not exercised | unassigned address: decode error, BusFault (BFSR) unless `CCR.BFHFNMIGN`; unimplemented devices read 0; not exercised | not exercised, not checked | unmapped access stops the run (`RunError`); not exercised |

| Scenario | what runs, and what differs between the simulators |
|---|---|
| S1 CoreMark | CPU only on all four, no platform init, semihosting for output. Differs only in the time model above; the result is checked by CoreMark's CRCs and `crcfinal` on all four. |
| S2 MMIO | 9 accesses per iteration (5 writes, 4 reads) on every simulator, each reaching a device model or hook: ours GPIOA + USART1 + RCC models (UART status 0x02A0_00C0), QEMU FPGAIO LED + CMSDK UART (status 0), Renode GPIO + USART models (0x2020_00C0), Unicorn hooks (0xC0). Per-access cost therefore includes real model logic for ours, QEMU and Renode and a bare callback for Unicorn. |
| S3 IRQ/DMA/timers | ours: TIM2..4 counting the 48 MHz APB1 timer clock, GPDMA1 with one bus access per hclk slot, the core at 48 MHz under `approx:m4` costs; all four S3 rows pass the exact count check at 48 MHz (v1 run, 2026-10-25; at 4 MHz the 100 kHz ISR left the core almost no time, so the "S3 on ours" numbers below are historical). QEMU: CMSDK timers (20 MHz) and PL081 mem-to-mem under icount. Renode: STM32 timers, no DMA rows. Unicorn N/A. Guest time is simulated on QEMU and Renode (rtf below 1); event counts are checked, simulated time is not. |
| S4 startup | `plat_init` plus 2,600 functions executed once; dominated by translation: Cranelift (ours, 2,793 translations), TCG (QEMU, Unicorn), Renode's translator. `plat_init` touches RCC enables (ours, Renode), UART BAUDDIV / CTRL (QEMU), GPIO / USART hooks (Unicorn). Compares first-execution cost of different translators, not peripheral fidelity. |

Sources. QEMU 11.1.2 source (`env/versions.toml`, https://download.qemu.org/qemu-11.1.2.tar.xz): `docs/devel/tcg-icount.rst`
(icount is not cycle accurate), `accel/tcg/icount-common.c` (`icount_to_ns`: instructions << shift),
`accel/tcg/cpu-exec.c` (`cpu_handle_interrupt` between blocks), `hw/arm/mps2-tz.c` (AN505: 20 MHz `Clock`,
`gpio0..3` unimplemented, PL081 `dma0`), `hw/misc/unimp.c` (reads 0), `hw/char/cmsdk-apb-uart.c`, `hw/dma/pl080.c`
(peripheral flow control not implemented), `system/memory.c` (`unassigned_mem_ops`), `target/arm/tcg/tlb_helper.c`
(transaction failure to BusFault, BFHFNMIGN). Renode: Time framework page
https://renode.readthedocs.io/en/latest/advanced/time_framework.html (manifest `renode-time-framework-20261021`) and the
release's `platforms/cpus/stm32l552.repl` plus our `bench/renode/stm32l552-bench.repl`; model names from that file.
Unicorn: https://www.unicorn-engine.org/docs/beyond_qemu.html (manifest `unicorn-beyond-qemu-20261021`: CPU
emulation only) and `crates/oracle-unicorn/src/{runner,devices}.rs`. Ours: `crates/sim-cortex-m/spec/ref/timing-notes.md` §1, §5,
`specs/architecture/time-model.md`, `specs/architecture/execution.md`, `crates/sim-board-stm32u585/src/lib.rs`.

## Cadence
- Every merge gate: our own deterministic perf set (ratchet, specs/process/performance.md): stage `perf` of
  `./x gate merge`, callgrind instruction counts HEAD vs base (gates.md). Wall clock is not gated; it stays here.
  Repeats (human 2026-10-27, A-gate-cuts): one callgrind run per (workload, N); a second only when the first cost
  is outside about ±1 % of base or the spread check fails (gates.md "Repeats"). The machine workloads are measured
  in production tiering with the lockstep virtual worker, as a main and a worker figure (gates.md "Config and figures").
- Every batch end (full run): full competitor matrix.
- Results: `bench/results/*.json` (add-only history) + trend charts per scenario on the dashboard. Every consumer that
  publishes or aggregates results (benchmark page, history, trend charts, A-docs-benchmarks) reads only results with
  `publishable: true` (`mode: "full"`) and skips `*-ours-only.*` files ("Ours-only mode").
- Competitor baselines are built now, before our simulator runs (target picture for the P0 go/no-go).

## Profiling: `./x profile` (A-profile-tool, 2026-10-26)
One tool (`tools/gate/cgprofile.py`, tests `test_cgprofile.py` in the gate's unit-test stage) for the callgrind
analysis that earlier work items did with throwaway scripts. It builds the runner (`--prof gate`: no LTO, as the perf
stage; `--prof release`: fat LTO, what `./x bench` measures; the two differ, A-mmio-release-profile), runs it under
callgrind at two iteration counts (`--iters N1,N2`, default the perf stage's 10,40; both runs in parallel), and
reports the cost per iteration = (Ir(N2) - Ir(N1)) / (N2 - N1), so set-up and translation cancel.
- `./x profile machine/s3_timer [machine/s2_const_mmio ...] [--prof release] [--top 20]`: the self cost of every
  function goes to the first matching bucket rule (`RULES` in `cgprofile.py`, the A-profile-v1 buckets of
  specs/archive/reviews/2026-10-25-profile-v1.md; `0x...` = generated code), so the buckets add up to the total. Output next
  to a per-element column (`--list` of the runner: MMIO accesses, guest cycles for S1).
  Workload names are the perf stage's (`--list`); the runner is picked by the prefix `machine/` (else `perf_runner`).
- Per event: `--events-per-iter K` adds Ir per event = per-iteration cost / K (e.g. Ir per IRQ for `s3_timer`, K = the
  IRQs of one 1 ms slice, from the firmware's constants).
- FP helper calls (A-fp-boot, 2026-10-28; crates/sim-isa-thumb/README.md "Floating point"): `machine/fp_helpers` is a profile-only workload
  of `machine_perf_runner` (`PROFILE_ONLY`: `--workload` runs it, `--list` does not name it, so it is not in the perf
  stage and not in the ratchet): a VADD/VMUL/VDIV loop with CP10/CP11 enabled (`tests/firmware/fp_loop.c`, built by
  `gen_fp.py`), one soft-float helper call per instruction. Command:
  `./x profile machine/fp_helpers --iters 100,200 --events-per-iter 716.4 --rules crates/sim-board-stm32u585/tests/firmware/fp-helper.rules`.
  `--iters 100,200`, not the default: the slice ends at a different place of the unrolled loop each time, and every
  new entry point is a new block to compile, so 10/40 would count compilation (433 k Ir per iteration of cranelift
  and regalloc); K = 716.4 FP instructions per 1 ms slice (4 MHz reset clock, 16 cycles per VADD+VMUL+VDIV and one
  taken branch per 12) is the difference of the `FpOp::eval` call counts of the two callgrind files / 100. Result
  (gate profile, 620 532 Ir per slice): **866 Ir per FP helper call** = adapter 50 (`helper_trampoline` 29,
  `int_adapters::helper` 22) + `core_call` 407 (booking 250: `collect`, `after`, `handled`, timer and output visits;
  `RunEnv::helper` 99; `core_call`/`with_env` 58) + core dispatch 64 (`Cpu::helper` 37, `Thumb::helper` 27) +
  soft float 308 (`fp_round` 123, `FpOp::eval` 87, `unpack_both` 64, `fp_add` 34) + other 37. Release profile (fat LTO):
  785 Ir per call. The design estimate was 550-750 Ir; the booking is as expected (450-500 with the dispatch), the soft
  float is above its 50-200 estimate. The corpus FP code runs a few hundred FP instructions per boot (~0.3 M Ir), so
  it does not show; A-fp-fast (P4) is measured against this figure.
- Own pieces: `--rules FILE` (lines `bucket<TAB>sub-label<TAB>regex`, first match wins) replaces the buckets, e.g. the
  per-access pieces of one MMIO access (trampoline, `access_time`, `routed`, ...) with the element column as divisor.
- Config and threads: `--config production|compile-first|interpret-only [--lockstep L]` (replaces `--mode`;
  `machine_perf_runner` only; default: what the perf stage runs, i.e. production with `--lockstep 1024` for a
  `machine/*` workload and compile-first for `machine/s4_startup.compile`). A run with a worker (production, explicit or
  by default) adds callgrind `--separate-threads=yes --fair-sched=yes` and reports the main thread and each worker in
  separate tables; the main-thread figure is the one that counts for the user-visible run. `--config production`
  without `--lockstep` runs a free worker: its counts depend on when compiled code arrives (not exactly repeatable;
  repeat with another `--tag` and compare); with `--lockstep` they are repeatable (execution.md "Lockstep").
- `./x profile --test <test name>[:<filter>]`: one callgrind run of a cargo test binary (e.g. `usart_traffic`, with its
  loopback partner), built with the same profile. No iteration difference (a test has no iteration count): the
  figure includes set-up and translation, so compare two builds of the same test, or use `:<filter>` for one test.
- Output: `target/profile/<tag>/` (default `<prof>-<mode>`; `--tag`): callgrind files (`*.cg`, per thread
  `*.cg-01`, `-02`), logs, `report.md`, `report.json`. Open a file with `callgrind_annotate` for the call tree.
- Not covered (add to the tool when needed): inclusive costs and call counts (A-profile-v1 `callers.py`/`calls.py`),
  `--dump-instr` per host instruction (jitscan), variant firmware for per-access tables (needs a runner that takes
  an ELF: `S2_ELF` scratch patch of A-mmio-direct-2).

## Dispatch share (decided 2026-10-20, human)
- P0 reports the share of host time in the signal path (deliveries), MMIO dispatch and timer dispatch as separate
  figures. If significant, the SoC internals get static dispatch (generated type or closed enum instead of `dyn`)
  while board connections stay dynamic; otherwise the runtime wiring stays as it is.

### P0 numbers, S1 (A-machine-1a-γ, 2026-10-20)
Ours = `u585-cpu-only` (CPU-only U585 machine, HCLK 4 MHz then; S1 runs at 160 MHz since 2026-10-25, `approx:m4`
cycle costs). Results
`bench/results/20261020T211056Z-c18b487e6db0` (and `...210508Z-1471a1100bcc`; Ryzen 7 7840U, 2 pinned cores, 7
reps; the host was shared, so the cycle CVs are flagged).
- User cycles (median): ours 9.30 Gc, QEMU 1.90, Renode 16.29, Unicorn 5.87: **ours / QEMU 4.9x, / Renode 0.57x,
  / Unicorn 1.58x** (other run 4.7x / 0.56x / 1.53x). Host instructions (noise-free): ours 31.3 G, QEMU 8.3 G,
  Renode 30.6 G, Unicorn 22.3 G.
- CoreMark: 2000 iterations in 236.74 s simulated = 8.45 it/s at 4 MHz (2.11 CoreMark/MHz under `approx:m4`);
  ≈ 2.2 s wall = ≈ 900 it/s on the host, real-time factor ≈ 105.
- Counters (`SIM-STATS`): 946,964,223 CPU cycles; 118,542,898 blocks dispatched (≈ 4.7 guest instructions per
  block, Unicorn counts 555.8 M instructions for the same code); 1,384 translations, 0 flushes; 0 slow loads or
  stores, 0 helper calls; 1 delivery, 229 MMIO accesses (the semihosting probe's debug accesses), 0 timers, 1
  commit; 2,385 JIT runs (100 ms slices plus semihosting halts), 2,403 core lends (`on_exit`).
- Host-time shares (callgrind instruction counts, 31.3 G Ir, deterministic): generated code 27 % (≈ 72 Ir per
  block); dispatch loop (`Engine::drive` with everything inlined, `CodeModule::entry`) 58 % (≈ 152 Ir per block:
  every block returns to the dispatcher); translation 15 % (3.4 M Ir per block; Cranelift's optimizer 8 %, its
  IR verifier 6 %); **signal path, MMIO dispatch and timer dispatch together ≈ 0.01 %** (`System::instant`
  0.007 %, `System::access` 0.003 %, no timers); core lends 0.03 %.
- Core-input reconciliation per core lend (NOTES, A-machine-1a-β debt): 3,407 Ir per `core_call`, of which
  `on_exit` 124, the reconciliation of the core's inputs and effects (`Instance::handled` on the `CoreMut` drop:
  every input of the core, 480 IRQ lines included) ≈ 3,240, `Book::after` 213. ≈ 21 block dispatches' worth per
  lend: negligible for S1 (no helpers), significant for helper-heavy code (every `MRS`/`MSR`/`CPS` is a lend).
- Reading: S1 cannot decide the static-dispatch question (signal, MMIO and timer shares are ≈ 0); that needs
  S2/S3 with peripheral models. The S1 gap to QEMU is per-block dispatch (every block returns to the dispatcher;
  no direct block-to-block jumps) and translation cost.

### Release profile and verifier (2026-10-20)
Measured for the Cranelift verifier change (A-jit-verifier-release) and, measure only, for
`[profile.release] lto = "fat"`, `codegen-units = 1` (not adopted; set through `CARGO_PROFILE_RELEASE_*` env vars,
no profile change committed). Method: three release builds of `u585-cpu-only` and the `perf_runner` example in
separate target dirs inside `./x env` (before = verifier on, i.e. the commit before the change; after = verifier
off, default profile; lto = after + fat LTO + 1 CGU). Host Ir: callgrind (`perf stat` is not permitted in
`./x env`) on the S1 CoreMark ELF (2000 iterations, `u585` target) and on the perf-stage workloads
(marginal Ir per iteration from `--iters 10` and `40`, as the gate does). User time: 5 interleaved runs per
binary, `getrusage`, CPU pressure ~0 (avg10) but host load average 11 to 14 on 16 threads, so wall-clock-like
numbers are indicative only (spread within a binary 2 to 5 %); instruction counts are exact.

| Measure | before (verifier on) | after (verifier off) | after + LTO fat, 1 CGU |
|---|---|---|---|
| S1 host Ir (callgrind) | 31,324.9 M | 29,404.3 M (-6.13 %) | 29,270.6 M (-0.45 % vs after) |
| S1 user time, median of 5 | 2.04 s | 1.91 s (-6.4 %) | 1.79 s (-6.3 % vs after) |
| perf dispatch/direct_flash, Ir/iter | 1,340,227 | 1,340,227 | 1,350,166 (+0.74 %) |
| perf dispatch/direct_ram | 1,340,466 | 1,340,466 | 1,350,409 (+0.74 %) |
| perf dispatch/indirect_flash | 1,360,227 | 1,360,227 | 1,370,166 (+0.73 %) |
| perf fast_path_load/loop_with_0_loads | 140,466 | 140,466 | 141,410 (+0.67 %) |
| perf fast_path_load/loop_with_32_loads | 809,474 | 809,474 | 810,418 (+0.12 %) |
| clean release build, workspace | n/a | 1 m 28 s | 2 m 10 s (+47 %) |
| clean release build, `-p sim-board-stm32u585` | n/a | 1 m 03 s | 1 m 46 s (+68 %) |

- The verifier change moves no perf-stage workload (gate: 0.00 %, they measure steady state), yet S1 drops
  1.92 G Ir for 1,384 translations (about 1.4 M Ir per translated block, more than expected for blocks of at
  most 32 instructions; not investigated here, worth a look if translation cost matters).
- LTO and one codegen unit remove only 0.45 % of S1 instructions and add 0.1 to 0.7 % to the dispatch loop
  (register allocation in `drive` is chaotic, see FAILED_APPROACHES); the 6 % user-time gain is therefore
  layout or branch-prediction effect, not fewer instructions, and costs 47 to 68 % build time. Not adopted
  without a repeat on a quiet host.

### S1 after block chaining, quiet host (2026-10-21, commit af8f0db)
Result: `bench/results/20261020T234540Z-af8f0db9f82f.{json,txt}`; 7 interleaved reps, 2 pinned cores, no agents
running, CPU pressure avg10 ≈ 0 (cycle CVs 0.2–1.1 %, Renode 3.0 %). Primary metric: user cycles (median).
| | qemu | qemu-icount | renode | unicorn | ours |
|---|---|---|---|---|---|
| user cycles | 1.88 Gc | 3.15 Gc | 16.07 Gc | 5.81 Gc | 3.71 Gc |
| ours / competitor | 1.98x | 1.18x | 0.23x | 0.64x | — |
Before chaining (2026-10-20, shared host): ours / qemu 4.90x, renode 0.57x, unicorn 1.58x.
LTO (`lto = "fat"`, `codegen-units = 1`) vs default release, same commit, 15 interleaved runs pinned to one core,
quiet host: user time median 0.770 s vs 0.808 s (−4.7 %; CV 1.3 % / 2.9 %); release build time +47 % (workspace) /
+68 % (`-p sim-board-stm32u585`) per the 2026-10-20 measurement. Adopted by the human on 2026-10-21 (see
"Build profiles" below).

### P0 numbers, S2 (A-u585-board-bench, 2026-10-21, commit aa2b3af)
Ours = `u585-bench` (RCC, GPIOA, USART1 models; 9 M MMIO accesses per run). Result
`bench/results/20261021T111222Z-aa2b3af93beb.{json,txt}`; 3 interleaved reps, 2 pinned cores, host load average
≈ 4 on 16 threads (other agents), CPU pressure avg10 < 2 %; cycle CVs 0.2–2.3 %. Indicative, not the quiet v1 run.
| S2-const / S2-ptr | qemu | qemu-icount | renode | unicorn | ours |
|---|---|---|---|---|---|
| user cycles | 5.55 / 5.90 Gc | 5.59 / 5.92 Gc | 45.5 / 44.6 Gc | 0.92 / 0.93 Gc | 4.14 / 4.24 Gc |
| host instructions | 25.3 / 26.4 G | 25.4 / 26.5 G | 92.4 / 92.1 G | 3.90 / 3.98 G | 15.2 / 15.3 G |
| ours / competitor (cycles) | 0.75x / 0.72x | 0.74x / 0.72x | 0.09x / 0.09x | 4.50x / 4.57x | — |
- Counters (`SIM-STATS`, S2-const): 9,000,046 MMIO accesses (all on the slow path: 4.0 M slow loads, 5.0 M slow
  stores), 1.0 M blocks, 76 translations, 11 deliveries, 8 timers, 5 commits; 28.0 M CPU cycles (7.0 s simulated).
- Host-time shares (callgrind, `--profile gate`, S2-const 17.9 G Ir, ≈ 1,990 Ir per MMIO access): MMIO path
  (`RunEnv::access` inclusive) 88 %; of it the window lookup, policy and `dyn` slot call are small (`Map::find`
  2 %, policy `read`/`write` self 2 %, `dispatch` closure 1.5 %), the model's own register logic ≈ 15 % (USART
  `isr_value`, `irq`, DMA lines, hooks; GPIO hooks), and the bulk is the per-access reconciliation after the
  handler: the USART's four `ClockTimer`s (since replaced by `Trigger`s; `TimerQueue::update_lines` 12 %, `ClockTimer::resolve`, clock lines),
  `Book::after` 8 %, output recomputation and agenda updates. **Signal path and timer dispatch ≈ 0 %** (11
  deliveries, 8 timers).
- Reading for the static-dispatch question: S2's MMIO cost is not in the dynamic dispatch (`dyn` slot and policy
  calls ≈ 5 %), so static wiring would gain little; the candidate is the post-access reconciliation (timers and
  outputs re-checked after every access even when the access changed nothing they depend on).

### v1 run: all scenarios, quiet host (A-bench-v1-run, 2026-10-25, commit a668899)
The published v1 numbers. Result `bench/results/20261025T181206Z-a66889952490.{json,txt}`; `./x bench --reps 7`, all
simulators and scenarios interleaved, 2 pinned cores, governor `powersave`. Host quiet at the human's request (other
sessions, emulator and Gradle stopped): load average 1.74 at the start, 1.47 at the end (1 min), CPU pressure `some`
avg10 0.00 / 0.01; largest foreign stall of a run 0.87 % (limit 5 %), no run discarded or waited. All 29 runnable
cells validated (S1 CRCs incl. `crcfinal`, S2 `acc`, S3 counts, S4 `result`); the 12 N/A cells as in "N/A cells".
Wall time of the whole run about 10 min (release build and firmware cached). Ours: S1 `u585-cpu-only --hclk=160MHz`,
the rest `u585-bench` at 48 MHz. `!` marks a cycle CV above 3 %.

| SoC-thread cycles (Gc, median), ratio ours / x | qemu | qemu-icount | renode | unicorn | ours |
|---|---|---|---|---|---|
| S1-coremark | 1.93 | 3.21 | 4.67 | 5.92 | 1.51 |
| ours / x | 0.78x | 0.47x | 0.32x | 0.26x | |
| S2-const | 5.59 | 5.68 | 31.66 | 0.93 | 2.06 |
| ours / x | 0.37x | 0.36x | 0.07x | 2.23x | |
| S2-ptr | 6.01 | 6.12 | 31.41 | 0.94 | 2.12 |
| ours / x | 0.35x | 0.35x | 0.07x | 2.27x | |
| S3-timer | 2.78 | N/A | 11.67 | N/A | 0.89 |
| ours / x | 0.32x | | 0.08x | | |
| S3-multitimer | 4.28 | N/A | 16.87 | N/A | 1.40 ! |
| ours / x | 0.33x | | 0.08x | | |
| S3-dma | 3.65 | N/A | N/A | N/A | 3.98 |
| ours / x | 1.09x | | | | |
| S3-timdma | N/A | N/A | N/A | N/A | 0.64 |
| S4-startup | 0.19 | 0.20 | 0.29 ! | 0.12 | 0.18 ! |
| ours / x | 0.93x | 0.91x | 0.61x | 1.53x | |
- Real-time factor (simulated / wall time) of ours: S1 14.6, S2-const 1.16, S2-ptr 1.54, S3-timer 4.08,
  S3-multitimer 2.74, S3-dma 0.191, S3-timdma 5.35, S4 0.023 (QEMU: 11.7, 0.436, 0.554, 0.571, 0.368, 0.202, -, 0.0258).
- All threads (secondary metric): the same picture except S4, where ours / QEMU is 2.36x (0.46 Gc): the background
  JIT compile threads do most of the start-up work and are not SoC threads. S1 0.91x, S2 0.37x / 0.36x, S3 0.33x /
  0.34x, S3-dma 1.10x. Renode's all-thread cost is 6.6x to 46.6x QEMU.
- Unicorn is faster on S2 (2.2x) because its runner handles MMIO in a hook without device models (see the fidelity
  table); on S3 it is N/A (CPU only).
- Against the 2026-10-21 indicative run (below, shared host, 3 reps): S1 ours / QEMU 1.33x -> 0.78x, S2-const
  0.59x -> 0.37x, S4 13.3x -> 0.93x on SoC threads; S3 now runs on ours. The changes in between (JIT, MMIO direct,
  deferred writers, lazy reconciliation, background compilation) are not attributed per item here; the perf ratchet
  records the Ir effect of each merge.
- CV above 3 %: ours S3-multitimer (3.2 %) and S4 (3.6 %), Renode S4 (3.8 %); Unicorn S2-const exactly 3.0 %.

### All scenarios, validated outputs (A-bench-fidelity, 2026-10-21, commit 0c48556)
Indicative, not the quiet v1 run: other agents may have used the host. Result
`bench/results/20261021T135349Z-0c48556ae0bc.{json,txt}`; 3 interleaved reps, 2 pinned cores (CPUs 12, 14; Ryzen 7
7840U, governor `powersave`, boost on), load average 1.06 at the start and 1.54 at the end (1 min), CPU pressure
`some` avg10 0.00 at the start, 5.94 at the end (`--psi-max 10`, no run discarded). Cells whose cycle CV exceeds 3 %
are marked `!` (unreliable): Renode in five of its six rows (all but S2-const), no other simulator. Validated on every simulator as described under
"Output validation" (S2 `acc`, S4 `result`, S3 counts; S1 CRCs). Ours / S4 now runs.
| user cycles (Gc), ratio ours / x | qemu | qemu-icount | renode | unicorn | ours |
|---|---|---|---|---|---|
| S1-coremark | 1.90 | 3.16 | 15.09 ! | 5.84 | 2.53 |
| ours / x | 1.33x | 0.80x | 0.17x | 0.43x | |
| S2-const | 5.48 | 5.49 | 38.32 | 0.91 | 3.22 |
| ours / x | 0.59x | 0.59x | 0.08x | 3.53x | |
| S2-ptr | 5.81 | 5.84 | 39.56 ! | 0.92 | 3.31 |
| ours / x | 0.57x | 0.57x | 0.08x | 3.59x | |
| S3-timer | 2.70 | N/A | 21.02 ! | N/A | N/A |
| S3-multitimer | 4.12 | N/A | 26.48 ! | N/A | N/A |
| S3-dma | 3.60 | N/A | N/A | N/A | N/A |
| S3-timdma | N/A | N/A | N/A | N/A | N/A |
| S4-startup | 0.19 | 0.20 | 8.28 ! | 0.12 | 2.54 |
| ours / x | 13.26x | 12.95x | 0.31x | 21.75x | |
- Host instructions (G): S1 8.3 / 8.5 / 30.5 / 22.3 / 8.8 (qemu, qemu-icount, renode, unicorn, ours); S2-const 25.3 /
  25.4 / 91.4 / 3.9 / 12.4; S2-ptr 26.3 / 26.5 / 92.3 / 4.0 / 12.6; S4 0.7 / 0.7 / 14.2 / 0.4 / 5.8; S3-timer 7.5
  (qemu) / 41.0 (renode); S3-multitimer 11.5 / 54.2; S3-dma 17.2 (qemu).
- Ours, counters (`SIM-STATS`): S1 947 M CPU cycles, 1,384 translations; S2-const 29.0 M cycles (7.25 s simulated, the
  new checksum adds 1 M over the former loop), 9,000,046 MMIO accesses; S2-ptr 39.0 M cycles; S4 117,914 cycles
  (29.5 us simulated), 8,259 blocks, 2,793 translations, 46 MMIO accesses.
- S1 ours / QEMU is 1.33x here against 1.98x in the 2026-10-21 chaining run (3.71 Gc then, 2.53 Gc now): the JIT
  changes since then, among them Cranelift `opt_level` `none` (A-jit-optlevel-none, about -26 % translation Ir),
  moved it; not attributed further.
- S4: ours is 13x QEMU and 22x Unicorn. The run is almost all translation (2,793 blocks translated, 8,259 dispatched,
  5.8 G host instructions, about 2.1 M per translation); QEMU's TCG needs about 0.7 G in total. Ours is faster than
  Renode (0.31x). Consistent with the opt_level section below (S4-mod).
- S3: both runnable competitors deliver all events (100,000 and 4,000 completions); Renode's timers drift as noted
  in the fidelity table.

### S3 on ours (A-u585-tim-dma board part, 2026-10-21; historical: measured with the core at 4 MHz, before the 48 MHz switch of A-rcc-msi-range)
Indicative: `./x bench --sims qemu,renode --scenarios S3-* --reps 3 --no-save` on the implementation branch (log not
kept in the repo; same host as above, CPUs 12, 14, no run discarded). `u585-bench` now has TIM2..TIM4 and GPDMA1, so
the ours / S3-* cells are no longer N/A.
| user cycles (Gc), ratio to qemu | qemu | renode | ours |
|---|---|---|---|
| S3-timer | 2.71 | 21.85 ! (8.05x) | FAILED validation: `irqs=100007` |
| S3-multitimer | 4.20 | 26.81 (6.39x) | FAILED validation: `irqs=100012,40004,15998` |
| S3-dma | 3.78 ! | N/A | 12.72 (3.37x) |
| S3-timdma | N/A | N/A | 0.77 |
- Validated on ours: S3-dma `blocks=4000 words=1024 irqs=4000 data=ok`, S3-timdma `transfers=100000 irqs=100`.
- Ours, counters (`SIM-STATS`): S3-dma 2.153 s simulated (8.61 M CPU cycles), 8,192,008 timer events (one GPDMA slot
  per hclk cycle of a running transfer: 4,000 blocks x 2,048 slots), 32,047 MMIO accesses; S3-timdma 1.004 s simulated,
  300,012 timer events, 100,459 MMIO accesses (each DMA write to GPIOA BSRR is one), 0.20 s wall.
- S3-timer / S3-multitimer on ours: the 100 kHz update leaves 40 CPU cycles per update at 4 MHz; the ISR path (entry
  12, eight instructions, return 10, about 36 cycles under `approx:m4`) plus the main loop's check (about 10 cycles)
  exceeds that, so after an exception return the next update is often already pending and the ISR runs again before
  the main loop's `cpsid`. No update is lost in S3-timer (one ISR per 10 us over the whole run), but the main loop sees
  `ticks >= 100000` only 7 updates late (S3-multitimer: 12 late; the 40 kHz and 16 kHz counts are within the +-1 %
  rule). The exact count check (`S3_EXPECT`, `t0 == 100000`) fails; no tolerance was added (escalated: the u585
  platform's 4 MHz core clock vs the 100 kHz workload is a benchmark design question).

### Build profiles (decided 2026-10-21)
- `[profile.release]`: `lto = "fat"`, `codegen-units = 1`. Used by `./x bench` and for any measurement of speed.
- `[profile.gate]`: inherits release with `lto = false`, `codegen-units = 16` (Cargo's default, restated because
  release sets 1). Used by the gate's perf stage for HEAD and base to keep its builds short; instruction counts
  are compared between two builds with identical settings only (fallback when base lacks the profile: `--release`
  with the gate settings forced through `CARGO_PROFILE_RELEASE_*`, gates.md).
- Criterion (`cargo bench`) uses `[profile.bench]`, which inherits release, so it also builds with fat LTO.
- Timing never uses `--stats` (exact block counters); `SIM-STATS` comes from one untimed run per scenario.

### opt_level speed vs none (2026-10-21)
Question (human): should Cranelift `opt_level` default to `none` until tiered compilation exists
(execution.md "Hybrid")? This section measured only. **Adopted 2026-10-21 (human):** `none` is the
default (A-jit-optlevel-none, `OPT_LEVEL` in `crates/sim-engine/src/runtime/code.rs`); the two perf-stage regressions
below (indirect_flash, loop_with_32_loads) were accepted with `Perf-accepted:` lines (gates.md).

Method. Base commit a9725ac (main, after A-jit-memfast). One scratch build, release profile (fat LTO, one CGU), in
which `new_module` (`crates/sim-engine/src/runtime/code.rs`) reads the flag from the environment variable
`SIM_OPT_LEVEL` (default `speed`); both variants are the same binary, so layout and build settings are identical
(the edit is not committed). Everything ran inside `./x env`; helper scripts and scratch ELFs lived under `target/`
(deleted afterwards).
- Host Ir: callgrind (`--compress-strings=no --compress-pos=no`) of `u585-cpu-only`. Split: generated code = self
  cost of the anonymous (`ob=???`) JIT code; translation = inclusive cost of `Engine::translate` (decode, IR,
  lowering, Cranelift, install); dispatch = `Engine::drive` inclusive minus the two (`drive`, `CodeModule::entry`,
  runtime); other = the rest of the process.
- Time: `getrusage` (user + sys) per run of the binary, pinned to one core (CPU 4, CPU 6 for the repeat), variants
  interleaved with alternating order, one warm-up run. Host: Ryzen 7 7840U, load average 2.5 to 3.2 (1 min; 15 min
  about 9.5), `/proc/pressure/cpu` some avg10 = 0.00 throughout (avg60 0.1 to 0.5). Spread (CV) 1 to 6 %.
- Workloads. S1: the bench-cache `u585/S1-coremark.elf`, 2000 iterations (as `./x bench`). Startup / large image:
  S4-startup itself does not run on `u585-cpu-only` (`plat_init` touches RCC/GPIO/USART: "BENCH-END fail"), so
  the S4 image was rebuilt in scratch with `plat_init` an empty function (everything else identical: 2600 generated
  straight-line functions, 298 KB, each executed once; 8,252 blocks dispatched, 2,787 translations) = **S4-mod**.
  Also CoreMark compiled with 1 and 10 iterations (**cm1**: 457 translations, 64,525 blocks; **cm10**: 469
  translations), where translation dominates. Perf stage: `perf_runner` built with `--profile gate` (as the gate
  does), marginal Ir per iteration from `--iters 10` and `40`.

S1 CoreMark (2000 iterations, 1,384 translations), host Ir:
| | speed | none | none vs speed |
|---|---|---|---|
| total | 9,572 M | 9,292 M | -2.9 % |
| generated code | 6,721 M (70.2 %) | 7,091 M (76.3 %) | +5.5 % |

Note (2026-10-21, tiering measurement M1/M2): the +5.5 % generated-code difference does not reproduce on
current main; `speed` code is only 1.8 % smaller than `none` on S1 (specs/archive/reviews/2026-10-21-tiering-measurements.md).
| translation | 2,505 M (26.2 %) | 1,855 M (20.0 %) | -25.9 % |
| dispatch (drive etc.) | 328 M (3.4 %) | 328 M (3.5 %) | 0 |
| other | 18 M | 18 M | 0 |
| user+sys time, median of 7 (CPU 4) | 0.710 s | 0.608 s | -14.4 % |
| user+sys time, median of 21 (CPU 6) | 0.711 s | 0.610 s | -14.1 % |

Startup / translation-dominated runs (same binary, release):
| Image | translation share (speed / none) | host Ir speed | host Ir none | time speed | time none |
|---|---|---|---|---|---|
| S4-mod (298 KB, each function once) | 99.9 % / 99.8 % | 7,783 M | 5,890 M (-24.3 %) | 0.876 s | 0.612 s (-30.2 %) |
| CoreMark, 10 iterations | 95.5 % / 93.8 % | 885 M | 672 M (-24.1 %) | 0.122 s | 0.090 s (-26.2 %) |
| CoreMark, 1 iteration | 99.0 % / 98.7 % | 843 M | 630 M (-25.2 %) | 0.120 s | 0.087 s (-27.8 %) |

Times are medians of 15 interleaved runs (user+sys; wall within 1 %). S4-mod: 2,787 translations, about 2.8 M Ir
per translation at `speed` against 2.1 M at `none`.

Perf stage (gate profile, marginal Ir per iteration; steady-state code only):
| Workload | speed | none | none vs speed |
|---|---|---|---|
| dispatch/direct_flash | 140,267 | 140,267 | 0.0 % |
| dispatch/direct_ram | 140,503 | 140,485 | 0.0 % |
| dispatch/indirect_flash | 260,267 | 280,267 | +7.7 % |
| dispatch/unchained_flash | 1,850,267 | 1,850,267 | 0.0 % |
| fast_path_load/loop_with_0_loads | 20,506 | 19,506 | -4.9 % |
| fast_path_load/loop_with_32_loads | 341,506 | 372,505 | +9.1 % |

(Total Ir at `--iters 10`, which includes translation: direct_flash 42.4 M vs 33.0 M, loop_with_32_loads 28.7 M vs
22.3 M.) The perf ratchet (limit +2 %) would flag `none` on loop_with_32_loads and indirect_flash; the 0.0 % rows
are loops where the optimizer has nothing to improve.

Reading.
- `none` wins wherever translation matters: translation itself costs 24 to 26 % less Ir (Cranelift's optimizer and
  egraph are skipped); on startup-like runs that is -24 % Ir and -26 to -30 % time (S4-mod 0.88 s to 0.61 s). Time
  falls more than Ir because translation runs at a lower IPC than generated code.
- `none` also wins on S1 as it is measured today: 2000 iterations still spend 26 % of Ir in translation, so total Ir
  is -2.9 % and user time -14 % (two independent pinned series agree), although the generated code gets 5.5 % more
  Ir (+370 M).
- `none` loses on steady-state code: 0 to +9 % Ir per loop iteration in the perf set, worst for dense fast-path
  loads (+9.1 %) and indirect dispatch (+7.7 %). On S1 the saving is a fixed 650 M Ir (1,384 translations) and the
  penalty 0.19 M Ir per CoreMark iteration, so by Ir the break-even is about 3,500 iterations; by time it is later,
  because translation Ir are slower than generated-code Ir. Beyond that `speed` wins: a longer S1 or any hot-loop
  firmware favors `speed`. This is what tiering (`none` first, `speed` for hot blocks) is meant to resolve.
- The perf ratchet measures steady state, so switching the default to `none` would trip it (+9 % on
  loop_with_32_loads) and needs an explicit exception or a gate that pins the option.
- Caveats: instruction counts are exact, times come from one host and 7 to 21 runs; S4-mod is the repo's S4 with a
  no-op `plat_init`, not a real firmware; no larger real image runs on the CPU-only machine.
