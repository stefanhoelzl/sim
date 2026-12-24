# Feature 5: SysTick and waking

Status: built (a1cee68ca; [report](systick-report.md)); design read done (2026-12-24), its nineteen findings folded in
([Changes after the design read](#changes-after-the-design-read)). The human agreed its choices
([Decisions](#decisions)). Milestone: [interrupts](README.md). It builds on
features 3a (27e7cd4a6), 3b (8e4f8a41f), 3c (4ce821fa8), and 4 (89bb1f8c1), on the board's 721 cases (243ffa5b0,
b954b9f79), on feature 0's kernels (2d091218d), and on feature 6's count of instructions (eb54facb5). Code is cited at
b572903f5.

Oracle tests: the cases of `systick` and `sleep` that features 2a and 2b recorded on the STM32U575, under
`tests/vectors/programs/expected/`; the lines of `irqbench`'s three SysTick kernels in
`bench/firmware/irqbench/expected.txt` (feature 0); and the manual's rules of SysTick and of waking
[DDI0553 rB.z §B11.1 p.290-291, §B2.1 p.63-64].

## Goal
SysTick counts the processor clock inside the core, and a sleeping core wakes ([SysTick](concept.md#systick),
[Waking](concept.md#waking)). Done when:
- SYST_CSR, SYST_RVR, and SYST_CVR answer each access as the board did; a read sees the count at the start of its
  instruction; the wrap sets COUNTFLAG and, where TICKINT is set, pends exception 15, which is taken at the first
  instruction boundary at or after the wrap's cycle, wherever the runs split;
- a core asleep after `WFI` or `WFE` wakes by the architecture's rule, at the cycle of SysTick's wrap and at the
  edge of its clock after a line's change;
- the board's cases of `systick` and `sleep` replay with the board's outcomes, so that all 721 run;
- `irqbench`'s three SysTick kernels run in `./x bench` and in the benchmark tests with their lines; sim is compared
  with QEMU `-icount` and Renode on them; and the profiling run's report is with the human;
- the milestone's mutation run is done, its survivors sorted;
- the benchmarks stay within 2 % against `main`, no stored guest cycle of an existing benchmark changes, and
  `./x gate` passes.

## Public API
No item changes: the human dropped the milestone's item, a field of `Progress` ([Decisions](#decisions)). The
rustdoc of `CortexM::run_until` changes, for the human's agreement
(`crates/sim-model-cortex-m/src/lib.rs:226-227`, `:240-242`):
- In place of "A sleeping core spends the time and stays asleep.": "A sleeping core spends the time until it wakes:
  at the cycle of SysTick's wrap, or at the first edge of its clock at or after the change of a line, where the
  exception that either pends wakes it. With nothing that wakes it, it sleeps to `t`."
- In place of "A stopped core takes them after its resume, and a sleeping one stays asleep.": "A stopped core takes
  them after its resume, and a sleeping one wakes where the interrupt they pend wakes it."

Crate interfaces, each without a default body, since `Armv8m` is the one implementor and a default is a region
that no test reaches (feature 4 dropped `Translate::input`'s default for the same reason):

```rust
/// `sim::Translate`: the run that just ended used `cycles` of the core's clock.
fn spent(&mut self, cycles: CycleCount);
/// `sim::Translate`: the run's cycle of the core's own next event, counted from the run's start; `None` where it
/// has none. No instruction of the run starts at or after it.
fn event(&self) -> Option<CycleCount>;
/// `sim::Translate::read_own` and `write_own` gain `at`, the run's cycle at which the access's instruction starts.
fn read_own(state: &mut Self::State, transfer: Transfer, at: CycleCount) -> Option<u32>;
fn write_own(state: &mut Self::State, transfer: Transfer, value: u32, at: CycleCount) -> Option<bool>;
```

`read_own` takes the state mutably: a load of SYST_CSR that returns COUNTFLAG set clears it. `write_own` keeps
feature 3b's answer (`crates/sim/src/exec/block.rs:262-271`): `Some(true)` asks for the engine at the boundary
after the instruction.

## How
### The count
- **Fields of the state, at its end, behind the interrupts' value** ([nvic.md](nvic.md#the-state)), 32 bits each:
  ENABLE, TICKINT, and COUNTFLAG; the reload; the count; and `since`, the run's cycle at which the count had that
  value. `since` is 0 at a run's start and while ENABLE is 0. No field counts the core's cycles: `CortexM::cycles`
  is that count (`crates/sim-model-cortex-m/src/lib.rs:152`), and a core counts cycles and doesn't know the time
  ([exceptions](../exceptions/README.md#decisions)). Nothing is written per cycle or per instruction.
- **`spent`.** The engine calls it with a run's cycles where it makes the run's `Progress`
  (`crates/sim-engine/src/lib.rs:1211-1214`). While ENABLE is 0 it writes nothing, so a whole-state compare of a
  chip that doesn't use SysTick stays (`crates/sim-arch-armv8m/src/translate/runs/system.rs:328-332`, `:611-617`).
  Else it brings the count to the run's end, sets `since` to 0, and, where the wrap's cycle is at or before the
  run's end, sets COUNTFLAG and pends exception 15 where TICKINT is set.
- **The rules** [§B11.1 p.290-291, IVHDT, IVDJQ; §D1.2.241 p.1855]: the count falls by one each cycle while ENABLE
  is set; the cycle that takes it from 1 to 0 is the wrap; a count of 0 holds, from the next cycle, the reload in
  force then. So from a count `c` above 0 the wrap is `c` cycles on, and from a count of 0 it is the reload plus one
  cycles on: after a wrap, after a write of SYST_CVR, and at the first enable alike. A write of SYST_CVR clears the
  count and COUNTFLAG and pends nothing [RTTFT]. A load of SYST_CSR clears COUNTFLAG. A reload of 0 lets the count
  end its period and then stand [RTLGK]: from a count of 0 with a reload of 0, and while ENABLE is 0, there is no
  wrap. CLKSOURCE reads 1 and ignores a write ([the parts built](README.md#the-parts-built)). SYST_CALIB isn't
  built, a bus fault.
- **A read** is the count less the cycles from `since` to `at`, and COUNTFLAG is the stored bit. A read computes no
  wrap: an instruction starts only while the budget holds (`crates/sim-engine/src/lib.rs:779`), and the budget ends
  at the wrap, so no access of a run has an `at` at or after the wrap's cycle. An instruction that starts at the
  wrap's cycle or later is in the next run, after `spent`. Only `spent` wraps.
- **`at` is the instruction's start,** the context's `end` less the code's budget less the access's word
  (`crates/sim-engine/src/native.rs:511-529`), the sum that gives a target its instant, so a run that is cut
  anywhere reads the same ([FAILED_APPROACHES.md](../../../FAILED_APPROACHES.md), "A retired-instruction position
  too coarse for split runs"). The turn to the core's own registers (`refused`, `native.rs:1264-1284`) has the
  budget and the word and ignores both today. A store passes them. A load passes the sum that `read` stored in
  `Context::before` (`native.rs:142-144`), since a load keeps neither through its route; both routes to `refused`
  give the same sum, `read_general` as `before` and 0, `read_answered` as word and budget.
- **The spike, first:** `refused` alone reads its two arguments and passes `at`, with no SysTick behind it, on
  `./x bench main`. Target: no window moves; `membench-registers-writes` has 0.5 % left to the 2 %. A window that
  moves is a design finding for the lead before any other code.
- **Each write first brings the count to its own cycle** and sets `since` to `at` while ENABLE is set after it. So
  a new reload other than 0 counts from the next wrap, and a count that stops and goes on keeps its value: the two
  points that the board couldn't record, each a `test` line of `rules.txt` at IVHDT.
- **What the board showed beyond the manual,** which sim follows
  ([spike](spikes/board-programs.md#the-options-and-the-accesses)): a byte or halfword store of SYST_CVR, at any
  lane, clears the whole count; a byte or halfword load of SYST_CSR, at any lane, clears COUNTFLAG; other narrow
  accesses act on their lanes; SYST_RVR holds 24 bits.

### The wrap, the core's own next event
- **The engine bounds its own spend by `event`** (the first open point). `Spend` (`lib.rs:1159-1196`) keeps the
  caller's budget and bounds it by `Translate::event`: at the run's start, before `settled`, and in `ended`
  (`lib.rs:911-931`) after an `Ended` and a `Fault` exit, before `settled`. The code's budget follows at its next
  entry (`execute`, `lib.rs:831-846`). So no instruction starts at or after the wrap's cycle, for every caller of
  `Translator::run`: `CortexM::run_until`, feature 3a's harness, and the engine's tests. `CortexM::run_until`
  doesn't change: a run that ends at a wrap returns early, as one that an access ended, and the loop runs on.
- **At the wrap** the run ends at the first instruction boundary at or after its cycle. `spent` sets COUNTFLAG and
  pends exception 15. The next run's start asks `Translate::execution`, where `due` takes the exception
  ([asynchronous-exceptions.md](asynchronous-exceptions.md#how)). The count at a run's end past the wrap follows
  by a division by the period, not a loop: several wraps inside one run's last instruction leave one pending bit.
- **A store that moves the wrap answers `Some(true)`:** a store of SYST_CSR, SYST_RVR, or SYST_CVR that changes
  ENABLE, the count, or the reload of a count at 0. The exit is `Ended` without the bus's flag, where the engine
  bounds again, so a wrap that is now earlier ends the run and one that is now later frees it. Where a later
  transfer of the same instruction faults, the exit is `Fault`, which bounds too. A store of TICKINT alone pends
  nothing [§D1.2.241 p.1855] and answers `Some(false)`. No new answer and no new flag of the bus.
- **Not a test in generated code, and not the agenda:** a wrap's test per block would cost every benchmark, and the
  agenda holds instants of the chip, where SysTick has cycles of the core
  ([concept](concept.md#decisions), "SysTick lives inside the core").
- **A halted core** runs nothing, so `spent` isn't called and the count stands [RQSKV §B11.1].

### Waking
- **The kind of sleep** is one word of the state: `WFI` or `WFE`; `ExecutionState::Sleeping` stays one value
  (`crates/sim-arch-armv8m/src/state.rs:270-274`).
- **The rule,** where the engine asks (`Translate::execution`, `translate/mod.rs:777`): a core asleep by `WFI` is
  `Running` once a pending exception would preempt with PRIMASK taken as 0 [RHRMJ §B2.1 p.64]; one asleep by `WFE`
  once `pending_exception_details` names an exception that is due with every mask as it is [RNNDK], since nothing
  sets the event register of a sleeping core but the entry that follows [RBPBR p.63]. `execution` tests no event
  register. `due` then takes what is due. A `WFE` with the event register set clears it and goes on [RHDXV]. After
  a reset a `WFE` sleeps [RCXMT]. SEVONPEND and the event input aren't built.
- **`WFI` under PRIMASK wakes and takes nothing:** the core goes on behind the `WFI`, and the exception stays
  pending until `CPSIE`, as the board's `wfi/masked` shows.
- **Where a sleeping core's run ends.** The engine spends a sleeping core's budget (`settled`,
  `crates/sim-engine/src/lib.rs:941-953`), which the wrap bounds, so the core wakes at the wrap's cycle; or, by a
  line, at the first edge of its clock at or after the change, which feature 4 hands over before the run
  ([nvic.md](nvic.md#the-lines)). A sleeping core without an event and with an empty agenda spends the budget to
  `run_until`'s instant.

### The replay and the kernels
- **The replay** runs the blocks `systick` and `sleep` ([The replay](own-registers.md#the-replay-feature-3c)): 57
  cases wait for `systick`, 53 for `sleep`, 24 for `nvic,sleep`, and 2 for `systick,sleep`. Its `system`
  (`crates/sim-model-cortex-m/tests/programs/machine.rs:258-274`) reads SYST_CSR and SYST_RVR where it gives start
  values now.
- **The end `sleep`** is the oracle's own definition (`crates/sim-vectors-format/src/programs.rs:258`): `run`
  (`machine.rs:155-170`) runs to the oracle's limit, 300 ms, and the case ends asleep where the core has no stop
  there and its state is `Sleeping`. A core awake at the limit stays an error. The test rebuilds no wake rule.
- **No case waits, so the waiting goes:** `BUILT`, `missing`, and `Replay::waiting`
  (`crates/sim-model-cortex-m/tests/programs/main.rs:33-34`, `:52-53`, `:62-75`, `:88-105`) have no user once all
  five blocks of the format are built.
- **The kernels:** `common.BENCHMARKS` takes `build.IRQBENCH_SYSTICK` (`tools/bench/common.py:17`);
  `reference.simulators_of` leaves plain QEMU and Unicorn out of them (`tools/bench/reference.py:55-61`);
  `STORED` takes three rows (`crates/sim-model-bench/tests/benchmarks/cycles.rs:20`); `./x bench --write` writes
  their numbers.
- **The reloads** of `IRQBENCH_TICKS` (`tools/bench/build.py:113`) were estimates. The `instructions` example
  counts a run per instruction, and an entry and a return are runs without one
  (`crates/sim-model-bench/examples/instructions.rs:9-13`). So the poll and the preempt kernel are counted with two
  taken off per tick, the ticks being the kernel's own count, and their reloads follow, so that a tick holds the
  same work on every simulator ([irqbench-interrupts.md](irqbench-interrupts.md#decisions)). The wfi kernel isn't
  counted: its tick is sleeping time, which a count of instructions doesn't set, and its reload stays its period.
  The example and `bench/sigbench-rates.toml` don't change. The competitors' ELFs change with the reloads, and their
  lines stay.
- **The count of SysTick's exceptions** of the poll and the wfi kernel, which their self-check can't tell
  ([Measured](README.md#measured), feature 0), is held by the board's `wraps` and `ticks` cases.

## Where a number is needed
| Number | Target | Who measures |
|---|---|---|
| the spike: `refused` reads the budget and the word, on `./x bench main` | no window moves | the author, before any other code |
| the windows of `./x bench main` | within 2 %; `membench-registers-writes` stands at +1.48 %, so a rise there is a design finding for the lead | the author |
| `event` at a run's start and at each `Ended` and `Fault` exit, and `spent` at its end, on a chip that never enables SysTick | no host instruction in generated code; the calls' cost reported from one callgrind run of `sigbench`, whose runs are short | the author |
| host instructions per `SVC` on the three SVC kernels | reported beside 220, 220, and 227.6 | the author |
| the state's bytes | 960 with feature 4, 992 with this one, seven words more; no existing offset moves | the author |
| host instructions per tick of the three kernels, with the entry, the return, the handler's accesses, and the run's end and start | none in advance ([Benchmarks](README.md#benchmarks)); reported | the author |
| instructions per tick of the poll and the preempt kernel on sim, two taken off per tick, against QEMU `-icount` and Renode | within 1 % | the author, with [spikes/instructions/](spikes/instructions/README.md) |
| the profiling run on the preempt kernel, by the `profile-performance` skill: how often a return enters a block's stepping version at its pc in place of a block compiled from it, from the engine's counts, and each one's cost | none; the report says whether the indirect table should name the versions' boundaries ([Benchmarks](README.md#benchmarks), the human, 2026-12-08), in `systick-report.md`, "The profiling run" | the author; the lead brings it to the human |
| wall time against QEMU `-icount` and Renode | sim faster than each | the human, `./x bench-reference` at the milestone's end |
| the regions of this feature's code that the replay alone reaches | each one that it doesn't listed with its reason | the author |
| `./x mutants --base 53b89502d`, the milestone's mutation run, which the last feature runs ([process](../../process/README.md), "A feature", step 4) | each survivor sorted before the last diff read, and the run again after the fixes | the author |

## Tests that decide "done"
By the layers of the [test concept](../../architecture/testing.md).
- **The replay:** every case runs, the cases of `systick` and `sleep` among them.
- **The count, against the time model,** each expected value worked by hand from the cost table
  (`crates/sim-model-cortex-m/src/costs.rs`): SYST_CVR at reads one instruction apart, of each cost class; in the
  instruction that starts one cycle before the wrap and in the one at it; COUNTFLAG at those two; a load in each
  position of an `LDM` and an `LDRD`; a reload of 1 and of 2; a new reload while the count runs; a count stopped
  and resumed; a write of SYST_CVR while it runs; a run that ends exactly at the wrap's cycle, with SYST_CVR 0
  there and the next wrap the reload plus one cycles on.
- **The wrap's boundary,** on feature 3a's harness, which the engine's bound makes right, and through
  `CortexM::run_until`: the exception is entered at the first boundary at or after the wrap's cycle, with the wrap
  inside a long instruction, at a block's end, behind an `SVC`, behind `CPSIE`, between a return and its tail
  chain, behind an access that faults, and inside an entry that a fault left; each scenario cut at every cycle ends
  as one run, the whole state compared ([Oracle tests](README.md#oracle-tests)).
- **A store that moves the wrap:** for each of the three registers, the run's next budget is the new wrap's, an
  earlier wrap and a later one; a store that moves nothing asks nothing. An `STMIA` over SYST_CSR, SYST_RVR,
  SYST_CVR, and SYST_CALIB, whose last store faults: the tick is taken at the same boundary whole and cut, on a
  chip with models and on one without.
- **A halted core** [RQSKV]: a halt, a later `run_until`, a resume, and SYST_CVR as before the halt.
- **Waking, by the rule's clauses:** each mask and two masks at once, in Thread mode and in a handler, for `WFI`
  and `WFE`, beside the board's 72 cases of `wake`; the event register through an entry, a return, `SEV`, and a
  reset; a line that rises while the core sleeps, on a toy chip, with the core awake at the first edge at or after
  the change, which the board couldn't record; a sleeping core with nothing to wake it.
- **The kernels** in the benchmark tests' pattern, with the fast path on and off and in slices, and in the tool
  tests.
- **The statements' table:** the author adds its tests' names to the `test 5` lines of `rules.txt` (RCXMT, RHRMJ,
  IVHDT, RQSKV).

## Changes of another author's tests
Each drafted for the human's agreement:
- `crates/sim-arch-armv8m/tests/unit/reset.rs:30`: lines for SysTick's fields and the kind of sleep.
- `crates/sim-model-cortex-m/tests/unit/lines.rs:565`, `a_line_pends_for_a_sleeping_core_which_sleeps_on`: the core
  now wakes, so the test becomes that it wakes and takes the interrupt.
- `crates/sim-arch-armv8m/tests/exceptions/asynchronous.rs:489`, `a_sleeping_core_leaves_an_exception_due_pending`:
  the same; it becomes that a sleeping core wakes and takes the exception that is due.
- `crates/sim-arch-armv8m/tests/exceptions/registers.rs:534`, `an_address_without_a_built_register_is_a_bus_fault`:
  its address 0xE000_E010, SYST_CSR, becomes 0xE000_E01C, SYST_CALIB.
- The replay, feature 3c's: `machine.rs:280`, the one caller of `read_own` in a test, passes `at`, 0, and a copy of
  the state, which it has; `machine.rs:258-274` reads the two SysTick registers; `BUILT`, `missing`, and
  `Replay::waiting` go, with `checks.rs:85`, `a_case_that_waits_is_counted_and_not_run`, and `built`
  (`checks.rs:155`); `checks.rs:130`, `every_case_runs_or_waits`, becomes that every case runs.
- `crates/sim-vectors/src/programs/coverage_tests.rs:25`, feature 2b's: `BUILT` gains `"5"`, and at `:385` the files
  whose tests a line of `rules.txt` may name gain `systick` and `waking` (the human, 2026-12-24).
- `tests/vectors/programs/rules.txt`, feature 2b's: the tests' names.
- `tools/bench/test_membench.py:106-108`: the order of `BENCHMARKS` gains the SysTick list; `:251-273`, `:324`,
  and `tools/bench/test_expected.py:18`: the list is among the benchmarks; feature 0's test that the list holds no
  benchmark (`:268`) goes.

Unchanged: the whole-state tests (`runs/system.rs:328-332`, `:611-617`), since `spent` writes nothing while ENABLE
is 0; the tests that compare `ExecutionState::Sleeping` (`crates/sim-arch-armv8m/tests/unit/power.rs:19-40`,
`crates/sim-engine/tests/unit/runs.rs:83`); and every literal of `Progress`.

## Risks
- **`refused` with live arguments** may cost the slow accesses: the spike says so before any other code.
- **A `State` exit bounds nothing.** Assumed: no instruction both stores to one of the core's own registers and
  leaves by `State`, and an exception's frame never reaches the answer of one (feature 3b). The author checks each
  exit that follows a store; one that does also bounds.
- **A run that ends at each wrap** costs the `wfi` kernel one run per tick and the preempt kernel one per 1 143
  instructions; the profiling run says what a run's end and start cost.
- **`event` and `spent` on every run** of every chip, and `event` at each `Ended` and `Fault` exit: the engine is
  generic over the architecture, so each is inlined, a load and a test where SysTick is off.
- **The cost table's entry and return** are the Cortex-M4's ([Deferred](README.md#deferred)), so a count read in a
  handler isn't the M33's; no case of the board reads one.

## Invariants not enforced by types
- **`wrap-bounds-runs`:** no instruction of a run starts at or after the cycle of `Translate::event`. No type
  carries it: the engine bounds its spend at the run's start and after each exit that can move the event. Its exit
  is a test of the wrap in generated code. Its tests are the split runs and the `STMIA` that faults.

## Mechanisms added, each with what it replaces
- SysTick's fields and the count relative to the run; `Translate::spent` and `event`; the bound of `Spend`; `at`
  in `read_own` and `write_own`: none replaced.
- The kind of sleep and the waking rule in `Translate::execution`: replace the answer `Sleeping` for every
  sleeping core.

## What it deletes
- The replay's waiting: `BUILT`, `missing`, `Replay::waiting`, and their tests.
- The sentences that a sleeping core stays asleep: `run_until`'s rustdoc
  (`crates/sim-model-cortex-m/src/lib.rs:226-227`, `:240-242`); `settled`'s text
  (`crates/sim-engine/src/lib.rs:939-940`); `translate/mod.rs:774-776`; `specs/architecture/agenda.md:80-81`.
- The texts that name what a store asks and which registers are built, which gain SysTick's: `scs.rs:1-19`;
  `agenda.md:135-138`; `crates/sim/src/exec/block.rs:203-205`, `:362-365`, `:693-694`; the safety texts of
  `read_own` and `write_own` (`translate/mod.rs:762-764`, `:868-874`).
- The mutation skips that say the callee ignores the word and the budget (`native.rs:785-786`, `:965`, `:987-988`,
  `:1248-1249`), which are false once `refused` reads them.
- That an entry, a return, and sleeping time make a window wrong without a way out (`instructions.rs:9-13` gains
  the correction's sentence); that no kernel of the SysTick list is a benchmark (`tools/bench/test_membench.py:268`,
  `tools/bench/common.py:128-130`, `build.py:101-104`, `reference.py:56-58`).

## Changes after the design read
The read's notes are the lead's; each finding with what the note now says.
1. `Wrote::End` had no carrier, and a later fault in the instruction let a run cross a moved wrap: the engine
   bounds its own spend, way (b), the first open point; `Wrote` is gone.
2. The core's cycles and a 64-bit anchor in the state: gone; the count is relative to the run.
3. `CortexM` couldn't reach `event`: it doesn't call it under way (b).
4. Default bodies: none.
5. A read computed the wrap: only `spent` wraps; "the instruction's start".
6. The anchor after a wrap, off by one: the rule from a count of 0.
7. A load's cycle: from `Context::before`; the spike first.
8. The `instructions` example on these kernels: two taken off per tick; the wfi kernel isn't counted. Of the
   finding's two fixes the second, since a run's `Progress` doesn't tell a run without an instruction.
9. Other authors' tests: listed, each with its change.
10. The replay's waiting: deleted.
11. The replay's end `sleep`: asleep at the oracle's limit.
12. The profiling run: a row with its method and its report's place.
13. The mutation run: a row and a line of the goal.
14. The wrap's scenarios: on both harnesses; the tests of RQSKV and of the `STMIA` named.
15. TICKINT alone: `Some(false)`.
16. `WFE`'s waking: `pending_exception_details` alone.
17. The deletes: listed.
18. Stale lines: at b572903f5.
19. The bullet on `Progress`: removed.

## Open, for the human
Nothing. Two mechanisms are the note's own, which the design read supports: `read_own` takes the state mutably, for
COUNTFLAG's clear at a load, and a run ends at each wrap, where a test of the wrap's cycle at each block's head
would cost every block.

## Decisions
The concept's ([concept.md](concept.md#decisions)): SysTick lives inside the core, counts the core's cycles, and
its wrap is the core's own next event.

The human's, 2026-12-24:
- No field of `Progress`: the feature has no public API. Not the milestone's item, a field that each of the three
  literals and the two doc examples would then name. Why: the value is needed inside the simulator alone.
- The engine bounds its own spend by the architecture's next event (`Translate::event`), at a run's start and after
  an exit that ended or faulted. Not the bound in `CortexM::run_until` with an end flag of the bus, the concept's
  first way: a store that moves the wrap would need an answer of its own, a flag, and the fault path of every chip,
  and another caller of the engine would cross a wrap. Why: one mechanism holds the rule for every way a run ends.
- The words of `CortexM::run_until`'s documentation on a sleeping core, as [Public API](#public-api) has them.
- The changes of other authors' tests, as [Changes of another author's tests](#changes-of-another-authors-tests)
  lists them: two tests where a sleeping core stayed asleep, the address of the test of a register that isn't
  built, the replay without its waiting, and the mechanical ones.
- After the diff read: the words of `Progress::cycles` and `CoreState::Running` in `crates/sim/src/budget.rs` and of
  `Translator::run`, each of which names the architecture's own next event as an end of a run; one stale clause of
  a comment in `crates/sim-model-cortex-m/tests/unit/run.rs`, another author's; a PendSV switch at 1 513 host
  instructions, 13 over feature 4's target, the cost of the engine's bound and of the access's cycle; and Renode's
  tick of the preempt kernel 3.8 % short of sim's, since its reload steps by 100 instructions.
