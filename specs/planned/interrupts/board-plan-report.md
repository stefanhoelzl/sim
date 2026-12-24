# Report: what the plan of the board's cases covers

Status: feature 2b of [interrupts](README.md), design note [board-cases.md](board-cases.md#what-the-plan-covers),
built on [feature 2a](board-cases-report.md) as squashed (243ffa5b0), with the families that the human asked for on
2026-12-23 and the cases that the diff read of 2026-12-24 found missing. Every case of both parts is recorded on the
merged tree. The gate runs on this tree.

The board is the NUCLEO-U575ZI-Q with `DBGMCU_IDCODE` 0x3007_6482, 2026-12-23 and 2026-12-24.

## Summary
- **692 programs join 2a's 29, 721 in all.** Each of the 689 with a whole claim held it on its first record, and the
  claims were committed before that record.
- **`unframe` takes the BusFault, UNSTKERR,** and loads nothing ([below](#the-outcome-of-unframe)).
- **Each of the eight unprivileged forms takes the BusFault at ICSR,** from privileged Thread mode and from a handler
  ([below](#the-outcomes-of-the-unprivileged-forms)).
- **The M33 keeps the first BusFault's address in BFAR, where sim overwrites it**
  ([below](#bfar-keeps-the-first-address)). Feature 3c's replay needs sim to follow.
- **Every statement of the fifteen sections has a line,** 81 rules and 52 information statements, held against the
  manual by `tools/vectors/rules.py`.

| Kind | Groups | Programs |
|---|---|---|
| the registers' sweep, 17 registers with 7 programs each | `sweep-scb`, `sweep-nvic`, `sweep-systick` | 119 |
| the arrays' 38 words between the first and the last, with the 3 programs without a fault | `sweep-nvic` | 114 |
| a single fault, for BFAR; two registers by LDM, LDRD, STM, and STRD; ICSR with an interrupt pending | the sweep's | 3, 4, and 1 |
| the unprivileged forms | `unprivileged` | 2 |
| the due decision, 49 with one mask and 24 with two | `due` | 73 |
| waking, 24 with one mask, all that there are, and 48 with two | `wake` | 72 |
| what changes while an exception is active | `active` | 30 |
| every interrupt, end to end | `interrupts` | 126 |
| the 16 priority levels: 512 pairs of pending exceptions, and 512 of an exception with BASEPRI | `levels` | 64 |
| three exceptions, nested and tail-chained | `deep` | 54 |
| SysTick over its reloads | `ticks` | 29 |
| a frame's loads | `unframe` | 1 |

| Number | Value |
|---|---|
| a record of all 721 programs with `--all --verify` | 342.1 s and 399.9 s for the 1442 runs |
| the committed files | `results/` 1 763 143 bytes, `expected/` 1 723 382 bytes, the generated inputs 729 842 bytes |
| the largest parts of `results/` | the sweep of the NVIC 527 848 bytes, the levels 286 514, the interrupts 235 042, waking 126 466, the due decision 134 532, three deep 111 620, `active` 59 991 |
| an image | 600 to 2612 bytes |

**The grouping of the levels:** a program per first level with its sixteen seconds, or its sixteen values of BASEPRI,
written out, 64 programs for the 1024 combinations. At one combination a program the images alone would take about
1.4 MB in each of `results/` and `expected/`, against 0.29 MB.

**The sequences** hold all 27 patterns of three priorities, the six orders and every tie, of interrupt 40, SysTick's
exception, and PendSV: once each but the last pends the next in its handler, once all three pend under PRIMASK.

**What changes while active:** the interrupts 0, 40, and 125 disable themselves in their handler; PendSV, SysTick's
exception, and the same interrupts pend themselves again there; an active exception goes from 0x80 to 0x40 or to 0xC0
with another between the two values, for PendSV and an interrupt with each other and with one of their own kind; and a
handler sets PRIMASK, FAULTMASK, BASEPRI, or one of the first two with BASEPRI, and returns.

**SysTick's reloads** are 1, 2, 3, 7, 0xFF, 0x100, 1999, 0xFFFF, and 0x1_2345, each with its exceptions counted, with
its COUNTFLAGs counted and TICKINT 0, and with the exception held by PRIMASK; two more programs have ENABLE 0. The two
longest count 2 wraps, the others 10.

## What each group showed
| Group | What the board showed |
|---|---|
| `sweep-scb`, `sweep-nvic`, `sweep-systick` | every field as the manual has it; the bits of the interrupts 126 and 127 read 0 after ones; an unprivileged access is a BusFault, CFSR 0x8200, and one that its width doesn't divide a UsageFault, 0x0100_0000, also where it is unprivileged; no faulting store changed its register |
| the same, where the manual is open | a narrow access of a word-only register acts on its lanes; one of SYST_CSR clears COUNTFLAG from every lane, and one of SYST_CVR clears the whole count; a set and a clear bit of ICSR together toggle the state |
| `due` | the order of the handlers in each row. VECTPENDING names the pending and enabled exception of the highest priority under PRIMASK, FAULTMASK, and BASEPRI alike, and in a handler of higher priority, which the spike hadn't run under the last two |
| `interrupts` | each interrupt waits while disabled, with ISRPENDING 1 and VECTPENDING 0, is taken once enabled with its own number and vector, its pending bit cleared by the entry, and is disabled and taken back |
| `levels` | the lower priority value first, of one value the lower number, and BASEPRI holds an exception of its own priority and of a lower one: at every one of the 1024 combinations, for the system's exceptions and for the interrupts alike |
| `deep` | a handler is preempted by a lower value alone, up to three frames deep; a tail chain adds no frame and keeps `EXC_RETURN` |
| `ticks` | every reload from 1 on gives its exceptions and its flags, also where the wraps come faster than the handler runs |
| `wake` | WFI wakes where the exception would preempt but for PRIMASK: in Thread mode and in a handler of lower priority, also beside a BASEPRI that lets it pass. It sleeps under FAULTMASK, under a BASEPRI at or above the priority, in a handler of the same priority, and where the exception ran before it. WFE sleeps under each mask, and stays awake after an exception's entry and return. 64 of the 72 end asleep |
| `active` | an interrupt that its handler disables stays active until its return, holds one of its own priority off until then, and doesn't run again for its pending bit; an exception pended in its own handler runs once more behind the return; the active exception counts with the priority that its register has at the moment, raised and lowered; and a return keeps PRIMASK and BASEPRI and clears FAULTMASK |

The second row's claims are open in the plan. A run of `expect` with those words claimed by the model of the lanes and
the toggle, which isn't committed, passed for every program of the sweep, the diff read's run of it included, so no
open word differs from that model.

## The outcome of `unframe`
SVCall's handler moves the process stack to NVIC_IPR8, which with the seven registers behind it holds a frame, and
returns.

```text
end        bkpt 3, in HardFault's handler
log        b, then R0 0, R1 0, R2 e000e420, R3 b, R12 0, LR ffffffbc, then 3
registers  r2=e000e420 r3=3 r10=20018020 r14=ffffffbc pc=2000032c xpsr=1000003 psp=e000e420
system     ICSR=803 SHCSR=4 CFSR=800 HFSR=40000000, NVIC_IPR8 to NVIC_IPR15 as written
```

The M33 answers the frame's loads with a BusFault: UNSTKERR (CFSR 0x800), escalated to HardFault (FORCED). BFARVALID
is 0. HardFault is tail-chained: SVCall is inactive, and the process stack pointer hasn't moved. The log has the
handler's registers, none of the frame's. With `frame`'s STKERR, both directions of
[RRJHJ](board-cases.md#what-the-plan-covers) are the bus fault that the notes of features 3b and 4 recommend.

## The outcomes of the unprivileged forms
Both programs end at BKPT 0 with CFSR 0x8200, HFSR 0x4000_0000, and BFAR 0xE000_ED04, the first access's address.

| Form, at ICSR + offset | `unprivileged/thread` | `unprivileged/handler` |
|---|---|---|
| `LDRT` 0, `LDRHT` 2, `LDRSHT` 2, `LDRBT` 3, `LDRSBT` 3 | HardFault each, R2 unchanged | the same |
| `STRT` 0, `STRHT` 2, `STRBT` 3, which would pend | HardFault each, ICSR 0 after each | HardFault each, ICSR 0x80B after each, SVCall's |

So the forms are unprivileged in every mode, as the decision of
[own-registers.md](own-registers.md#decisions) has them. Only the first access's BFAR shows.

## BFAR keeps the first address
A program with several BusFaults ends with BFAR at its first one: `sweep-scb/shpr3-unprivileged` faults 14 times, the
last at 0xE000_ED23, and BFAR is 0xE000_ED20; each of the 17 `-unprivileged` programs and the two of `unprivileged`
show the same. The M33 doesn't overwrite BFAR while BFARVALID is 1, which the manual leaves to the implementation
[DDI0553 rB.z §B3.12 p.88]. sim overwrites it (`crates/sim-arch-armv8m/src/translate/mod.rs:807`). The lead gives
the change to feature 3c.

## The statements
| Disposition | Lines |
|---|---|
| `cases` | 44 |
| `test` | 14: 7 of feature 3a and 1 of 3b (RNDML) with their tests' names; waiting, 2 of 4 (IFPJD, IRWDT) and 4 of 5 (RCXMT, RHRMJ, IVHDT, RQSKV) |
| `exceptions` | 6 |
| `definition` | 37 |
| `not-built` | 32 |

`rules.py` found one statement that the first table lacked, IWPCP. RHRMJ and IVHDT are `test` lines that name cases
too: the board can't record a line that rises while the core sleeps, and IVHDT's three parts are decided by cycles,
the count's value at a read, a new reload other than 0 while the count runs, and a count that stops and goes on. A
statement has one line, so the three stand in one text.

## Where the code leaves the note
- **The hash covers `accesses.inc` for the programs that include it alone.** The note has every program's hash cover
  every shared file. A change of the sweep's macros then leaves the other programs' results current.
- **An access's stored value may be any number.** The note's rule refuses a number from 0xE000_0000 on, and a field
  of ones in a register's top byte is one. Only `WRITE` and the macros beside it take it, and no line of a program can
  use a value as an address, so the fence holds.
- **`needs` has `scb` in the sweeps of SYST_CSR and SYST_CVR,** whose `STOP_TIMER` writes ICSR, and `nvic` in
  `sweep-scb/icsr-interrupt`.
- **One lane shows only with an interrupt.** In Thread mode bytes 0 and 2 of ICSR both read 0 with `scb` alone, so
  `icsr-interrupt` shows them; feature 3b's replay can't tell the two apart in Thread mode, and can in the handler.
- **`rules.txt` has six fields,** the cases, the tests, and the text apart, so that a `test` line can name cases.
- **The claims of the sweep hold every word of the log** that the manual fixes, more than the note's count of faults
  and CFSR.
- **`sim-vectors-format` is optimized in the test build** (`Cargo.toml`; the human, 2026-12-24), as `sim-vectors` is,
  and its reader compares less of each window and formats fewer names. 2a's test of the expected outcomes is a test
  per group, by the human's agreement of the same day, with no assertion changed: the largest group takes 0.05 s,
  and 0.71 s without the optimization.
- **RGYCN doesn't name the programs that pend an interrupt in its own handler:** it is the line's rule, and a write of
  NVIC_ISPRn isn't in it. They show ICTFJ, the state active and pending.
- **`registers.rs` takes nine banks from the outcome's `SYSTEM`,** by 2a's diff read.
- **2a's plan names five more statements** at its programs (`plan.rs`): RKFRF, RWYWW, RVLDB, INCDS, and ICTFJ, where
  the program already shows them.

## How it was run
The records ran the shell command of `programs_command` in `tools/vectors/vectors.py` under `<worktree>/x hw` from the
lead's workspace, as 2a's did, and each released the board at its end. The logs are in the worktree's
`target/scratch/board-plan/`: `record1.log` and `record2.log` of the first 220 programs, `record3.log` to
`record6.log` of 607, and `record8.log` and `record9.log` of the 721. Between `record3.log` and `record4.log` the nine
`ticks/masked-*` programs lost a line that the rules refuse, a load between `STOP_TIMER` and the end. Two attempts
before `record8.log` recorded nothing: a limit of 400 s in the author's own wrapper cut the first, which the 721
programs outran and which released nothing, and the session after it found the probe in an error that the next one
didn't; the board was released after each record since.

The last two records differ in the field of a result that the outcome leaves out alone, the stack window with the
return address of an asynchronous exception, in `wraps/exceptions` and three programs of `ticks`; no expected line
differs.

## Left over
- **BFAR** in sim: exit 1, decided, feature 3c's.
- **The human's decision** on `unframe/svc` and on the unprivileged forms, with `frame/svc`: exit 1.
