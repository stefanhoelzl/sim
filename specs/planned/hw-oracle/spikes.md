# Feature 1: the board's spikes

Status: agreed by the human (2026-12-06); design read done, its findings folded in.
Milestone: [hw-oracle](README.md).

## Goal
Four questions the later features build on, each answered on the attached NUCLEO-U575ZI-Q by a measured spike and a
report in `specs/planned/hw-oracle/spikes/`: what the board is, how its core behaves with TZEN = 0, what a case costs
over the STLINK-V3E, and whether the MPU confines a case without changing its result. Done when the four reports exist
and the human has picked from them. The spike code isn't merged; the reports are, and the values they read go into
the reference notes they answer.

## The setup every spike shares
- The spike crate lives in `target/spikes/hw-oracle/`, which git ignores and `./x hw`'s container mounts (x:133); the
  session scratchpad isn't mounted there. It uses probe-rs 0.32.0, the version `hardware/fw/` pins
  (hardware/fw/Cargo.toml:97), which knows the STLINK-V3E's PID 0x374E and the STM32U575ZI. It runs under `./x hw`
  (x:707-726), which holds the lock `fw-probe`.
- No flash and no option byte is written. The core is halted at reset by vector catch, before the flash image runs.
- The spikes' own area is SRAM2 at 0x2003_0000, outside the windows (RM0456 r7 §2.3.2 Figure 4 p.142): a vector
  table, whose address goes into VTOR, handlers that are `b .` loops, and the setup instructions. A faulting step
  halts by DEMCR vector catch on the fault's entry (VC_HARDERR, VC_MMERR, VC_BUSERR, VC_STATERR, VC_CHKERR,
  VC_NOCPERR, VC_INTERR); the report states whether the catch fires for every fault the spikes provoke.
- A value read on the board is cited as `[NUCLEO-U575ZI-Q, DBGMCU_IDCODE <value>, specs/planned/hw-oracle/spikes/<report>.md]`,
  so a U585 note names the U575 silicon it was read on. The distill-reference skill allows only manifest documents as
  citations; this form is the first capture's, which the human agreed (milestone, Decisions).

## Spike 1: the board
Reads with the debugger attached, after the halt at reset: CPUID, ID_PFR0/1, ID_DFR0, ID_AFR0, ID_MMFR0-3,
ID_ISAR0-5, MVFR0-2, CTR, CLIDR, ACTLR, MPU_TYPE, FPCCR, SYST_CALIB, SYST_CSR, FP_CTRL, and DWT_CTRL against the values
of [u585-core-config.md](../../hardware/cortex-m33/ref/u585-core-config.md) (u585-core-config.md:161-208); DHCSR at
reset and after SYSRESETREQ against its §8 (u585-core-config.md:209 on). Recorded without an expected value:
DBGMCU_IDCODE, VTOR, the whole FLASH_OPTR (TZEN, RDP, IWDG_SW, IWDG_STOP, IWDG_STDBY, nBOOT0, nSWBOOT0), and the
DBGMCU freeze bits; a hardware watchdog that runs would reset the board in the middle of a run. Decides: whether the
U575's core matches the U585 values the simulator models; a register that differs is a finding for the human. Also:
whether `./x hw`'s container reaches the STLINK-V3E. Capture-queue item 8 asks for these after a power-on without a
debugger; that half waits for the characterization of the core's system blocks, outside this milestone.

## Spike 2: TZEN = 0
The capture list of [tzen0.md](../../hardware/cortex-m33/ref/tzen0.md) (tzen0.md:93-118, items 1 to 11), capture-queue
items 1 and 6. What software sees comes from stepped instructions, not from the debugger's own accesses, which carry
their own privilege: the LR on exception entry from Thread mode on PSP (expected 0xFFFF_FFBC, the decisive one), ID_PFR1
bits 7:4, DAUTHSTATUS, loads from 0xE002_ED00 and 0xE002_E010 (privileged and unprivileged), AIRCR, NSACR (load, store
0, load), SAU_CTRL and SAU_TYPE (load, store, load), BXNS, VLSTM, TTA, and SG, the return with 0xFFFF_FFFD, loads from
the Secure aliases 0x0C00_0000, 0x3000_0000, and 0x5000_0000, VTOR at reset, and that SYSRESETREQ resets the device.
Decides: whether a case needs any setup of the security state (tzen0.md:10-16 expects none), and tzen0.md's open
points, written back into it.

## Spike 3: the cost of a case
A minimal oracle loop over `add-immediate` (736 inputs) and `strb-immediate` (431), and one input each of
`ldrex-*` (an open monitor) and `wfe` (the event register set). An input runs once with PRIMASK and FAULTMASK 0 and,
where that completes and its masks aren't both 0, once with its own (tests/vectors/README.md, results); each run
twice, so up to four steps per input. A run writes the registers that differ from the previous run's, the special and
FP registers, and the bytes of the three pattern regions that differ (0x2030 bytes around the pc, the 12 KB data
window, the 4 KB stack window, tests/vectors/README.md, inputs); steps once with halting debug; polls DHCSR; reads the
registers, after a fault CFSR, HFSR, MMFAR, and BFAR, and the three regions back. The second run of a pair rewrites the
three regions and every register in full. The monitor and the event register can't be written by the debugger
(DDI0553 rB.z §B13.4.1 p.325): a stepped LDREX or SEV in the spikes' area sets them before the instruction.
Measured: milliseconds per input and per run, split into register writes, region writes, the step and poll, and
the reads; the memory access port's throughput; the pairs whose runs differ; whether the stepped LDREX and SEV give
the state the inputs describe. The note's target: under 15 ms per input, 64 305 inputs in under 16 minutes, within
the milestone's 10 to 30 minutes ([A case on the board](README.md#a-case-on-the-board)). Decides: the debugger steps
each case where the target holds; else the report states what an on-chip runner would save, with the numbers. Also:
the results against today's `expected/` lines of the two classes.

## Spike 4: the MPU
The MPU's regions cover the code, data, and stack windows ([`layout`](../../../crates/sim-vectors/src/oracle.rs),
oracle.rs:18-56) and the spikes' area, each read and write at any privilege, XN = 0 (MPU_RBAR, DDI0553 rB.z
§D1.2.171 p.1747), with the default map's attributes for SRAM (DDI0553 rB.z §B8.1 p.265); PRIVDEFENA = 0, MemManage
enabled. HFNMIENA = 1, since with 0 the MPU is off while FAULTMASK is 1 (DDI0553 rB.z §D1.2.168 p.1744), and many
inputs have FAULTMASK 1. Spike 3's two classes run with and without the MPU. Measured: identical results for every
run that stays inside the windows; MemManage with the escaping address in MMFAR for the 15 `-platform` inputs of
`strb-immediate` (for example `T2 008`, a store to 0x2800_483F); what an escape with FAULTMASK 1 shows (a MemManage at
priority -1 locks the core up, DDI0553 rB.z §B3.33 p.146, IRKJB): S_LOCKUP, MMFAR, and how the debugger recovers;
what a store into the system control space does to the MPU's setup. Decides: whether the MPU confines a case, and
what the oracle reads back after each case.

## Risks
- probe-rs 0.32.0 on the STLINK-V3E may not expose the access the spikes need (DCRSR per register, raw writes of the
  memory access port); the reports state what they worked around.
- The halt at reset may let the flash image run a few instructions; spike 1 reports the pc and DHCSR at the halt.
- Where the oracle's code lives is feature 3's decision. The lead's proposal: a host crate of `hardware/fw/`, which
  holds probe-rs and the SWD driver already, reading the inputs and writing the results files and taking their format
  and the memory pattern from `sim-vectors` by path, as it takes `sim-test-support` (hardware/fw/Cargo.toml:96). Spike
  3 builds its crate that way and reports what the path dependency pulls into `hardware/fw/`.
- The stepped LDREX and SEV of spike 3 are the setup instructions the milestone allows
  ([A case on the board](README.md#a-case-on-the-board)).

## What it adds and deletes
Nothing merged but the four reports, the values written into
[u585-core-config.md](../../hardware/cortex-m33/ref/u585-core-config.md) and
[tzen0.md](../../hardware/cortex-m33/ref/tzen0.md), and the answered items marked in the
[capture queue](../../hardware/capture-queue.md).
