# Feature 0: irqbench, the SVC kernels on the competitors

Status: drafted; the human agreed the feature and its name (2026-12-06); its design read's eleven findings and the
human's two answers folded in ([Changes after the design read](#changes-after-the-design-read)). Milestone:
[exceptions](README.md). Its model is memory-access's firmware features that need nothing of sim
([code-in-ram-firmware.md](../memory-access/code-in-ram-firmware.md),
[bench-peripherals-competitors.md](../memory-access/bench-peripherals-competitors.md)).

Oracle tests: none of sim: the output QEMU, QEMU `-icount`, and Renode agree on is the verdict, as for
`bench/firmware/membench/expected.txt`.

## Goal
This milestone's benchmarks: firmware patterns that take exceptions, compiled into self-contained ELFs, each kernel an
ELF of its own and their mix, built and checked on the competitors, so that feature 3 measures sim on them. This
milestone takes only synchronous exceptions, so the kernels are SVC's; the kernels on interrupts join with the NVIC and
SysTick (the backlog's `A-irqbench-kernels`). Done when:
- the ELFs of `irqbench` build in both of `tools/bench/build.py`'s builds for every target, and pass `common.verdict`
  against their lines on QEMU, QEMU `-icount`, and Renode in the competitor build;
- their lines are in `bench/firmware/irqbench/expected.txt`, in membench's format;
- the loaded segments of every existing ELF are unchanged (`common.elf_hash`) on every target, so
  `bench/reference/reference.json` stays current;
- `./x test-tools tools/bench` and `./x gate` pass. Nothing of sim changes, and `./x bench` runs what it runs today.

## Public API
None.

## The kernels
Each is a pattern of open firmware that calls the kernel or a privileged service through SVC. The author confirms each
pattern in its project's source and cites the file and line in the report; the projects below are the draft's
expectation, not yet read, and a pattern a project doesn't have changes its kernel.

| Kernel | Pattern | Expected source |
|---|---|---|
| `irqbench-svc-call` | an API call through `SVC #0`: the function in r12, its arguments in r0 to r3; the handler loads the stacked frame, calls the function, and stores its result into the stacked r0 | CMSIS-RTOS2 RTX5, every `osXxx` call from Thread mode |
| `irqbench-svc-number` | a service number in the instruction: the handler reads the stacked pc, loads the `SVC` halfword before it, and dispatches by a `switch` on the number | FreeRTOS's Armv8-M `vPortSVCHandler_C`, Zephyr's Armv8-M `svc` handler |
| `irqbench-svc-unprivileged` | a thread on the process stack, unprivileged (CONTROL.nPRIV and SPSEL set), calls privileged services, then returns to privileged code on the main stack by a last SVC | Zephyr's user mode syscalls, FreeRTOS's MPU ports, an RTOS's first switch into a task |

- **What each call does:** a few words of work in the handler, so that the exception's entry and return, not the
  service, dominate the window.
- **A call's result doesn't depend on the calls before it**, as membench's rule says (`main_kernel.c`, membench.h): the
  `checksum:` line of the last call is then the same at every scale, so the gate's build on `cpu-only`, which no
  emulator here runs, prints the lines the competitor build's runs checked.
- **The unprivileged kernel's call** (the human, 2026-12-08, from the design read): each call enters the thread itself,
  privileged on the main stack: it sets the PSP to the thread's stack, sets CONTROL.SPSEL and nPRIV, makes its service
  SVCs there, and ends with a last SVC whose handler clears nPRIV and returns with EXC_RETURN.SPSEL 0, to the main
  stack. Only privileged code writes nPRIV [DDI0553 rB.z §C2.4.126 p.763], and SPSEL follows EXC_RETURN on a return
  [DDI0553 rB.z §D1.2.96 pp.1628-1629]. So the triggers and `bench_exit` run privileged on the main stack, where both
  trigger handlers read their frame (qemu-an505/trigger.c, renode-l552/trigger.c, sims/renode.py).
- **EXC_RETURN differs by emulator:** QEMU's AN505 boots Secure (EXC_RETURN `0xFFFF_FFFD` from the process stack),
  Renode's L552 runs with TrustZone off (`0xFFFF_FFBC`): its S and ES bits are RES0 without the Security Extension
  [DDI0553 rB.z §D1.2.96 pp.1628-1629]. A handler tests bit 2 (the stack) and compares no whole value, and no value
  that depends on the security state (EXC_RETURN, xPSR) goes into a checksum.
- **The mix** `irqbench` runs the three in a fixed sequence, with the repeat counts of its source `main_irqbench.c`,
  frozen as membench's mixes are; the author sets them so that each kernel takes about a third of the mix's window.
  Its one `SVC_Handler` dispatches to the kernels' handlers by the kernel that runs, a word the mix sets before each
  kernel's calls in its sequence (every `_init` runs before the window, so a word set there would name only the last
  kernel, the author's change after the design read); each kernel's handler is the same function in its own ELF, so
  the pattern stays the kernel's.

## The vectors and the triggers
- `common/startup.c`'s table points SVCall at `Exception_Handler`, a failure. The table's SVCall entry becomes a weak
  alias of `Exception_Handler` named `SVC_Handler`, as `Trigger_Handler` is, so that every ELF that doesn't define it
  keeps its bytes: a weak alias resolves to the same address, and `common.elf_hash` hashes the entry and the loaded
  segments only.
- The triggers stay BKPT's: QEMU takes a BKPT as HardFault and Renode as DebugMonitor, whose vectors the platform
  layers own. No kernel takes a fault, so HardFault and DebugMonitor keep that one meaning.
- The comments that change with it: `startup.c`'s "every exception vector points at one handler that ends the run as
  a failure"; both trigger handlers' "no thread uses the process stack" becomes "no thread runs on the process stack at
  a trigger".

## The lists, the scales, and the runs
- `build.py` gets `IRQBENCH`, a dict like `MEMBENCH_KERNELS` (each kernel's prefix and its calls per unit of the scale)
  and the mix, built with `main_kernel.c`'s shape for a kernel and `main_irqbench.c` for the mix, and the scales as
  an `irqbench` entry of `MEMBENCH_SCALE` and `BENCH_MEMBENCH_SCALE` (`scale.get(part, scale)`). The author sizes each
  kernel's calls from QEMU `-icount`'s count to membench's gate window, and the competitor build's scale so that the
  slowest window on Renode is a few seconds; the report gives both.
- `build()` builds them for every target, `unicorn` included, as it builds every ELF: they never run there.
- `common.membench_lines` takes its expected file as an argument, chosen by the list the ELF is in, membench's or
  `irqbench`'s, one reader for both; `common.verdict` checks the lines of an `IRQBENCH` ELF as it does a membench
  ELF's.
- `IRQBENCH` stays out of `common.BENCHMARKS` until feature 3, since sim stops at an SVC today
  (`StopReason::Exception`, sim-model-cortex-m lib.rs:307); feature 3 moves it there and leaves Unicorn's runs of it
  out of `reference.py`'s keys and table.
- The runs: as feature 5a did, through each adapter's `core.run_adapter` on QEMU, QEMU `-icount`, and Renode, with the
  commands in the report; `./x bench-reference --benchmark` takes only `BENCHMARKS`.

## The target
No number is fixed in advance (the human, 2026-12-08): on `irqbench`, sim is faster than each competitor in wall time,
by `./x bench-reference`, once feature 3 runs it; then a profiling run of sim on the kernels
([the skill](../../../.claude/skills/profile-performance/SKILL.md)) finds where it gains more, and its report goes to the
human. Feature 3 also gives the host instructions per SVC, entry and return, from `./x bench`.

**A moving estimate** (the human, 2026-12-08): a guide for the work, replaced by each measurement, never a pass or a
fail. Host instructions per SVC, entry and return, the handler's guest code left out; each part an estimate:

| Part | About | Basis |
|---|---:|---|
| the SVC's exit to the exception block | 10 | an exit and a jump, no Rust |
| the cause, the masks, the priority, the escalation check | 30 | a few loads and compares |
| the frame's 8 stores | 55 | memory-access's fast path serves RAM at main's inline cost, 5 to 7 per access ([fast-path.md](../memory-access/fast-path.md#speed)) |
| the vector's load, LR, IPSR, the mode | 20 | a load and register writes |
| the jump to the handler | 10 | a hit of the indirect table |
| the return's hit of the table at EXC_RETURN, the mode check | 20 | |
| the frame's 8 loads | 55 | as the stores |
| the mode and registers restored, the jump back | 25 | |
| **an SVC's entry and return** | **227**, aimed at 250 | moved from 225 by feature 5's pending and limit checks (the human, 2026-12-10) |

Left out: the first compile of the two blocks after a flush, and the rare path through Rust. It moves with feature 3
(the cost per SVC measured, the gap to it explained part by part) and the profiling run (what its report finds
reachable). Measured: 212 to 220 after feature 3; 219 to 226.6 after feature 5 (svc-unprivileged the most). For orientation only: QEMU takes an Armv8-M exception
in a C helper after it leaves its generated code, which suggests thousands of host instructions; not measured.

## Tests that decide "done"
- The ELFs of `irqbench` on QEMU, QEMU `-icount`, and Renode in the competitor build: `common.verdict` against their
  lines, the same on all three.
- Tool tests in `tools/bench/test_membench.py`: an `irqbench` run with one wrong line fails its verdict; `IRQBENCH` is
  derived by name and kept out of `BENCHMARKS`, as the test of `CODE_IN_RAM` and `PLAINREGS` does; `membench_lines`
  reads each list's file.
- Each kernel's disassembly in the report: `SVC_Handler` at the SVCall vector, the stacked frame read and written, and
  for `irqbench-svc-unprivileged` the switch to the PSP with nPRIV set and the last SVC back.
- `common.elf_hash` of each existing ELF in both builds on every target, `unicorn` included, before and after:
  unchanged.

## Risks
- QEMU's and Renode's handling of an unprivileged thread on the PSP is checked by nothing yet; a disagreement between
  them goes to the lead, not into the firmware.
- The patterns' sources are the draft's expectation; one that a project doesn't have changes its kernel.

## Mechanisms added, each with what it replaces
- `bench/firmware/irqbench/` with its `expected.txt` and `main_irqbench.c`, `build.IRQBENCH`: none replaced.
- `membench_lines`' file argument: replaces its fixed `MEMBENCH_EXPECTED`.
- The weak alias `SVC_Handler` in `common/startup.c`: replaces the table's direct `Exception_Handler` at SVCall, with
  the same bytes for every ELF that doesn't define it.

## What it deletes
Nothing.

## Changes after the design read
The design read's eleven findings (2026-12-08), folded in: the unprivileged thread enters and leaves inside each call,
privileged code on the main stack at the triggers; a handler tests EXC_RETURN's bit 2 only; the mix's one dispatching
`SVC_Handler` and its proportions; a call's result independent of the calls before it, for the gate's build; the scales
named; every target built, Unicorn's runs left out in feature 3; one reader of the expected files; the runs through
`core.run_adapter`; the tool tests and every target's hash; the comments that change and a "what it deletes"; the
assumption's line. `irqbench-svc-number` dispatches by a `switch`, as the reviewer found FreeRTOS and Zephyr do.

## Decisions
The human's, 2026-12-08:
1. **No number for the target in advance:** sim faster than each competitor on `irqbench`, then a profiling run for
   more speed. Why: the speed comes from the measurement, not from a guess.
2. **The unprivileged kernel** enters the thread and leaves it by SVC inside each call. Why: the triggers and the end
   stay on the main stack, privileged, as in every other ELF.
