# Feature 12: profiling for optimizations

Status: built, the mutation run open; the [questions](#questions-for-the-human) decided by the human ([Decisions](#decisions)), the
design read's findings in [The design read](#the-design-read). Milestone: [dma](README.md), its last feature. Builds on
[feature 11](lazy-transfers.md). Every `file:line` is at 417d6b3e1; `memory.rs` is `crates/sim/src/memory.rs`,
`agenda.rs`, `table.rs`, and `master.rs` lie in `crates/sim/src/memory/`, `native.rs` in `crates/sim-engine/src/`, and
`signal.rs` in `crates/sim/src/`. **[M]** marks what was measured or run ([results](spikes/optimizations/results.txt)),
**[E]** an estimate, **[U]** what nobody verified. Costs are host instructions of the window under callgrind, as
`./x bench` counts them, but where they are cycles.

## Goal
The milestone made the register path and an eager unit of a DMA dearer. This feature finds where the instructions go and
takes out those that buy nothing. Five small changes, prototyped together, bring `membench-registers`' mix back to
`main`'s number (-0.20 %, of another ELF) and `membench-code` to +0.17 % over it, and an eager unit falls below feature
5's targets **[M]**.

Proposed "done when", the bounds the human's to set:

| | Bound, against 417d6b3e1 | The prototype **[M]** |
|---|---:|---:|
| `membench-registers`, the mix | -9 % | -9.68 % |
| `membench-code`, the mix | -2.5 % | -2.77 % |
| a unit in `periph`; `message-irq`; `message-poll` | 1 720; 2 520; 3 660 | 1 688; 2 472; 3 594 |
| any window of the 80 | no rise over 0.1 % | none rises |
| against `main`, benchmarks with the same ELF | none rises over 2 % | the worst +1.26 %, `irqbench-pendsv-switch` |

And:
- the generated code of every benchmark is the same, and no stored cycle, trace, expected line, or ELF changes;
- `./x gate` passes, and `./x memcheck -p sim-engine -p sim-model-cortex-m` where [question 2](#questions-for-the-human)
  takes the pointer;
- the milestone's mutation run is done: `./x mutants --base e72bc3187`, after the rebase onto the floating-point milestone (a2689f746 before it), its survivors sorted by the author, fixed, and
  run again by `--survivors`, before the diff read.

## What the profile shows
### The register path
L is the tree as it is, N the same with no interceptor listed. Where the 6.55 M instructions of the mix since feature
4b's tree come from, by function **[M]**:

| Rise of the mix | M | Cause in the code |
|---|---:|---|
| +3.07 points | 3.00 | three instructions an access in the helpers: the compare of the length of the bus's own table, and the mark's (`table.rs:141`, `native.rs:752`, `:1244`) |
| +3.19 | 3.11 | `BenchFifo`: each access keeps a frame of five pushes and builds its view on the stack for the timed path, which `membench` never takes (`memory.rs:2763`; `fifo.rs:405`), and tests three outputs |
| +0.40 | 0.39 | `BenchCounter` is watched: the record emptied, `moved` tested, one output tested (`memory.rs:2755`, `:2795`) |

- **Before that,** feature 3b raised the mix by 3.80 %: a read of `BenchFlag` or `BenchCounter` first compares two words
  of its count with the core's clock, six instructions (`memory.rs:2562`, `signal.rs:524`).
- **In every row, since before the milestone:** two instructions compare the offset with the end of a callback range that
  ends where the window does (`view.rs:461`), and two to four more carry the bus fault that this compare could give.
  The page's route already says that the offset lies in the window; the compiler doesn't know it.
- `-items` alone stands at +43 % over feature 4b's tree, of which `BenchFifo`'s frame, view, and tests are 41 points.
- **`membench-code`** is the helpers' three instructions alone: 2.91 % of the mix, and 3.43 % of `-calls`.
- **`sigbench`** with one listed: the same three, up to 2.67 % (`-sampling`). No other function moves.

### An eager unit
Host instructions a unit, the window over the units **[M]**: `periph` 1 977, `message-irq` 2 766, `message-poll` 3 930.
**The last is over feature 5's target of 3 900;** feature 11's note had it at about 4 000 as an estimate.

| Part | `periph` | `message-irq` | Where |
|---|---:|---:|---|
| walks of the agenda's tree, each set of a slot from its leaf to the root | about 20 % | | `agenda.rs:97` |
| the tests of 12 outputs after each of a beat's three calls | 5.5 % | 3.9 % | `memory.rs:1623` |
| the plain memory's leaf of a transfer, with every test of a watched one | 3.6 % | 3.1 % | `master.rs:377` |
| the rest: the DMA's model, the sources' models, the waves, the sleep loop | the rest | the rest | |

- **The walk** is the largest single cost, and no earlier note names it. A level costs 29 to 34 instructions, since a node
  is an `Option` of 16 bytes behind two bounds checks. The bench machine has four levels, and a beat of `periph` walks
  them about three times: the emptied slot of the master, its next one, and, for a request, the counter's and the master's.
- **Features 10 and 11 in the kernels:** listing costs up to 1.9 %, spread over the waves, the transfers' leaves, and the
  helpers; `BenchDma`'s own change is `go_on` and, in `head`, the start of a described transfer.
- **A poll of a DMA's register** costs 67 instructions in its row and 19 in the model; 36 of the 67 test the 12
  outputs, which a read never sets.

### Compute code
- **Instructions:** CoreMark's window stands at +0.30 % over `main`, all of it in the translator's compile.
- **The limit in the context,** whole runs, host events **[M]**: CoreMark makes 6 % more loads and 1.6 % more operations,
  `embench-crc32` 39 % and 7 %: one load for each inline access. Mispredictions, decoder redirects, and misses of the
  op cache don't move. So the accepted cost is that load alone, with nothing beside it to remove. On this run CoreMark
  took about 1 % more cycles, `crc32` and `edn` about 4 %, with up to 4 points between link orders.
- **`irqbench-pendsv-switch`,** +1.66 %, was there by feature 4b, most of it feature 4a's, accepted then (`Engine::ended` and the end flag's own call).

## The candidates
Each alone, percent of L **[M]**. "Units" is the range over the seven eager kernels. Size is the prototype's changed lines.

| Candidate | `registers` | `code` | `sigbench`'s kernels | Units | Worst rise | Size |
|---|---:|---:|---:|---:|---:|---:|
| 1. the offset by a mask | -6.80 | 0 | -1.2 to -2.8 | -0.1 to -1.0 | none | 8 |
| 2. a leaner agenda | 0 | 0 | 0 to -0.1 | **-3.3 to -11.7** | none | 60 |
| 3. a plain leaf for a master's transfer | 0 | 0 | 0 | -0.6 to -3.2 | none | 23 |
| 4. a hint in place of `#[inline(never)]` | 0 | 0 | 0 to -0.4 | 0 | none | 5 |
| 5a. the table by a pointer in the context | -2.88 | -2.77 | -1.3 to -2.6 | 0 to -0.5 | none | 60 |
| 5b. a pool of tables never freed | -1.93 | -1.87 | -0.9 to -1.8 | -0.1 to -0.5 | none | 50 |
| 5c. the mark as rows of the helpers' tables, with 5a | -3.84 | -3.69 | -1.7 to -3.5 | 0 to -0.7 | about 1 % of **cycles** in compute code | 40 more |
| 6. a target's common read | -1.72; `-items` -15.0 | 0 | 0 | 0; polls -3.3 with `BenchDma`'s | +0.1 | 45, public API |
| 7. an output's test by its sets | -1.07 | 0 | -0.5 to **+1.6** | +0.1 to -6.2 | +1.62, `sigbench-chain` | 35 |

**1 to 4 and 5a together:** `membench-registers` -9.68 %, each of its kernels -3.7 to -11.7 %; `membench-code` -2.77 %;
`sigbench` -4.02 %; the eager kernels -4.0 to -14.6 %; `copy` -2.6 %, `2d-irq` -3.4 %. With no interceptor listed the
mix falls by 7.0 % and the eager kernels by 4.1 to 14.2 %. No window rises in either, and the generated code of all 80
is the same **[M]**.

**Host cycles** of the same, whole runs, one at a time, interleaved, three random link orders, the median and [the range
of the orders] **[M]**. Without 5a: `periph` -12.2 % [-12.8, -11.5], `message-irq` -9.4 % [-9.4, -8.6], `message-poll`
-7.5 % [-8.3, -7.3]. With it: `membench-registers` -4.1 % [-4.3, -1.2], `-writes` -5.7 % [-10.2, -5.3],
`membench-code` -1.4 % [-1.7, +0.3], `sigbench-chain` -4.1 % [-4.7, -3.6], CoreMark -0.5 % [-1.1, +0.6]. The base's own
range is up to 5 points on the register benchmarks.

### 1. The offset by a mask
`access_at` (`memory.rs:3312`) makes the offset as `addr - base`. Where the window is a power of two bytes at a multiple
of it, `addr & (size - 1)` is the same number, and the compiler then knows that it lies below the size. It drops the
compare with a range's end at the window's end, and the fault's path with it.
- **Against feature 3b's form,** which was not taken: that one trusted a range's end by its number, so it held only for a
  target whose shape is its model's, and left `sim::memory::read` open to any offset. Here nothing is trusted: the
  bound follows from the value, and the public functions keep their compare.
- **Any chip gains** whose peripheral has a callback up to its window's end; others keep their code.
- **Risk:** low. `page-in-window` ([route](../../architecture/route.md#invariants-not-enforced-by-types)) carries both
  forms alike.

### 2. A leaner agenda
A node becomes the slot's picoseconds, `u64::MAX` for an empty one, and a walk ends at the first node that keeps its
value, since no node over it can change. `Slots`, `View::wake`, and `View::wake_at` keep their `Option<Instant>`.
- **It reverses a decision:** "A slot is an `Option<Instant>`, not an instant with a sentinel"
  ([agenda](../../architecture/agenda.md#decisions)), whose reason was that the saving per update is small. It is 230 to
  245 instructions a unit **[M]**. The recorded dead end behind it ("Agenda keys as a bare `(Instant, u64)` with a sentinel")
  was the previous implementation's queue of pairs, not a tree of minima.
- **What changes for a model:** a slot set to the last picosecond, 213 days, reads back as empty and never wakes. No run
  gets there.
- **Not taken with it:** leaving out the walk of the master's emptied slot. It costs 2 to 3 points of the gain, since
  each transfer's test for a model due then descends a tree that still shows the old head **[M]**.
- **Risk:** low. The tree's own tests pass with their assertions unchanged; one of them uses the function `earlier` as its
  oracle, which the prototype keeps under `#[cfg(test)]` for it ([question 1](#questions-for-the-human)).

### 3. A plain leaf for a master's transfer
Every transfer takes `watched_general` (`master.rs:384`). Where no model, no master, and no connection has the target, a
memory, nothing there wakes, delivers, or ends a run. A constant of the leaf then picks the model's read or write alone.
The walk before a marked page stays where it is, in `made`.
- **Risk:** low. It is one more leaf form for a master, beside those that a core has.

### 4. The fragile marks
| Mark | Proposal |
|---|---|
| `#[inline(never)]` on `Edges::count_at` (`signal.rs:499`) | goes. `cold_path()` in the branch of `count_by_value` that calls it says what is true, that a count seldom goes by the instant, and pins no choice of the compiler. `sigbench-periodic` falls by 0.39 %, where the mark alone gone raises it by 0.20 % **[M]** |
| `#[inline]` on `mapped`, `top_of`, `leaked` (`table.rs:206` to `:221`) and on `Ranges::free` | stay. Without them CoreMark rises by 0.27 %: the cause is in dynasmrt's `write_value`, not here. One codegen unit for the release profile, the obvious cure, costs `periph` 13.2 % and `message-irq` 7.4 % **[M]** |

### 5. How a helper reads the page table
The length's compare exists since safe code gets no reference of a fixed size beside the mapping's owner.
- **(a) A pointer in the context,** as the memories' host addresses are held there today. The engine writes it where it
  writes those, and at a run's start after a change of the ranges, beside the limits. The bus still owns its table and
  frees it. A helper then takes no more instructions than before the milestone, 10 a read, though the mark's test stays,
  since the pointer to the bus isn't loaded.
  - **It needs `unsafe`,** in the one module that has it: one dereference and its two calls, and a named invariant, that
    the table is the one that the run's bus held at the run's start. The chip type's table is never freed, and the bus's
    own lives as long as the bus, which the run borrows. A first range set inside a run shows from the next run on,
    and a set ends the run, so feature 9's rule, from the core's next instruction, holds.
  - `./x memcheck -p sim-engine` passes on the prototype, 1 066 of 1 066 **[M]**.
- **(b) The pool** that feature 9 set aside: safe, two of the three instructions, and a process keeps 8 MB of address
  space for each bus that had a range at once. The mark's test stays.
- **(c) The mark as rows:** a marked page's route leads to the general path by the helpers' tables, twice as long, so no
  test remains. It saves one instruction more an access and takes 80 KB more of constants a chip type **[E]**. But compute
  code, whose instructions are the same, took 1.0 to 1.5 % more cycles: CoreMark in two runs, `edn` and `crc32` in one,
  in each link order **[M]**; why is **[U]**. `membench-system` didn't.

### 6. A target's common read
A callback whose rare part is a call gives its common part a frame. `BenchFifo` is such a one, and a chip's USART with a
FIFO will be another **[E]**. The prototype adds a list to `Chip`, as `COUNTS` is one: for a target, a function that
answers a read from the model's state alone, or says that the callback must. That read has no view, no frame, and no
test of the outputs, since the function promises to set none.
- **Gain:** `-items` -15.0 %, the mix -1.7 %; with `BenchDma`'s registers through it too, `message-poll` 3.3 points and
  `head` 3.8 **[M]**.
- **Cost:** public API, a second way to write a read, and a promise that no type carries: a function that set an output
  would lose its delivery until the target's next one.
- **What doesn't work instead [M]:** `BenchFifo`'s read marked `#[inline(always)]` (with 1 and 7, `-items` +10.1 % where
  they alone give +2.0 %); a view of its own for the rare part (+11.9 %).

### 7. An output's test by its sets
The sum of the outputs' sets before a callback, compared with the sum after it. Where the compiler sees that the callback
sets none, the test is gone: `timebase` -6.5 %, `message-poll` -5.3 %, `head` -6.2 %. Where it doesn't see it, a timer's
read, the sums take registers: `sigbench-chain` +1.6 % **[M]**. With 1, `-items` and `sigbench` lose a part or all of what 1 gave.
It also moves when an output that host code left pending is delivered. The gain hangs on what the compiler sees, so it
isn't a base to build on.

### Dead ends
For `FAILED_APPROACHES.md`, with the human's agreement: one codegen unit; the record emptied off the common path alone
(`sigbench` +1.2 to +3.0 %; why is **[U]**); the master's emptied slot without a
walk; the two forms of `BenchFifo` above.

## The ranking
By gain per risk:

| | Take? | Why |
|---|---|---|
| 1. the offset by a mask | yes | the largest gain on registers for eight lines of safe code, for every such chip |
| 2. a leaner agenda | yes | the largest gain on an eager unit, inside one private type |
| 3. a plain leaf | yes | each DMA has memory on one side |
| 4. the hint | yes | a pinned choice less, and no cost |
| 5a. the pointer | yes, if the human takes its `unsafe` | the only form that brings the helper back to its cost before the milestone; the mechanism exists for the memories |
| 6. the common read | not now | public API; the first chip peripheral with a FIFO shows whether the form fits |
| 5b. the pool | only in place of 5a | two thirds of its gain, and tables that outlive their bus |
| 5c. the mark as rows | no | one instruction, against about 1 % of cycles in compute code |
| 7. the outputs' test | no | gains and losses by the compiler's view |

## Questions for the human
1. **The agenda's slots as numbers** (2), against the recorded decision. (a) Take it: 3 to 12 % of an eager kernel, a slot
   at the last picosecond is none, and the unit test of the tree keeps its oracle `earlier` under `#[cfg(test)]`. (b) Keep
   the `Option` in the nodes and take only the walk's early end, not measured alone **[U]**. **Recommended: (a).**
2. **The page table's pointer** (5). (a) In the engine's context, one more `unsafe` dereference there. (b) The pool, set
   aside in feature 9. (c) The length's compare stays, accepted then: 1 to 4 alone give -6.8 % on the register mix, and
   `membench-code` stays at +3.02 % over `main`. **Recommended: (a).**
3. **A target's common read** (6), public API. (a) A backlog item for the milestone of the first chip peripheral with a
   FIFO. (b) In this feature, with its text agreed first. (c) Dropped. **Recommended: (a):** without it `-items` stays at
   about a third over `main`'s number, whose `BenchFifo` had no time, no wire, and no request lines.
4. **The bounds** in [the goal](#goal). (a) As proposed, a little above the prototype. (b) No bound of the feature's own,
   the gate's 2 % against `main` alone. **Recommended: (a),** since the gate can't compare the register benchmarks, whose
   ELFs changed.

## Tests that decide "done"
- **The offset:** `route.rs`'s and `pages.rs`'s scans hold it, whose windows are of both kinds; new, a target whose window
  is a power of two bytes at a base that isn't a multiple of it, and one that shares a page.
- **The agenda:** its unit tests; new, a seeded comparison of the head and of the first slot at an instant with a scan,
  over sets, emptied slots without a walk, and equal instants, for 1 to 17 models.
- **The plain leaf:** the tests of the masters, and a transfer into a memory that is refused, that reaches translated code,
  and that meets a range.
- **The pointer:** the tests of `interceptors` of `sim-model-cortex-m`, with a first range set in a callback, a clone, and
  two buses in turns on one translator; memcheck.
- **The hint:** `sigbench-periodic` in `bench/numbers.toml`; no result changes.
- **The whole:** the 12 benchmark tests, `./x bench 417d6b3e1`, and the mutation run.

**What ran on the prototype [M]:** the unit and doc tests of the five crates, 7 719, on the five changes together, and
the 12 benchmark tests with 5c in place of 5a. **Not verified [U]:** clippy, the gate, memcheck of `sim-model-cortex-m`,
cycles of each change alone, and of `BenchFifo`'s frame on a chip's peripheral.

## Docs that change
`agenda.md` (the slot, the walk, the decision), `route.md` (the helpers, a bus's own table, the decision on its length),
`access-site.md` (what a run's start writes), `memory.md` (the offset, the invariants' site), and
`FAILED_APPROACHES.md`.

## The design read
None large; changes 1 to 4 can be built as designed. What the author builds beyond the text above:
- **The pointer is taken anew after each bus access on the cold paths that can change the ranges,** on a chip that
  lists an interceptor: `read_general`, `write_general`, the split accesses, and `undelivered`; the hot path stays as
  measured. Why: the pointer comes from a shared reference, and `Table::mark` and `unmark` then write the same bytes
  through a new exclusive one, which ends the old pointer's validity by Rust's aliasing rules, though it works in
  practice and memcheck can't see it. Two ways reach it in one run: a register callback that releases a range, which
  ends no run, and an `STM` or `LDM` whose first word sets a further range while its other words go on in the cold
  copy. The other lifetimes hold: a first range inside a run, the last release, a clone, `bus_mut`, a dropped bus, buses
  in turns, and two translators on one bus.
- **The invariant has a name and an entry,** in `access-site.md` or `memory.md`: its id, why no type carries it, its
  sites (`refresh`, `follow`, and the cold paths above), its exit, undefined behavior or a missed catch-up, and its
  tests: a release in a callback followed by helper accesses in the same run; a second range set by the first word of
  an `STM`; a bus dropped and another run on the same translator; two translators on one bus. There are two
  dereferences, not one, each call with its own SAFETY comment.
- **One reading of a table:** `Table::marked` reads through the same function as the pointer, with one stated answer
  for a mapping of an impossible length, every page marked, not none.
- **Mechanisms added and deleted:** the crate interfaces `Routes`, `route_in`, and `Bus::routes`; `Bus::route` stops
  being `pub`, having no outside user left; the length's compare stays in `Table::marked`, for `Bus::read` and `write`,
  the masters' transfers, and the walk, and only the helpers drop it, which `route.md`'s decision says.
- **No function kept for tests:** `earlier` goes, and `put` takes a number and isn't generic. Two existing tests of
  `agenda.rs` change for it, with the human's approval: the head's test takes its oracle from the slots' minimum, and
  `a_node_past_the_tree_is_set_nowhere` uses numbers.
- **A slot at the last picosecond** is reached by a value, not by time: `Instant + SimDuration` saturates there. No
  wake-up is lost, but `View::wake` answers none for it: a sentence in the text of `View::wake` and `View::wake_at`, an
  entry in `agenda.md`'s limits, a unit test, and `first_at` of the last instant answers none.
- **The step's match** stands once, in a closure, and without the redundant `!WIRED`.
- **Docs:** `agenda.md` (a transfer's path), `route.md` (the offset, and `page-in-window`'s exit: in a window of a
  power of two a wrong route lands inside the window), the rustdoc of `Held` and `StepLeaf`, and
  `Interceptor::catch_up`'s sentence.
- **The mutation run** will have equivalent mutants in changes 1 to 3 that only cost; each skip gives that reason.

## Decisions
The human's, 2026-12-31.
- Changes 1 to 4 and the page table's pointer, (a) of question 2, are built: the agenda's nodes hold numbers, which
  reverses "a slot is an `Option<Instant>`, not an instant with a sentinel" for the tree's nodes; `Slots`, `View::wake`,
  and `View::wake_at` keep their `Option`. Why: the saving is 230 to 245 host instructions a unit, not small, and a
  slot at the last picosecond is reached by no run.
- The pointer in the engine's context, with one more `unsafe` dereference in the engine's module that has `unsafe` and a
  named invariant; this replaces the length's compare accepted in feature 9. The pool of tables stays set aside.
  Why: the only form that brings the helper back to its cost before the milestone, and `sim` stays without `unsafe`.
- A target's common read, public API, isn't built: a backlog item, `A-target-common-read`, for the first chip
  peripheral with a FIFO.
- The bounds of [the goal](#goal) as proposed.
- On the design read (the human, 2026-12-31): the pointer is taken anew after the slow paths' accesses that can change
  the ranges, not only at a run's start; the two tests of `agenda.rs` change, the head's oracle the slots' minimum and
  `a_node_past_the_tree_is_set_nowhere` on numbers, their checks kept, in place of a function kept for tests; the
  text of `View::wake` and `View::wake_at` gets "A wake-up at the last instant that an `Instant` holds never comes,
  and `View::wake` answers none for it."
- On the built code (the human, 2027-01-01): the mutation run finishes as the process defines. The two tests that the
  watchdog aborts in the instrumented build, `returns_with_a_range_standing_compile_nothing` of `sim-model-cortex-m`
  and the seeds' blocks of `sim-model-bench`'s lazy `BenchDma`, are split into smaller ones, their cases and
  assertions unchanged; the 315 survivors of the author's rerun are sorted, each by a test or by a reason; then
  `./x mutants` runs again with `--survivors`. A tooling backlog item, `A-mutants-false-kills`. `Interceptor::catch_up`'s
  sentence: "A catch-up never goes past a wake-up of the master that is still to come: its instant lies before it.
  The one right before the wake-up goes through the wake-up's instant." The text of `specs/architecture/` and of
  `FAILED_APPROACHES.md` as built.
- From feature 11's diff read, done here: the sentence in `Interceptor::catch_up`'s text that a catch-up never goes
  past the master's own pending wake-up; `Edges::count_at`'s mark goes by change 4.

## What stays out
- **The limit in the context,** accepted by the human.
- **Outputs that mark themselves,** feature 5e's fallback: public API for 47 to 80 instructions a unit
  ([its numbers](master-outputs.md#the-candidates)); an eager unit is under its targets without it.
- **`BenchDma`'s and the sources' own code,** about half of a unit: a bench model's gain is no chip's.
- **A read of a count of another ratio than one to one,** which starts twice, about 13 % of `sigbench-chain`'s window
  **[M]**. No form is measured.
