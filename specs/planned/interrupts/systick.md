# Feature 5: SysTick and waking

Status: drafted (2026-12-24), before its design read. Milestone: [interrupts](README.md). It builds on features 3a
(27e7cd4a6), 3b (8e4f8a41f), and 3c (4ce821fa8), on the board's 721 cases (243ffa5b0, b954b9f79), on feature 0's
kernels (2d091218d) and feature 6's count of instructions (eb54facb5), and on feature 4, the NVIC, which isn't on
the branch yet: this note cites it by its note ([nvic.md](nvic.md)) and follows its code once it is. Code is cited at
6633de41b.

Oracle tests: the cases of `systick` and `sleep` that features 2a and 2b recorded on the STM32U575, under
`tests/vectors/programs/expected/`; the lines of `irqbench`'s three SysTick kernels in
`bench/firmware/irqbench/expected.txt` (feature 0); and the manual's rules of SysTick and of waking
[DDI0553 rB.z §B11.1 p.290-291, §B2.1 p.63-64].

## Goal
SysTick counts the processor clock inside the core, and a sleeping core wakes ([SysTick](concept.md#systick),
[Waking](concept.md#waking)). Done when:
- SYST_CSR, SYST_RVR, and SYST_CVR answer each access as the board did; a read sees the count of the read's cycle;
  the wrap sets COUNTFLAG and, where TICKINT is set, pends exception 15, which is taken at the first instruction
  boundary at or after the wrap's cycle, wherever the runs split;
- a core asleep after `WFI` or `WFE` wakes by the architecture's rule, at the cycle of SysTick's wrap and at the
  edge of its clock after a line's change;
- the board's cases of `systick` and `sleep` replay with the board's outcomes, so that all 721 run;
- `irqbench`'s three SysTick kernels run in `./x bench` and in the benchmark tests with their lines, their reloads
  set by sim's count of instructions; sim is compared with QEMU `-icount` and Renode on them; and the profiling
  run's report is with the human;
- the benchmarks stay within 2 % against `main`, no stored guest cycle of an existing benchmark changes, and
  `./x gate` passes.

## Public API
None, where the human agrees to drop the milestone's item ([Open, for the human](#open-for-the-human), 1): "a run's
`Progress` names the cycles to the core's own next event". The core model asks the architecture instead.

Crate interfaces:

```rust
/// `sim::Translate`: the core used `cycles` of its clock in the run that just ended. Nothing by default.
fn spent(&mut self, cycles: CycleCount) {}
/// `sim::Translate`: the cycles from now to the core's own next event, `None` where it has none. `None` by default.
fn event(&self) -> Option<CycleCount> { None }
/// `sim::Translate::read_own` and `write_own` gain `at`, the run's cycle of the access.
fn read_own(state: &mut Self::State, transfer: Transfer, at: CycleCount) -> Option<u32>;
fn write_own(state: &mut Self::State, transfer: Transfer, value: u32, at: CycleCount) -> Option<Wrote>;
/// `sim`: what a store to one of the core's own registers asks of the engine: nothing; an ask of
/// `Translate::execution` at the boundary after the instruction; or the run's end there.
pub enum Wrote { Done, Ask, End }
```

`read_own` takes the state mutably: a load of SYST_CSR that returns COUNTFLAG set clears it. `Wrote` replaces
`write_own`'s `Option<bool>` of feature 3b (`crates/sim/src/exec/block.rs:262-271`).

## How
### The count
- **Fields of the state, at its end, beside the interrupts' value** ([nvic.md](nvic.md#the-state)): SYST_CSR's
  ENABLE and TICKINT, COUNTFLAG, the reload, the count as it stood at an anchor, the anchor, which is a cycle of the
  core, and the core's cycles before the run, 64 bits each of the last two. Nothing is written per cycle or per
  instruction.
- **The core's cycles.** The engine calls `Translate::spent` with a run's cycles where it makes the run's `Progress`
  (`crates/sim-engine/src/lib.rs:1201`), and the architecture adds them to its count. A core counts cycles and
  doesn't know the time ([exceptions](../exceptions/README.md#decisions)).
- **The read's cycle.** The turn (`refused`, `crates/sim-engine/src/native.rs:1266`) has the code's budget and the
  access's word, which it leaves unused today; the run's cycle of the access is the context's `end` less both
  (`native.rs:511-529`, `edge`), the same sum that gives a target its instant. It passes it as `at`. The count at a
  read is then the anchor's count less the cycles since the anchor, wrapped by the reload plus one. This is the
  access's own cycle, so a run that is cut anywhere reads the same
  ([FAILED_APPROACHES.md](../../../FAILED_APPROACHES.md), "A retired-instruction position too coarse for split
  runs").
- **The rules** [§B11.1 p.290-291, IVHDT, IVDJQ; §D1.2.241 p.1855]: the count falls by one each cycle while ENABLE
  is set; at the cycle that takes it from 1 to 0, the wrap, COUNTFLAG is set and exception 15 pends where TICKINT is
  set; the next cycle reloads SYST_RVR. A write of SYST_CVR clears the count and COUNTFLAG and pends nothing
  [RTTFT]. A load of SYST_CSR clears COUNTFLAG. A reload of 0 lets the count end its period and then stand
  [RTLGK], and from a count of 0 it never wraps. CLKSOURCE reads 1 and ignores a write
  ([the parts built](README.md#the-parts-built)). SYST_CALIB isn't built, a bus fault.
- **Each write moves the anchor** to its own cycle, with the count as it is there, so a new reload other than 0
  counts from the next wrap, and a count that stops and goes on keeps its value: the two points that the board
  couldn't record, each a `test` line of `rules.txt` at IVHDT.
- **What the board showed beyond the manual,** which sim follows
  ([spike](spikes/board-programs.md#the-options-and-the-accesses)): a byte or halfword store of SYST_CVR, at any
  lane, clears the whole count; a byte or halfword load of SYST_CSR, at any lane, clears COUNTFLAG; other narrow
  accesses act on their lanes; SYST_RVR holds 24 bits.

### The wrap, the core's own next event
- **A run never crosses a wrap.** `CortexM::run_until` asks `Translate::event` before a run and bounds the run's
  budget by it, beside the agenda's head (`crates/sim-model-cortex-m/src/lib.rs:304-308`). The run then ends at the
  first instruction boundary at or after the wrap's cycle, as it ends at a deadline. `spent` sees that the wrap's
  cycle is behind it: it sets COUNTFLAG, pends exception 15 where TICKINT is set, and moves the anchor to the
  reload. The next run's start asks `Translate::execution`, where `due` takes the exception
  ([asynchronous-exceptions.md](asynchronous-exceptions.md#how)). A period shorter than an instruction is walked in
  `spent` by a division, not a loop: several wraps in one run's last instruction leave one pending bit.
- **Not a test in generated code, and not the agenda:** a wrap's test per block would cost every benchmark, and the
  agenda holds instants of the chip, where SysTick has cycles of the core
  ([concept](concept.md#decisions), "SysTick lives inside the core").
- **A store that moves the wrap ends the run** at the boundary after its instruction: `write_own` answers
  `Wrote::End` for a store of SYST_CSR, SYST_RVR, or SYST_CVR that changes ENABLE, the count, or the reload of a
  count at 0, and the engine ends the run as it does at a bus's end; `run_until` then asks `event` again. A store of
  TICKINT alone answers `Ask` where it pends nothing and `Done` otherwise. `Ask` is feature 3b's `Some(true)`.
- **COUNTFLAG's cycle,** which the milestone read asked for: a load of SYST_CSR whose `at` is the wrap's cycle or
  later sees it. Inside the run that ends at the wrap, such a load can only come in the last instruction; the read
  computes the flag from `at`, as it computes the count, so it doesn't wait for `spent`.
- **A halted core** uses no cycle, so the count stands [RQSKV §B11.1].

### Waking
- **The kind of sleep** is one word of the state: `WFI` or `WFE`; `ExecutionState::Sleeping` stays one value
  (`crates/sim-arch-armv8m/src/state.rs:266`).
- **The rule,** where the engine asks (`Translate::execution`, `translate/mod.rs:786`): a core asleep by `WFI` is
  `Running` once a pending exception would preempt with PRIMASK taken as 0 [RHRMJ §B2.1 p.64]; one asleep by `WFE`
  once the event register is set, which an exception's entry and return set [RBPBR p.63], so once a pending
  exception is due with every mask as it is [RNNDK]; `due` then takes what is due. A `WFE` with the event register
  set clears it and goes on [RHDXV]. After a reset a `WFE` sleeps [RCXMT]. SEVONPEND and the event input aren't
  built.
- **`WFI` under PRIMASK wakes and takes nothing:** the core goes on behind the `WFI`, and the exception stays
  pending until `CPSIE`, as the board's `wfi/masked` shows.
- **Where a sleeping core's run ends.** The engine spends a sleeping core's budget (`settled`,
  `crates/sim-engine/src/lib.rs:931-937`). The budget ends at the agenda's head or at SysTick's wrap, so the core
  wakes at the wrap's cycle, or, by a line, at the first edge of its clock at or after the change, which feature 4
  hands over before the run ([nvic.md](nvic.md#the-lines)). A sleeping core without an event and with an empty
  agenda spends the budget to `run_until`'s instant.
- **The replay's end `sleep`:** a case that the board ended asleep ends in sim where the core sleeps, nothing
  pends that the rule lets wake it, and SysTick's `event` is `None`.

### The replay and the kernels
- **The replay** gains the blocks `systick` and `sleep`
  ([The replay](own-registers.md#the-replay-feature-3c)): 57 cases wait for `systick`, 53 for `sleep`, 24 for
  `nvic,sleep`, and 2 for `systick,sleep`.
- **The kernels:** `common.BENCHMARKS` takes `build.IRQBENCH_SYSTICK` (`tools/bench/common.py:17`);
  `reference.simulators_of` leaves plain QEMU and Unicorn out of them (`tools/bench/reference.py:55-61`);
  `STORED` takes three rows (`crates/sim-model-bench/tests/benchmarks/cycles.rs:20`); `./x bench --write` writes
  their numbers. The reloads of `IRQBENCH_TICKS` (`tools/bench/build.py:113`) were estimates of sim's cycles and
  instructions per tick; the `instructions` example counts them on sim, and the three targets' reloads follow, so
  that a tick holds the same work on every simulator
  ([irqbench-interrupts.md](irqbench-interrupts.md#decisions)). The ELFs of the competitors change with them, and
  their lines stay.
- **The count of SysTick's exceptions** of the poll and the wfi kernel, which their self-check can't tell
  ([Measured](README.md#measured), feature 0), is held by the board's `wraps` and `ticks` cases.

## Where a number is needed
| Number | Target | Who measures |
|---|---|---|
| the windows of `./x bench main` | within 2 %; `membench-registers-writes` stands at +1.48 %, so a rise there is a design finding for the lead | the author |
| `event` and `spent` at each run, on a chip that never enables SysTick | no host instruction in generated code; two calls a run, reported from one callgrind run of `sigbench`, whose runs are short | the author |
| the state's bytes | 960 with feature 4, about 1 000 with this one; no existing offset moves | the author |
| host instructions per tick of the three kernels, with the entry, the return, the handler's accesses, and the run's end and start | none in advance ([Benchmarks](README.md#benchmarks)); reported | the author |
| instructions per tick on sim, by the `instructions` example, against QEMU `-icount` and Renode | within 1 % after the correction | the author, with [spikes/instructions/](spikes/instructions/README.md) |
| wall time against QEMU `-icount` and Renode | sim faster than each | the human, `./x bench-reference` at the milestone's end |
| the regions of this feature's code that the replay alone reaches | each one that it doesn't listed with its reason | the author |

## Tests that decide "done"
By the layers of the [test concept](../../architecture/testing.md).
- **The replay:** the cases of `systick` and `sleep` pass, and no case waits.
- **The count, against the time model,** each expected value worked by hand from the cost table
  (`crates/sim-model-cortex-m/src/costs.rs`): SYST_CVR at reads one instruction apart, of each cost class; at the
  wrap's cycle, one before, and one after; COUNTFLAG at those three; a reload of 1 and of 2; a new reload while the
  count runs; a count stopped and resumed; a write of SYST_CVR while it runs.
- **The wrap's boundary:** the exception is entered at the first boundary at or after the wrap's cycle, with the
  wrap inside a long instruction, at a block's end, behind an `SVC`, behind `CPSIE`, between a return and its tail
  chain, behind an access that faults, and inside an entry that a fault left; each scenario cut at every cycle ends
  as one run, the whole state compared ([Oracle tests](README.md#oracle-tests)).
- **A store that moves the wrap:** the run ends and the next run's budget is the new wrap's, for each of the three
  registers; a store that moves nothing doesn't end it.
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
- Feature 3b's and 4's tests that call `read_own` and `write_own`, and feature 3b's implementation of them, take
  `at` and `Wrote`; no expected value changes.
- The replay, feature 3c's: its set of built blocks gains `systick` and `sleep`.
- `tests/vectors/programs/rules.txt`, feature 2b's: the tests' names.
- `tools/bench/test_membench.py:251-273`, `:324`, `tools/bench/test_expected.py:18`: the SysTick list is among the
  benchmarks; feature 0's test that the list holds no benchmark goes.
- None for `Progress`, where the human agrees to the first open point; else its literals at
  `crates/sim-engine/tests/unit/runs.rs:26`, `crates/sim-vectors/src/rules/reads.rs:649`, and
  `crates/sim-model-cortex-m/tests/unit/registers.rs:149`.

## Risks
- **The access's word may not be the access's cycle for every form.** Assumed from `edge` (`native.rs:524-529`);
  the author checks a load in each position of an instruction with several transfers.
- **A run that ends at each wrap** costs the `wfi` kernel one run per tick and the preempt kernel one per 1 143
  instructions; the profiling run says what a run's end and start cost.
- **`spent` and `event` on every run** of every chip, also one without SysTick enabled: two calls of Rust per run.
- **Feature 4 isn't on the branch.** The hand-over's place, the state's end, and `Translate`'s items may differ in
  its code; this note follows that code.
- **The cost table's entry and return** are the Cortex-M4's ([Deferred](README.md#deferred)), so a count read in a
  handler isn't the M33's; no case of the board reads one.

## Invariants not enforced by types
- **`wrap-bounds-runs`:** no run of a core with SysTick enabled is longer than the cycles to its wrap. No type
  carries it: the core model computes the budget. Its exit is a test of the wrap in generated code. Its tests are
  the split runs.

## Mechanisms added, each with what it replaces
- SysTick's fields and the lazy count from an anchor; `Translate::spent` and `event`; `at` in `read_own` and
  `write_own`: none replaced.
- `Wrote`: replaces `write_own`'s `Option<bool>`.
- The kind of sleep and the waking rule in `Translate::execution`: replace the answer `Sleeping` for every
  sleeping core.

## What it deletes
The sentences that a sleeping core stays asleep (`crates/sim-engine/src/lib.rs:931-937`'s text,
`specs/architecture/agenda.md`, "The run loop"); feature 3b's list of the built registers (`scs.rs:3-4`); and that
no kernel of the SysTick list is a benchmark (`tools/bench/test_membench.py:268`, `tools/bench/build.py:102-103`).

## Open, for the human
1. **No field of `Progress`.** Recommended: the core model asks `Translate::event`, a crate interface, and no
   literal of `Progress` changes. The other way, the milestone's item, adds a field that each of the three literals
   and the two doc examples then names.
2. **`read_own` takes the state mutably,** for COUNTFLAG's clear at a load. Recommended; the other way, a second
   item for a load with a side effect.
3. **A run ends at each wrap.** Recommended, by the concept. The other way, a test of the wrap's cycle at each
   block's head, keeps a run whole and costs every block.

## Decisions
None yet beyond the concept's ([concept.md](concept.md#decisions)): SysTick lives inside the core, counts the
core's cycles, and its wrap is the core's own next event.
