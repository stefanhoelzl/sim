# Interceptors and lazy transfers

Crates: `sim`, `sim-engine`, `sim-model-cortex-m`
Read first: [memory](memory.md), [masters](masters.md)

A master with lazy state, such as a DMA, moves its units only where something could notice. It stands in the way of the
accesses to what it hasn't written or read yet: it's an interceptor, which sets ranges at run time, and before an access
to one the bus calls its catch-up, which brings it up to that instant. The master describes each transfer once, and the
framework decides whether it runs lazily, counts the units due, and moves the bytes of a copy. So a transfer between
plain bytes costs little more than the copy, and nobody can tell it from an eager one.

```text
 an access at s ──► its page marked? ──no──► the target
                          │ yes
                          ▼
        the walk: each interceptor of the chip's order with a range that the access meets
                          │ catch-up, as far as the turn says ──► Transfers: the units due ──► Bytes
                          ▼
                     the target: its bytes, or its callback
```

## Concepts
- **Interceptor** (`Interceptor`): an entry of `Chip::INTERCEPTORS`, a master's target and its catch-up.
- **Range** (`AddressRange`): addresses and the directions, reads, writes, or both, whose accesses call the interceptor.
- **Catch-up**: the interceptor's function, which does everything due at or before an instant, over the chip's `Bytes`.
- **Walk**: the bus's pass over the interceptors before an access on a marked page.
- **Turn**: what has acted at the latest instant, from which the bus tells how far a catch-up goes.
- **Lazy** and **eager**: a lazy transfer's units move at a catch-up; the bus makes each access of an eager one at its
  unit's instant ([masters](masters.md)).
- **Plan** (`TransferPlan`): a transfer as its master describes it at its start, to its `Transfers`.

## How it works
### The catch-ups
`Chip::INTERCEPTORS` lists the masters with lazy state in the order in which an access meets them. Each `Interceptor`
names its master's target and its catch-up. Through its views the master sets ranges at run time (`View::intercept`,
`View::release`), for reads, writes, or both: a DMA's output is a range of both, its input one of writes. The bus calls
a catch-up only while its master has a range.

| The bus calls the catch-up | How far |
|---|---|
| before an access to one of its ranges: the walk | through the access's instant for the core and host code; the turn for a master |
| before a callback of the master's target, but not while its own wake-up runs | the same |
| before a reaction of the master, but not while its own wake-up runs | the turn |
| before its wake-up | through the wake-up's instant |
| where `Bus::wake` and `CortexM::run_until` return to host code (`Bus::settle`) | through the instant reached |

- **The walk.** An access on a marked page ([route](route.md#a-buss-own-table)) calls, before its target's leaf, each
  interceptor of the list with a range that its bytes and its direction meet. A split access walks once per transfer. A
  page of no window walks too, and then faults.
- **How far,** where it isn't plain, is [the turn](#the-turn).
- **Wake-ups first.** Where the target's leaf wakes what's due before the access
  ([agenda](agenda.md#the-check-on-the-callback-path)), the walk comes after those wake-ups, so that a master woken at
  an earlier instant sees no unit from after it.
- **Never in its own wake-up.** While a master's wake-up runs, nothing calls its catch-up, neither its own transfers nor
  a reaction: the bus caught it up before, and it may be in the middle of a unit.
- **`Bytes`** is what a catch-up reaches of the chip beside the state: the plain bytes by address, by the chip type's
  route and the description as constant data. It runs no callback and calls no interceptor, so no walk nests. It answers
  a bus fault where a callback of the direction runs or no bytes are. The bus notes the hull of what a catch-up stored,
  for the translated code ([code in an output](#code-in-an-output)).
- **Its own next wake-up** bounds a catch-up: it goes no further than 1 ps before the master's slot, which an access can
  pass in a run that goes on. So what the master does there, such as a flag, comes before every later unit. The wake-up
  empties the slot before its own catch-up, which has no such bound.
- **The generated code** serves an access itself only below the ranges, by a limit that it reads from the context
  ([access site](access-site.md#the-limits-of-a-chip-that-lists-an-interceptor)); every other access takes the helper,
  and on a marked page the walk. A set of a range ends the core's run, so that it holds from the core's next
  instruction.

### The turn
What acts at an instant must not see a unit of a lazy master that an eager one would move after it. At one instant the
models wake first, then the masters in the list's order, then the core ([masters](masters.md#a-masters-wake-up)). So
while an interceptor has a range, the agenda keeps **the turn**: the latest instant at which something woke or an access
came, and the last slot that woke at it, or that all have. A catch-up for something that acts at `s` goes:
- **through `s`** where the lazy master has had its turn at `s`: a slot at or past its own woke at `s`, or an access of
  the core or of host code came at `s`;
- **up to 1 ps before `s`** else;
- **no further than 1 ps before the master's own slot,** in either case ([the catch-ups](#the-catch-ups)).

Each wake-up marks its slot, before it runs. An access of the core or of host code marks its instant complete before
anything that may look: before its walk, on the general path after the wake-ups, before a delivery, and where it ends
the run. The loop of wake-ups asks at each round whether a range stands, since the round before, a model's too, may have
set the first.

### Lazy transfers
A master needs no catch-up of its own: it describes each transfer once, at its start, to its `Transfers`, whose
`catch_up` is the interceptor's.

```text
 a channel starts ──► Transfers::start(TransferPlan) ──► a pace, plain bytes, no conflict? ──► no: eager, the master's
                                                                │ yes: the ranges are set
 the bus calls the catch-up ──► the units due by the pace's edges ──► a copy: Bytes::copy
                                                                 └──► else: the master's transform, "units k to n"
```

- **The plan** names the ranges of the inputs and the outputs, the units, and their **pace**, a clock whose edge k is
  the instant of unit k. The clock counts exactly, so a unit is due at its own edge also where the edges don't lie on
  whole picoseconds.
- **Plain bytes** (`Place::plain`): a range lies in the bytes of one target that no model, no master, and no connection
  has, and that has no callback. An input may lie in a target whose only callbacks are of writes, a flash; its range is
  then all of the target's bytes, since such a callback may change any of them. No range of an interceptor stands where
  the transfer's own accesses would meet it.
- **A conflict:** two transfers of one master, one of which writes a byte that the other reaches, run eagerly, since
  only the master knows their order at an instant. The start of the second makes a lazy first one eager from there, its
  ranges released and its count kept for `Transfers::end`. The widened range of a flash's input is the one compared.
- **The registers** of a lazy transfer stand at its start, and a read adds `Transfers::moved`. The master's wake-ups are
  those of the units that set a flag, and the last one's.
- **Everywhere else eager:** on a chip that doesn't list the master, and through a view of a model's test, `start`
  answers that the transfer is eager.

### Code in an output
A catch-up stores with no access that the engine tests, so code translated from a range that a master writes late needs
rules of its own. They hold for every range of an interceptor whose reads call, a DMA's output:
1. **A set of the range discards** the code translated from it: `View::intercept` notes the range, and
   `TrackedBus::wake`, before the next run, tests it against the code as it does a store.
2. **A fetch from such a range** ends the run before any more code runs (`Code::met`): the translator reads ahead with
   no instant, so the bytes may be from before a unit that's due. The next `TrackedBus::wake` first catches the masters
   up, and discards the code where a catch-up stored into it. A fault of the fetch raises nothing (`Engine::unfetched`),
   since it may come of the same old bytes: the next run fetches again, and raises a fault that stands.
3. **While the cache holds such code, a run is one instruction long.** Before each, `TrackedBus::wake` does the same, so
   the translator reads an instruction from the bytes at its instant. This lasts until no range of an interceptor stands
   or a change discards the code; the transfer stays lazy.

`Code` holds whether a translation met such a range and whether the cache holds code of one, and a chip that lists no
interceptor asks at no fetch. The cold copy of an instruction under way still runs to the instruction's end: its bytes
are those of the block's translation, since every unit due at its instant moved before it.

## Guarantees
- A chip makes the same observations with its transfers lazy and with every one eager: values read, bytes, lines,
  instants, and cycles, but for the [limits](#limits). `sim`'s `interceptors::cells` lists who acts at an instant, what
  it does, and when, and compares each combination; `sim-model-cortex-m`'s `interceptors` does it for a core's
  translated code.
- An access to a range, by the core, host code, or another master, first calls the interceptors of that range, in the
  chip's order.
- A chip that lists no interceptor compiles to no part of this.
- A set, a release, a walk, and a catch-up allocate nothing once warm.

## Invariants not enforced by types
- **`intercept-has-an-interceptor`** (`sim` memory/view.rs, `View::intercept`): only a view of an interceptor's target
  sets a range, and one of at least a byte. No type carries it: every operation gets a `View`. Exit: a debug assertion;
  a release build adds nothing, so a lazy master that its chip doesn't list leaves stale bytes. Tests:
  `an_empty_range_panics`, `a_range_of_a_master_with_no_interceptor_panics`, `a_range_of_a_view_with_no_agenda_panics`,
  `a_table_takes_a_range_of_an_interceptor_alone`.
- **`catch-up-is-exact`** (the author of an `Interceptor`): the catch-up sets no output, and changes no byte but those
  of what's due; it moves nothing of a transfer that a callback or a reaction stopped; the master sets a range when no
  unit is due, does a lazy transfer's end where its last unit would go, and answers a register's read from its state,
  never from the instant. No type carries it: the catch-up gets the state. Exit: a unit too many, or one seen too early
  or too late. Tests: `sim`'s `interceptors::cells`, lazy against eager.
- **`ranges-in-plain-bytes`** (the author of an `Interceptor`): no function of the chip sees the bytes that a master
  moves late but through an access, as a model sees those of its own target. No type carries it: a view holds its
  target's bytes. Exit: a function that sees a unit too late. No test finds a breach from outside; the copier of `sim`'s
  `interceptors::cells` is eager where its output lies in such a target.
- **`no-lazy-beside-a-conflict`** (the author of an `Interceptor`): two transfers of one master whose order at an
  instant shows both run eagerly, as do two lazy masters' where their ranges overlap. `Transfers` finds both by the
  plans; a conflict through the master's own registers, or through another model's function, stays the master's to find,
  and so does every one of a master without `Transfers`. No type carries it: the order is the master's own. Exit: a unit
  on the wrong side of the other's. Tests: `sim`'s `interceptors::cells`, the second channel and the second copier, and
  `interceptors::plans`.
- **`plan-in-bounds`** (`sim` memory/transfers.rs, `Running::of` and `Transfers::bit`): a master names one of its
  channels, and a plan has at most 4 ranges. No type carries it: both are values. Exit: a panic, in a release build too.
  Tests: `sim`'s `interceptors::plans`, each function with a channel past the last, and a plan of five ranges.
- **`transform-in-its-ranges`** (the author of a transform; `sim` memory/transfers.rs, `Transfers::catch_up`): the
  ranges of a plan hold every byte that its units reach, and the transform reads and writes inside them, in the units'
  order. No type carries it: the transform gets the chip's bytes. Exit: a panic where a byte isn't plain; else a unit
  that something sees too early or too late. Tests: `a_transform_that_faults_panics`; the 2D unit of `sim-model-bench`'s
  `dma_lazy`. One plan leaves bytes out: that of the 2D unit's eager operation whose lines go backwards, which holds
  none below the first pixel. Nothing shows it, since the unit comes last at an instant, after the catch-up before the
  master's wake-up.
- **`eager-ones-are-described`** (the author of a master with `Transfers`): the master starts and ends each eager
  transfer there too, before the instant of its first access, with what a wake-up reads besides, such as a list's next
  descriptor, among its inputs. No type carries it: the bus makes a master's transfers without a plan. Exit: a lazy unit
  of the same instant moves before the access. Tests: `dma_lazy`'s cases of a list's next descriptor and of its status
  word.
- **`pick-up-after-start`** (the same): after a start the master goes on eagerly with each channel that the start made
  eager, from the count of `Transfers::end`. Exit: a transfer stands still, or moves units twice. Tests: `dma_lazy`'s
  conflicts and seeds, and `sim`'s `interceptors::contend`.
- **`stop-ends-at-once`** (the same): a stop calls `Transfers::end` in the function that takes it. Exit: a unit too
  many. Tests: the stops of `interceptors::cells`, `a_stop_ends_a_lazy_block_at_once`.
- **`flags-in-wake-ups`** (the same): the master plans a wake-up at each unit that sets a flag, and sets it once. Exit:
  a flag late, lost, or twice. Tests: the C model's traces, `a_look_past_a_flag_s_wake_up_loses_no_flag`.
- **`moved-in-a-read`** (the same): a register read adds `Transfers::moved` to what stood at the start, and no unit is
  due at a start. Exit: a count that stands still, or a unit seen too late. Tests: the traces, `dma_lazy`'s seeds.

The limits in the generated code have invariants of their own ([access
site](access-site.md#invariants-not-enforced-by-types)), and so have the pages' marks
([route](route.md#invariants-not-enforced-by-types)).

## Limits
- A `Bus::fetch` has no instant and calls no interceptor; the translator's has the rules of [code in an
  output](#code-in-an-output).
- The transform sees one channel at a time, each up to the catch-up's instant, not the units of all channels in their
  order: two channels that share a buffer in the model can't be lazy together.
- `Transfers` believes the description: a target whose functions refuse or change an access that its ranges call plain
  would show a lazy unit too late.
- A buffer across two targets runs eagerly, and a 2D area is one range, the skipped bytes included.
- A `Bus::read` or `Bus::write` of host code that woke masters, and a `Translator::run` without a `CortexM`, catch
  nothing up after them: host code calls `Bus::wake` before it reads bytes by a view.
- Of two cores on one bus, the one behind sees the units that the bus moved for the one ahead.
- An interceptor is a master's, and it only lets an access pass. What a cache, an MPU, or a wait state needs isn't built
  ([planned](../planned/interceptors.md)).
- Code that runs in the output of a lazy transfer is slow, an entry of the generated code and a pass over the wake-ups
  per instruction; no firmware of the study has it (`specs/planned/dma/dma-report.md` at `70e57ea9b`).
- An exception's frame that starts a transfer doesn't end its run ([the agenda](agenda.md#limits)).
- A transfer that runs eagerly stays eager to its end, also where the one that it conflicted with is over.

## Decisions
- An interceptor's target is the target of a master, and a master has at most one, both checked at compile time. Why:
  the turn goes by the master's slot, and the bus calls one catch-up per master.
- A catch-up goes by the turn, not always through the instant. Why: a master listed before the lazy one, or a model,
  acts before its unit of the same instant.
- One interceptor list per chip in the order an access meets it, ranges set by value at run time, and one catch-up that
  the bus alone calls. Why: the order follows the hardware, a channel needn't know the others' ranges, and an author who
  must remember each moment of a catch-up forgets one.
- A target's ranges stay constants, and only interceptors set ranges at run time. Why: as data, the targets' ranges cost
  register code up to 9 % of its host cycles.
- An interceptor is a master's. Why: the turn is wrong for a lazy model that's no master, and no DMA needs one.
- A master describes its transfers, and the framework decides lazy or eager, counts the units due, and moves a copy's
  bytes. Why: how far a catch-up goes is then right in one place, also by a clock whose edges don't lie on whole
  picoseconds; it costs up to 1 % in the eager kernels and 2.7 % in the lazy ones over a catch-up of the master's own.
- The test for plain bytes is private to the bus. Why: only `Transfers` asks it.
- A lazy transfer's catch-up isn't skipped for a poll of a register that no unit changes. Why: `dmabench-2d-poll` holds
  its target with it.
- At most 64 channels a master, checked at compile time. Why: the channels are the bits of a word.
- Code fetched from a lazy transfer's output runs one instruction at a time while it stands, by the engine alone. Why:
  exact, with nothing for a master's author to write; turning the transfer eager asks a function of every author, who
  can get it wrong.
- A transfer runs lazily wherever it can, with no measure of when that pays. Why: about 85 % of firmware's DMA goes to
  or from a peripheral and is eager, so the cost of an eager unit is what counts for speed; a copy and a 2D operation
  gain by being lazy, and only one firmware of the study touches such a transfer's bytes while it runs
  (`specs/planned/dma/dma-report.md` at `70e57ea9b`).
- Whatever can't be exact lazily runs eagerly, and the bus refuses no transfer and no range. Why: eager is the
  reference, so it's always right.
- A transfer partly in plain bytes is eager as a whole. Why: no firmware of the study crosses from memory into registers
  in one transfer.
- A register's read answers from the master's state, not from the access's instant. Why: another master may read it at a
  unit's instant before that unit moves, and only the bus knows that order.
- The ranges have no limit in number. Why: the list grows, and allocates nothing once warm.
- `Interceptor` is public beside `Transfers`, which builds on it. Why: the catch-up is the same for every DMA, and the
  author of a model that differs can write its own.
