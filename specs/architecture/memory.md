# Memory: the bus, its targets, and the code tracking

Crates: `sim`, `sim-engine`, `sim-arch-armv8m`, `sim-model-cortex-m`, `sim-model-bench`
Read first: [route](route.md), [signals](signals.md), [translator](translator.md)

Every load, store, and fetch of the core takes one path: the core issues it, the bus of the chip leads it by its address
to a target of the chip's description, and the target answers. A chip is a type, its description constant data, so the
compiler builds each target's code into the access. RAM, flash, and a peripheral are models of one interface,
`MemoryView`. The bus owns the bytes that a model backs, in one region. It loads and stores them itself and runs the
model only for the ranges whose accesses need it, through a handle that records every byte the model stores. The
alignment rule and the split into transfers are the core's business, not the bus's. A bus has one owner, `TrackedBus`,
which keeps the code tracking beside it; a run borrows it with the core, so the cores of a chip use it in turns. The
translator knows no region, memory, or peripheral.

```text
 Core<I> (sim-engine)                                Bus<C> (sim), in TrackedBus<C> (sim-engine)
 load, store ──► I::align ──► Aligned(t) ──────────► Bus::read(t), Bus::write(t, v) ──► route
                    │ Split ──► Transfers: each t ──►┘                                    │
                    │ Refused ──► the architecture's fault                                ▼
                    │                                              leaf of target i: window check
                    │                                                                     │
                    │                         range::<M>(offset): a callback of its direction?
                    │                           ├─ yes ──► M::read, M::write (View of i's bytes)
                    │                           └─ no ───► the region's bytes at i's offset
                    ▼                                                                     │
 Code::touched(answer's Change)? ◄── value, Option<Change>, or BusFault ◄─────────────────┘
   │ yes: Code::changed: fresh key, every range empty; the instruction leaves by its exit
 translate ──► Fetching ──► Bus::fetch_held: the bytes, no model run ──► Code::widen(target)
 every return to Rust: the bus's key == the cache's? ──► no: flush
```

- **`Core<I>`**: `sim-engine`'s core, the architecture's value with its state. It has no way to the bus.
- **`TrackedBus<C>`**: `sim-engine`'s owner of a chip's bus, with the tracking of the code translated from it (`Code`).
- **`I::align`**: the architecture's alignment of an access, `Translate::align` ([The core's side](#the-cores-side)).
- **`Bus<C>`**: the chip's state, the region of every target's bytes, and the route ([The bus](#the-bus)).
- **route**: the page table of the chip's windows ([route](route.md)).
- **leaf**: the target's code for one kind of access, its constants built in ([A transfer at its
  target](#a-transfer-at-its-target)).
- **`Fetching`**: what the translator reads code through ([The fetch](#the-fetch)).
- **`Code::touched`**, **`Code::widen`**, **`Code::changed`**: the bus's code tracking ([Code
  tracking](#code-tracking)).

## Concepts
- **Chip** (`Chip`): a type naming the state struct that holds the models (`State`) and the description,
  `Chip::TARGETS`, with its connections, models, and masters ([signals](signals.md), [agenda](agenda.md)). `State` is
  a type of its own, so that a marker type describes a chip whose state is a `Ram` or a `Vec`, with no wrapper.
- **Target** (`Target<S>`): a window's base, the model's `Shape`, and the two functions of the state that reach the
  model, `read` and `write`, each with the `View` of the target's bytes. A chip writes each target as a literal.
- **Shape** (`Shape`): a model's constants as a target holds them, `SIZE`, `BACKED`, and `RANGES`; only `Shape::of`
  makes one, from the model's type.
- **Model** (`MemoryView`): the window's size `SIZE`, the bytes the bus holds for it from the window's start `BACKED`,
  its view, and the ranges whose accesses run it, `RANGES`, with its read and write callbacks.
- **Callback range** (`CallbackRange`): offsets of the window and, per direction, whether an access runs the model's
  callback. A byte of the view in no range with a callback of a direction is plain for that direction.
- **View** (`View`): the handle through which a callback reaches its target's bytes. It reads and changes them, never
  replaces them, and records the lowest and highest offset it stored.
- **Region**: one allocation of the bus holding every target's bytes, laid out in guest-address order with no gap; the
  layout (`All::LAYOUT`) is a constant of the chip's type.
- **Transfer** (`Transfer`): one naturally aligned access of 1, 2, or 4 bytes; `Transfer::new` makes none for an
  unaligned address. The bus takes nothing else.
- **Access** (`Access`): a transfer as its target sees it: the offset in its window, the width, and the instant it
  reaches the target, world time.
- **Byte lanes**: the byte at offset `k` of an access is the value's bits 8k to 8k + 7; a big-endian core swaps the
  bytes in its own load and store.
- **Bus fault** (`BusFault`): a route miss, an access past a view's bytes with no callback of its direction, or a
  callback's refusal.
- **Target id** (`TargetId`): a target by its index in the description, at most `MAX_TARGETS`, 512; only `sim` makes
  one, a constant of its leaf.
- **Change** (`Change`): what an access changed of a target's bytes: the target, and whether the bytes are the
  transfer's or the bus's record (`Bus::changed`), with the bit that the access ended the core's run
  ([agenda](agenda.md#the-early-end)).
- **Translated range**: per target, the hull of the bytes the translators fetched code from, kept beside the bus.
- **Code key** (`CodeKey`): the number of the code a bus holds; the translation cache keeps the key it translated for.

## How it works
### A chip as a type
`Chip::TARGETS` is constant data, checked by the compiler in the tree's `KEYS` of `All<C>`: at most `MAX_TARGETS`
targets; sorted by base, the windows apart; each base, `SIZE`, and `BACKED` a multiple of 4; `BACKED` at most `SIZE`;
each model's ranges sorted, apart, each start below its end, both multiples of 4, each end at most `SIZE`; every byte of
the window from `BACKED` on in a range. A description that breaks one doesn't compile (sim's `tests/compile`). So no
transfer crosses a window's end, a view's end, or a range's end, since a transfer lies in one word.

The chip type is a parameter of `Bus<C>`, `TrackedBus<C>`, `Translator<I, C>`, `CortexM<C>`, and the engine's access
helpers, and not of `Core<I>`. The engine itself, a private `Engine<I>`, stays one instance per architecture. It runs a
private `Running`, the borrows of the core's architecture's value and of a `Tracked<dyn Code>`, to which the
`Tracked<Bus<C>>` inside a `TrackedBus<C>` coerces, with its bus as the last field. `sim::memory::Code` is the bus's
fetch without the chip's type; it's sealed, and only `Bus` implements it. `Translator<I, C>` holds the engine and a
`PhantomData<fn(C) -> C>`, invariant in `C`, so the bus of another chip type doesn't compile in its `run`.

### The bus
`Bus::new` allocates the region zeroed, at the layout's size, so untouched pages cost nothing, and it builds no value of
the region's size on the stack. The region is a private field: only `Bus::new` and a clone make one, and it never moves
while the bus lives. Host code reaches a target's bytes through `Bus::view` and `Bus::view_mut` (the loader and the
tests write a chip's bytes there), and the state through `Bus::state` and `Bus::state_mut`. Two buses are equal where
their states, bytes, agenda slots, and `Bus::now` are; the windows are the type's.

### A transfer at its target
- **The route** leads the transfer to its target's leaf, whose base, shape, functions, id, and offset in the region are
  constants ([route](route.md#the-buss-own-routes)). The leaf makes the `Access`: the offset with no compare, since the
  page lies in the window (`page-in-window`, [route](route.md#invariants-not-enforced-by-types)), and by the address's low
  bits where the window is a power of two bytes at a multiple of it.
- **The view.** The leaf's view is the whole layout with the target's bytes at their constant offset, so that the offset
  folds into the load's address. A target that backs bytes compares the region's length, read in place, with the
  layout's size (`region-is-the-layout`); a target of none compares nothing.
- **The range scan.** `sim::memory::read` and `sim::memory::write` find the range that holds the offset by a scan of
  `M::RANGES`, a constant the compiler unrolls into compares with constants or folds away: a model of no range pays
  nothing, and a model of one range over its window folds the scan into the window's check. In a range with a callback
  of its direction, the callback runs with the range's index, the access, and the view; else the bus loads or stores the
  bytes through the view, a bus fault past them. Both functions are public, so a model's test makes one access exactly
  as the bus makes it, over `View::of`.
- **The callbacks.** A read callback answers the value, zero-extended; the bus doesn't store it into the bytes. A write
  callback writes through the view what it takes in, at the access or anywhere in its bytes, or nothing; the bus writes
  nothing for it. A callback runs once per access, before the bus reads or writes any byte of it. A register whose read
  the model computes or whose write it must see is a callback range; a store into a plain register runs no code of its
  model, which sees the store's bytes only when a callback reads them.
- **The values.** The bus masks them to the transfer's width both ways: the bits of a write before the callback, the
  value of a read after it.
- **The answer** (`answer_of`): none where the view recorded nothing; the transfer's `Change` with the record clear
  where the record is the transfer's bytes, a constant of the leaf; else the record, written to `Bus::changed` as
  addresses, since a record can end at 2^32, and the `Change` with the record set. A target with connections, a model,
  or a master takes a longer leaf ([signals](signals.md#a-reactions-stores),
  [agenda](agenda.md#the-check-on-the-callback-path)).
- **One `u16`.** `TargetId` wraps `Index`, a `#[repr(u16)]` enum of the 512 indices, and `Change` wraps `Packed`, a
  `#[repr(u16)]` enum of the index, the record bit, and the end bit, each a source file generated once with a `const`
  assertion against `MAX_TARGETS`. So `Result<Option<Change>, BusFault>` is one `u16`, its `None` and `Err` in the
  niches, a `const` assertion; the compiler threads the core's test of the answer into each leaf.

### Interceptors
A master with lazy state, such as a DMA that moves its units only where something could notice, stands in the way of
the accesses to what it hasn't written or read yet. `Chip::INTERCEPTORS` lists such masters in the order in which an
access meets them. Each `Interceptor` names its master's target and its **catch-up**, which does everything due at or
before an instant. Through its views the master sets **ranges** at run time (`View::intercept`, `View::release`), for
reads, writes, or both: a DMA's output is a range of both, its input one of writes.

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
- **How far,** where it isn't plain, is [the turn](agenda.md#the-turn).
- **Wake-ups first.** Where the target's leaf wakes what's due before the access
  ([agenda](agenda.md#the-check-on-the-callback-path)), the walk comes after those wake-ups, so that a master woken at
  an earlier instant sees no unit from after it.
- **Never in its own wake-up.** While a master's wake-up runs, nothing calls its catch-up, neither its own transfers
  nor a reaction: the bus caught it up before, and it may be in the middle of a unit.
- **`Bytes`** is what a catch-up reaches of the chip beside the state: the plain bytes by address, by the chip type's
  route and the description as constant data. It runs no callback and calls no interceptor, so no walk nests. It
  answers a bus fault where a callback of the direction runs or no bytes are. The bus notes the hull of what a
  catch-up stored, for the translated code ([access site](access-site.md#code-in-an-output)).
- **Its own next wake-up** bounds a catch-up: it goes no further than 1 ps before the master's slot, which an access
  can pass in a run that goes on. So what the master does there, such as a flag, comes before every later unit. The
  wake-up empties the slot before its own catch-up, which has no such bound.
- **The generated code** serves an access itself only below the ranges, by a limit that it reads from the context
  ([access site](access-site.md#the-limits-of-a-chip-that-lists-an-interceptor)); every other access takes the helper, and
  on a marked page the walk. A set of a range ends the core's run, so that it holds from the core's next instruction.

A chip that lists none compiles to no part of this.

### Lazy transfers
A master needs no catch-up of its own: it describes each transfer once, at its start, to its `Transfers`, whose
`catch_up` is the interceptor's.

```text
 a channel starts ──► Transfers::start(TransferPlan) ──► a pace, plain bytes, no conflict? ──► no: eager, the master's
                                                                │ yes: the ranges are set
 the bus calls the catch-up ──► the units due by the pace's edges ──► a copy: Bytes::copy
                                                                 └──► else: the master's transform, "units k to n"
```

- **The plan** names the ranges of the inputs and the outputs, the units, and their **pace**, a clock whose edge k is the
  instant of unit k. The clock counts exactly, so a unit is due at its own edge
  also where the edges don't lie on whole picoseconds.
- **Plain bytes** (`Place::plain`): a range lies in the bytes of one target that no model, no master, and no connection
  has, and that has no callback. An input may lie in a target whose only callbacks are of writes, a flash; its range is
  then all of the target's bytes, since such a callback may change any of them. No range of an interceptor stands where
  the transfer's own accesses would meet it.
- **A conflict:** two transfers of one master, one of which writes a byte that the other reaches, run eagerly, since only
  the master knows their order at an instant. The start of the second makes a lazy first one eager from there, its ranges
  released and its count kept for `Transfers::end`. The widened range of a flash's input is the one compared.
- **The registers** of a lazy transfer stand at its start, and a read adds `Transfers::moved`. The master's wake-ups are
  those of the units that set a flag, and the last one's.
- **Everywhere else eager:** on a chip that doesn't list the master, and through a view of a model's test, `start`
  answers that the transfer is eager.

### The window check
A route never needs a window check on a page the window holds whole. Where the bus needs one, in the fetch and on a page
a window edge splits, `Window::offset` makes one compare decide both bounds: the offset `addr - base`, wrapping, against
the bytes of the window an address reaches, its size clamped to `2^32 - base`. An address below the base wraps to an
offset of at least `2^32 - base`, past the clamp, so the check refuses it, also where the window's size reaches past
2^32. The tree's leaf for an address is the last window based at or below it, or the first window, so the check is exact
for every window.

### The fetch
`Bus::fetch` reads the bytes of the target whose window holds the address, with no instant and no model run: a bus fault
outside every window, in a range with a read callback, or past the target's bytes (`fetch_at`). The translator, the
reset (`Armv8m::reset` on a `&dyn Code`), and host code read code through it. The translator reads code ahead of what
the core runs and maybe once, so its read has no effect and no instant; a fetch as an event, with wait states or a
cache, isn't built.

### The core's side
`sim::exec` holds the core's half of an access, used by the engine and by host code alike:
- **`Align`**: what an instruction asks: `Any` address, or `Natural` alignment, else `FaultKind::Unaligned`.
- **`Alignment`**: the architecture's verdict from `Translate::align`: `Aligned` with one transfer; `Split` with the
  transfers of an unaligned access and the architecture's fault after them, if any (an unaligned access that reaches
  Device memory stops there); `Refused` with the architecture's fault before any transfer. Its tag is a byte of its own,
  so the engine branches on it once.
- **`Transfers`**: the largest naturally aligned transfers of one access, one to three, in ascending address order
  (`Transfers::split`); `Transfers::until` stops them at the first address a rule holds for. `Transfers::read` and
  `Transfers::write` take each transfer in order until a bus fault, which they report at the access's address; the
  transfers written before a fault stay written. Host code splits an access the same way:
  `Transfers::split(addr, width).write(value, |t, v| bus.write(t, v, || at))`.

The engine's helpers call `Bus::read` and `Bus::write` for an aligned access in their own line and take a split by a
cold function per direction, generic over the chip alone. A transfer the bus refuses at an address of the core's own
registers (`Translate::OWN`), where no window of the chip may lie, goes to the architecture instead of faulting
([interrupts](interrupts.md#the-cores-own-registers)); host code's `Bus::read` and `Bus::write` don't reach them. The
helpers and their routes are
[route's](route.md#the-helpers) and the translator's side of the call site is the [access
site's](access-site.md#the-helpers-call). The instant is a closure that gives an `AccessInstant`, or an `Instant` in host
code, and that the leaf calls where it makes the `Access`: a target that never reads `Access::instant` makes it dead
code, which the compiler removes.

### Execute-never
Whether code may run at an address is the architecture's, by region: `sim-arch-armv8m`'s `execute_never` follows Arm's
default memory map, which holds without an MPU, and a fetch there faults with `FaultKind::ExecuteNever`, IACCVIOL,
before any bus access. A fetch the bus refuses is `FaultKind::Bus`, IBUSERR ([memory
map](../hardware/cortex-m33/ref/memory-map.md)). Code runs from any target's bytes, RAM included.

### Code tracking
`sim-engine`'s private `Code`, beside the bus in `TrackedBus`, keeps per target of the description its translated range,
by the target's id, inline so a constant id is a constant offset; the list of targets with a range; the hulls of every
range since the bus got its owner, which the write limits of the fast path read ([access
site](access-site.md#the-write-limits-and-the-lowering)); and the key.
- **The fetch.** The engine hands the architecture a private `Fetching { code, bus }`, the one implementation of
  `Fetch`: it reads through `Code::fetch_held` of `sim::memory::Code`, the word and its target's id from one route, and
  widens that target's range (`Code::widen`). The architecture reaches code no other way, so the ranges cover every byte
  translated.
- **The range** (`Range`) starts on a word, so a naturally aligned transfer touches it exactly where its first byte lies
  in it: one subtraction and one compare (`Range::holds`). The range is a hull: a write between two translated pieces of
  one target discards the code.
- **The test.** After each transfer of a core, `Code::touched` tests the answer's `Change`: the transfer's address
  against its target's range, or, where the change carries the record, the record against the range of every target
  translated from, since a reaction may have stored into another target. A faulted access tests the record on a chip
  with connections, models, or masters (`Code::faulted`). Between runs `TrackedBus::wake` tests the stores of each round
  of an instant's models, and of each step of a master, on their own (`Code::stored`), each the hull of what it and its
  reactions stored. So a master's transfers to two buffers on both sides of code discard none of it.
- **A change of code** (`Code::changed`) takes a fresh key and empties every range; the hulls stay. The access's
  instruction completes its other transfers and register writes and leaves by its exit, `ExitReason::CodeChanged`, so
  the next instruction runs the stored code at every slicing ([access site](access-site.md#the-patched-exit)). A store
  into translated code leaves the helper by a tail call of `wiped` after the bus's write.
- **No rule of the same bytes.** A store into the range discards the code whether or not the bytes' values changed: the
  test needs no content before the write. A callback that stores nothing changes no code, so a flash's write callback,
  which stores nothing, keeps it.
- **Reads.** A read callback that stores answers its record the same way. `Bus::READS_CHANGE` names the chips where a
  read can change bytes a fetch reads in a run that goes on after it; only there does the architecture's code pass a
  load's exit, as a store's. A load inside which a model or a master woke has ended the run, so it needs none: the
  next run's key check finds the change. So listing a master costs a chip's loads nothing.
- **The key.** `TrackedBus::new`, a clone, `TrackedBus::bus_mut`, and a change of code take a fresh one from one
  counter of the process, so no two buses hold one key. At every return to Rust the engine compares the bus's key with
  the cache's and flushes the whole cache where they differ, so one translator runs cores on any buses of one chip type
  safely. Firmware never observes the key, so the counter's values break no determinism.
- **Several cores on one bus.** A bus has one tracking, whichever core runs. A store of one core into code that another
  runs takes a fresh key, which each translator compares before it runs a block. Where nothing changed, cores in turns
  flush nothing, with a translator each or one for all.
- **The test covers every writer.** A core's writes go through `Bus::write` and the test, and a wake-up's through
  `Bus::wake_each` or the record of the access around it; host code reaches a tracked bus mutably only through
  `TrackedBus::bus_mut`, which forgets the code, and `CortexM` gives out `&Bus<C>` (sim-engine's `tests/compile`: an
  assignment of the bus inside a `TrackedBus` doesn't compile).

### The memory models and the loader
`sim` holds the interfaces, no memory model: a chip's flash and RAM behave per chip. `sim-model-bench`'s `Ram<N>`,
`Flash<N>`, and `Absent<N>` are models of no fields, their size in the type: `Ram` backs its window with no range,
`Flash` backs it with one range whose write callback stores nothing, so the compiler folds every flash write to its
fault check, and `Absent` backs nothing and refuses every access. `sim::elf::parse` parses an ELF file and hands out its
segments (`Firmware::segments`); a machine's constructor writes them into the bus's bytes through `Bus::view_mut`, as
`sim-model-bench`'s `cpu_only::load` does, with `MachineError::OutsideMemories` for a segment no memory holds whole.

### Coverage of generic code
llvm-cov counts a generic function's best single instance (`FAILED_APPROACHES.md`, "llvm-cov counts the best single
instantiation"), so the chip's type reaches only the code that needs its constants, and no branch on a form's or a
model's property sits in code generic over it. `answer_of`, `fetch_at`, and `unrouted` take no state and aren't generic;
`Transfers`, `Code`, and the engine aren't generic over the chip; one test chip reaches every arm of the generic leaves
and helpers in one instance.

## Guarantees
- Every load, store, and fetch of the core takes the one path; a fast path changes cost, never an observation, and the
  path without it stays its oracle ([access site](access-site.md#the-map)).
- A target sees only naturally aligned transfers inside its window, at offsets, never addresses, with the instant each
  reaches it.
- No model holds, moves, or replaces a target's bytes; the bus knows every byte written, a plain store's as the
  transfer's bytes and a callback's through its view's record, so code tracking needs no promise from a model.
- A store into translated code takes effect at the next instruction, at every slicing.
- A description that breaks a rule of [A chip as a type](#a-chip-as-a-type), and the bus of another chip type in a
  translator's run, don't compile.
- No access through the bus allocates. `sim` has no `unsafe` block; its only `unsafe` items are the contract of
  `Translate` and `Translate::state_mut`.

## Invariants not enforced by types
- **`space-is-the-bus`** (`sim-engine` lib.rs, `Translator::new`, `Translator::with_chipset`, `Translator::run`, and
  the run's entry, which writes the context's `space`; native.rs, `entered` and each helper's jump): the context's
  `space` points to the bus of the `Tracked<Bus<C>>` that the run borrows, of the helpers' `C`, with the provenance of
  the whole; the helper steps back by the bus's offset in it and projects its fields `code` and `bus`. The state that the
  context's `state` points to lies in the core, another borrow of the run, so the three don't overlap. The engine makes
  both pointers anew at each entry and uses neither borrow until the code returns; a helper makes its references from
  `space` for its own call. One that goes on in another, which makes its own, uses them no more past the jump and has no
  reference parameter to what `entry` reaches, since a parameter holds to its function's end, used or not. No type
  carries it: the pointer crosses generated code, and a typed pointer would make `Context` and every method of
  the engine generic over the chip, against [the coverage rule](#coverage-of-generic-code). Exit: undefined behavior, a
  helper reading another chip's bus at its layout. Tests:
  `two_chips_of_other_layouts_run_in_turns_on_translators_of_their_own` under memcheck, each chip judged by the values
  its loads give and its state holds; the compile test `core_of_another_chip`.
- **`region-is-the-layout`** (`sim` memory.rs, `Leaf::view`, `Parts::wired`, the leaf of the fetch, `Bus::view`,
  `Bus::view_mut`, `Bus::wake`; view.rs, `View::bytes`): the bus's region is at least the layout's size (`All::LAYOUT`):
  `Bus::new` and a clone allocate it at that size, and nothing else replaces the private field. No type carries it: the
  region is a `Box<[u8]>`, and an array of the layout's size would need the size as a const generic computed from the
  description, which stable Rust can't. Exit: a bug of sim; the leaf of a read or a write answers a bus fault, since a
  panic reachable from an access costs every access a frame (the helpers are `extern "C"` and guard each call that may
  unwind); the fetch, `Bus::view`, `Bus::view_mut`, and `View::bytes` panic; a delivery and a wake-up do nothing
  ([signals](signals.md#invariants-not-enforced-by-types)). Tests:
  `an_access_over_a_region_shorter_than_the_layout_faults`, `a_fetch_over_a_region_shorter_than_the_layout_panics`,
  `a_view_over_a_region_shorter_than_the_layout_panics`, `a_view_mut_over_a_region_shorter_than_the_layout_panics`,
  `the_bytes_of_a_view_past_its_region_panic`, and every bus test, whose accesses would fail.
- **`shape-is-the-model-s`** (`sim` memory.rs, each `Target` literal of a description): a target's `shape` is
  `Shape::of` of the model its `read` and `write` reach. No type carries it: the literal names its shape and its
  functions apart, and `Target<S>` names no model. The callback path doesn't depend on it, since `sim::memory::read` and
  `sim::memory::write` take `M::RANGES`; the window check, the layout, the compile-time checks, the fetch, and the plain
  ranges read the field. Exit: a window or a view of another size than the model's, or a callback range taken as plain
  by the fetch or the fast path, whose accesses then run no callback. Tests: each description's test,
  `each_bench_machine_target_s_shape_is_its_model_s`, `each_cpu_only_target_s_shape_is_its_model_s`, and the test chips'
  `each_target_s_shape_is_its_model_s`.

- **`intercept-has-an-interceptor`** (`sim` memory/view.rs, `View::intercept`): only a view of an interceptor's target
  sets a range, and one of at least a byte. No type carries it: every operation gets a `View`. Exit: a debug assertion;
  a release build adds nothing, so a lazy master that its chip doesn't list leaves stale bytes. Tests:
  `an_empty_range_panics`, `a_range_of_a_master_with_no_interceptor_panics`,
  `a_range_of_a_view_with_no_agenda_panics`, `a_table_takes_a_range_of_an_interceptor_alone`.
- **`catch-up-is-exact`** (the author of an `Interceptor`): the catch-up sets no output, and changes no byte but those
  of what's due; it moves nothing of a transfer that a callback or a reaction stopped; the master sets a range when
  no unit is due, does a lazy transfer's end where its last unit would go, and answers a register's read from
  its state, never from the instant. No type carries it: the catch-up gets the state. Exit: a unit too many, or one
  seen too early or too late. Tests: `sim`'s `interceptors::cells`, lazy against eager.
- **`ranges-in-plain-bytes`** (the author of an `Interceptor`): no function of the chip sees the bytes that a master
  moves late but through an access, as a model sees those of its own target. No type carries it: a view holds its
  target's bytes. Exit: a function that sees a unit too late. No test finds a breach from outside; the
  copier of `sim`'s `interceptors::cells` is eager where its output lies in such a target.
- **`no-lazy-beside-a-conflict`** (the author of an `Interceptor`): two transfers of one master whose order at an
  instant shows both run eagerly, as do two lazy masters' where their ranges overlap. `Transfers` finds both by the
  plans; a conflict through the master's own registers, or through another model's function, stays the master's to find,
  and so does every one of a master without `Transfers`. No type carries it: the order is the master's own. Exit: a unit
  on the wrong side of the other's. Tests: `sim`'s `interceptors::cells`, the second channel and the second copier, and
  `interceptors::plans`.
- **`plan-in-bounds`** (`sim` memory/transfers.rs, `Running::of` and `Transfers::bit`): a master names one of its
  channels, and a plan has at most 4 ranges. No type carries it: both are values. Exit: a panic, in a release build
  too. Tests: `sim`'s `interceptors::plans`, each function with a channel past the last, and a plan of five ranges.
- **`transform-in-its-ranges`** (the author of a transform; `sim` memory/transfers.rs, `Transfers::catch_up`): the ranges of
  a plan hold every byte that its units reach, and the transform reads and writes inside them, in the units' order. No type
  carries it: the transform gets the chip's bytes. Exit: a panic where a byte isn't plain; else a unit that something
  sees too early or too late. Tests: `a_transform_that_faults_panics`; the 2D unit of `sim-model-bench`'s `dma_lazy`. One
  plan leaves bytes out: that of the 2D unit's eager operation whose lines go backwards, which holds none below the first
  pixel. Nothing shows it, since the unit comes last at an instant, after the catch-up before the master's wake-up.
- **`eager-ones-are-described`** (the author of a master with `Transfers`): the master starts and ends each eager
  transfer there too, before the instant of its first access, with what a wake-up reads besides, such as a list's next
  descriptor, among its inputs. No type carries it: the bus makes a master's transfers without a plan. Exit: a lazy unit of
  the same instant moves before the access. Tests: `dma_lazy`'s cases of a list's next descriptor and of its status word.
- **`pick-up-after-start`** (the same): after a start the master goes on eagerly with each channel that the start made
  eager, from the count of `Transfers::end`. Exit: a transfer stands still, or moves units twice. Tests: `dma_lazy`'s
  conflicts and seeds, and `sim`'s `interceptors::contend`.
- **`stop-ends-at-once`** (the same): a stop calls `Transfers::end` in the function that takes it. Exit: a unit too
  many. Tests: the stops of `interceptors::cells`, `a_stop_ends_a_lazy_block_at_once`.
- **`flags-in-wake-ups`** (the same): the master plans a wake-up at each unit that sets a flag, and sets it once. Exit: a
  flag late, lost, or twice. Tests: the C model's traces, `a_look_past_a_flag_s_wake_up_loses_no_flag`.
- **`moved-in-a-read`** (the same): a register read adds `Transfers::moved` to what stood at the start, and no unit is due
  at a start. Exit: a count that stands still, or a unit seen too late. Tests: the traces, `dma_lazy`'s seeds.

## Performance
- A callback that firmware reaches often is the model's to mark `#[inline(always)]`, so the compiler builds it into the
  access and the helper keeps no frame; called, it costs every access to its range a call and gives the chip's other
  reads a frame (`MemoryView`'s "Speed"; `specs/planned/memory-access/inline-models.md` at `53b89502d`).
- The chip as a type, the target's code built into each leaf, against a description behind a trait object
  (`specs/planned/memory-access/chip-type.md` at `53b89502d`).
- The window's one compare with its clamp, against two (`specs/planned/memory-access/bounds.md` at `53b89502d`).
- The answer as one `u16` keeps every write form free of a frame, where an answer of two values didn't
  (`specs/planned/memory-access/code-tracking.md` at `53b89502d`).
- The region's length compared in each leaf, against a slice taken before the route
  (`specs/planned/memory-access/views.md` at `53b89502d`, "Changes by the author").

## Limits
- One translated range per target: a real-time operating system that keeps hot data between functions in one RAM
  discards the code at each such write.
- One memory at two windows (a secure alias, a boot alias): a write through one target into code fetched through the
  other is unseen.
- A model's ranges are constants of its type: a register plain in one state and computed in another is a callback range
  for good, its callback branching on the state.
- A store into a plain register runs no code of its model.
- The region holds every target's bytes; pages no access touches cost nothing until written.
- A change of code flushes the whole translation cache, not the blocks it touched.
- The speed of the access rests on inlining and dead-code removal under fat link-time optimization, which a later
  compiler can undo without a failed test; `./x bench` and the helpers' listing are the check.
- A `Bus::fetch` has no instant and calls no interceptor; the translator's has the rules of
  [code in an output](access-site.md#code-in-an-output).
- The transform sees one channel at a time, each up to the catch-up's instant, not the units of all channels in their
  order: two channels that share a buffer in the model can't be lazy together.
- `Transfers` believes the description: a target whose functions refuse or change an access that its ranges call plain
  would show a lazy unit too late.
- A buffer across two targets runs eagerly, and a 2D area is one range, the skipped bytes included.
- A `Bus::read` or `Bus::write` of host code that woke masters, and a `Translator::run` without a `CortexM`, catch
  nothing up after them: host code calls `Bus::wake` before it reads bytes by a view.
- Of two cores on one bus, the one behind sees the units that the bus moved for the one ahead.
- An interceptor is a master's; a stall, a refusal, and a fetch have none.
- A debugger's read isn't built. The bus's masters are the cores, which use it in turns, and those that a chip lists
  beside them ([masters](agenda.md#masters)); no chip has a DMA model.

## Decisions
- Load, store, and fetch take one path: a master, a route, a target. Why: one interface for RAM, flash, and peripherals,
  and a translator that knows none of them.
- Reads and writes, not loads and stores. Why: a load is an instruction; exception stacking and a DMA read without one,
  and buses, reference manuals, and other simulators say read and write.
- A target sees only naturally aligned transfers; the alignment and the split are the core's, as `Translate::align`'s
  `Alignment`. Why: the M33 splits an unaligned access on its bus into aligned transfers, and the rule is the
  instruction's and the memory type's, which the core knows.
- `Width` is `#[non_exhaustive]`. Why: a 64-bit bus fits later.
- The chip is a type, `Chip` with its own `State`, not a description handed over at run time. Why: the compiler builds
  each target's code into the access; a trait object costs an indirect call per access and builds no target in.
- The engine stays one instance per architecture, the chip type reaching only the bus, its owner, the translator,
  and the helpers. Why: coverage counts a generic function's best instance, and compile time grows with each chip type.
- Every target is a view of its window: one mechanism for RAM, flash, peripherals, and test chips. Why: a second
  mechanism for peripherals costs a trait and its paths beside the views.
- The framework owns every view's bytes in one region in guest-address order; a callback gets a handle that changes but
  can't replace them. Why: generated code holds addresses into the bytes, and a model's own field could move them.
- Callback ranges are constants of the model's type. Why: the bus finds a range by compares with constants, and a model
  of no range pays nothing; ranges at run time cost every peripheral access a search.
- A callback changes bytes only through its view, which records them, and answers `()` or a value. Why: the bus sees
  every byte written, so code tracking trusts no answer about content and sees a callback's change of another register.
- `sim::memory::read` and `sim::memory::write` are free functions, not provided methods. Why: a model can't override the
  bus's own path.
- The code tracking keeps one translated range per target, and a store into it discards the code whatever its bytes. Why:
  no test before the write and no content before it, and no benchmark discards code by it
  (`specs/planned/memory-access/code-tracking.md` at `53b89502d`).
- The bus answers a write with `Option<Change>`, one `u16`, not a hook into the code tracking. Why: one value lets the
  compiler fold the test into each leaf, and the bus calls nothing of `sim-engine`.
- The code tracking is the bus's, in `sim-engine`, beside the bus in `TrackedBus`, whose fields are private. Why: the
  tracking says which of the bus's bytes hold translated code, so one per bus is right for every core and every master; the
  types cover every writer, a host's write included; and `Code` and `CodeKey` stay private to the crate that uses them.
- The bus has an owner of its own, `TrackedBus`, which `CortexM` holds, and `Core` has no way to it. Why: the bus is the
  chip's, and a core is one master among several.
- A code key per bus, compared at every return to Rust. Why: a bus and its clone hold different code, and one
  comparison keeps a translator right for several cores, on one bus or on several.
- Whether code may run at an address is the architecture's, by region. Why: the default memory map decides it, and a
  fetch from a target's bytes needs no executable flag.
- `sim` holds no memory model; RAM and flash are `sim-model-bench`'s, and the loader only parses. Why: a flash ignores,
  faults on, or programs a store per chip, and each chip's constructor fills its own models.
- One interceptor list per chip in the order an access meets it, ranges set by value at run time, and one catch-up that
  the bus alone calls. Why: the order follows the hardware, a channel needn't know the others'
  ranges, and an author who must remember each moment of a catch-up forgets one.
- A target's ranges stay constants, and only interceptors set ranges at run time. Why: as data,
  the targets' ranges cost register code up to 9 % of its host cycles.
- An interceptor is a master's. Why: the turn is wrong for a lazy model that's no master, and
  no DMA needs one.
- A master describes its transfers, and the framework decides lazy or eager, counts the units due, and moves a copy's
  bytes. Why: how far a catch-up goes is then right in one place, also by a clock whose edges don't lie on whole
  picoseconds; it costs up to 1 % in the eager kernels and 2.7 % in the lazy ones over a catch-up of the master's own.
- The test for plain bytes is private to the bus. Why: only `Transfers` asks it.
- A lazy transfer's catch-up isn't skipped for a poll of a register that no unit changes. Why: `dmabench-2d-poll` holds
  its target with it.
- At most 64 channels a master, checked at compile time. Why: the channels are the bits of a word.
- The window's one compare against its size clamped to `2^32 - base`. Why: it decides both bounds for every window, with
  no invariant of its own.
- A region shorter than the layout makes an access a bus fault, not a panic. Why: a panic reachable from an access costs
  every access a frame.
- An access's instant is a closure the leaf calls. Why: a target that never reads it pays nothing.
- No `unsafe` block in `sim`; its only `unsafe` items are the contract of `Translate` and `Translate::state_mut`. Why:
  the coding guidelines' rule, whatever a check would save.
- `View`'s public methods are its constructors over a slice (`View::of`, `View::with_wake`) and what a model does
  with its bytes and its wake-up (`bytes`, `load`, `store`, `wake`, `wake_at`); the constructor over the region and
  the record (`changed`) are crate-private, in a second impl block. Why: the bus builds the view, hands it to the
  callback, and passes its record to the core in a `Change`, so `sim-engine` never needs `View`'s internals.
