# Feature 1: the harness's spikes

Status: done (reports: [baseline](spikes/baseline.md), [stop](spikes/stop.md), [layout](spikes/layout.md), [transport](spikes/transport.md)); the human dropped the guest harness after them and chose
`mps2-an521` and Non-secure state (2026-12-06, [the milestone's decisions](README.md#decisions)).
Milestone: [vector-pipeline](README.md).

## Goal
Three questions that the later features build on, each answered by a measured spike and a report in
`specs/planned/vector-pipeline/spikes/`: how the guest harness stops after exactly one instruction, which addresses
the common layout takes, and how QEMU's harness gets its cases and returns its results. Also, the baseline: `gen`'s
wall time and cases per second per class on today's gdbstub oracle. Done when the four reports exist and the human
has picked from them. The spike code isn't merged; the reports are.

## Spike 1: the stop after one instruction
Today's gdbstub single-steps (crates/sim-vectors/src/qemu.rs:94-96); Unicorn runs to the address after the
instruction and catches exceptions in its hook (crates/sim-vectors-unicorn/src/lib.rs:6-11). A harness has no
debugger. QEMU 11.1.2's NVIC has no DEMCR register and keeps the DebugMonitor exception disabled
(hw/intc/armv7m_nvic.c:2644-2645), so there is no DebugMonitor step. Two candidates, both built far enough to run
every class of `gen --class all`:
- **(a) Traps at the next pcs:** step 1 lists every address the pc can reach after the instruction: the next
  instruction, and in an IT block each one to the block's end; an immediate branch's target; a register's target,
  ADD and MOV to the pc included; a target loaded from memory (LDR, LDM, and POP of the pc, TBB and TBH), computed
  from the memory pattern. The harness places a trap at each, which every oracle and the ISA tests see. A trap ends the
  case, and so does an exception stacked at a listed pc (INVSTATE after a BX to an even address, a fetch fault). The
  trap runs in an IT block whose condition fails and takes no exception, so a case with FAULTMASK 1 can't lock up: a
  branch to a landing stub of its own address, which the spike builds. The same mechanism serves QEMU, Unicorn, and
  hardware.
- **(b) A QEMU TCG plugin:** QEMU builds with `--enable-plugins` (x:446). Plugin API version 7 has
  `qemu_plugin_set_pc`, `qemu_plugin_write_register`, and a discontinuity callback for exceptions
  (include/plugins/qemu-plugin.h:74-82, 1124-1157). The plugin returns to the harness at the first instruction after
  the case's. Hardware would take the DebugMonitor step (DEMCR.MON_STEP), with no halting debugger attached. Its limit:
  the step is taken only while the execution priority is below DebugMonitor's, in Non-secure state or with
  DEMCR.SDME (DDI0553 rB.z §B13.4 RMLRM p.330), so a case with PRIMASK or FAULTMASK 1, or a CPSID, gets no step.

Measured: every case today's plan makes, not only the stored vectors, runs through today's per-case path on both
oracles, with masks 0 and then with its own. (a): each oracle's pc after the step, or the exception's stacked pc, is
in the case's list, and a trap can be placed at each listed address (RAM outside the vector table and the harness);
zero misses over all classes, or (a) fails. A miss from a known QEMU bug (PLDW's and YIELD's, tests/vectors/README.md:130-134)
is counted apart, with its case. Both: cases per second on QEMU against the baseline. Decides: (a) where it has zero
misses over every class, since it is one mechanism on every oracle; else (b).

## Spike 2: the common layout
The vectors use the AN505's Secure SSRAM alias: code 128 KB from 0x1010_0000, data 64 KB, stack 4 KB
(crates/sim-vectors/src/oracle.rs:9-34). The STM32U585 has SRAM1 to SRAM3 at 0x2000_0000-0x200B_FFFF and SRAM4 at
0x2800_0000-0x2800_3FFF (specs/hardware/stm32u585/ref/memory-map.md:14-18). In QEMU's AN505, the IoTKit SRAM is
32 KB at 0x2000_0000 (hw/arm/armsse.c:515-516, hw/arm/mps2-tz.c:1335), and SSRAM1 is 2 MB at 0x2800_0000
(hw/arm/mps2-tz.c:217-220). The spike settles:
- the ranges that are RAM on both, in which security state;
- the window sizes the plan needs: today's touched spans (crates/sim-vectors/src/generate.rs:528-535) and the pcs
  after the step, measured on spike 1's cases;
- a layout of the windows that fits; or none, with the smallest change that makes one fit. Only the windows share
  their addresses; each target puts the harness, its cases, and its results wherever it has RAM.

The core's security state is the open risk: QEMU's AN505 runs Secure, with the Security Extension. An STM32U585 with
TZEN = 0 behaves as a Cortex-M33 without it (specs/hardware/cortex-m33/ref/tzen0.md:9-13). The report states what
each choice means for the hardware oracle (TZEN = 1, Secure aliases from 0x3000_0000, or Non-secure on both), and
the human decides.

## Spike 3: QEMU's transport
One QEMU process runs a class. The candidates: semihosting reads the inputs and writes the results as files; the
AN505's UART on a chardev carries them; `-device loader` places the cases in RAM, and the results come out at the end
through QMP's `pmemsave`; or the plugin of spike 1 (b) moves them. Measured: cases per second for a class of each
size, and the RAM each needs. Decides: the most cases per second.

## Risks
- A list in (a) that misses a pc runs pattern bytes as code: the batch fails with the case's id (the milestone's
  decisions). The zero-miss measurement guards it.
- Trap bytes overwrite pattern bytes that a pc-relative load can read. The inputs list them, so every oracle reads the
  same bytes.
- The NUCLEO-U575ZI-Q that stands in for the board (hardware/fw/README.md:12) may not be attached. Then spike 1 (b)'s
  hardware half stays a reading of DDI0553, and the report says so.

## Tests that decide "done"
The reports: the baseline; spike 1's misses per class, apart those of known QEMU bugs, the addresses where no trap
fits, and cases per second for (a) and (b); spike 2's layout, or why none fits; spike 3's cases per second and RAM.
Each number comes with the commit and the command that measured it.

## Decisions
The human's, 2026-12-06, on the design read's questions.
- Cases whose pc ends outside the code window (far branch immediates, MOV and ADD to the pc, TBB and TBH) stay
  vectors: where (a) can place no trap for them, they are its misses.
- Only the code, data, and stack windows share their addresses on every oracle. Why: only they reach outcomes.
- PLDW, whose QEMU bug sends the pc to 0, needs a decision only if (a) wins; with (b), pc 0 is QEMU's result and the
  DDI0553 ruling handles it as today.
