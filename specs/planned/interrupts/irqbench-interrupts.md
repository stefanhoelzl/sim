# Feature 0: irqbench, the interrupt kernels on the competitors

Status: drafted (2026-12-23); its design read's twelve findings and the human's two answers folded in
([Changes after the design read](#changes-after-the-design-read), [Decisions](#decisions)). Milestone:
[interrupts](README.md). Its model is the exceptions milestone's feature 0, the SVC kernels
([irqbench.md](../exceptions/irqbench.md)), whose files, lists, and runs it extends.

Oracle tests: none of sim: the output that QEMU, QEMU `-icount`, and Renode agree on is the verdict, as for the SVC
kernels' lines of `bench/firmware/irqbench/expected.txt`, and each kernel's own verify is its check of that output.

## Goal
The milestone's benchmarks: four patterns of open firmware that take PendSV and SysTick's exception, each a kernel
with an ELF of its own, built and checked on the competitors, so that features 3 and 5 measure sim on them. Done when:
- the four ELFs build in both of `tools/bench/build.py`'s builds for every target, and pass `common.verdict` against
  their lines on QEMU, QEMU `-icount`, and Renode in the competitor build;
- their lines are in `bench/firmware/irqbench/expected.txt`;
- the loaded segments of every existing ELF are unchanged (`common.elf_hash`) on every target, so
  `bench/numbers.toml` and `bench/reference/reference.json` stay current;
- `./x test-tools tools/bench` and `./x gate` pass. Nothing of sim changes, and `./x bench` runs what it runs today.

## Public API
None.

## The kernels
Each is a pattern of open firmware. The author confirms each in its project's source and cites the file and line in
the report; the sources below are the draft's expectation, and a pattern that a project doesn't have changes its
kernel.

| Kernel | Pattern | Expected source |
|---|---|---|
| `irqbench-pendsv-switch` | two threads on process stacks of their own; a thread yields by a write of ICSR.PENDSVSET; PendSV, at the lowest priority, saves r4 to r11 and the PSP of the thread that ran, picks the other thread, restores its registers and its PSP, and returns | FreeRTOS's Armv8-M `PendSV_Handler` and `vPortYield`; Zephyr's `z_arm_pendsv` |
| `irqbench-systick-poll` | SysTick at 1 kHz; its handler adds 1 to a tick word in RAM; a delay reads the word and polls it until the wait has passed | STM32CubeU5's `SysTick_Handler`, `HAL_IncTick`, and `HAL_Delay`, with CMSIS's `SysTick_Config` |
| `irqbench-systick-wfi` | SysTick at 100 kHz; the idle loop masks interrupts by PRIMASK, tests whether work is due, sleeps by `WFI` where none is, and unmasks, where the tick's exception is taken | Zephyr's `arch_cpu_idle`; FreeRTOS's `vPortSuppressTicksAndSleep` |
| `irqbench-systick-preempt` | SysTick at 100 kHz and at a higher priority than PendSV; PendSV's handler does deferred work, and each tick preempts it, an entry from Handler mode and a return to it | Zephyr's priorities of PendSV and of the system timer's interrupt |

Rules of every kernel:
- **A call is whole.** `<kernel>_call()` starts and ends in privileged Thread mode on the main stack, with PRIMASK 0,
  SysTick off, and no exception pending, as the unprivileged SVC kernel enters and leaves its thread inside each call
  ([irqbench.md](../exceptions/irqbench.md#the-kernels)). So the triggers and `bench_exit` run as in every other ELF,
  and both trigger handlers find their frame on the main stack.
- **A call takes an exact count of ticks.** The handler of the call's last tick stops SysTick, SYST_CSR 0, and then
  clears its pending state, ICSR.PENDSTCLR. Why: plain QEMU's SysTick follows host time, so a tick lands anywhere,
  also a second time inside a handler where the host held the virtual CPU. With the stop in the handler, a call takes
  the same count of SysTick exceptions on every platform.
- **SysTick's start** is `SysTick_Config`'s: SYST_RVR, a write of SYST_CVR, whose count is UNKNOWN at reset, then
  SYST_CSR with ENABLE, TICKINT, and CLKSOURCE 1, the processor clock.
- **What a kernel prints:** its `checksum:` line, of values that the counts fix: the threads' values after their
  switches, the ticks counted, the nested entries counted. Never SYST_CVR, never how many polls, sleeps, or steps of
  deferred work a tick took, and no value that depends on the platform: a priority read back, EXC_RETURN, the xPSR.
  A call's result doesn't depend on the calls before it, so the gate's build prints the competitor build's lines.
- **What verify computes:** the same values without the exception path, and that the call was whole. The switch
  kernel: each thread's value by a direct loop, and the count of switches. The SysTick kernels: the ticks, and for the
  preempt kernel the nested entries, equal to the call's count. Then CONTROL's SPSEL and nPRIV 0, PRIMASK 0, and
  ICSR's PENDSVSET and PENDSTSET 0; a SysTick kernel also SYST_CSR.ENABLE 0. Why: the three simulators run
  one handler, so a handler that loses a register prints one wrong line three times; the self-check is what tells it
  from a right one. A tick lost or counted twice is beyond it in the poll and the wfi kernel, whose tick word is their
  only count: the line stays right, and only the call's length changes. Feature 5 takes the count of SysTick's
  exceptions from the board's cases, not from these kernels.
- **Only the registers the milestone builds, each kernel those of the feature that runs it**
  ([The parts built](README.md#the-parts-built)): the switch kernel, which feature 3 runs, ICSR and SHPR3 alone; the
  SysTick kernels, feature 5's, also SYST_CSR, SYST_RVR, and SYST_CVR; beside CONTROL, the masks, and the stack
  pointers. A pattern that needs another register goes to the lead.
- **No mix.** Each kernel is a benchmark of its own, and the mix `irqbench` stays version 1, the three SVC kernels.
  Why: the mix runs on sim and is in `bench/numbers.toml`; a kernel that sim can't run yet would take it out of
  `./x bench` until feature 5.

Rules of one kernel:
- **The switch kernel's call** enters its first thread and leaves it in Thread mode, without an SVC: it keeps main's
  r4 to r11 on the main stack, sets the PSP to the thread's stack and CONTROL.SPSEL, runs the thread's switches there,
  and clears SPSEL. Both threads are privileged, since an unprivileged write of ICSR is a bus fault. Each call builds
  the second thread's frame anew. Each thread keeps a running value in r4 to r11 across its yields, so a register that
  a switch loses or swaps changes the checksum. A yield ends with DSB and ISB, as `vPortYield`'s, so PendSV is taken
  before the next instruction on every platform. The handler returns with the EXC_RETURN of its entry and holds no
  constant one: QEMU's AN505 runs Secure, Renode's L552 without the Security Extension.
- **The poll kernel's call is one delay.** It reads the tick word, then starts SysTick, then polls; the handler stops
  SysTick at the tick that ends the wait. `HAL_Delay` runs on a SysTick that never stops and reads the word after it;
  here a tick that landed before the read would be lost to the delay, and the stopped SysTick would give no other.
- **The idle loop can't miss its wake-up.** The wfi kernel tests its count and sleeps with PRIMASK set, so the last
  tick can't land between the test and the `WFI`: a pending exception that PRIMASK alone masks ends the sleep
  [DDI0553 rB.z §B2.1.2 p.64], and the handler runs at the unmask. It leaves the loop with PRIMASK 0.
- **The preempt kernel's ticks are all nested.** PendSV's handler starts SysTick and works until the last tick has
  stopped it. The tick's handler counts an entry as nested by bit 3 of its EXC_RETURN, the mode it returns to, alone.

## The time base
SysTick's period on sim is 160 000 cycles for 1 kHz and 1 600 for 100 kHz, at the core's 160 MHz
(`bench/firmware/targets/sim/memory.ld`, `common.CLOCK_HZ`). `build.py` passes each target's reload values to the
kernels as defines.

| Platform | SysTick's clock | Instructions per count | Read in |
|---|---|---|---|
| QEMU `-icount` | the AN505's processor clock, 20 MHz, with CLKSOURCE 1 | 50: an instruction is 1 ns at shift 0 | QEMU 11.1.2 `hw/arm/mps2-tz.c:1325`, `hw/timer/armv7m_systick.c:39-42`; `tools/bench/sims/qemu_icount.py` |
| Renode | 1 MHz | 100, if an instruction is 10 ns of its virtual time: an estimate | `systickFrequency`, `stm32l552.repl` |
| plain QEMU | the same clock in host time; a period under 10 µs is stretched to about 10 µs | none: host time | QEMU 11.1.2 `hw/core/ptimer.c:131-144` |

- **A tick holds the same work on every simulator** (the human, 2026-12-23): each competitor's tick holds the
  instructions that sim executes in one. sim counts a tick in cycles, a competitor in instructions, and sim's cost
  table charges a load 2 cycles and a taken branch 3 (`crates/sim-model-cortex-m/src/costs.rs`): a poll loop of a
  load, a subtraction, a compare, and a taken branch is 7 cycles for 4 instructions, so 160 000 cycles are about
  91 000 instructions, not 160 000. The poll and the preempt kernel fill their ticks with instructions, so each has
  reloads of its own per platform. The wfi kernel sleeps through its ticks and the switch kernel takes none: a
  period's length changes none of their work.
- **The reloads are estimates until feature 5.** The author takes each kernel's instructions per tick on sim from the
  cost table and the kernel's disassembly, a tick's cycles less its entry, its handler, and its return, over the
  loop's cycles per pass, and reports the sum. Feature 5 measures sim's instructions per tick and corrects the
  reloads; the lines don't change with them.
- **The author measures** the guest instructions per tick on QEMU `-icount` and on Renode, between two ticks and over
  a whole window, since each call starts SysTick anew, and reports them with the reloads chosen.
- **Plain QEMU** takes the ticks at host time, whatever it executes between them: at 1 kHz a tick is its reload's
  counts of 50 ns each, and at 100 kHz about 10 µs. Its window's wall time is the ticks' host time, not its speed. So
  it runs the three SysTick kernels for their lines alone (the human, 2026-12-23).
- **Unicorn's target** builds with sim's values; no ELF of `irqbench` runs there.

## The vectors
- `common/startup.c`'s table points PendSV and SysTick at `Exception_Handler`, a failure. The two entries become weak
  aliases of it, `PendSV_Handler` and `SysTick_Handler`, as `SVC_Handler` is
  ([irqbench.md](../exceptions/irqbench.md#the-vectors-and-the-triggers)): an ELF that defines neither keeps its
  bytes.
- The triggers stay BKPT's, at HardFault on QEMU and at DebugMonitor on Renode. No handler of a kernel is active or
  pending at a trigger, since a call is whole.

## The lists, the scales, and the runs
- `build.py` gets two lists beside `IRQBENCH`: `IRQBENCH_PENDSV`, the switch kernel, and `IRQBENCH_SYSTICK`, the
  three others. Why two: each enters the benchmarks whole, with feature 3 and with feature 5, and the rule for plain
  QEMU names the second. A kernel's entry holds its prefix in `irqbench.h`, its calls per unit in the gate's build,
  and its scale in the competitor build; each is built with `membench/main_kernel.c`, for every target.
- **The sizes.** The gate's build: about 4 M of sim's cycles a window, 25 ticks at 1 kHz, 2 500 at 100 kHz, and for
  the switch kernel about 4 M instructions on QEMU `-icount`. The competitor build, per kernel: the window on QEMU at
  least about 0.5 s ([benchmarks](../../architecture/benchmarks.md#decisions)) and on Renode a few seconds. The report
  gives each.
- `common.expected_file` takes the two lists' names to `irqbench`'s file, and `common.verdict` checks them as it
  checks `IRQBENCH`'s.
- Both lists stay out of `common.BENCHMARKS`: an access to the System Control Space is a bus fault on sim today.
  Features 3 and 5 take them in, and with them change what fixes the benchmarks' list: the tool tests of its order
  and of the lists' table (`tools/bench/test_membench.py:107`, `:263-265`; `tools/bench/test_expected.py:16-18`),
  this feature's own test that the lists hold no benchmark, and `reference.simulators_of`, which leaves Unicorn out of
  `IRQBENCH` alone (`tools/bench/reference.py:61`). Feature 0 changes no test of another author.
- The runs go through each adapter's `core.run_adapter` on QEMU, QEMU `-icount`, and Renode, as the SVC kernels' did
  ([irqbench-report.md](../exceptions/irqbench-report.md#how-the-numbers-were-taken)), with the commands in the report.

## The files that change
`bench/firmware/irqbench/`: the four kernels' sources, `irqbench.h` (its text names SVC alone, and its macro declares
an SVC handler per kernel), and `expected.txt` with its header. `bench/firmware/common/startup.c` with its comment.
`bench/firmware/membench/main_kernel.c`'s comment on `irqbench`'s scale. `tools/bench/build.py` and
`tools/bench/common.py` with their docstrings, and `tools/bench/test_membench.py`. And
[benchmarks.md](../../architecture/benchmarks.md#the-benchmark-firmware), which says that every exception vector but
SVCall points at the failure.

## Tests that decide "done"
- The four ELFs on QEMU, QEMU `-icount`, and Renode in the competitor build: `common.verdict` against their lines,
  the same on all three, with r0 1, each kernel's verify.
- Each SysTick kernel ten times on plain QEMU, whose ticks land at other instants in each run: the same lines.
- Tool tests in `tools/bench/test_membench.py`, in a class of their own: each list is derived by name and holds no
  benchmark; its names carry `irqbench`'s word and read `irqbench`'s file; a run with one wrong line fails its verdict.
- Each kernel's disassembly in the report: its handlers at the vectors of PendSV and SysTick, the registers of the
  System Control Space that it accesses, the barriers after a yield, and for the preempt kernel the nested entry.
- `common.elf_hash` of each existing ELF in both builds on every target, before and after: unchanged.

## Risks
- Nothing has run on Renode a `WFI` under PRIMASK, an entry from Handler mode, ICSR.PENDSTCLR in SysTick's handler,
  or a SysTick period of a few counts; QEMU raises its interrupt line whatever PRIMASK holds
  (QEMU 11.1.2 `hw/intc/armv7m_nvic.c:505-513`), so its `WFI` ends. A disagreement between the two goes to the lead,
  not into the firmware.
- QEMU's AN505 runs the firmware Secure, so its SysTick and PendSV are the Secure ones, at the same addresses.
- Renode's time per instruction is an estimate until the author measures it.
- The patterns' sources are the draft's expectation; one that a project doesn't have changes its kernel.

## Mechanisms added, each with what it replaces
- `build.IRQBENCH_PENDSV`, `build.IRQBENCH_SYSTICK`, and the kernels' sources: none replaced.
- Each target's reloads in `build.py`: none replaced.
- The weak aliases `PendSV_Handler` and `SysTick_Handler` in `common/startup.c`: replace the table's direct
  `Exception_Handler` at the two vectors, with the same bytes for every ELF that defines neither.

## What it deletes
Nothing.

## Changes after the design read
The design read's twelve findings (2026-12-23), none large, folded in: the poll kernel's one delay per call, which
could hang on plain QEMU; what each verify computes; the preempt kernel's handler that stays to its last tick, and
the bit that tells a nested entry; how the switch kernel's call enters and leaves its threads, with the barriers;
sim's cycles against the competitors' instructions per tick; plain QEMU's stretched tick at 100 kHz; two lists, and
what features 3 and 5 change; PRIMASK 0 in a whole call; SysTick's start; the files that change; a scale per kernel;
QEMU's clock and its `WFI`, read in its source.

## Decisions
The human's, 2026-12-23:
- **A tick holds the same work on every simulator:** each competitor's tick holds the instructions that sim executes
  in one, estimated from the cost table and corrected by feature 5's measurement. Not every simulator's tick in its
  own units, as `sigbench`'s events are ([the time base](../../architecture/sigbench.md#the-time-base)): sim's wall
  time on the poll kernel would then be of about 0.6 times the competitors' work. Why: a window is the same work on
  every simulator, as for every other benchmark
  ([the stop protocol](../../architecture/benchmarks.md#the-stop-protocol)).
- **Plain QEMU runs the three SysTick kernels for their lines alone.** Feature 5 compares sim's wall time on them
  with QEMU `-icount`'s and Renode's, and leaves plain QEMU out of them in `reference.simulators_of`; the switch
  kernel, which takes no tick, is compared on all three. Not its wall time beside the others, and not no run at all.
  Why: its ticks are host time, as for `sigbench`'s kernels.
