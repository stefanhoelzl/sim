# Time functions, inputs and triggers (rev 3)

Status: rev 3, signed off (human 2026-10-28). Rev 2 was signed off by the human 2026-10-25 after the design review
specs/archive/reviews/2026-10-25-design-time-functions.md. Rev 3 folds in the decisions of the clock/timer
discussion (journal items A-lazy-timers `clock-timer-unify`, `clock-timer-q*`, `lazy-timers-scope`, the answers to
the draft's open points O1-O7 and N1-N5; the study ops/archive/2026-10-30-clock-timer-inventory.md; the plan
ops/archive/2026-10-30-lazy-timers-plan.md) and the comparison of `Until` announcements with time-function
descriptions (§5). Follows coding-guidelines.md "Invariants by structure": it proposes no debug check and no
checking mode; the exceptions that remain elsewhere are listed in §7. Item A-lazy-timers (milestone v1.1): L0 is
this document; L1-L4 are §8. Makes the laziness rule (README "Design rule: laziness") a framework default instead of
model discipline.

## Changes from rev 2
- Vocabulary (human 2026-10-28): the words stay **input** and **output**. There are three kinds of input: an
  **external** input (a port, wired from another component), the **system** input (`self.sys.time`, root time;
  needs the `sys: Sys<Self>` field) and an **internal** input (a clock output of the model itself, e.g.
  `self.hclk`). "Event" stays the name of the port delivery kind; this document does not use it for anything else.
- One reaction attribute (human 2026-10-28): `#[on(self.input)]` (every delivery), `#[on(self.input.filter..)]` (a
  fixed filter) and `#[on(self.trigger)]` replace `#[timer]` and `#[input]`.
- `Trigger` (human 2026-10-28): a named reaction whose filter is set at run time: `arm(filter)`,
  `arm_if_disarmed(filter) -> bool`, `cancel()`, `is_armed()`. "Fire" names the match, not a method. `Trigger`
  replaces `Timer` and `ClockTimer` (one timer family) in step L1b; A-api-cleanup step 2 no longer renames
  `ClockTimer` to `CycleTimer` nor unifies clock lines with nets. Built for external inputs, root time and own
  clocks (L1b; `Timer` and `ClockTimer` are removed).
- Filters start at the input (human 2026-10-28): `input.at(k)`, `.after(d)`, `.from(k).every(n)`, `.every(n)`
  (anchored at cycle 0), `.take(c)`, `.rising()`, `.equals(v)`. One trait implemented by every input kind; units
  come from the input type. Filters are data, so a clock jumps to the next match without a comparison per cycle.
  They replace the decided but unbuilt `#[input(when = fn)]` (builder-and-ports.md "Conditional reactions").
  Built in L1b: `.at/.after/.from/.every/.take`.
- Filter storage (human 2026-10-29, l1b-clock-ref (b)): a filter stores a model-local `ClockRef::Input(port)` or
  `ClockRef::Own(i)`, stamped before build and after restore; the net id stays on the value. Built (L1b): the code
  name is `trigger::Line` (`Time | Input(input port index) | Own(own-clock index)`). The input port index is
  stamped into every `Input<Clock>` field in `InstanceOf::with` (`Model::stamp_clocks`), which runs after
  construction, after a restore and after a reinitialization (the stamp is not in snapshots); an own clock's index
  is fixed by its generated accessor, so an own-clock filter needs no stamp (a constructor may arm it).
- Equal instants (human 2026-10-29 l1b-equal-instant-restore (1), built in L1b cut 2): triggers matching at the
  same instant run in slot order, one model's in trigger (field) order, in every run: the tie-break key of a match
  is the trigger's rank `(slot, trigger index)` (`timer.rs` `rank`), state-derived and not the order its match was
  placed in, so a split run and a restored run give the same order (§6). Root time and the clock lines (clock
  inputs and own clocks) share the key; at one instant trigger matches come before the entries the machine-wide
  order counter still orders (probe wakeups, deferred input reactions: `after_triggers`), so a probe access sees
  the matches of its instant.
- `every` after restore (human 2026-10-29, l1b-every-restore (a)): the next match is the first strictly after
  `ticks_at(now)`. Snapshots are taken only at quiet points; the next match lives only in the framework queue.
- Own clocks (human 2026-10-29, l1b-own-clock-field; revises 2026-10-28, which removed `#[clock]` and generated a
  field): `#[clock] fn x(&self) -> Option<Freq>` is a private clock (not a port); `#[output] #[clock]` (output first)
  is also a port; `self.x()` returns `Clock`; no field is generated. A plain `#[output] -> Option<Freq>` is not a
  clock. The time base lives in the model's `sys: Sys<Self>` field (human 2026-10-29, l1b-own-clock-home (a)): the
  framework writes it when outputs are committed, `self.x()` reads `self.sys`, a model with `#[clock]` methods and no
  `sys` field is a compile error, snapshot and restore go through `Sys`. Built in L1b cut 2 (`ClockTimer`
  removed): the accessor returns `Own<Clock>` (human 2026-10-29 l1b-ownclock-type (a): a generic wrapper parallel to
  `Input<Clock>` that knows its own-clock index; `.get()` copies the value), the committed `Clock` (through `Deref`:
  `.freq()`, `.ticks_at(t)`)
  with the filters of its line (`Line::Own(i)`), because a filter must name its line and a bare `Clock` does not
  know it; the framework commits a time base into `sys` when its line changes at the quiet point. Every own
  clock is evaluated there, consumed or not (human 2026-10-29 l1b-lazy-equals-eager E1: frequencies eager, lines
  lazy; it supersedes l1b-own-active-set (b) and l1b-inactive-own-clock (r1)); only consumed `#[output]` clocks
  are handed over and end a block. The accessor always reads the committed time base and arming a trigger on an
  own line counts on it, so a run gives the same instants whatever consumes its own clocks. `RootTime` is the
  zero-sized root-time filter source. The body of a `#[clock]` method moves to a hidden method the framework calls. The generated port accessor mirrors the method's Rust visibility (`pub`,
  `pub(crate)`, `pub(super)`, `pub(in path)`, private); ports used across crates are `pub` (built, L1b).
- Event ports are field-less (human 2026-10-29, E3); `From<InputRequest<V>> for V` is a concrete impl per value type
  (human 2026-10-29, E4).
- The net id belongs to the net (human 2026-10-28): it is stamped on every line of the net on delivery and is not
  part of `ClockLine::adopt`'s compare (inventory finding 1). It is also the id a filter stores.
- **Outputs describe their future** (human 2026-10-28, N1 (B); replaces rev 2 point 3, the announcement engine and
  rev 2's debug check, point 7): an `#[output]` returns a time-function description from a closed set
  (`Constant`, `Step`, `Periodic`, `Waveform`) built from description-valued model state; the framework derives the
  value at any instant from it, register reads included. Shapes outside the set use a fallback `Trigger` (N2 (a)).
- Value filters on ports (`rising`, `equals`, static and in `Trigger`s) are a separate item before the first
  EXTI-like model (human 2026-10-28, H3). Filters on an input whose producer gives no description of the future are
  checked on delivery, one compare per delivered change.
- Scope (human 2026-10-28, lazy-timers-scope): RCC is out (after the PLL work); USART only IDLE, RTO and BUSY; the
  USART receive and transmit stage timers stay actions; the former L5 (RCC) is dropped. The effect table is
  corrected (rev 2 over-promised polled USART TX, plan S5). A-lazy-models is closed as superseded.
- Stale text fixed (plan S1-S8): `ClockIn`/`ticks_at` -> `Clock` (`.get()`), two lines per net, clock outputs
  evaluated at the quiet point, GPDMA deferred writers removed from the migration (built); `PeriodicCounter` was built on `regs::Linear` and removed again (human 2026-10-30
  `l3-periodic-counter-2`).
- L1a also keys the `CpuClock` cycle-time cache by epoch and drops its `debug_assert` (debug-check sweep F5, §8).
- Labels: decisions of the discussion carry "human 2026-10-28" (the ops dates 2026-10-30/31 are clock drift).

## 1. Why
Peripheral timers model five things:
| # | Use case | Examples | What the timer models |
|---|---|---|---|
| 1 | a counter reaches a value | TIM update/compare, RTC alarm, watchdog | a counter crossing a threshold |
| 2 | a process completes after a known duration | USART frame end (TXE/TC), ADC conversion | `t − start ≥ duration` |
| 3 | quiet for long enough | USART IDLE, RTO, I2C timeout | `t − last_activity ≥ limit` |
| 4 | a write takes effect after a latency | TIM CEN/ARR preload, RCC enable/MSI switch, PLL lock | `t ≥ t_w + n` |
| 5 | an action with side effects outside the model | GPDMA beats, a UART frame start (emit), the USART stage FSMs, SysTick pending its exception | real actions |

Cases 1-4 are functions of time between two handler calls; today a timer calls the model at each crossing so it can
update a flag, whether anyone looks or not (a free-running TIM with UIE = 0: one handler call per overflow). Case 5
needs a reaction; before L1b that was a `Timer` or `ClockTimer` (both removed) with a `#[timer]` method, a second mechanism next to
`#[input]` reactions although both are "run this code when an input reaches something" (inventory §A, §C).

## 2. Inputs, outputs, reactions
1. **Inputs.** A model sees three kinds of input; each is a value that carries the id of its net (§4.4):
   | kind | spelling | delivers | unit of its filters |
   |---|---|---|---|
   | external | a port field: `kernel_clock: Input<Clock>`, `reset: Input<Reset>`, an event port | value changes, event occurrences, clock changes | cycles (clocks), values (ports) |
   | system | `self.sys.time` (needs `sys: Sys<Self>`) | root time | `SimTime` / `SimDuration` |
   | internal | an own clock, `self.hclk()` (`#[clock] fn`, l1b-own-clock-field) | own clock changes | cycles |
2. **Reactions.** `#[on(self.input)] fn name(&mut self, req: &InputRequest<V>)` runs for every delivery of
   `input` (a state input on net change, an event input per occurrence, a clock on a change);
   `#[on(self.input.filter..)]` only for deliveries the fixed filter matches; `#[on(self.uev)]` names a `Trigger`
   field and runs when its armed filter matches. At most one unfiltered reaction per input, exactly one reaction per
   `Trigger`. Bus-master access through the second parameter `bus: &mut dyn Bus`, as today.
3. **The request.** `InputRequest<V> { at, n, value }`, one request kind for every reaction (as `Request` for
   registers). `V` is what matched: `Ticks` for cycle filters, `SimTime` for time filters, the delivered value for
   ports. Design rule (human 2026-10-28): a type carrying one main value implements `From<Wrapper<V>> for V` plus an
   accessor, never `Deref`; so `InputRequest<V>` converts into its matched value (`let v: V = req.into();`, or
   `req.value()`), and `at`/`n` stay named fields.
4. **Static filters** in the attribute are written with `self.`, evaluated once at build, constant arguments only;
   the macro refuses a run-time value with "use a Trigger".
5. **Triggers.** A `Trigger` is a field: a named reaction whose filter is model state, set at run time.
   ```rust
   uev: Trigger,                                                 // field
   self.uev.arm(self.kernel_clock.at(cycle));                    // set or replace
   if self.tx.arm_if_disarmed(self.kernel_clock.after(bits)) {}  // true if it armed (as HashSet::insert)
   self.uev.cancel();  self.uev.is_armed();
   #[on(self.uev)] fn overflow(&mut self, req: &InputRequest<Ticks>) { .. }
   ```
   A `Trigger` is needed where the filter changes at run time or one input has several reactions (USART: two on
   `kernel_clock` after L4). A filter without `take` matches once for `at`/`after`, forever for `every`; `take(c)`
   ends it after `c` matches (the remaining count is trigger state, in snapshots). Arrays `[Trigger; N]` hand the
   element in the request. `deadline()` comes only with its first user.
6. **Declarative rule (inventory follow-up, H1).** A filter is data: `serde` + `PartialEq`, model state, written by
   a handler, read by the framework only after the handler. No closures, no predicates over model state. A filter
   is either solved ahead (the framework computes the next match in closed form and keeps one entry per line) or
   checked once per delivery; never per cycle.

## 3. Filters
| form | on | meaning | solved |
|---|---|---|---|
| `x.at(k)` | clock (`Ticks`), time (`SimTime`) | the instant the input reaches `k` | ahead |
| `x.after(d)` | clock (`Ticks`), time (`SimDuration`) | `at(now + d)`, resolved when armed (formerly `start_after`) | ahead |
| `x.from(k).every(n)`, `x.every(n)` | clock, time | `k`, `k + n`, `k + 2n`, ...; `every(n)` alone anchors at 0; `from` is absolute | ahead |
| `.take(c)` | any of the above | at most `c` matches | ahead |
| `x.rising()` (falling, changed) | `Level` ports | a value edge | ahead against the producer's description (§4), else on delivery |
| `x.equals(v)`, thresholds | value ports | a delivered value | ahead against a description, else on delivery |
- Units are type-checked by the filter trait each input type implements: cycle filters only on clocks (external or
  internal), time filters only on the system input, value filters only on ports of a matching kind.
- A deadline the input has already reached is due at once (today's rule); `from(k)` with `k` in the past matches
  first at the first `k + i·n` after now.
- Clock semantics are unchanged from the removed `ClockTimer`: armed cycles are kept per line sorted by cycle, never
  converted; rescaled on frequency change, frozen while the clock is off; a match due exactly at a change instant
  fires with its old expiry (builder-and-ports.md "Clocks" 5).
- Value filters are not part of A-lazy-timers: they come as a separate item before the first EXTI-like model (H3).
  Until then a port reaction filters with an `if` (TIM, USART reset: `if self.reset.get().is_asserted()`).

## 4. Time functions and output descriptions
1. **Time-dependent state is a description, not a value.** The model keeps time-dependent state in cycles of one
   clock (`uif_at: Option<Ticks>`) and builds the description of its future on demand from that state plus the
   current clock input (`fn uif(&self) -> Rising<bool>`, built with `When::cycle(&self.kernel_clock.get(), at)`);
   it never stores a description or counter holding a `Clock` copy, which would keep a stale time base after a
   clock change (human 2026-10-30 l2-clock-copy (a)). It evaluates the description where it is needed: register
   reads at `req.at` (`self.uif().at(t)`), other handlers at their request time. Rule: an evaluation at t
   counts every change due **at or before** t as happened, so the result at t does not depend on what else runs at
   t. A signal delivered at t (a clock or gate change from another model, an input) takes effect at the end of the
   instant (builder-and-ports.md "Clocks" 5), so an access at exactly t still sees the old value and one at
   t + 1 ps the new one (human 2026-10-27, A-clock-machine-tests finding 1).
   Exception (human 2026-10-30 gpio-clock-copy (a)): GPIO keeps the port clock as of the last clock change (`seen`) and, on a
   change, pins it (`pinned`) until the next write, because the GPIO-042-drive-timing lag counts on the clock of the write and a
   cycle-valued state would cost a division per write. The copy is set only in the clock-change reaction, never per write.
2. **The closed set.** `sim-periph` provides the description types, all in cycles of one clock (they carry its net
   id) or in root time, serde, `PartialEq`, constant-time `at(t)` and `next_change_after(t)`:
   | description | shape | users | built |
   |---|---|---|---|
   | `Constant(v)` | never changes; `From<T>` | every state-only output | L1a |
   | `Step { at, to }` (types `Rising`/`Falling` for `bool`/`Level`) | one change at cycle `at` | sticky flags (UIF, CCxIF, IDLE, RTOF), BUSY end, latencies | L1a |
   | `Periodic { period, phase }` | an event output occurring at `phase + i·period`: `#[output] fn trgo(&self) -> Periodic<Strobe>` (N5) | TIM TRGO, repetition counter | with its first user |
   | `Waveform { period, phase, pattern }` | a level repeating `pattern` (runs of cycles) | TIM PWM onto a GPIO pin, with pin.md `Drive::Waveform` (N4) | with its first user |
   Combinators keep the set closed by type: `map` with a function of the value (on `Rising`/`Falling` it returns a `Step<U>`; a `Rising<bool>` becomes a `Step<Level>`), `when(bool)` (a constant enable),
   `or` of `Rising` steps (the earliest) and `and` of `Falling` steps; a combination that leaves the set (a
   `Rising` combined with a `Falling`, a step after a periodic shape) does not type-check. A periodic counter (closed-form value, wraps and next wrap) would produce the steps for later users
   (LPTIM, RTC wake-up, watchdogs); TIM has its own cycle arithmetic and `PeriodicCounter` was removed (§8 L3). Lazy state is kept in cycles of one clock (a time derived from a past epoch is wrong after a clock
   change).
3. **Outputs return descriptions and take no time.**
   ```rust
   #[output]
   fn irq(&self) -> Rising<Level> {                 // no OutputRequest: the output cannot compute "now"
       self.uif().when(self.regs.dier().uie()).map(Level::from)
   }
   // in the handler that clears UIF at t (a #[write] of SR), cycle-valued state only:
   self.uif_at = self.counter.overflow_cycle();
   ```
   The value now and every later change come from the same object; the register read of UIF evaluates the same
   field. A description changes only when model state changes, which happens only in a handler, after which the
   framework already evaluates the touched slot's consumed outputs (A-lazy-reconcile). A new description that
   differs from the delivered one is a description change (compare of a few words); the value seen by consumers
   changes only where the description says. The port kind of an `#[output]` is `<Ret as OutputValue>::Kind`,
   derived from the return type and not read from its syntax, so a description under another name (a type alias)
   works (human 2026-10-29 l1a-alias-kind (a)).
4. **Inputs carry their net.** A clock value (`Clock`, read with `.get()`) carries the id of its clock net, set by
   the framework on every delivery and stable for the machine's lifetime. The id belongs to the net, not to a line:
   both lines of a net (the producer's own line and the machine's line, clock-one-source.md §1) stamp the same id,
   and `ClockLine::adopt` compares the time base only, not the id (Q2). The own clock (`self.hclk()`)
   carries the id of its own line; filters store a `ClockRef`, the id stays on the value (l1b-clock-ref (b)); `self.sys.time` the id of root time. Descriptions and filters take the id from
   the value: no attribute, and a model may choose its counting clock at run time (LPTIM clock select).
5. **The framework derives deliveries from descriptions.** After a handler on a slot (touched slots only), the
   framework evaluates that slot's consumed outputs into descriptions. For each consumer it either solves the
   consumer's filter against the description (`rising`, `equals`, `every` on a `Periodic`: arithmetic, as filters
   on clocks) or, for an unfiltered state consumer, places the next change on the description's line under the
   framework tag (announcement entries share the line queue and its ids, Q4 b) and delivers the known value there:
   no model code runs, nothing is re-evaluated. An unconsumed output is never evaluated; a `Constant` costs nothing
   between handlers. The model never states who observes it and never queries its wiring. Consumers: wired inputs
   and nets; the `PeripheralHarness` treats all outputs as consumed; views (clock-tree view, debugger) evaluate on
   demand. Outputs feeding nets deliver at the change instant in the commit phase (external-interfaces.md §1b).
   Built in L2 for unfiltered consumers (filtered ones come with the value-filter item, H3): `OutputValue::next(t)`
   gives the next change in cycle form, `(When, value)`; the framework keeps the value in the output's buffer and
   the point in a per-port record, compares both after each collect and touches the line only on a difference.
   Pay for what you use: the generated `Model::DESCRIBED` (an `#[output]` value type with
   `OutputValue::CHANGES`) selects the collect at compile time, so a model without descriptions allocates no record,
   records nothing and places nothing (s2/s3 callgrind: the shared collect cost +0.3..1.3 % per row); the line is found from the point's
   net id among the model's clock inputs (`visit_clocks`) and own clocks (an own clock that drives no net carries a
   model-local id), root time for `When::Time`; a point on an unconnected input (`NetId::NONE`) is never placed.
   The entry is a framework-owned `at(k)` placed by the same code as a trigger's match under
   `LineEntry::output(port)` with rank `(slot, 1 << 31 | port)` (after the slot's triggers); at the pop the stored
   value becomes the output's pending change and the slot is booked, no `#[output]` method runs. The delivery
   counts as an evaluation at its instant (`Signals::at`, for the plain-register check of §7).
6. **Triggers remain for actions and for shapes outside the set** (case 5; N2 (a)). A UART frame start stays one
   event per character on a connected line; the USART receive/transmit stages stay trigger reactions. Where a
   description would need a shape the set lacks (a preload taking effect at the next wrap, the second edge of a
   one-pulse output), the model arms a `Trigger` at that cycle and publishes the new description in its reaction:
   one handler per firmware write. A `Then` description (a shape followed by another from cycle k) is added only if
   a profile shows the fallback costs.
7. **Register rules.** Fields that the hardware changes over time (UIF, CEN in one-pulse mode, IDLE, RTOF, BUSY)
   are descriptions, never plain storage: they are read in `#[read]` through `at(req.at)` and replaced through
   `#[write]` (register-dsl.md "never plain").
8. **Clock changes.** A description in cycles of a clock is kept on that clock's line like a trigger: a frequency
   change rescales it, off freezes it, no model code runs and nothing is republished. A model that switches its
   counting clock (LPTIM select) republishes in the handler that switches.
9. **Snapshots.** Descriptions are built from model state (cycle-valued fields; triggers with their net id, cycles,
   `take` counts); the scheduled deliveries are re-derived by evaluating the consumed outputs at the restore
   instant and placed after the triggers on clock lines (`rearm`), strictly after that instant. A reinitialization
   needs nothing special: the next collect compares the new description and takes the placed change out.

## 5. Why descriptions and not `Until` announcements (decided, N1 (B))
(A), the first rev 3 draft: `#[output] fn x(&self, &OutputRequest) -> Until<T>`, the value at `req.at` plus the
cycle of the next change; the framework re-evaluates the output there. (B) is §4.
| | (A) `Until` + announcements | (B) descriptions |
|---|---|---|
| TIM UIF/update irq, upd_dma | `Until` at next wrap | `Rising` (sticky until a handler) |
| TIM TRGO (update), repetition counter | `Until` per update | `Periodic`, RCR folded into the period |
| TIM CCx flags / PWM / center-aligned | `Until` per edge: two re-evaluations per period | `Rising` / `Waveform`: none per period |
| TIM one-pulse | `Until` per edge | CEN `Falling`; OCxREF second edge: fallback `Trigger` |
| TIM ARR/PSC preload, RCR reload at next update | inside the closed form | fallback `Trigger` at that wrap (once per preload write) |
| USART IDLE, RTO, BUSY | `Until` | `Rising`, `Rising`, `Falling` |
| GPDMA | actions (beats, deferred writers) | same: no time-dependent output |
| RCC latencies (out of scope) | `Until` on clock outputs (needs the quiet-point path, S3) | `Step` of `Option<Freq>`, same S3 need |
| SysTick | COUNTFLAG on read; exception pend is a core-internal action | same (`Trigger`) |
| hot path per change | a dynamic call into the model's output method plus the compare | a few-word compare and a value copy, no model call; filtered consumers solved ahead |
| correctness of value vs schedule | computed separately: too-early, too-late and missing announcements need a debug check | one source: outputs get no time and return only the future, register reads evaluate the same field |
| clock changes | announcements kept on the line in cycles | descriptions kept on the line in cycles; nothing republished |
The fallbacks of (B) are handler calls once per firmware write, never per period, and a shape outside the set is a
compile error, visible in review instead of a silent cost.

## 6. Determinism rules
- A filter's or description's next match depends only on its data and the input's time base: no host state, no
  closures; `every` computes the i-th match as `k + i·n`, never by accumulation.
- Net ids are assigned at build in wiring order, so the same machine description gives the same ids; they are in
  snapshots and stable for the machine's lifetime.
- Equal deadlines on one line (and against root-time triggers) match in rank order (slot, then trigger index;
  human 2026-10-29 l1b-equal-instant-restore (1)), whatever order the matches were placed in. A description-derived state delivery is a net change of its instant (builder-and-ports.md "Instant
  semantics and nets"), so its order against reactions at the same instant does not change any value.
- Event occurrences derived from a `Periodic` description follow the existing delivery order (`Output` fields
  first, then `#[output]` methods in method order).
- Filters checked on delivery cost one compare per delivered change and see the settled value of the instant.
- Halted debug state freezes time (builder-and-ports.md "Debug probe"): no trigger matches and no description
  changes while halted; probe wakeups (`wake_at`) are probe events, not triggers.
- Split runs and snapshot/restore at any instant give the same matches and deliveries (L1 and L2 tests).

## 7. Invariants not enforced by types
This design adds no debug check and no checking mode (coding-guidelines.md "Invariants by structure"). Rev 2's
announcement check (point 7) is gone: an output cannot return a value that disagrees with its future, because it
returns only the future. The closed forms themselves are checked from outside by the L3 and split-run tests (a
wrong `at` is a wrong closed form, as a wrong counter value is today). `CpuClock`'s epoch `debug_assert` goes in
L1a: the cache is keyed by epoch and `time_at` returns `None` on a mismatch (debug-check sweep F5). Exceptions that
remain, outside this item:
- **Plain-register staleness check** (`Instance::check` comparing `#[output]` values with the model before an
  instant; builder-and-ports.md "Plain registers"). Why no type carries it yet: a fast path may store into register
  storage without a handler. Removed in A-memory-access (step M3, at the latest M7) once every register store goes
  through the model (human 2026-10-28, N3 (b)).
  `Signals::at` (the instant of the last collect) belongs to this exception and goes with it (A-memory-access M3..M7).
- **Own-line check of clock-one-source.md §9 F3** (own lines compared with their methods outside handlers). Owned
  by clock-one-source; this item neither adds nor removes it. The same structural argument (the line is derived
  from the method at the quiet point) should remove it; to be decided with that design, not here.

## 8. Steps (A-lazy-timers L1-L4, sizes in changed lines, ~45 % tests)
Order: after A-api-cleanup steps 2 and 3 (lazy-timers-scope Q4). Each step behavior-identical; protected L3 tests
unchanged; protected UI goldens and protected tests that named `#[timer]`/`ClockTimer` (removed) change only as a mechanical
patch the human approves.
- **L1a (~700): descriptions.** `Constant`, `Step` (`Rising`/`Falling`) with `at`, `next_change_after`, the
  combinators of §4.2 and their type rules (`Periodic` and `Waveform` keep their slots, built with their first
  users); the macro accepting `#[output] fn x(&self) -> T | Description<T>` (no time parameter);
  the net id on `Clock` (stamped per line, serde, excluded from `adopt`'s compare);
  the `CpuClock` cycle-time cache keyed by epoch (`time_at` returns `None` on a mismatch) and the `debug_assert` of
  cpu_clock.rs `time_at` removed. Tests: property tests of every description against a
  naive per-cycle model, UI compile tests for the refused combinations.
- **L1b (~900, mostly mechanical): inputs and triggers.** Own clocks as `#[clock] fn` returning `Clock`
  (l1b-own-clock-field; time base in `sys: Sys<Self>`, l1b-own-clock-home (a)), accessor visibility from the method,
  cross-crate ports `pub`; `self.sys.time`; the filter trait with `at`, `after`, `from`, `every`, `take`;
  `InputRequest<V>` with `From<InputRequest<V>> for V`; `Trigger` and `#[on(..)]` replacing `Timer`, `ClockTimer`
  (own clocks in cut 2, `ClockTimer` removed), `#[timer]` and `#[input]` in `sim-periph`, the macro
  and every model (TIM, USART, GPDMA, GPIO, RCC, core SysTick, ResetController, test models). Split-run tests for
  `every`/`take`.
- **L2 (~550, opus + design review): description delivery.** Per consumed output: place the next change in the
  line queue under the framework tag and deliver the known value (filtered consumers come with the value-filter
  item, H3; L2-Q8); rebuild after restore; harness support (the log records derived changes at their instants);
  synthetic test model; perf `s2`, `s3_timer`, `s3_multitimer`, `s4_startup` within noise. No debug check (§7).
- **L3 (built; TIM).** A `Counter` of kernel cycles (`tim/counter.rs`: `CNT`, the prescaler counter, `PSC_buf`, `ARR_act`, `CNT_EN`) run to an
  instant in closed form by its own u64 cycle arithmetic (replaces the per-overflow loop and the `uev_timer`; a
  version through `PeriodicCounter` built on demand measured +2.2 to +2.9 % Ir on the timer perf rows from three clock
  conversions per settle, the arithmetic version +0.7 to +1.4 %, so `PeriodicCounter` was removed, human 2026-10-30
  `l3-periodic-counter-2`): the first overflow on the way restarts the counter and takes the preload registers, the
  later ones are whole periods. UIF and the DMA request are `Rising` descriptions built on demand: high already (the
  `SR.UIF` storage bit and `dma`, as of the last handler) or rising at the next overflow with `UDIS` = 0; `irq` and
  `upd_dma` return them. A start of `CR1.CEN` anchors the counter at its cycle (one cycle after the write) with no
  trigger; the stop edge (`cen_timer`) and the follow of `ARR` with `ARPE` = 0 (`arr_timer`) stay fallback `Trigger`s,
  one handler per firmware write (human 2026-10-30 l3-cen-arr (a): a mid-period change is not a step of one
  periodic counter). `PSC` and `ARR` with `ARPE` = 1 need no trigger: the first overflow takes them in. Every write
  that changes what an overflow does (`CR1`, `PSC`, `ARR`, `DIER`, `CNT`, `SR`, `EGR`, the acknowledge) settles the
  counter first. A free-running TIM with UIE = 0 over 10^6 wraps costs 0 events.
- **L4 (~600): USART IDLE, RTO, BUSY.** `idle`, `rtof` as `Rising`, `busy` as `Falling`, built from fields in kernel cycles,
  read in `isr_value`; `idle_timer` and `rto_timer` disappear; `irq` and `rx_dma` return descriptions.
Total L1-L4 ~3.45k. A "one line per net" study (inventory D3) may follow L2, only on evidence from L1/L2.

## 9. Migration notes
- **TIM (L3).** Before (replaced by `Trigger`s in L1b): three `ClockTimer`s on `kernel_clock` with `#[timer]` methods that call `advance`/`rearm`.
  After: the cycle-valued `Counter`, run on demand by its own cycle arithmetic (never stored with a `Clock`);
  `uif()` is `Rising` at `When::ALWAYS` while the `SR.UIF` storage bit (the flag as of the last handler) is set, else at the
  next overflow (`Never` with `UDIS` = 1 or a stopped counter); `SR` reads add the update events since the last
  handler, and the write of `SR` settles first (rc_w0 on the settled flag; the storage keeps one source, the settled
  bit, not a second copy: human 2026-10-30 `l3-uif-mechanism`: UIF stored as of the last handler, update events added on read, a write settles first). The DMA request likewise (`dma`, rising at the next overflow while
  `UDE` = 1), ended by `upd_dma_ack`; TIM-061-dma-ack-lower (an acknowledge in the update's instant) compares the ack instant with
  the instant of the last update event, kept when it is the current kernel cycle (`dma_req_at`; an update settled in
  an earlier cycle is not the acknowledged one, so no instant of an old time base is ever compared). CEN: start
  anchored at its cycle, stop by `cen_timer`. ARR with ARPE = 0: `arr_timer` one cycle after the write. `reset` and
  `upd_dma_ack` are `#[on(self.reset)]` and `#[on(self.upd_dma_ack)]` (the `if` on the reset value stays until the
  value-filter item). Stubbed v1 features (one-pulse, CCx, TRGO, RCR) map as in §5 when they are built.
- **USART (L4).** IDLE: a `Rising` at one idle frame after the last stop bit, in kernel cycles, set in the receive
  handler and replaced by `Constant(false)` on IDLECF. RTO: a `Rising` at the stored start (`rto`) plus `RTOR.RTO`
  bit times while RTOEN. BUSY: a `Falling` at the end of the character, set when the start bit is validated
  (USART-076-busy-flag). A clock change ends a character in flight as today (`#[on(self.kernel_clock)]`, USART-127-clock-change-tx-char..USART-141-clock-off-rx);
  the stored cycles rescale with the line. `tx_timer` and `rx_timer` stay, as `Trigger`s on `kernel_clock`: the
  stage FSMs are actions (case 5); TXE/TC/RXNE stay event-driven.
- **Others in L1b only (renames, no laziness change):** GPDMA, GPIO, RCC (its latency triggers count on `self.hclk()`,
  `self.pclk1()`, `self.pclk2()`, `#[output] #[clock]` methods, instead of `#[clock(hclk)]`; built in cut 2), core SysTick, ResetController (`Trigger` on
  `self.sys.time`).
- The laziness checklist in the skills becomes: "time-dependent state is a description; outputs return
  descriptions; triggers only for actions and shapes outside the set".

## 10. Effect (estimates)
| Model | Today | After L1-L4 |
|---|---|---|
| TIM, interrupt/DMA enabled | one event per overflow | one delivery per overflow that changes the line (a set flag stays set until the handler) |
| TIM free-running, UIE = 0, or `irq`/DMA unwired | one event per overflow | none |
| USART, IDLEIE/RTOIE off, polled | an IDLE and an RTO event per idle gap | none |
| USART, polled TX / RX | 1-2 events per character | unchanged (stage FSMs stay actions) |
| RCC | latency timers | unchanged (out of scope) |
| SysTick/DWT | already lazy | unchanged |
In the U585 SoC every interrupt and DMA line is wired, so gains come from disabled enables and unwired outputs.

## 11. Explicitly out
- RCC laziness (latencies as steps on clock outputs): after the PLL work; needs the clock-output path at the quiet
  point (plan S3). Former step L5 dropped.
- USART receive and transmit (`rx_timer`, `tx_timer`, lazy TXE/TC/RXNE, ~+1500 lines, high risk): stay actions.
- Value filters on ports (`rising`, `equals`, static and in triggers): separate item before the first EXTI-like
  model.
- `Periodic` and `Waveform` descriptions: with their first users (TIM TRGO; TIM PWM onto a GPIO pin with pin.md
  `Drive::Waveform`). A `Then` description: only on a profile.
- A model user of descriptions in root time (`When::Time`, delivered since L2: L2-Q5); one line per net (a study after L2, only on evidence).
- Future-timestamped emits: decision deferred to v2 (human 2026-10-25). Models never query their wiring.
