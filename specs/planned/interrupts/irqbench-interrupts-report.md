# Report: irqbench, the interrupt kernels on the competitors

Status: feature 0 of [interrupts](README.md), design note [irqbench-interrupts.md](irqbench-interrupts.md). It records
where each kernel's pattern is in its project, each kernel's disassembly, the reloads and the instructions per tick,
the calls and the scales, the runs on QEMU, QEMU `-icount`, and Renode, the check of the existing ELFs' bytes, and the
gate.

## Summary
- **Every pattern is in its project** ([the patterns](#the-patterns)).
- **The three competitors agree.** Each of the four ELFs prints one line, the same on QEMU, QEMU `-icount`, and
  Renode, with `r0` 1, its own verify. Each SysTick kernel printed it in ten runs of ten on plain QEMU.
- **A tick holds the same work:** 91 400 instructions for the poll kernel on both QEMU `-icount` and Renode, against
  about 91 415 estimated for sim; 1 150 and 1 100 for the preempt kernel, against about 1 143.
- **Renode's SysTick has a period of its reload**, one count less than the architecture's reload plus 1, so its reloads
  in `build.py` are the tick's counts, not the counts less 1 ([the reloads](#the-reloads)).
- **The existing ELFs keep their bytes:** `common.elf_hash` of each of the 359 ELFs of the five builds is the same
  before and after.

## How the numbers were taken
All commands from the repository root. `S` is the scratch directory `target/scratch/irqbench-interrupts`; the small
scripts that drove the adapters were in `S` and aren't committed, as in
[the SVC kernels' report](../exceptions/irqbench-report.md#how-the-numbers-were-taken).

```sh
# the builds: the gate's, then the competitor build per platform layer
uv run --no-project python -I tools/bench/build.py
for t in sim qemu-an505 renode-l552 unicorn; do uv run --no-project python -I tools/bench/build.py --bench $t; done
# the runs: the competitor build once per simulator, then the SysTick kernels ten times on plain QEMU
uv run --no-project python -I $S/run.py - $S/runs qemu,qemu-icount,renode 1
uv run --no-project python -I $S/run.py - $S/runs10 qemu 10 systick-poll,systick-wfi,systick-preempt
# the instructions per tick and per window
gcc -O2 -shared -fPIC -I ~/.cache/sim-dev/native/qemu-11.1.2/include $(pkg-config --cflags glib-2.0) \
    -o $S/libmarks.so $S/marks.c $(pkg-config --libs glib-2.0)
uv run --no-project python -I $S/ticks.py -
# the ELF hashes, before the change (at 80d45ac4e) and after it
uv run --no-project python -I $S/hashes.py $S/after.txt
```

- **The runs:** `run.py` calls `core.run_adapter(adapter, benchmark, out, index, cpus=..., elf_dir=build.elf_dir(
  adapter.TARGET))` with the adapters `sims.qemu`, `sims.qemu_icount`, and `sims.renode`, a timeout of 120 s per run.
  `core.measure` calls `common.verdict`: the stops 1, 2, 0, `r0` 1, and exactly the lines of `expected.txt`.
- **The instructions:** on QEMU `-icount` a TCG plugin (`marks.c`) counts every instruction executed and writes the
  count at each execution of `BKPT #1`, of `BKPT #2`, and of a handler's first instruction. On Renode a hook at the same
  addresses writes the CPU's `ExecutedInstructions`. A window is the count from `BKPT #1` to `BKPT #2`, the trigger
  handler's instructions after `BKPT #1` included.
- **The ELF hashes:** `common.elf_hash` of every ELF of `build.elf_dir()` and of `build.elf_dir(<target>)` for the four
  targets, compared name by name.

## The patterns
The sources are those of `corpus/suites.toml` in the tool cache: FreeRTOS-Kernel V11.3.3, Zephyr 4.4.2, STM32CubeU5
1.9.0, and CMSIS_6. FreeRTOS's files are in `portable/GCC/ARM_CM33_NTZ/non_secure/`, the variant without the MPU;
STM32CubeU5's HAL is `Drivers/STM32U5xx_HAL_Driver/Src/`.

| Kernel | Pattern | Source |
|---|---|---|
| `irqbench-pendsv-switch` | a yield writes PENDSVSET, then DSB and ISB | FreeRTOS `port.c:1040-1049` (`vPortYield`); Zephyr pends it in `arch/arm/include/cortex_m/kernel_arch_func.h:94` (`arch_swap`) |
| | PendSV at the lowest priority | FreeRTOS `port.c:2271`; Zephyr `arch/arm/include/cortex_m/exception.h:149` |
| | the handler saves r4 to r11 and the PSP, picks the next thread, restores its registers and its PSP, and returns | FreeRTOS `portasm.c:418-503`: `:424` (the PSP), `:434` (the registers on the thread's stack), `:460` (the stack pointer in the control block), `:469` (the choice), `:482-493`, `:502-503`; Zephyr `arch/arm/core/cortex_m/swap_helper.S:48`, `:81-95`, `:147-149`, `:339-344`, `:369` (`z_arm_pendsv`) |
| `irqbench-systick-poll` | the handler adds the tick's length to the tick word | STM32CubeU5 `Projects/B-U585I-IOT02A/Templates/TrustZoneDisabled/Src/stm32u5xx_it.c:135-138` (`SysTick_Handler`), `stm32u5xx_hal.c:330-333` (`HAL_IncTick`) |
| | the delay reads the word, adds one tick to the wait, and polls | `stm32u5xx_hal.c:408-422` (`HAL_Delay`) |
| | SysTick's start: the reload, the current value, the control register | CMSIS_6 `CMSIS/Core/Include/core_cm33.h:3147-3161` (`SysTick_Config`), also STM32CubeU5's copy, `Drivers/CMSIS/Core/Include/core_cm33.h:3140-3154` |
| `irqbench-systick-wfi` | PRIMASK set, DSB, `WFI`, PRIMASK cleared, ISB | Zephyr `arch/arm/core/cortex_m/cpu_idle.c:81`, `:99` with `:52-57`, `:104-105` (`arch_cpu_idle`) |
| | the test whether work is due, between the mask and the `WFI` | FreeRTOS `port.c:641-652` (the mask, `eTaskConfirmSleepModeStatus`), `:712-724` (the sleep, the unmask with DSB and ISB) |
| `irqbench-systick-preempt` | PendSV at the lowest priority, the system timer's interrupt above it | Zephyr `include/zephyr/arch/arm/cortex_m/exception.h:53`, `:59`, `arch/arm/include/cortex_m/exception.h:149`, `drivers/timer/cortex_m_systick.c:660` |

- `z_arm_pendsv` is Zephyr's handler where `CONFIG_USE_SWITCH` is off, its default on Cortex-M
  (`arch/arm/core/cortex_m/CMakeLists.txt:36-37`, `kernel/Kconfig.smp:14-23`).
- The preempt kernel's priorities are Zephyr's on the STM32U585: PendSV 0xFF, and SysTick `_IRQ_PRIO_OFFSET`, which is
  1, in the top 4 bits, 0x10.
- What the kernels leave out of the patterns: FreeRTOS's PSPLIM, PAC, and BASEPRI, Zephyr's BASEPRI and its clear of
  PENDSVSET, FreeRTOS's reprogramming of SysTick around the sleep, and `SysTick_Config`'s write of the priority.

## The kernels
`arm-none-eabi-objdump -d` of the gate's build. PendSV's vector is the word at 0x0800_0038, SysTick's the one at
0x0800_003C. In each ELF they hold these handlers with the Thumb bit; `Exception_Handler` is the failure:

| ELF | PendSV | SysTick | Registers of the System Control Space |
|---|---|---|---|
| `irqbench-pendsv-switch` | `PendSV_Handler` | `Exception_Handler` | ICSR (0xE000_ED04), SHPR3 (0xE000_ED20) |
| `irqbench-systick-poll` | `Exception_Handler` | `SysTick_Handler` | SYST_CSR, SYST_RVR, SYST_CVR (0xE000_E010, `E014`, `E018`), ICSR |
| `irqbench-systick-wfi` | `Exception_Handler` | `SysTick_Handler` | the same four |
| `irqbench-systick-preempt` | `PendSV_Handler` | `SysTick_Handler` | the same four, and SHPR3 |

**`irqbench-pendsv-switch`**, a thread's step with its yield, and the handler:

```text
irqbench_pendsv_switch_thread:
  movw    r1, #0xed04
  movt    r1, #0xe000            ICSR
  mov.w   r2, #0x10000000        PENDSVSET
loop:
  add.w   r4, r4, fp, ror #7
  eor.w   r5, r5, r4
  ...                            six more on r6 to r11
  str     r2, [r1, #0]           the yield
  dsb     sy
  isb     sy
  subs    r0, #1
  bne.n   loop
  bx      lr
PendSV_Handler:
  mrs     r0, PSP
  stmdb   r0!, {r4, r5, r6, r7, r8, r9, sl, fp}
  movw    r1, #:lower16:irqbench_current
  movt    r1, #:upper16:irqbench_current
  ldr     r2, [r1, #0]
  str     r0, [r2, #0]           the stack pointer of the thread that ran
  ldr     r2, [r2, #4]           the other thread
  str     r2, [r1, #0]
  movw    r1, #:lower16:irqbench_switches
  movt    r1, #:upper16:irqbench_switches
  ldr     r3, [r1, #0]
  adds    r3, #1
  str     r3, [r1, #0]
  ldr     r0, [r2, #0]
  ldmia.w r0!, {r4, r5, r6, r7, r8, r9, sl, fp}
  msr     PSP, r0
  bx      lr                     the EXC_RETURN of the entry
```

**`irqbench-systick-poll`**, the start and the poll of `irqbench_systick_poll_call`, and the handler, which
`irqbench-systick-wfi` has too:

```text
  str.w   lr, [r3, #20]          r3 0xe000e000: SYST_RVR
  str.w   ip, [r3, #24]          SYST_CVR, 0
  str     r0, [r3, #16]          SYST_CSR, 7
poll:
  ldr     r3, [r2, #0]           the tick word
  subs    r3, r3, r1
  cmp     r3, #4
  bls.n   poll
SysTick_Handler:
  ldr     r2, [pc, #28]
  ldr     r3, [r2, #0]
  adds    r3, #1
  str     r3, [r2, #0]
  ldr     r2, [r2, #4]           the call's last tick
  cmp     r2, r3
  bne.n   end
  mov.w   r3, #0xe000e000
  movs    r1, #0
  mov.w   r2, #0x2000000         PENDSTCLR
  str     r1, [r3, #16]          SYST_CSR, 0
  str.w   r2, [r3, #3332]        ICSR
end:
  bx      lr
```

**`irqbench-systick-wfi`**, the idle loop:

```text
sleep:
  dsb     sy
  wfi
  cpsie   i
  isb     sy
  cpsid   i                      the loop's entry
  ldr     r3, [r2, #0]           the tick word
  subs    r3, r3, r1
  cmp     r3, #99
  bls.n   sleep
  cpsie   i
  isb     sy
```

**`irqbench-systick-preempt`**, the pend, PendSV's handler with its deferred work, and the tick's handler, which tests
bit 3 of its EXC_RETURN:

```text
irqbench_systick_preempt_call:
  ...
  str.w   r1, [r2, #3332]        ICSR, PENDSVSET
  dsb     sy
  isb     sy
PendSV_Handler:
  ...
  str     r4, [r3, #20]          SYST_RVR
  str     r1, [r3, #24]          SYST_CVR
  str     r2, [r3, #16]          SYST_CSR
  ...
work:
  eor.w   r3, r1, r0
  mul.w   r3, r4, r3
  ldr.w   r2, [ip]               the tick word
  adds    r1, #1
  sub.w   r2, r2, lr
  cmp     r2, #99
  eor.w   r0, r3, r3, lsr #15
  bls.n   work
SysTick_Handler:
  mov     r0, lr
  b.w     irqbench_systick_preempt_tick
irqbench_systick_preempt_tick:
  ldr     r2, [pc, #40]
  lsls    r1, r0, #28            EXC_RETURN bit 3 into N
  ldr     r3, [r2, #0]
  add.w   r3, r3, #1
  str     r3, [r2, #0]
  bmi.n   thread                 a return to Thread mode: not nested
  ldr     r1, [r2, #4]
  adds    r1, #1
  str     r1, [r2, #4]           the nested entries
thread:
  ldr     r2, [r2, #8]           the call's last tick; its stop as the poll kernel's
  ...
```

**Each verify can fail.** Copies of the firmware with one line broken, run on QEMU `-icount`: `r0` is 0 with a PendSV
handler that restores a wrong r7, with one that counts a switch twice, with a tick handler that never stops SysTick, and
with an idle loop that ends with PRIMASK set. A call that never clears SPSEL, and a SysTick at PendSV's priority, don't
reach their end. Two breaks pass. A tick handler of the poll kernel that adds 2 to its count at one tick does, and one
that loses a tick would: in the poll and the wfi kernel the tick word is the only count of the ticks, so the line stays
right, and only the call's length changes. Feature 5 takes the count of SysTick's exceptions from the board's cases, not
from these kernels. And a preempt kernel that tests bit 2 of EXC_RETURN in place of bit 3 does: every entry of that
kernel is nested and on the main stack, so both bits are 0.

## The reloads
sim's instructions per tick, from the cost table (`crates/sim-model-cortex-m/src/costs.rs`: a load or a store 2 cycles,
a taken branch 3, an exception's entry 12 and its return 10, everything else here 1) and the disassembly of the gate's
build. The handler's path is that of a tick that isn't the call's last, its `bx lr` a taken branch before the return:

| Kernel | Entry, handler, return | The loop, a pass | Passes in a tick | Instructions in a tick |
|---|---|---|---:|---:|
| poll | 12 + 16 + 10 = 38 cycles, 8 instructions | 7 cycles, 4 instructions | (160 000 - 38) / 7 = 22 851.7 | 91 415 |
| preempt | 12 + 27 + 10 = 49 cycles, 15 instructions | 11 cycles, 8 instructions | (1 600 - 49) / 11 = 141.0 | 1 143 |

The counts are those instructions at 50 per count on QEMU `-icount` and 100 on Renode, rounded: 1 828.3 and 914.2 for
the poll kernel, 22.9 and 11.4 for the preempt kernel. The wfi kernel's tick is 1 600 instructions of guest time, 32 and
16 counts. `IRQBENCH_RELOAD` per platform layer, and the instructions measured between two ticks of one call, from one
execution of the handler's first instruction to the next:

| Kernel | sim, Unicorn | QEMU | Renode | Between two ticks, QEMU `-icount` | Renode |
|---|---:|---:|---:|---:|---:|
| poll | 159 999 | 1 827 | 914 | 91 400 | 91 400 |
| wfi | 1 599 | 31 | 16 | 17 executed, the rest asleep | 17 executed |
| preempt | 1 599 | 22 | 11 | 1 150 | 1 100 |

- **Every gap is the same**, in every call and on both simulators: the minimum equals the maximum.
- **Over a whole window** a tick is 91 408.6 instructions on QEMU `-icount` and 91 402.6 on Renode for the poll kernel,
  1 150.7 and 1 100.6 for the preempt kernel, and 17.4 on both for the wfi kernel: the instructions around each call's
  start of SysTick, divided by its ticks.
- **An instruction is 10 ns of Renode's virtual time**, 100 per count at 1 MHz: the note's estimate holds.
- **Renode's period is the reload, not the reload plus 1.** With the reloads 913 and 10, the gaps on Renode were 91 300
  and 1 000 instructions; QEMU's are 50 times the reload plus 1. The architecture's period is the reload plus 1, so
  Renode's reloads are the counts themselves. No line depends on it.
- **The preempt kernel's tick on Renode is 3.8 % short** of sim's estimate, on QEMU 0.6 % long, the rounding to a whole
  count.

## The calls and the scales
The calls in the gate's build size a window to 25 ticks at 1 kHz, 2 500 at 100 kHz, and about 4 M instructions for the
switch kernel. The windows in instructions are those of QEMU `-icount` and of Renode; a tick on sim is 160 000 or 1 600
cycles, so the gate's window of a SysTick kernel is about 4.0 M of sim's cycles.

| ELF | A call | Calls, gate | Window, gate | Scale | Window, competitor build |
|---|---|---:|---|---:|---|
| `irqbench-pendsv-switch` | 32 switches | 3 400 | 3 998 471 and 4 001 807 instructions | 4 | 15 993 671 and 16 007 200 instructions |
| `irqbench-systick-poll` | 5 ticks | 5 | 25 ticks, 2 285 286 and 2 285 086 instructions | 300 | 7 500 ticks, 685 564 571 and 685 519 503 instructions |
| `irqbench-systick-wfi` | 100 ticks | 25 | 2 500 ticks, 43 546 and 43 482 instructions | 60 | 150 000 ticks, 2 608 571 and 2 608 507 instructions |
| `irqbench-systick-preempt` | 100 ticks | 25 | 2 500 ticks, 2 876 921 and 2 751 457 instructions | 80 | 200 000 ticks, 230 148 071 and 220 116 031 instructions |

The gate's windows were measured with the gate's calls on the two competitors' platform layers, since the gate's build
runs on none of them. The switch kernel's two windows differ by about one instruction per call. The gap from a call's
first switch to its second is 29 instructions on QEMU and 30 on Renode, where the handler's 17 and the second thread's
12 up to its store make 29: QEMU takes PendSV after the store to ICSR, Renode after the DSB, both before the instruction
after the ISB.

## The runs
The competitor build, once per simulator, on an AMD Ryzen 7 7840U beside other work (1-minute load 5 to 6). The times
are the windows between the triggers, a check of the sizes and no measurement of speed.

| ELF | QEMU | QEMU `-icount` | Renode |
|---|---|---|---|
| `irqbench-pendsv-switch` | pass, 1.83 s | pass, 1.77 s | pass, 2.50 s |
| `irqbench-systick-poll` | pass, 1.04 s | pass, 1.13 s | pass, 2.36 s |
| `irqbench-systick-wfi` | pass, 4.95 s | pass, 2.91 s | pass, 1.95 s |
| `irqbench-systick-preempt` | pass, 7.21 s | pass, 2.13 s | pass, 2.21 s |

Every run printed exactly its line with `r0` 1:

```text
irqbench-pendsv-switch checksum: 0x68756cf4
irqbench-systick-poll checksum: 0x2f988ef1
irqbench-systick-wfi checksum: 0x06e11893
irqbench-systick-preempt checksum: 0xf581eac7
```

Ten runs of each SysTick kernel on plain QEMU printed the same lines, 30 passes of 30: 0.81 to 1.02 s for the poll
kernel, 2.87 to 3.91 s for the wfi kernel, and 5.98 to 7.48 s for the preempt kernel, about 19 to 26 µs and 30 to 37 µs
of host time a tick for the last two. The first runs, with the gate's calls and one call of the switch kernel, printed
these lines too.

## The existing ELFs' bytes
`common.elf_hash` of the 359 ELFs of the five builds at 80d45ac4e, 71 in the gate's build and 72 in each competitor
build, equals the hash of the same ELF after the change: the weak aliases `PendSV_Handler` and `SysTick_Handler` resolve
to `Exception_Handler`'s address in every ELF that defines neither. Each build gains the four ELFs, 379 in all.

## The gate
`./x gate` passes on the tree rebased onto feature 1, the diff read's fixes in, this section the one change after it:

```text
speed .                  pass    72 s  against main: 0 of 65 rise more than 2 %; realtime median ~30.27, min ~3.61, max ~46.50
tool tests               pass     8 s
gate pass 518 s, 0 skipped (logs: target/gate-logs)
```

`./x test-tools tools/bench` passes, 87 tests, four of them this feature's. On the same tree `common.elf_hash` of all
379 ELFs equals that before the fixes and the rebase, so the runs above are of these ELFs.

## Changes by the author
1. **The switch kernel accesses ICSR and SHPR3 alone** (the lead, 2026-12-23): its verify leaves out SYST_CSR, since
   feature 3 runs it on sim before SysTick's registers exist. The note's two bullets say so.
2. **`build.py` derives the reloads** (`irqbench_reload`), in place of the note's reload values per target: from each
   kernel's tick in sim's cycles and in a competitor's instructions, and each platform layer's instructions per count.
   Renode's reloads are the counts, not the counts less 1 ([the reloads](#the-reloads)).
3. **A tick kernel's verify counts over all calls:** the tick word, and the nested entries, equal the calls made times
   the ticks of a call, so an extra tick between two calls fails it too.
4. **`build.sizes` holds the interrupt kernels' scales by name**, `interrupts`, 1 in the gate's build and each kernel's
   own in the competitor build, beside the `irqbench` entry that the SVC kernels and the mix share.
5. **A fourth tool test**, `test_each_derived_reload_fits_syst_rvr`, which the note doesn't name: each derived reload is
   at least 1 and within SYST_RVR's 24 bits. A reload outside them changes a tick's length silently.
