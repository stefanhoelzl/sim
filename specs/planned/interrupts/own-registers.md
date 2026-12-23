# Feature 3b: the core's own registers, and PendSV

Status: drafted (2026-12-23), before its design read. Milestone: [interrupts](README.md). The second of feature 3's
two parts ([Features](README.md#features)); the first is built
([asynchronous-exceptions.md](asynchronous-exceptions.md), 27e7cd4a6). It builds on that part, on feature 2's cases,
and on feature 0's kernel (2d091218d). Feature 2 is designed and not built ([board-cases.md](board-cases.md)): what
this note takes from it stands under [The replay](#the-replay).

Oracle tests: the cases of ICSR and of SHPR1 to SHPR3 that feature 2 records on the STM32U575, under
`tests/vectors/programs/expected/`, named here by their commit once they exist; the PendSV kernel's line of
`bench/firmware/irqbench/expected.txt` (feature 0).

## Goal
A load or store of the core at an address of the System Control Space reaches the architecture, which answers it
from its state ([The core's own registers](concept.md#the-cores-own-registers)). ICSR, its NMI bits apart, and SHPR1
to SHPR3 are built: firmware pends PendSV and SysTick's exception and sets the system handlers' priorities. Done when:
- the board's cases of ICSR and of SHPR1 to SHPR3 replay with the board's outcomes, and the replay counts every
  other case by the block it waits for;
- a write that makes an exception due is followed by that exception's entry at the boundary after its instruction,
  in the same run, on a chip with models and on one without;
- an access to another address of the System Control Space, an unprivileged access, and a write of 1 to PENDNMISET
  are bus faults;
- a chip with a window over the System Control Space doesn't compile with an Armv8-M core;
- `irqbench-pendsv-switch` runs in `./x bench` and in the benchmark tests with its line, the 65 benchmarks stay
  within 2 %, and `./x gate` passes.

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
- **The answer runs on the state alone,** as the rare path does (`Translate::rare`, `block.rs:235`). The helper
  makes the one reference to the state from the context's pointer (`Context::state`, `native.rs:115`), as
  `rare_path` does (`:1390`); `entered` keeps giving the code tracking and the bus alone (`:672-694`). At an access
  the code holds the registers of the map and the flags outside the state, so `Translate`'s safety text gains: an
  answer reads and writes only the words that the code keeps in the state across an access. For Armv8-M these are
  IPSR, CONTROL, the masks, and the exception state.
- **`None` is today's bus fault.** `refused` goes on: PRECISERR with BFAR at the address (`Translate::fault`,
  `crates/sim-arch-armv8m/src/translate/mod.rs:789`). The answer refuses a register that isn't built, and an access
  in Thread mode with CONTROL.nPRIV 1 [DDI0553 rB.z §B8.2 p.267], by IPSR and CONTROL, as `MRS` and `MSR` test it
  (`descriptions/system.rs:44`). The board answers it so, with BFAR at the address and the register unchanged
  ([the spike](spikes/board-programs.md#the-options-and-the-accesses)). No width is refused: a byte or a halfword
  acts on its lanes of the word.
- **An unaligned access never arrives:** the System Control Space is Device memory, where the core's alignment
  refuses it or stops before the transfer (`memory_map.rs:17`, `:47`). `Translate::OWN`'s text states the rule.
- **A write that changes what is due.** `write_own` answers `Some(true)` where an exception is due after the write,
  by `PendingExceptionDetails`. The helper then returns `SLOW_ENDED` (`block.rs:658`): the block leaves by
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
  (`block.rs:561`, `:1501`; `translate/emitter.rs:263`). The bus's leaves and the helpers of a target keep their
  constant test (`memory.rs:2301`). The bench machine has models, so its code stays.
- **No target there.** Where `Translator<I, C>` builds its chipset (`crates/sim-engine/src/lib.rs:407`), a constant
  assertion over `C`'s windows and `I::OWN`, by a `const fn` of `sim::memory`, a crate interface; a compile-fail
  test stands beside `crates/sim-engine/tests/compile/fail/core_of_another_chip.rs`.
- **ICSR** (`0xE000_ED04`, word-only [§D1.2.126 p.1675-1679]). A read gives VECTACTIVE from IPSR, RETTOBASE from
  the active word, VECTPENDING, the pending and enabled exception of the highest priority, and PENDSVSET and
  PENDSTSET from the pending word's bits 14 and 15 (`state.rs:94-96`); ISRPENDING is 0 until feature 4 gives the
  state its interrupts; PENDNMISET reads 0, since nothing pends an NMI. A write of 1 to a SET bit sets bit 14 or 15,
  and to a CLR bit clears it; to PENDNMISET it is refused ([The parts built](README.md#the-parts-built)).
- **SHPR1 to SHPR3** (`0xE000_ED18` to `0xE000_ED20`, at each width [§D1.2.234 p.1844]) are the state's `shpr`
  words (`state.rs:105`), which `ExceptionPriority` reads (`exceptions.rs:188`). A write keeps the implemented bits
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
  [§B8.2 p.267]. The answer tells it by the word `exception`, as `Translate::fault` does (`translate/mod.rs:791`). A
  frame's access has no copy ([limits](../../architecture/agenda.md#limits)), so it can't ask.

## The replay
Feature 2's note has the cases' format ([a case and its files](board-cases.md#a-case-and-its-files)). The replay
reads `tests/vectors/programs/expected/` alone, per case: its name; `needs`, the blocks that the case waits for; the
image, the bytes from the code window's start that the board ran, with the vector table, the handlers, and the
program; and the outcome, the end, the registers, the system registers' words, and the bytes written. It needs no
assembler. It is a test binary of `sim-arch-armv8m` beside the ISA vectors' runner
(`crates/sim-arch-armv8m/tests/isa/main.rs`), on a chip of the vector windows and a core with the board's options: 4
priority bits, VTOR at the code window's start, halting debug enabled, so that the BKPT halts. Every case starts
from the one state of feature 2's note, and its program sets the rest. A word of the outcome whose register isn't
built, SHCSR's active bits among them, the replay compares through the state's seam. It runs each case whose `needs`
is `scb` alone to its end and compares the whole outcome. The others it counts by the block they wait for, and a
test holds that every case runs or waits; features 4 and 5 add their blocks.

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
| the regions of this feature's code of the registers that the replay alone reaches, by `cargo llvm-cov` over the replay's binary alone ([Oracle tests](README.md#oracle-tests)) | each region the replay doesn't reach listed in the report with its reason: a case to add, or what the board can't record | the author |

A spike by the author, before the registers: the turn in `refused` with one register that reads 0, on the bench
machine. Its target is the first row; a number that moves is a design finding for the lead.

## Tests that decide "done"
- The replay: the cases of ICSR and of SHPR1 to SHPR3 pass, and every other case waits for a block that isn't built.
- The author's, each rule at its citation: a frame's store at ICSR is STKERR; a T form at ICSR is a bus fault in
  every mode ([Open, for the human](#open-for-the-human), 1); an access to an address of the range without a built
  register faults as before the feature.
- On the engine, with the machine of the architecture's tests and with a toy chip with a model: one run with budget
  left takes PendSV after the store that pends it and reaches its handler; the store's run, cut at every cycle, ends
  as one run; the toy chip's access that ends the run still ends it.
- The compile-fail test of the public API item, with its message; and the kernel in the benchmark tests' pattern,
  with the fast path on and off and in slices, and in the tool tests below.

## Changes of another author's tests
Each drafted for the human's agreement:
- `tools/bench/test_membench.py`: the benchmarks' list gains the PendSV list after `irqbench`'s (`:106-108`);
  feature 0's test that neither interrupt list holds a benchmark keeps that for the SysTick list alone (`:253-267`);
  the lists before `sigbench`'s are `irqbench`'s, then the PendSV list (`:322-324`). The milestone file cites the
  third at its lines before feature 0, `:263-265`, and doesn't name the second, which feature 0 added.
- `tools/bench/test_expected.py:16-18`: the word `irqbench` holds both lists.
- `crates/sim-arch-armv8m/tests/unit/reset.rs:30`, `:82`: one line each for the state's word. The milestone file
  expects none for feature 3; its rule for every field the state gains covers it.
- `crates/sim-arch-armv8m/src/translate/runs/exclusive.rs:183`: the comment "with no MPU, privilege changes no
  access" gains the exception of the core's own registers; the test's values stay.

## Risks
- **The state during an access.** A word that the code held in a host register across an access would be read stale
  or lost. Assumed: only the map's registers and the flags live outside the state there (`block.rs:183-185`); the
  author checks the emitter.
- **A stale end flag.** A frame's access that ends a run leaves the flag set to the run's old end
  ([limits](../../architecture/agenda.md#limits)); a later write that asks then ends the run early, and the next
  run's start asks: no outcome changes.
- **An ask and a bus's end in one instruction** end the run, the safe rule. No test shows it: no instruction of
  Armv8-M reaches ICSR or an SHPR and a target.
- **Cold code on a chip without models,** such as the machine of the architecture's tests, grows by each access's
  end path; the author reports the arena's bytes of the ISA tests before and after.
- **The cases can change the code:** the spike showed the board's answer at each open point ([How](#how)) but two,
  VECTPENDING under BASEPRI and FAULTMASK, and a T form; feature 2's cases can still differ from a program of the
  spike.

## Mechanisms added, each with what it replaces
- `Translate::OWN`, `read_own`, and `write_own`, and the turn in `refused`: replace the bus fault at these addresses.
- The engine's test of the bus's end flag at an `Ended` exit: none replaced; an `Ended` exit always ended the run.
- The state's word of the implemented priority bits, beside the translator's constant `basepri_mask`, and the replay
  of the board's cases: none replaced.

## What it deletes
The sentences that say an access can end a run only on a chip with models or a connection to the core
(`memory.rs:2299-2300`, `block.rs:559-560`, [the early end](../../architecture/agenda.md#the-early-end)), that
`ExitReason::Ended` always ends the run (`block.rs:332-333`), and that no kernel of the two interrupt lists is a
benchmark (`tools/bench/test_membench.py:246-248`). No code.

## Open, for the human
1. **The T forms.** `LDRT`, `STRT`, and the six others are unprivileged in every mode [§E2.1.301 p.2045], and the
   engine's access forms carry no privilege (`block.rs:684`), so sim runs them as the privileged forms (backlog
   `A-mpu-enforce`). At these registers that is wrong for the first time: privileged code's `LDRT` of ICSR must fault.
   Recommended: the eight T forms test their address against `OWN` in their own code and raise the bus fault, a few
   host instructions on eight rare instructions; feature 2's sweep runs the eight forms at ICSR, from privileged
   Thread mode and from a handler. The other ways: state the limit until `A-mpu-enforce`, against "a register that is
   built answers every access"; or the access forms gain the privilege, which doubles the engine's tables of helpers.
2. **A frame's store at these addresses is a bus fault.** Recommended; the other way, the store done, needs an ask
   inside an entry. The manual allows both [§B8.2 p.267], and the concept lets the board decide: feature 2's case
   `frame` records what the M33 does ([the designed programs](board-cases.md#what-the-plan-covers)), and its outcome
   comes to the human before the replay follows it.
3. **The state gains a word of configuration,** the implemented priority bits. Recommended: VTOR's reset value and
   halting debug are such words. The other way, the answer on the architecture's value, which no helper reaches.
4. **The engine tells an ask from the bus's end by the bus's flag.** Recommended: one record of an ended run. The
   other way, a word of the context that the architecture's write sets, misses a bus's end later in the instruction.
5. **The turn sits in `refused`.** Recommended. The other way, a function of route 0 alone, saves a call per access
   and needs the range to be whole pages of the bus's table.

## Decisions
The human's, 2026-12-23:
- The public API item as [Public API](#public-api) words it, its range the whole System Control Space. Not the three
  blocks' ranges alone, which would leave the rest of the space to a chip. Why: the space is the processor's
  [DDI0553 rB.z §B8.2 p.266].
