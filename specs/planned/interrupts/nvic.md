# Feature 4: the NVIC

Status: built (89bb1f8c1; [report](nvic-report.md)); its design read's fifteen findings folded in
([Changes after the design read](#changes-after-the-design-read)). The human agreed the shape of its public API and
that the chip gives the count, and then its words ([Decisions](#decisions)). Milestone:
[interrupts](README.md). It builds on features 3a (27e7cd4a6) and 3b (8e4f8a41f,
[own-registers.md](own-registers.md)), and on feature 3c's replay with the cases of features 2a (243ffa5b0) and 2b
([board-cases.md](board-cases.md)). The board's facts are the spike's ([report](spikes/board-programs.md)) and the
records'. Code is cited at 3ed050898.

Oracle tests: the cases of `nvic` and `line` that features 2a and 2b record on the STM32U575, under
`tests/vectors/programs/expected/`, 2a's in 243ffa5b0 (`enable`, `frame`, `line`, `order`, `preempt`) and 2b's named
here once they exist; the pseudocode's functions, by name; and the line's rule [DDI0553 rB.z §B12.2 p.294, RGYCN].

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
Two items, agreed by the human word for word (2026-12-24; [milestone](README.md#public-api)); the design read
built both in a scratch crate:

> 1. `CortexMChip` gains two items, each with a default. `const INTERRUPTS: u16 = 0;`: the core's count of
>    interrupts, which the chip gives, as the real chip fixes it. A core of a chip with more than 480, the
>    Cortex-M33's most, doesn't compile: `CortexM::new` fails with "the Cortex-M33 has at most 480 interrupts". A
>    build shows the error; `cargo check` doesn't.
>    `const LINES: Option<fn(&mut Self::State) -> &mut Lines> = None;`: the core's interrupt lines in the chip's
>    state. A chip without lines leaves it out; firmware can still pend its interrupts. `Lines` is a type of
>    `sim-model-cortex-m`, `Clone`, `Debug`, and `PartialEq`; `Lines::new()` makes it, every line low.
> 2. A chip wires a model's output to a line by the connection `Line<T>`, listed as `Connection::of::<Line<T>>()` in
>    `Chip::CONNECTIONS`, at its producer's place in the list's order, where `T` implements `Interrupt<C>`:
>    `const NUMBER: u16`, the interrupt's number, 0 for exception 16; `const FROM: Option<u32>`, the base of the
>    producer's target, `None` for one that only host code sets; and
>    `const OUTPUT: fn(&C::State) -> &Output<Level>`, the producer's output. Each number has one connection: sources
>    that share an interrupt are one output of a model. A `NUMBER` at or above the chip's `INTERRUPTS` doesn't
>    compile, "the core has no interrupt of this number", nor does a line of a chip whose `LINES` is `None`, "the
>    chip names no interrupt lines".

- **What a chip's author writes for one line:** a type with the three constants, the connection in the chip's list,
  the two items of `CortexMChip`, and a field of `Lines` in the chip's state.
- **Where each message shows.** Both assertions of a line stand in `Line<T>`'s `FROM`, which `Connection::of` reads
  in the chip's constant, so `cargo check` shows them too. The count's bound can stand only where the core is made,
  and shows at a build alone, as feature 3b's message does (`crates/sim-engine/src/lib.rs:389-392`).
- **One number, one connection.** Two connections of one number would share an input: each delivery commits one
  value and then the other, and where their levels differ each makes a false rise
  (`crates/sim/src/memory.rs:739-745`). No constant can test it, since a `Connection` erases its input; the words
  say it, and a test of the core model's chips counts the numbers.
- **The bound is the Cortex-M33's, 480** [100230 r1p0-08 §1.3 p.11], since the crate models that processor; the
  architecture's value takes up to 496, ICTR's most. `Lines` holds 480 lines.

No literal of `CortexMConfig` or of `Armv8mConfig` and none of the 14 implementations of `CortexMChip` changes: both
items have defaults. Not a constant of the core model's crate, the first draft's way: that crate is generic over
chips, and 126 is one chip family's count.

Crate interfaces, none of which changes another implementor or caller:

```rust
/// `sim`: how an input of the core moved since the core last ran: it is high now; it is low now and never rose;
/// or it is low now and rose in between. A line that is high now rose with its last change, so there is no fourth.
pub enum Moved { Rose, Fell, Pulsed }
/// `sim::Translate`: input `n` of the core moved since the core last ran. Between runs, the state whole. Nothing
/// by default.
fn input(&mut self, n: u32, moved: Moved) {}
/// `sim_engine::Core`: `take` drains the record of the core's changed inputs from the chip's state and names each to
/// its second argument, which the core passes to `Translate::input`. The core keeps what it translated.
pub fn hand_over(&mut self, take: impl FnOnce(&mut C::State, &mut dyn FnMut(u32, Moved)));
/// `sim_arch_armv8m::Armv8m`: with `count` interrupts, none without this call; `None` above 496, ICTR's most.
/// The core model passes the chip's `INTERRUPTS`.
pub fn with_interrupts(self, count: u16) -> Option<Self>;
```

`with_interrupts` isn't `const`: its `None` would drop the value, which owns a `Vec`
(`crates/sim-arch-armv8m/src/costs.rs:103`). The core model unwraps it behind its constant assertion of the bound,
by an `expect` of a named invariant ([Invariants not enforced by types](#invariants-not-enforced-by-types)).

## How
### The state
- **`active` and `pending` keep their type and their low half.** Bits 2 to 15 stay the system exceptions' bits
  (`crates/sim-arch-armv8m/src/state.rs:95`, `:97`). The high half of each becomes a count: in `pending`, the
  interrupts that are pending and enabled; in `active`, the active interrupts. So the three one-word tests stay as
  they are, the `SVC`'s common case (`translate/exception.rs:135-141`), the return's (`:438`), and the ask's
  (`exceptions.rs:73`): zero means that nothing can be due, and that nothing is active.
- **A disabled interrupt that pends isn't counted.** It is never due [IBLWR §B12.2 p.294], and firmware leaves one
  pending for long: counted, it would send every `SVC` and every return to the rare path.
- **The interrupts' value** is one struct at the state's end, its fields private, as the stack limits are
  (`state.rs:159-175`): a bit per interrupt for pending, enable, active, and the line's level, 16 words each, the
  architecture's most, 496 [§B12.1 p.293]; the priorities as the 124 words of NVIC_IPRn; and the core's count of
  interrupts, a field of the value, configuration as feature 3b's word of the priority bits is. Its `Default` is
  written by hand: an array of 124 words has none. In Rust only its setters write a bit, each with its count; the
  tests' seam gets them and a read of each bit, the active ones for the replay's NVIC_IABRn. In the generated code
  only the entry and the return below write, by names that the state shields as the limits' are (`field!`,
  `state.rs:164-166`). It is the invariant `interrupt-counts`
  ([Invariants not enforced by types](#invariants-not-enforced-by-types)); the tests compare the counts with a
  recount after each scenario.
- **Not a summary word of its own:** each test would read a second word, three host instructions per `SVC`. Not a
  summary bit behind a scan, which the entry would run in generated code. Not a flag that marks a summary stale
  ([FAILED_APPROACHES.md](../../../FAILED_APPROACHES.md), "A lazy freshness flag that misses paths").
- **The word `exception` holds 9 bits of a number** [§B3.9 p.81]: the markers `TAKING` and `TAKING_NO_FRAME` move
  from bits 8 and 9 to bits 16 and 17 (`state.rs:354-355`), and the entry reads the number as a halfword
  (`translate/exception.rs:364`, `:377`; `exceptions.rs:285`). Each reader of the word that takes a byte widens:
  `due`, `take`, and `derived_late_arrival`.

### The exception model
- **`ExceptionPriority`** of a number from 16 on is its byte of NVIC_IPRn [§E2.1.120 p.1971-1972]
  (`exceptions.rs:212`); **`ExceptionEnabled`** is its enable bit [§E2.1.118 p.1970].
- **`PendingExceptionDetails`** (`exceptions.rs:139`, by `highest_pending`, `:129`) takes the system exceptions
  that pend and the interrupts that pend and are enabled, and picks by priority, then by number; it walks the
  interrupts' words only where the count in `pending` isn't 0, and only the words of the core's count, four on the
  board's core. **`RawExecutionPriority`** (`:226`) does the same with the active ones. Both go by the set bits of
  a word, not by the numbers: today's walks of 30 numbers take 698 of the 1 966 host instructions of a switch of
  the PendSV kernel, twice per switch ([feature 3b's report](own-registers-report.md)), and 511 numbers would take
  seventeen times that.
- **Three more places hold the words as bits and change:** `activate_exception` (`exceptions.rs:314-325`) shifts
  by the original exception's number in both words, and goes through the setters; ICSR's RETTOBASE
  (`scs.rs:130`) is "one active exception", the low half's bits and the count together, where two active
  interrupts would read as a power of two; and `DeActivate` on the path of INVPC
  (`translate/exception.rs:444-445`) runs for an interrupt whose active bit is clear, so the count falls only
  where the bit was set.
- **The entry,** `ExceptionTaken` (`translate/exception.rs:358`): a number below 16 clears and sets its bits as
  today; one from 16 on does so in the interrupts' words and moves both counts, out of line. The test of the number
  is the entry's cost for an `SVC`. An interrupt that is taken is pending and enabled, so its count falls by one:
  the decision chooses among those alone, and no instruction runs between it and the entry
  ([asynchronous-exceptions.md](asynchronous-exceptions.md#how)).
- **The return block** (`:423`): the bound 31 of the active test (`:432`) and of `DeActivate` (`:476`) becomes the
  test "from 16 on", which leads to the interrupt's own active test and `DeActivate` with its count, out of line;
  the system exceptions' path loses a compare. An active HardFault stays first [§E2.1.91 p.1953-1954].
- **The return samples the line** [PM0264 r8 §4.2.10.1 p.182]: where the returning interrupt's line is high, the
  return block takes its rare path, and `returned` (`exceptions.rs:334`) pends the interrupt again before it decides
  the tail chain, where the interrupt isn't active after `DeActivate`: with HardFault active, `DeActivate` clears
  HardFault's bit and leaves the interrupt active [§E2.1.91 p.1953], and a level pends only an inactive one
  [RGYCN]. IPSR still names the returning interrupt there. `returned` can run twice in one return, at a frame's
  load that faults; the sample gives the same both times.

### The lines
- **In the chip's state:** `Lines`, the core model's: an `Input<Level>` per interrupt, for the Cortex-M33's 480, so
  that its size doesn't follow the chip's count, about 12 KB, and the record, a bit per line for "changed" and one for
  "rose", with one word that says whether any changed. `Line<T>` implements `Connect` (`crates/sim/src/memory.rs:642`)
  with no target, so the bus ends a run at a change (`commit_wave`, `:1470`). Its input is the line's in `Lines`, and
  its reaction notes the change in the record (`REACTION`, `:657`). The chip's author writes neither. Not two helpers
  that a chip calls from an input and a reaction of its own: the number would stand twice, and a line wired without
  the reaction would lose its changes in silence.
- **Handed over before a run.** `CortexM::run_until` calls `Core::hand_over` after the wake-ups
  (`crates/sim-model-cortex-m/src/lib.rs:294`), before it tests whether it has reached its instant: `Lines` gives each
  noted line with how it moved, and empties the record. Where none changed it tests one word; a chip without lines has
  no code there, `LINES` being a constant. An output that is high from `Bus::new` is in the record. A change by host
  code (`drive`, `:322`) or while the core is halted waits for the next run.
- **The rule** [RGYCN, IWTFS §B12.2 p.294], in `Translate::input`: the level goes into the state's copy; a line
  that rose pends its interrupt, active or not, also where it fell again since; a fall alone pends nothing. The
  rule's other two places are the return, above, and NVIC_ICPRn, below. After each of the three, an interrupt whose
  line is high and that isn't active is pending.
- **The ask follows.** The run's start asks `Translate::execution`, where `due` takes the interrupt or decides a
  waiting entry again (`exceptions.rs:71`). A change inside a run ends it at the boundary after the access; the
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
- **A frame's load** has no such sign, and the state's pc is stale in the helper. So the return block tests the
  stack pointer once, at the head of its slow path, before the stage opens (`load_frame`,
  `translate/exception.rs:313`): where a word of the frame lies in the range, it writes UNSTKERR into `derived` and
  jumps to the rare path, which `pop_stack` hands down. Any word of a frame that faults gives UNSTKERR, and the
  loads have no order that firmware sees, so one test stands for the eight. Not the way of the unprivileged forms:
  their raise writes a cause, which the exception block would take with a new frame. The fast path reads a memory in
  place and can't reach the range. The privilege of the mode returned to [§E2.1.394 p.2077] then needs no rule.
  The board does the same ([Decisions](#decisions)).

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
| host instructions per switch of the PendSV kernel, 1 966 with feature 3b, 698 of them in the two walks of the numbers | under 1 500, by the walks of the set bits; a miss is a design finding for the lead; reported with the walks' share | the author |
| the state's bytes | none in advance; 204 with feature 3b, 960 by this design; the author reports the ISA tests' time before and after | the author |
| the first-level data cache's misses of CoreMark, the SVC kernels' mix, and the PendSV kernel, under callgrind's cache simulation | no rise for a window that takes no interrupt: the new bytes stand at the state's end, no existing offset moves, and nothing touches them without an interrupt; a rise is a design finding for the lead (the human's question, 2026-12-24) | the author |
| a hand-over with no change, on a chip with lines | one word's test in each turn of `run_until`'s loop; none on a chip without lines, the bench machine among them | the author, by the benchmarks and one callgrind run of a toy chip |
| host instructions from a line's change to its handler's first instruction | none in advance ([Benchmarks](README.md#benchmarks)); reported | the author, on a toy chip |
| the regions of this feature's code that the replay alone reaches ([Oracle tests](README.md#oracle-tests)) | each region the replay doesn't reach listed in the report with its reason | the author |

## Tests that decide "done"
By the layers of the [test concept](../../architecture/testing.md).
- **The replay:** the cases of `nvic` and `line` pass, the sweep of the five registers, `enable`, `line`, `preempt`,
  `order`, the families' rows with interrupts, every interrupt end to end, `frame`, and `unframe`.
- **The pseudocode, by its names:** `ExceptionEnabled`, `ExceptionPriority` from 16 on, `PendingExceptionDetails`
  with interrupts (the lowest value, then the lowest number; a disabled one never), `RawExecutionPriority`,
  `ActivateException`, and `DeActivate`, each expected value from the manual's rule [§B3.13 p.93-95].
- **The line's rule, each clause** [RGYCN, IWTFS, IBLWR], on the architecture through `Translate::input`: high while
  inactive; the entry, which clears the pending bit under a high line; a rise while active; a fall; a pulse; a
  pulse while active, its line low at the return; a fall and a rise in one hand-over; NVIC_ICPRn under a high line,
  inactive and active, and under a low one; the return with the line high, and with HardFault active too, which
  pends nothing; a disabled interrupt; an output that is high before the first run.
- **A frame's load and a vector's load at these registers:** a vector table at NVIC_IPRn through the state's seam,
  VECTTBL; a frame whole in NVIC_IPRn, and one that straddles each end of the space, UNSTKERR; each with the fast
  path off too.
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
- **The hand-over allocates nothing,** across changes and without one: it runs in every turn of `run_until`'s loop,
  so the feature names it among the hot paths of the coding guidelines ("Runtime hygiene").
- **Compile tests** of the core model, new, with a case that passes: a `NUMBER` at the chip's count, a line of a
  chip without `LINES`, and a count of 481, each with its message; and a test that no two lines of a chip of the
  tests share a number.
- **The statements' table:** the author adds its tests' names to the lines of `rules.txt` that wait for feature 4.

## Changes of another author's tests
Each drafted for the human's agreement:
- `crates/sim-arch-armv8m/tests/exceptions/asynchronous.rs:36-37`, feature 3a's: the two constants that mirror the
  state's markers take bits 16 and 17.
- `crates/sim-arch-armv8m/tests/unit/reset.rs:30`: one line for the interrupts' value, which holds the count.
- Three helpers that take the state by value take it by reference, with their callers, since the state's 960 bytes
  are over the 256 of clippy's lint for a type passed by value: `Clocked::new`
  (`crates/sim-engine/tests/cuts/cases.rs:465`), `new` (`crates/sim-vectors/src/rules/reads.rs:585`), and `started`
  (`crates/sim-arch-armv8m/src/translate/runs/system.rs:305`). No value, assertion, or case changes; the human
  agreed (2026-12-24).
- The replay, feature 3c's: its set of built blocks gains `nvic` and `line`, and its chip the stand-in.
- `tests/vectors/programs/rules.txt`, feature 2b's: the tests' names; and in its
  `crates/sim-vectors/src/programs/coverage_tests.rs`, feature 4 among the built features and `interrupts` among
  the files whose tests a line may name, which the human agreed (2026-12-24).
- None of the exceptions features' tests of `active` and `pending`: the words keep their type, and
  `crates/sim-arch-armv8m/tests/exceptions/main.rs:775`, a return from IPSR 40, stays INVPC on a core without
  interrupts.
- None of feature 3b's: its test of an address without a built register takes 0xE000_E100 and 0xE000_E400 on a
  core without interrupts (`tests/exceptions/registers.rs:534`), where they stay bus faults.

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
- **Closures over a generic's constants** in `Line<T>`'s items compile and run: the design read built the two
  items in a scratch crate, with a line that is high at `Bus::new` in the record.
- **Two lines of one number** make false rises in silence, and no constant can refuse them: the words of the public
  API say it, and the core model's own chips are tested for it.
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
(`translate/exception.rs:469-471`); feature 3b's "ISRPENDING is 0" and its list of the built registers
(`scs.rs:3-4`, `:126`); the markers' "bits 7:0" (`state.rs:351`, `translate/exception.rs:352`); the count "in the
core's configuration" ([milestone](README.md#features), [concept](concept.md#the-exception-state-and-its-views));
and the lines' store with its last four change instants, the old implementation's design
(`specs/hardware/cortex-m33/ref/exception-model.md:281-283`, `:322-324`).

## Invariants not enforced by types
- **`interrupt-counts`:** the high half of `pending` is the count of the interrupts that are pending and enabled,
  and the high half of `active` the count of the active ones. No type carries it: the generated code tests each
  word whole, and writes the bits and the counts itself at an entry and a return. Its exit is a summary word of its
  own, three host instructions per `SVC`. The tests recount after each scenario.
- **`interrupts-bound`:** the core model's `expect` on `Armv8m::with_interrupts` can't fail: its constant assertion
  holds the chip's `INTERRUPTS` at 480 at most, below the architecture's 496. No type carries it, since
  `with_interrupts` can't be a constant function. Its test is the compile test of a count of 481.

## Changes after the design read
The design read's fifteen findings (2026-12-23), none large, folded in. `with_interrupts` isn't a constant function.
The return pends a high line's interrupt only where it isn't active after `DeActivate`. A frame's load is refused
by one test of the stack pointer before the stage opens. `Translate::input` takes how a line moved, a type of
three, in place of two flags. Three more places that hold the words as bits are named. The interrupts' value holds
the count, and its seam reads the active bits. The walks cover the words of the core's count, and the PendSV
switch has a number. Tests are added for a vector's and a frame's load, three clauses of the line, and the
hand-over as a hot path. The public API's words say where each message shows, that each number has one connection,
and take the Cortex-M33's 480 as the bound. The read built the two items in a scratch crate; it found the
hand-over's order right, no change lost or handed over twice, and every other reader of the two words right with a
count in its high half.

## Open, for the human
Nothing.

## Decisions
The human's, 2026-12-23:
- Each chip gives the core's count of interrupts, by an item of `CortexMChip` with the default 0. Not a constant
  of the core model's crate, which the first draft had, as the priority bits are one today. Why: the crate is
  generic over chips, and the chip fixes the count on real hardware.
- The shape of the lines' API: the chip names the lines in its state, and wires each by a connection `Line<T>` over
  a type that gives the interrupt's number and the output that drives it.

The human's, 2026-12-24, after the design read:
- The two items as [Public API](#public-api) words them. The bound of the count is the Cortex-M33's 480, not the
  architecture's 496, since the crate models that processor. Each number has one connection: sources that share an
  interrupt are one output of a model.

The board's, by the concept's rule that sim follows it where the manual allows two ways [RRJHJ §B8.2 p.267]: a
frame's load at these registers is refused. Feature 2b's case `unframe` showed it (2026-12-23): a return from a
process stack in NVIC_IPRn ends with UNSTKERR in CFSR, and nothing loaded. A frame's store is refused too
([own-registers.md](own-registers.md#decisions)).

The lead's, by rules that stand: a word past the count is a bus fault, the milestone's rule for a register that
isn't built; the replay runs through `CortexM` in the core model's tests
([own-registers.md](own-registers.md#the-replay-feature-3c)). The note's own mechanism, for the design read: the
two counts in the high halves of `pending` and `active`, where a summary word of their own would cost three host
instructions per `SVC`.
