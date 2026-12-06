# ISA vectors

Single-instruction regression vectors of the Armv8-M instruction set (the ISA tests, specs/architecture/testing.md).
Each case is one T32 instruction (Armv8-M Mainline with the DSP extension) run from a given state. Three steps link
only by files: `inputs` writes each class's cases from the plan, with no oracle; `record` runs them on one oracle and
writes its results; `expect` merges the results into the outcomes the ISA tests check and the disagreements. An
expected outcome is one **both** oracles, Unicorn and QEMU 11, gave, or one a rule of the generator sets from DDI0553
where they disagree (`ruled`); a hardware result, once one is recorded, will be the expected one.

Each encoding has rows that show every pair of levels of every two of its columns (the classes of the values its rules
choose for its fields, the values of the registers it reads, its memory, the address's offset, page, index, and
target, the flags, the monitor, and the state it reads), where a word the rules let stand shows the pair and the oracles
agree on an outcome of it; every allowed register number in each register field; the triples of an operation with two
values' edges; and rows in IT blocks. Every part of a case is a level, a marker, or a function of its row's number,
each value written down with the fault it shows (`sim_vectors::plan::values`). `expect` counts the pairs and triples
shown and names the others with their reasons.

Protected paths: `inputs/` and `expected/` change only by the human's decision on each change (the integer vectors,
vectors-and-speed features 3 and 17, fast-tests features 8 and 12b, and vector-pipeline features 2 and 3; BKPT's, in
place, vectors-and-speed feature 4); any `record` may rewrite `results/`, the evidence of each expected outcome, where a
new oracle version shows as the diff. Each command overwrites its files, and the git diff is the review.

## Layout

| Path | Content |
|---|---|
| `inputs/<class>.txt` | the cases of one class, a described instruction (`add-immediate.txt` for `ADD (immediate)`) or `undefined`, from the plan |
| `results/<oracle>/<class>.txt` | an oracle's results of a class's inputs, `unicorn` and `qemu` |
| `expected/<class>.txt` | the outcome each input is tested for, or why it has none |
| `disagreements/<class>.txt` | the cases the oracles disagree on, ruled or not, with each oracle's outcome: what a hardware capture settles first |
| `thumb/fp_*.json`, `thumb/stkof.json` | format 2: the vectors of the FP and stack-limit classes of the legacy generator, kept until a feature that describes those instructions regenerates them |

## The files

Every number is lower-case hex without a prefix; fields are separated by `|`, every line has its kind's fields, an
empty field included; a header line, then one line per case in the plan's order. `<id>` is `<encoding> <row>`,
unique per class. An outcome is format A's field 7: `!<kind>`, or the changes, empty where only the pc moved on.
- **`inputs/<class>.txt`:** header `I|<class name>|armv8m.main+dsp`; a line
  `<id>|<insn>|<r0..r15>|<xpsr msp psp primask faultmask basepri control>|<memory>|<monitor>`. PRIMASK and FAULTMASK
  are the case's own. The memory is a pattern token: `w<word>` every word that word; `f<k>` the function `k`
  (0 odd, 1 even, 2 half, 3 word); `t<bits>` the branch-target words; `s` the store bytes; a `/sp` suffix clears the
  low two bits of every byte. It fills three regions, then the instruction is written at R15: from R15 rounded down to
  4 minus 0x1010, 0x2030 bytes, within the code window; the whole data window; the whole stack window. The rest of
  the memory is zero.
- **`results/<oracle>/<class>.txt`:** header `R|<class name>|<oracle>`; a line
  `<id>|<outcome with PRIMASK and FAULTMASK 0>|<outcome with the case's own>|<accesses>`. The second outcome is
  `-` where the case's masks are both 0 or the first run didn't complete. The accesses, Unicorn's only and empty
  for the others, are those of the first run: `r<addr>:<size>` or `w<addr>:<size>`, separated by spaces.
- **`expected/<class>.txt`:** header `E|<class name>|<oracles>`; a line per input, either
  `<id>|<primask faultmask>|<outcome>|<rule>|<others>`, the masks the outcome holds with, the rule and the
  `<oracle>=<outcome>` of the others empty unless a ruling set the outcome; or `<id>|-<reason>` with the reasons
  `disagree`, `unpredictable`, `platform`, `unexpected`.
- **`disagreements/<class>.txt`:** header `D|<class name>`; a line `<id>|<oracle>=<outcome> ...`, the outcomes with
  PRIMASK and FAULTMASK 0, for each case whose expected line is `-disagree` or ruled.

Where a line has more than one `<oracle>=<outcome>`, each is a field of its own, separated by `|`: an outcome may
hold spaces. An outcome is written against the state its run started from: a result's first against the input with
PRIMASK and FAULTMASK 0, its second against the input; an expected one against the input with the masks of its line.

### An outcome

`!<kind>`, the exception the instruction raised, before any escalation, whose state after the entry isn't compared
(`undef_instr`, `inv_state`, `inv_pc`, `no_cp`, `unaligned`, `div_by_zero`, `stack_overflow`, `bus_fault`,
`mem_manage`, `secure_fault`, `svc`, `bkpt`, `other:<text>`); or the instruction completed, and the field names what
differs from the state before, separated by spaces, each once: `r<n>=` (R0 to R14), `pc=` where it isn't the next
instruction's address, `xpsr=`, `msp=`, `psp=`, `primask=`, `faultmask=`, `basepri=`, `control=`, and a
`w=<addr>:<bytes>` per run of changed bytes of the regions; empty where only the pc moved on.

### An input's state

- `<id>`: the encoding's name in the decode tables (`T3`, or `T16` and `T32` for an undefined word) and the row's
  name: a design row's number (`0c5`), a triple's (`e...`), an offset of an unaligned base (`unaligned1`), a place in
  an IT block (`it-run-last`, `it-skip-inner`), a condition with its NZCV (`it08-4`), an undefined word's number
  (`00`).
- `<insn>`: the halfwords, the first first (`4408`, `f102 0301`); in memory each halfword is little-endian, the first
  at the lower address.
- R0 to R15: R13 is the stack pointer CONTROL.SPSEL selects (a reader rejects a line where it isn't), R15 the
  instruction's address.
- The xPSR: N Z C V Q at bits 31:27, IT\[1:0\] at 26:25, T (always 1) at 24, GE\[3:0\] at 19:16, IT\[7:2\] at 15:10,
  IPSR 0. MSP and PSP: multiples of 4 in the stack window. PRIMASK and FAULTMASK: bit 0; an oracle runs a case with
  them only where it completed with both 0. BASEPRI: bits 7:4 (4 priority bits); CONTROL: nPRIV (bit 0) and SPSEL
  (bit 1).
- The monitor: `<addr>:<size>`, the local monitor in Exclusive Access state for that address and size, as after a
  load-exclusive of them; empty, Open Access.

### The patterns' bytes

The byte at the address `a` of each pattern, before a `/sp` suffix clears its low two bits:
- `w<word>`: byte `a mod 4` of the word, little-endian.
- `f<k>`: `2 + (a × 37 mod 125)`, below 128, with bit 7 set where bit 0 of a number is: of `a` for `f0`, of `a + 1`
  for `f1`, of `a >> 1` for `f2`, of `a >> 2` for `f3`.
- `t<bits>`: byte `a mod 4`, little-endian, of the word `0x2000_4000 + ((a >> 2) mod 256) × 64 + <bits>`.
- `s`: the high nibble `(a mod 16) × 5 + 3` mod 16, the low nibble 6.

Fixed context (not stored): Thread mode, Non-secure state on QEMU (Unicorn stays Secure: it has no SAU, so every
address is Secure to it), the event register set, MSPLIM and PSPLIM 0, no FP context, CCR at reset (`UNALIGN_TRP`
and `DIV_0_TRP` 0), no MPU regions. Memory map (RAM on QEMU's AN521, Unicorn, and an STM32U585 alike): code window
`0x2000_0000 + 128K`, data window `0x2800_0000 + 12K`, stack window `0x2800_3000 + 4K`; the oracles' prelude and
vector tables lie outside them (`sim_vectors::oracle::layout`).

Consuming a case: set R0 to R15, the xPSR, the special registers (PRIMASK and FAULTMASK the expected line's), and both
stack pointers; fill the three regions from the pattern, the rest zero, then write `insn` at the pc; set the monitor;
run exactly one instruction; compare the registers, the xPSR, the special registers, the stack pointers, and the
outcome's writes, or the exception's kind. A line `-<reason>` has no outcome to compare.

Formats 1 and 2, the legacy generator's JSON, have no special registers and no stack pointers but R13 (privileged, on
the main stack, CONTROL 0); format 2 adds a state's FP registers and fixed context
(specs/architecture/fp-and-stack-limit.md §9.1 at 922dd838). This generator reads neither.

## Generator

`crates/sim-vectors` (the plan, the steps, the files, the QEMU oracle, the commands) and `crates/sim-vectors-unicorn`
(the Unicorn oracle and the binary, the GPL side apart):

```text
./x vectors inputs --class <slug|a,b|all> [--root DIR] [--jobs N]
./x vectors record --oracle <unicorn|qemu> --class <slug|a,b|all> [--root DIR] [--jobs N]
./x vectors expect --class <slug|a,b|all> [--root DIR]
./x vectors gen --class <slug|a,b|all> [--root DIR] [--jobs N]     inputs, record on both, expect
./x vectors list
./x vectors conformance
```

- The classes are the decode tables' instructions (`Isa::INSTRUCTIONS`), and `undefined`, the words no encoding
  matches; `--class all` leaves out WFI (the human, 2026-11-30): no case completes on both oracles, since Unicorn
  completes WFI on its own and QEMU's PE sleeps unless an interrupt is pending, which needs an NVIC write Unicorn
  doesn't map.
- The generator's own rules (`sim_vectors::rules`), one per encoding and written from DDI0553 rB.z for a PE without
  the Security Extension and the FPU, give each encoding's fields, the registers it reads as values and their list of
  values, the state it reads, when a word is UNPREDICTABLE (anywhere, or in an IT block), when it writes the pc, the
  roles of its registers, and the outcome DDI0553 gives its cases or those of a condition. Tests compare them with the
  translator's: its UNPREDICTABLE cases, and the registers whose value changes its runs. A word that DDI0553 makes both
  UNPREDICTABLE and UNDEFINED isn't used [§C1.3.4 RNZWQ].
- A rule's outcome (a ruling). Where the oracles disagree and one gives it, the case's expected outcome is that one,
  with the rule and the others' outcomes, and the case is a disagreement too; a case the oracles agree on another
  outcome is `-unexpected`, and `expect` lists it (`unexpected ...`). A ruling sets an exception, a Q flag, or a completion in which only the pc
  moves on (and ITSTATE advances). The rulings, all but BKPT's and PLD's only where the instruction's
  condition passes; of two, the first whose case it is:
  - BKPT's is `bkpt`, the HardFault with HFSR.DEBUGEVT it escalates to with halting debug and DebugMonitor off [DDI0553
    rB.z §B13.4.1 RDVCR], which Unicorn gives and QEMU doesn't (a FORCED HardFault).
  - A store (STR, STRB, STRH, and the unprivileged ones) with the pc as its base is `undef_instr` ["if Rn == '1111'
    then UNDEFINED", §C2.4.224-236], which QEMU gives.
  - An LDRD or STRD (immediate) word of P 0 and W 0 whose sz, bits 5:4 of its second halfword, is 11 is `undef_instr`
    [§C2.3.2.2.2-3 p.506-507: the exclusives' and the acquires' space has no instruction of sz 11]. Neither oracle
    gives it (they complete the word or raise UNALIGNED), so such a case is `-unexpected`.
  - An LDM, STM, LDMDB, STMDB, LDRD, STRD, LDA, or STL whose base isn't a multiple of 4, or an LDAH or STLH whose base
    isn't one of 2, is `unaligned` [§B7.6 p.228, §E2.1.294], which QEMU gives. So is an STREX, STLEX, STREXH, or STLEXH:
    the alignment check precedes the monitor's [§E2.1.125 p.1976], but both oracles check the monitor first and
    complete, so the case is `-unexpected`. The translator's unit tests have them. An unaligned load-exclusive raises
    UNALIGNED on both, its expected outcome.
  - SMLAD and SMLADX set Q where the sum of both products and Ra doesn't fit 32 bits [§C2.4.188 p.854: "result =
    product1 + product2 + SInt(R[a])"], which QEMU gives and Unicorn doesn't, adding the products in 32 bits.
  - PLD and PLDW (immediate, register) complete and only the pc moves [§C2.4.140 p.789, §C2.4.141 p.790: "if is_pldw
    then Hint_PreloadDataForWrite(address); else Hint_PreloadData(address);"], which Unicorn gives; QEMU's PLDW jumps
    to 0 and leaves the Thumb state.
- An encoding's plan (`sim_vectors::plan`): its columns are its fields, each level a class of the values the rules
  choose for the field given the exact values of the fields before it (a register's group, low, high, SP, LR, or the
  pc, where allowed, and the same register as an earlier field; an immediate's or a list's patterns, `levels`: an
  immediate's 0, all ones, lowest and highest bit, and patterns that tell its bits apart, a list's all, lowest,
  highest, patterns, and their complements, a modified immediate's forms and rotations, a shift's types with four
  amounts; the edges of the field's condition, such as a list of only the base; a hint's number, one class), a value
  having every class it belongs to; a value for each register it reads (no base, index, or target), the memory's words for a load or a table
  branch, a base's offset 0 to 3 where it needn't be aligned and whether the access lies at a page's end, an index, a
  branch target (near, the window's ends, far, with each value of its low two bits), the carry (the whole NZCV for a
  condition), the monitor of an exclusive, nPRIV for CPS, MRS, and MSR, and the state it reads: SPSEL (MSP, PSP, and
  both the same) and the pc where a word names SP or the pc, GE (SEL), BASEPRI, PRIMASK and FAULTMASK, and the APSR
  (MRS, MSR, CPS). A value's levels are 5 edges (0, 1, the largest, the smallest, -1; a shift amount in a register 0,
  1, 31, 32, 33) and its list's values, each with the fault it shows, and for an operand of an immediate those
  relative to it (equal, one below, its negative, its complement; a saturation's bounds). One pass over each field's
  choices builds every combination of classes whose word the tables find for the encoding and the rules let stand,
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
  state its register's write reads, and a rule's corners (SMLAD's products that only Ra makes fit) get rows of their
  own where no row shows them. Other rows: an access that must be aligned gets three of an unaligned base, offsets 1
  to 3; every encoding gets rows in IT blocks with 1 to 4 instructions left, executed and skipped (a
  store-exclusive's executed ones also with its monitor open), of words that aren't UNDEFINED and have an effect, and
  an encoding with an UNDEFINED word gets it last in a block, executed and skipped; MOV (immediate) T1 gets each
  condition with each NZCV and every ITSTATE an IT instruction makes, passed and failed.
- A rule fixes everything else of a case: R0 to R14 but the values the row sets hold their markers (no two
  bytes alike); the state an instruction preserves (NZCV, Q, GE, SPSEL, nPRIV, BASEPRI, whether MSP and PSP are the
  same, the pc) is a function of the row's number in which every two bits take all four values in 32 rows; ITSTATE
  and its flags are those of the encoding's place among the rules, so that the encodings have every ITSTATE together.
  A change of one rule changes only its encoding's rows, but a new encoding moves the later ones' ITSTATEs. The roles:
  a base at the data window's middle with its column's offset, or at a page's end; a base that is its own index holds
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
- `record`: per case, the oracle's step from the filled regions with PRIMASK and FAULTMASK 0, and where that
  completed and the case's masks aren't both 0, a second step with them (QEMU aborts on a lockup, FAULTMASK with a
  fault, and escalates an SVC that PRIMASK masks). A case that kills a `record` call fails it with the case's id.
- `expect` builds each encoding's plan again, so that the inputs are its rows, and decides each case on its outcomes
  with PRIMASK and FAULTMASK 0, in this order: an access outside its regions (Unicorn's) is `-platform`; a load of
  the pc from an address that isn't a multiple of 4, or an outcome that leaves bits 1:0 of SP set, is
  `-unpredictable` [§C1.4.4 RDSDB]; a ruling's outcome where the oracles disagree and one gives it; a bus,
  memory-management, or secure fault both oracles give is `-platform` (the oracles' memory map, not the
  instruction); an outcome both give, unless it isn't DDI0553's (`-unexpected`, listed); else `-disagree`. Where both
  completed and agree, the outcome with the case's masks is the expected one, with those masks, if the oracles agree
  on it; else the one with 0. It fails on a results file whose ids or order differ from the inputs', or that is
  missing. It prints per class the cases, the expected outcomes, each reason's count, the pairs and triples shown of
  those claimed, a `left` line per pair whose rows gave no outcome with their reasons, a `never` line per encoding
  with the pairs of chosen classes and the triples no combination or register can show, by reason, and the totals; a
  value the rules forbid is no class, its citation in the rule.
- The classes run on `--jobs` threads (else `CARGO_BUILD_JOBS`, which `./x` sets, else 1), each with an oracle of its
  own; the files are the same on any number. No file is written before every class is done, and none if one fails.
- Exclusives: the monitor of a store-exclusive is set for its own address and size where its column says so, because
  both oracles tag the monitor with both and the M33 with neither (FAILED_APPROACHES.md); CLREX and the
  load-exclusives get none, or one at the data window's middle or elsewhere, with each size.
- An undefined word must raise UNDEFINSTR, or NOCP in the coprocessor space: a word the oracles agree on anything
  else is `-unexpected`, and `expect` lists it: an instruction the tables miss, or one the oracles decode where
  DDI0553 has none.

`./x vectors conformance` runs the cases every oracle must reproduce (`sim_vectors::conformance`) on both oracles;
`./x vectors record` and `./x vectors gen` run it first and end with its exit code where a case fails. To see what an
oracle's new version changes, `record` again and read the git diff of `results/`.

## Oracles

- **Unicorn 2.1.3** (`sim-vectors-unicorn`, GPLv2, a QEMU 5.0 core): `UC_MODE_THUMB | UC_MODE_MCLASS`, the
  Cortex-M33 model. Each step restores the context saved after the engine's creation (privileged Thread mode; the
  register API leaves CONTROL's cached privilege stale), runs the prelude, writes the registers, and runs until the
  address after the instruction (the instruction count doesn't stop inside an IT block). Exceptions are caught by
  the interrupt hook, not delivered; Unicorn reports a fault of the *next* instruction too (INVSTATE after `BX` to an
  even address), so an exception counts only if the pc didn't move, SVC excepted. Unicorn maps the windows and the
  oracles' Non-secure area alone; an access elsewhere stops it with an error, so with no MPU a data abort is an
  alignment fault. Unicorn stays Secure: it has no SAU and compiles its security lookup out, so every address is
  Secure to it and a Non-secure fetch faults ([the spike](../../specs/planned/vector-pipeline/spikes/non-secure.md)).
  The special registers are read in Handler mode, where Unicorn's register API reads them unprivileged too.
- **QEMU 11.1.2** (`qemu-system-arm -M mps2-an521 -global sse-200.CPU0_DSP=on -global sse-200.CPU0_FPU=on`, the
  SSE-200's first Cortex-M33 with the DSP extension and the FPU), driven through its gdbstub on an abstract Unix
  socket of its own: the debugger writes the core registers (ITSTATE included) and memory and steps exactly one
  instruction. It can't write the special registers (target/arm/gdbstub.c:419-422), so the prelude sets them and the
  debugger reads them back (the `m-system` feature, the current security state's). Every case runs in Non-secure
  state: after each reset, Secure, the debugger writes SAU_CTRL.ALLNS, VTOR_NS, and the LUTs of the memory protection
  controllers of the windows' RAM and of the oracles' Non-secure area (AIRCR.BFHFNMINS stays 0), and the prelude's
  Secure part enters Non-secure state by a BXNS. A fault shows as an exception entry (IPSR not 0), classified from
  both views of CFSR, HFSR, and SFSR; `monitor system_reset` (RAM kept) then returns to Secure Thread mode, as it
  does before a step that follows one that dropped the privilege. Before every case the debugger writes the case's
  three regions in full and the oracles' Non-secure area, so nothing of the last case or its exception entry is left
  in them; any other Non-secure address a case can store to faults or reads as zero, and the system control space
  keeps a store until the next reset.
- The prelude: on QEMU after a reset its Secure part, MOVW and MOVT of the Non-secure part's address and BXNS. Its
  Non-secure part, which both oracles run: SEV, so the event register is set (QEMU's would otherwise carry over from
  the last step: an exception entry sets it, only a reset clears it), MSR MSPLIM and PSPLIM 0 (no limit of an earlier
  case holds), MSP, PSP, PRIMASK, BASEPRI, FAULTMASK, and CONTROL last (once it drops the privilege an MSR does
  nothing), then CLREX or a load-exclusive of the monitor's size from its address; R13 is written after it.
- WFE: QEMU models the event register (without the SEV its WFE sleeps); on Unicorn WFE is a YIELD and SEV a no-op
  (unicorn op_helper.c:311-333), so its agreement on WFE says nothing about the event register.
- Both oracles derive from QEMU, so agreement is evidence, not proof; disagreements and the M33-specific behavior
  of specs/hardware/cortex-m33/ref/instruction-set.md are settled by hardware captures.

### Known disagreements

- Unicorn (QEMU 5) writes SP\[1:0\] as given by `MOV SP, Rm`, `ADD`/`SUB SP`, `MSR MSP`/`PSP`, and base writeback to
  SP (the M33 and QEMU 11: RAZ/WI); the generator writes only multiples of 4 to SP, MSP, and PSP, and a case that
  leaves SP with bits 1:0 set is `-unpredictable`.
- Unicorn checks no alignment for LDRD/STRD, LDM/STM/PUSH/POP, and LDA/STL (the M33 and QEMU 11: an UNALIGNED
  fault, the ruled outcome), executes a store with the pc as its base (UNDEFINED, the ruled outcome), and clears ITSTATE
  at an ISB in an IT block.
- QEMU 11's PLDW (immediate, register) jumps to 0 and leaves the Thumb state: ruled.
- Unicorn adds SMLAD's and SMLADX's products in 32 bits, setting Q where only the whole sum fits: ruled.
- A load or store from SP plus 0x800 to 0xFFF reaches past the stack window, where the STM32U585's SRAM4 ends,
  Unicorn maps nothing, and QEMU's SSRAM1 faults: the case is `-platform`.

