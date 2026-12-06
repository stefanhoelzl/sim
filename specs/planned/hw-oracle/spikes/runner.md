# Spike report: the runner

Status: a spike's report for [feature 2](../oracle.md#spike-first), measured on ab7f467fd with the spike code
uncommitted (`target/spikes/hw-oracle-runner/`), on the attached NUCLEO-U575ZI-Q (DBGMCU_IDCODE 0x2001_6482) through
its STLINK-V3E at 24 000 kHz SWD, on a shared host (load average 13 to 15).

## Question
What does a run cost with a runner in SRAM2 and the debugger's halting step, against under 2 ms per run (above 5 ms:
back to the human)? Which core clock? What does closing the runner's area and the batch to the case cost? Does the
runner restore a case that leaves nPRIV, PSP, or a changed MPU? Does a stepped WFI retire? And how does every class on
the board compare with today's `expected/`?

## What was built
- **The inputs on the new layout.** A scratch copy of the tree (`git archive` of HEAD) with
  [layout.md](../layout.md)'s constants in `oracle::layout` and in the ISA tests' copy (isa/main.rs:50-55), its
  `inputs` run without an oracle. The ids and instructions are the same as today's, 64 305 inputs in 218 classes.
- **The runner** (`runner/`, `thumbv8m.main-none-eabihf`, no dependencies, 12 KB) at 0x2003_0000, written by the
  debugger, started at its entry, never flashed:
  - A gate (the first 1 KiB): the vector table, the NMI stub, the trampoline, the launch record. It stays open to the
    case. The rest of SRAM2 and the batch in SRAM3 are MPU regions the runner closes itself.
  - Per run, it makes the windows the baseline from a shadow copy in SRAM3. The shadow is built only when the pattern
    (4 074 changes over all inputs) or the code region changes. It then writes the instruction and a BKPT at the pc,
    and sets the code window's MPU regions: read-write over the run's code region, read-only around it.
  - The trampoline, in the gate, then does the rest:
    - writes the run's id to DCRDR;
    - clears the RLAR of the area's and the batch's regions;
    - sets the monitor with its own LDREX (CLREX otherwise);
    - sets PSP, BASEPRI, PRIMASK, FAULTMASK, APSR (GE included), MSP, and CONTROL;
    - loads R0 to R12 and LR, and branches to the case's pc with an `ldr pc` from the gate.
  - No exception lies between the LDREX and the step: exception entry and return clear the monitor
    [DDI0553 rB.z p.1974] [DDI0553 rB.z §B7 p.272 RHRHC].
- **The debugger, per run:**
  1. One 12-byte read of DHCSR to DCRDR, which gives the halt and the run's id.
  2. The instruction written at the pc. The xPSR is written only where the IT bits are set (5 % of runs).
  3. The halting step (DHCSR.C_STEP, C_MASKINTS).
  4. For a class that stores: SP read (DCRSR, then one 12-byte read), then the 0x24 bytes under SP.
  5. ICSR.PENDNMISET, and the resume.
- **The collect is an NMI.** Its stacking saves the pc and the xPSR (the IT bits included), and frees R0 to R3 and
  R12 without a debugger register access.
  - The NMI stub in the gate reopens the closed regions.
  - The runner then reads R4 to R11, MSP, PSP, CONTROL, and the masks. It compares the windows with the shadow
    (excluding the 0x20 bytes of the NMI's frame, which the debugger read), restores the changed bytes, checks the
    MPU and SCB setup, appends the outcome, and returns to Thread mode on its own stack.
  - Only changed registers and bytes go into the outcome: 25 B per run on average.
- **A fault or an SVC** ends the step on the handler's first instruction. The NMI preempts it, reopens the regions,
  and returns into it. The handler records IPSR, CFSR, HFSR, MMFAR, and BFAR, and returns to Thread mode with a frame
  of its own.
- **An SP outside the windows after the step:**
  - On a class that stores, the debugger moves the current SP into the gate's scratch and puts the case's SP in a
    mailbox (656 runs).
  - On another class, the NMI's stacking faults (MSTKERR, STKERR, or STKOF after `msr msplim`). The runner reports
    "redo", and the host runs the input again on that path.
- **The host** (`host/`, probe-rs 0.32.0, the format crate of the scratch copy) does the batches of 128 inputs, the
  results, and the board's `expected/` files. The guard (TZEN, RDP), the halt at reset, and the release are
  [the board spike](board.md)'s. No flash, option byte, or FLASH register is written.

## Numbers
**The time per run** (each input twice with PRIMASK and FAULTMASK 0, twice more with its own masks where the first
completed):

| | add-immediate | strb-immediate |
|---|---|---|
| Inputs, runs | 736, 2576 | 431, 1364 |
| Per input | 8.7 ms | 9.8 ms |
| Per run | 2.48 ms | 3.11 ms |
| Halt polls (the runner's time on the chip) | 1.64 ms (9.1 reads) | 1.65 ms (9.1 reads) |
| Instruction write | 0.22 ms | 0.23 ms |
| xPSR write (IT bits only) | 0.01 ms | 0.02 ms |
| Step | 0.16 ms | 0.17 ms |
| SP read, frame read | none | 0.34 ms, 0.23 ms |
| NMI pend and resume | 0.31 ms | 0.31 ms |
| Batch write, outcome read | 0.09 ms | 0.10 ms |
| Runner cycles: prepare, compare, setup check | 9 390, 36 997, 835 | 9 260, 37 291, 834 |

- **All classes:** 64 305 inputs, 219 932 runs in 583 s, 2.65 ms per run and 9.1 ms per input. No pair of runs
  differs.
- **The chip's time is the larger part.** Per run, the runner spends about 48 000 cycles, 1.5 ms at 32 MHz. Most of
  it is the compare of 28 KiB of windows (the code region, the data window, and the stack window) at 5 cycles per
  word, an LDM loop against the shadow. The USB transactions are 0.8 ms per run, and 1.4 ms for a class that stores.
- **Earlier forms** (the same results each time):
  - Each byte's pattern computed: 15 ms per run.
  - `bcmp` against the shadow: 3.9 ms per run.
  - SP read in every class: about 0.35 ms per run more.
- **The code window read-only to the case** (an option, as in the simulator's model, isa/main.rs): the code region
  needs no compare. The compare drops to 26 600 cycles, and add-immediate to 2.15 ms per run. A store into the code
  window then raises a MemManage. No board outcome of any class writes into the code window, and the sweep's
  count of stores outside the regions is 0.

**The core clock: 32 MHz** (PLL1 from MSIS 4 MHz, N 64, R 8; voltage range 1; no booster), and why:
- FLASH_ACR stays unwritten, so its LATENCY stays 0. LATENCY 0 allows at most 32 MHz in range 1
  [RM0456 r7 §7.3.3 Table 54 p.295].
- 160 MHz needs LATENCY 4 and the booster [RM0456 r7 §10.5.4 pp.410-411]. Its cycle counts give an estimate:
  0.3 ms of chip time per run, about 1.15 ms per run for add-immediate and 1.75 ms for strb-immediate. A full run
  would take about 5 minutes.
- The core never reads flash after the runner raises the clock. The reset at the end brings the reset clock back
  before the flash image runs.

**Closing the area and the batch:**
- **The runner's MPU regions, closed by the runner itself:** no debugger transaction, and no cycles measured beside
  the noise.
  - The vector reads use the system address map, not the MPU [DDI0553 rB.z §B10.1 p.282 RHBBJ].
  - The NMI stub runs from the gate, which stays open.
  - HFNMIENA must stay 1: with 0, a case with FAULTMASK 1 would run without the MPU [DDI0553 rB.z p.282 RRHSF].
  - Escapes, all precise MemManages with MMFAR the address, and the run goes on: a store into the area (0x2003_1000),
    into the batch (0x2004_0100), and into the code window outside the region (0x2000_0010).
  - What stays open: a load from the gate completes. The setup check doesn't cover the gate's bytes.
- **Regions the debugger turns off and on:** 2 block writes, 0.34 ms per run.
- **A DWT watchpoint:**
  - It matches exception stacking, and possibly the vector reads (IMPLEMENTATION DEFINED)
    [DDI0553 rB.z §B14.2.2 p.359 RPGJB] [DDI0553 rB.z §B14.2.6 p.369 RFRWG].
  - It only reports an access after it happened.
  - Set by the runner, it costs no transaction either. It wasn't built.

**The restore:**
- Without a reset, both runs the same, and the next case normal:
  - a case that leaves nPRIV, CONTROL.SPSEL, a PSP of 0x2001_0000, or a wild SP of 0x4C17_E2AC;
  - FAULTMASK 1 (cleared by a write of 0, which always takes effect [DDI0553 rB.z §C2.4.126 p.763]);
  - a raised MSPLIM or PSPLIM (zeroed before the runner uses its stack).
- A store of 0 to MPU_CTRL: the runner's check finds it, writes the setup again, and flags the run. Both runs are
  the same.
- A store to VTOR: the NMI's vector comes from the case's table, and the core locks up (DHCSR 0x0008_0009). The host
  finds it by the 300 ms timeout, resets, loads the runner again, and goes on with the next input. In the sweep, all
  23 runs lost this way were of one cause, `msr msplim` before the runner zeroed the limits; after the fix, no run
  is lost.

**WFI:** a stepped WFI retires on this core.
- The step halts with S_HALT, S_RETIRE_ST, no S_SLEEP (DHCSR 0x0503_000F), and the pc 2 on, privileged and
  unprivileged [NUCLEO-U575ZI-Q, DBGMCU_IDCODE 0x2001_6482, runner.md].
- DDI0553 leaves it IMPLEMENTATION DEFINED [DDI0553 rB.z §B13.4.2 p.327 RTHTG].
- No run of any class stepped without a halt. `wfi` can be recorded.

**Every class against today:**
- The comparison runs the simulator's ISA-test machinery (isa/main.rs `parse`, `translator`, `verdict`) in the
  scratch copy, with the new layout, against the board's outcomes. The simulator passes today's `expected/`, so it
  stands for today's outcomes on the new addresses.
- An altered board outcome fails it, as a control.
- All inputs and both mask sets ran; there is no sample.

| Today's line | Inputs | The simulator agrees with the board | Differs |
|---|---|---|---|
| an outcome both oracles gave | 63 637 | 63 629 | 8 |
| ruled | 421 | 421 | 0 |
| `-unpredictable` | 127 | 127 | 0 |
| `-platform` | 94 | 94 | 0 |
| `-unexpected` | 17 | 17 | 0 |
| `-disagree` | 9 | 9 | 0 |
| total | 64 305 | 64 297 | 8 |

- The 8 differences are all of `nocp`: `T1 000`, `004`, `01a` to `01e`, and `it-run-1`, `ec00 0000` and
  `ec01 xxxx`. These are coprocessor-space encodings with coprocessor 0 and P, U, W all 0.
  - The board raises UNDEFINSTR (UsageFault, CFSR.UNDEFINSTR).
  - Unicorn, QEMU, today's `expected/`, and the simulator give NOCP.
- The 668 newly decided outcomes (ruled and `-reason`) are all what the simulator already does. The classes with
  most of them are the stores' immediate forms (strb, strh: 59 each; str: 54), `pld-pldw-immediate` 53, `bkpt` 40,
  and `pld-pldw-register` 34.
- No case escaped the windows, none locked up, and none left the MPU or SCB setup changed. The 94 `-platform` inputs
  stay inside the new stack window.

## Verdict
- **Above the 2 ms target, under 5 ms.** At 32 MHz a run costs 2.48 ms (add-immediate) and 3.11 ms
  (strb-immediate). Over all classes it is 2.65 ms per run, 9.7 minutes for a full run against the milestone's
  under 8.
- **Two levers bring it under 2 ms:**
  - 160 MHz, which needs FLASH_ACR.LATENCY written to 4 (a FLASH register, which this brief forbids): about
    1.15 ms and 1.75 ms per run, a full run of about 5 minutes.
  - The code window read-only to the case: 2.15 ms per run for add-immediate at 32 MHz, and a fully confined code
    window.
- **The design holds without the debugger's register reads.** These change the note's "A run on the board":
  - The collect is an NMI the debugger pends. A collect entry the debugger resumes into has no free register: every
    register is the case's.
  - The runner reads DFSR itself.
  - The debugger reads SP and the bytes under it only for classes that store, or where the runner asks for it.
- **Closing:** the runner's own MPU regions, with the gate open, at no cost.
- **Resets:** none for nPRIV, PSP, masks, limits, or MPU_CTRL. A reset only for VTOR, found by a timeout.
- **`wfi` can be recorded.**
- **The ISA tests on the board's outcomes need one model change:** 8 inputs of `nocp` (UNDEFINSTR for coprocessor 0
  with P = U = W = 0). The other 64 297 already match, the 668 newly decided ones among them.

## First divergence
`nocp T1 000`, `ec00 0000`: the board raises UNDEFINSTR, today's `expected/` (Unicorn and QEMU agreeing) and the
simulator raise NOCP.

## The DebugMonitor step, after the human's decisions
Measured on 06ac39077 with the same uncommitted spike code, changed for the human's decisions (one run per case,
`--verify` twice, 160 MHz, the code window read-only, only the data and stack windows compared). Host load average
6 to 9.

### Question
Does the DebugMonitor step (DEMCR.MON_STEP, halting debug off) give the same outcomes as the halting step? Which
inputs must stay with the debugger? What does switching C_DEBUGEN between the two kinds of batch cost, and how long
does a full run take at 160 MHz?

### What was built
- **160 MHz.** PLL1 from MSIS 4 MHz (N 80, R 2), voltage range 1 with the booster, FLASH_ACR.LATENCY 4 written and
  read back before the switch [RM0456 r7 §7.3.3 Table 54 p.295] [RM0456 r7 §10.5.4 pp.410-411]. FLASH_ACR's LATENCY
  is the only FLASH write. The vector table moved to the area's start (vector reads use the system map), and the
  gate's stubs reopen the area and clear MON_STEP and MON_PEND for every exception the case can take.
- **A DebugMonitor run.** The runner writes the case's exception frame under its SP and pends DebugMonitor
  (MON_PEND, priority 0). The handler sets BASEPRI, nPRIV, MSP, PSP, and R4 to R11, closes the area, and sets
  MON_STEP. The exception return, from the gate, enters the case. After one instruction the step's DebugMonitor
  exception collects it, as the NMI does.
- **A DebugMonitor batch.** The host writes the batch, clears C_DEBUGEN, and polls the header until the runner marks
  it done. It then halts the core with C_DEBUGEN set and reads the outcomes.
- **Redo.** The DebugMonitor step's exception can fail to reach the runner:
  - its stacking faults, because SP left the windows;
  - the case set PRIMASK and ran on to a later fault (stacked pc past the case's);
  - the case blocks it for good: the batch times out.
  
  Each of these comes back as "redo", and the host runs the input with the debugger.
- **`--equiv`** runs every input's run with masks 0 by both steps and compares the outcomes. `--verify` runs every
  input twice.

### Numbers
**The DebugMonitor step against the halting step.** The `--equiv` comparison over all 218 classes and all 64 305
inputs found three causes of difference.
- **The launch frame.** It lies in the 0x24 bytes under the case's SP during the step: a load from there reads the
  frame, and a store there is lost under the collect's frame. 214 inputs differed, all in load and store classes:
  `stmdb-stmfd` 145, `ldmdb-ldmea` 30, `stm-stmia-stmea` 8, `strb-register` 7, `strh-register` 7, `str-register` 4,
  and 1 or 2 in eight more.
- **The monitor.** Exception return clears it [DDI0553 rB.z §B7 p.272 RHRHC], so every `strex` with an open monitor
  differed: 123 inputs.
- **A mask the case sets.** PRIMASK or FAULTMASK raises the execution priority to 0 or -1, so the step's
  DebugMonitor (priority 0, the highest a configurable exception gets) is never taken. The case runs on: `msr`
  PRIMASK and FAULTMASK, and `cps`. Some MSRs to MSP, PSP, MSPLIM, and PSPLIM never return either; their cause
  wasn't pinned down.

With the host's route below and the redo, every one of these went to the debugger. In the 14 classes that differed,
DebugMonitor and debugger then agree on every input. The probe cases agree too: BKPT (a DebugMonitor exception with
halting debug off, DFSR.BKPT), SVC, WFE, WFI (it retires, as under halting), `b .`, nPRIV, PSP, the escapes, and an
MPU_CTRL store. The same holds for `bkpt`, `svc`, `wfe`, `udf`, `undefined`, `nop`, `sev`, `yield`, and `ldrex` in
full. There is no `wfi` class in today's inputs.

**The inputs that stay with the debugger**, routed by the host before the run (2 706 of 64 305):
- an open monitor;
- `msr` to PRIMASK, FAULTMASK, MSP, PSP, MSPLIM, or PSPLIM;
- CPSID;
- a load or store with SP as its base, or with a base register holding an address in the stack window (16-bit
  0x9xxx, PUSH, POP, low-register bases; 32-bit 0xE8, 0xE9, 0xF8, 0xF9 with Rn SP or in the stack window).

The redo catches the rest without a rule: SP left the windows, and 24 SP writes (`mov`, `ldr`, `ldrt` into SP)
whose DebugMonitor never returns, by a timeout and a reset. BKPT needs no route, since its outcome is the same.

**A full run at 160 MHz** (`run --route all`): 64 305 inputs in 140.5 s, and 164.4 s a second time.
- DebugMonitor: 61 599 runs, 27.9 s, about 0.45 ms per run of chip time.
- The debugger: 2 920 runs with masks 0 and 45 699 masked runs, 48 619 in all at about 1.6 ms per run. They are the
  larger part.
- Switching C_DEBUGEN: 0.67 ms per DebugMonitor batch of up to 1024 inputs (a DHCSR write, then the halt with its
  poll), 0.17 s per full run.
- Runner cycles per collected run: compare 26 800 (the data and stack windows), prepare 34 000.
- No run lost, and no pair differed.

**`--verify`** on 20 inputs of every class (4 360 inputs, each twice): no difference, 20.8 s.

**Against the simulator**: the board's outcomes of the full run, on the same machinery as above, differ only in the
8 `nocp` inputs.

### Verdict
- **Go.** Both steps give the same outcome wherever both apply, once the host routes the inputs above to the
  debugger. A full run takes 2.3 to 2.7 minutes at 160 MHz, under 3.
- **The DebugMonitor step has limits** the human's decision didn't list:
  - it can't hold an open monitor;
  - it can't keep the bytes under SP, where the launch frame lies;
  - it can't step a case that sets PRIMASK or FAULTMASK.
  
  The route and the redo make the debugger take those, so feature 2 needs them.
- **Most of a full run is now the debugger's masked runs** (45 699 at 1.6 ms). A full run could drop under 1.5
  minutes in either of two ways:
  - step a masked run with DebugMonitor at a priority above the masks, which isn't possible: FAULTMASK -1 blocks it;
  - drop the masked run where the case's masks can't change the outcome, which is a plan question for the human.

### First divergence
`stmdb-stmfd`, the first of the 214 launch-frame differences: a store just under SP, lost under the collect's frame
in the DebugMonitor run. Routed to the debugger, none remain.
