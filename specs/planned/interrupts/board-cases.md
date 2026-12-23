# Feature 2: the three blocks' cases on the board

Status: drafted (2026-12-23), before its design read. The human decided the mode, the coverage, the board, and that
a program is an assembly file ([Decisions](#decisions)). Milestone: [interrupts](README.md). It builds on feature 1
(966efab53) and on its spike ([report](spikes/board-programs.md)), whose sections the statements about the board
name. Nothing of sim's product crates changes.

Oracle tests: the STM32U575's outcomes, which this feature records under `tests/vectors/programs/expected/`, named
here by their commit once they exist; for its own code, the debug registers' fields [DDI0553 rB.z §D1.2.39
p.1531-1537], worked by hand.

## Goal
The cases of [The board's cases](concept.md#the-boards-cases) exist: short programs in files, each with the outcome
that the board gave it. The board is needed for `record` alone, as for the ISA vectors: the outcomes are committed,
and the replays of features 3b, 4, and 5 run them in the gate without a board. Done when:
- every case is an assembly file under `tests/vectors/programs/inputs/`: `./x vectors programs inputs` writes the
  plan's generated cases, the committed files are the plan's, byte for byte, and the plan names each designed one;
- the plan's tests hold [what it covers](#what-the-plan-covers): every field and access of the built registers has a
  case, every rule of the manual's sections has a disposition, and the due decision's family shows every pair;
- `./x vectors programs record` assembles the cases and runs them on the STM32U575 by the debugger alone, after a
  self-test; `--verify` runs each twice, the second time in the reverse order, with equal outcomes; a result holds
  the bytes that the board ran, so that nothing in the gate needs an assembler;
- `./x vectors programs expect` writes the expected outcomes from the results alone, and fails where a result doesn't
  hold its case's claim;
- the cases are recorded, twice with the same files, and committed;
- in this mode the oracle writes no flash memory, no option byte, and no FLASH register, and releases the board;
- the ISA vectors' commands, files, and tests stay as they are, and `./x gate` passes.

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
`crates/sim-vectors/src/items/tests.rs:412`). `inputs/`, the two shared files, and `expected/` are protected paths,
as the ISA vectors' are; any record may rewrite `results/`.

| Part | What it holds |
|---|---|
| an input | an assembly file, `inputs/<group>/<case>.s`, whose name is the case's: the program and its handlers, a dozen lines to a hundred, in the macros of `programs/common.inc`. That file holds what the cases share: the vector table, the registers' names, the log's macros, and the handler of an exception that the program doesn't expect; `programs/link.ld` gives that handler to each vector without one |
| the image | the bytes from the code window's start, which the assembler makes of an input at `record`: the vector table of 16 + 126 entries, its first two words the main stack's top and the entry, as a reset reads them; the handler of an unexpected exception, which logs the exception's number and the fault status and ends the case at a BKPT of its own; and the program. The window's start has the table's natural alignment, 1 KiB [§B3.30 p.141] |
| the start state | one for every case, so no input holds a state: the reset values, but SYST_CSR's CLKSOURCE 1, which sim reads ([the parts built](README.md#the-parts-built)); R10 the log's pointer at the data window's start and R11 the System Control Space's base; the stack pointer and the entry from the image's table. A program sets the rest by its instructions: its masks, its mode, its stack, the priorities, the enables. A case starts in Thread mode: the debugger can't write IPSR ([spike](spikes/board-programs.md#what-a-case-sees-of-the-setup)) |
| `needs` | the blocks that the case waits for, `scb`, `nvic`, `systick`, `line`, and `sleep`: the plan derives them for a generated case and names them for a designed one, and a test holds them against the registers and instructions of the file's text. The line is TIM6's `DIER.UIE`, the line of interrupt 49 once the host has set `SR.UIF` ([spike](spikes/board-programs.md#a-line-that-a-program-can-raise-and-lower)); not the EXTI's software trigger, whose interrupt comes one instruction late behind the barriers |
| a result | the name; the hash of the input, which is its file's bytes with the two shared files' (`input_hash`, `crates/sim-vectors-format/src/lib.rs:138`); the image; and the outcome. A changed input records again |
| an expected line | the name, `needs`, the hash, the image, and the outcome: all that a replay reads |
| an outcome | the end, `bkpt <n>`, `lockup`, or `sleep`; then what differs from the start state: an ISA outcome's words with the changed bytes of the data and stack windows ([an outcome](../../../tests/vectors/README.md#an-outcome)), and the words of ICSR, SHPR1 to SHPR3, SHCSR, NVIC_ISERn, NVIC_ISPRn, NVIC_IABRn, NVIC_IPRn, SYST_CSR, SYST_RVR, CFSR, and HFSR, with BFAR and MMFAR where their valid bit is set. Left out, for the oracle and the replay alike ([spike](spikes/board-programs.md#recommendation)): SYST_CVR, ICSR's ISRPREEMPT, its RETTOBASE at an end in Thread mode, and the debugger's registers |

One format crate reads both kinds: `sim-vectors-format` gains a module behind `alloc`, which reuses the outcome's
words, the windows, and the hash; the runner builds the `core` part alone, as today.

### How a program is written
In assembly, for the pinned assembler of the Arm GNU toolchain (`env/versions.toml:15`), as the spike's programs are
([programs](spikes/board-programs/README.md)): its PendSV case is twelve lines, a mark, the store that pends, a
mark, and the BKPT, then the handler with its mark, ICSR, and `EXC_RETURN` into the log. The designed programs are
such files, written by hand, and start from the spike's. A generated case is a file too: the plan writes each of its
accesses as a call of a macro, a line each. So `inputs` stays one native command from the plan alone, a unit test
holds the committed files as it holds the ISA vectors' inputs (`check_committed`,
`crates/sim-vectors/src/inputs/tests.rs:133`), and every case reads as its source.

The assembler runs at `record` alone, in the container of `./x hw`, where the spike ran it: the tool assembles each
input into an empty directory, and the oracle loads each image and writes it into its result. From there `expect`
and the replays take the image, so no unit test and no check of the gate needs an assembler, and a replay runs the
bytes that the board ran. A test holds each expected line's hash against its input's files: an input that changed
without a record fails the gate.

Not a builder in Rust over the ISA's descriptions, the draft's way: about 30 methods that compose an instruction's
word, each to check by hand against the manual, for programs of a dozen lines. Not the assembler at `inputs` with
the words committed as the input: the check that they are current would need the assembler in the gate.

The rules of a program, each held by the shared macros and by a test over every input's text:

| Rule | What holds |
|---|---|
| the log | R10 points into the data window, and a mark is one store with its increment, so that a mark that a handler preempts stays whole; no line of a program names R10 or R11, which no entry stacks, but through the macros |
| the barriers | a DSB and an ISB follow each store to the System Control Space and to the line, and an ISB follows each `CPSIE` and each `MSR` to a mask: the macros hold them, and the test refuses each of these instructions outside a macro. Without them the M33 runs one to four instructions before it takes an exception ([spike](spikes/board-programs.md#what-a-program-must-wait-for)), where sim takes it at the first boundary: no case shows that difference |
| the addresses | outside its windows a program reaches a register by its name of the register table alone, and TIM6's `DIER`: the test holds the shared file's names against the table and refuses an address written as a number. No fence keeps a program from the PPB ([spike](spikes/board-programs.md#a-program-under-the-runner)), so the table is the fence |
| no cycles | no program logs SYST_CVR, a wait polls a flag or a count in memory, and a delay is a multiple of what it waits for; the reads check it |
| the event register | a program with a `WFE` starts with `SEV` and `WFE`: no debugger's write reaches that register |

A claim is what the plan says that a case shows: its end, the count of its faults, and, of a designed program and of
a row of the family, the marks of its log in their order.

### The mode of the host tool
A module of `vectors-oracle` beside the runner's batches, on the debugger's raw accesses
(`hardware/fw/host/vectors-oracle/src/debug.rs`). It loads no runner, so the core stays at its reset clock, and not
even `FLASH_ACR` is written ([spike](spikes/board-programs.md#recommendation)).

| Step | What the host does |
|---|---|
| the session | the guard, which refuses TZEN 1 and an RDP level other than 0 before any write (`debug.rs:159`); a halt at reset, before the flash image runs (`:123`); the three windows zeroed; TIM6's clock enabled; the MPU's fences: the code window read-only, the data and stack windows, TIM6's page, no background region, HFNMIENA 1 |
| the scrub | AIRCR.VECTCLRACTIVE [§D1.2.3 p.1462]; the built registers at the cases' defaults; the fault status registers and DFSR cleared; TIM6 reset through the RCC, then `EGR.UG` where the case needs the line; the bytes that the last case changed zeroed |
| the images | before the oracle starts, the tool assembles each input by the container's pinned `arm-none-eabi-as`, `-ld`, and `-objcopy`, each under a timeout, into an empty directory under `target/`; the oracle takes an image for each input, and no other |
| the load | the image; VTOR; the one start state, SYST_CSR first, then the core's registers through DCRSR |
| the run | DHCSR with C_HALT 1 and C_MASKINTS 0, then with C_HALT 0: one write may not change both [§D1.2.39 p.1536] |
| the end | S_HALT at a BKPT, S_LOCKUP, or at the limit S_SLEEP; then a halt |
| the collect | the registers, the system registers, and both windows; MPU_CTRL and S_RESET_ST |
| the release | as today (`:146`), after an error too |
| the bounds | a halt, a reset, and a register's transfer by `TIMEOUT`, 500 ms (`debug.rs:46`); a case by its limit, 300 ms, within which every program of the spike ended |
| the errors | each with the case's name: no end within the limit; a MemManage fault, which is an access outside the fences; fences that changed, or a core that reset; and under `--verify` two runs that differ |
| the self-test | before every record, as the ISA vectors' (`lib.rs:80`), four cases with outcomes worked by hand from the manual: PendSV pended and taken, an exception without a handler at the handler of an unexpected one, a sleep, and a lockup with the case after it |

### The commands
`./x vectors programs inputs|record|expect|gen|list [--group G]`, and for `record` `--all` and `--verify`: each as
its ISA command, with groups for classes. `inputs`, `expect`, and `list` run natively in `sim-vectors`: `inputs`
writes the generated files, and `expect` writes each expected line with its `needs` and checks its claim. `record`
runs under `./x hw`: it assembles the inputs, then runs `vectors-oracle programs record`, and builds no runner
(`tools/vectors/vectors.py:22`). Without the word `programs`, every command is the ISA vectors' alone, text for text.

### What features 3b, 4, and 5 get
| For | What |
|---|---|
| the replays | the format crate's reader of `expected/`: per case its name, `needs`, the image, and the outcome, with the one start state ([The replay](own-registers.md#the-replay)). A case of `scb` alone runs with 3b, `nvic` and `line` with 4, and `systick` and `sleep` with 5 |
| the replay's core | 4 priority bits, 126 interrupts, VTOR at the code window's start, no FPU in any case, and a BKPT that halts ([spike](spikes/board-programs.md#the-options-and-the-accesses)). The active bits come as SHCSR and NVIC_IABRn, which aren't built: the replay compares them with the state by its seam |
| feature 4 | the line's stand-in: one register at 0x4000_100C that reads as written, its bit 0 the line of interrupt 49 |
| each of the three notes | sim's side of the coverage: its author measures the regions of the block's modules that the replay alone reaches and lists each region that it doesn't with the reason, and the milestone's mutation run shows a case that runs code without checking it. Not a gate check |

## What the plan covers
From three sides, each with its check and with what it can't show ([Decisions](#decisions)).

**The registers, by construction.** A table of the plan, a constant of `sim-vectors`, has a row per built register
([the parts built](README.md#the-parts-built)): its address, its block, whether it takes narrow accesses, and its
fields with their bits and kinds, each row at its section of DDI0553 §D1.2. The registers: ICSR, SHPR1 to SHPR3,
NVIC_ISERn, NVIC_ICERn, NVIC_ISPRn, NVIC_ICPRn, and NVIC_IPRn for the board's 126 interrupts, SYST_CSR, SYST_RVR, and
SYST_CVR. The sweep is generated from it:
- per register, each field written with ones and with zeros and read back, each set bit with its clear bit, alone
  and together, and the bits of the interrupts 126 and 127;
- per register, of an array its first and its last word, each load and store of each width at each lane, and at each
  address that the width doesn't divide, in three modes: privileged in Thread mode, unprivileged, and in a handler;
- the eight unprivileged forms, `LDRT`, `STRT`, and the others, at ICSR from privileged Thread mode and from a
  handler, which the spike didn't run ([own-registers.md](own-registers.md#open-for-the-human), 1).

One program makes a register's accesses of one mode and logs each, as the spike's `systick-widths` makes 14; a
fault's handler marks it and steps over the access. Where the manual leaves an outcome open, a narrow access of a
word-only register, SysTick's two side effects of one, and a set and a clear bit together, the board's outcome is the
case's, and sim follows it, by the concept's rule ([The core's own registers](concept.md#the-cores-own-registers)).
No store holds an NMI bit of ICSR or clears SYST_CSR's CLKSOURCE.

**The manual's rules, against its numbering.** DDI0553 labels each statement of part B, with `R` for a rule: RGYCN is
the line's. `tests/vectors/programs/rules.txt` has a line per rule of the sections that this milestone builds: B2.1,
B3.9, B3.10, B3.13, B3.18, B3.24, B3.25, B3.26, B3.32, B3.35, B8.2, B8.3, B11.1, B12.1, and B12.2, 81 rules by the
lead's count, which holds against the parts built. Left out: B2.2, sleep on exit, which isn't built; and B3.19, B3.22,
and B3.30, the entry, the return, and the vector table, which the exceptions milestone built and each interrupt's
case replays with its frame. A line is the section, the label, and one of five dispositions with its detail: `cases`,
with the cases that show the rule; `test`, with the feature, 3b, 4, or 5, whose author's test shows what the board
can't record ([spike](spikes/board-programs.md#what-the-board-cant-record)) and with what it must show, to which that
author adds the test's name; `not-built`, with the decision; `definition`, with nothing to observe; and `exceptions`,
with the exceptions milestone's test. This feature's author writes every line.

The designed programs, about 20 cases, each named in the table:

| Programs | Show | Rules | Needs |
|---|---|---|---|
| `pend` | PendSV and SysTick's exception, pended by ICSR, are taken before the next mark; the handler logs ICSR and its `EXC_RETURN`, from the main and from the process stack; a clear bit takes a pending one back | RKLWH, RQLHB [§B3.18 p.104-105] | scb |
| `preempt` | a handler pends an interrupt of higher priority, which preempts it, with `EXC_RETURN` to Handler mode; one of equal priority waits; PendSV of lower priority follows the return as a tail chain | RRKCQ [§B3.13 p.93], RFKXX [§B3.26 p.127] | scb, nvic |
| `order` | four exceptions pended under PRIMASK run by priority, then by number, on one frame | RCQRV [§B3.13 p.95] | scb, nvic |
| `enable` | an interrupt pended while disabled waits and is taken once enabled; the clear registers take both back | RCCVJ, RXNQW [§B12.2 p.294-295] | nvic |
| `line` | the line's rule clause by clause on TIM6, as the spike's table has it | RGYCN [§B12.2 p.294] | nvic, line |
| `wfi`, `wfe` | `WFI` sleeps to SysTick's exception and stays awake for a pending one that PRIMASK masks; `SEV`'s event keeps `WFE` awake, and that masked exception doesn't wake it; two cases end asleep | RHRMJ, RHDXV, RNNDK [§B2.1 p.63-64] | sleep, systick |
| `wraps`, `reload0` | ten of SysTick's exceptions and ten COUNTFLAGs counted; the flag's two clears; a reload of 0 | RTLGK, RTTFT [§B11.1 p.290] | systick |
| `frame` | an `SVC`'s frame on a process stack inside the System Control Space, below; no claim | RRJHJ [§B8.2 p.267] | nvic |

`frame` records what the M33 does where the manual gives two ways, a BusFault or the access done. Thread mode, on a
process stack at 0xE000_E440, makes an `SVC`: the frame's eight words, R0 to R3, R12, LR, the return address, and the
xPSR, land on NVIC_IPR8 to NVIC_IPR15, the priorities of the interrupts 32 to 63, of which none is enabled or pending.
A store there is harmless and shows in its register, four bits of each byte. The handler runs on the main stack,
marks, and ends at its BKPT, without a push and without a return. The outcome shows the stores done, in the eight
registers with the end in the handler, or the fault: STKERR in CFSR, the end at the handler of an unexpected exception
with HardFault's number in the log, and the registers unchanged (RNSWG). The scrub sets the priorities and the fault
status back. The outcome goes to the lead and the human before a replay follows it: it decides
[own-registers.md](own-registers.md#open-for-the-human), 2.

**The due decision's combinations, generated.** One case per rule doesn't cover the priority model. A family has a
case per row of a covering design over four columns: the exception (PendSV, SysTick's exception, an enabled
interrupt, or a disabled one); a second pending exception (none, or one of lower, of equal, or of higher priority);
the mask (none, PRIMASK, FAULTMASK, or BASEPRI below, at, or above the exception's priority); and the mode (Thread,
or the SVCall handler at a lower, the same, or a higher priority than the exception's). Each case pends under the
mask, logs ICSR there, lifts the mask, and returns, with a mark between. Its log is the order of the handlers, with
VECTPENDING under each mask and in each mode, which the spike showed under PRIMASK and in a handler alone; its claim
is each handler's phase by the manual's rule [§B3.13 p.93-95, §E2.1.128 p.1978-1979]. The rows are `design`'s
(`crates/sim-vectors/src/design.rs:15`), every pair of levels of every two columns, at least 24; and the mask with
the mode in full for PendSV alone, 24 more, since the decision compares one priority with both: about 50 cases. The
ISA plan's triples are tied to an encoding's rows and don't fit (`crates/sim-vectors/src/plan/triples.rs:16`).

| Side | Its check | What it can't show |
|---|---|---|
| the registers | a test of the plan that every field, and every register, width, lane, mode, and direction, has a case | that the table has every register and field, which the reads compare with §D1.2; an address without a built register and PENDNMISET, where sim differs by decision; SYST_CVR's count; the words of the interrupts from 128 on, until feature 4's note says whether they are built |
| the rules | tests of the plan that every line has a disposition, that each case a line names exists and names the rule, and that every designed program names a rule; `tools/vectors/rules.py`, which compares the table's labels with a dump of the manual by `pdftotext` in `./x env`, prints each section's count, and names each rule without a line and each line without a rule. The design read and the diff read run it: the manual isn't in the repository | more than one instance per rule; the rules without a label, which are the registers' descriptions, the sweep's, and the pseudocode, which the exception model's model tests follow |
| the family | a test of the plan that the rows show every pair | every triple; more than one exception number per kind; priority grouping, which isn't built |

## Where a number is needed
| Number | Value | Kind |
|---|---|---|
| a case | 168 ms with both windows read in full, 81 ms trimmed; its limit 300 ms, which a case that ends asleep takes whole | measured ([spike](spikes/board-programs.md#what-it-costs)); each of the spike's programs ended within the limit |
| the cases | about 120 of the registers, 50 of the family, and 20 designed | an estimate; the author reports the count |
| a record | about 35 s, and 70 s with `--verify` | an estimate from the rows above |
| an image | 568 bytes of table, the handler of an unexpected exception, and a program of up to 7 KiB; 2.6 ms per KiB written | measured, and an estimate |
| the assembler | about 190 files, three commands each: seconds | an estimate |

A record of over five minutes takes the spike's trim, the fences at the bytes that a program uses; the format stays.

## Tests that decide "done"
By the layers of the [test concept](../../architecture/testing.md); all but the board's are unit tests, and
`./x gate` passes on the finished tree.

| Of | Tests |
|---|---|
| the format | a result and an expected line read back as written; a reader rejects an unknown, a repeated, and an out-of-order key; the hash changes with a byte of the input and of each shared file; the outcome's left-out parts |
| the inputs | the committed generated files are the plan's, byte for byte; every file of `inputs/` is the plan's or a designed program that the plan names; each rule of a program fails its test on a text that breaks it; each `needs` holds against its file's text; each expected line's hash is its input's |
| the plan | the three checks of [What the plan covers](#what-the-plan-covers); each committed expected outcome holds its case's claim |
| the mode, on a fake core | every region: the session's and a case's accesses in their order, each end, each error of the record, a port that fails at each access, the release after an error, and no write to flash memory or to a FLASH register. The fake reads the debug registers' fields from the manual, as the runner's does (`hardware/fw/host/vectors-oracle/src/tests.rs:19`), and is a file of its own |
| the board | the self-test; a record of every group with `--all --verify`; a second record with the same files; and the spike's logs in the cases that its programs became. A fake core can't show that the accesses drive a real core, any outcome, or that two runs agree; these runs do |

## Changes of another author's tests
None: the commands are a word of their own, the files a directory of their own, and the fake core a file of its own;
a test module joins its crate by one `mod` line.

## Risks
| Risk | What holds it |
|---|---|
| a program reaches the PPB unfenced ([spike](spikes/board-programs.md#a-program-under-the-runner)): a program's bug could write AIRCR or the MPU | the register table is the fence, and the collect reads MPU_CTRL and S_RESET_ST; flash memory stays out of reach, since its registers lie outside the fences and need their keys |
| a case sees the case before it | the spike ran 256 pairs of 16 programs without a difference; the scrub resets TIM6 through the RCC, a `WFE` sets the event register itself, and `--verify` runs the reverse order |
| an image isn't its input's: a file of an earlier run, or another assembler's version | the tool assembles into an empty directory, and the oracle takes an image for each input and no other; the toolchain is pinned, and a new pin records every case again |
| a program breaks a rule in a spelling that the text's test doesn't know | the macros hold the rules for the generated cases; the designed programs are twenty files, which both reads read |
| a case that depends on cycles passes the record and fails feature 5's replay | the rule of a program and the two reads; such a case then leaves by the human's decision, as any protected input |
| the cases bind sim where the manual is open, before sim's code exists | a case that a later design contradicts leaves by the human's decision alone; `frame`, whose stores reach the System Control Space, goes to the human first |
| the format lacks what a replay needs | it follows [The replay](own-registers.md#the-replay); a change records again in a minute, with the board attached |
| every region counts in `sim-vectors` and in `vectors-oracle` (`Cargo.toml:27`, `hardware/fw/Cargo.toml:25`) | the plan writes text and holds no encoder; each branch of the mode needs a fake that takes it |

## Mechanisms added, each with what it replaces
None replaces another: the programs' files and their module of the format crate stand beside the ISA vectors' three
files; the two tables and the plan of programs beside the ISA plan; the program mode of `vectors-oracle` with its
self-test beside the runner's batches; and `./x vectors programs`, with its assembling at `record`, and
`tools/vectors/rules.py` are new.

## What it deletes
Nothing. The spike's programs and its host tool stay, as the evidence that its report cites; the designed programs
start as copies of them.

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
  alone. Not a builder in Rust over the ISA's descriptions, the draft's way. Why: a program is a dozen lines, and
  nothing then composes an instruction's word or checks it by hand.
- The cases cite the board that recorded them, a second NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` 0x3007_6482; the ISA
  vectors keep theirs, 0x2001_6482. Why: the spike recorded every ISA input again on it, with the same results
  ([spike](spikes/board-programs.md#the-chip-is-another-revision)).
