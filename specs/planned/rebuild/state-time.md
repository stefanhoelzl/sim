# Draft: the time axis and the state axis (step 4)

Status: the argument and its decisions (ST-Q1 to ST-Q5, S-5's case-list findings), kept as the basis of the drafts
that replaced its mechanisms: T-1 and T-2 by now.md and advance.md, S-1 to S-4 by model-api.md (views and
timelines) and dependencies.md (recorded reads, S-3d), S-6 by pipeline.md P3. Their "Mechanisms" and "Types"
sections are there. Originally a paper comparison, priced with `facts/host.md` and `facts/lessons.md`.

## 1. What the facts fix
- Register words by their worst field (U585 map, reconciled): storage 91.8 %, step (changes at discrete events)
  7.6 %, ramp (changes with time) 0.1 %, read effect 0.6 %. Read sites: 88 % read a step or storage value.
- Writes: 87 % of register words act; 77 % of write sites act. Reads outnumber writes 500:1 to 7 000:1.
- Lessons: memoization without expiry bought nothing, because the hot reads depend on time; tracking each field
  cost more than it saved; "does anyone care" must be one load at the write; a per-operation loop over a model's
  width is a bug; a lazily converted value keeps the time base of its creation; one clock has one source of truth;
  convert time to cycles once per clock change, not per event.
- Guidelines: one source of truth, derived data is derived by the framework, never written twice by a model author;
  invariants by structure; no interior mutability in models.

## 2. Time
### T-1: the representation of an instant
| Option | Read of "now" in generated code | Clock changes | Evidence |
|---|---|---|---|
| T-1a picoseconds of a root clock (u64), every clock an exact ratio (legacy) | needs a conversion from cycles | exact, anchored, no drift after 10^7 edges (M) | u128 divisions per conversion cost 90 Ir each on hot paths (M) |
| T-1b the core's cycle count as the generated code's clock, picoseconds only at the machine level | the cycle count is in the frame: block start plus the instruction's offset, no conversion (M: no 128-bit arithmetic on the access path today) | each clock converts once per change of its own rate, anchored at that change | the legacy access path already does this inside a run (`RunClock`) |

Proposal, with the human's world clock (R21):
- **The world clock:** an instant is a count of world ticks (u64). The tick is a property of the machine
  description, 1 ps by default; at 1 ps a u64 spans about 213 days. Seconds exist only as a function of it, at the
  edges: the CLI, the host, reports.
- **Every clock is derived from the world clock** as an exact ratio, through the clock tree's structure (mux,
  divider, gate, PLL), and anchored at its last change of rate. A clock whose period isn't a whole number of ticks
  rounds its edges once, on an exact rational grid (no drift after 10^7 edges, M).
- **Every model sees time in its own clock's cycles,** derived from the world clock. The core is one such model:
  its cycle count is what generated code counts (block start plus the instruction's offset), so generated code
  converts nothing; a conversion happens once per change of a clock's rate, not per access.

So T-1a and T-1b are one design: the world clock at the machine level, and each model's own derived clock as its
view, the core's included.

### T-2: how time advances
Superseded by advance.md (one advance per model, outputs on one agenda); kept for the history of the argument.
- Event-driven: a run of the core ends at the next due event; WFI jumps to it.
- A model that makes something due during an access lowers the run's deadline in place; the block ends at the next
  instruction boundary without a separate check (measured in reactive state: 82 % of the gain of the pulled design,
  s3_timer -14.7 % against main).
- A lazy catch-up processes everything due up to now, not only the change at now (lesson).

No option to compare here; the facts settle it.

## 3. State: what the JIT sees of a register
### S-1: what a read of a register word can be
Two things are fixed by the chip and stay closed: a read either has an effect (it calls the model) or it hasn't;
a write either only stores or it acts (it calls the model).

A read without an effect is served from a **served value**: data the framework keeps per word, valid until an
expiry. How the value follows from that data is a **form**, and forms are an open set (R22, Open/Closed): each
form is an implementation of one small trait in the framework, which says
- what data the form keeps per word,
- how generated code computes the value from that data and the instant (the IR it emits inline),
- how the interpreter computes the same value (so both tiers agree, checked by the engine oracle).

The framework knows no form by name; the code generator only asks the form for its IR. Forms with a user today:
| Form | Value until the expiry | Users |
|---|---|---|
| constant | the stored value (storage: no expiry; a status flag: until its next change) | 91.8 % of words, and every flag |
| linear | `base + ((now - anchor) * slope >> shift)` | counters, a DMA's progress; a stopped counter is slope 0 |

Forms a later need may add, each with its own user then: a counter that wraps by itself (no expiry at each wrap),
a value composed of fields with different forms, a down-counter with a reload. "Design for" means documented here,
not built (coding guidelines, "Simple over clever").

Which form a word has can change with the model's mode (a counter is constant while stopped, linear while it runs),
so the form is part of the served value, not a constant of the word. Generated code that baked one form for a word
must then not be stale: the form is either tested inline (one load and a compare) or its change invalidates the
code; the spike measures both.

### S-2: how a step or ramp value reaches generated code
| Option | Read cost | Change cost | Evidence |
|---|---|---|---|
| S-2a the model answers every read (legacy before reactive state) | a model call, 92+ | none | 227-870 Ir per read today (M) |
| S-2b the framework keeps a served value per word with its expiry; generated code compares now with the expiry and loads the value; past the expiry it calls the model, which serves the next value | about 3 more instructions than a load: a load of the expiry, a compare, a branch (E) | one model call per change, only if someone reads after the change | inline serving at a constant address is a kind test and a load (M); a stub at a run-time address costs 30 (M) |
| S-2c as S-2b, with the model pushing each change into the served value at its instant through a scheduled event | a load | an event per change, even when nobody reads | an event costs about 1.8-3.1 k Ir today (M) |

S-2b costs per change only when a read follows, S-2c per change always. Status flags change at every event (a flag
at 100 kHz is 100 000 events per second), and most are read rarely. Proposal: **S-2b**, with S-2c not built.

A ramp served the same way: the served value is a base, a slope, and an anchor; the read computes
`base + ((now - anchor) * slope >> shift)` until the expiry (the next wrap or reload). A stopped counter is a ramp with
slope 0, so one code path serves both, and the kind test disappears for these words.

### S-3: who computes the served value (one source of truth)
The guideline says derived data is derived by the framework, never written a second time by a model author. So the
model doesn't write the served value; it offers a **read view** per register word: a pure function of its state and
the instant that returns the value and its expiry (or base, slope, anchor, and expiry). The framework calls the view
when a served value has expired, or when the model's state that the view reads has changed.

That needs to know which state a view reads. The options, with the lessons:
| Option | Cost | Lesson |
|---|---|---|
| S-3a track reads per cell at run time (reactive state) | 12-42 Ir per tracked read, plus bookkeeping; the first build was 3-35x slower (M) | too fine; "tracking at the wrong granularity" |
| S-3b each view declares the state it reads, statically (its signature or an attribute), at the granularity of the model's state fields | none per read; at a write, one load tests whether a served value depends on the written field (E) | "reader-side static sets work; writer-side declared sets fail" (M analysis of USART, TIM, GPDMA) |
| S-3c invalidate every served value of a model at any operation on it | a loop over the model's served words per operation | "any per-operation loop over a model's width is a bug" (GPDMA: 1 526 cells, +122 %) |

Proposal: **S-3b**, at the granularity of the model's state fields (a field may be an array, with per-element
dependencies for channel arrays like GPDMA's). The compiler checks the declaration: a view can only read what it
declares, because it receives exactly those fields as arguments.

Superseded (R35, human): S-3b costs the model API a narrowed context per view. **S-3d**: the reads are recorded
while a view runs, at field granularity (one OR per field read into the model's read mask), so a view is plain
`&self` code, dynamic dependencies are exact, and helpers need nothing (dependencies.md, "Registration"). The
view runs only past an expiry, never on a hit, which is what separates it from the tracking the lessons rejected.

### S-4: writes
- A storage word: generated code stores inline, with the access-type mask. If a view depends on that word (a
  reload value that a counter's view reads), the store is not plain: the word is "acts", so it calls the model,
  which is rare compared with reads.
- An acting word: a model call (E2); the served values that depend on the fields the call changed expire (their
  expiry is set to "now"); they are re-derived only at their next read, as S-2b says.

### S-5: what the case-list review changed (fresh reviewer, 15 findings)
Changes to the mechanism:
- **Every readable word has a pure view; an effect is a separate action** (finding 12). A debugger peek of SysTick
  CSR must not clear COUNTFLAG, and a peek of RDR must not pop (O9). So the view gives the value of every word, and
  a word's read effect is an action the framework runs after the view, only for a firmware or DMA read. The model
  interface changes accordingly: this is public API (what a peripheral author writes), so it goes to the human.
- **Whether a read has an effect depends on state** (finding 5): CSR's read clears COUNTFLAG only while it is set,
  and CSR is a third of Zephyr's MMIO volume. So "this read has an effect" is part of the served value (an expiry
  already past), not a property of the word: CSR is served inline while COUNTFLAG = 0.
- **A view's dependencies are its state fields, its inputs, and its clock** (findings 1, 9). A clock change or stop
  (HPRE, a kernel-clock mux, Stop mode, a clock gate) and an input change (a pin, a partner's line) change served
  values without a write to any field. The single writer of the clock or the input expires the served values that
  depend on it (lesson: invalidate at the single writer). An input expires them at the instant its change becomes
  visible (GPIO IDR: one cycle later), not at once.
- **Past the expiry, the model catches up before the view runs** (finding 6; now `advance(now)`, advance.md): a timer overflow with its interrupt
  off runs no model code, so at the first read after it, the model processes everything due up to now (lesson: a
  lazy advance loops over everything due), then the view computes the value.
- **A write learns what it changed by a mark per field store** (finding 7): writers are hubs (one USART `CR1` write
  changes 20 of 34 fields), so declared write sets fail; each field store in a handler marks its field, and the mark
  tests with one load whether any served value depends on it (measured in reactive state: 19 Ir an unwatched store,
  31 Ir a watched one).

Changes to the data per word and the inline code:
- **Absolute anchors** (finding 2): anchor and expiry count the core's cycles since reset, not since the run's start,
  so a slice end changes nothing.
- **Exactness of the linear form** (finding 3): `* slope >> shift` is exact only over a bounded span; prescalers up
  to 65 536 and ratios like LSE against the core clock need either a forced expiry at the end of the exact span or a
  phase term. The spike checks the formula against the exact rational edge grid.
- **Down-counting, wrap, width mask, and a constant overlay** (finding 4): SysTick counts down in 24 bits, CYCCNT
  wraps at 2^32 with no event, TIM `CNT` can carry UIF in bit 31.
- **Several masters read at their own instants** (finding 11): a DMA reads at its slot, the debugger at a stop. A
  served value is valid on an interval [from, expiry), and every form can be evaluated at any master's instant.
- **Sub-word reads** (finding 13): byte and halfword lanes of a served word, and effects that depend on the access
  width.
- **"Now" with wait states** (finding 14): with T1, an instruction's cycle offset in its block is no longer
  constant. The instant at a read is the block's start, its static offset, and the latency the block has met so far,
  which slow paths add to a counter in the frame: one more load per served read (E), no live register.
  Superseded by now.md: latency is charged to the budget, so no counter exists.
- **The arbitration of a DMA couples its channels** (finding 10): a channel's progress depends on the other active
  channels, so its dependencies are the arbitration's state, not only its own element.
- **A wide view** (finding 15): USART ISR has about 20 flags from several engines; its expiry is the earliest of
  them. The weak point is measured on it, not on a one-flag bench peripheral.

## 4. What this gives the targets (paper)
| Pattern | Path | Estimate |
|---|---|---|
| A flag poll, unchanged value | expiry compare and load | 9-13 at a constant address; about 30-35 at a run-time address |
| B time base | the ramp formula | about 15-20 constant, 35-45 run-time (E) |
| C status reads in an ISR | as A | as A |
| D pop | model call | the E2 result plus the model's own work |
| E acting write | model call plus re-derivation of what it changed | the E2 result plus the work |
| E' storage write | inline store | about 10 |

The weak point is a value that changes often and is read once per change (a status flag that a handler reads right
after the interrupt): S-2b pays one model call per change there, as S-2a does today. The interrupt workloads measure
it.

## 5. Decisions and questions
- ST-Q1 (human, yes): the world clock with a configurable tick, every clock derived from it, every model's time in
  its own clock (T-1, R21).
- ST-Q2 (human, yes): served values with an expiry, computed on the first read after a change (S-2b).
- ST-Q3 (human, yes, then reopened as R35): replaced by S-3d, reads recorded while a view runs.
- ST-Q4 (human, yes): a spike for S-1 to S-3 after E2, with its case list reviewed first, see below.
- ST-Q5 (open, public API): every readable word has a pure view, and a read effect is a separate action that runs
  only for firmware and DMA reads, not for a debugger peek (S-5).

### The spike for served values (ST-Q4)
What it answers: whether a read without an effect really costs what the paper says (9-13 at a constant address,
30-35 at a run-time address, 15-20 for a counter), what the first read after a change costs, and whether the static
dependency test at a write is the one load the lessons ask for.

What it builds (throwaway): `BenchFlag` and `BenchCounter` with served values in the constant and linear forms,
read views that declare their fields, the inline IR for both forms in generated code, the fallback to a model call
on expiry through the mechanism E2 chooses, and the write-side test.

Why after E2: on expiry and on every acting write, the served value falls back to a model call. Measured before E2
decides the call mechanism, the spike would measure a fallback that won't exist.

The case list (reviewed: 15 findings folded in, S-5):
- constant and run-time address; byte, halfword, and word reads at every lane;
- a word whose form changes with the mode (stop and start a counter), with the form baked and tested inline;
- SysTick CVR, CSR, CVR at every cycle offset around a wrap; CSR served while COUNTFLAG = 0, an action while set;
- CYCCNT across 2^32; a TIM `CNT` written above `ARR`; prescalers 1, 7, and 65 536, an LSE ratio, nonzero phases,
  spans over 2^32 cycles, against the exact edge grid;
- a timer on a kernel clock other than the core's, read across an HPRE change, a kernel-clock change, and a stop;
- a timer overflowing three times with its interrupt off, then its status read, then a status write and an `ARR`
  write (the catch-up);
- a USART `CR1` write with ISR served: the cost per field store, lazy expiry against eager re-derivation;
- USART ISR with TX and RX running, polled as the HAL does (ISR, CR1, ISR): the weak point on a wide view;
- every write path: a model's own event, an input, a DMA write, a debugger write, a reset, a snapshot restore;
- inputs from another model: a GPIO IDR poll while a partner toggles the pin; a DMA channel's progress paced by
  USART RX; two DMA channels sharing the arbitration;
- other readers: a DMA reading `CNT` while the CPU polls it; a debugger peek of CSR and RDR, with the next firmware
  read unchanged;
- wait states on (flash latency, cache misses): a counter read equals the value at its sample instant;
- 1-cycle slices with a linear value and a pending expiry live; an expiry past the deadline; WFI over an expiry;
- the interpreter reading the same served value; the oracle: served on and off give the same observations;
- per-site specialization with a guard (S-6): a pointer access with and without it; a site alternating between two
  targets (USART1 and USART2 through one HAL function); a site with many targets (a copy loop over a window); a
  site whose register changes form after it was specialized; the recompile limit per site; the oracle with
  specialization off.

### S-6: per-site specialization with a guard (an inline cache, human R24)
Now one input of access resolution's single shape choice (pipeline.md P3); the text below is the measured basis.
An access site at a run-time address records, in guest terms, which register it reaches, that register's form,
and its handler. A recompile on a worker (installed through lockstep) specializes the site: a guard compares the
address with the one seen, then serves the value inline in that form or calls that handler directly; a guard miss
runs the generic path. A site that alternates keeps 2 to 4 entries; a site with more targets, or one that keeps
changing, stays generic after a fixed number of recompiles. It works per access, so per instruction (R9); it
changes only cost, never an observation; no deoptimization is needed, since a miss is only a branch. Profile data
stays out of snapshots. Paper estimate: a pointer access from about 30-35 down to the constant-address cost plus a
guard of about 2 (E).

Several cases need real models (USART, TIM, GPDMA, GPIO, SysTick), not bench peripherals: the spike builds them in
its throwaway form, with only the behavior the cases need.

Workloads: its own, the `reads` and `interrupts` images; the guard, CoreMark and one system image; the realism
check, the Zephyr timer image (busy time-base reads).
