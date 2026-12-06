# Spike report: the stop after one instruction

Status: a spike's report for [feature 1](../spikes.md), measured on 123f4611a.

## Question
How the guest harness stops after exactly one instruction: (a) traps at every next pc the inputs list, or (b) a QEMU
TCG plugin, with the DebugMonitor step on hardware. The note's rule: (a) where it has zero misses over every class,
else (b).

## What was built
All uncommitted, in the spike's worktree:
- **The list of (a)'s step 1** (`crates/sim-vectors/src/spike.rs`): the fall-through and, in an IT block, the chain to
  the block's end; the targets of B, BL, CBZ, CBNZ, BX, BLX, ADD and MOV to the pc, ADD SP plus register, LDR, LDRT,
  LDM, LDMDB, and POP of the pc, TBB, and TBH, loaded values from the memory pattern. It names every encoding the
  rules mark as writing the pc. Hooks in `generate.rs` record each case's run with masks 0 and its rerun with its own;
  `qemu.rs` reads the return address an exception stacked.
- **A guest harness** (`scratch/harness/start.S`, `harness.c`, built by `build.sh` with the Arm GNU toolchain of
  `./x tools`): it runs a class's cases from one file in one QEMU process. It places a case's blocks and instruction,
  and for (a) a 4-byte `B.W` trap at each listed pc; it enters the case by an exception return (which sets ITSTATE)
  and records where the case ended. Its landing stub is an SVC, a shortcut: the note's landing takes no exception.
- **The plugin of (b)** (`scratch/harness/plugin.c`, plugin API 7): the harness's exception return arms it, and at the
  first instruction after the case's it writes that pc to the harness and sets the pc to the landing stub
  (`qemu_plugin_set_pc`); an exception disarms it. A `B .` after the instruction ends QEMU's translation block.

## Numbers: is the next pc listed, and can a trap go there?
`SPIKE_DIR=$PWD/scratch/spike1 ./x vectors gen --class all --root scratch/spike1/root --jobs 14`, then
`uv run --no-project python -I scratch/analysis/spike1.py scratch/spike1/steps.txt`. Its vectors are byte-identical to
[the baseline](baseline.md)'s. 64 537 cases reach the oracles, 45 496 of them again with their own masks.

Where each oracle's step ended, against the list with 2-byte traps:

| Run | Oracle | Listed | Its own exception | Missed |
|---|---|---|---|---|
| masks 0 | QEMU | 60 917 | 3 467 | 153, all known QEMU bugs: PLDW 87 (pc 0), YIELD 66 (the step runs the next instruction) |
| masks 0 | Unicorn | 61 327 | 3 204 | 6: `undefined` T32 words that Unicorn runs as an A-profile BLX (immediate) and QEMU raises UNDEFINSTR on |
| own masks | both | 45 496 | 0 | 0 |

With 4-byte traps the IT chain spaces by 4, and 6 more YIELD cases in an IT block miss on QEMU.

Where a trap can't be placed, per case (RAM: today's 0x1010_0000 to 0x1040_0000, the vector table and harness below
it left out; windows: only the code, data, and stack windows):

| Trap size | Region | Cases with no place | Of which |
|---|---|---|---|
| 2 bytes | RAM | 218 | 217 with an address outside it; 1 ADD to the pc (`44e7`) whose target is its own address |
| 4 bytes | RAM | 271 | also 53 whose fall-through and target are 2 bytes apart (B 34, CBZ and CBNZ 19) |
| 2 bytes | windows | 400 | |
| 4 bytes | windows | 481 | |

By class (2 bytes, RAM): B 123 of 687, BL 57 of 66, MOV register 24 of 632, ADD register 7, LDR immediate 4, ADD SP
plus register 3. The addresses: far branch targets (0x0F10_xxxx to 0x1108_xxxx), 73 targets in the harness's area
below the code window, and MOV and ADD to the pc of register values (0x7FFE, 0x8000_xxxx, 0xFFFF_8000). Besides
these, in 53 cases Unicorn's trace stores over a listed trap: STRT, STR, STRB, and STRH with the pc as their base,
UNDEFINED in DDI0553 and on QEMU, which Unicorn performs. In 91 cases a literal load reads trap bytes, which the inputs
would list.

## Numbers: cases per second on QEMU
`scratch/harness/all2.sh traps-semi_bulk plugin-semi_bulk-term` runs every class's cases (dumped by the run above)
in one QEMU process per class, one process at a time, the two interleaved; `scratch/analysis/check.py` compares each
result with QEMU's single step of the same case. Load average 13 to 26. The table counts the 202 classes where both
reproduce every step: the end pc, or an exception stacked at it (INVSTATE after a BX to an even address, a fetch
fault at a far target), or, for traps in an IT block, a later trap of the chain, which maps back to the fall-through.
The baseline is today's whole `gen` on one thread, both oracles and the plan; the harness runs QEMU alone.

| Cases in the class | Classes | (a) traps | (b) plugin | (b) without the `B .` | Baseline |
|---|---|---|---|---|---|
| under 150 | 66 | 774 | 696 | 687 | 278 |
| 150 to 399 | 107 | 2 149 | 1 551 | 1 266 | 357 |
| 400 to 799 | 17 | 4 146 | 1 752 | 1 533 | 285 |
| 800 and more | 12 | 7 186 | 2 113 | 1 490 | 227 |
| all: 58 593 cases | 202 | 2 245 (26.0 s) | 1 473 (39.8 s) | 1 233 (47.5 s) | 300 (195.1 s) |

(a) skips its 271 cases with no place for a trap. A QEMU process starts in about 0.1 s, which bounds the small
classes. The plugin's per-instruction callback (it may set the pc) costs it about a third against traps. The other
16 classes: `cps` and `msr-register` lock QEMU up and `undefined` aborts it, on both, from the SVC landing; in 9 the
SVC landing fails after a case moves SP (ADD, SUB, MOV, and LDR to SP), and the plugin's harness stays broken for the
rest of the class where the traps' recovers; in `ldmdb-ldmea` an LDMDB of the pc from SP loads the harness's own
entry frame, which the exception return left below SP; in `tbb-tbh` a TBB on the pc reads its table from the trap
bytes; and in `yield` and `pld-pldw-register` QEMU's known bugs show differently through the gdbstub's
step and through the harness.

## Verdict
(a) has misses: 218 cases with nowhere to put a trap in today's RAM (400 in the windows alone), 6 unlisted pcs on
Unicorn, and 53 traps a store overwrites on Unicorn, beside the 153 known QEMU bugs. By the note's rule, **(b)**: the
plugin on QEMU. It runs 1 473 cases per second on QEMU, 4.9 times the baseline's whole `gen` (300) and two thirds of
(a)'s 2 245.

## Limits and open points for the human
- **Masked cases need a way back without an exception, for both.** 45 486 of the 64 311 vectors have PRIMASK or
  FAULTMASK 1, and 16 335 have FAULTMASK 1 with nPRIV 1. An exception from such a case can't be taken: the spike's SVC
  landing locks QEMU up (`Lockup: can't escalate`, the `cps` and `msr-register` classes abort), and an unprivileged
  stub can't clear FAULTMASK. The plugin can't write the special registers either: QEMU's `arm_gdb_set_m_systemreg`
  does nothing (target/arm/gdbstub.c:419-422). Cases that load or add to SP break the SVC landing too (its frame
  goes to the new SP). A Non-secure case on QEMU returns through the Secure HardFault ([the layout](layout.md)).
- **Entering a case by exception return** (the only way a guest sets ITSTATE) leaves its frame in the 32 bytes below
  SP, which an LDMDB or a negative offset from SP then reads instead of the pattern; the inputs would list them.
- **(b) on hardware:** the DebugMonitor step is active only where the execution priority is below DebugMonitor's,
  and in Secure state only with DEMCR.SDME (DDI0553 rB.z §B13.4 RMLRM p.330); SDME reflects
  SecureDebugMonitorAllowed() (DEMCR.SDME, p.1523). So PRIMASK or FAULTMASK 1, and a CPSID, get no step: 45 486 vectors'
  masked runs need another stop there. A reading of DDI0553 only: no board was touched.
- **(b)'s pc and T bit:** `qemu_plugin_set_pc` takes EPSR.T from bit 0 (target/arm/cpu.c:68-69); after a BX to an
  even address the plugin must read xPSR before it sets the pc, or the result loses T = 0.
- **(a)'s IT chain:** a trap whose condition fails is skipped; the harness lands further down the chain and maps that
  back to the fall-through. A branch not last in an IT block is UNPREDICTABLE (DDI0553 rB.z §C2.4.19 p.565), so the
  chain's traps rely on QEMU's and the core's choice.
- PLDW (pc 0 on QEMU) needs no decision with (b) (the note's decisions).
