# Report: the programs on the board

Status: feature 2a of [interrupts](README.md), design note [board-cases.md](board-cases.md). It records the cases, the
record on the board, the measured return addresses, the outcome of `frame`, and where the code leaves the note.

The board is the NUCLEO-U575ZI-Q with `DBGMCU_IDCODE` 0x3007_6482, 2026-12-23.

## Summary
- **29 programs in 13 groups are recorded** with `--all --verify`. Every outcome is the same in all five records.
- **What an outcome leaves out isn't always the same**
  ([the field that differs](#the-field-that-differs-between-records)).
- **All 28 claims hold**, on the first record already. The claims were committed before it.
- **`frame/svc`, which has no claim, takes the BusFault** ([the outcome of `frame`](#the-outcome-of-frame)). It is
  decided: sim takes the BusFault too.
- **The self-test's four outcomes, worked by hand, are the board's.**

| Number | Value |
|---|---|
| programs | 29: 28 with a claim, and `frame/svc` |
| a record with `--all --verify` | 10.0 to 10.4 s for the 58 runs, about 0.18 s a run, the self-test not counted; about 50 s for the whole command, with the assembler and the build |
| the committed files | `results/` 49 716 bytes, `expected/` 48 203 bytes |
| an image | 600 to 876 bytes |

## What the groups show
| Group | Programs | What the board showed |
|---|---|---|
| `pend` | 4 | PendSV and SysTick's exception come before the next mark; the frame's words on the main and on the process stack, the second aligned with bit 9 of its xPSR; each clear bit takes its exception back |
| `preempt` | 2 | a higher priority preempts, RETTOBASE 0 and `EXC_RETURN` 0xFFFF_FFB0; an equal one waits, also with a lower number; PendSV follows on the same frame |
| `order` | 1 | the interrupts 11 and 125, PendSV, and SysTick's exception, by priority, then by number, on one frame |
| `enable` | 2 | a disabled interrupt pends, with ISRPENDING 1 and VECTPENDING 0, and is taken once enabled; NVIC_ICPRn and NVIC_ICERn take both back |
| `line` | 5 | every clause of RGYCN and both kinds of IWTFS on TIM6's line |
| `wfi` | 3 | awake by SysTick's exception, and by a pending one that PRIMASK masks; asleep with nothing pending |
| `wfe` | 3 | awake by an event and by SysTick's exception; asleep with a pending exception that PRIMASK masks |
| `event` | 1 | an entry and a return each set the event register |
| `wraps` | 3 | ten exceptions and ten COUNTFLAGs; a read and a write of SYST_CVR each clear the flag |
| `reload0` | 2 | a reload of 0 from a count of 0 never wraps; written while the timer counts, it gives one last wrap |
| `cvr-write` | 1 | a write of SYST_CVR while the count runs pends nothing |
| `faultmask` | 1 | a return clears FAULTMASK, and the exception that it held off follows |
| `frame` | 1 | the BusFault, below |

The spike's logs agree with the cases that its programs became, compared by the diff read, but where a rule changed the
program: no case reads NVIC_IABRn, CLKSOURCE is 1, and `order` has the interrupt 125.

## The outcome of `frame`
```text
end        bkpt ee, in the handler of an unexpected exception
log        3
registers  r0=10203040 r1=50607080 r2=90a0b0c0 r3=3 r4=ffffffff r10=20018004 r12=20304050 r14=ffffffbc
           pc=20000240 xpsr=f9000003 psp=e000e420, MSP unchanged
system     ICSR=b803 SHCSR=8004 CFSR=1000 HFSR=40000000, NVIC_IPR8 to NVIC_IPR15 0
stack      no byte of the stack window changed
```

The M33 answers the stacking to the System Control Space with a BusFault: STKERR (CFSR 0x1000), escalated to HardFault
(FORCED), whose number is the log's one word. The priorities are unchanged, as RNSWG says. The process stack pointer
has moved by the frame's 0x20 bytes, and the SVCall stays pending (SVCALLPENDED, and VECTPENDING 11). BFARVALID is 0.
The program doesn't show the frame's loads at a return.

## The field that differs between records
A result's last field holds the stack window's bytes. In one of the three records with that field, two results differ
from the other two records there, and there alone:

| Program | The stacked return address, before | In the last record |
|---|---|---|
| `wraps/cvr-clears` | 0x2000_027E | 0x2000_0288 |
| `wraps/exceptions` | 0x2000_0288 | 0x2000_0286 |

SysTick's exception interrupts the program's polling loop there, and the cycles decide at which of its instructions. So
the note is right to leave the stack window out, and a record of the same programs may change these bytes in
`results/`. The expected lines stay the same, byte for byte.

## The stacked return address of PendSV
Two programs of their own, which are no cases, logged the word at SP + 24 in PendSV's handler, each twice with the same
value:

| Cause | The instructions around it | Stacked |
|---|---|---|
| the store to ICSR, a DSB, and an ISB | `str` 0x2000_024A, `dsb` 0x2000_024E, `isb` 0x2000_0252, `nop` 0x2000_0256 | 0x2000_0252, the ISB |
| PRIMASK 1, then `CPSIE i` and an ISB | `cpsie` 0x2000_0258, `isb` 0x2000_025A, `nop` 0x2000_025E | 0x2000_025E, behind the ISB |

So the M33 runs the DSB in the first case and the ISB in the second before it takes the exception. By the note, sim
stacks the address behind the store, 0x2000_024E, and behind the `CPSIE`, 0x2000_025A; no program ran on sim here.

## Where the code leaves the note
- **A result line has one field more** than the note's, by the lead's change of 2026-12-23: SYST_CVR and the changed
  bytes of the stack window, as read. No verdict reads it, `--verify` doesn't compare it, and an expected line leaves
  it out.
- **`./x vectors programs inputs` writes no file.** The plan has no generated case yet, so the command checks the files:
  each is the plan's, keeps the rules, and needs what the plan says. 2b adds the writing with its generators.
- **`needs` has `scb` in more programs than the note's table**, since their text names ICSR: every program with
  SysTick, whose `STOP_TIMER` clears the pending bit there, and `wfi/masked`, `wfe/masked`, `event`, `enable/waits`,
  and `line/level`. No program waits longer for it: `scb` is the first block built.
- **A claim holds every word of the log**, not its marks alone, since the manual gives the words between too. It
  requires CFSR 0: no designed program with a claim faults. 2b adds the count of faults and CFSR's value.
- **The rest of the last image is zeroed by the load**, in the same write as the image, not by the scrub; and the scrub
  sets SYST_CSR to 0, which the load sets to its start, 4.
- **`reload0` waits by up to 5000 reads of COUNTFLAG**, a poll with a bound, since a timer that never wraps gives
  nothing to wait for.
- **`frame` sets the Q flag too**, by one `MSR` of all ones, since the rules refuse the number of the four flags alone.
- **The rules refuse every instruction that reaches memory**, more than the note asks, so that the macros' names are the
  only way to an address.

The tests were committed before the code, but were written beside it, module by module. Four fixes of the mode were each
taken out once: `C_MASKINTS` 0 at the halt, S_RESET_ST gathered, TIM6's reset, and SHCSR's. A test failed for three; for
S_RESET_ST none did, so the fake shows the reset one read before the halt, and a test fails.

## How it was run
`./x vectors programs record` needs the CodeHydra lock of a workspace, and `./x vectors` changes into its own tree, so
from a worktree outside a workspace it doesn't get the lock. The records ran the shell command that
`tools/vectors/vectors.py` builds, under `<worktree>/x hw` from the lead's workspace. `./x vectors programs record` and
`gen` haven't run whole.

## Left over
- `frame/svc` ([own-registers.md](own-registers.md#open-for-the-human), 2): exit 1, decided. Sim answers with STKERR, by
  the board and the concept's rule, and feature 3b builds it.
- One run of `./x vectors programs gen` from the workspace, where the lock is: exit 3, the lead's, with the last record
  of both parts.
- Nine banks of the register table (`crates/sim-vectors/src/programs/registers.rs`) repeat the format crate's `SYSTEM`,
  a test holding them equal: exit 3, feature 2b, which extends the table and takes them from `SYSTEM`.
- 2b's part, by the note: the registers' fields and the sweep, `rules.txt` and `rules.py`, and the two families:
  exit 3, feature 2b.
