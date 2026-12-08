# Milestone: the hardware oracle, the ISA vectors from silicon

Status: done, merged into main with the human's approval (2026-12-08); agreed by the human (2026-12-06),
whose interview set its decisions. Builds on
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
- `./x vectors record` (under `./x hw`, [feature 2](oracle.md)) steps a class's inputs on the board
  that have no result yet, each from a fully defined state, and writes `tests/vectors/results/<class>.txt`; a
  difference under `--verify`, which runs every input twice, or an access outside the windows fails the call with
  the case's id;
- `./x vectors expect` writes `tests/vectors/expected/<class>.txt` from the inputs and the hardware results alone,
  an outcome for every input, and fails with the ids of inputs that have no result;
- the windows lie in the STM32U575's SRAM and every case's accesses stay inside them;
- Unicorn, QEMU, the rulings, and `disagreements/` are gone; every vector is regenerated on the board;
- the capture-queue items 1, 4, 5, 6, 9, 10, and 11 are answered from the board
  ([capture queue](../../hardware/capture-queue.md));
- `./x gate` passes on the tip.

Out of scope: the peripheral and timing captures of the capture queue (TIM, GPDMA, RCC, ICACHE, cycle costs, USART),
which need a capture design of their own; the capture board; an emulator oracle of any kind.

## The board
- The NUCLEO-U575ZI-Q (USB `0483:374e`, mass-storage label `NOD_U575ZI`) shares RM0456, the memory map, and the
  Cortex-M33 with the STM32U585; the U585 adds AES, PKA, and OTFDEC. The oracle is named `stm32u575` after the silicon
  that gives the results; a U585 board would be an oracle of its own.
- The oracle runs from SRAM. It never writes flash, option bytes, or a FLASH register but FLASH_ACR's LATENCY, the read
  wait states the core clock needs (volatile, reset with the chip), refuses a board with TZEN = 1 or an RDP level
  other than 0, and halts the core at reset before the flash image runs.
- The probe is probe-rs on the STLINK-V3E, under `./x hw` and its lock `fw-probe`. The oracle uses a probe-rs
  session, so the capture board's SWD driver (`hardware/fw/`) can open it instead later.

## A case on the board
- A runner in the oracle's own area in SRAM2 fills the windows from the pattern, loads the case's registers, and
  keeps only the outcome, compared on the chip. A run with PRIMASK and FAULTMASK 0 the runner steps itself with the
  DebugMonitor step (DEMCR.MON_STEP), without the debugger. A run with either set, which blocks that step
  ([the stop spike](../vector-pipeline/spikes/stop.md)), stops at a BKPT at the case's address, and the debugger
  steps it once with halting debug, which masks don't block. The host moves inputs and outcomes in batches
  ([the cost spike](spikes/cost.md): 370 ms per input when the debugger moves every byte; [the runner
  spike](spikes/runner.md): 2.65 ms per run at 32 MHz with the debugger stepping every run).
- The code window is read-only to the case, as the simulator maps it: a store into it is an escape, and the runner
  compares only the data and stack windows.
- The runner sets the state the debugger can't write: an LDREX of its own for a monitor in Exclusive state.
- Each case starts from a fully defined state: every register, the windows, a fixed clock, no interrupt or timer
  running, the caches in a fixed state. The silicon is deterministic from such a state (no run of 219 932 differed,
  [the runner spike](spikes/runner.md)), so `record --verify` steps every input twice, and two that differ are the
  oracle's defect, never a result.
- The MPU confines the case to the windows (the background region off, MemManage on, the regions with the default
  map's attributes). An access outside them faults, and the call fails: the plan or the layout has a defect. Stores
  into the system control space pass the MPU; the runner reads back the MPU and SCB setup after each case, and the
  oracle resets the core when a case changed it. The runner's own handlers take a fault or an SVC
  ([feature 2](oracle.md)).
- After each step the oracle checks for the lockup address 0xEFFF_FFFE in the pc: a halting step ends a lockup, so
  DHCSR.S_LOCKUP reads 0 (DDI0553 rB.z §D1.2.39 p.1534).
- `record` is incremental: it steps only inputs without a result line of their hash, so a plan edit costs seconds. A
  full run follows a change of the oracle's setup: about a minute at 160 MHz, bound by the debugger's steps of the
  masked runs (about 45 000 inputs).

## Features
Proposed; each design note may split or merge them.

| # | Feature | Oracle tests | Status |
|---|---|---|---|
| 1 | [Spikes](spikes.md): the board's identity (CPUID and ID registers against the U585's), its behavior with TZEN = 0 (items 1 and 6), the cost of a case over the STLINK-V3E, and the MPU confinement | the spike reports | done (gate passed on 834a57881) |
| 2 | The hardware oracle on [the new layout](layout.md), after a spike of the runner (target: under 2 ms per run): the windows in SRAM1, every access of every case inside them (today's 94 `-platform` cases: SP-based offsets past SRAM4); `record --oracle stm32u575`, `results/<class>.txt`, `expect` from hardware alone; Unicorn, QEMU, the rulings, and `disagreements/` go; every vector regenerated on the board | the board; the plan's headroom test | done (gate passed on 69198874e's tree, 67442a300) |
| 3a | [Typed fields](typed-fields.md) ([the table](typed-fields-table.md)): each field of an `#[encoding]` pattern carries a type the ISA defines, with its role; fields join bits across the encoding | the rules' fields and value classes; `inputs/` byte-identical | done (gate passed on b227b19f1's tree, 2666df517) |
| 3b | [The translator's facts](facts.md): per word the access, a preload, a pc-relative operand, an SP write, the monitor, and the implicit state read, declared beside emit and checked by experiment in a test | the rules' roles and state; `inputs/` byte-identical | done (gate passed on 27a29b1b5's tree, ab89b9882) |
| 3c1 | [The plan's columns](plan-columns.md) from 3a's fields, 3b's facts, and hints of test design; the rules keep only which words stand | `inputs/` byte-identical but for accepted differences | done (gate passed on f7af10cdb's tree, 88c882a0e) |
| 3c2 | [The plan from the decoder](plan-from-decoder.md): which words stand by the verdict, the UNPREDICTABLE edges by probing, decoder names, the comparison, the deletions, every class recorded again on the board | the board; the comparison | done (gate passed on 09bd6e122's tree, ee690f934) |
| 4 | [The UNPREDICTABLE table against silicon](item4.md): every value class a field forbids, for every encoding, and the should-be fields of the decode tables at their other value, as rows of the new plan; a misaligned STREX with the monitor in Exclusive state (item 10); the WFI route by decode; items 4, 5, and 10 marked answered | the board | done (gate passed on eaa46e140's tree, e7a77ef47) |

## Measured
Feature 1 (`tools/session-timing.py` from the milestone's start): the lead 1.5 h of wall time, the
agents 1.7 h in all: the author 1.2 h, the verification and others 0.3 h, the two reads 0.2 h (12 % of agent time).
Feature 2 (from feature 1's end): the lead 4.9 h of wall time, the agents 4.8 h in all: the author 4.3 h (spikes, build,
and the board's runs), the three reads 0.5 h (10 % of agent time). A full `record --all --verify` takes 905 s.
Feature 3a (from feature 2's end, with the planning of feature 3 and 4): the lead 4.0 h of wall time, the agents
3.2 h in all, the three reads 0.4 h (13 % of agent time); the decoder's share of `./x bench` falls 0.73 %.
Feature 3b: the lead 11.1 h of wall time, most of it a night between the human's answers; the agents 0.4 h of model
time, the two reads 0.2 h of their wall time; the translator's share of `./x bench` rises 0.52 % (accepted).
Feature 3c1 (with 3c's planning): the lead 4.1 h of wall time, the agents 1.7 h, the two reads 0.3 h (18 % of
agent time, over the 15 % target); twelve classes recorded again on the board in 44 s.
Feature 3c2: the lead 1.8 h of wall time, the agents 2.0 h, the read 0.2 h (10 % of agent time); every class recorded
again in 884 s with `--verify`, no model change.
Feature 4: the lead 3.9 h of wall time, the author 1.8 h, the board verifier 0.7 h, the four reads 0.4 h (16 % of
agent time); 3 692 rows recorded in 53 s with `--verify`, 668 differing from the TRM, all re-measured as silicon facts.

## Risks
- The runner's cost is an estimate from the cost spike's transaction times; feature 2's spike measures it.
- A slow HCLK breaks the probe's memory access at 24 MHz SWD ([the board spike](spikes/board.md)); the runner's clock
  never goes below the reset clock.
- Two stepping mechanisms: a run must give the same outcome under either. The host routes to the debugger the
  unmasked inputs the DebugMonitor step can't take ([the runner spike](spikes/runner.md)); a missed one would give a
  wrong outcome, which `record --verify` finds by running each unmasked input on both mechanisms.

## Decisions
The human's, 2026-12-06, each with its reason where one was given.
- The STM32U575 is the only oracle of the ISA vectors, and its result is the expected outcome of every input. Why:
  silicon is the ground truth the emulators only approximate.
- The NUCLEO-U575ZI-Q stands in, named `stm32u575`. Why: each result names the silicon that gave it.
- The on-board STLINK-V3E through probe-rs, behind a probe-rs session. Why: the board is attached now, and the capture
  board plugs in later without changing the oracle.
- A runner on the chip fills and compares the windows, and the debugger steps the instruction with halting debug.
  Why: debugger stepping alone costs 370 ms per input, 6.6 hours a run ([the cost spike](spikes/cost.md)); the
  halting step keeps the stop that masks can't block, which the guest harness of vector-pipeline lacked (the human,
  2026-12-06, after feature 1).
- `record` steps only inputs without a result line of their hash. Why: a plan edit then costs seconds on the board,
  and a changed input keeps no stale result (the human, 2026-12-06, feature 2's design read).
- Each case runs once from a fully defined state; `record --verify` runs every run twice, an unmasked one on both
  stepping mechanisms, and a difference fails it. Why: the MCU is deterministic, and no run of 219 932 differed; a
  second run of every case halves a record; the check on both mechanisms finds a gap in the routing (the human,
  2026-12-06, after the runner spikes).
- The runner steps the runs with PRIMASK and FAULTMASK 0 itself (DebugMonitor), the debugger only the masked ones;
  the core runs at 160 MHz, FLASH_ACR.LATENCY its one FLASH write; the code window is read-only to the case. Why: the
  debugger's USB round trips and the runner's compare of 28 KB were the cost of a run (the human, 2026-12-06, after
  the runner spike).
- The MPU confines each case to the windows; the plan and the layout keep every access inside them. Why: an access
  outside tests the memory map, which belongs to the SoC tests, not the ISA vectors; the MPU also stops stray stores
  into RCC, FLASH, and GTZC.
- No untested reasons: `-disagree`, `-unpredictable`, `-unexpected`, `-platform`, and `-unstable` go. Why: hardware
  decides each of those cases, and the last two are defects to fix.
- Hardware results in `results/<class>.txt` directly. Why: a single source.
- Unicorn, QEMU, the rulings, and `disagreements/` go, and no emulator oracle is scored or kept. Why: unused once
  hardware decides; git history keeps them.
- The windows may use any SRAM of the U575. Why: QEMU's AN521 no longer constrains the layout.
- The layout moves in the feature that brings the hardware oracle, and Unicorn and QEMU go in the same commit. Why:
  keeping an emulator working on the new layout for one feature is work for a mechanism the milestone deletes (the
  human, 2026-12-06, feature 2's design read).
- Scope: the vectors and the ISA items of the capture queue (1, 4, 5, 6, 9, 10, 11); the peripheral and timing
  captures, and the characterization of the core's system blocks (item 8 among it), wait for a milestone of their own.
  Why: their registers decide no instruction's result (the human, 2026-12-06, after feature 1).
- The format-2 files (`thumb/fp_*.json`, `thumb/stkof.json`) and item 23 leave the milestone for the backlog's
  `A-thumb-fp-move` and `A-stack-limit-check`, which bring their classes into the pipeline and record them on the
  board. Why: the simulator has no FPU and no stack-limit check yet, and the format, the plan, and the runner hold no
  FP state and no limits, so their expected outcomes would test nothing (the human, 2026-12-06, before feature 3).
- The plan takes the ISA from the decoder, and the board checks it; the rules shrink to test selection. Why: with
  silicon as the oracle, a second description of the ISA no longer decides outcomes, and the board catches a wrong
  decode (the human, 2026-12-06, before feature 3).
- Feature 3 splits into 3a, 3b, and 3c; each of 3a and 3b leaves `inputs/` byte-identical. The `#[encoding]` syntax is
  public API. Field types carry roles, and a type defines its test values; implicit state is declared in the facts.
  Inputs become a function of the decoder, and each change of them stays the human's. Why: the design read found the
  feature too large and its facts without a source (the human, 2026-12-06).
- The implicit state a word reads is declared in its facts, and an experiment on the translator checks it in a test;
  the generator never runs the translator. Why: an experiment in the generator would tie the inputs to the JIT's
  host and couldn't reproduce the plan's state without special rules (the human, 2026-12-07, 3b's design read).
- Feature 3c splits into 3c1 (columns from fields, facts, and hints; inputs byte-identical) and 3c2 (standing, edges,
  names, deletions, the record). The ids take the decoder's field names; the UNPREDICTABLE edges come from probing the
  decoder's verdict. Why: the design read found the letter map without a home and the edges ISA semantics (the
  human, 2026-12-07).
- Feature 4 tests the whole UNPREDICTABLE table, every forbidden value of every field, against silicon; the
  should-be bits come from the decoder's fields (the human, 2026-12-06).
- BKPT runs on the runner with halting debug and DebugMonitor off, so it escalates as on a device with no debugger
  (DDI0553 rB.z §B13.4.1 RDVCR), and the oracle's self-test runs a BKPT inside the HardFault handler; items 9 and 11
  need no flash image. Why: C_DEBUGEN and MON_EN decide a BKPT's behavior, not the attached probe (the human,
  2026-12-06, feature 2's build).
- The Arm FVP stays out for good, also as a check of the vectors or a source of notes (testing.md, Limits). Why: Arm
  declined to interpret its EULA, and as the project reads clauses 3.2(b), 3.1(e), and 7.1 and the MDK-Community
  terms, a published simulator can't be developed with it (the human, 2026-12-07).
- Setup instructions, stepped from the oracle's own area, set the state the debugger can't write: an LDREX for a
  monitor in Exclusive state (DDI0553 rB.z §B13.4.1 p.325). Why: 876 inputs have it. The `wfe` class needs no SEV: a
  stepped WFE always retires on this core, an IMPLEMENTATION DEFINED choice (DDI0553 rB.z §B13.4.2 p.327 RTHTG, [the
  cost spike](spikes/cost.md)).
- A value read on the board is cited as `[NUCLEO-U575ZI-Q, DBGMCU_IDCODE <value>, <report path>]`. Why: only
  manifest documents are citations so far, and a U585 note names the U575 silicon a value was read on.
