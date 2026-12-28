# Feature 5d: a run that ends by a stop wakes through the stop's instant

Status: design note; its design read's five findings in, decided by the human (2026-12-28). Milestone: [dma](README.md).
Builds on [feature 5a2](eager-engine.md); built before [feature 6](watches.md). Every `file:line` is at d0715481d.
`lib.rs` is `crates/sim-model-cortex-m/src/lib.rs`, and the test files without a path are in
`crates/sim-model-cortex-m/tests/unit/`. **[M]** marks what the spike measured or ran
([its results](spikes/stop-wakes/results.txt)) or the author ran again at d0715481d, **[U]** what nobody verified.

## Goal
When a run of `CortexM::run_until` ends because the core stops, every wake-up due at or before the stop's instant has
run: a model's and a master's, and, from feature 7 on, a lazy transfer's. On hardware a DMA doesn't stop because the
core hits a breakpoint. Today a unit that comes due inside the `BKPT` is missing at the halt and moves when the next run
starts. That breaks three texts: the rustdoc of `run_until` (`lib.rs:242`), "[At a
return](../../architecture/agenda.md#the-run-loop), every model and every master due at or before the core's now has
woken", and the invariant [`changes-in-order`](../../architecture/signals.md#invariants-not-enforced-by-types)
([below](#what-is-wrong-today)).

Done when:
- at a halt, a wake-up due 1 ps after the `BKPT`'s start and one due at the halt's instant have run, and one due 1 ps
  after it waits, for a model and for a master;
- whatever happens after a resume, and every slicing, is as before;
- no generated code, stored cycle, trace, or ELF changes, and no window of `./x bench` rises by over 0.1 %;
- the [three tests of others](#tests-of-others) that would lose what they check still catch it.

## What is wrong today
A run's budget ends at the agenda's head (`lib.rs:357`), so a wake-up due at or before the `BKPT`'s start has run. The
`BKPT` costs 1 cycle, and a wake-up due inside that cycle, its end included, is missing:

```text
 BKPT starts at s                       halt: Stop::at = s + 1 cycle
 ────┼──────────────────────────────────────┼────────────►
     │ due at s: woken before the BKPT      │ due 1 ps later: waits, before and after this feature
     └── due in (s, at]: missing today ─────┘
```

- **The bytes and the lines are late [M]:** with a `BKPT` from 81 250 to 87 500 ps, the master's halfword is missing for
  the wake-ups at 81 251, 87 499, and 87 500 ps. A line raised there doesn't pend at the halt.
- **Host code at a halt gets the order wrong [M].** `CortexM::drive` advances the bus to the core's now and delivers
  there (`lib.rs:397`), while an earlier wake-up still waits. A line that the master raises in the `BKPT`, and that host
  code lowers at the halt, is high after the resume. With the change it is low.
- **How often [M]:** on 400 random chips with a `BKPT` in each handler, on 5a2's prototype, 911 of 7 283 halts lack a
  wake-up. With the change none does.

## Every way a run ends
`run_until` has three returns:

| Return | The core's now | Wake-ups due at or before now | Lines handed over |
|---|---|---|---|
| the core was stopped before the call (`lib.rs:331`), also by a [lockup at reset](#limits) (`:480`) | the stop's instant | as the call left it in which the core stopped | no |
| the deadline (`:342`), also of a sleeping core | the edge it reached, at or after `t` | all | yes (`:339`) |
| a stop in this run (`:364`) | the edge after the stopping instruction's cost, `Stop::at` | **`BKPT`: those up to its start.** Lockup: all | no |

There is no return for an error: `run_until` and `Translator::run` answer no `Result`.

**The stops** are the two of `sim_arch_armv8m::Stop`, which `Translate::execution` answers
(`crates/sim-arch-armv8m/src/translate/mod.rs:794`):
- **`Halted`:** only a `BKPT` with halting debug on writes it (`translate/emitter.rs:773`). No debug request from
  outside is built, and no register `DHCSR`.
- **`Lockup`:** the exception block writes it through the rare path (`exceptions.rs:328`), whose exit charges no cycle
  (`translate/exception.rs:226`). That block starts only while the run has time left, so nothing is due at its
  instant, but a slot that a frame's own access moved ([limits](../../architecture/agenda.md#limits)): a lockup lacks
  nothing today **[M]**. The change covers it with no case of its own.

**The rule at the stop's instant** is the deadline's: a wake-up due exactly at the now runs. `TrackedBus::wake(now, t)`
wakes "at or before `through`" (`crates/sim-engine/src/lib.rs:243`).

**A stop can lie after `t`,** by less than the `BKPT`'s cycle: an instruction starts before the budget's end and always
finishes. The test `a_run_in_which_the_core_stops_returns_t` (`run.rs:406`) has the deadline 1 ps after the `BKPT`'s
start: the call returns `t`, and `Stop::at` is the next edge. The wake-ups then run through `Stop::at`, past `t`, as
they do where a deadline falls inside any other instruction **[M]**. The returned instant stays `t`.

### Other run loops
| Loop | Affected |
|---|---|
| the runners `bench`, `profile`, and `instructions` (`crates/sim-model-bench/examples/shared/bench.rs:63`, `shared/profile.rs:74`, `:103`, `:133`, `instructions.rs:31`, `:40`) | they call `run_until`; each benchmark halts three times, at `BKPT #1`, `#2`, and `#0`. They read cycles, registers, and memory: nothing moves **[M]** |
| the benchmark tests (`crates/sim-model-bench/tests/benchmarks/harness.rs:36`, `main.rs:71`, `code_in_ram.rs:62`) | they call `run_until`; all 12 tests pass, the count of the models' events among them **[M]** |
| the replay of the board's programs (`tests/programs/machine.rs:161`) | it compares the state at a stop with the board, on a chip with no model and no master: nothing can be due. It passes **[M]** |
| the ISA vectors (`crates/sim-arch-armv8m/tests/isa/main.rs:1180`), the rules of `sim-vectors` (`src/rules/reads.rs:621`), and the tests of `sim-engine` and `sim-arch-armv8m` | they call `Translator::run`, which wakes nothing and doesn't change |
| the loops of `registers.rs:143` and `lines.rs:708`, which copy `CortexM`'s | they call `TrackedBus::wake` before each run. They stay, since no test there looks at a wake-up after a halt |

## The change
A stop takes the way that a deadline takes: back to the loop's top, where the wake-ups run and the lines are handed
over. There it returns. No second place wakes, and no mechanism is added ([the
patch](spikes/stop-wakes/change.patch)):

```rust
loop {
    let now = self.now();
    let mut end = self.bus.wake(now, t);
    // ... the lines, as today
    if self.stop.is_some() {
        return t;
    }
    if now >= t {
        return now;
    }
    // ... the clock, the wake-ups beside a sleeping core, the budget, the run, as today
    if let CoreState::Stopped { stop: reason, pc } = progress.core {
        let at = self.now();
        self.stop = Some(Stop { reason, pc, at });
    }
}
```

A sleeping core can't stop, so a stop never meets the wake-ups beside one: a run that ended by a stop returns before
the loop asks for them (`CortexM::beside`).

The return at the function's top stays: [a call on a stopped core](#limits) does nothing.

- **The order at the halt's instant** is the agenda's: the models with their waves, then the masters. The core has
  stopped by then, and its next access comes after a resume.
- **A line that rises there** goes to the core's state by the same hand-over, so the interrupt pends at the halt. The
  core stays halted, since only a run asks `Translate::execution`. After the resume the first run asks, and the core
  takes the interrupt before the next instruction, with the resumed pc as the frame's return address **[M]**. Before
  this feature it was taken at the same boundary.
- **A store into code that the stopped core will run** gives the code a fresh key (`TrackedBus::wake`), and the next
  run's key check flushes. The memory shows the new halfword at the halt, and the resumed core runs it **[M]**.
- **A wake-up can't stop, wake, or resume the core.** It reaches the core by its inputs alone, the lines and the clock.
  A new clock takes effect at the resumed run's start, as today (`lib.rs:348`).
- **After the resume** the first run's wake finds nothing due that isn't new, and the core goes on at the same cycle.
  With the same `t`, at or before the now, the call returns the now and runs no instruction **[M]**. The hash over every
  access and wake-up of the random chips, with its instant, is the same with and without the change **[M]**.
- **Single-stepping.** The repository has no debugger. The runner `instructions` steps by deadlines, each of which wakes
  through the step's end today. So a step and a halt now show the chip by one rule.

## With feature 5a2
5a2 put a step into the middle of the loop, after the deadline's return: where a wake-up is due before `t`, `beside`
(`lib.rs:378`) asks whether the core sleeps, and `TrackedBus::wake_asleep` makes a sleeping core's wake-ups. The change
applies on 5a2's code as it is, and all 254 unit tests of `sim-model-cortex-m`, the spike's nine cases among them, pass
**[M]**. The stop's return follows the loop's wake and hand-over and comes before anything asks the core or spends time,
so a core that stopped has returned before `beside`.

## Tests of others
**None fails with the change** **[M]**. But three pass for the wrong reason. Each shows that a faulted access ends the
run by a wake-up that would be missing at the halt in the `HardFault` handler. The comment at `agenda.rs:518` says so:
"since a stopped core wakes no model". With this feature the wake-up runs at the halt in any case. With the end left out
of `Engine::ended` (`crates/sim-engine/src/lib.rs:1018`), all three fail without the change, and none fails with it. For
a split access (`native.rs:641`) `agenda.rs:523` and `coded.rs:287` alone fail without it, and no test of
`sim-model-cortex-m` or `sim-engine` does with it **[M]**.

The three keep every assertion and program and gain one: `Translator::run` alone, from the core's reset, ends at the
exception's entry with the core `Running`. One helper makes that run, `first_run(&Bus<C>)`
([its sketch](spikes/stop-wakes/first-run-form.patch)):

| Test | Gains |
|---|---|
| `agenda.rs:523`, `an_access_that_moves_the_slot_and_faults_ends_the_run_at_the_exception_s_entry` | the first run ends at cycle 2, `Running`, for each of the three accesses; and one sentence of its comment changes, below |
| `coded.rs:287`, `a_store_and_a_split_load_that_arm_and_refuse_take_the_fault` | the same at cycle 2 for the store and for the split load |
| `masters.rs:333`, `a_refused_store_that_starts_the_master_runs_it_before_the_handler` | the same at cycle 8 |

A run that ended one block late, behind a handler of one `BX r5`, would pass a rewrite whose handler branches to code
that the wake-up patches ([the drafter's form](spikes/stop-wakes/others-tests.patch), not built); the first run's cycles
fail there. With the additions all three fail again without the fault's end, and the first two without the split
access's.

The human approved the sentence after the design read: "Without the end, the core would halt there with the model
asleep, since a stopped core wakes no model." becomes "The translator's first run alone shows the end, at the access's
cycle, 2: the model would wake at the halt either way." Why: with this feature the old sentence is false.

Two more are affected and lose no coverage:
- **`coded.rs:246`, `each_answer_of_a_store_and_a_load_into_code_takes_its_path`,** counts 4 wake-ups, and its comment
  gives the fourth to the end by the split load. The fourth now runs at the halt either way. Only the comment changes.
- **`masters.rs:363`, `a_master_s_write_of_a_register_of_the_core_faults`,** also fails today where a load's end is
  missing (`native.rs:1145`), though it never claimed that end. With the change it doesn't fail there; nothing changes
  in it.

With the change, 14 other tests of `sim-model-cortex-m` still fail with the end of a split access that completes left
out (`native.rs:643`), and 120 with that of another load (`native.rs:1145`) **[M]**.

## Cost
Measured on the built code against d0715481d **[M]**; the spike's numbers on c206ebb33 are in its results.
- **A halt and its resume** on the bench machine, five models and nothing due: 633 host instructions in place of 551,
  one more pass of the wake and the hand-over. A wake-up at the halt is one that the next run would have made.
- **Every turn of the loop** tests the stop once more. The benchmarks show no rise: the generated code is the same in
  all 69 rows, and the largest rise of a window is 40 instructions. `irqbench-systick-wfi` falls by 0.42 %,
  `irqbench-pendsv-switch` by 0.20 %, and `irqbench-systick-preempt` by 0.08 %. The guest's cycles are
  the same, and nothing is skipped.
- **Why they fall, and by less than on the spike** (the diff read, under callgrind): `irqbench-systick-wfi` makes about
  2 501 turns of the loop. On the spike's base, c206ebb33, the change made the compiler put `TrackedBus::wake` into
  `run_until`'s line, and a turn fell by 23 host instructions, 57 747 in all. Since 5a2 `wake` is `#[inline(never)]`, so
  only `run_until`'s own instructions fall: 7 a turn, 17 723 in all, and about 4 a turn in `irqbench-systick-preempt`.
  5a2's `beside` isn't the cause: with it compiled out on both sides, a turn still falls by 6.
- `bench/numbers.toml` is written anew, since the Rust part of every row moves by a few instructions.

## Public API
No signature changes. The behavior of `run_until` at a stop does, and with it its rustdoc, which the human approved in
this wording. The first paragraph's first sentence ends (`lib.rs:229`):

> ..., or `t` for a stopped core, also one that stops in this run: its [`Stop::at`] lies past `t` where `t` falls inside
> the stopping instruction.

The second paragraph's last sentence (`:242`) becomes:

> When it returns, every model due at or before the core's now has woken, also where the core stopped in this run: its
> now is then the stop's instant, [`Stop::at`], so the chip shows what happened up to the halt. A call on a stopped core
> wakes none and takes no line.

The fourth paragraph (`:249`) becomes:

> Before each run and before a call in which the core ran returns, the core takes the lines of [`CortexMChip::LINES`]
> that moved since the last time, so an interrupt that they pend is taken at the first instruction boundary at or after
> the change where it is due. One that pends at a stop is taken after the resume, and so is one of a line that host code
> moves while the core is stopped. A sleeping core wakes where the interrupt they pend wakes it.

## Docs that change
- **`agenda.md`,** the picture: the test "now before t?" becomes "stopped, or now at or past t?", its arms swapped. Step
  2 (`:84`) becomes: "Where the core stopped in the last run, the loop returns `t`; at or past `t`, it returns the
  core's now." Step 5 (`:88`), `Translator::run`, gains: "A run that stopped the core goes to step 1 as every other, so
  the wake-ups through the stop's instant run before the return." The sentence at `:107`, "At a return, ...", stays and
  becomes true; behind its first sentence: "A stop is no exception: its now is the edge after the stopping instruction."
  "Guarantees" gains: "At the return of a run, whether it ended at its deadline or by a stop of the core, every wake-up
  due at or before the core's now has run, and none after it."
- **`exceptions.md:93`,** "A stop": "`CortexM::run_until` keeps a `Stopped` run's reason, pc, and instant as its `Stop`,
  wakes the chip's models and masters through that instant, hands over the lines, and runs the core no more; ..."
- **`interrupts.md:271`:** "A change of a line by host code waits for the next run, and while the core stands halted for
  the first run after its resume. A line that a model or a master moved up to the halt's instant pends at the halt."
- **`signals.md:246`,** the tests of `changes-in-order`, gains the case of a line that host code drives at a halt.
- **No change** in `masters.md` and `memory.md`, which say nothing about a stop. The row of `watches.md:203` on host
  code after a stop is feature 6's to correct.

## Tests that decide "done"
The spike's nine cases ([patch](spikes/stop-wakes/cases.patch)) are the start; all but the lockup's fail without the
change **[M]**.
Those on `halted` (`masters.rs:229`) run whole and in slices of 6 250, 7 000, and 33 333 ps. Their values are worked out
by hand.
- **The placements.** A master's wake-up at both ends of a `BKPT` from 81 250 to 87 500 ps, and 1 ps before and after
  each; a model's around one from 87 500 to 93 750 ps; and a start, 0 to 23 NOPs, and a `BKPT`: no halt has a head at or
  before it.
- **A lockup** at cycle 25: every wake-up up to it has run. It passes without the change, too.
- **In the `BKPT`,** a line that rises: pending and not active at the halt, taken after the resume; and code that the
  master rewrites: the new halfword at the halt, run after the resume.
- **A deadline inside the `BKPT`:** the return, the stop, the wake-up past `t`, and a resume with the same `t`.
- **Host code** that drives a line at the halt after a wake-up of the same line.
- **No allocation** in a halt with a wake-up and its resume; it fails without the change by its count of wake-ups, 109
  for 110.
- **Random chips** with halts, whole and in six slicings, each halt compared and its head past it, of the shape of
  [`rndhalts.py`](spikes/stop-wakes/rndhalts.py), which is throwaway.

## Limits
- **A stopped core's chip stands still.** A call on a core that stopped before returns at once, and nothing happens
  after `Stop::at` until a resume, as today ([agenda](../../architecture/agenda.md#the-run-loop)). On hardware only the
  core stands: in Debug state it stops executing instructions and services no interrupt [DDI0553 rB.z §B13.5 p.337,
  RRMKS].
  The GPDMA's channels go on by default [RM0456 r7 §17.5 p.731], and each timer goes on or stops by its
  `DBG_TIMx_STOP` [RM0456 r7 §54.3.34 p.2181]. Following that needs chip time that runs without the core, and the
  freeze bits: the debug interface's (backlog `A-debug-interface`).
- **Between a halt and the resume** a call of `run_until` does nothing. So a slot that a drive's reaction sets at the
  halt's instant waits for the first run after the resume, and so does a line that host code moves.
- **A core locked up by its reset** (`lib.rs:215`) never ran, so nothing wakes at its instant 0.

## Risks
- **A test that shows an order by a halt** proves less than before: what was missing at the halt is there now. The spike
  looked with five mutations of the run's end ([results](spikes/stop-wakes/results.txt)); others are **[U]**, and
  `./x mutants` at the milestone's end finds them.
- **A new return of the loop** that comes before the wake would bring the difference back. The loop has two after this
  feature, side by side.

## Steps
1. The cases and the additions to the three tests of others, then the change.
2. `./x bench --write`; the rustdoc and the docs.

## Decisions
The human's, 2026-12-27:
- A run that ends by a stop of the core first runs the wake-ups due up to the stop's instant: models' and masters',
  eager and, later, lazy transfers alike. Why: on hardware a DMA or a timer doesn't stop because the core hits a
  breakpoint, so at the moment the core has halted, everything due up to it has happened.
- It is built before feature 6. Why: watches need lazy and eager to show the same at a halt.

The human's, 2026-12-28, on the design read:
- The three tests of others keep every assertion and program and gain the check of the translator's first run, by one
  helper. Not the drafter's rewrites. Why: a rewrite's wake-up patches code behind the handler, so a run that ended one
  block late would still pass.
- In the comment of `an_access_that_moves_the_slot_and_faults_ends_the_run_at_the_exception_s_entry` the sentence on the
  stopped core changes as [above](#tests-of-others), and nothing else. Why: the feature makes it false.
- Of `each_answer_of_a_store_and_a_load_into_code_takes_its_path` only the comment changes. Why: its count holds, but
  the fourth wake-up no longer shows that the split load ended the run.
- The rustdoc of `run_until` as [above](#public-api).
- A call on a core that stopped before stays as it is: it returns at once, wakes none, and takes no line. Why: the
  chip's time is the core's, and "a stopped core does nothing" is one short rule; hardware's difference is the debug
  interface's.
