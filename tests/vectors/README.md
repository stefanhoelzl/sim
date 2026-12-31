# ISA vectors

Single-instruction regression vectors of the Armv8-M instruction set (the ISA tests, specs/architecture/testing.md).
Each case is one T32 instruction (Armv8-M Mainline with the DSP extension) run from a given state. Three steps link
only by files: `inputs` writes each class's cases from the plan, with no oracle; `record` steps them on the board, an
STM32U575 of the NUCLEO-U575ZI-Q, and writes its results; `expect` takes the outcomes the ISA tests check from those
results alone. The board's outcome is the expected outcome of every input.

Each encoding has rows that show every pair of levels of every two of its columns (the classes of the values its fields
choose, the values of the registers it reads, its memory, the address's offset, page, index, and target, the flags,
the monitor, and the state it reads), where a word that stands shows the pair; every register number in each register
field where a word stands with it; the triples of an operation with two values' edges; and rows in IT blocks. After
them, rows whose words don't stand
([the UNPREDICTABLE rows](../../specs/architecture/isa-vectors.md#the-rows-of-unpredictable-words)): per field a row
of each value class that makes a word UNPREDICTABLE, a condition that joins fields the later field's (`unpredictable-<field>-<class>`), and of the
reserved class, the values the decoder rejects, a row per value (`unpredictable-<field>-<value>`); each also last in an
IT block whose condition fails (`-it`), and where the privilege changes what it does, unprivileged too
(`-unprivileged`); the cases only an IT block makes UNPREDICTABLE, run and skipped
(`it-<case>-run-<left>`, `it-<case>-skip-<left>`); each should-be field at its other value and each of its bits flipped
alone (`should-be-<field>[-<bit>]`); and a store-exclusive at an address its size doesn't divide with the monitor set
there by a byte's load-exclusive (`unaligned<offset>-monitor`); and where a word writes a stack pointer, a row of each
level of its limit with each of SPSEL's levels (`limit-<level>-<stack>`, [the limit column](#the-limit-column)).
Every part of a case is a level, a marker, or a function of its row's number, each value written down with the fault
it shows (`sim_vectors::plan::values`). `expect` counts the pairs and triples the design's rows show and names the
others, and the limit's levels no row holds, with their reasons.

Protected paths: `inputs/` and `expected/` change only by the human's decision on each change (the integer vectors,
vectors-and-speed features 3 and 17, fast-tests features 8 and 12b, vector-pipeline features 2 and 3, and hw-oracle
features 2, 3c1, 3c2, and 4; BKPT's, in
place, vectors-and-speed feature 4; the FP classes', which changed no other file, floating-point feature 4), and so do `programs/inputs/`, `programs/common.inc`, `programs/link.ld`, and
`programs/expected/`; any `record` may rewrite `results/`, the evidence of each expected outcome, where a
change of the oracle's setup shows as the diff, and `programs/results/` alike. Each command overwrites its files, and
the git diff is the review.

## Layout

| Path | Content |
|---|---|
| `inputs/<class>.txt` | the cases of one class, a described instruction (`add-immediate.txt` for `ADD (immediate)`), `undefined`, or an [FP class](#an-fp-class), from the plan |
| `results/<class>.txt` | the board's results of a class's inputs, each with its input's hash |
| `expected/<class>.txt` | the outcome each input is tested for |
| `programs/` | the board's programs, short assembly programs with their handlers ([the programs](#the-programs)) |

## The files

Every number is lower-case hex without a prefix; a header line, then one line per case in the plan's order. An input's
line is `key=value` fields separated by `,`; the fields of the other lines are separated by `|`, every line has its
kind's fields, an empty field included. `<id>` is `<encoding> <row>`, unique per class. An outcome is format A's field
7: `!<kind>`, or the changes, empty where only the pc moved on.
- **`inputs/<class>.txt`:** header `I|<class name>|armv8m.main+dsp`; a line `enc=<encoding>,i=<row>,insn=<insn>`,
  then in this order a `key=value` for each part of the state that isn't its default (the line names only what
  differs): `r0` to `r12`, `r14`, `r15`, `xpsr`, `msp`, `psp`, `primask`, `faultmask`, `basepri`, `control`,
  `msplim`, `psplim`, `mem` (the memory's pattern token), and `mon` (the monitor). One state has one line; a reader
  takes a field at its default too, and rejects an unknown, repeated, or out-of-order key. The row's name may hold `,`
  and `=`, as a triple's does: it runs to `,insn=`. R13 has no key: it is the stack pointer CONTROL.SPSEL selects,
  which a reader derives. The defaults, `sim_vectors_format::DEFAULT`: R0 to R12 and R14 the markers (`MARKERS`:
  `a46f3a05` `78430ed9` `4c17e2ad` `5520eb81` `29f4bf8a` `fdc8935e` `d19c6732` `daa5703b` `ae79440f` `824d18e3`
  `8b21ecb7` `5f2af5c0` `33fec994`, and `10db713c`), R15 0, MSP `2001b840`, PSP `2001b984`, the limits 0, the rest 0,
  the memory `w0`, the monitor open. PRIMASK and FAULTMASK are the case's own. The memory is a pattern token:
  `w<word>` every word that word; `f<k>` the function `k` (0 odd, 1 even, 2 half, 3 word); `t<bits>` the
  branch-target words; `s` the store bytes; a `/sp` suffix clears the low two bits of every byte. It fills three
  regions, then the instruction is written at R15: from R15 rounded down to 4 minus 0x1010, 0x2030 bytes, within the
  code window; the whole data window; the whole stack window. The rest of the memory is zero.
- **`results/<class>.txt`:** header `R|<class name>|stm32u575`; a line `<id>|<hash>|<outcome with PRIMASK and
  FAULTMASK 0>|<outcome with the case's own, or ->`. The second outcome is `-` where the case's masks are both 0 or
  the first run didn't complete. The hash is FNV-1a of 64 bits of the input's filled state, in hex: of its full
  line, every key written, its default too, and R13, so that a line written another way hashes the same and a
  changed default changes every hash. `record` steps again every input without a line of its id and hash, and a line
  of a removed id goes.
- **`expected/<class>.txt`:** header `E|<class name>|stm32u575`; a line `<id>|<primask faultmask>|<outcome>`: the
  case's masks where its masked run completed, else 0 0.

An outcome is written against the state its run started from: a result's first against the input with PRIMASK and
FAULTMASK 0, its second against the input; an expected one against the input with the masks of its line. A lockup
(the pc 0xEFFF_FFFE after the step, a fault that can't escalate) is `!lockup`; a WFI the board runs without a step that
puts the core to sleep, no interrupt pending, is `!sleep`.

### An outcome

`!<kind>`, the exception the instruction raised, before any escalation, whose state after the entry isn't compared
(`undef_instr`, `inv_state`, `inv_pc`, `no_cp`, `unaligned`, `div_by_zero`, `stack_overflow`, `bus_fault`,
`mem_manage`, `secure_fault`, `svc`, `bkpt`, `other:<text>`); or the instruction completed, and the field names what
differs from the state before, separated by spaces, each once: `r<n>=` (R0 to R14), `pc=` where it isn't the next
instruction's address, `xpsr=`, `msp=`, `psp=`, `primask=`, `faultmask=`, `basepri=`, `control=`, `msplim=`,
`psplim=`, and a `w=<addr>:<bytes>` per run of changed bytes of the regions; empty where only the pc moved on.

### An FP class

A described instruction of the FPU (`vadd.txt` for `VADD`), or `undefined-fp`, words of CP10 and CP11 that the FPU
doesn't execute, is an FP class. Its files are those above but for:
- **The header** of its inputs, `I|<class name>|armv8m.main+dsp+fp`: each of its cases has an FP state, and no case of
  another class has one.
- **An input's line** has the FP keys after `mon`, each where it isn't its default: `s0` to `s31`, `fpscr`, `fpdscr`,
  `cp10` (CPACR.CP10, which CP11 equals: 0 off, 1 on for privileged code alone, 3 on), and `fpca` (CONTROL.FPCA). The
  defaults, `sim_vectors_format::FP_DEFAULT`: S0 to S31 the markers `FP_MARKERS`, whose bytes go on where those of the
  core registers' end, so that no two bytes of all are equal; CP10 on, and a context active; the rest 0. FPCCR has its
  reset value, so with `fpca` 0 the first FP instruction makes a context, whose FPSCR is FPDSCR.
- **The hash** holds every FP key too, its default included, and no other class's hash holds one.
- **An outcome** names the FP registers that changed after the others, `s<n>=`, `fpscr=`, and `fpca=`; behind an
  exception too, `!no_cp fpca=1`, but a lockup's, whose registers nobody reads. FPCA is the one before the exception's
  entry, which clears it.

### An input's state

- `<id>`: the encoding's name in the decode tables (`T3`, or `T16` and `T32` for an undefined word) and the row's
  name: a design row's number (`0c5`), a triple's (`e...`), an offset of an unaligned base (`unaligned1`), a place in
  an IT block (`it-run-last`, `it-skip-inner`), a condition with its NZCV (`it08-4`), a limit's level with SPSEL's
  (`limit-between-psp`), an undefined word's number (`00`).
- `<insn>`: the halfwords, the first first (`4408`, `f102 0301`); in memory each halfword is little-endian, the first
  at the lower address.
- R0 to R15: R13 is the stack pointer CONTROL.SPSEL selects (no key of the line), R15 the
  instruction's address.
- The xPSR: N Z C V Q at bits 31:27, IT\[1:0\] at 26:25, T (always 1) at 24, GE\[3:0\] at 19:16, IT\[7:2\] at 15:10,
  IPSR 0. MSP and PSP: multiples of 4 in the stack window. PRIMASK and FAULTMASK: bit 0; an oracle runs a case with
  them only where it completed with both 0. BASEPRI: bits 7:4 (4 priority bits); CONTROL: nPRIV (bit 0) and SPSEL
  (bit 1). MSPLIM and PSPLIM: multiples of 8 (a reader rejects another).
- The monitor: `<addr>:<size>`, the local monitor in Exclusive Access state for that address and size, as after a
  load-exclusive of them; empty, Open Access.

### The patterns' bytes

The byte at the address `a` of each pattern, before a `/sp` suffix clears its low two bits:
- `w<word>`: byte `a mod 4` of the word, little-endian.
- `f<k>`: `2 + (a × 37 mod 125)`, below 128, with bit 7 set where bit 0 of a number is: of `a` for `f0`, of `a + 1`
  for `f1`, of `a >> 1` for `f2`, of `a >> 2` for `f3`.
- `t<bits>`: byte `a mod 4`, little-endian, of the word `0x2000_4000 + ((a >> 2) mod 256) × 64 + <bits>`.
- `s`: the high nibble `(a mod 16) × 5 + 3` mod 16, the low nibble 6.

Fixed context (not stored): Thread mode, Non-secure state (an STM32U575 with TZEN = 0), the event register set, no FP
context and CPACR 0 but in an FP class, CCR at reset (`UNALIGN_TRP` and `DIV_0_TRP` 0), the MPU confining the case to the windows, the code window
read-only; Memory map (RAM on the STM32U575): code window `0x2000_0000 + 64K`, data window `0x2001_8000 + 12K`, stack
window `0x2001_B000 + 8K`; the oracle's runner and vector table lie outside them
(`sim_vectors_format::layout`).

Consuming a case: set R0 to R15, the xPSR, the special registers (PRIMASK and FAULTMASK the expected line's), both
stack pointers, and their limits; fill the three regions from the pattern, the rest zero, then write `insn` at the pc;
set the monitor; run exactly one instruction; compare the registers, the xPSR, the special registers, the stack
pointers and their limits, and the outcome's writes, or the exception's kind.

## Generator

`crates/sim-vectors` (the plan, the steps `inputs` and `expect`, the commands), `crates/sim-vectors-format` (the files,
the windows, the patterns), and in `hardware/fw` the board's side: `vectors-protocol`, `vectors-runner` (in the
STM32U575's SRAM2), and `vectors-oracle` (the debugger's side); their design is
[ISA vectors](../../specs/architecture/isa-vectors.md):

```text
./x vectors inputs --class <slug|a,b|all|fp> [--root DIR] [--jobs N]
./x vectors record [--class C] [--all] [--verify]     on the board under ./x hw, C as for inputs
./x vectors expect --class <slug|a,b|all|fp> [--root DIR]
./x vectors gen [--class C]                            inputs, the board's self-test, record, expect
./x vectors list [--class all|fp]
```

- The classes are the core's decode tables' instructions (`Isa::INSTRUCTIONS`), and `undefined`, the words no encoding
  matches; and the [FP classes](#an-fp-class), the instructions of the FPU's tables, and `undefined-fp`. For `inputs`,
  `expect`, and `list`, `--class all` is every class of the core and `--class fp` every FP class; for `record`, `all`
  or no `--class` is every inputs file and `fp` those of an FP header.
- Which words stand: the decode tables give each word its encoding, its fields (by the decoder's names, which the
  columns, the levels, and the triple rows' ids take), and their types; a word stands where it is no instruction of
  another extension the board implements and the translator's verdict at a word-aligned pc and its place in an IT
  block isn't UNPREDICTABLE (`sim_vectors::cases::stands_by`). An UNDEFINED word stands: it raises UNDEFINSTR, also where
  DDI0553 makes it UNPREDICTABLE too [§C1.3.4 RNZWQ]. A word UNPREDICTABLE at the pc plus 2 (LDRD (literal)) stands
  at a word's pc only. The translator's facts give what a word accesses and reads; the plan's hints hold only test
  design. A test compares the facts' reads with the translator's runs.
- An encoding's plan (`sim_vectors::plan`): its columns are its fields, each level a class of the values the field
  chooses given the exact values of the fields before it (a register's group, low, high, SP, LR, or the pc, and the
  same register as an earlier field; an immediate's or a list's patterns, `levels`: an
  immediate's 0, all ones, lowest and highest bit, and patterns that tell its bits apart, a list's all, lowest,
  highest, patterns, and their complements, a modified immediate's forms and rotations, a shift's types with four
  amounts; the UNPREDICTABLE edges, a value that stands next to an
  UNPREDICTABLE one, found by bisecting between the type's test values, with the later fields at their first test
  values and at their last; the values a type of values of its own takes that the decoder accepts; a hint's number,
  one class), a value
  having every class it belongs to; a value for each register it reads (no base, index, or target), the memory's words for a load or a table
  branch, a base's offset 0 to 3 where it needn't be aligned and whether the access lies at a page's end, an index, a
  branch target (near, the window's ends, far, with each value of its low two bits), the carry (the whole NZCV for a
  condition), the monitor of an exclusive, nPRIV for CPS, MRS, and MSR, and the state it reads: SPSEL (MSP, PSP, and
  both the same) and the pc where a word names SP or the pc, GE (SEL), BASEPRI, PRIMASK and FAULTMASK, and the APSR
  (MRS, MSR, CPS). A value's levels are 5 edges (0, 1, the largest, the smallest, -1; a shift amount in a register 0,
  1, 31, 32, 33) and its list's values, each with the fault it shows, and for an operand of an immediate those
  relative to it (equal, one below, its negative, its complement; a saturation's bounds). One pass over each field's
  choices builds every combination of classes whose word the tables find for the encoding and that stands,
  before any oracle runs, and so the pairs a row can show. The rows: every combination of levels a combination holds
  where an encoding has at most 256; else the columns of the most levels (8 or more, held by two at least) take theirs
  from the orthogonal array of GF(q) or a greedy design, whichever is smaller, each such row the combination that holds
  them and shows the most pairs no row shows yet, its other columns chosen one by one; then a row for each pair still
  missing; at least 32 rows. A group's register varies over the rows, so that each allowed register number appears in
  each register field, and a hint's number, with a row each where they are more than the rows. A value counts only
  where its register holds it:
  not SP or the pc, no base, index, or target, the first column of its register, and not one a write of SP would
  change; a row whose word has no effect (a failed condition, a store-exclusive without its monitor, an unprivileged
  MSR, MRS, or CPS of what it can't reach) shows no pair of other columns. Then the triples of each operation column
  (a shift's type, a selector, one bit, the carry of ADC and SBC) with every two values' edges, MSR's value with the
  state its register's write reads, and a hint's corners (SMLAD's products that only Ra makes fit) get rows of their
  own where no row shows them. Other rows: an access that must be aligned gets three of an unaligned base, offsets 1
  to 3; every encoding gets rows in IT blocks with 1 to 4 instructions left, executed and skipped (a
  store-exclusive's executed ones also with its monitor open), of words that aren't UNDEFINED and have an effect, and
  an encoding with an UNDEFINED word gets it last in a block, executed and skipped; MOV (immediate) T1 gets each
  condition with each NZCV and every ITSTATE an IT instruction makes, passed and failed.
- An encoding of the FPU has a plan of the same kind, by the FPU's tables and the verdicts of a core with it
  (`sim_vectors::plan::fp`). A word stands there only where it executes. Its columns are its fields, an S register's
  groups S0 to S15 and S16 to S31, a D register's D0 to D7 and D8 to D15; for each S register that its words read 16
  values, of a calculation, of a conversion to or from integers, of fixed point, or of half precision; the flags of
  VSEL; nPRIV; FPSCR's modes, `RMode` with FZ and DN, AHP the parity of their bits, or for VMRS FPSCR whole; FPCA; and
  CP10's access, on, on for privileged code alone, or off. A row that CP10 refuses shows no pair of other columns. The
  triples are each `RMode` with two operands' first 5 values, and three operands with 5 values each. The hint adds a
  list's counts and rows of fixed words that the plan doesn't show, such as each negative count of fraction bits. A
  case with a context has the modes in FPSCR and others in FPDSCR, one without them the other way round; FPSCR's
  condition flags are a function of the row's number, and its cumulative bits 0 but in every eighth row.
- `undefined-fp` has the words of CP10 and CP11 that the FPU doesn't execute, each with CP10 off and on: a covering of
  their free fields, apart for the words of an instruction's encoding or its double-precision form (`DESCRIBED`) and
  the others (`OTHER`).
- The plan fixes everything else of a case: R0 to R14 but the values the row sets hold their markers (no two
  bytes alike); the state an instruction preserves (NZCV, Q, GE, SPSEL, nPRIV, BASEPRI, whether MSP and PSP are the
  same, the pc) is a function of the row's number in which every two bits take all four values in 32 rows; ITSTATE
  and its flags are those of the encoding's place in the decode tables, so that the encodings have every ITSTATE
  together. A change of one encoding's plan changes only its rows, but a new encoding moves the later ones'
  ITSTATEs. The roles: a base at the data window's middle with its column's offset, or at a page's end; a base that is its own index holds
  the address divided by 1 + 2^shift; a value written to SP, MSP, or PSP a multiple of 4; a value MSR writes to
  CONTROL without its FPCA and SFPA bits, one to BASEPRI or BASEPRI_MAX without its low 4. A load's memory is its
  column's edge in every word, or a function of the address whose bytes differ from their neighbors' with signs by
  byte, halfword, or word; a load of the pc gets branch targets; under a store no byte is one it can write.
- `inputs`: each row's one case, where its word stands. A word that loads the pc from an address that isn't a multiple
  of 4 (UNPREDICTABLE [§C2.4.78 p.670]) gets its base moved so that the address is one, but where its P and W are 0
  and it is UNDEFINED; no case needs a result of another. The undefined words: of 16 bits, those that show a pair of
  values of two nibbles that none before shows; of 32 bits, a covering of the first halfword's op, the 3 bits below
  it, its two low nibbles, and the second halfword's nibbles. One in 8 stands last in an IT block of AL, the others
  outside one, so that no condition skips them.
- `record` (`vectors-oracle`): per input without a current result, a run with PRIMASK and FAULTMASK 0, and where it
  completed and the case's masks aren't both 0, a run with them; `--all` every input again, `--verify` every run
  twice, an unmasked one on both stepping mechanisms. An access outside the windows, two runs that differ, or a run
  lost on the debugger's careful path fails the call with the case's id.
- `expect` builds each encoding's plan again, so that the inputs are its rows, and takes each case's outcome from its
  result: the masked run's with the case's masks where it completed, else the one with 0. It fails with the ids of
  the inputs without a current result. It prints per class the cases, the pairs and triples shown of those claimed,
  a `never` line per encoding with the pairs of chosen classes and the triples no combination or register can show
  and the limit's levels no row holds, by reason, and the totals.
- The classes of `inputs` run on `--jobs` threads (else `CARGO_BUILD_JOBS`, which `./x` sets, else 1); the files
  are the same on any number; `expect` runs one class after another. No file is written before every class is done,
  and none if one fails.
- Exclusives: the monitor of a store-exclusive is set for its own address and size where its column says so; CLREX
  and the load-exclusives get none, or one at the data window's middle or elsewhere, with each size.

### The limit column

An encoding whose words write a stack pointer (`sim_vectors::plan::limits`) has rows of its own after its others, one
for each level of the limit with each of SPSEL's levels (MSP, PSP, and PSP with MSP the same), named
`limit-<level>-<stack>`; MSR has them once for each stack it writes, to MSP so named, to PSP named
`limit-<level>-<stack>-to-psp` after them. The words: a write of SP as a destination or a writeback of SP as a base, by the translator's
facts (ADD and SUB to SP, MOV to SP, PUSH, POP, LDM, LDMDB, STM, and STMDB on SP, the writeback forms of the loads and
stores with SP as base, a load into SP), and MSR to MSP and PSP by its `SYSm`. The levels, of the stack the word writes
(`LookUpSPLim` [§E2.1.278 p.2036], by SPSEL, or MSR's register), multiples of 8 [§D1.2.177 p.1757], against SP
before (`old`) and the value written (`new`, its bits 1:0 0), compared raw as `ViolatesSPLim` does [§E2.1.432]:
- `reset`: 0, which every other row has;
- `at`: the multiple of 8 at or below `new`, which passes, as the stack may reach the limit [§B3.21 p.115];
- `above`: the next multiple of 8 above `new`, which faults;
- `between`: the next multiple of 8 above `old`, where it is at or below `new`, which only an increment has
  (capture-queue item 23: a writeback's check against the final value or against min(old, new));
- `both`: the next multiple of 8 above both, a limit raised above SP [§B3.21 p.116].

The other stack's limit is the multiple of 8 just above its pointer, so that a check of the wrong stack faults. Each
row is the first design row whose word stands, writes a stack, has an effect, moves SP (a decrement by 8 at least, so
that `above` lies at or below SP), and holds the level, with its SPSEL; a level no row holds (no multiple of 8
between, a limit that wraps past 2^32) is a `never` with its reason, which
`expect` names. The plan computes `new` from the row's fields, its values, and its memory: an immediate's add or
subtract, a register's with its shift, a list's count and a writeback's offset, a load's word from the pattern, MSR's
register; a test compares it with the translator's run of each row.

## The programs

A program sets registers, lets exceptions happen, and logs what it reads: the cases of the core's own registers, the
interrupts, SysTick, and waking ([the design](../../specs/architecture/board-programs.md)). The debugger alone runs it
on the board, with no runner. Three steps link by files, as above, in `programs/`:

| Path | Content |
|---|---|
| `inputs/<group>/<name>.s` | a program, in the macros of `common.inc` |
| `common.inc` | the vector table, the handler of an unexpected exception, the built registers' names, and the macros |
| `accesses.inc` | the generated programs' macros of an access by width and place, its fault, and a wrap of SysTick; it includes `common.inc` |
| `fp.inc` | the FP programs' macros: the FPU's registers, S0 to S31 and their log, a frame's FP words, FPCAR, a stack limit, a frame built by hand, and a switch of two threads; it includes `accesses.inc` |
| `rules.txt` | a line for each labelled statement of the manual's sections that the cases cover, with the programs or the test that shows it |
| `link.ld` | the code window, and the handlers' names, each with the handler of an unexpected exception as its default |
| `selftest/<name>.s` | the self-test's programs, whose outcomes are constants of `vectors-oracle` |
| `results/<group>.txt` | the board's results, each with its input's hash and the image that the board ran |
| `expected/<group>.txt` | the outcomes that a replay checks |

```text
./x vectors programs inputs [--group <name|a,b|all>]   writes the generated programs, and checks every file
./x vectors programs record [--group G] [--all] [--verify]     assembles, then runs on the board under ./x hw
./x vectors programs expect [--group <name|a,b|all>]   the expected outcomes, each checked against its claim
./x vectors programs gen [--group G]                   inputs, the self-test, record, expect
./x vectors programs list                              each program, what it needs and shows
```

- **The files:** a header line, then a line per program, its fields separated by `|`. A line has one spelling: a reader
  rejects another. `results/<group>.txt`: header `R|<group>|stm32u575|<DBGMCU_IDCODE>`; a line
  `<name>|<hash>|<image>|<outcome>|<left out>`. `expected/<group>.txt`: header `E|<group>|stm32u575`; a line
  `<name>|<needs>|<hash>|<image>|<outcome>`. The hash is FNV-1a of 64 bits of the program's file, `common.inc`, and
  `link.ld`, with a 0 byte between them, so a change of a shared file records every program again; the text of a
  program that includes `accesses.inc` or `fp.inc` has the text of each such file behind it, `fp.inc`'s before that of
  `accesses.inc`, which it includes, so that a change of one records its programs alone. The image is the bytes from
  the code window's start, in hex: a replay needs no assembler. The needs are the blocks a replay must have: `scb`
  (ICSR and SHPR1 to SHPR3), `nvic`, `systick`, `line`, `sleep` (WFI and WFE), and `fp`.
- **The outcome:** three fields. The end: `bkpt <n>`, `lockup`, or `sleep`; BKPT `ee` is the handler of an unexpected
  exception, which logs the exception's number. The registers that differ from the start state, with the changed bytes
  of the data window, as in [an outcome](#an-outcome), the pc against the entry; behind them S0 to S31 and FPSCR, while
  FPCA is CONTROL's bit 2 alone. The system registers that differ, by
  the manual's names (`sim_vectors_format::programs::SYSTEM`). Left out: the stack window, SYST_CVR, ICSR's ISRPREEMPT
  and, at an end in Thread mode, its RETTOBASE, and BFAR and MMFAR without their valid bits. A result's last field
  keeps two of these as read, for the day an outcome needs them: SYST_CVR where it isn't 0, and a `w=<addr>:<bytes>`
  per run of changed bytes of the stack window. No verdict reads it, an expected line leaves it out, and it may differ
  between two records: cycles decide where SysTick interrupts a loop.
- **The start state** is one for every program (`sim_vectors_format::programs::START`): R0 to R9 and R12 0, R10 the data
  window's start, R11 0xE000_E000, LR all ones, the main stack pointer and the entry from the image's table, the process
  stack pointer 0x2001_C000, T, and the rest 0, S0 to S31 and FPSCR among them; VTOR the code window's start, SYST_CSR
  4, FPCCR 0xC000_0000, and the other system registers 0. The line of interrupt 49 is low: it is bit 0 of 0x4000_100C,
  TIM6's `DIER`, whose update flag the oracle sets.
- **The rules** of a program's text are a list of the lines it may hold (`crates/sim-vectors/src/programs/rules.rs`):
  the macros, which hold the barriers, and a few instructions, none of which reaches memory. No number is an address of
  the private peripheral bus, but where a macro of `accesses.inc` stores it as a value. A program names the built
  registers alone, never R10, R11, or a stack pointer; it clears the event register before a WFE, and stops the timer
  before its end. The macros of `fp.inc`, the FP instructions, none of which reaches memory, and a CONTROL with FPCA are
  an FP program's alone, which includes `fp.inc`. Such a program writes CP11 as CP10, and of FPSCR's cumulative flags
  IXC alone: the others pend the STM32U575's own interrupt 95, the FPU's. By reading alone: no program logs a value that
  cycles decide.
- **The plan** (`crates/sim-vectors/src/programs/plan.rs`) names every program by hand with its needs, its claim, the
  end and each word of the log by the manual, and the manual's statements that it shows. `expect` fails where the
  board's outcome doesn't hold the claim. A claim leaves a word open where the manual does; `frame/svc` and
  `unframe/svc` have no claim, and the two programs of `unprivileged` claim their end alone.
- **The FP programs** (`crates/sim-vectors/src/programs/fp.rs`) are 96 by hand in seven groups: `fp-access`, who may run
  FP instructions and what makes a context; `fp-entry`, `fp-lazy`, and `fp-return`, the frame, the lazy save with its
  faults, and what a return loads; `fp-chain`, tail chains and nested handlers; `fp-switch`, two threads that PendSV
  switches; and `fp-choices`, what the manual leaves open. Each also claims what the FPU holds at its end, but those of
  `fp-choices`, which claim their end alone and record what this board gives. A program whose end would hold UNKNOWN
  registers loads them first.
- **The generated programs** come from the plan with their claims. `sweep-scb`, `sweep-nvic`, `sweep-systick`, and
  `sweep-fp` are every access of the registers' table (`registers.rs`, `sweep.rs`): each field, each width at each
  place, in privileged Thread mode, in SVCall's handler, and unprivileged. `due` has the combinations of a pending
  exception with a second one, one mask or two, and a mode, and `wake` those of WFI and WFE with the masks and a mode
  (`family.rs`). `interrupts` takes each of the 126 interrupts (`interrupts.rs`); `levels` has every pair of the 16
  priority levels, of two pending exceptions and of one with BASEPRI, 16 pairs a program, and `deep` three exceptions
  nested and tail-chained in every order (`levels.rs`); `ticks` has SysTick at nine reloads (`ticks.rs`); and `active`
  what changes while an exception is active: its enable, its pending bit, its priority, and the masks (`active.rs`). A
  program with faults claims CFSR's value and each fault's place in its log.
- **The statements** (`rules.txt`): the tests hold that each line has what its disposition needs, that its programs
  exist and name it, and that its tests exist. `tools/vectors/rules.py` compares the labels with the manual's text,
  which isn't in the repository; its docstring has the two commands.

The programs ran on another NUCLEO-U575ZI-Q than the ISA vectors, DBGMCU_IDCODE 0x3007_6482, but the FP programs, which
ran on that of the ISA vectors, 0x2001_6482.

## The board

The NUCLEO-U575ZI-Q's STM32U575 (DBGMCU_IDCODE 0x2001_6482), through its STLINK-V3E and probe-rs, under `./x hw` and
its lock `fw-probe`. How the oracle and its runner run a case, the stepping mechanisms and the route among them, and
the self-test are in [a run on the board](../../specs/architecture/isa-vectors.md#a-run-on-the-board). A fault's
kind is the runner's record: UFSR.STKOF is `stack_overflow`.
