# Report: irqbench, the SVC kernels on the competitors

Status: feature 0 of [exceptions](README.md), design note [irqbench.md](irqbench.md). It records where each kernel's
pattern is in its project, each kernel's disassembly, the calls and scales chosen, the runs on QEMU, QEMU `-icount`, and
Renode, the check of the existing ELFs' bytes, and the gate.

## Summary
- **Every pattern is in its project.** RTX5's `SVC_Handler` and its `SVC0_*` macros, FreeRTOS's and Zephyr's dispatch
  by the SVC's number, and Zephyr's and FreeRTOS's switch of privilege and stack around a system call
  ([the patterns](#the-patterns)).
- **The three competitors agree.** The four ELFs print the same lines, with `r0` 1, on QEMU, QEMU `-icount`, and
  Renode, at one call and at the chosen calls; the lines are `bench/firmware/irqbench/expected.txt`. QEMU and Renode
  take the unprivileged thread on the process stack and its return to the main stack the same way.
- **The windows:** each kernel's is about 4.0 M instructions on QEMU `-icount`, the mix's 4.02 M, each kernel a third
  of it. The competitor build's scale is 1, as the gate's: Renode's slowest window, the mix's, is already 4.1 s.
- **The existing ELFs keep their bytes:** `common.elf_hash` of each of the 309 ELFs of the five builds is the same
  before and after.

## How the numbers were taken
All commands from the repository root. `S` is the scratch directory `target/scratch/irqbench`; the small scripts that
drove the adapters were in `S` and aren't committed, as in
[feature 5a's report](../memory-access/code-in-ram-firmware-report.md#how-the-numbers-were-taken).

```sh
# the builds: the gate's, then the competitor build per platform layer
uv run --no-project python -I tools/bench/build.py
for t in cpu-only qemu-an505 renode-l552 unicorn; do uv run --no-project python -I tools/bench/build.py --bench $t; done
# the spike's plugin (memory-access/spikes/qemu-access-counts.md), for the windows
I=~/.cache/sim-dev/native/qemu-11.1.2/include
P=specs/planned/memory-access/spikes/qemu-access-counts
gcc -O2 -Wall -shared -fPIC -I$I $(pkg-config --cflags glib-2.0) -o $S/libaccess-counts.so $P/access-counts.c \
    $(pkg-config --libs glib-2.0)
```

- **The runs:** each ELF once per simulator through `core.run_adapter(adapter, benchmark, out, index,
  cpus=core.choose_cpus(), elf_dir=build.elf_dir(adapter.TARGET))` with the adapters `sims.qemu`, `sims.qemu_icount`,
  and `sims.renode`. `core.measure` calls `common.verdict`, which for an `IRQBENCH` ELF checks the stops 1, 2, 0, `r0`
  1, and the output's lines against `expected.txt`; the script also printed `r0.bin` and `out.bin` of every run.
- **The windows:** `sims.qemu_icount`'s command with `-plugin $S/libaccess-counts.so,execs=on,out=counts.tsv` (the
  plugin's default `window=bkpt`), through `core.measure`; the executions summed over the sites, each site once. At
  `-icount shift=0` an instruction is 1 ns of guest time. The mix's instructions are attributed to functions by
  `arm-none-eabi-nm -n`.
- **The ELF hashes:** `common.elf_hash` of every ELF of the five build directories (`build.elf_dir()` and
  `build.elf_dir(<target>)` for the four targets), before the change (at 087124688) and after it, compared name by
  name.

## The patterns
Each kernel's pattern, with the file and line of its source. The sources: CMSIS-RTX 5.9.1 (`sources/manifest.toml`,
`cmsis-rtx-5.9.1`), FreeRTOS-Kernel V11.3.3 and Zephyr 4.4.2 (`corpus/suites.toml`).

| Kernel | Pattern | Source |
|---|---|---|
| `irqbench-svc-call` | an `osXxx` call loads the service function into r12 and executes `svc 0` | CMSIS-RTX `Source/rtx_core_cm.h:321` (`SVC_RegF "r12"` on Armv8-M Mainline), `:337-338` (`SVC_ArgF`), `:353-354` (`SVC_Call0`, `svc 0`); `Source/rtx_kernel.c:743` and `:927-936` (`osKernelGetTickCount` through `__svcKernelGetTickCount`) |
| | the handler: the frame's stack by EXC_RETURN bit 2, the SVC's number 0, `ldm r0, {r0-r3, r12}`, `blx r12`, the result into the stacked r0 | CMSIS-RTX `Source/GCC/irq_armv8mml.S:72-112` |
| `irqbench-svc-number` | the handler: the frame's stack by EXC_RETURN bit 2, then a C function | FreeRTOS `portable/GCC/ARM_CM33/non_secure/portasm.c:585-597`; Zephyr `arch/arm/core/cortex_m/svc.S:43-62` |
| | the C function reads the stacked pc, loads the byte at pc - 2, and dispatches by a `switch` | FreeRTOS `portable/GCC/ARM_CM33/non_secure/port.c:1108`, `:1149-1152`; Zephyr `svc.S:64-74` (the number, then compares) |
| `irqbench-svc-unprivileged` | privileged Thread code drops privilege by a write of CONTROL.nPRIV | Zephyr `arch/arm/core/userspace.S:510-514` and `:527-534`; FreeRTOS `portasm.c:213-225` (`vResetPrivilege`) |
| | a system call's SVC handler copies the thread's stacked frame to another stack, clears the frame's xPSR bit 9, and clears CONTROL.nPRIV | Zephyr `svc.S:342-368` (the copy, bit 9), `:409` (`msr PSP`), `:446-455` (nPRIV); FreeRTOS `port.c:1263-1398` (`vSystemCallEnter`: the copy at 1336-1341, bit 9 at 1391, nPRIV at 1393-1398) |

Zephyr's and FreeRTOS's system calls keep the thread on the process stack, on a privileged stack of its own. The
kernel's last SVC goes to the main stack instead, chosen by EXC_RETURN.SPSEL on the return, as the note's decision 2
asks; an RTOS's first switch into a task makes the same choice the other way (FreeRTOS `portasm.c:60`,
`vRestoreContextOfFirstTask`).

## The kernels
`arm-none-eabi-objdump -d` of the gate's build (`cpu-only`). In each kernel's own ELF the SVCall vector, the word at
0x0800_002C, holds `SVC_Handler`'s address with the Thumb bit, and `SVC_Handler` is the kernel's handler (`nm`: the
same address as `irqbench_<kernel>_svc`). Every other vector keeps its handler.

**`irqbench-svc-call`**, RTX5's handler: the frame's stack, the SVC's number, the frame's arguments and function
loaded, the call, the result stored into the stacked r0:

```text
SVC_Handler:
  tst.w   lr, #4
  ite     eq
  mrseq   r0, MSP
  mrsne   r0, PSP
  ldr     r1, [r0, #24]          the stacked pc
  ldrb.w  r1, [r1, #-2]          the SVC's number
  cmp     r1, #0
  bne.w   Exception_Handler
  push    {r0, lr}
  ldmia.w r0, {r0, r1, r2, r3, ip}   the frame read
  blx     ip
  ldmia.w sp!, {ip, lr}
  str.w   r0, [ip]               the frame written: the stacked r0
  bx      lr
```

The call loads r0 to r3 and r12 (`ip`) from its table of steps and executes `svc 0`, eight times per call.

**`irqbench-svc-number`**, FreeRTOS's handler and its C part: the stacked pc, the number, the `switch` as a `TBB`, and
each case's result stored into the stacked r0:

```text
SVC_Handler:
  tst.w   lr, #4
  ite     eq
  mrseq   r0, MSP
  mrsne   r0, PSP
  b.w     irqbench_svc_number_c
irqbench_svc_number_c:
  ldr     r3, [r0, #24]          the stacked pc
  ldr     r2, [r0, #0]           the frame read: r0, r1
  ldrb.w  r3, [r3, #-2]          the SVC's number
  ldr     r1, [r0, #4]
  subs    r3, #1
  cmp     r3, #5
  bhi.n   <default>
  tbb     [pc, r3]               the switch
  ...
  str     r?, [r0, #0]           in each case: the frame written
```

The call executes `svc 1` to `svc 6`, eight SVCs per call, each a `df0n` halfword with r0 and r1 set before it.

**`irqbench-svc-unprivileged`**, the entry, the thread, and the last SVC back:

```text
run:
  push    {r4, lr}
  msr     PSP, r1                the thread's stack
  mrs     r2, CONTROL
  orr.w   r2, r2, #3             SPSEL and nPRIV
  msr     CONTROL, r2
  isb     sy
  bl      irqbench_svc_unprivileged_thread
  svc     0                      the last SVC
  pop     {r4, pc}               privileged, on the main stack again
irqbench_svc_unprivileged_thread:
  mrs     r3, CONTROL            folded in: 3
  ...
  svc     1 / svc 2 / svc 3 / svc 1 / svc 2 / svc 3
  bx      lr
SVC_Handler:
  tst.w   lr, #4
  ite     eq
  mrseq   r0, MSP
  mrsne   r0, PSP
  ldr     r1, [r0, #24]
  ldrb.w  r1, [r1, #-2]
  cbnz    r1, <service>
  tst.w   lr, #4
  bne.n   <end>                  SVC 0 from the process stack
<service>:
  b.w     irqbench_svc_unprivileged_c    the frame read and written, as svc-number's
<end>:
  ldr     r1, [r0, #16]          the thread's frame read: r12, lr, pc, xPSR
  ldr     r2, [r0, #20]
  ldr     r3, [r0, #24]
  ldr.w   ip, [r0, #28]
  bic.w   ip, ip, #512           xPSR bit 9
  stmdb   sp!, {r1, r2, r3, ip}  the frame written on the main stack
  ldmia   r0, {r0, r1, r2, r3}
  push    {r0, r1, r2, r3}
  mrs     r0, CONTROL
  bic.w   r0, r0, #1             nPRIV 0
  msr     CONTROL, r0
  bic.w   lr, lr, #4             EXC_RETURN.SPSEL 0
  bx      lr
```

Service 3 folds IPSR (11, SVCall) and the caller's CONTROL.nPRIV (1) into its result, and the thread folds its own
CONTROL.SPSEL and nPRIV (3); verify makes the same calls directly with those values and checks that `main` runs with
CONTROL's low two bits 0 after the window.

**The mix's `SVC_Handler`** branches to the handler of the kernel that runs, through the word `irqbench_handler`, and
touches no register but r12, which the frame holds:

```text
SVC_Handler:
  movw    ip, #:lower16:irqbench_handler
  movt    ip, #:upper16:irqbench_handler
  ldr.w   ip, [ip]
  bx      ip
```

## The calls and the scales
One call's instructions, from the window of a build with 1 call (the loop and the trigger's next instruction
included), and the chosen calls per unit of the scale, each window on QEMU `-icount` in the competitor build on
`qemu-an505` at scale 1:

| ELF | Instructions, 1 call | SVCs per call | Calls per unit | Window, instructions |
|---|---:|---:|---:|---:|
| `irqbench-svc-call` | 247 | 8 | 16 200 | 4 017 602 |
| `irqbench-svc-number` | 169 | 8 | 23 700 | 4 029 002 |
| `irqbench-svc-unprivileged` | 195 | 7 | 20 500 | 4 018 002 |
| `irqbench` | | | the mix's counts | 4 016 120 |

membench's kernels are sized to about 4 M guest cycles of sim; sim takes no SVC yet, so QEMU `-icount`'s instructions
size these. The mix's counts in `main_irqbench.c`: 4 760 calls of `svc-call`, 6 600 of `svc-number`, and 5 950 of
`svc-unprivileged` per sequence. Its window attributed by function (the dispatch, 4 instructions per SVC, to the kernel
whose SVC it serves):

| Part | Instructions | Share |
|---|---:|---:|
| `irqbench-svc-call` | 1 318 520 | 32.8 % |
| `irqbench-svc-number` | 1 313 400 | 32.7 % |
| `irqbench-svc-unprivileged` | 1 314 950 | 32.7 % |
| `main`'s loop | 69 250 | 1.7 % |

**The competitor build's scale is 1**, the gate's: at 1, Renode's windows are 2.0 to 2.7 s for the kernels and 4.1 s
for the mix ([the runs](#the-runs)), so a larger scale only lengthens the runs. Both builds therefore link the same
irqbench ELFs per target.

## The runs
The competitor build at the chosen calls, once per simulator, through `core.run_adapter`, on an AMD Ryzen 7 7840U
beside other sessions' work (1-minute load 25 to 27). The verdict is `common.verdict`'s; the times are the windows
between the triggers.

| ELF | QEMU | QEMU `-icount` | Renode |
|---|---|---|---|
| `irqbench-svc-call` | pass, 0.94 s | pass, 0.84 s | pass, 2.68 s |
| `irqbench-svc-number` | pass, 1.53 s | pass, 1.64 s | pass, 2.09 s |
| `irqbench-svc-unprivileged` | pass, 1.25 s | pass, 0.75 s | pass, 2.02 s |
| `irqbench` | pass, 1.00 s | pass, 0.73 s | pass, 4.11 s |

Every run printed exactly its lines with `r0` 1:

```text
irqbench-svc-call checksum: 0x11c443b4
irqbench-svc-number checksum: 0xd8ebef96
irqbench-svc-unprivileged checksum: 0x1360204e
irqbench checksum: 0x11c443b4 / 0xd8ebef96 / 0x1360204e
```

A first round with 1 call per kernel and per mix entry printed the same lines on all three, as a call's result that
doesn't depend on the calls before it gives. QEMU's AN505 runs Secure and Renode's L552 without the Security
Extension; the lines hold no EXC_RETURN or xPSR, and the handlers test only EXC_RETURN's bit 2.

## The existing ELFs' bytes
`common.elf_hash` of the 309 ELFs of the five builds at 087124688 (61 in the gate's build, 62 in each competitor
build) equals the hash of the same ELF after the change: the weak alias `SVC_Handler` resolves to `Exception_Handler`'s
address in every ELF that doesn't define it, and `main_kernel.c`'s declarations add no code. Each build adds the four
irqbench ELFs.

## The gate
`./x gate` on the finished tree (a6e6e93e8) fails in one check, every other passes:

```text
coverage .               FAIL   200 s  SIGABRT [   1.174s] ( 424/7330) sim-engine::cuts fixed::e843_2400_at_block_cap_1_r3_0
gate FAIL 660 s (logs: target/gate-logs)
```

The unit test exceeded its 300 ms of CPU (`sim-test-support watchdog`) while the machine's 1-minute load was 44 to 46
from other sessions; `./x check` before it stopped at a test of the same family, `fixed::c1c00_at_block_cap_1`, at a
load of 26. This feature changes no crate, so no Rust test runs other code than at 087124688. The gate wasn't run
again on a quiet machine; that is the lead's call. `./x test-tools tools/bench` passes, 79 tests.

## Changes by the author
1. **The mix sets the dispatching word**, `irqbench_handler`, before each kernel's calls in the sequence, not each
   kernel's `_init`: every `_init` runs before the window, so a word set there would name the last kernel's handler
   for the whole window.
2. **`membench/main_kernel.c` declares the kernel's three entry points itself**, so that an irqbench kernel, declared
   in `irqbench/irqbench.h` and not in `membench.h`, builds from it; the membench ELFs keep their bytes.
3. **`common.membench_lines` chooses the file itself**, by the list the ELF is in: `IRQBENCH_EXPECTED` for
   `build.IRQBENCH`, else `MEMBENCH_EXPECTED`; it takes no file argument, since no caller passes another file.
4. **The competitor build's scale is 1** ([the calls and the scales](#the-calls-and-the-scales)).
5. **CMSIS-RTX 5.9.1** joins `sources/manifest.toml` as an archive from GitHub's tag, the source of RTX5's pattern.
