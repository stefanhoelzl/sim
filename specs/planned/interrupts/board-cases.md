# Features 2a and 2b: the three blocks' cases on the board

Status: built, part 2a (243ffa5b0; [report](board-cases-report.md)) and part 2b (b954b9f79;
[report](board-plan-report.md)); the design read's 29 findings folded in
([Changes after the design read](#changes-after-the-design-read)). The human decided the mode, the coverage, the
board, and that a program is an assembly file ([Decisions](#decisions)). Milestone: [interrupts](README.md). Two
parts, each built by one author ([The two parts](#the-two-parts)). It builds on feature 1 (966efab53) and on its
spike ([report](spikes/board-programs.md)), whose sections the statements about the board name. Nothing of sim's
product crates changes.

Oracle tests: the STM32U575's outcomes, which each part records under `tests/vectors/programs/expected/`: 2a's in
243ffa5b0, 2b's in b954b9f79; for its own code, the debug registers' fields [DDI0553 rB.z §D1.2.39
p.1531-1537], worked by hand.

## Goal
The cases of [The board's cases](concept.md#the-boards-cases) exist: short programs in files, each with the outcome
that the board gave it. The board is needed for `record` alone, as for the ISA vectors: the outcomes are committed,
and the replays of features 3b, 4, and 5 run them in the gate without a board.

### The two parts
| Part | Builds | Done when |
|---|---|---|
| 2a, the programs on the board | the files and their format, the shared assembly, the rules of a program with their test, the mode of the host tool with its self-test, the commands, and the designed programs | every designed program is an assembly file that the plan names, with its `needs` and its claim; `./x vectors programs record` assembles the cases and runs them on the STM32U575 by the debugger alone, after a self-test, and `--verify` runs each twice, the second time in the reverse order, with equal outcomes; a result holds the bytes that the board ran, so that nothing in the gate needs an assembler; `./x vectors programs expect` writes the expected lines and fails where a result doesn't hold its case's claim; the cases are recorded, twice with the same files, and committed; in this mode the oracle writes no flash memory, no option byte, and no FLASH register, and releases the board |
| 2b, what the plan covers | the registers' table with its sweep, the table of the manual's statements with its checks, and the generated families: the due decision, waking, every interrupt, the priority levels, and the deeper sequences | `./x vectors programs inputs` writes the plan's generated cases, and the committed files are the plan's, byte for byte; the plan's tests hold [what it covers](#what-the-plan-covers): every field and access of the built registers has a case that shows it, every statement of the manual's sections has a disposition, and the families show every pair; its cases are recorded, twice with the same files, and committed |

For both: the ISA vectors' commands, files, and tests stay as they are, and `./x gate` passes. 2b builds on 2a's
files and plan, and is built beside it, so that the board is free early (the human, 2026-12-23): its author starts
with what needs none of 2a's code, the statements' table and the registers' fields, and takes 2a's branch once its
base is committed. One session records both parts' cases, and the board is free once both diff reads' fixes are
recorded again. Feature 3c's replay builds on 2a's format and runs 2b's cases of `scb` as they land.

## Public API
None: no user of the framework reads the programs' files or runs `./x vectors programs`
([process](../../process/README.md#public-api)), as the [milestone file](README.md#public-api) has it. Crate
interfaces: `sim-vectors-format` gains the programs' module, `sim-vectors` the word `programs` of its commands, and
`vectors-oracle` the commands `programs record` and `programs selftest`, which take the directory of the assembled
images and no `--runner`.

## How
### A case and its files
The three steps link by files, as the ISA vectors' do
([the files between the steps](../../architecture/isa-vectors.md#the-files-between-the-steps)), in a directory of
their own, `tests/vectors/programs/`: a directory per group in `inputs/` with a file per case, and a file per group
in `results/` and in `expected/`. Not beside the ISA vectors' files: the oracle and a test take every file of
`inputs/` for a class (`hardware/fw/host/vectors-oracle/src/main.rs:54`,
`crates/sim-vectors/src/items/tests.rs:412`). `inputs/`, the shared files, and `expected/` are protected paths, as
the ISA vectors' are; any record may rewrite `results/`.

| Part | What it holds |
|---|---|
| an input | an assembly file, `inputs/<group>/<case>.s`, whose name is the case's: the program and its handlers, a dozen lines to a hundred, in the macros of `programs/common.inc` |
| the shared files | `programs/common.inc` and `programs/link.ld`: the vector table of 16 + 126 entries; a name for each handler, `h_irq0` to `h_irq125` and the system exceptions', each with the handler of an unexpected exception as its default; the registers' names, which are the register table's; and the macros: a mark, a register's value into the log, a store with its barriers, a handler's head, and a program's end. No macro leaves a literal behind: a value goes through `MOVW` and `MOVT`, since a pool reaches 4 KiB and a program may be longer |
| the image | the bytes from the code window's start, which the assembler makes of an input at `record`: the table, its first two words the main stack's top and the entry, as a reset reads them; the handler of an unexpected exception, which logs the exception's number and ends the case at a BKPT of its own; and the program. The window's start has the table's natural alignment, 1 KiB [§B3.30 p.141] |
| the start state | one for every case, so no input holds a state. It is one table, a constant of the format crate that the oracle and the replay both read: R0 to R9 and R12 0; R10 the log's pointer at the data window's start; R11 the System Control Space's base; LR 0xFFFF_FFFF; the main stack pointer and the entry from the image's table; the process stack pointer at the stack window's middle; the limits, CONTROL, and the masks 0; the xPSR with T alone; VTOR at the code window's start; the built registers at their reset values, but SYST_CSR's CLKSOURCE 1, which sim reads ([the parts built](README.md#the-parts-built)); TIM6's update flag set and its `DIER` 0, so that the line is low. A program sets the rest by its instructions. A case starts in Thread mode: the debugger can't write IPSR ([spike](spikes/board-programs.md#what-a-case-sees-of-the-setup)) |
| `needs` | the blocks that the case waits for, `scb`, `nvic`, `systick`, `line`, and `sleep`: the plan derives them for a generated case and names them for a designed one, and a test holds them against the registers and instructions of the file's text. The line is TIM6's `DIER.UIE`, the line of interrupt 49 ([spike](spikes/board-programs.md#a-line-that-a-program-can-raise-and-lower)); not the EXTI's software trigger, whose interrupt comes one instruction late behind the barriers |
| a result | the name; the hash of the input, which is its file's bytes with those of each shared file that it includes, so that a result is tied to every file of its image (`input_hash`, `crates/sim-vectors-format/src/lib.rs:138`); the image; the outcome; and what the collect read beyond it, the changed bytes of the stack window and SYST_CVR, so that a later change of what an outcome holds needs no board. A changed input records again; the file's first line holds the board's `DBGMCU_IDCODE`, which the guard reads (`debug.rs:159`) |
| an expected line | the name, `needs`, the hash, the image, and the outcome: all that a replay reads. `expect` takes the outcome from the result, and `needs` and the claim that it checks from the plan |
| an outcome | the end, `bkpt <n>`, `lockup`, or `sleep`; then what differs from the start state: the registers, as an ISA outcome's words ([an outcome](../../../tests/vectors/README.md#an-outcome)); the changed bytes of the data window; and the words of ICSR, SHPR1 to SHPR3, SHCSR, NVIC_ISERn, NVIC_ISPRn, NVIC_IABRn, NVIC_IPRn, SYST_CSR, SYST_RVR, CFSR, and HFSR, with BFAR and MMFAR where their valid bit is set |
| left out of an outcome | in an expected line, and for the replay ([spike](spikes/board-programs.md#recommendation)): the stack window, since an asynchronous entry leaves its frame there with a return address that the M33 and sim stack differently, both legally ([Deferred](README.md#deferred)); SYST_CVR; ICSR's ISRPREEMPT; its RETTOBASE at an end in Thread mode; and the debugger's registers |

One format crate reads both kinds: `sim-vectors-format` gains a module behind `alloc`, which reuses the outcome's
words, the windows, and the hash; the runner builds the `core` part alone, as today.

### How a program is written
In assembly, for the pinned assembler of the Arm GNU toolchain (`env/versions.toml:15`), as the spike's programs are
([programs](spikes/board-programs/README.md)): its PendSV case is twelve lines, a mark, the store that pends, a
mark, and the BKPT, then the handler with its mark, ICSR, and `EXC_RETURN` into the log. The designed programs are
such files, written by hand. A generated case is a file too: the plan writes each of its accesses as a call of a
macro, a line each. So `inputs` stays one native command from the plan alone, a unit test holds the committed files
as it holds the ISA vectors' inputs (`check_committed`, `crates/sim-vectors/src/inputs/tests.rs:133`), and every
case reads as its source.

The assembler runs at `record` alone, in the container of `./x hw`, where the spike ran it: a script assembles every
input into an empty directory, and the oracle loads each image and writes it into its result. From there `expect`
and the replays take the image, so no unit test and no check of the gate needs an assembler, and a replay runs the
bytes that the board ran. A test holds each expected line's hash against its input's files: an input that changed
without a record fails the gate, and a changed shared file does so for every case, until a record with the board.

Not a builder in Rust over the ISA's descriptions, the first draft's way: about 30 methods that compose an
instruction's word, each to check by hand against the manual, for programs of a dozen lines. Not the assembler at
`inputs` with the words committed as the input: the check that they are current would need the assembler in the
gate.

The rules of a program, each held by the shared macros and by a test over every input's text. The test accepts: it
knows a list of mnemonics, directives, and shared macros, and refuses every other line, a macro of the file's own
and a register's other name among them.

| Rule | What holds |
|---|---|
| the log | R10 points into the data window, and a mark is one store with its increment, so that a mark that a handler preempts stays whole; no line names R10 or R11, which no entry stacks, but a macro's |
| the stacks | both stack pointers stay in the stack window, which no outcome holds: a program moves one by the shared macro alone |
| the barriers | each by its macro: a DSB and an ISB behind a store to the System Control Space; a read back, a DSB, and an ISB behind a store to the line; an ISB behind `CPSIE`, an `MSR` to a mask, and an `MSR` to CONTROL [RSNGJ §B3.4 p.73]. Without them the M33 runs one to four instructions before it takes an exception ([spike](spikes/board-programs.md#what-a-program-must-wait-for)), where sim takes it at the first boundary |
| the registers | a program and its handlers reach memory by a macro alone, and through it the registers of the register table, by their names, and TIM6's `DIER`: the test holds the shared file's names against the table and refuses a load or a store of the program's own and an address from 0xE000_0000 on. A value that a macro stores may be any: it goes into a register that no line of a program loads or stores through. No fence keeps a program from the PPB ([spike](spikes/board-programs.md#a-program-under-the-runner)), so the table is the fence; and a register that isn't built is a bus fault in sim, so no handler reads the fault status, which the collect gives |
| the handlers | a handler starts with the macro of a handler's head, which gives it the Thumb bit and one of the table's names: a vector with bit 0 clear is a fault, and a name that the table doesn't know would go to the default in silence |
| no cycles | no program logs a count that runs: SYST_CVR only once the timer stands. A wait polls a flag or a count in memory, and leaves its registers at fixed values. No program logs the stacked return address of an asynchronous exception. A program that starts the timer ends by the macro that stops it, with CLKSOURCE kept, and clears COUNTFLAG and the pending bit; the reads check the rest |
| the event register | a program with a `WFE` starts with `SEV` and `WFE`: no debugger's write reaches that register |

A claim is what the plan says that a case shows: its end; every word of its log, in their order; and CFSR 0, or
of a program with faults their count and CFSR's value. A program's `needs` holds `scb` wherever its text names ICSR,
by itself or by the macro that stops the timer.

### The mode of the host tool
A module of `vectors-oracle` beside the runner's batches, on the debugger's raw accesses
(`hardware/fw/host/vectors-oracle/src/debug.rs`). It loads no runner, so the core stays at its reset clock, and not
even `FLASH_ACR` is written ([spike](spikes/board-programs.md#recommendation)).

| Step | What the host does |
|---|---|
| the images | before the oracle starts, a script of `tools/vectors/` that the container runs assembles every input and the self-test's four programs, whatever `--group` says, by the pinned `arm-none-eabi-as`, `-ld`, and `-objcopy`, each under a timeout, into an empty directory under `target/`; it stops at the first failure with the file's name. The oracle takes an image for each input, and no other |
| the session | the guard, which refuses TZEN 1 and an RDP level other than 0 before any write (`debug.rs:159`); from its success on, every end releases the board. A halt at reset, before the flash image runs (`:123`); the three windows zeroed; TIM6's clock enabled; the MPU's fences: the code window read-only, the data and stack windows, TIM6's page, no background region, HFNMIENA 1; DEMCR's VC_CORERESET 1, so that a core that a program's bug resets halts at once and the flash image never runs |
| the scrub | TIM6 first, reset through the RCC, then `EGR.UG`: a line still high would pend its interrupt again [RGYCN]. AIRCR.VECTCLRACTIVE [§D1.2.3 p.1462]; the built registers at their reset values, SYST_CSR 0, so that nothing counts or pends before the load; SHCSR whole, since a fault at an entry leaves its exception pended there [RNMTT §B3.24 p.124]; the fault status registers and DFSR cleared; the bytes of the data window that the last case changed, and the stack window zeroed |
| the load | the image, with zeros behind it as far as the last image reached; VTOR; the start state, SYST_CSR's start value first, then the core's registers through DCRSR |
| the run | DHCSR with C_HALT 1 and C_MASKINTS 0, then with C_HALT 0: one write may not change both [§D1.2.39 p.1536] |
| the end | S_HALT with DFSR's BKPT, S_LOCKUP, or at the limit S_SLEEP with no instruction retired between two polls; then a halt that keeps C_MASKINTS 0, unlike the runner's (`debug.rs:110-120`): with it set, VECTPENDING hides what pends [§D1.2.126 p.1679] |
| the collect | the registers, the system registers, and the data window; MPU_CTRL with each region's RBAR and RLAR; and S_RESET_ST, which a read clears [§D1.2.39 p.1532], gathered over every read of DHCSR since the run began |
| the bounds | a halt, a reset, and a register's transfer by `TIMEOUT`, 500 ms (`debug.rs:46`); a case by its limit, 300 ms, within which every program of the spike ended |
| the errors | each with the case's name: no end within the limit; a MemManage fault, which is an access outside the fences; fences that changed; a core that reset, by S_RESET_ST or a halt at the reset's catch; and under `--verify` two runs that differ |
| the self-test | before every record, as the ISA vectors' (`lib.rs:80`), four programs of `programs/selftest/` with outcomes worked by hand from the manual, constants of the oracle: PendSV pended and taken, an exception without a handler, a sleep, and a lockup with the case after it |

### The commands
`./x vectors programs inputs|record|expect|gen|list [--group G]`, and for `record` `--all` and `--verify`: each as
its ISA command, with groups for classes. `inputs`, `expect`, and `list` run natively in `sim-vectors`: `inputs`
writes the generated files, and `expect` writes each expected line and checks its claim. `record` runs under
`./x hw`: the script assembles, then `vectors-oracle programs record` runs, and no runner is built
(`tools/vectors/vectors.py:22`). Without the word `programs`, every command does what it does today. The docs
follow: `tests/vectors/README.md` with the layout and the protected paths, `specs/architecture/isa-vectors.md` and
`testing.md`, `hardware/fw/README.md`, `x`'s help, and the three crates' descriptions.

### What features 3b, 4, and 5 get
| For | What |
|---|---|
| the replays | the format crate's reader of `expected/`: per case its name, `needs`, the image, and the outcome, with the start state's table ([The replay](own-registers.md#the-replay-feature-3c)). A case of `scb` alone runs with 3c, `nvic` and `line` with 4, and `systick` and `sleep` with 5 |
| the replay's core | 4 priority bits, 126 interrupts, VTOR at the code window's start, no FPU in any case, and a BKPT that halts ([spike](spikes/board-programs.md#the-options-and-the-accesses)). The active bits and the fault status come as SHCSR, NVIC_IABRn, CFSR, HFSR, and BFAR, which aren't built: the replay compares them with the state by its seam |
| feature 4 | the line's stand-in: one register at 0x4000_100C that reads as written, its bit 0 the line of interrupt 49 |
| each of the three notes | sim's side of the coverage: its author measures the regions of the block's modules that the replay alone reaches and lists each region that it doesn't with the reason, and the milestone's mutation run shows a case that runs code without checking it. Not a gate check. Each author adds its tests' names to the lines of the statements' table that wait for them |

## What the plan covers
From three sides, each with its check and with what it can't show ([Decisions](#decisions)).

**The registers, by construction.** A table of the plan, a constant of `sim-vectors`, has a row per built register
([the parts built](README.md#the-parts-built)): its address, its block, whether it takes narrow accesses, and its
fields with their bits and kinds, each row at its section of DDI0553 §D1.2. The registers: ICSR, SHPR1 to SHPR3,
NVIC_ISERn, NVIC_ICERn, NVIC_ISPRn, NVIC_ICPRn, and NVIC_IPRn for the board's 126 interrupts, SYST_CSR, SYST_RVR, and
SYST_CVR. The sweep is generated from it. Of an array it takes every word: the privileged programs for each, and
the programs of the faults for its first and its last word:
- each field written with ones and with zeros and read back, each set bit with its clear bit, alone and together,
  and the bits of the interrupts 126 and 127;
- each load and store of each width at each lane. A load reads a value whose lanes differ, where the register can
  hold one; a store changes its lane, and a load of the word follows it. The plan's test checks both, and lists the
  registers that can't: SYST_CVR, which holds 0 once written;
- the same accesses in three modes, privileged in Thread mode, unprivileged, and in the SVCall handler, and at each
  address that the width doesn't divide. A program holds one mode and one kind of fault, so that its claim holds
  CFSR's exact value: the fault enables are 0, so every fault is HardFault's, whose handler marks, logs the stacked
  return address, exact for a fault [RQLHB §B3.18 p.105], and steps over the access. No access runs in HardFault or
  under FAULTMASK, where a fault would lock the core up [RTKCW §B3.31 p.143];
- one program of a single faulting access per block, which alone shows BFAR;
- `LDM`, `STM`, `LDRD`, and `STRD` over two built registers, one each;
- the eight unprivileged forms, `LDRT`, `STRT`, and the others, at ICSR from privileged Thread mode and from a
  handler, which the spike didn't run ([own-registers.md](own-registers.md#decisions)); their macro
  forms the address first, since a T form's offset ends at 255.

Where the manual leaves an outcome open, a narrow access of a word-only register, SysTick's two side effects of
one, and a set and a clear bit together, the board's outcome is the case's, and sim follows it, by the concept's
rule ([The core's own registers](concept.md#the-cores-own-registers)). No store holds an NMI bit of ICSR or clears
SYST_CSR's CLKSOURCE.

**The manual's statements, against its numbering.** DDI0553 labels each statement of part B, `R` for a rule and `I`
for information: RGYCN is the line's rule. `tests/vectors/programs/rules.txt` has a line per statement of both
kinds of the sections that this milestone builds: B2.1, B3.9, B3.10, B3.13, B3.18, B3.24, B3.25, B3.26, B3.32,
B3.35, B8.2, B8.3, B11.1, B12.1, and B12.2, 81 rules and 52 information statements. The information statements
count: B3.10 has no rule, and some hold behavior, the count and its reload (IVHDT), what each mask masks (IBNJG),
and a disabled interrupt (IBLWR). Left out, each built and tested by the exceptions milestone: B3.12, the faults;
B3.19, B3.22, and B3.30, the entry, the return, and the vector table; B3.31, the escalation, on which every fault of
the sweep rests; and B3.33, the lockup. B2.2, sleep on exit, isn't built. A line is the section, the label, and one
of five dispositions with its detail: `cases`, with the cases that show the statement; `test`, with the feature,
3a, 3b, 4, or 5, whose author's test shows what the board can't record
([spike](spikes/board-programs.md#what-the-board-cant-record)) and with what it must show, to which that author
adds the test's name; `not-built`, with the decision; `definition`, with nothing to observe; and `exceptions`, with
the exceptions milestone's test. The author of 2b writes every line.

The designed programs, 2a's, each named in the table. They start from the spike's programs, rewritten where one
breaks a rule: no program reads NVIC_IABRn, the timer's `EGR` or `SR`, or the fault status.

| Programs | Show | Statements | Needs |
|---|---|---|---|
| `pend` | PendSV and SysTick's exception, pended by ICSR, are taken before the next mark; the handler logs ICSR, its `EXC_RETURN`, and its frame's words but the return address, from the main and from the process stack; a clear bit takes a pending one back | RKLWH [§B3.18 p.104] | scb |
| `preempt` | a handler pends an interrupt of higher priority, which preempts it: RETTOBASE 0 in it and `EXC_RETURN` to Handler mode; one of equal priority waits; PendSV of lower priority follows the return as a tail chain | RRKCQ [§B3.13 p.93], RFKXX [§B3.26 p.127] | scb, nvic |
| `order` | four exceptions pended under PRIMASK, an interrupt of the NVIC's last word among them, run by priority, then by number, on one frame | RCQRV [§B3.13 p.95] | scb, nvic |
| `enable` | an interrupt pended while disabled waits and is taken once enabled; the clear registers take both back | RCCVJ, RXNQW, IBLWR [§B12.2 p.294] | scb, nvic |
| `line` | the line's rule clause by clause on TIM6, as the spike's table has it, the active state shown by the pending bit | RGYCN, IWTFS [§B12.2 p.294] | scb, nvic, line |
| `wfi`, `wfe`, `event` | `WFI` sleeps to SysTick's exception and stays awake for a pending one that PRIMASK masks; `SEV`'s event keeps `WFE` awake, and that masked exception doesn't wake it; an entry and a return set the event register; two cases end asleep | RHRMJ, RHDXV, RNNDK, RBPBR [§B2.1 p.63-64] | scb, sleep, systick |
| `wraps`, `reload0`, `cvr-write` | ten of SysTick's exceptions and ten COUNTFLAGs counted; the flag's two clears; a reload of 0, the count read once it stands; a write of SYST_CVR while the count runs pends nothing | RTLGK, RTTFT, IVHDT, IVDJQ [§B11.1 p.290-291] | scb, systick |
| `faultmask` | a return from an exception clears FAULTMASK | RSKBJ [§B3.32 p.145] | scb |
| `frame` | an `SVC`'s frame on a process stack inside the System Control Space, below; no claim | RRJHJ [§B8.2 p.267] | nvic |

`frame` records what the M33 does where the manual gives two ways, a BusFault or the access done. It and `unframe` are
the two programs whose stack leaves the stack window, as their entries of the plan say. Privileged Thread mode sets
the four flags, Q too, and registers with a nonzero high nibble in each byte, moves the process stack to the address
of NVIC_IPR16, by its name, and makes an `SVC`: the frame's eight words, R0 to R3, R12, LR, the return address, and
the xPSR, land on NVIC_IPR8 to NVIC_IPR15, the priorities of the interrupts 32 to 63, of which none is enabled or
pending. A store there is harmless and shows in its register, four bits of each byte. The handler runs on the main
stack, marks, and ends at its BKPT, without a push and without a return. The outcome shows the stores done, in the
eight registers with the end in the handler, or the fault: STKERR in CFSR, the end at the handler of an unexpected
exception with HardFault's number in the log, and the registers unchanged (RNSWG). It can't show the frame's loads at
a return: a second program, `unframe`, 2b's, returns from an exception with the process stack in those registers, and
its outcome tells the loads done from UNSTKERR
([nvic.md](nvic.md#a-frames-load-and-a-vectors-load-at-these-registers)). It has no claim either, and goes to the
human with `frame`. The scrub sets the priorities, SHCSR, and the fault status back. The outcome goes to the lead and
the human before a replay follows it. The record of 2026-12-23 shows the fault, STKERR with the registers unchanged,
which feature 3b builds ([own-registers.md](own-registers.md#decisions)).

**The due decision's combinations, generated.** One case per rule doesn't cover the priority model. A family has a
case per row of a covering design over four columns: the exception (PendSV, SysTick's exception, an enabled
interrupt, or a disabled one); a second pending exception (none, or one of lower, of equal, or of higher priority);
the mask (none, PRIMASK, FAULTMASK, or BASEPRI below, at, or above the exception's priority); and the mode (Thread,
or the SVCall handler at a lower, the same, or a higher priority than the exception's). The second is of the first's
block, SysTick's exception with PendSV and an interrupt with an interrupt, so that the rows of `scb` alone run with
feature 3b; where the two are equal, the second's number lies once below and once above the first's. Each case
pends under the mask, logs ICSR there, lifts the mask, and returns, with a mark between. Its log is the order of
the handlers, with VECTPENDING under each mask and in each mode, which the spike showed under PRIMASK and in a
handler alone; its claim is each handler's phase by the manual's rule [§B3.13 p.93-95, §E2.1.128 p.1978-1979]. The
rows are `design`'s (`crates/sim-vectors/src/design.rs:15`), every pair of levels of every two columns, at least
24; and the mask with the mode in full for PendSV alone, 24 more, since the decision compares one priority with
both: about 50 cases. The ISA plan's triples are tied to an encoding's rows and don't fit
(`crates/sim-vectors/src/plan/triples.rs:16`).

Waking is a second decision of the same kind: `WFI` leaves PRIMASK out of it alone, and `WFE` counts every mask
[RHRMJ, RNNDK §B2.1 p.63-64]. A second family runs `WFI` and `WFE` with one pending exception over the masks and
the modes, about a dozen cases; a case that ends asleep takes its whole limit.

**What the families above only sample, generated in full** (the human, 2026-12-23). Three more families:
- **Every interrupt, end to end:** a case per interrupt 0 to 125. It gives the interrupt a priority, pends it while
  disabled, which waits, enables it, which takes it before the next mark, and its handler logs its number from
  IPSR, ICSR, and its pending bit; behind the return it disables it and takes a pending bit back by NVIC_ICPRn
  [RCCVJ, RXNQW, IBLWR §B12.2 p.294].
- **All sixteen priority levels:** two pending exceptions at each pair of levels, once PendSV with SysTick's
  exception and once two interrupts, the log the order of the handlers [RCQRV, RRKCQ §B3.13 p.93-95]; and one
  pending exception at each level under each value of BASEPRI, taken or held [§B3.32 p.144-145], once PendSV and
  once an interrupt. A program holds one first level with its sixteen seconds, so that the files stay small.
- **Deeper sequences:** preemption three deep and tail chains of three, each over the six orders of three
  priorities, with ties by number [RFKXX §B3.26 p.127]; and SysTick over more reloads and over ENABLE with TICKINT,
  counted by exceptions and by COUNTFLAG [IVHDT, IVDJQ §B11.1 p.290-291].

**What the diff read found uncovered,** programs too, while the board is there: an interrupt disabled while active,
which stays active to its return [IBLWR §B12.2 p.294], and one that its handler pends again; all 24 rows of waking,
`WFI` under PRIMASK in a handler of lower priority among them; two masks at once, PRIMASK or FAULTMASK with BASEPRI;
a priority that changes while its exception is active; and a mask set in a handler, which its return keeps but for
FAULTMASK [RSKBJ §B3.32 p.145]. Two of SysTick stay authors' tests of feature 5, each a `test` line at IVHDT, since
cycles decide what a program would see: a new reload other than 0 while the count runs, and a count that stops and
goes on.

| Side | Its check | What it can't show |
|---|---|---|
| the registers | tests of the plan that every field, and every register, width, lane, mode, and direction, has a case, and that each access shows its lane | that the table has every register and field, which the reads compare with §D1.2; an address without a built register, the words of the interrupts from 128 on among them ([nvic.md](nvic.md#the-registers)), and PENDNMISET, where sim differs by decision; SYST_CVR's count; BFAR at each access |
| the statements | tests of the plan: every line has a disposition; each case a line names exists and names the statement; every designed program names one; and a `test` line of a feature that is built has its test's name, by the plan's set of built features, as the replay has its blocks. `tools/vectors/rules.py`, run by `uv run --no-project`, compares the table's labels with a dump of the manual by `pdftotext` in `./x env`, under `target/`, prints each section's count, and names each statement without a line and each line without a statement. The diff reads run it: the manual isn't in the repository | more than one instance per statement; what has no label: the registers' descriptions, the sweep's, and the pseudocode, which the exception model's model tests follow |
| the families | tests of the plan that the two designs' rows show every pair, and that each further family holds every member: each interrupt, each pair of levels, each order of three | every triple of the designs' columns; a line for each interrupt, since TIM6's is the one that a program drives; priority grouping, which isn't built |

## For the board's next record
Cases that a later read asks for, collected for one session with the board, which the human has unplugged
([Decisions](#decisions)):
- narrow stores of ICSR and of an SHPR from a register with bits above the store's width: the sweep stores from a
  register without them, so a simulator that wrote them too would pass the replay (feature 3c's diff read; feature
  3b's own tests hold the rule).

## Where a number is needed
| Number | Value | Kind |
|---|---|---|
| a case | 168 ms with both windows read in full, 81 ms trimmed; its limit 300 ms, which a case that ends asleep takes whole | measured ([spike](spikes/board-programs.md#what-it-costs)); each of the spike's programs ended within the limit |
| the cases | 721: 29 designed, 2a's; of 2b's, 241 of the registers, 2 of the unprivileged forms, 73 of the due decision, 72 of waking, 126 of the interrupts, 64 of the levels with 1 024 combinations, 54 of the sequences, 29 of SysTick, 30 of what changes while an exception is active, and `unframe` | counted |
| a record | 342 to 400 s for the 721 with `--verify`, 1 442 runs | measured |
| an image | 568 bytes of table, the handler of an unexpected exception, and a program of up to 7 KiB; 2.6 ms per KiB written | measured, and an estimate |
| the assembler | 721 files, three commands each: seconds | measured with the record |
| the committed files | `results/` 1.76 MB and `expected/` 1.72 MB for the 721, the generated inputs 0.73 MB | measured |
| the stacked return address of PendSV behind the store's barriers and behind `CPSIE` and its ISB | not sim's, by the spike's table; the address goes into 2a's report | 2a's author measures it with a program of its own, which is no case |

A record of over five minutes takes the spike's trim, the fences at the bytes that a program uses; the format stays.

## Tests that decide "done"
By the layers of the [test concept](../../architecture/testing.md); all but the board's are unit tests, and
`./x gate` passes on each part's finished tree.

| Of | Tests | Part |
|---|---|---|
| the format | a result and an expected line read back as written; a reader rejects an unknown, a repeated, and an out-of-order key; the hash changes with a byte of the input and of each shared file; what an outcome leaves out; the start state's table | 2a |
| the inputs | every file of `inputs/` is the plan's or a designed program that the plan names; each rule of a program fails its test on a text that breaks it, and the test refuses a line that it doesn't know; each `needs` holds against its file's text; each handler's name is the table's; each expected line's hash is its input's | 2a |
| the mode, on a fake core | every region: the session's and a case's accesses in their order, each end, each error of the record, a port that fails at each access, the release after an error, and no write to flash memory or to a FLASH register. The fake reads the debug registers' fields from the manual, as the runner's does (`hardware/fw/host/vectors-oracle/src/tests.rs:19`), clears S_RESET_ST at a read, and hides VECTPENDING under C_MASKINTS, so that a mode without either fix fails; it is a file of its own | 2a |
| the plan | the committed generated files are the plan's, byte for byte; the checks of [What the plan covers](#what-the-plan-covers); each committed expected outcome holds its case's claim | 2a for the claims, 2b |
| the board | the self-test; a record of every group with `--all --verify`; a second record with the same files; and the spike's logs in the cases that its programs became, but where a rule changed the program. A fake core can't show that the accesses drive a real core, any outcome, or that two runs agree; these runs do | each part |

## Changes of another author's tests
None: the commands are a word of their own, the files a directory of their own, and the fake core a file of its own;
a test module joins its crate by one `mod` line.

## Risks
| Risk | What holds it |
|---|---|
| a program reaches the PPB unfenced ([spike](spikes/board-programs.md#a-program-under-the-runner)): a program's bug could write AIRCR or the MPU | the register table is the fence, and the text's test refuses what it doesn't know; the collect reads the fences and S_RESET_ST, and a reset halts at its catch, so the flash image never runs; flash memory's registers lie outside the fences and need their keys |
| a case sees the case before it | the spike ran 256 pairs of 16 programs without a difference; the scrub resets TIM6 first and sets SHCSR back, a `WFE` sets the event register itself, and `--verify` runs the reverse order |
| an image isn't its input's: a file of an earlier run | the script assembles into an empty directory, and the oracle takes an image for each input and no other. Another assembler's version changes no hash: the image in the result is what the board ran, and the replay runs it |
| a program breaks a rule in a spelling that the text's test doesn't know | the test accepts a list and refuses the rest; the designed programs are about 25 files, which both reads read |
| a case that depends on cycles passes the record and fails feature 5's replay | the rules of a program and the two reads; such a case then leaves by the human's decision, as any protected input |
| the cases bind sim where the manual is open, before sim's code exists | a case that a later design contradicts leaves by the human's decision alone; `frame`, whose stores reach the System Control Space, goes to the human first |
| the format lacks what a replay needs | it follows [The replay](own-registers.md#the-replay-feature-3c); a change records again in a minute, with the board attached |
| every region counts in `sim-vectors` and in `vectors-oracle` (`Cargo.toml:27`, `hardware/fw/Cargo.toml:25`) | the plan writes text and holds no encoder; each branch of the mode needs a fake that takes it |

## Mechanisms added, each with what it replaces
None replaces another: the programs' files and their module of the format crate stand beside the ISA vectors' three
files; the two tables and the plan of programs beside the ISA plan; the program mode of `vectors-oracle` with its
self-test beside the runner's batches; and `./x vectors programs`, with its assembling at `record`, and
`tools/vectors/rules.py` are new.

## What it deletes
Nothing. The spike's programs and its host tool stay, as the evidence that its report cites.

## Changes after the design read
The design read's 29 findings (2026-12-23), none large, folded in, with two changes that feature 3b's read asked
for: the outcome leaves the stack window out, and no program reaches a register that isn't built. The feature is two
parts, since it is too large for one author. In the mode: the halt keeps C_MASKINTS 0; S_RESET_ST is gathered; a
reset halts at its catch; the scrub resets TIM6 first, sets SHCSR back, and zeroes the code window's tail; the
update flag is set for every case; and every end releases the board. In the files: the start state is one table;
126 handler names with a macro for a handler's head; no literal pool; the board's identity in the results; a script
assembles. In the rules: the text's test accepts a list; the line's barrier has its read back; the stacks stay in
their window; a program stops its timer. In the plan: a sweep's access shows its lane, and its program holds one
kind of fault; the information statements have lines too; a `test` line of a built feature needs its test's name;
the family's second exception, its ties, and an interrupt of the last word; a family of waking; and programs for
RTTFT, RSKBJ, and RBPBR. The read found the register table complete, that `frame` can't harm the board, and that no
write of the host reaches a FLASH register.

## Decisions
The human's, 2026-12-23:
- The debugger alone runs a case: no mode of `vectors-runner` on the board and no protocol, in place of "the
  protocol, the runner's mode" of the milestone's row. Not a mode of the runner, whose collect is an NMI pended
  through ICSR and whose vector table is its own, both of which a case needs for itself. Why: the spike ran every
  program without code on the board, and the board is needed for `record` alone, as for the ISA vectors: the
  outcomes are committed, and the gate replays them without a board.
- What the cases cover is the milestone's decision ([milestone](README.md#decisions)): the registers' sweep, the
  table of the manual's rules, and the family of the due decision, which
  [What the plan covers](#what-the-plan-covers) designs, and in features 3b, 4, and 5 the measurement of what the
  replay alone reaches.
- A program is an assembly file with the shared macros, as the spike's are, and the assembler runs at `record`
  alone. Not a builder in Rust over the ISA's descriptions, the first draft's way. Why: a program is a dozen lines,
  and nothing then composes an instruction's word or checks it by hand.
- The plan covers in full what it sampled: every interrupt end to end, every word of the registers' arrays, every
  pair of the sixteen priority levels and each level under each BASEPRI, and sequences three deep, by further
  generated families. Why: 220 programs took an array's first and last word, a handful of the 126 interrupts, and
  three relations of two priorities.
- Two tests of part 2a change with part 2b, each agreed by itself: `list_names_the_programs` counts every program
  of the plan, where it counted the designed ones; and the test of the recorded outcomes runs once for each group,
  with its assertions as they were, since one test over 607 programs went over the watchdog's 300 ms under load
  (2026-12-24). The dev profile builds `sim-vectors-format` with `opt-level = 2`, as it builds `sim-vectors`.
- The board is free as early as possible: 2b is built beside 2a, one session records every case, and a result
  holds the whole collect. A case that a later feature finds missing or wrong waits for one short session at the
  milestone's end, or takes an author's test.
- The human may unplug the board at any time. An agent that finds it gone, also in the middle of a run, waits
  until it is connected again and then continues, with the cut record run again from its start; it doesn't stop,
  and it works around nothing. The probe is the USB device 0483:374e.
- The cases cite the board that recorded them, a second NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` 0x3007_6482; the ISA
  vectors keep theirs, 0x2001_6482. Why: the spike recorded every ISA input again on it, with the same results
  ([spike](spikes/board-programs.md#the-chip-is-another-revision)).
