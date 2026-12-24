# Features 3b and 3c: the core's own registers, PendSV, and the replay of the board's cases

Status: built, part 3b (8e4f8a41f; [report](own-registers-report.md)) and part 3c (4ce821fa8;
[report](replay-report.md)); the design read's eleven
findings folded in ([Changes after the design read](#changes-after-the-design-read)), and the choices agreed by the
human ([Decisions](#decisions)). Milestone: [interrupts](README.md). Two parts of feature 3
([Features](README.md#features)), each built by one author; the first part of the feature is built
([asynchronous-exceptions.md](asynchronous-exceptions.md), 27e7cd4a6). Part 3b, the registers and the kernel, builds
on it and on feature 0's kernel (2d091218d), and needs nothing of the board. Part 3c, the replay, builds on 3b and on
feature 2a's format ([board-cases.md](board-cases.md)), which is designed and not built: what it takes from it
stands under [The replay](#the-replay-feature-3c).

Oracle tests: for 3b, the board's answers that the spike showed
([the options and the accesses](spikes/board-programs.md#the-options-and-the-accesses)) and the PendSV kernel's line
of `bench/firmware/irqbench/expected.txt` (feature 0); for 3c, the cases of ICSR and of SHPR1 to SHPR3 that feature
2 records on the STM32U575, under `tests/vectors/programs/expected/`, named here by their commit once they exist.

## Goal
A load or store of the core at an address of the System Control Space reaches the architecture, which answers it
from its state ([The core's own registers](concept.md#the-cores-own-registers)). ICSR, its NMI bits apart, and SHPR1
to SHPR3 are built: firmware pends PendSV and SysTick's exception and sets the system handlers' priorities. Part 3b
is done when:
- a write that makes an exception due is followed by that exception's entry at the boundary after its instruction,
  in the same run, on a chip with models and on one without;
- an access to another address of the System Control Space, an unprivileged access, and a write of 1 to PENDNMISET
  are bus faults;
- a chip with a window over the System Control Space doesn't compile with an Armv8-M core;
- ICSR and the SHPRs answer as the board did in the spike: a narrow access by its lanes, a set and a clear bit
  together, RETTOBASE, VECTPENDING, and the bits that the SHPRs hold;
- `irqbench-pendsv-switch` runs in `./x bench` and in the benchmark tests with its line, the 65 benchmarks stay
  within 2 %, and `./x gate` passes.

Part 3c is done when the board's cases of `scb` replay with the board's outcomes, the replay counts every other
case by the block it waits for, the regions of 3b's code that the replay alone reaches are measured, and `./x gate`
passes.

## Public API
One item, agreed by the human word for word (2026-12-23; [milestone](README.md#public-api)):

> A chip whose description has a window over an address that the core's architecture answers itself doesn't compile
> with that core: `Translator::<I, C>::new` fails at compile time with "a window of the chip lies over the core's
> own registers". For `Armv8m` these addresses are the System Control Space, `0xE000_E000..0xE000_F000`.

Crate interfaces: `sim::memory::Code` gains `take_end`, the bus's; `Translate` (`crates/sim/src/exec/block.rs:206`)
gains three items, and its safety text one rule.

```rust
/// The addresses of the registers the core answers itself, empty for an architecture with none.
const OWN: Range<u32>;
/// The value of the core's load at `transfer`, inside `OWN`; `None` is a bus fault at its address.
fn read_own(state: &Self::State, transfer: Transfer) -> Option<u32>;
/// The core's store of `value` at `transfer`, inside `OWN`; `None` is a bus fault; `Some(true)` where it changed
/// what the core takes next: the engine asks `Translate::execution` at the boundary after the instruction.
fn write_own(state: &mut Self::State, transfer: Transfer, value: u32) -> Option<bool>;
```

## How
- **Where the access turns.** At the head of `refused` (`crates/sim-engine/src/native.rs:1263`), where every single
  transfer that the bus refused ends, a load's or a store's, from the quick path and the general one (`:786`, `:988`,
  `:1249`). An address inside `I::OWN` goes to the architecture; any other faults as today. An address of the range
  has no window, so its transfer always arrives there: route 0 answers the bus's fault (`Gap`, `:845`;
  `Bus::unrouted`, `crates/sim/src/memory.rs:2768`). No route, leaf, or page-table entry changes, and `refused` is
  cold: an access that a target answers pays nothing, and one that faults pays one compare.
- **The answer runs on the state alone,** as the rare path does (`Translate::rare`, `block.rs:236`). The helper
  makes the one reference to the state from the context's pointer (`Context::state`, `native.rs:115`), as
  `rare_path` does (`:1390`); `entered` keeps giving the code tracking and the bus alone (`:672-694`). At an access
  the code holds the registers of the map outside the state, and the state's pc is stale; the flags and ITSTATE are
  stored before it. So `Translate`'s safety text gains: an answer reads and writes only the words that the code keeps
  in the state across an access. For Armv8-M these are IPSR, CONTROL, the masks, and the exception state, whose word
  `exception` is 0 in every instruction's access.
- **`None` is today's bus fault.** `refused` goes on: PRECISERR with BFAR at the address (`Translate::fault`,
  `crates/sim-arch-armv8m/src/translate/mod.rs:793`). The answer refuses a register that isn't built, and an access
  in Thread mode with CONTROL.nPRIV 1 [DDI0553 rB.z §B8.2 p.267], by IPSR and CONTROL, as `MRS` and `MSR` test it
  (`descriptions/system.rs:44`). The board answers it so, with BFAR at the address and the register unchanged
  ([the spike](spikes/board-programs.md#the-options-and-the-accesses)). No width is refused: a byte or a halfword
  acts on its lanes of the word.
- **An unaligned access never arrives:** the System Control Space is Device memory, where the core's alignment
  refuses it or stops before the transfer (`memory_map.rs:17`, `:47`). `Translate::OWN`'s text states the rule.
- **A write that changes what is due.** `write_own` answers `Some(true)` where an exception is due after the write,
  by `PendingExceptionDetails`. The helper then returns `SLOW_ENDED` (`block.rs:661`): the block leaves by
  `ExitReason::Resume`, the instruction completes in its cold copy, and the copy leaves by `ExitReason::Ended`
  ([the early end](../../architecture/agenda.md#the-early-end)). A write that pends an exception which isn't due,
  PendSV in a handler of higher priority, returns as any store, and the handler's return takes it.
- **How the engine tells the two ends apart.** At an `Ended` exit (`crates/sim-engine/src/lib.rs:893`) the engine
  takes the bus's end flag (`Bus::take_end`, `memory.rs:2435`). Every operation of the bus that ends a run sets it
  (`:2055`, `:2162`), and it outlives the access's answer, as the fault path relies on (`reacted`,
  `native.rs:1046`). Set, the run ends, as today. Clear, the architecture asked: `settled`, and the run goes on at
  the state's key while its budget holds. The engine reaches the flag through the bus as it holds it, `dyn Code`
  (`memory.rs:289`), which gains the method.
- **A chip whose accesses end no run.** The chipset's `ends_runs` (`native.rs:1462`) becomes `Bus::<C>::ENDS_RUNS`
  or a nonempty `I::OWN`. The layout then gives each access its end path, and each instruction its copy
  (`block.rs:564`, `:1392`; `translate/emitter.rs:263`). The bus's leaves and the helpers of a target keep their
  constant test (`memory.rs:2301`). The bench machine has models, so its code stays.
- **The largest block grows.** With the end paths, the block of 48 `STMDB` of 14 registers takes 159 808 bytes and
  its stepping version 162 252; with the stubs the three take 322 752 bytes, where they take 247 KiB today (the
  design read and the author measured it). Two things follow. The block outgrows what a block's output reserves
  (`CODE_BYTES`, `block.rs:622`, 128 KiB), so compiling would allocate: `CODE_BYTES` becomes 256 KiB. And the three
  take more than half of the smallest arena (`MIN`, `crates/sim-engine/src/arena.rs:22`, 512 KiB), which the test
  of the largest block asks for: that bound becomes three quarters of the smallest arena. `MIN` stays: the engine
  needs the three to fit beside a chip's routines, of which the U585's take about 62 KB, and a quarter of the arena
  stays for them. Not `MIN` at 1 MiB, which would keep "under half": 13 places in 8 test files ask for an arena of
  512 KiB, the ISA vectors' runner among them, and two tests would need new expected values. The shortfall of
  `CODE_BYTES` exists today on every chip with models, whose largest block no test builds. Not a lower cap of a
  block and not a shorter end path: both change the code of every chip with models, which the benchmarks measure.
- **No target there.** Where `Translator<I, C>` builds its chipset (`with_chipset`,
  `crates/sim-engine/src/lib.rs:404`), a constant assertion over `C`'s windows and `I::OWN`, by a `const fn` of
  `sim::memory`, a crate interface; a compile-fail test stands beside
  `crates/sim-engine/tests/compile/fail/core_of_another_chip.rs`. The assertion is generic over `I` and `C`, so it
  shows where the translator is built for a chip: a build shows it, `cargo check` doesn't, as with sim's own
  (`crates/sim/tests/compile/main.rs`). So the test needs a case that passes, which makes trybuild build every case;
  sim-engine's compile tests have none today (`tests/compile/main.rs:14-17`) and gain one.
- **ICSR** (`0xE000_ED04`, word-only [§D1.2.126 p.1675-1679]). A read gives VECTACTIVE from IPSR, RETTOBASE from
  the active word, VECTPENDING, the pending and enabled exception of the highest priority, and PENDSVSET and
  PENDSTSET from the pending word's bits 14 and 15 (`state.rs:94-96`); ISRPENDING is 0 until feature 4 gives the
  state its interrupts; PENDNMISET reads 0, since nothing pends an NMI. A write of 1 to a SET bit sets bit 14 or 15,
  and to a CLR bit clears it; a write of 1 to PENDNMISET or to PENDNMICLR is refused, and leaves the register as it
  was, also where the same store sets another bit (RNSWG [§B8.2 p.267];
  [The parts built](README.md#the-parts-built)).
- **SHPR1 to SHPR3** (`0xE000_ED18` to `0xE000_ED20`, at each width [§D1.2.234 p.1844]) are the state's `shpr`
  words (`state.rs:106`), which `ExceptionPriority` reads (`exceptions.rs:206`). A write keeps the implemented bits
  of the fields that exist ([system-registers.md](../../hardware/cortex-m33/ref/system-registers.md#3-scb)). The
  state gains one word for those bits, which `Armv8m::reset` writes from the value's `basepri_mask`
  (`crates/sim-arch-armv8m/src/lib.rs:150`, `reset.rs:35`): the count of priority bits is the core's configuration,
  and the answer has the state alone.
- **What the manual leaves open, the board decides**
  ([the spike](spikes/board-programs.md#the-options-and-the-accesses)), by the concept's rule. A byte or halfword
  access of ICSR, UNPREDICTABLE, acts on its lanes: a store of 0x14 to its top byte pends PendSV and SysTick's
  exception. A SET and its CLR bit written together, UNKNOWN, toggle the pending state. RETTOBASE reads 0 in Thread
  mode, and ISRPREEMPT 0 in a program's read. VECTPENDING names the exception that is pending and enabled, under
  PRIMASK and under a handler of higher priority too. The SHPRs hold the bits 0x00F0_F0F0, 0xF000_0000, and
  0xF0F0_00F0: four bits per field, DebugMonitor's among them. Feature 2's cases fix each, and what the spike didn't
  run: VECTPENDING under BASEPRI and FAULTMASK, and a T form. A case that the manual's text contradicts is a
  question for the lead, with the case.
- **A frame's store** at one of these addresses is refused, STKERR: one of the two outcomes that the manual allows
  (RRJHJ [§B8.2 p.267]). The answer tells it by the word `exception`, as `Translate::fault` does
  (`translate/mod.rs:795`). A frame's access has no copy ([limits](../../architecture/agenda.md#limits)), so it
  can't ask.
- **A frame's load and a vector's load** at these addresses aren't told from an instruction's here: at a return the
  word `exception` is 0, and the helper has no pc. The answer would take the handler's privilege, where the manual
  takes that of the mode returned to [§E2.1.394 p.2077]. In this feature it changes no outcome: no whole frame and no
  vector table lies in ICSR and the SHPRs, so a load beside them faults, UNSTKERR or the vector's fault. Feature 4's
  note takes the rule for both loads, since NVIC_IPRn can hold a frame.

## The replay, feature 3c
Feature 2's note has the cases' format ([a case and its files](board-cases.md#a-case-and-its-files)). The replay
reads `tests/vectors/programs/expected/` alone, per case: its name; `needs`, the blocks that the case waits for; the
image, the bytes from the code window's start that the board ran, with the vector table, the handlers, and the
program; and the outcome, the end, the registers, the system registers' words, and the bytes written. It needs no
assembler. It is a test binary of `sim-model-cortex-m`, which runs each case through `CortexM::run_until`, on a chip
of the vector windows and a core with the board's options: 4 priority bits, VTOR at the code window's start, halting
debug enabled, so that the BKPT halts. Not a test of the architecture beside the ISA vectors' runner
(`crates/sim-arch-armv8m/tests/isa/main.rs`): feature 4's cases of a line need the core model's hand-over of the
lines, and feature 5's its run loop ([nvic.md](nvic.md#the-replay)), and the replay then doesn't move. Every case starts
from the one state of feature 2's note, and its program sets the rest. It runs each case whose `needs` is `scb`
alone to its end and compares the whole outcome. The others it counts by the block they wait for, and a test holds
that every case runs or waits; features 4 and 5 add their blocks. Feature 2a's cases exist when the replay is
built; 2b's sweep of ICSR and the SHPRs and its family join at 2b's commit. A case that fails the replay is a
finding for the lead, with the case: the board decides, and 3b's code follows it. One is known before the replay
exists: where a second BusFault comes while BFARVALID is set, the M33 keeps the first fault's address in BFAR, as
feature 2b's programs of the unprivileged accesses show, and sim overwrites it (`translate/mod.rs:807`). The manual
leaves it IMPLEMENTATION DEFINED [DDI0553 rB.z §B3.12 p.88], so sim follows the board, and 3c changes it.

- **The outcome's system registers** the replay reads from the state through its seam, the built ones by their views
  as a privileged access: `read_own` refuses at an end in unprivileged Thread mode, and SHCSR's active bits and the
  fault status have no register.
- **No program reaches a register that isn't built:** a program and its handlers name the registers of feature 2's
  table alone, so the shared handler of an unexpected exception reads no fault status, which would be a bus fault in
  sim, and in HardFault a lockup.
- **The outcome holds no byte of the stack window.** An asynchronous entry leaves its frame there with the return
  address, of which sim stacks the address behind the store or the `CPSIE`, and the M33 most likely a later one: it
  executes one or two instructions more before the entry, the barriers among them
  ([the spike](spikes/board-programs.md#what-a-program-must-wait-for)). Both are legal
  ([Deferred](README.md#deferred)). A handler logs the words of its frame that a case shows.

## The PendSV kernel in `./x bench`
`common.BENCHMARKS` takes `build.IRQBENCH_PENDSV` after `build.IRQBENCH` (`tools/bench/common.py:16-17`), and
`reference.simulators_of` leaves Unicorn out of it too (`tools/bench/reference.py:61`). `./x bench --write` writes
its entries of `bench/numbers.toml`, and `STORED` takes its row, the 66th
(`crates/sim-model-bench/tests/benchmarks/cycles.rs:18`): the pattern then checks it, with no test code
([the benchmark tests](../../architecture/benchmarks.md#the-benchmark-tests)). A yield is a store to ICSR that asks,
so each switch takes the path out of the block, the copy, and the ask.

## Where a number is needed
| Number | Target | Who measures |
|---|---|---|
| the turn in `refused`: the 65 windows of `./x bench main` | no number moves | the author, by the spike |
| the flag's test at each `Ended` exit: the windows whose accesses end runs, `sigbench`'s among them | within 2 % | the author |
| host instructions per switch of `irqbench-pendsv-switch`, with the share of the path out of the block, the copy, and the ask | none in advance ([Benchmarks](README.md#benchmarks)); reported | the author, from `./x bench` and one callgrind run |
| wall time against QEMU, QEMU `-icount`, and Renode | sim faster than each | the human, `./x bench-reference` at the milestone's end |
| the bytes of the largest block with its end paths, alone and with the stubs and its version | under `CODE_BYTES`, and under three quarters of `MIN`; 159 808 bytes alone and 322 752 for the three | the author, by the block's test |
| the regions of 3b's code of the registers that the replay alone reaches, by `cargo llvm-cov` over the replay's binary alone ([Oracle tests](README.md#oracle-tests)) | each region the replay doesn't reach listed in the report with its reason: a case to add, or what the board can't record | 3c's author |

A spike by the author, before the registers: the turn in `refused` with one register that reads 0, on the bench
machine. Its target is the first row; a number that moves is a design finding for the lead.

## Tests that decide "done"
- 3c, the replay: the cases of ICSR and of SHPR1 to SHPR3 pass, and every other case waits for a block that isn't
  built.
- 3b, the board's answers of the spike, each at its place in the report: the lanes of a narrow access of ICSR, a
  set and a clear bit together, RETTOBASE in Thread mode and in a handler, VECTPENDING under PRIMASK and in a handler
  of higher priority, the SHPRs' bits, and an unprivileged access with its BFAR.
- 3b, the author's, each rule at its citation: a frame's store at ICSR is STKERR; a T form at ICSR is a bus fault in
  every mode, with BFAR at its address and the cycles of an access's fault, and an unaligned one stays UNALIGNED
  ([Decisions](#decisions)); a store of 1 to PENDNMISET is refused and leaves the register,
  also with PENDSVSET in the same store; the SHPRs keep the implemented bits of a core with 3 and with 8 priority
  bits [§D1.2.234 p.1844-1845]; an access to an address of the range without a built register faults as before the
  feature.
- The transfers of an instruction with several: `LDM`, `STM`, `LDRD`, `STRD`, the exclusives, and a table branch at
  the built registers; an `STRD` over two SHPRs whose first word asks and whose second goes on in the copy, and one
  whose second word faults there.
- On the engine, with the machine of the architecture's tests and with a toy chip with a model: one run with budget
  left takes PendSV after the store that pends it and reaches its handler, with the store in a block's middle, as
  its last instruction, and inside an IT block; the store's run, cut at every cycle, ends as one run, on a chip
  without models at a spent budget too; the toy chip's access that ends the run still ends it.
- The compile-fail test of the public API item, with its message, beside a case that passes; and the kernel in the
  benchmark tests' pattern,
  with the fast path on and off and in slices, and in the tool tests below.

## Changes of another author's tests
Each drafted for the human's agreement:
- `tools/bench/test_membench.py`: the benchmarks' list gains the PendSV list after `irqbench`'s (`:106-108`);
  feature 0's test that neither interrupt list holds a benchmark keeps that for the SysTick list alone (`:253-267`);
  the lists before `sigbench`'s are `irqbench`'s, then the PendSV list (`:322-324`).
- `tools/bench/test_expected.py:16-18`: the word `irqbench` holds both lists.
- `crates/sim-arch-armv8m/tests/unit/reset.rs:30`, `:82`: one line each for the state's word.
- `crates/sim-engine/tests/unit/main.rs:1027`, the largest block in the smallest arena: its bound becomes three
  quarters of that arena, and its sentence says so, with the measured bytes; nothing else of it changes.
  `crates/sim-engine/tests/unit/allocations.rs:84` stays as it is, and passes again once `CODE_BYTES` holds the
  block.
- `crates/sim-engine/tests/compile/main.rs:14-17`: one line for the case that passes.
- `crates/sim-arch-armv8m/src/translate/runs/exclusive.rs:183`: the comment "with no MPU, privilege changes no
  access" gains the exception of the core's own registers; the test's values stay.

## Risks
- **The state during an access.** A word that the code held in a host register across an access would be read stale
  or lost. Only the map's registers live outside the state there, and its pc is stale (`block.rs:183-185`); the
  design read walked the words that the answer uses.
- **A stale end flag.** A frame's access that ends a run leaves the flag set to the run's old end
  ([limits](../../architecture/agenda.md#limits)); a later write that asks then ends the run early, and the next
  run's start asks: no outcome changes.
- **An ask and a bus's end in one instruction** end the run, the safe rule. No test shows it: no instruction of
  Armv8-M reaches ICSR or an SHPR and a target.
- **Cold code on a chip without models,** such as the machine of the architecture's tests, grows by each access's
  end path, by 30 % for the largest block ([How](#how)); the author reports the arena's bytes of the ISA tests
  before and after.
- **The cases can change the code:** the spike showed the board's answer at each open point ([How](#how)) but two,
  VECTPENDING under BASEPRI and FAULTMASK, and a T form; feature 2's cases can still differ from a program of the
  spike.

## Mechanisms added, each with what it replaces
- `Translate::OWN`, `read_own`, and `write_own`, and the turn in `refused`: replace the bus fault at these addresses.
- The engine's test of the bus's end flag at an `Ended` exit: none replaced; an `Ended` exit always ended the run.
- The state's word of the implemented priority bits, beside the translator's constant `basepri_mask`, and the replay
  of the board's cases: none replaced.

## What it deletes
The sentences that the feature makes false, each replaced where it stands: that an access can end a run only on a
chip with models or a connection to the core (`memory.rs:2299-2300`, `block.rs:562-563`,
[the early end](../../architecture/agenda.md#the-early-end), `agenda.md:105-107`, `:172`); that
`ExitReason::Ended` and the copy's exits always end the run (`block.rs:277-279`, `:333-334`, `:338`, `:656-661`,
`:1236-1238`; `crates/sim-engine/src/lib.rs:12`, `:878-884`; `agenda.md:126`); that the access helpers reach the
code tracking and the bus alone (the safety texts of `native.rs:1391-1393` and of `entered`), and that the callee
ignores the store's value (the gamma skips at `native.rs:784`, `:986`, `:1247`); what
`descriptions/memory.rs:6-8` says of the unprivileged forms; and that no kernel of the two interrupt lists is a
benchmark (`tools/bench/test_membench.py:246-248`, `tools/bench/build.py:102-103`). No code.

## Changes after the design read
The design read's eleven findings (2026-12-23), folded in. Two large: the replay can't compare an asynchronous
frame's return address, so the outcome holds no byte of the stack window; and with an end path at each access the
largest block outgrows a size of the engine, which grows, and the bound of one engine test, which moves. The others: the
compile test needs a case that passes; the T forms' fault with BFAR, its cycles, and the alignment first; a frame's
load and a vector's load, which feature 4 takes; tests for 3 and 8 priority bits, the NMI bits, the instructions
with several transfers, and the store that asks at a block's end and in an IT block; no program reaches a register
that isn't built; PENDNMICLR; how the replay reads the registers; the stale lines; and the sentences to replace.
The read found that every aligned single transfer reaches the turn, that the state's words are whole there, and
that the code supports each of the five open points. Of them, the human agreed the T forms; the state's word of
configuration, the bus's flag, and the turn in `refused` are the note's mechanisms ([How](#how)), which the read
supports; a frame's store stays open. The replay became a part of its own, 3c, since it needs feature 2a's format
and the registers don't.

## Open, for the human
None of this part. A frame's load at these registers is feature 4's, which the board's case `unframe` shows
([nvic.md](nvic.md#open-for-the-human)).

## Decisions
The human's, 2026-12-23:
- The public API item as [Public API](#public-api) words it, its range the whole System Control Space. Not the three
  blocks' ranges alone, which would leave the rest of the space to a chip. Why: the space is the processor's
  [DDI0553 rB.z §B8.2 p.266].
- The eight unprivileged forms, `LDRT`, `STRT`, and the six others, test their address against `OWN` in their own
  code and raise the bus fault. They are unprivileged in every mode [§E2.1.301 p.2045], and the engine's access
  forms carry no privilege (`block.rs:687`), so sim runs them as the privileged forms (backlog `A-mpu-enforce`); at
  these registers that is wrong for the first time. The test stands behind the core's alignment, so an unaligned
  T form still ends UNALIGNED [§E2.1.419 p.2088]; the raise stores BFAR, which `Translate::fault` writes and a
  raise of generated code doesn't (`translate/mod.rs:807`); and it charges the cycles of an access's fault. Not a
  stated limit until `A-mpu-enforce`, against "a register that is built answers every access"; not a privilege in
  the access forms, which doubles the engine's tables of helpers. The board's cases of the eight forms at ICSR
  showed the BusFault since, from Thread mode and from a handler (2026-12-23, feature 2b's record).
- `CODE_BYTES` grows to 256 KiB. The arena's `MIN` stays 512 KiB, and the test of the largest block takes three
  quarters of the smallest arena as its bound, in place of half ([How](#how)). Not `MIN` at 1 MiB, which the human
  had agreed first: it changes 13 places in 8 test files and two tests' expected values, where the lead had said
  one test's numbers. Why: the engine needs the block to fit beside a chip's routines, which it does with a quarter
  of the arena to spare; no code of the engine rests on the half.
- The engine's compile tests gain a case that passes, so that the test of the public API item builds its case.

The board's, by the concept's rule that sim follows it where the manual allows two ways [§B8.2 p.267]: a frame's
store at these registers is a bus fault. Feature 2a's case `frame` showed it (2026-12-23): an `SVC` whose frame
lies on NVIC_IPR8 to NVIC_IPR15 ends in HardFault with STKERR in CFSR, the eight registers unchanged, and SVCall
left pending. The other way, the store done, would have needed an ask inside an entry.
