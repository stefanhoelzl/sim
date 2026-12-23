# Report: programs on the board

Status: the spike of feature 2 of [interrupts](../README.md), which measures what the design of
[the board's cases](../concept.md#the-boards-cases) needs. The programs, the host tool, and the commands are in
[board-programs/](board-programs/README.md).

Every value below without another citation is the board's: NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` 0x3007_6482, `TZEN` 0, RDP
level 0, 2026-12-23. The core runs at its reset clock, 4 MHz, unless a line says 160 MHz.

## Summary
- **The debugger alone can run a program case**, with no code of a runner on the board: it loads the program, sets the
  start state, and starts the core with halting debug; the core halts at the BKPT, and the debugger reads the outcome.
  Each program gave one outcome in ten runs.
- **So a case starts from any value of ICSR, SHPR1 to SHPR3, the NVIC, SysTick, and VTOR:** nothing of the collect uses
  them.
- **TIM6 gives a line that a program raises and lowers by one bit**, and every clause of the NVIC's rule shows on it.
- **A program needs a DSB and an ISB** after each write that makes an exception due, and an ISB after `CPSIE` or an
  `MSR` to a mask: without them the M33 runs one to four more instructions first.
- **The core has 126 interrupts and 4 priority bits.** An unprivileged access is a BusFault at every register; a
  privileged byte or halfword access acts on its lanes; an address without a register reads 0.
- **The chip is another revision** than the one the ISA vectors cite ([below](#the-chip-is-another-revision)).

## A program under the runner
**Finding.** Today's runner can't run such a program, and doesn't need to. Its collects are an NMI, pended through ICSR,
and the `DebugMonitor` exception; its vector table has its own fault stub for PendSV, SysTick, and each interrupt; and
its halting mode keeps `DHCSR.C_MASKINTS` set, which masks PendSV, SysTick, and the interrupts [DDI0553 rB.z §D1.2.39
p.1535]. The debugger does each step instead:

| Step | How |
|---|---|
| the table | the debugger writes VTOR with 0x2000_0000, the start of the code window, where the program's table lies |
| the start state | the debugger writes the system registers, then the core registers through `DCRSR` |
| the run | `DHCSR` with `C_HALT` 1 and `C_MASKINTS` 0, then a second write with `C_HALT` 0: one write may not change both [§D1.2.39 p.1536] |
| the end | the core halts at the BKPT at any execution priority; the debugger reads the registers, the System Control Space, and the windows |
| the next case | a scrub: `AIRCR.VECTCLRACTIVE`, which clears every active bit and IPSR in Debug state [§D1.2.3 p.1462], then the reset values of what a case can change |

A case that runs TIM6's counter leaves more of the timer's state than the spike's scrub sets back, which writes
`DIER` and `SR` alone; the design's scrub resets the timer through the RCC.

**The MPU's fences** don't stop a handler: an access to the PPB always uses the system address map [§B10.1 p.282]. With
regions for the code window (read-only), the data and stack windows, TIM6, and the EXTI, no background region, and
`HFNMIENA` 1, all programs ran. The reverse holds too: no fence keeps a privileged program from any register of the PPB,
`AIRCR.SYSRESETREQ` and the MPU's own among them, so the plan has to.

**The outcomes** (`programs 10`; the log's words, each handler's mark first):

| Program | Log | It shows |
|---|---|---|
| `pendsv` | `1`, `14 80e ffffffb8`, `2` | PendSV pended by ICSR, taken before the next instruction; ICSR and `EXC_RETURN` in it |
| `systick-pend` | `1`, `15 80f ffffffb8`, `2` | the same of SysTick's exception, the timer off |
| `nvic` | `1 800 400000 2`, `1b 0 800 81b`, `3 0 0` | disabled, interrupt 11 pends with `ISRPENDING` 1 and `VECTPENDING` 0; enabled, it is taken, its pending bit 0 and its active bit 1 |
| `preempt` | `1`, `1c01 81c`, `1b 1000e01b 1800 ffffffb0`, `1c02 1000e81c`, `14 80e ffffffb8`, `2` | interrupt 11 at 0x40 preempts 12 at 0x80, `RETTOBASE` 0 and `EXC_RETURN` to Handler mode; PendSV at 0xC0 follows as a tail chain |
| `tail` | `1441b000 1`, `1b 1441c81b`, `1c 1400e81c`, `14 400f80e`, `15 80f`, `2` | four exceptions pended under PRIMASK: by priority, then by number; each has the SP 0x2001_CFE0, and Thread mode runs nothing between |
| `wfi` | `1 15 2 3 4 14 5` | SysTick's wrap wakes `WFI`, its handler before the next mark; a pending exception masked by PRIMASK wakes it too and is taken at `CPSIE` |
| `wfi-line` | `1 31 2 3 20000 31 4` | a rise of TIM6's line, its counter running, wakes `WFI`; under PRIMASK the core wakes and takes nothing until `CPSIE` |
| `wfe` | `1 2 15 3` | an event of `SEV` keeps `WFE` awake; SysTick's exception wakes the next `WFE` |
| `wfe-masked` | `1`, asleep | a pending exception that PRIMASK masks doesn't wake `WFE` |

**What ends otherwise:**

| Case | What the host sees |
|---|---|
| a fault, `fault` | the program's own handler takes it; with the fault's enable 0 it is HardFault, `HFSR` 0x4000_0000 and `CFSR` 0x82 |
| a lockup, `lockup` | `DHCSR.S_LOCKUP`, the pc 0xEFFF_FFFE; a halt and the scrub free the core, with no reset |
| no end, `endless` | the host's limit, 300 ms here, then a halt inside the handler; the scrub clears the active PendSV |
| a sleep that nothing ends, `sleep` | `DHCSR.S_SLEEP` at the limit |

**Without a reset between cases.** Each of 16 programs after each of them, 256 pairs with a scrub between, gave the
outcome it has after a reset (`mixed`).

**Beside the runner.** With `vectors-runner` loaded at 160 MHz, eight programs ran between two batches of an ISA vector.
After each, the debugger wrote back the MPU, VTOR, SHCSR, `DEMCR`, and the windows, and the runner gave the same record
without a reset (`runner`). The programs' logs at 160 MHz are those at 4 MHz.

**For the design.** The debugger is the runner of a program; the oracle needs a mode of its host tool, not of the code
on the board.

## What a case sees of the setup
**Finding.** Under the debugger's mode a case is free in every register that this milestone builds. What stays fixed is
the fences and the debugger's own registers.

| Register | At the start of a program (`view`) | Free |
|---|---|---|
| ICSR, SHPR1 to SHPR3, NVIC, SYST_CSR, SYST_RVR, SCR, SHCSR | 0 | yes |
| SYST_CVR | 0 | only 0: any write clears it |
| VTOR | 0x2000_0000 | the case's table |
| AIRCR | 0xFA05_2000 | PRIGROUP yes; the reset and the clear bits no |
| CCR | 0x201 | yes |
| MPU_CTRL and its regions | 3, five of eight regions unused with one peripheral | no, the fences |
| `DFSR`, `DHCSR`, `DEMCR` | 1, 0x0500_0001, 0x0100_0000 | no, the debugger's |

- **Exceptions pending at the start** work: with PendSV pending, or interrupt 11 enabled and pending, the handler runs
  before the program's first instruction (`start`).
- **Handler mode at the start doesn't:** the debugger's write of IPSR is ignored (15 written, 0 read). An active bit
  alone can be set through SHCSR, and then blocks an exception of the same priority. A case reaches Handler mode by an
  exception.
- **Under today's runner** a case would see VTOR 0x2003_0400, SHCSR 0x0007_0000, and `DEMCR` 0x0101_0000, with SHPR1 to
  SHPR3 0, which the runner writes back after each run.

## A line that a program can raise and lower
**Finding.** TIM6, interrupt 49: `EGR.UG` sets `SR.UIF` once, with the counter off, and from then on `DIER.UIE` is the
line, 1 high and 0 low. The EXTI does it too, on interrupt 11: `IMR1.IM0` set, a write of 1 to `SWIER1` raises the line,
and a write of 1 to `RPR1` lowers it [RM0456 r7 §23.4 p.924, §23.6.3 p.927].

Both programs, `line-tim6` and `line-exti`, read the same pending bits at each clause of the rule:

| Clause [DDI0553 rB.z §B12.2 p.294] | Mark | The pending bit |
|---|---|---|
| high, inactive, and disabled | `11` | 1 |
| NVIC_ICPRn written while high and inactive | `12` | 1 |
| the line falls | `13` | 1, it stays |
| NVIC_ICPRn written while low | `14` | 0 |
| a pulse, high then low, inactive | `15` | 1 |
| in the handler, the line still high | entry `1` | 0, cleared by the entry |
| a fall while active | `31` | 0 |
| a rise while active | `32` | 1 |
| NVIC_ICPRn written while high and active | `33` | 0 |
| the return from there, the line high | entry `2` | the handler runs again |
| a pulse while active | `34` | 1, the line low; entry `4` follows |

**The line's delay.** The instructions that run between the cause and the handler, with nothing else between (`latency`,
the same at 4 and at 160 MHz):

| Cause | alone | with a read back | with a read back, a DSB, and an ISB |
|---|---|---|---|
| TIM6, `DIER` written | 4 | 1 | 0 |
| EXTI, `SWIER1` written | 9 | 8 | 1 |

So the EXTI's line comes late even behind the barriers: in `line-exti` the Thread mode's next mark, `21`, precedes the
entry, where on TIM6 the entry precedes it.

**For the design.** TIM6 is the line: one register to write, and the read back, the DSB, and the ISB make its order
exact. The fences need one region, 0x4000_1000, of Device memory; the setup needs `RCC_APB1ENR1.TIM6EN` and `EGR.UG`
before the case. The stand-in in the test chip is then one register at 0x4000_100C, whose bit 0 is the line of
interrupt 49. TIM7, interrupt 50, is of the same kind and would give a second line; no program ran on it.

## SysTick under the debugger
**Finding.** SYST_CVR stands still in Debug state, and a step advances it by the step's own cycles. A program that
counts wraps gives the same outcome in ten runs.
- **Halted:** 0xFF_A2AC, and the same 100 ms later, on the processor clock; so too on the reference clock (`systick`),
  as the architecture says [DDI0553 rB.z §B11.1 p.291].
- **Stepped:** each step of a NOP or a branch takes 5 off the count, with `C_MASKINTS` 0 or 1. A wrap under a step sets
  COUNTFLAG and the pending bit; the next step enters the handler with `C_MASKINTS` 0 and doesn't with 1.
- **Wraps:** ten exceptions counted in memory (`wraps`: `a 10000 0`), and ten wraps counted by COUNTFLAG alone
  (`countflag`: `0 a 5 5 0`), each in ten runs of ten. A read of SYST_CSR that returns COUNTFLAG 1 clears it, a write of
  SYST_CVR clears it, and a debugger's read doesn't.
- **CLKSOURCE** resets to 0 and reads back 0 and 1 as written; with 0 the count follows HCLK/8. **SYST_CALIB** reads
  0x0010_03E8. SYST_RVR holds 24 bits.
- **A reload of 0** (`reload0`: `7 0 1 15 2 10007 7 0`): from a count of 0 the timer never wraps, and sets neither
  COUNTFLAG nor the exception. Written while the timer counts, it lets the count end in one wrap, with its COUNTFLAG and
  its exception; then SYST_CVR stays 0.

**For the design.** No case needs a step, which would give SysTick another count per instruction. CLKSOURCE resets to 0 on the board and
reads as 1 on sim, so every case that reads SYST_CSR writes CLKSOURCE 1 first, or starts with it.

## The options and the accesses
**The options** (`options`):
- **126 interrupts, 0 to 125:** NVIC_ISER0 to NVIC_ISER3 read 0xFFFF_FFFF three times and 0x3FFF_FFFF after ones, and
  the rest 0; NVIC_ISPRn and NVIC_IPRn show the same. ICTR reads 3, up to 128. The numbers that the chip reserves are
  implemented too, 27 among them.
- **4 priority bits:** each byte of NVIC_IPRn reads 0xF0 after 0xFF, and so do BASEPRI and the fields of the SHPRs,
  SHPR1 0x00F0_F0F0, SHPR2 0xF000_0000, and SHPR3 0xF0F0_00F0.
- VTOR holds bits 31 to 7. CPUID reads 0x410F_D214.

**The accesses** (`access`, `systick-widths`):

| Access | What the board does |
|---|---|
| unprivileged, a load or a store of a word of ICSR, SHPR1, SHPR3, NVIC_ISER0, ICER0, ISPR0, ICPR0, IPR2, SYST_CSR, SYST_RVR, SYST_CVR, or of a byte of SHPR3, NVIC_IPR2, or NVIC_ISER0 | BusFault, `CFSR` 0x8200, the address in `BFAR`; the register unchanged |
| privileged, a byte or halfword load of any of these registers but SHPR1 | its lanes of the word; SYST_CVR held 0, so its lanes show nothing |
| privileged, a byte or halfword store of any of these registers but SHPR1 and SYST_CVR | acts on its lanes alone: a store of 0x14 to ICSR's top byte pends PendSV and SysTick; one of 0xF0 to NVIC_ISER0's second byte enables interrupts 12 to 15 |
| a byte or halfword store of SYST_CVR, each lane | clears the whole count |
| a byte or halfword load of SYST_CSR, each lane | clears COUNTFLAG, also where the lane doesn't hold it |
| a word or halfword at an address that its size doesn't divide | UsageFault, UNALIGNED, with `CCR.UNALIGN_TRP` 0 |
| ICSR's PENDNMISET written 1 | the NMI is taken, under PRIMASK too |
| ICSR's set and clear bit of PendSV, or of SysTick, written together | the pending state toggles: 0 gives 1, and 1 gives 0 |
| privileged, an address with no register: SCS + 0x000, 0x020, 0x140, 0xD8C, 0xF80, and the registers of interrupts from 128 on | reads 0, a store does nothing |
| the same, unprivileged | BusFault |
| the Non-secure alias of ICSR, 0xE002_ED04 | privileged reads 0; unprivileged BusFault |

**What the manual leaves open:** the narrow accesses of the word-only registers are UNPREDICTABLE
([system-registers.md](../../../hardware/cortex-m33/ref/system-registers.md#1-scs-overview-address-map-access-rules)),
and the set and clear bits together leave the pending state UNKNOWN [DDI0553 rB.z §D1.2.126 p.1676].

**ICSR in detail:** `VECTPENDING` ignores PRIMASK: under it, it names the exception that is pending and enabled.
`RETTOBASE` reads 0 in Thread mode, where the manual says UNKNOWN [§D1.2.126 p.1679].

**For the design.** The sweep of accesses is cheap to record, and its outcomes are regular: every privileged access is
one of its lanes, with the two side effects of SysTick. The milestone answers an address without a built register with
a bus fault, by the human's decision ([the parts built](../README.md#the-parts-built)), which differs from the board,
so those accesses are no cases, nor is PENDNMISET.

## What a program must wait for
**Finding.** The M33 doesn't take an exception at the first instruction boundary after the write that makes it due,
and sim does. The instructions that run between the two (`latency`, ten runs of ten the same):

| Cause | alone | behind a DSB | behind an ISB |
|---|---|---|---|
| ICSR, PENDSVSET | 2 | 0 | 0 |
| NVIC_ISPRn, or NVIC_ISERn of a pending interrupt | 3 | not run | not run |
| `CPSIE i`, or `MSR BASEPRI` | 1 | not run | not run |

The architecture guarantees it only after a context synchronization event: a side effect of a write to the System
Control Space after a DSB and that event [DDI0553 rB.z §B8.3 p.268], and the effect of `CPSIE` after that event [§B3.32
p.145].

**For the design.** Each write that can make an exception due is followed by a DSB and an ISB, and each `CPSIE` and
`MSR` to a mask by an ISB. A check of the plan can enforce it. Without the barriers a case records the M33's pipeline,
and sim's answer is a legal other one.

## What it costs
**Finding.** A case takes 81 ms from the host's request to its outcome, so a thousand take a minute and a half. The
transactions decide it, not the program: each access through the probe takes 0.67 ms.

| Part (`cost`, the mean of 50) | Time |
|---|---|
| a word read | 0.66 ms |
| a core register, read or written | 1.3 ms |
| 1 KiB, written or read | 2.6 ms, 2.9 ms |
| the data and stack windows in full, 20 KiB, written or read | 39 ms, 46 ms |
| a reset with the setup | 31 ms |
| a case in the plain form: both windows in full, every register, a scrub | 168 ms |
| a case trimmed: 1 KiB of data, 1 KiB of stack, blocks of registers | 81 ms |

About 55 ms of the trimmed case are the 42 transfers of core registers. An ISA vector on the debugger's step
takes 1.6 ms ([ISA vectors](../../../architecture/isa-vectors.md#performance)), since the runner on the board sets and
collects it.

**A case's size.** The code window has 64 KiB. The table of 142 entries, 16 exceptions and 126 interrupts, takes 568
bytes and has to be aligned to 1 KiB, the next power of two [§B3.30 p.141]; the window's start is. The spike's
programs take 0.7 to 1.2 KiB with a table of 156 entries, `systick-widths` 2.1 KiB, and `latency` 2.5 KiB. A KiB more
costs 2.6 ms.

**For the design.** One program can make many accesses: `systick-widths` makes 14 in one case. The number of cases
stays in the hundreds then, and a record takes about a minute, without code on the board.

## The chip is another revision
**Finding.** `DBGMCU_IDCODE` reads 0x3007_6482, revision U; the ISA vectors and the reference notes cite 0x2001_6482,
revision X [RM0456 r7 §75.12.4 p.3616]. CPUID is the same on both, 0x410F_D214.

The runner recorded every input of the ISA vectors again into a scratch copy, all 219 classes and 68 529 inputs: each
results file is the same as in `tests/vectors/results/`. So the two revisions agree on every ISA vector. That record took about ten minutes.

## Recommendation
- **The mode:** a program mode of the oracle's host tool, on the debugger alone. A reset and the setup once per
  session, then per case the scrub, the load, the run, and the collect. No exception, no table, and no memory of a
  runner, and the core at its reset clock, so not even `FLASH_ACR` is written. The runner on the board stays as it is,
  for the ISA vectors. If the plan grows to many thousands of cases, a loader and a collector on the board can take
  the core registers' 55 ms; the format doesn't change with it.
- **The protocol:** none between the host and the board. `vectors-protocol` stays the ISA vectors'.
- **The case's format:**
  - the program's words, the entry, and the handlers as a list of an exception number and an offset; the host fills the
    table's other entries with a handler that ends the case at a BKPT of its own number, so that an exception that the
    plan didn't expect fails the record;
  - the start state: the registers and the masks, as an ISA vector's, then ICSR's pending bits, SHPR1 to SHPR3,
    SHCSR's enables, NVIC_ISERn, NVIC_ISPRn, NVIC_IPRn, SYST_CSR, and SYST_RVR; each at its reset value where the line
    doesn't name it;
  - whether the case uses the line, which adds TIM6's setup and its region.
- **The outcome:** the end (the BKPT's number and its pc, a lockup, or a sleep), the registers, ICSR, SHPR1 to SHPR3,
  the NVIC's, SYST_CSR, SYST_RVR, SHCSR, `CFSR`, `HFSR`, and the changed bytes. A program without an end is an error
  of the record. Left out: `DFSR`, `DHCSR`, and `DEMCR`, the debugger's; SYST_CVR, a cycle count; `BFAR` and `MMFAR`
  where their valid bit is 0, since they then read a leftover, 0xE000_ED38 here; ICSR's `RETTOBASE` in Thread mode,
  UNKNOWN; ICSR's bit 23, `ISRPREEMPT`, which holds a value in Debug state alone.
- **The rules of a program:** the barriers [above](#what-a-program-must-wait-for); r10 or another register that no
  handler stacks as the log's pointer, and a mark by one store with its increment, so that a preempted mark stays
  whole.

## What the board can't record
- **A value that cycles decide:** SYST_CVR at a read, an exception that arrives during an entry, and the boundary at
  which an exception without barriers is taken. The board gives a value, and it is the M33's timing.
- **A BKPT as firmware meets it:** with halting debug on, it halts at every priority and never escalates. The ISA
  vectors have that case on the runner.
- **A start in Handler mode**, and the NVIC's active bits as a start state: NVIC_IABRn is read-only.
- **A line's pulse shorter than a clock cycle:** a program's two writes are further apart.
- **A line that rises while the core sleeps, on the one-bit line:** the core asleep can't write `DIER`. `wfi-line`
  uses the timer's counter for it, which the stand-in in the test chip would have to model, or the author's tests
  cover it.
- **Whether NVIC_ICPRn keeps the pending bit of a high line, or clears it and the line sets it again:** the read after
  the write sees 1 in both.

## Questions for the lead
- **The narrow accesses:** does sim follow the board, by lanes and with SysTick's two side effects, where the manual
  says UNPREDICTABLE? The concept says that the architecture follows the board's cases; the set and clear bits
  together, whose toggle is a wide access with an UNKNOWN result, are the one more to decide.
- **The revision:** the record's evidence names the chip. Do the new cases cite revision U beside the ISA vectors'
  revision X, or does one board record both?
- **The count of cases:** at 81 ms each, is a loader on the board worth its code? The spike's answer is no, below a few
  thousand.
- **`./x hw` from a worktree:** `ch lock run` refuses a directory outside a CodeHydra workspace. The spike started its
  worktree's `x` from the workspace's directory. Does `x` pass the workspace itself?
