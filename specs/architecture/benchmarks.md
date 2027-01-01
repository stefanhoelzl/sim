# Benchmarks

Crates: `sim-model-bench`, `sim-model-cortex-m`
Read first: [testing](testing.md#system-tests-the-engine-configurations-and-the-system), [the bench
board](bench-board.md)

The benchmarks measure the simulator's speed, with two tools that each answer one question. `./x bench` answers
what changed in sim between two commits: it counts host instructions under callgrind, the same numbers under any
machine load, and the gate's speed check runs the same measurement. `./x bench-reference` answers how sim compares
with QEMU with `-icount` and Renode as a user feels it: wall time, on a cloud machine. Both run the
same benchmark firmware, which also runs as the `bench` test class, where each benchmark checks its own result.

```text
 bench/firmware/ ──► tools/bench/build.py ─┬─► gate build ──┬─► test class bench ──► verdict, stored cycles
                                           │                └─► ./x bench ──► bench/numbers.toml
                                           │                     (callgrind)        │
                                           │                                        ▼
                                           │                              the gate's speed check
                                           └─► competitor build ──► ./x bench-reference
                                               (per platform layer)  (wall time) ──► bench/reference/reference.json
```

`bench/firmware/` holds the ports and platform layers that `tools/bench/build.py` builds into ELF files. The gate
build runs on sim's machines: the test class `bench` runs it, and so do `./x bench` and the speed check, which reads
`bench/numbers.toml`. The competitor build runs on every simulator in `./x bench-reference`, whose entries are in
`bench/reference/reference.json`.

## The benchmark firmware
- **The ports** (`coremark-port/`, `embench-port/`, and the ports of `membench`, `irqbench`, and `fpbench`) run each
  benchmark unmodified between two triggers: `BKPT #1` before the measured work and `BKPT #2` after it
  (`bench_start_trigger()`, `bench_stop_trigger()` in `common/bench.h`). The run ends in `BKPT #0` with `r0` the
  benchmark's verdict, 1 for a pass. Every simulator stops at the same three points.
- **No semihosting:** `bench_printf` writes into `bench_out` in SRAM with its length in `bench_out_len`; a debugger
  or a runner reads it after the end.
- **CoreMark:** the 2K validation run (`TOTAL_DATA_SIZE` 2000, seeds 0x3415, 0x3415, 0x66). Its own check is
  incomplete without a time base, so the verdict is its output: the lines of
  `bench/firmware/coremark-port/expected.txt` in order, and no other line that holds `ERROR`. The `crcfinal` of each
  iteration count comes from runs outside sim: a host build for the gate build's count, QEMU, Renode, and Unicorn
  agreeing for the competitor build's (`tools/bench/coremark-crcfinal.toml`).
- **Embench-IoT 1.0:** its 19 kernels; `verify_benchmark` sets `r0`, and the port prints `verify_benchmark: %d`, so a
  correct run prints `verify_benchmark: 1`, the line `bench/firmware/embench-port/expected.txt` holds per kernel.
  `CPU_MHZ` is a workload, never a score.
- **`membench`, `irqbench`, `sigbench`, `fpbench`, and `dmabench`** print their output in one format; the verdict is
  exactly the lines of their `expected.txt`. [`membench`](#membench), [`irqbench`](#irqbench),
  [`sigbench`](#sigbench), [`fpbench`](#fpbench), and [`dmabench`](#dmabench) describe their kernels,
  [membench.h](../../bench/firmware/membench/membench.h), [irqbench.h](../../bench/firmware/irqbench/irqbench.h),
  [bench/firmware/sigbench/README.md](../../bench/firmware/sigbench/README.md),
  [fpbench.h](../../bench/firmware/fpbench/fpbench.h), and
  [dmabench.h](../../bench/firmware/dmabench/dmabench.h) list them, and
  [the bench peripherals](bench-peripherals.md) holds those they reach.
- **The expected file** of a benchmark other than CoreMark is that of the build list it belongs to
  (`common.expected_file`), Embench's, `irqbench`'s, `sigbench`'s, `fpbench`'s, `dmabench`'s, else `membench`'s.
- **The platform layers** (`targets/<target>/`): each target's `memory.ld`, and where a simulator needs one, a
  trigger handler (`trigger.c`). `common/startup.c` points HardFault and DebugMonitor, where a `BKPT` goes without
  halting debug, at `Trigger_Handler`, and every other exception vector at one handler that ends the run as a failure.
  The entries of `SVCall`, `PendSV`, and `SysTick` are weak aliases of that handler, `SVC_Handler`, `PendSV_Handler`,
  and `SysTick_Handler`, which a kernel of `irqbench` or `dmabench`, or `fpbench`'s switch kernel, replaces with its
  own. For `fpbench`'s ELF files alone, it first turns the FPU on.
- **The two builds:** `tools/bench/build.py` builds with the pinned `arm-none-eabi-gcc`, CoreMark and Embench at
  the commits of `sources/manifest.toml`, into the tool cache under a key of `bench/firmware/`, the script, both
  commits, the compiler's version, and the build's target and sizes, SysTick's reloads among them.
  - The gate build, on sim's layer `targets/sim/`, the bench machine's flash and SRAM, with CoreMark at 10
    iterations, `CPU_MHZ` 1, `MEMBENCH_SCALE` 1.
  - The competitor build (`--bench TARGET`), per platform layer of `BENCH_TARGETS`, with CoreMark at 3000 iterations,
    `CPU_MHZ` 600, and the larger scales of `membench`, `sigbench`, `irqbench`'s interrupt kernels, `fpbench`'s
    kernels, and `dmabench`'s, each kernel of the last three with its own, plus `empty.elf`, whose two triggers are back
    to back, the cost of a window alone.
- **One bench machine:** every benchmark runs on `sim-model-bench`'s `BenchMachine`, in the benchmark tests, in
  `./x bench`, and in `./x bench-reference`; [the bench board](bench-board.md#concepts) holds its window and what
  the competitors present.

## `membench`
`membench` measures memory access as firmware makes it. No recognized benchmark covers memory access on a
microcontroller, so its kernels compile the patterns that a study of 29 open firmware projects found
(`specs/planned/memory-access/study/report.md` at `53b89502d`), written fresh from them, not from a project's code or
from sim's access path. Per part, one ELF per kernel, `membench-<part>-<kernel>`, and one mix, `membench-<part>`
(`build.MEMBENCH_PARTS`); each kernel's source opens with the patterns it compiles and the code of each.

| Part | What it does | Kernels |
|---|---|---|
| `system` | Real-Time Operating System (RTOS), driver, protocol, and interpreter code over data in RAM and flash | `queue`, `stream`, `lists`, `alloc`, `packets`, `calls`, `copies`, `interpreter` (S1 to S8) |
| `arrays` | library code over arrays | `dot`, `biquad`, `fft`, `strided`, `cipher`, `hash`, `bignum`, `pixels` (A1 to A7; A3 as `fft` and `strided`) |
| `code` | `system`'s nine ELFs, linked so that their code runs from RAM | as `system` |
| `registers` | the registers of the [bench peripherals](bench-peripherals.md) | `poll-short`, `timebase`, `status`, `items`, `writes`, `config` (R1 to R6); `poll-long` outside the mix |

- **A kernel** (`membench.h`): `<kernel>_init()` sets up its data before the window; `<kernel>_call()` runs one
  repetition on the same input and returns its checksum, which doesn't depend on the calls before it;
  `<kernel>_verify()` is its self-check after the window.
- **The code rules:** code in C on `bench.h`, data of the kernel's own. No result depends on an absolute address: a
  pointer is never hashed, compared by value, or folded into a checksum, so every platform's RAM base prints the same
  lines. The checksum (`mb_mix()`) covers every output by value and position (`FAILED_APPROACHES.md`, "A checksum that
  isn't value-sensitive"). An unaligned access goes through a packed struct's field (`mb_ld32u()` and its kind), never a
  cast, so GCC can't merge it into an `LDRD` or `LDM`, which fault unaligned. Copies and fills are loops of the kernel's
  own, never a C library routine, and `membench_common.h`'s pragma keeps GCC from substituting one. Only a `registers`
  kernel's waits depend on time, [the guest's](bench-board.md#the-guests-time).
- **A kernel's ELF** (`main_kernel.c`): `MEMBENCH_CALLS` x `MEMBENCH_SCALE` calls between the triggers, then the
  verify, then the line `checksum: 0x%08x` of the last call. `build.MEMBENCH_PARTS` holds the calls, which size the
  gate build's window to about 4 M guest cycles, `registers`' to about 1 M accesses to the bench peripherals.
- **A mix** (`membench_mix.h`, `main_<part>.c`): its `SEQUENCE` calls each kernel its repeat count, and `MEMBENCH_SCALE`
  repeats the sequence. The source freezes the counts: the kernel's proportion of the study x the sequence's target
  total / the kernel's accesses per call, measured on QEMU, where a kernel's accesses include its callees'. `registers`
  counts events instead of accesses, a poll loop one event whatever its reads
  (`specs/planned/memory-access/membench-data-report.md` and `bench-peripherals-competitors-report.md` at `53b89502d`).
  After the window each kernel verifies, `r0` all of them; then the mix prints the checksum lines in its sequence's
  order, so its lines are its kernels' lines. A change of a count or of a kernel makes another version, with its own
  numbers; `registers`' mix is version 2.
- **The scales** (`build.MEMBENCH_SCALE`, `BENCH_MEMBENCH_SCALE`): 1 in the gate build; in the competitor build 600 for
  a kernel and 150 for a mix, and 10 for `registers`, whose accesses Renode bounds. A call's result doesn't depend on
  the calls before it, so both builds print the same lines, and `bench/firmware/membench/expected.txt` holds the values
  QEMU, Renode, and Unicorn agree on in the competitor build, which a run of the gate build on Unicorn confirms;
  `registers`' are those QEMU with `-icount` and Renode agree on, which sim's gate build confirms.
- **A wait:** a `registers` kernel that waits on the bench clock (`poll-short`, `poll-long`, `timebase`, `status`) folds
  what its wait saw into its checksum, never how many reads it took, and prints no count of them: the reads follow the
  firmware's timing, which differs per simulator ([what a kernel prints](#what-a-kernel-prints)). Its self-check is its
  timeouts, which stay 0, and `timebase`'s also that the time it composes from `VALUE` and `WRAP` keeps up with `UP`, so
  a lost reload fails it.
- **`membench-code`** (`build.MEMBENCH_CODE`): each `system` ELF linked with `common/sections-ram.ld` in place of
  `sections.ld`. Flash holds the vector table and the section `.boot` (`BENCH_BOOT`: `Reset_Handler`,
  `Exception_Handler`, `bench_exit`, QEMU's `Trigger_Handler`), all that may run before the copy; the code, its literal
  pools, and the constants go into the output section `.data`, which `Reset_Handler`'s unchanged `.data` loop copies
  to RAM before `main`. The writable data start on a 4 KB page of their own, since Unicorn sends every store to a page
  with translated code down its slow path. `sections.ld` matches `.boot` in one statement with the code, so the other
  ELFs keep their bytes. The lines are `system`'s under the `code` names. On `qemu-an505` the flash's role is SSRAM1,
  so every ELF there runs from RAM.

### The test firmware of code in RAM
`bench/firmware/code-in-ram/` (`build.CODE_IN_RAM`) holds two ELFs that are never benchmarks, linked with
`sections.ld`. The code they copy and write is assembly, in pieces between labels, each starting and ending on a word,
position independent; `main` copies a piece word by word into a word-aligned buffer in `.bss`, so the copy keeps every
alignment, and runs written code only after `DSB` and `ISB`. Calls between flash and RAM go through a register.
- `code-ram-loaded`: a loop, an IT block, a `TBB` table, a 32-bit instruction at an odd halfword, and literal loads,
  each from its RAM copy against the flash original; calls from RAM to flash and back; one piece at two RAM addresses;
  an overlay copied over another at the same address, then the first again.
- `code-self-modifying`: a `MOVS` rewritten by a halfword store for 64 values; stores of each width into code (a byte,
  a word over two instructions, an unaligned word over three halfwords, an `STM` of four words, a 32-bit
  instruction's second halfword); a store into the instruction right after its own `ISB`; an interrupt-chain slot
  written per entry; a literal word beside the code changed as data; a store of the bytes already there.

Each prints one `checksum: 0x%08x` line per case, over every result by value, and sets `r0` from its checks. Their
lines in `bench/firmware/code-in-ram/expected.txt` are those QEMU, QEMU with `-icount`, Renode, and Unicorn print alike,
checked on them once; `code_in_ram.rs` runs each on the bench machine whole and split at every cycle of its window.

### The test firmware of the u585p map
`bench/firmware/plainregs/plainregs.c` (`build.PLAINREGS`) builds four ELFs that are never benchmarks:
`plainregs-reads`, `plainregs-writes` (`WRITES`), `plainregs-callback-reads` (`CALLBACK`), and
`plainregs-callback-writes`. Each makes word accesses to the registers of the u585p map's 101 peripherals, one
peripheral after another in address order, a round outside the window and `ROUNDS` rounds in it, and prints one line
`sum %u` over its loads: six loads or, with `WRITES`, six stores per peripheral, to the plain registers or, with
`CALLBACK`, to the callback ones. The peripherals' bases are a table in SRAM, so the loop's own loads are a memory's.

The u585p map (`u585p.rs`) is a chip of the U585's flash, its SRAM, and its 101 Non-secure peripheral windows, each a
model of 12 word registers, six of them plain bytes of its view and six callbacks: 303 small plain ranges beside two
memories, so its accesses take the [routines](access-site.md#the-routines). Each ELF runs on it from its triggers to
its end, once on the translator and once with the fast path off; the helper alone is the oracle, with the same
output, checksum, core state, chip, and cycles.

## `irqbench`
`irqbench`'s benchmarks take exceptions: kernels of the patterns of open firmware that call a kernel or a privileged
service through `SVC`, each kernel an ELF of its own, and their mix, and
[the interrupt kernels](#irqbenchs-interrupt-kernels) of PendSV and SysTick. A few words of work in each handler keep
the exception's entry and return, not the service, the bulk of the window.

| Kernel | Pattern |
|---|---|
| `irqbench-svc-call` | an API call through `SVC #0`, the function in r12 and its arguments in r0 to r3; the handler loads the stacked frame, calls the function, and stores its result into the stacked r0 (CMSIS-RTOS2 RTX5) |
| `irqbench-svc-number` | a service number in the instruction: the handler reads the stacked pc, loads the `SVC` halfword before it, and dispatches by a `switch` on the number (FreeRTOS's Armv8-M port, Zephyr) |
| `irqbench-svc-unprivileged` | a thread on the process stack, unprivileged, calls privileged services, then returns to privileged code on the main stack by a last `SVC` (Zephyr's user mode, FreeRTOS's MPU port) |

- **Each kernel** has `membench`'s three entry points and its handler, `<kernel>_svc` (`irqbench.h`), and the build
  links it with `membench/main_kernel.c`; in its own ELF its handler is `SVC_Handler`, at the SVCall vector.
- **A call's result doesn't depend on the calls before it**, as `membench`'s rule says: the `checksum:` line of the
  last call is the same at every scale, so the gate build prints the lines the competitor build's runs checked.
- **The unprivileged kernel** enters the thread inside each call, privileged on the main stack: it sets the PSP and
  the stack and privilege bits of `CONTROL`, makes the thread's service calls by `SVC`, and ends with a last `SVC`
  whose handler clears nPRIV and returns with `EXC_RETURN.SPSEL` 0. So the triggers and the end run privileged on the
  main stack, as in every other ELF.
- **No value of the security state** goes into a checksum, since QEMU's AN505 runs Secure and Renode's L552 without
  the Security Extension, so their `EXC_RETURN` values and program status words differ. A handler finds the stacked
  frame by `EXC_RETURN`'s bit 2 alone.
- **The mix** `irqbench` (`main_irqbench.c`) runs the three kernels in a fixed sequence with frozen repeat counts,
  each kernel about a third of the sequence's instructions. Its one `SVC_Handler` branches to the handler of the
  kernel that runs, the word `irqbench_handler`, which the sequence sets before each kernel's calls; a change of a
  count or a kernel makes the mix's next version.
- **The vectors**: `common/startup.c`'s SVCall, PendSV, and SysTick entries are `SVC_Handler`, `PendSV_Handler`, and
  `SysTick_Handler`, weak aliases of the failing handler, so every ELF that defines none keeps its bytes.
- **In the build**, `IRQBENCH` lists each kernel with its entry points' prefix and its calls per unit of the scale,
  sized to `membench`'s gate window on QEMU with `-icount`, and the mix; the scale is 1 in both builds. Its ELFs are in
  `common.BENCHMARKS`, and their expected file is `bench/firmware/irqbench/expected.txt`.

### `irqbench`'s interrupt kernels
Four kernels beside the three SVC kernels and their mix, each a benchmark of its own and a pattern of open firmware,
cited at its source in the kernel's file (`specs/planned/interrupts/irqbench-interrupts-report.md` at `f1260dc14` has
each file and line).

| Kernel | Pattern |
|---|---|
| `irqbench-pendsv-switch` | two threads on process stacks; a thread yields by a store of ICSR.PENDSVSET, and PendSV, at the lowest priority, saves r4 to r11 and the PSP, picks the other thread, and returns |
| `irqbench-systick-poll` | SysTick at 1 kHz; its handler adds 1 to a tick word in RAM, which a delay polls |
| `irqbench-systick-wfi` | SysTick at 100 kHz; the idle loop masks by PRIMASK, tests for work, sleeps by `WFI`, and unmasks, where the core takes the tick |
| `irqbench-systick-preempt` | SysTick at 100 kHz at a higher priority than PendSV, whose handler does deferred work that each tick preempts |

- **A call is whole:** it starts and ends in privileged Thread mode on the main stack, with PRIMASK 0, SysTick off,
  and no exception pending, so the triggers run as in every other ELF.
- **A call takes an exact count of ticks:** the handler of the call's last tick stops SysTick and clears its pending
  state. Why: without `-icount`, QEMU's SysTick follows host time, so a tick lands anywhere.
- **What a kernel prints** are values that the counts fix: the threads' values after their switches, the ticks, the
  nested entries. Never SYST_CVR, how many polls or sleeps a tick took, or a value that depends on the platform. Its
  self-check computes the same values without the exception path, and that the call was whole. A tick lost or
  counted twice is beyond the poll and the wfi kernel's self-check; [the board's programs](board-programs.md) hold
  the count of SysTick's exceptions.
- **A tick holds the same work on every simulator.** sim counts a tick in cycles, a competitor in instructions, and
  sim's cost table charges a load 2 cycles and a taken branch 3. So the poll and the preempt kernel have reloads of
  their own per platform (`build.IRQBENCH_TICKS`, `build.SYSTICK_COUNTS`): a competitor's tick holds the
  instructions that sim executes in one, 91 415 and 1 143, counted on sim. The wfi kernel sleeps through its ticks,
  so its period fixes no work. QEMU with `-icount` counts 50 instructions per count of SysTick. Renode counts 100,
  and its period is its reload, not the reload plus 1; its tick of the preempt kernel, 11 counts, is 3.8 % short of
  sim's, where 12 would be 4.9 % long.
- **The lists:** `build.IRQBENCH_PENDSV` and `build.IRQBENCH_SYSTICK`, in `common.BENCHMARKS` behind `irqbench`'s.

## `sigbench`
`sigbench` measures signals between models: six kernels, K1 `periodic`, K2 `deadline`, K3 `serial`, K4 `sampling`, K5
`chain`, and K6 `clocks`, each the polled form of signal patterns that a study of open firmware found
(`specs/planned/connections/signal-report.md` at `caefe55d3`), and a mix of all six. Two kernels' signals leave the chip
through pins, K3's to the other UART and K5's to a keyboard, and the others' stay in it. The kernels poll bench
peripherals, four timers, a converter, a clock block, two UARTs, and a port of pins ([the bench
peripherals](bench-peripherals.md#the-timers));
[bench/firmware/sigbench/README.md](../../bench/firmware/sigbench/README.md) lists the kernels, how they build, and each
kernel's events per call.

### What a kernel prints
A kernel prints only values fixed by the models' own instants: captures, codes, counts at model events. A kernel
checks a value it reads at an instant the firmware picks, and never prints it.
- **K1** prints its wraps and the sum of its periods in ticks; it reads its 64-bit time (value, flag, value) at its own
  instant and checks it against them.
- **K2** prints the captures of its matches, which equal its deadlines, and the order its nodes ran; a deadline is a
  count from the timer's start, and a compare written behind the count (read before the write) fails the self-check.
  It checks `CMPOK`'s delay, 2 to 3 slow cycles.
- **K3** prints the bytes of its bursts at matching settings, and of each burst between UARTs of different ones the
  count of frames, of framing errors, and of parity errors. The instants of a frame's samples fix them, so a burst at
  different settings goes into the transmit FIFO at once, and its frames follow each other without a gap whenever
  firmware writes.
- **K4** prints the codes of the triggered and back-to-back phases, whose samples lie at fixed counts from their phase's
  start, and of the software phase, which converts a held level.
- **K5** prints the widths of its captures, which equal the table, and the columns it reads at each scan of the
  keyboard, which equal its own copy of the list; never an absolute capture, which depends on when `TIM2` started.
- **K6** prints its switches and `TIM0`'s wraps between `TIM3`'s updates: a switch happens at `TIM3`'s update, and the
  kernel writes `TIM0`'s new `ARR` before reading `SWF`, so a late write is `CLK`'s `OVR`. The clock block changes
  only its timers' rates, and the core runs at 160 MHz on every platform, so K6's lines don't depend on the core's
  clock.

## `fpbench`
Four hard-float kernels, each with an ELF file of its own and a pattern of open firmware, cited at its source in the
kernel's file (`specs/planned/floating-point/fpbench-report.md` at `c819a1fab` has each file and line, and the FP
instructions each kernel runs).

| Kernel | Pattern |
|---|---|
| `fpbench-filter` | cascades of second-order filter stages (`biquad`), transposed direct form II, over blocks of samples |
| `fpbench-control` | steps of a motor's current control: the ADC's counts to currents, Clarke, Park, two PID controllers with limits, inverse Park, and the voltages to a timer's compare values |
| `fpbench-matrix` | matrix products, then the normalization of a vector by a square root and divisions |
| `fpbench-switch` | two threads with live values in S0 to S31 that yield through PendSV, whose handler tests FType and saves S16 to S31 beside R4 to R11 and LR |

- **The flags:** `build.FP_CFLAGS`, the other ELF files' `CFLAGS` with `-mfpu=fpv5-sp-d16 -mfloat-abi=hard` in place of
  soft float, and `-ffp-contract=off -fno-math-errno`.
- **The fused sums are explicit** (`FP_FMA`), those that the pinned GCC fuses by default in the pattern's own code. Why:
  what GCC fuses depends on the code's shape, so a self-check written another way would round otherwise, and the mix of
  instructions must be that of firmware. Two uses are the kernels' own code, in no pattern: the control kernel's
  conversions to the timer's compare values, and the switch kernel's `steps()`, which mirrors the `VFMA` instructions of
  its threads. GCC emits no `VMLA` or `VMLS` here, so no kernel measures them.
- **Values are normal or zero:** no NaN, infinity, or subnormal reaches an operation or leaves one, and FPSCR keeps its
  reset modes.
- **What a kernel prints** is a checksum of its results' bits, never of FPSCR, EXC_RETURN, or a frame. Its self-check
  computes the same results on a plain path.
- **The switch kernel's second thread** starts without an EXC_RETURN of its own: the handler gives it the LR of the
  call's first entry with FType 1. Why: a constant names a security state, and QEMU's AN505 runs Secure where Renode's
  L552 has no Security Extension.
- **The list:** `build.FPBENCH`, in `common.BENCHMARKS` behind `sigbench`'s. sim runs the arithmetic in SSE behind a guard,
  and the soft float where the guard refuses.
## `dmabench`
`dmabench` measures transfers beside the core: ten kernels, each a pattern that a study of open firmware's DMA found,
in the form in which firmware waits for it, by interrupt or by poll, and their mix. They run on [the bench
DMA](bench-dma.md) and the peripherals that pace it. The list `build.DMABENCH` is the last of `common.BENCHMARKS`;
beside sim, QEMU with `-icount` and Renode run it, each ELF at [its rate](bench-board.md#the-guests-time).

| Kernel | Pattern | The core waits | A call |
|---|---|---|---|
| `copy` | blocks between memories, the next started in the interrupt of the one before | asleep by `WFI`; for the last block on a RAM flag | 4 blocks of 2 048 words, one of 32 |
| `message-irq` | messages on a channel per direction, set up for each | asleep by `WFI` until both ends; by `WFE` on a flag; on a RAM flag | 44 exchanges of 60 or 404 bytes, 3 transmit blocks, a sector of 512 bytes; 68 ticks |
| `message-poll` | the same exchanges | by a poll of each channel's `STATUS` | exchanges of 60, 404, and 1 500 bytes |
| `ring-in` | two endless receive rings, read behind the channel at the half, the full, and the idle event | asleep by `WFE` | 512 bytes in 4 blocks; 31 laps of 32 words, which the handler sums |
| `ring-out` | two endless transmit rings, refilled ahead of the channel | on a RAM word, then `main` refills; asleep, the handler refills | a lap of 4 096 halfwords, two of 512 words |
| `periph` | frames of bursts into a register that forwards them to four, beside two endless tables into registers | asleep by `WFI`; nothing waits for the tables | 12 frames of 17 or 19 requests; 12 ticks |
| `list` | a ring of 8 descriptors, handed over by owner bits; the handler turns its interrupt off, `main` takes those with a clear bit | asleep by `WFI` | 24 frames of 148 or 14 words |
| `2d-poll` | fills, a translucent fill in place, an image blended, a copy with a line offset | by a poll of the start bit | 5 operations, 24 960 pixels |
| `2d-irq` | a render buffer copied into the frame buffer, its format converted, while the core draws the other buffer | draws longer than the copy takes, then looks at a RAM flag | 2 copies of 128 x 51 pixels |
| `head` | a packet whose head the handler reads while the rest arrives, and decides by its type | asleep by `WFI`; the handler polls `COUNT` | 4 packets of 3 to 34 bytes; 4 ticks |

- **Each kernel's file** opens with the patterns it compiles, each with its project, file, and lines, and ends its
  comment with the counts of a call that the data fixes. Of `periph`, the data fixes the beats of the frames' channel
  alone, and of `list` the blocks that `main` takes: the tables and the ring run on until `main` stops them.
- **The expected lines come from no run.** `tools/bench/dmabench_lines.py` computes each from the kernel's data and
  counts and the 2D unit's arithmetic, without a DMA, and `tools/bench/test_dmabench.py` holds `expected.txt` to it.
  Each kernel's verify is a second computation without a DMA, by the core.
- **What a line covers:** every unit that a peripheral's channel received, by value and position, but for those the table
  names. A line ends with the kernel's count and its failures: a channel's `ERR` or `OVR`, a `BenchFifo`'s `OVR` or
  `TXOVR`, a half refilled too late, work that outlasted its ticks. `copy`, `2d-poll`, and the first copy of `2d-irq`
  move far more than their core could read in the time, so their lines hold one word in 64 and one pixel in 61 to 67 (one
  in 31 of `2d-poll`'s copy).
- **Every call counts:** each call's checksum must be that of the call before, or it's a failure that verify reads, so a
  wrong unit in any call fails the run where a line covers it. `2d-poll` alternates two frames, whose background and
  copied pixels differ, and compares each with its own kind's. `copy`'s blocks start a word apart. So a unit that didn't
  move leaves another value than its own.
- **What no check sees,** in bytes of a call:

  | Kernel | In every call | In a call before the last, besides |
  |---|---|---|
  | `copy` | 24 192 of its first three blocks, 124 of the fourth, which the short block overwrites | 7 940 of the fourth |
  | `message-irq` | 896, the transmit blocks and the sector, which nobody receives | |
  | `periph` | 3 328 of the frames, all requests but the last; of the tables all but the last entry of each, about 2 468 | |
  | `list` | the words of the frame that runs as `main` stops the channel, about 4 | |
  | `2d-poll` | 6 528, the background under the opaque widget | the pixels that no sample reads: all but 430 of the buffer's 26 112 and 168 of the copy's 5 120 |
  | `2d-irq` | 12 860 of the first copy | |
  | `head` | 16, the dropped packet's payload at both ends | |
- **The rules** are [`irqbench`'s interrupt kernels'](#irqbenchs-interrupt-kernels), and those of `dmabench.h`:
  - A call stops what it started, waits until the wire is empty, and puts both `BenchFifo`s at reset by `READY`; its
    lines are off at the NVIC and none pends. Verify doesn't look at SysTick's `ENABLE`, which [an external line sets
    on Renode](bench-competitors.md#limits).
  - `WFI` sleeps with PRIMASK set around the test. `WFE` sleeps unmasked, on a flag that the handler sets before its
    `SEV`, an `ISB` before the loop. The source writes both `.n`, so the assembler makes the 16-bit encoding that
    Renode's guard needs or fails; a tool test looks at every ELF's instructions.
  - The core never reads `RX` or writes `TX`: each item belongs to a channel, so no kernel depends on [the order of a
    request and the core's access](bench-dma.md#beats).
  - The core reads a buffer behind a channel, and writes one ahead of it, only after an access to that channel or in or
    after its handler ([what a core sees of memory](bench-board.md#what-a-core-sees-of-memory)). `list` may read an
    owner bit late; it then takes the descriptor at the next interrupt.
- **The counts:** `events.rs` stores the C model's events of a call per kernel, as QEMU with `-icount` and Renode
  counted them alike, and sim's must equal them; none comes from a run of sim. Where a channel runs on until
  `main` stops it, a count depends on that instant and isn't stored. `periph` has the beats of the frames' channel,
  and that no pixel, mark, or idle event comes; `list` has the blocks, and the same three. The others have every kind.
  The mix has its lines alone.
- **The ticks** of `message-irq`, `periph`, and `head`, which firmware's own timer starts, are `build.DMABENCH_TICKS`,
  in bench cycles; `build.systick_reload` turns them into each platform's reload, a competitor's by [the rate of the
  ELF](bench-board.md#the-guests-time), so a kernel's in the mix differs from its own ELF's. A transfer has a fixed
  number of ticks, 1 to 5, and its kernel waits for the last of them, so a call has 68, 12, and 4 ticks on every
  simulator, up to 2.5 bench cycles an instruction; work that takes longer fails the run.
- **The interrupts:** the ELFs link `common/vectors_lines.c`, and in a kernel's own ELF its handlers are at the vectors.
  In the mix each vector branches to the handler in the table of the kernel that runs, 5 instructions.
- **The mix** (`main_dmabench.c`) gives each kernel its share of the study's votes, counted in bytes moved: the
  channels' beats times their size, both ends of an exchange and of the wire, and the 2D unit's output. A sequence
  moves 1.71 MB in 4.3 s of guest time, each share within 0.6 points of the study's.
- **The sizes** are the study's but where Renode's 192 KB of RAM bound them: `2d-poll`'s last copy is 1 280 pixels a
  frame in place of 76 800 every two seconds, `2d-irq`'s 6 528 pixels in place of 13 056, twice as often.
- **A debug build** (`BENCH_EVENTS`) makes a debug build of the board's model print [its counts](bench-board.md#events)
  at both ends of the window.

## The benchmark tests
The test class `bench` runs the gate build on the bench machine: `crates/sim-model-bench/tests/benchmarks/`, the test
target `benchmarks`. It runs in the release profile, outside coverage and `./x check`; the gate builds the ELF
files and passes their directory in `SIM_BENCH`. Every benchmark is an entry of one list, checked by one pattern
(`pattern.rs`), so adding a benchmark is its entry in `build.py`'s list, its lines, its stored cycles, and
`./x bench --write`, with no test code. Beside the pattern, the same binary holds the tests of a mechanism on test
firmware: code in RAM (`code_in_ram.rs`, `flushes.rs`, `wipes.rs`), the core at 48 MHz and 120 MHz (`clocks.rs`),
and the fast path's map on a chip of its own (`u585p.rs`).

```text
 build.py's lists ──► ./x bench ──► bench/numbers.toml [elfs]: the list
        │                                        │
        ▼                                        ▼
 the gate's ELFs ──► benchmarks (sim-model-bench) ──► per entry, on BenchMachine:
                       cycles.rs, expected.txt files     whole on, whole off, sliced on and off
```

### The list
The list is `bench/numbers.toml`'s `[elfs]`, which the speed check holds current: `common.BENCHMARKS` in its order.
`list.rs` includes the file and reads it with a reader of the line format `./x bench` writes: the line `[elfs]`, then
one line `"<name>" = "<sha256>"` per benchmark, up to the next blank line; a file without `[elfs]`, an empty list, or
a line in another format fails the test, the line named. Each entry has its stored cycles in `cycles.rs` and its
expected lines in the file of its build list, chosen by the word its name starts with (`embench-`, `membench-`,
`irqbench-`, `sigbench-`, `fpbench-`, `dmabench-`; `coremark` is CoreMark's file), the rule `common.expected_file`
follows by list membership; `tools/bench/test_expected.py` checks that each list's names carry their word alone. A name
of the list without stored cycles fails, and so does a stored name not in the list.

### The checks
Per entry, on the bench machine, each run within twice its stored end:
1. **Whole, the fast path on:** `r0` 1, the verdict, and the cycles at `BKPT #1`, `#2`, and `#0` equal to the stored
   ones.
2. **Whole, the fast path off** (`without_fast_path`): the same.
3. **Sliced, on:** split at every 10 000 cycles and at seeded deadlines, each equal to check 1's run in its output,
   the core's state, the chip, and its cycles.
4. **Sliced, off:** the same two splits, each equal to check 1's run.

Each check is one test that runs the whole list and fails with every failing entry's first divergence, a line each.
The four share one pool of `available_parallelism` threads, so the test harness running them at once runs one pool's
worth of benchmarks, not four. Each run resumes past `BKPT #1` and `#2` as a debugger does. The stored cycles are the
cost table's oracle for the benchmarks; CoreMark's and Embench's were the same on the translator and on the
interpreter it replaced; the other benchmarks' are a baseline whose oracle is their expected lines. `sigbench`'s whole
runs also compare each kernel's events with its events per call, and `dmabench`'s the DMA's counts of the window with
the C model's per call ([the counts](#dmabench)), both in `events.rs`; and one more test holds `bench/rates.toml`, the
rates of the bench clock on the competitors, to the list's hashes and the stored cycles (`rates.rs`).

## The stop protocol
Every simulator's run speaks one protocol with `tools/bench/core.py`, through two FIFOs in its working directory.
At each stop the simulator's side writes one byte to `stop`: `1` or `2` at the triggers, `0` at the end, `f` at any
other stop. Then it waits for one byte on `go`. At `0` and `f` it has written the output buffer to `out.bin` and
`r0` to `r0.bin`. The run passes when its stops are `1`, `2`, `0` and its verdict holds (`verdict()` in
`tools/bench/common.py`).

| Simulator | How it stops at a `BKPT` |
|---|---|
| sim | the runner (`examples/shared/bench.rs` of `sim-model-bench`) runs with halting debug on, so `BKPT` halts the core; it resumes past `#1` and `#2` with `CortexM::resume`, and prints the guest cycles between the triggers |
| QEMU with `-icount` (`mps2-an505`) | guest time is the instructions executed (`-icount shift=0,align=off,sleep=off`); without halting debug a `BKPT` escalates to HardFault; QEMU's `Trigger_Handler` speaks the protocol through semihosting files, moves the stacked `pc` past the `BKPT`, and returns; QEMU runs without a debugger |
| Renode (STM32L552) | `BKPT` is DebugMonitor; `Trigger_Handler` sits alone on the last 4 KB page of the flash, where the one breakpoint of `gdb` reads the stacked `BKPT` and speaks the protocol; Renode runs with `SetGlobalAdvanceImmediately true` |

The guest time of a window is sim's cycles between the triggers at 160 MHz, for every simulator, so the tools compare
each one on the same work. A `membench-registers`, `sigbench`, or `dmabench` window ends at events of its bench
peripherals, not after a fixed count of instructions, so on the competitors their bench clock advances by sim's cycles
per instruction of the awake core ([the guest's time](bench-board.md#the-guests-time)).

## `./x bench`
`./x bench [REF] [--write]` builds the runner of the bench machine in the release profile (the example `profile` of
`sim-model-bench`, named by the one table `[workspace.metadata.gate.speed]` in `Cargo.toml`), and runs
every benchmark of the gate build under callgrind with `--smc-check=all`, in parallel, with an empty environment.
The runner's function `window`, never inlined, runs from `BKPT #1` to `BKPT #2`, and callgrind's `--toggle-collect`
counts it alone. The runner writes the block map of the window's blocks.

- **The numbers** of a benchmark: the window's host instructions at the block map's addresses are the generated
  code's, `generated`; every other one, the engine's stubs included, is Rust's, `rust`. Their sum is the window. The
  whole run doesn't count: its counts move with the path and the environment, the window's don't.
- **The checks:** a window that callgrind didn't see, an empty window, a map without blocks, or a window without
  generated code fails the command; the run's verdict must pass as in the reference runs.
- **The file** `bench/numbers.toml` (`--write`): format 2, the tools (`rustc`, the C library, valgrind), each ELF's
  hash of its loaded segments, and the numbers per benchmark. The hash leaves out the debug sections, whose strings
  name the worktree.
- **The comparison:** with the file committed at `REF`, else the tree's, over the benchmarks both hold with the same
  ELF. A benchmark whose ELF differs does other work, so the comparison skips it: its row has no change and no mark, one line
  below the table gives its numbers on both sides
  (`<name>: ELF changed: generated <old> -> <new>, rust <old> -> <new>, window <old> -> <new>`), and the sum over the
  compared ones is `common`. Another format, a missing key, or other tools make the whole comparison "not comparable":
  one line, no number.
- **A feature after an ELF change:** against `main`, a benchmark whose ELF a commit of the branch changed stays
  skipped until the merge, even where a later commit slows it. So a feature compares with the commit before it,
  `./x bench <that commit>`, where those ELFs are equal, and reports the rises. A feature that changes an ELF reports
  that benchmark's numbers side by side.
- **The host:** under valgrind the measured program sees valgrind's synthetic CPU, not the host's. Every host with
  the CPU flags `tools()` requires (`HOST_FLAGS` in `tools/bench/bench.py`) gets the same CPU and the same counts,
  whatever its model.

### Approximate real-time factor
Beside the numbers, and never in the file, `./x bench` prints a real-time factor per benchmark, marked `~`, and
their median, minimum, and maximum. It scales sim's last measured factor of `./x bench-reference` by the window's
instructions:

```text
factor ~ measured factor * window's instructions then / window's instructions of the tree
```

The measured factor is the window's guest cycles at 160 MHz over sim's time in the reference entry; the entry
holds the window's instructions of the gate build at that measurement. A benchmark without such an entry prints
`-`. No verdict uses the factor.

## The gate's speed check
`./x speed` (`tools/gate/speed.py`) measures the tree as `./x bench` does and judges `bench/numbers.toml`:

- It fails where the file isn't current: other tools, another ELF, a benchmark in only one of the file and the
  measurement, or a number more than 0.1 % off the measured. The fix is `./x bench --write`.
- Its line reports, and never fails on, the benchmarks whose window rises more than 2 % over `main`'s committed file,
  over the parent's where HEAD is `main`'s own commit; the worst with its percent, all of them in the log. It reads
  `against main: N of M rise more than 2 %, the worst ...; K with another ELF: <names>; J new`. M counts the compared
  benchmarks, the K with another ELF are [skipped](#x-bench) and named up to five, and the J are those `main`'s file
  lacks. The log and the Markdown name every skipped one. Where nothing is comparable (no local `main`, no file there,
  another format, or other tools), the line says why.
- The line ends with the approximate real-time factors. The table goes to the log, and as Markdown to
  `target/speed.md` and the job summary.

## `./x bench-reference`
`./x bench-reference` measures wall time, each simulator alone on its own cores, and keeps one entry per simulator and
benchmark in `bench/reference/reference.json`. It measures on one type of cloud machine, which `cloudlift` starts and
deletes; before that, an ssh-runner builds what this machine doesn't have yet. sim's runner is the example `bench` of
`sim-model-bench`, on the bench machine. Every simulator runs every benchmark. `./x` lists the options.

```text
 here              ssh-runner, if a part is missing   here                   c8a.large           here
 stale entries ──► build the missing parts ─────────► keep them, bundle ──► measure, print ──► verdicts, reference.json
```

### Entries and keys
An entry holds its key, its date, its runs with their times and, but for Renode, peak memories, the kernel and the
microcode of the machine, and for sim the guest cycles and the window's instructions of `./x bench`. Its key holds:
- the machine (`MACHINE` in `tools/bench/reference.py`): the instance type, the image's digest, and the CPU model;
- the sha256 of the measuring script, `tools/bench/core.py`, and of the simulator's adapter (`tools/bench/sims/`);
- what the adapter names. For a competitor these are its inputs: the pinned version, the module with its build's flags,
  the device and the C model, the platform, and the pinned version of GDB. For sim it's the hash of its runner;
- the hash of the ELF's loaded segments, and the rule for the number of runs;
- for a `membench-registers`, `sigbench`, or `dmabench` ELF on QEMU with `-icount` and on Renode, the rate of its
  bench clock ([the guest's time](bench-board.md#the-guests-time)).

The command runs the entries that are missing or whose key differs (`--force`: every selected one), and prints first
what runs and why. A competitor's key needs nothing built but the ELF files, and
sim's needs its runner, which
stays in the tool cache. So where nothing is stale and no source of sim has changed, no machine starts.
A stale entry that the command doesn't run keeps its ratio and shows why it's stale.

### The build
`tools/bench/bundle.py` keeps four built parts in the tool cache, each in a directory named by the hash of its inputs:

| Part | Inputs |
|---|---|
| sim's runner | every file below `crates`, the Cargo files, `.cargo`, the linker, the toolchain's and mold's pins, the build's command, and the ssh-runner's setup (`SOURCES`) |
| sim's numbers of `./x bench` | the inputs of the runner, the ELF files of the gate build, and the code that counts |
| the library of the bench board, for Renode | the C model, and the module with the build's flags |
| QEMU, without debug information | its version, the device, the C model, and the module with the build's flags |

The hash takes the files as they lie on the disk, whether git knows them or not. The build of sim fails where
cargo's list of the files it read names one of the repository that the hash lacks. Renode and GDB come as
pinned downloads, which the tool cache holds already.

Only where a part that the command needs is missing does an ssh-runner start. The client of the ssh-runner skill sends it
the working tree, `bundle.py` builds the missing parts there, and the client brings them back. The build stops where the
inputs have another hash there, as after an edit since the command began. Each part moves into its place once it's
complete. The command stops the session on every exit and signal. The session installs valgrind and the packages of
QEMU's build where a part needs them. A successful command deletes all but the last three used parts of each kind.

The bundle is one directory, put together here for each command: the parts, Renode and GDB, the inputs of Renode, this
machine's ELF files, `core.py`, and `jobs.json`. A job is an adapter's command, with placeholders for the bundle and the
run's directory, the files and the variables it sets, and its cores. The command fails where an input of a key has
changed by then.

### The measurement
`cloudlift run` uploads the bundle alone to a `c8a.large` and runs `core.py` in the image. The script fails where the
CPU isn't the expected model or a program lacks a library. Then it runs the jobs one after another,
all of one simulator before those of the next:

- **The run's cores:** each adapter declares the physical cores of its simulator's busy threads (`CORES`), 2 for
  Renode and 1 for the others. The machine has 2 cores with one hardware thread each.
- **The window's time** runs from the go at stop `1` to the stop `2`, with no pause before it. The peak memory of sim
  and QEMU is the process's VmHWM, read while it waits at stop `2`. Renode's isn't recorded ([Limits](#limits)).
- **The runs:** every simulator repeats each benchmark until the slower of its last two runs takes at most 5 % longer
  than the faster, with 2 runs at least and 10 at most (`RUNS` in `core.py`). A benchmark that hasn't settled after 10
  runs gets its entry too, and the command names it at the end. Each run of sim and of QEMU is a process of its own. One
  Renode process serves all of Renode's benchmarks: after a run, GDB ends, and Renode's monitor clears the machine and
  builds the next one for a new GDB. A failed run ends the process and the
  benchmark's runs, and the next benchmark starts another process.
- **The lines:** each run ends in one JSON line on the standard output, with its stops, time, peak memory (not
  Renode's), output buffer, and `r0`. The command reads the lines as they arrive, checks each run's verdict, and writes
  an entry, which holds every run, once the last one passes. sim's runs must all have equal guest cycles.

A failed run, the timeout of 90 minutes, or a machine that the provider takes back loses only what hadn't run. The
command names each combination it didn't measure with the reason, keeps its old entry, and exits 1; the next command runs
it. What a run's verdict read, and the ends of its output, are in `target/bench/reference/<simulator>/<benchmark>/`.

### The output
Per benchmark and simulator: the ratio, that simulator's time over sim's; the time, the fastest of the entry's runs; the
real-time factor, sim's guest time over that time; the peak memory, but for Renode; and the date. The command states its
precision, the difference of a time between two full runs on two machines:

| Simulator | Median benchmark | Nine in ten | At most |
|---|---|---|---|
| sim | 0.2 % | 1.4 % | 3.5 % |
| QEMU with `-icount` | 0.2 % | 0.6 % | 2.7 % |
| Renode | 1.7 % | 4.8 % | 12.7 % |

Only sim has a target: its times in two full runs are within 5 % for every benchmark.

On six ELFs of `dmabench`, QEMU with `-icount` and Renode execute 1 to 5 % more awake instructions than sim, which
favors sim ([the limits](bench-board.md#limits) have each ELF's percent). The command doesn't print it, so a report of
their numbers states the percent and its direction beside them.

`--against FILE|REF` prints sim's time per benchmark beside another reference file's, and runs nothing. To measure
another tree's sim, run the command in that tree.

## Limits
- The approximate real-time factor assumes time proportional to instructions per benchmark. Across a large change of
  the translator it misleads: in one, instructions grew 14.5 times and time 23 times. It also keeps the old guest
  cycles after a change of the timing model, until `./x bench-reference` measures sim again.
- A host whose processor reports the `avx` flag while its `xsave` state lacks the vector registers, as some
  hypervisors do, gets another synthetic CPU from valgrind; its counts differ, and the speed check fails with
  `write it anew`.
- QEMU with `-icount` and Renode keep their own notion of time; the real-time factor divides sim's guest time by
  their wall time, so it compares speed on the same work.
- `membench`'s proportions are mostly the study's estimates from source; a measurement that changes one makes a
  version 2 of its mix.
- Other customers share the cloud machine's host. Nothing checks for their load: a disturbance that slows every run
  of an entry stays in it.
- A Renode process gets faster as .NET compiles its code anew, sometimes in steps, so a benchmark measured soon after the
  start can settle too early. Seven benchmarks, each alone in a new process on two `c8a.large`, took 6.9 % longer in the
  median than in a warm process, and at most 46 %: `irqbench-systick-wfi` took 1.07, 0.93, 0.93, and then 0.65 s. In a
  full run this touches the first benchmarks, `coremark` before all.
- The table has no memory for Renode, which takes about 360 MB whichever benchmark runs: about 350 MB for itself and its
  machine-independent parts, and 10 to 18 MB, about 14 in the median, that a benchmark adds. Measured on a `c8a.large`,
  ten benchmarks in two orders, each time as the peak over what was resident after the last machine's `Clear` and a
  forced, compacting collection (`System.GC.Collect(2, Aggressive, True, True)` in the monitor). A figure per benchmark
  would mislead: in the shared process it mixes in uncollected garbage, 385 to 750 MB in a full run, and about 3 MB that
  Renode keeps of each GDB server it ever started, which neither `machine StopGdbServer` nor a collection frees.
- No key holds the libraries that the image installs by apt, or the ssh-runner's C compiler and build packages, and no
  hash of a part does: a newer compiler on the ssh-runner rebuilds nothing.
- The reference measures one type of machine: its numbers hold for the machine of their key.

## Decisions
The human decided each of these but the ones marked as the lead's.
- No benchmark takes input from the host: it comes from the bench peripherals and the wires inside the machine. Why: a
  run is then deterministic.
- `./x bench` counts instructions under callgrind; wall time is `./x bench-reference`'s alone. Why: the same numbers
  under any load, so the gate and every machine can check them.
- `./x bench` counts the generated code and Rust, without a cycle estimate. Why: the estimate's failed store
  forwarding count was 0 on every benchmark, so it was a constant times the generated code, blind to Rust, and 18.1
  points off the wall time in the mean.
- The speed check fails only a stale file and reports rises. Why: the committed numbers are the record, and the human
  approves their rises with the merge.
- No verdict uses the approximate real-time factor. Why: it's an estimate between measurements.
- The measurement runs on a cloud machine alone, never on a laptop. Why: one way to measure, without a quiet machine.
- A command builds only what's missing, and reuses the rest. Why: a full run took 26 minutes, 13 of them the build, and
  QEMU changes rarely.
- The build is always on an ssh-runner, and the machine is a `c8a.large`. Why: the cloud machine only measures, and no
  run needs more than 2 cores. c8a.large has the steadiest times of the three types measured, and takes 38 % less time
  than either other. The table has the difference of sim's faster of two runs across two machines per type, with 16 runs
  on each, over 14 benchmarks, the least steady ones among them:

  | Type | Median benchmark | At most | `coremark` |
  |---|---|---|---|
  | `c8a.large` | 1.4 % | 8.1 % (`embench-nsichneu`) | 1.0 % |
  | `c7a.large` | 1.8 % | 22.2 % | 8.2 % |
  | `c7i.xlarge` (Intel) | 2.4 % | 8.6 % | 6.6 % |

  Like `c7a.large`, it has two full cores, each with one hardware thread.
- Every simulator repeats a benchmark until two runs in a row are within 5 %, and the fastest run counts. Why: one rule
  for all; it repeats where a disturbance slowed a run, as one QEMU run that took 57 % longer than another, or where
  .NET still compiles, and costs little elsewhere. Of 73 benchmarks, two full runs would have
  repeated at most 3 for sim, 2 for QEMU, and 9 for Renode. Accepted: a benchmark with a rare fast time
  varies more than with a median. Between two `c7a.large`, one build's fastest of five runs differed by up to 42 %, its
  median by 2.9 %.
- One Renode process serves all of its benchmarks. Why: .NET compiles its code anew as it runs. Between two `c7a.large`,
  the faster of two runs differed by up to 9 % in one process, and by up to 59 % with a process per benchmark. sim and
  QEMU start in under 0.2 s and get a process per run.
- A competitor's key holds its inputs, never a built binary or the builder's libraries. Why: each command builds on
  another ssh-runner, and the command finds what's stale before one starts.
- `cloudlift` and the client of the ssh-runner skill are host programs, as `ch` is for `./x hw`. Without either, the
  command fails in one line.
- Cores by busy threads. Why: on one core's two threads, Renode took 41 to 58 % longer; sim and QEMU on one CPU instead
  of two took 0.5 % and 0.1 % longer, within their spread.
- Address randomization stays on. Why: with it off (`setarch -R`), single benchmarks differed by up to 37 %, and that
  needs a privileged container.
- No pause before the window. Why: its cause, sim's stale branch targets slowing the host's branch predictor, ended
  when an unchained exit's patch site became a no-op instruction; 0 slow runs in 50.
- QEMU runs without a debugger. Why: a GDB breakpoint makes QEMU run every instruction of its page one at a time,
  which stretched windows 3.7 to 22 times. Renode's handler sits alone on its page for the same reason.
- The competitor build's sizes. Why: the shortest window on QEMU lasts about 0.54 s, so an empty window's round trip
  stays under 1 % of a window (0.7 % at worst when measured).
- An ELF's hash covers its loaded segments only. Why: the debug strings name the worktree.
- The stored benchmark cycles are the cost oracle (the lead). Why: the simulator has no interpreter left
  to agree with them.
- The CPU-only machine stays, for unit tests only: the chip of the core's and the loader's unit tests and the bench
  machine's memories; no benchmark, runner, speed table, or benchmark test names it. Why: on the bench machine, whose
  models end runs and deliver signals, a unit test of exception entry or of the loader would depend on the bench
  models' state.
- The list is `bench/numbers.toml`'s `[elfs]`, read by a reader of its own. Why: it's `common.BENCHMARKS` in order,
  held current by the speed check in the same gate run; a list file of the build would change a tool, and a Rust list
  would be a second list to check against the first. The workspace has no crate for the file's format, and the
  format is the project's own.
- One rule picks a benchmark's expected file, its build list, in Python by membership and in Rust by the list's word,
  with a tool test that keeps the two one rule; Embench has expected lines of its own. Why: every benchmark but
  CoreMark has exact lines, so a benchmark with no lines fails in both.
- One test per check, each over the whole list, on one pool. Why: no new dependency; a test per entry needs
  `libtest-mimic`, and `cargo test` can't filter by benchmark either way.
- The gate's platform layer is `targets/sim/`. Why: it holds the bench machine's memories, and no benchmark runs on
  the CPU-only machine.
- A tick of `irqbench`'s SysTick kernels holds the same work on every simulator, the instructions that sim executes
  in one. Not every simulator's tick in its own units: sim's wall time on the poll kernel would then be of about 0.6
  times the competitors' work. Why: a window is the same work on every simulator, as for every other benchmark.
- The competitors are QEMU with `-icount` and Renode. QEMU without `-icount` and Unicorn aren't compared.
- `sigbench` and `dmabench` run in `./x bench` and in the benchmark tests on sim, and in `./x bench-reference` on sim,
  QEMU with `-icount`, and Renode. Why: their bench peripherals take their instants from the guest's time ([the bench
  board](bench-board.md#decisions)).
- `dmabench`'s mix counts bytes, each share within 0.6 points. Why: a vote of the study is a share of a program's DMA
  bytes, and half a point would take about 6 s of guest time.
- `dmabench`'s kernels take the forms of firmware's waits, a kernel per form that holds a quarter of one program's
  vote. Why: below it, a form can't move the benchmark by 2 %.
- `membench`'s kernels come from the study's patterns, written fresh from a brief that names only those. Why: kernels
  written from the access path's design would measure the design, not firmware.
- One ELF per kernel and one mix per part. Why: a kernel gives its own cost; the mix keeps what only code run together
  shows, one site reaching several targets and many sites live at once.
- Two data parts, `system` and `arrays`. Why: system code makes scattered, pointer-chasing, and byte-granular
  accesses, array code long streams of words and flash constants; one benchmark would average them.
- `membench-code` is `system` linked to RAM, with no write into code. Why: the same kernels in flash and in RAM give
  the cost of the code's region alone, and the study found code written at run time in one project only; the test
  firmware of code in RAM covers it.
- Copies and fills are loops of the kernel's own. Why: the C library otherwise decides a program's copies.
- `registers`' mix counts events, and `poll-long` stays out of it. Why: a wait is one event whatever its length, so
  any share of long waits would fill the mix with one spinning read.
- A run on the competitors checks the test firmware of code in RAM once, its expected file the record. Why: like a
  benchmark, it doesn't change, and a tool option would serve one check.
- `irqbench`'s target has no number in advance: sim faster than each competitor, then a profiling run. Why: the speed
  comes from the measurement, not from a guess.
- `irqbench`'s unprivileged kernel enters the thread and leaves it by `SVC` inside each call. Why: the triggers and the
  end stay on the main stack, privileged, as in every other ELF.
