# Feature 4: the NVIC

Status: drafted (2026-12-23), before its design read. The human agreed the shape of its public API and that the
chip gives the count ([Decisions](#decisions)). Milestone: [interrupts](README.md). It builds on features 3a
(27e7cd4a6) and 3b (8e4f8a41f, [own-registers.md](own-registers.md)), and on feature 3c's replay with the cases of
features 2a and 2b ([board-cases.md](board-cases.md)), which aren't built yet. The board's facts are the spike's
([report](spikes/board-programs.md)) and the first records'. Code is cited at e4bf79fca, before feature 3b's code
came in: the design read reads the note against 8e4f8a41f.

Oracle tests: the cases of `nvic` and `line` that features 2a and 2b record on the STM32U575, under
`tests/vectors/programs/expected/`, named here by their commits once they exist; the pseudocode's functions, by
name; and the line's rule [DDI0553 rB.z §B12.2 p.294, RGYCN].

## Goal
The core has its interrupts: the exception numbers from 16 on, each with its pending, enable, and active bit and its
priority, for a count that is the core's ([Interrupt lines](concept.md#interrupt-lines),
[The exception state and its views](concept.md#the-exception-state-and-its-views)). A model's line pends its
interrupt by the NVIC's rule, and firmware reaches the bits through NVIC_ISERn, NVIC_ICERn, NVIC_ISPRn, NVIC_ICPRn,
and NVIC_IPRn. Done when:
- an interrupt whose line a model raises is taken at the first instruction boundary where it is pending, enabled,
  and of a higher priority than the execution priority; a handler of lower priority is preempted, and a return
  tail-chains into the next one;
- the five registers answer each access as the board did, at their addresses; a word past the core's count and
  every other register of the NVIC are bus faults ([the parts built](README.md#the-parts-built));
- the board's cases of `nvic` and `line` replay with the board's outcomes;
- a line's change at every boundary of the split runs' list ends as one run does
  ([Oracle tests](README.md#oracle-tests));
- the SVC kernels and the benchmarks stay within 2 %, no stored guest cycle changes, and `./x gate` passes.

Waking a sleeping core by a line is feature 5's: here a line pends for a sleeping core, which stays asleep.

## Public API
Two items. The human agreed their shape (2026-12-23); the words are agreed after the design read
([milestone](README.md#public-api)):

> 1. `CortexMChip` gains two items, each with a default. `const INTERRUPTS: u16 = 0;`: the core's count of
>    interrupts, which the chip gives, as the real chip fixes it; more than 496, the architecture's most, doesn't
>    compile, "the architecture has at most 496 interrupts".
>    `const LINES: Option<fn(&mut Self::State) -> &mut Lines> = None;`: the core's interrupt lines in the chip's
>    state. A chip without interrupts leaves both out. `Lines` is a type of `sim-model-cortex-m`; `Lines::new()`
>    makes it, every line low.
> 2. A chip wires a model's output to a line by the connection `Line<T>`, listed as `Connection::of::<Line<T>>()` in
>    `Chip::CONNECTIONS`, where `T` implements `Interrupt<C>`: `const NUMBER: u16`, the interrupt's number, 0 for
>    exception 16; `const FROM: Option<u32>`, the base of the producer's target; and
>    `const OUTPUT: fn(&C::State) -> &Output<Level>`, the producer's output. A `NUMBER` at or above the chip's
>    `INTERRUPTS` doesn't compile, "the core has no interrupt of this number", nor does a chip whose `LINES` is
>    `None`, "the chip names no interrupt lines".

No literal of `CortexMConfig` or of `Armv8mConfig` and none of the 14 implementations of `CortexMChip` changes: both
items have defaults. Not a constant of the core model's crate, the first draft's way: that crate is generic over
chips, and 126 is one chip family's count.

Crate interfaces, none of which changes another implementor or caller:

```rust
/// `sim::Translate`: input `n` of the core changed since the core last ran; it is high or low now, and `rose` says
/// whether it rose in between. Between runs, the state whole. Nothing by default.
fn input(&mut self, n: u32, high: bool, rose: bool) {}
/// `sim_engine::Core`: `take` drains the record of the core's changed inputs from the chip's state and names each to
/// its second argument, which the core passes to `Translate::input`. The core keeps what it translated.
pub fn hand_over(&mut self, take: impl FnOnce(&mut C::State, &mut dyn FnMut(u32, bool, bool)));
/// `sim_arch_armv8m::Armv8m`: with `count` interrupts, none without this call; `None` above 496, ICTR's most.
/// The core model passes the chip's `INTERRUPTS`.
pub const fn with_interrupts(self, count: u16) -> Option<Self>;
```

## How
### The state
- **`active` and `pending` keep their type and their low half.** Bits 2 to 15 stay the system exceptions' bits
  (`crates/sim-arch-armv8m/src/state.rs:95`, `:97`). The high half of each becomes a count: in `pending`, the
  interrupts that are pending and enabled; in `active`, the active interrupts. So the three one-word tests stay as
  they are, the `SVC`'s common case (`translate/exception.rs:135-141`), the return's (`:438`), and the ask's
  (`exceptions.rs:72`): zero means that nothing can be due, and that nothing is active.
- **A disabled interrupt that pends isn't counted.** It is never due [IBLWR §B12.2 p.294], and firmware leaves one
  pending for long: counted, it would send every `SVC` and every return to the rare path.
- **The interrupts' value** is one struct at the state's end, its fields private, as the stack limits are
  (`state.rs:155-170`): a bit per interrupt for pending, enable, active, and the line's level, 16 words each, the
  architecture's most, 496 [§B12.1 p.293]; the priorities as the 124 words of NVIC_IPRn; and the count, a word of
  configuration beside feature 3b's of the priority bits. In Rust only its setters write a bit, each with its count,
  and the tests' seam gets them; in the generated code only the entry and the return below (the invariant
  `interrupt-counts`). The tests compare the counts with a recount after each scenario.
- **Not a summary word of its own:** each test would read a second word, three host instructions per `SVC`. Not a
  summary bit behind a scan, which the entry would run in generated code. Not a flag that marks a summary stale
  ([FAILED_APPROACHES.md](../../../FAILED_APPROACHES.md), "A lazy freshness flag that misses paths").
- **The word `exception` holds 9 bits of a number** [§B3.9 p.81]: the markers `TAKING` and `TAKING_NO_FRAME` move
  from bits 8 and 9 to bits 16 and 17 (`state.rs:350-351`), and the entry reads the number as a halfword
  (`translate/exception.rs:364`, `:377`; `exceptions.rs:279`).

### The exception model
- **`ExceptionPriority`** of a number from 16 on is its byte of NVIC_IPRn [§E2.1.120 p.1971-1972]
  (`exceptions.rs:206`); **`ExceptionEnabled`** is its enable bit [§E2.1.118 p.1970].
- **`PendingExceptionDetails`** (`exceptions.rs:129`) takes the system exceptions that pend and the interrupts that
  pend and are enabled, and picks by priority, then by number; it walks the interrupts' words only where the count
  in `pending` isn't 0. **`RawExecutionPriority`** (`:220`) does the same with the active ones. Both go by the set
  bits of a word, not by the numbers: today's walks of 30 numbers take 698 of the 1 966 host instructions of a
  switch of the PendSV kernel, twice per switch ([feature 3b's report](own-registers-report.md)), and 511 numbers
  would take seventeen times that.
- **The entry,** `ExceptionTaken` (`translate/exception.rs:358`): a number below 16 clears and sets its bits as
  today; one from 16 on does so in the interrupts' words and moves both counts, out of line. The test of the number
  is the entry's cost for an `SVC`. An interrupt that is taken is pending and enabled, so its count falls by one:
  the decision chooses among those alone, and no instruction runs between it and the entry
  ([asynchronous-exceptions.md](asynchronous-exceptions.md#how)).
- **The return block** (`:423`): the bound 31 of the active test (`:432`) and of `DeActivate` (`:476`) becomes the
  test "from 16 on", which leads to the interrupt's own active test and `DeActivate` with its count, out of line;
  the system exceptions' path loses a compare. An active HardFault stays first [§E2.1.91 p.1953-1954].
- **The return samples the line** [PM0264 r8 §4.2.10.1 p.182]: where the returning interrupt's line is high, the
  return block takes its rare path, and `returned` (`exceptions.rs:328`) pends the interrupt again before it decides
  the tail chain. IPSR still names the returning interrupt there.

### The lines
- **In the chip's state:** `Lines`, the core model's: an `Input<Level>` per interrupt, for the architecture's 496, so
  that its size doesn't follow the chip's count, and the record, a bit per line for "changed" and one for "rose",
  with one word that says whether any changed. `Line<T>` implements `Connect`
  (`crates/sim/src/memory.rs:639`) with no target, so the bus ends a run at a change (`commit_wave`, `:1439`). Its
  input is the line's in `Lines`, and its reaction notes the change in the record (`REACTION`, `:654`). The chip's
  author writes neither. Not two helpers that a chip calls from an input and a reaction of its own: the number
  would stand twice, and a line wired without the reaction would lose its changes in silence.
- **Handed over before a run.** `CortexM::run_until` calls `Core::hand_over` after the wake-ups
  (`crates/sim-model-cortex-m/src/lib.rs:294`), before it tests whether it has reached its instant: `Lines` gives
  each noted line with its level and whether it rose, and empties the record. Where none changed it tests one word;
  a chip without lines has no code there, `LINES` being a constant. A change by host code (`drive`, `:322`) or
  while the core is halted waits for the next run.
- **The rule** [RGYCN, IWTFS §B12.2 p.294], in `Translate::input`: the level goes into the state's copy; a line
  that rose pends its interrupt, active or not, also where it fell again since; a fall alone pends nothing. The
  rule's other two places are the return, above, and NVIC_ICPRn, below. After each of the three, an interrupt whose
  line is high and that isn't active is pending.
- **The ask follows.** The run's start asks `Translate::execution`, where `due` takes the interrupt or decides a
  waiting entry again (`exceptions.rs:70`). A change inside a run ends it at the boundary after the access; the
  engine asks there before the hand-over, and the next run's start asks again
  ([Taking an asynchronous exception](concept.md#taking-an-asynchronous-exception)).

### The registers
Through feature 3b's `read_own` and `write_own` ([How](own-registers.md#how)), each a view of the interrupts'
words; an unprivileged access is the bus fault of that note, and a byte or a halfword acts on its lanes, as the
board does ([spike](spikes/board-programs.md#the-options-and-the-accesses)).

| Register | Read | A write of 1 | Source |
|---|---|---|---|
| NVIC_ISERn, 0xE000_E100 | the enable bits | enables | [§D1.2.186 p.1770] |
| NVIC_ICERn, 0xE000_E180 | the enable bits | disables | [§D1.2.183 p.1767] |
| NVIC_ISPRn, 0xE000_E200 | the pending bits | pends | [§D1.2.187 p.1771] |
| NVIC_ICPRn, 0xE000_E280 | the pending bits | clears the pending bit, but of an interrupt whose line is high and that isn't active | [§D1.2.184 p.1768], [PM0264 r8 §4.2.10.1 p.182], the spike's table of the line |
| NVIC_IPRn, 0xE000_E400 | the priorities | a byte per interrupt, its implemented bits kept | [§D1.2.185 p.1769] |

- **The bits of an interrupt past the count** read 0 and ignore a write [RSGCR §B12.2 p.294]: 126 and 127 on the
  board. **A word past the count's last** isn't built and is a bus fault, as NVIC_IABRn, ICTR, and STIR are, by the
  milestone's rule for a register that isn't built ([the parts built](README.md#the-parts-built)). The board reads
  0 there, so these words have no case.
- **A write that makes an interrupt due asks,** as feature 3b's store of ICSR does: `write_own` answers `Some(true)`
  where an exception is due after it, an enable of a pending interrupt, a pend of an enabled one, or a priority.
- **ICSR** gains its interrupts: ISRPENDING is 1 where any interrupt pends, enabled or not, as the board showed;
  VECTPENDING names an interrupt too; RETTOBASE counts the active interrupts.

### A frame's load and a vector's load at these registers
Feature 3b leaves both to this note ([How](own-registers.md#how)), since NVIC_IPRn can hold a frame. Both are
refused, as that note's frame's store is: one of the two ways that the manual allows [RRJHJ §B8.2 p.267].
- **A vector's load** runs with an exception in the word `exception`, as a frame's store does, so `read_own` refuses
  it by that word: VECTTBL.
- **A frame's load** has no such sign, and the state's pc is stale in the helper. So the return block's slow path,
  which loads a frame word by word through the engine (`frame_loop`, `translate/exception.rs:313`), tests each
  address against the range first and takes UNSTKERR, as the unprivileged forms test theirs
  ([Decisions](own-registers.md#decisions)); its fast path reads a memory in place and can't reach the range. The
  privilege of the mode returned to [§E2.1.394 p.2077] then needs no rule. The board does the same
  ([Decisions](#decisions)).

### The replay
Feature 3c's replay gains the blocks `nvic` and `line` ([The replay](own-registers.md#the-replay-feature-3c)). Its
chip gives 126 interrupts, and gains the line's stand-in
([board-cases.md](board-cases.md#what-features-3b-4-and-5-get)): a target at TIM6's page whose word at 0x4000_100C
reads as written and whose bit 0 is an `Output<Level>`, wired to interrupt 49 by `Line<T>`; every other offset is a
bus fault. The replay runs through `CortexM::run_until`, which hands the lines over, as feature 3c builds it.

## Where a number is needed
| Number | Target | Who measures |
|---|---|---|
| host instructions per `SVC` of the three SVC kernels and their mix, 220, 220, 227.6, and 222.4 today | their windows within 2 %; an estimate: 2 more at the entry, 2 fewer at the return. Over it, the `SVC`'s common case takes an `ExceptionTaken` of its own, without the number's test | the author, as feature 3a's report did |
| the windows of `./x bench main`, the PendSV kernel's among them | within 2 %; a rise over it is a design finding for the lead | the author |
| host instructions per switch of the PendSV kernel, 1 966 with feature 3b, 698 of them in the two walks of the numbers | fewer, by the walks of the set bits; reported with the walks' share | the author |
| the state's bytes | none in advance; 204 with feature 3b, 960 by this design; the author reports the ISA tests' time before and after | the author |
| a hand-over with no change, on a chip with lines | one word's test in each turn of `run_until`'s loop; none on a chip without lines, the bench machine among them | the author, by the benchmarks and one callgrind run of a toy chip |
| host instructions from a line's change to its handler's first instruction | none in advance ([Benchmarks](README.md#benchmarks)); reported | the author, on a toy chip |
| the regions of this feature's code that the replay alone reaches ([Oracle tests](README.md#oracle-tests)) | each region the replay doesn't reach listed in the report with its reason | the author |

## Tests that decide "done"
By the layers of the [test concept](../../architecture/testing.md).
- **The replay:** the cases of `nvic` and `line` pass, the sweep of the five registers, `enable`, `line`, `preempt`,
  `order`, the family's rows with interrupts, and `frame` once the human has seen its outcome.
- **The pseudocode, by its names:** `ExceptionEnabled`, `ExceptionPriority` from 16 on, `PendingExceptionDetails`
  with interrupts (the lowest value, then the lowest number; a disabled one never), `RawExecutionPriority`,
  `ActivateException`, and `DeActivate`, each expected value from the manual's rule [§B3.13 p.93-95].
- **The line's rule, each clause** [RGYCN, IWTFS, IBLWR], on the architecture through `Translate::input`: high while
  inactive; a rise while active; a fall; a pulse; a fall and a rise in one hand-over; NVIC_ICPRn under a high line,
  inactive and active, and under a low one; the return with the line high; a disabled interrupt.
- **The entry and the return** at the numbers 16, 47, 48, and 141, the words' edges: the vector, IPSR, the bits,
  the counts; preemption; the tail chain between two interrupts; a return from an interrupt that isn't active, INVPC
  [§E2.1.420 p.2089]; a return with HardFault active.
- **The registers, where sim differs from the board or the board has one core:** a word past the count; a core of
  1, 32, 33, and 496 interrupts; 3 and 8 priority bits; a store that makes an interrupt due, in a block's middle
  and as its last instruction, and one that doesn't.
- **The lines, on toy chips** of the core model, whose model raises its line at an instant and lowers it at a
  store: the handler at the first boundary at or after the instant; a level held high runs the handler again; a
  pulse between two runs pends once; two lines by priority; a line that an access of the core raises; a disabled
  interrupt taken at its enable; `drive`; a halted core; no allocation across changes.
- **Split runs:** each scenario of the lines cut at every cycle ends as one run, the core's state and the chip's
  compared; among them a change at the boundary after an `SVC`, after `CPSIE`, between a return and its tail chain,
  after an access that faults, and inside an entry that a fault left ([Oracle tests](README.md#oracle-tests)).
- **Compile tests** of the core model, new, with a case that passes: a `NUMBER` at the chip's count, a chip
  without `LINES`, and a count of 497, each with its message.
- **The statements' table:** the author adds its tests' names to the lines of `rules.txt` that wait for feature 4.

## Changes of another author's tests
Each drafted for the human's agreement:
- `crates/sim-arch-armv8m/tests/exceptions/asynchronous.rs:36-37`, feature 3a's: the two constants that mirror the
  state's markers take bits 16 and 17.
- `crates/sim-arch-armv8m/tests/unit/reset.rs:30`: one line each for the interrupts' value and the count's word.
- The replay, feature 3c's: its set of built blocks gains `nvic` and `line`, and its chip the stand-in.
- `tests/vectors/programs/rules.txt`, feature 2b's: the tests' names.
- None of the exceptions features' tests of `active` and `pending`: the words keep their type, and
  `crates/sim-arch-armv8m/tests/exceptions/main.rs:772`, a return from IPSR 40, stays INVPC on a core without
  interrupts.
- Not known yet: a test of feature 3b that takes a register of the NVIC as its address without a built register
  would take another address; listed for the human once that code exists.

## Risks
- **A count that leaves its bits.** A write past the setters would leave it stale; the fields are private, two
  places of the generated code write them, and the tests recount. The entry lowers the count without a test of the
  bits: right while a decision names a pending and enabled interrupt, which a test's seam that writes a decision
  by hand can break.
- **The dead ends kept out** ([FAILED_APPROACHES.md](../../../FAILED_APPROACHES.md)): the bits stay the state's
  ("Splitting the core's exception state into peripherals"); the hand-over walks the noted lines, behind one word,
  and samples none on a clock ("Polled interrupt lines read by a scan", "The NVIC lines as framework-sampled
  inputs"); a disabled interrupt's line is noted as any ("Interest keyed on \"line disabled\" loses pulses"); and
  an interrupt is entered in the run that decides it ("A separate progress call per exception sequence").
- **Feature 3b's interfaces aren't built.** `read_own`, `write_own`, and the ask may differ in its code; this note
  follows that code.
- **Closures over a generic's constants** in `Line<T>`'s items. Assumed to compile, as a test's connection over a
  constant does (`memory.rs:3383`); the author checks it first.
- **The lines' copy after a reset.** `Armv8m::reset` clears it, and the record holds changes alone: a core that
  resets under a high line would miss it. `CortexM` resets at its construction alone (`lib.rs:183`), before any
  hand-over.
- **A frame's access that changes a line** is taken at the run's old end
  ([limits](../../architecture/agenda.md#limits)); a frame lies in RAM.
- **Bit tests of a word in memory by a register's number** are slow host instructions. They run at an interrupt's
  entry and return alone.

## Mechanisms added, each with what it replaces
- The interrupts' value with its setters, and the two counts in the high halves of `pending` and `active`: replace
  the words' unused bits 16 to 31, which stood for the numbers 16 to 31 and which nothing set.
- The number's 9 bits in the word `exception`: replace its 8.
- `Lines`, `Interrupt`, `Line<T>`, `CortexMChip::INTERRUPTS` and `LINES`, `Core::hand_over`, and
  `Translate::input`: none replaced.
- The five registers behind feature 3b's turn: replace the bus fault at their addresses.
- The return block's test of a frame's addresses: none replaced.

## What it deletes
The bound 31 in the return block and in `DeActivate` (`translate/exception.rs:432`, `:476`), and the walks of the
numbers 2 to 31 (`exceptions.rs:130`, `:221`). The sentences that the feature makes false: that the state's bits
stand for a number each up to 31 (`state.rs:93-97`); that the model is without the NVIC (`exceptions.rs:6-7`); that
`ExceptionPriority` knows HardFault and the system handlers alone (`:203-205`); that no interrupt controller exists
(`translate/exception.rs:469-471`); and feature 3b's "ISRPENDING is 0".

## Open, for the human
Nothing.

## Decisions
The human's, 2026-12-23:
- Each chip gives the core's count of interrupts, by an item of `CortexMChip` with the default 0. Not a constant
  of the core model's crate, which the first draft had, as the priority bits are one today. Why: the crate is
  generic over chips, and the chip fixes the count on real hardware.
- The shape of the lines' API: the chip names the lines in its state, and wires each by a connection `Line<T>` over
  a type that gives the interrupt's number and the output that drives it. The words wait for the design read.

The board's, by the concept's rule that sim follows it where the manual allows two ways [RRJHJ §B8.2 p.267]: a
frame's load at these registers is refused. Feature 2b's case `unframe` showed it (2026-12-23): a return from a
process stack in NVIC_IPRn ends with UNSTKERR in CFSR, and nothing loaded. A frame's store is refused too
([own-registers.md](own-registers.md#decisions)).

The lead's, by rules that stand: a word past the count is a bus fault, the milestone's rule for a register that
isn't built; the replay runs through `CortexM` in the core model's tests
([own-registers.md](own-registers.md#the-replay-feature-3c)). The note's own mechanism, for the design read: the
two counts in the high halves of `pending` and `active`, where a summary word of their own would cost three host
instructions per `SVC`.
