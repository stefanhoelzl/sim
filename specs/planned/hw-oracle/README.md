# Milestone: the hardware oracle, the ISA vectors from silicon

Status: agreed by the human (2026-12-06), whose interview set its decisions. Builds on
[vector-pipeline](../vector-pipeline/README.md), whose three steps left a slot for the hardware oracle, and takes the
backlog's `A-vectors-hw-oracle` and the ISA items of `A-hw-capture-design`
([hardware-captures](../../backlog/hardware-captures.md)).

A NUCLEO-U575ZI-Q, attached through its on-board STLINK-V3E, becomes the only oracle of the ISA vectors. The debugger
steps each case on the chip over SWD, and the chip's result is the expected outcome of every input. Unicorn and QEMU
go, and with them the rulings, the disagreements, and every reason a case goes untested.

```text
 plan ──► inputs ──► inputs/<class>.txt                              (no oracle)
                          │
                          └──► record --oracle stm32u575 ──► results/<class>.txt
                               (./x hw, probe-rs, STLINK-V3E;       │
                                only inputs without a result)       ▼
                                                     expect ──► expected/<class>.txt
```

## Goal
Every ISA vector's expected outcome comes from an STM32U575, and every input has one.

Done when:
- `./x hw ./x vectors record --oracle stm32u575` (the exact form is feature 3's) steps a class's inputs on the board
  that have no result yet, each twice from a fully defined state, and writes `tests/vectors/results/<class>.txt`; a
  difference between the two steps, or an access outside the windows, fails the call with the case's id;
- `./x vectors expect` writes `tests/vectors/expected/<class>.txt` from the inputs and the hardware results alone,
  an outcome for every input, and fails with the ids of inputs that have no result;
- the windows lie in the STM32U575's SRAM and every case's accesses stay inside them;
- the format-2 files (`thumb/fp_*.json`, `thumb/stkof.json`) are inputs, results, and expected files too;
- Unicorn, QEMU, the rulings, and `disagreements/` are gone; every vector is regenerated on the board;
- the capture-queue items 1, 4, 5, 6, 8, 9, 10, 11, and 23 are answered from the board
  ([capture queue](../../hardware/capture-queue.md));
- `./x gate` passes on the tip.

Out of scope: the peripheral and timing captures of the capture queue (TIM, GPDMA, RCC, ICACHE, cycle costs, USART),
which need a capture design of their own; the capture board; an emulator oracle of any kind.

## The board
- The NUCLEO-U575ZI-Q (USB `0483:374e`, mass-storage label `NOD_U575ZI`) shares RM0456, the memory map, and the
  Cortex-M33 with the STM32U585; the U585 adds AES, PKA, and OTFDEC. The oracle is named `stm32u575` after the silicon
  that gives the results; a U585 board would be an oracle of its own.
- The oracle runs from SRAM. It never writes flash or option bytes, refuses a board with TZEN = 1 or an RDP level
  other than 0, and halts the core at reset before the flash image runs.
- The probe is probe-rs on the STLINK-V3E, under `./x hw` and its lock `fw-probe`. The oracle uses a probe-rs
  session, so the capture board's SWD driver (`hardware/fw/`) can open it instead later.

## A case on the board
- The debugger writes the case's state, steps once with halting debug, and reads the result: the core, FP, and
  special registers over DCRSR, the windows over the memory access port. No guest code runs but the instruction and,
  stepped from the oracle's own area before it, the setup instructions for the state the debugger can't write: an
  LDREX for an open monitor, an SEV for the event register.
- Each case starts from a fully defined state: every register, the windows, fixed clocks, no interrupt or timer
  running, the caches in a fixed state. The silicon is deterministic from such a state, so two steps that differ are
  the oracle's defect, never a result.
- The MPU confines the case to the windows (the background region off, MemManage on, the regions with the default
  map's attributes). An access outside them faults, and the call fails: the plan or the layout has a defect. Stores
  into the system control space pass the MPU; the oracle reads back the MPU and SCB setup after each case and resets
  the core when a case changed it.
- `record` is incremental: it steps only inputs that have no result, so a plan edit costs seconds; a full run, an
  estimated 10 to 30 minutes, follows a change of the oracle's setup.

## Features
Proposed; each design note may split or merge them.

| # | Feature | Oracle tests | Status |
|---|---|---|---|
| 1 | [Spikes](spikes.md): the board's identity (CPUID and ID registers against the U585's), its behavior with TZEN = 0 (items 1 and 6), the cost of a case over the STLINK-V3E, and the MPU confinement | the spike reports | in progress |
| 2 | The layout and the plan: the windows in the U575's SRAM, every access of every case inside them (today's 94 `-platform` cases: immediate offsets past SRAM4); QEMU goes | Unicorn's access lists show no access outside the windows | proposed |
| 3 | The hardware oracle: `record --oracle stm32u575`, `results/<class>.txt`, `expect` from hardware alone; Unicorn, the rulings, and `disagreements/` go; every vector regenerated on the board | the board | proposed |
| 4 | The format-2 files as inputs, results, and expected files, recorded on the board | the board | proposed |
| 5 | The capture-queue items the vectors don't answer: 8 and 9 without a debugger (a capture image in flash), and the rest of 1, 4, 5, 6, 10, 11, and 23 | the board | proposed |

## Risks
- The cost per case is an estimate from round trips, not a measurement (feature 1). Far above it, an on-chip runner
  comes back as a candidate, with the numbers.
- TZEN = 0 behaving as a core without the Security Extension is the reading of
  [tzen0.md](../../hardware/cortex-m33/ref/tzen0.md), not a capture; feature 1 checks it first, since the setup of
  Non-secure state depends on it.
- The format-2 classes have no plan rows today (tests/vectors/README.md:31); feature 4 may need plan work for the FP
  and stack-limit encodings.

## Decisions
The human's, 2026-12-06, each with its reason where one was given.
- The STM32U575 is the only oracle of the ISA vectors, and its result is the expected outcome of every input. Why:
  silicon is the ground truth the emulators only approximate.
- The NUCLEO-U575ZI-Q stands in, named `stm32u575`. Why: each result names the silicon that gave it.
- The on-board STLINK-V3E through probe-rs, behind a probe-rs session. Why: the board is attached now, and the capture
  board plugs in later without changing the oracle.
- The debugger steps each case; no guest harness. Why: simplest, and the result of a halting step is unambiguous;
  the measured cost decides whether an on-chip runner comes back.
- `record` steps only inputs without a result. Why: a plan edit then costs seconds on the board.
- Each case runs twice from a fully defined state; a difference fails `record`. Why: the MCU is deterministic, so a
  difference is the oracle's defect.
- The MPU confines each case to the windows; the plan and the layout keep every access inside them. Why: an access
  outside tests the memory map, which belongs to the SoC tests, not the ISA vectors; the MPU also stops stray stores
  into RCC, FLASH, and GTZC.
- No untested reasons: `-disagree`, `-unpredictable`, `-unexpected`, `-platform`, and `-unstable` go. Why: hardware
  decides each of those cases, and the last two are defects to fix.
- Hardware results in `results/<class>.txt` directly. Why: a single source.
- Unicorn, QEMU, the rulings, and `disagreements/` go, and no emulator oracle is scored or kept. Why: unused once
  hardware decides; git history keeps them.
- The windows may use any SRAM of the U575. Why: QEMU's AN521 no longer constrains the layout.
- Scope: the vectors, the format-2 files, and the ISA items of the capture queue (1, 4, 5, 6, 8, 9, 10, 11, 23); the
  peripheral and timing captures wait for a milestone of their own.
- Items 8 and 9 use a capture image in flash; option bytes are never written. Why: they need a power-on reset
  without a debugger.
- The Arm FVP stays out until Arm answers the support case on its license (EULA for Arm Software Development Tools,
  LES-PRE-21260 v12.5, clauses 3.2(b), 3.1(e), and 7.1, and the MDK-Community supplementary terms); testing.md's
  reason follows those clauses.
- Setup instructions, stepped from the oracle's own area, set the state the debugger can't write: the monitor and
  the event register (DDI0553 rB.z §B13.4.1 p.325). Why: 876 inputs have an open monitor and the `wfe` class needs
  the event register set.
- A value read on the board is cited as `[NUCLEO-U575ZI-Q, DBGMCU_IDCODE <value>, <report path>]`. Why: only
  manifest documents are citations so far, and a U585 note names the U575 silicon a value was read on.
