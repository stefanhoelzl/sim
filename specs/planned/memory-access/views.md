# Feature 16: every target's view

Status: built, on memory-access; agreed by the human (2026-12-06, [Decisions](#decisions), 1 to 20), its public texts
word for word; the design read's findings are in ([Changes](#changes-after-the-design-read)). Milestone:
[memory-access](README.md). It builds on feature 15's tip ([inline-models.md](inline-models.md)), and feature 17
([fast-path.md](fast-path.md)) builds on it. The code it cites is memory-access's at e8a27c27f (features 1 to 15; its
code is df1c8ae8a's, the base of the numbers). Evidence, none of it merged: the studies' reports and result tables are in [spikes/data/](spikes/data/); their
prototypes (the branches and commits named below), scripts, logs, and dumps weren't kept, and the numbers here stand:
- the view study, [view-study.md](spikes/data/view-study/view-study.md): the prototypes of option B (`view-study-b`,
  4725b7db3; its first commit adffae8ef is B0) and option A, the first A (`view-study-a`, 341375e50); its tables in
  [view-study/vs/](spikes/data/view-study/vs/);
- the fast-path study, [fastpath-study.md](spikes/data/fastpath-study/fastpath-study.md): step 1, A revised on
  the human's direction, the prototype `fastpath-step1` (0d608ab02; its first commit 70aceb50b is "s1", the tip
  "s1-f"); its tables in [fastpath-study/fps/](spikes/data/fastpath-study/fps/);
- the ownership prototype, `fastpath-own` (69a1426f9, on `fastpath-merge`): every view's bytes in one region in
  guest-address order, read at constant offsets; its numbers in [fast-path.md](fast-path.md#speed), its tables in
  [fastpath-own/fps/](spikes/data/fastpath-own/fps/);
- the fast-path profile, [fastpath-profile.md](spikes/data/fastpath-profile/fastpath-profile.md).

None of the prototypes built the write callback through the handle or its record (Decision 6); step 2 measures them.

Oracle tests: as [feature 13's](route.md), at feature 15's commit.

## Goal
Every target shows the bus a view of its window: the bytes its model backs, and ranges whose accesses run the model's
callbacks. The framework owns every view's bytes: the bus allocates one region when it is built and lays the views out
in it in guest-address order. The bus reads and writes the bytes of a plain access itself and calls the model only for
a range with a callback, handing it a view handle to its own bytes; the handle records which bytes the callback changed,
so code tracking stays exact. One mechanism in place of `MemoryMapped`: RAM, flash, the bench peripherals, and every
test chip are views. The ranges are constants of the model's type, so the bus finds an access's range by compares
against constants, and feature 17 hands the plain ranges to the translator as data. Done when:
- `MemoryView`, `View`, `CallbackRange`, `sim::memory::read` and `::write` are in sim, their docs word for word as the
  human agrees them ([Public API](#public-api)); `MemoryMapped`, `ReadResponse`, `WriteResponse`, and `Peek` are
  gone;
- `Bus::new` allocates the region, zeroed, with no large value on the stack; `Bus::view` and `Bus::view_mut` give host
  code a target's bytes; `Bus::fetch` reads code from them;
- a chip writes each target once, a `Target { base, shape: Shape::of::<Model>(), read, write }` literal, the model's
  `SIZE`, `BACKED`, and `RANGES` checked at compile time ([Interfaces](#interfaces));
- `Bus::read` and `Bus::write` answer what code tracking needs from the handle's record
  ([Code tracking](#code-tracking));
- `Ram<N>`, `Flash<N>`, and `Absent<N>` (sim-model-bench) are models of no bytes; the flash's write is a callback that
  stores nothing; `Absent` refuses every access; the five bench blocks are each one callback range over its 4 KB, the
  tick in the model;
- the [targets](#speed) hold, `generated` and the guest cycles are equal, the [listing check](#the-listing-check)
  passes, and `./x bench --write` wrote `bench/numbers.toml` anew;
- the oracle tests pass with their data and assertions unedited; only the [drafted lines](#tests-that-decide-done)
  that build a test chip change, as the human approves them;
- `./x gate` passes.

Out: the fast path (feature 17); attributes that change at run time, which come with expiry (backlog `B-view-expiry`,
[ideas](../../backlog/ideas.md); [Decisions](#decisions), 10); a macro or a trait-based form for describing a target
(with the public API for building machines, Decision 11); the bench's time as the framework's; any STM32U585
peripheral; GDB.

## Public API
Each text below is a draft for the human, word for word. The examples are doctests; the author makes them compile
without changing their claims.

**`sim::memory`'s module doc**, in place of today's first paragraph:

```rust
//! Memory: the peripheral API, and the bus that leads transfers to the models of a chip.
//!
//! A model answers the bus as a [`MemoryView`]: the bytes of its window that it backs are a view, which the bus owns,
//! and the [`CallbackRange`]s of its type run the model, which gets the access and a [`View`] of its bytes. The bus
//! reads and writes the bytes of an access outside every callback range itself and runs no code of the model for it. The
//! [`Bus`] of a [`Chip`] type holds the chip's state and one region of every view's bytes, laid out in guest-address
//! order, and leads each naturally aligned [`Transfer`] by its address to a target of the chip's description, by a
//! comparison tree over its windows that the compiler builds. A route miss, an access past a view's bytes with no
//! callback, or a callback's refusal is a bus fault.
```

The module's example becomes a chip of a flash and a RAM described by two `Target` literals, their bytes written through
`Bus::view_mut`, with the same claims as today's.

**`MemoryView`**, in place of `MemoryMapped`:

```rust
/// A model as the bus sees it: ranges of its window whose accesses run the model, and around them bytes that the bus
/// reads and writes alone.
///
/// The bus owns the bytes a target backs, its view. The model's type names the ranges whose accesses run it, as
/// constants, [`RANGES`](MemoryView::RANGES): each holds offsets of the window and says per direction whether a callback
/// runs. An access to a range with a callback of its direction runs [`read`](MemoryView::read) or
/// [`write`](MemoryView::write) with the range's index in `RANGES`, the access, and the [`View`] of the target's bytes,
/// through which the callback reads and changes them; the bus itself writes nothing for it. A read callback answers the
/// value read; a write callback writes what it takes in through the view, or nothing. An access with no callback of its
/// direction reads or writes the bytes and runs no code of the model: a model that must see a write, or must compute a
/// read, declares a callback for it. An access past the bytes with no callback of its direction is a bus fault.
///
/// The ranges are constants of the type: a range keeps its place and its callbacks while the model runs. A register
/// whose behavior changes with the model's state, such as a timer's counter that a read computes while the timer runs
/// and that reads as plain bytes while it is stopped, is a callback range for good, and its callback branches on the
/// state.
///
/// ```
/// use sim::memory::{Access, BusFault, CallbackRange, MemoryView, View, Width};
/// use sim::time::Instant;
///
/// /// A timer of three word registers: its counter at offset 0, computed at each read, which a write leaves; its
/// /// reload value at offset 4, plain bytes; its status at offset 8, whose bits a write of 1 clears.
/// #[derive(Clone, Debug, PartialEq)]
/// struct Timer {
///     start: Instant,
/// }
///
/// const COUNTER: usize = 0;
/// const STATUS: usize = 1;
///
/// impl MemoryView for Timer {
///     const RANGES: &'static [CallbackRange] = &[
///         CallbackRange { start: 0, end: 4, read: true, write: true },
///         CallbackRange { start: 8, end: 12, read: false, write: true },
///     ];
///
///     fn read(&mut self, _: &mut View<'_>, range: usize, access: Access) -> Result<u32, BusFault> {
///         match (range, access.width()) {
///             (COUNTER, Width::W32) => {
///                 let ticks = (access.instant().as_ps() - self.start.as_ps()) / 1_000;
///                 Ok(ticks as u32)
///             }
///             _ => Err(BusFault::new()),
///         }
///     }
///
///     fn write(&mut self, view: &mut View<'_>, range: usize, access: Access, value: u32) -> Result<(), BusFault> {
///         match (range, access.width()) {
///             (COUNTER, Width::W32) => Ok(()),
///             (STATUS, Width::W32) => {
///                 let status = view.load(8, Width::W32)?;
///                 view.store(8, Width::W32, status & !value)
///             }
///             _ => Err(BusFault::new()),
///         }
///     }
/// }
///
/// let mut bytes = [0; 12];
/// bytes[8] = 0b11;
/// let mut view = View::of(&mut bytes);
/// let mut timer = Timer { start: Instant::from_ps(0) };
/// let at = Instant::from_ps(5_000);
/// let word = |offset| Access::new(offset, Width::W32, at);
/// assert_eq!(sim::memory::read(&mut timer, &mut view, word(0)), Ok(5));
/// assert_eq!(sim::memory::write(&mut timer, &mut view, word(4), 1000), Ok(()));
/// assert_eq!(sim::memory::read(&mut timer, &mut view, word(4)), Ok(1000));
/// assert_eq!(sim::memory::write(&mut timer, &mut view, word(8), 0b01), Ok(()));
/// assert_eq!(sim::memory::read(&mut timer, &mut view, word(8)), Ok(0b10));
/// assert_eq!(sim::memory::read(&mut timer, &mut view, Access::new(0, Width::W8, at)), Err(BusFault::new()));
/// assert_eq!(sim::memory::read(&mut timer, &mut view, word(12)), Err(BusFault::new()));
/// ```
///
/// # Speed
/// The bus reads and writes the bytes of an access outside every callback range itself, inside the load or store: it
/// costs the model nothing. The ranges are constants of the model's type, so the bus finds an access's range by compares
/// against constants, and a model of one range or none pays nothing for the search. A callback runs inside every access
/// to its range. A callback that firmware reaches often, such as a status register a driver polls or a FIFO, is marked
/// `#[inline(always)]`, so that the compiler builds it into the access: the answer then costs nothing more, and the
/// access keeps no stack frame. The attribute is the model's choice. Without it, the compiler builds the callback in or
/// calls it, at its own choice; called, it costs about 20 host instructions more per access to its range, and the reads
/// of the chip's other targets keep a frame of 3 pushes as well. Rare work, such as a reconfiguration, may go into a
/// function of its own marked `#[cold]`, so that the inlined part stays small; its call costs the access forms that hold
/// it a push, and each access form the target answers holds a copy of the rest.
pub trait MemoryView {
    /// The ranges whose accesses run the model, sorted by start, apart, each start below its end and both multiples of
    /// 4; none for a model whose accesses all read or write its bytes. A chip whose target has a list that breaks one of
    /// these doesn't compile.
    const RANGES: &'static [CallbackRange];

    /// The read callback of the range `range` (its index in [`RANGES`](MemoryView::RANGES)), at `access`, with the
    /// view of the target's bytes: the value read, zero-extended from the access's width, in the bus's byte lanes: the
    /// byte at offset `k` of the access is the value's bits 8k to 8k + 7. It may change the bytes through the view.
    ///
    /// # Errors
    /// A [`BusFault`] where the model answers none.
    fn read(&mut self, view: &mut View<'_>, range: usize, access: Access) -> Result<u32, BusFault>;

    /// The write callback of the range `range`, of the low bytes of `value` at `access`, with the view of the target's
    /// bytes: it writes what the model takes in through the view, at the access or anywhere in the bytes, or nothing.
    /// The byte at offset `k` of the access is the value's bits 8k to 8k + 7.
    ///
    /// # Errors
    /// A [`BusFault`] where the model takes no write.
    fn write(&mut self, view: &mut View<'_>, range: usize, access: Access, value: u32) -> Result<(), BusFault>;
}
```

**`View`**, the handle:

```rust
/// A target's bytes, as a callback or a model's test reaches them: it reads and changes them, never replaces them.
///
/// The bus owns every target's bytes in one region, which never moves while the bus lives. A callback gets the view of
/// its own target's bytes; host code reaches a target's bytes through [`Bus::view_mut`]. The bus sees every byte a
/// callback stores through the view, so that code translated from those bytes is discarded, whichever register of the
/// target the callback changed.
///
/// ```
/// use sim::memory::{View, Width};
///
/// let mut bytes = [0; 8];
/// let mut view = View::of(&mut bytes);
/// view.store(4, Width::W32, 0xCAFE_F00D)?;
/// assert_eq!(view.load(6, Width::W16), Ok(0xCAFE));
/// assert_eq!(view.bytes(), &[0, 0, 0, 0, 0x0D, 0xF0, 0xFE, 0xCA]);
/// assert!(view.load(8, Width::W8).is_err());
/// # Ok::<(), sim::memory::BusFault>(())
/// ```
#[derive(Debug)]
pub struct View<'a> { /* private: the region, the target's offset and length in it, the offsets stored to */ }

impl<'a> View<'a> {
    /// The view of `bytes`, for a model's tests: what the bus hands a callback, over the caller's bytes.
    pub fn of(bytes: &'a mut [u8]) -> Self;
    /// The bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8];
    /// The value of `width` at `offset`, in the bus's byte lanes.
    ///
    /// # Errors
    /// A [`BusFault`] where the bytes end before the value does.
    pub fn load(&self, offset: u32, width: Width) -> Result<u32, BusFault>;
    /// Writes the low bytes of `value`, of `width`, at `offset`, in the bus's byte lanes. A change of many bytes is a
    /// loop of stores.
    ///
    /// # Errors
    /// A [`BusFault`] where the bytes end before the value does; nothing is written then.
    pub fn store(&mut self, offset: u32, width: Width, value: u32) -> Result<(), BusFault>;
}

// The bus's own, crate-private (sim), a second impl block of the same type:
impl<'a> View<'a> {
    /// The view of the target's bytes at `at` of the bus's region, `len` of them, nothing stored yet.
    pub(crate) fn in_region(region: &'a mut [u8], at: usize, len: u32) -> Self;
    /// The offsets from the lowest to past the highest that `store` wrote, whether or not their values changed; none
    /// where it wrote nothing.
    pub(crate) fn changed(&self) -> Option<core::ops::Range<u32>>;
}
```

The record is the bus's alone: the bus's leaf builds the view over the region, hands it to the callback, reads
`changed()` after it, and passes the result to the core in its answer, `Change` ([Code tracking](#code-tracking));
sim-engine never sees `View`'s internals, and a model neither reads nor resets the record.

**`CallbackRange`**:

```rust
/// A range of a model's window, offsets `start` to `end`, and for each direction whether its accesses run the model's
/// callback; a direction without one reads or writes the bytes.
///
/// ```
/// use sim::memory::CallbackRange;
///
/// /// A data register: a read takes the next item, a write stores into the bytes.
/// const DATA: CallbackRange = CallbackRange { start: 0x10, end: 0x14, read: true, write: false };
/// assert!(DATA.read && !DATA.write);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallbackRange {
    /// The first offset, a multiple of 4.
    pub start: u32,
    /// The offset past the last, a multiple of 4 above `start`.
    pub end: u32,
    /// A read in the range runs the model's read callback.
    pub read: bool,
    /// A write in the range runs the model's write callback.
    pub write: bool,
}
```

The callback names its range by its index in `RANGES` (Decision 17), so `CallbackRange` carries no type of the model's
and a target's literal can hold `Model::RANGES`.

**One access on a model, exactly as the bus makes it**, the models' test helpers (Decision 15):

```rust
/// The read of `access` on `model` over `view`, exactly as the bus makes it: the read callback of the range that holds
/// the access's offset, if it has one, else the bytes.
///
/// # Errors
/// The callback's [`BusFault`], or one where the bytes end before the access does and no callback runs.
pub fn read<M: MemoryView>(model: &mut M, view: &mut View<'_>, access: Access) -> Result<u32, BusFault>;

/// The write of `value` at `access` on `model` over `view`, exactly as the bus makes it: the write callback of the
/// range that holds the access's offset, if it has one, which writes through `view` what it takes in; else the bytes,
/// written through `view`. A model's test observes the write in the bytes, `view.bytes()`.
///
/// # Errors
/// The callback's [`BusFault`], or one where the bytes end before the access does and no callback runs; then the bus
/// writes nothing, and the callback has written what it wrote before it refused.
pub fn write<M: MemoryView>(model: &mut M, view: &mut View<'_>, access: Access, value: u32) -> Result<(), BusFault>;
```

They are free functions, not provided methods of the trait: the trait's `read` and `write` are the callbacks, and a
provided method a model could override would let a model replace the bus's own path.

`Peek` goes ([Changes by the author](#changes-by-the-author), 1). The translator, the reset, and host code read code by
`Bus::fetch` ([Interfaces](#interfaces)): a target's bytes only, never a model's code.

## Interfaces
Crate interfaces (sim, `sim::memory`), temporary until the public API for building machines, as `Target` is today. A
target is written out as a literal (Decision 11):

```rust
Target {
    base: 0x2000_0000,
    shape: Shape::of::<Ram<0x100>>(),
    read: |c: &mut MyChip, view, access| sim::memory::read(&mut c.ram, view, access),
    write: |c: &mut MyChip, view, access, value| sim::memory::write(&mut c.ram, view, access, value),
}

pub struct Target<S> {
    pub base: u32,
    /// The model's shape, `Shape::of::<Model>()` of the model that `read` and `write` reach (`shape-is-the-model-s`).
    pub shape: Shape,
    pub read: fn(&mut S, &mut View<'_>, Access) -> Result<u32, BusFault>,
    pub write: fn(&mut S, &mut View<'_>, Access, u32) -> Result<(), BusFault>,
}

/// A model's constants as a target holds them: its `SIZE`, `BACKED`, and `RANGES`. Only `Shape::of` makes one.
pub struct Shape { /* private: size, backed, ranges */ }
impl Shape {
    pub const fn of<M: MemoryView>() -> Self;
    /// The bytes of the window.
    pub const fn size(self) -> u32;
}

impl<C: Chip> Bus<C> {
    /// Whether a read may change bytes a fetch reads: a target of `C` that backs bytes has a range with a read
    /// callback.
    pub const READS_CHANGE: bool;
    /// The bus of `state`, with every target's bytes zero, in one region the bus allocates.
    pub fn new(state: C::State) -> Self;                       // as today, now allocating the region (calloc)
    /// The bytes of the target whose window holds `addr`; none where no target does or it backs none.
    pub fn view(&self, addr: u32) -> Option<&[u8]>;
    /// The same, to change them: the loader and the tests write a chip's bytes through it.
    pub fn view_mut(&mut self, addr: u32) -> Option<&mut [u8]>;
    /// Reads ...; with it, `Some` where a read callback changed its target's bytes, its `Change` saying which (below);
    /// host code ignores it.
    pub fn read(&mut self, transfer: Transfer, at: impl Fn() -> Instant)
        -> Result<(u32, Option<Change>), BusFault>;
    /// Writes ...; `Some` where the write changed bytes, its `Change` saying which (below).
    pub fn write(&mut self, transfer: Transfer, value: u32, at: impl Fn() -> Instant)
        -> Result<Option<Change>, BusFault>;
    /// The addresses from the lowest to past the highest that the last access answered with a recorded `Change`
    /// stored.
    pub const fn changed(&self) -> &Range<u64>;
    /// The value of `width` at `addr` as a fetch reads it: the target's bytes, with no instant and no model run; a bus
    /// fault where no window holds it, it lies in a range with a read callback, or the target's bytes end before it.
    pub fn fetch(&self, addr: u32, width: Width) -> Result<u32, BusFault>;
}

/// `Bus::fetch` without the chip's type, for the engine (`Core<I, dyn Code>`): sealed, `#[doc(hidden)]`, implemented
/// by `Bus<C>` alone.
pub trait Code: sealed::Sealed {
    fn fetch(&self, addr: u32, width: Width) -> Result<u32, BusFault>;
}
```

The engine's `Layout::reads_change` is `Bus::<C>::READS_CHANGE`: where it holds, the ISA's emitter tests `changed`
after every instruction that accesses memory, as after a store. No chip of this milestone has a target it holds for.

**The region.** `Bus::new` computes, from the description, each target's bytes and their offset in one region, in
guest-address order with no gap: a target's bytes are the first `BACKED` bytes of its window, its model's (the bench
block and `Absent`: none; RAM and flash: the window). The offsets are constants of the
chip's type, computed by the compiler beside `All::KEYS`; the bus allocates the region zeroed (`calloc`, untouched pages
cost nothing), so no state of megabytes is built on the stack, and a model holds no bytes. The region is a private field
of `Bus`; `Bus::new`, a clone, and `Core::bus_mut` (which takes a fresh code key) are the only ways to a new one, so it
never moves while a run borrows the core. The bus's leaf hands the target's functions a `View` of the whole layout with
the target's bytes at their constant offset; a target that backs bytes compares the region's length with the layout's
size after its window's check (`region-is-the-layout`; [Changes by the author](#changes-by-the-author), 7).

**The checks**, each a `const` assertion in `All::KEYS`, beside its sorted-and-apart check (Decision 12): each base,
`SIZE`, and `BACKED` a multiple of 4; `BACKED` at most `SIZE`; each model's `RANGES` sorted, apart, each `start < end`,
both multiples of 4, each end at most `SIZE`; every byte of the window from `BACKED` on in a range. A range then never
straddles an access, since a naturally aligned transfer of at most 4 bytes lies in one word.

Private (sim): `range::<M>(offset)`, the scan of `M::RANGES`, which the compiler unrolls into compares with immediates
or folds away; the leaf as today, its answer made from the view's record.

### Code tracking
Feature 14's `Bus::write` answers `Result<Option<TargetId>, BusFault>`, one `u16`: `Some` where a target with `peek`
accepted the write, and the core tests the transfer's address against that target's translated range. With no
`WriteResponse` and no `Peek`, every target has a translated range, and the answer comes from what changed:
- **A plain write** stores the transfer's bytes: they changed. The leaf answers `Some`, and the core tests the
  transfer's address, as feature 14's. The leaf's answer is a constant, so LLVM still threads the core's test into each
  leaf.
- **A write callback** changes what it wrote through its view, which the view records, lowest to highest offset; the
  bytes outside the access too, such as another register of the target. The leaf answers `None` where the record is
  empty (a flash outside programming writes nothing) and `Some` with the record where it isn't. The core tests the
  record's range, `[base + lo, base + hi)`, against the target's translated range (an overlap, two compares), in place
  of the transfer's address.
- **A read callback** may change bytes too (a register that a read clears): the leaf reports its record the same way,
  through the read's answer, `Bus::read`'s `(u32, Option<Change>)` (Decision 18).

`Change` (crate interface) replaces `Option<TargetId>`'s payload: the target's id and a flag "the record is in the bus",
packed in one `u16` (the id below 512, the flag a bit above it), so that `Result<Option<Change>, BusFault>` stays one
`u16` with its niches (a `const` assertion, as feature 14's). A plain write's leaf answers the constant `Change` of its
target with the flag clear: the address is the transfer's. A callback's leaf copies the record into the bus
as addresses (`Bus::changed() -> &Range<u64>`, since a record can end at 2^32) and answers the flag set; the core's test
then reads the record. This keeps feature 14's one scalar and its threading on the plain path, and puts the record's
load only on callback accesses that stored bytes. A fetch reads a target's bytes only, so a target that backs none
changes no code whatever its callbacks do; `Bus::READS_CHANGE` names the chips whose reads may. The
`ignored-keeps-content` exception goes: the bus no longer trusts an answer about content; it sees every byte written.

The fast path (feature 17) serves only plain writes, inside ranges with no callback, below the write limit; its check is
unchanged, since a callback range is never in the map and a served store never reaches code. A write callback's changes
go through the helper, as every callback access does, and reach the core by the record.

## Today, and what it becomes
| Today (e8a27c27f) | Becomes | Crate |
|---|---|---|
| `MemoryMapped`, its doc and `# Speed` (memory.rs:175-248) | `MemoryView` | sim, public |
| `ReadResponse` (memory.rs:330-361) | deleted: a read callback answers `u32` | sim, public |
| `WriteResponse { Accepted, Ignored }` (memory.rs:363-383) and its text | deleted: a write callback writes through the view and answers `()` | sim, public |
| `Peek`, its doc (memory.rs:251-280), its impls on `Ram`, `Flash`, and the doc models | deleted: `Bus::fetch`, and `Code` for the engine | sim, public |
| none | `View`, `CallbackRange`, `sim::memory::read` and `::write` | sim, public |
| `Bus { state }` (memory.rs:733), `Bus::write -> Result<Option<TargetId>, BusFault>` | `Bus { state, region, changed }`, `view`, `view_mut`, `fetch`; `read -> Result<(u32, Option<Change>), BusFault>`, `write -> Result<Option<Change>, BusFault>`, `Bus::changed`, `Bus::READS_CHANGE` | sim |
| `Target { base, size, peek: Option<fn>, read, write }` (memory.rs:416-436), 42 files | `Target { base, shape, read, write }`, the functions taking a `View`; `Shape` | sim |
| `answer(response, peeks, id)` (memory.rs:677) | the leaf's `Change` from a plain write or the view's record | sim |
| the core's test of the transfer's address (sim-engine code.rs `holds`) | the same for a plain write; the record's overlap for a callback's | sim-engine |
| `Ram`, `Flash` holding a `Vec<u8>`, as `MemoryMapped` and `Peek` (sim-model-bench memory.rs:79-180) | `Ram<N>`, `Flash<N>`: models of no bytes, their size in the type; the flash's write a callback that writes nothing | sim-model-bench |
| the CPU-only constructor copies segments into the models (cpu_only.rs) | into `Bus::view_mut` after `Bus::new` | sim-model-bench |
| `BenchPeripherals` as `MemoryMapped`, `block!` closures (peripherals.rs:184, machine.rs:96-108) | one callback range per block, `BlockView`, a literal per block | sim-model-bench |
| `DUMMY` (machine.rs:86) | `Absent<N>`, a model of no bytes that refuses every access | sim-model-bench |

## How it works
```text
 Bus::new(state) ──► region: every target's bytes, zero, in guest-address order (offsets: constants of C)
 Bus::read(t) ──► tree leaf of target i ──► range::<M>(offset): compares against M::RANGES
                                               │ a range with a read callback       │ none
                                               ▼                                    ▼
                               M::read(view of i's bytes, k, access) ──► value    region[at_i + offset] ──► value
                                                                                   past i's bytes ──► BusFault
 Bus::write(t, v) ──► leaf ──► range ──► a write callback? ──yes──► M::write(view, k, access, v): writes through
                                              │ no                   the view what it takes in; the view's record
                                              ▼                         │
                                       region ◄── v                     ▼
                                       Some(Change(i))               record empty: None; else Some(Change(i, record))
```
- **The ranges are constants.** The scan unrolls into compares against immediates: the bench block's one range over its
  4 KB folds into the window's own check; RAM's empty list folds away; the flash's one range over its bytes makes every
  write call its callback, which the compiler builds in and folds to "nothing written", so no RAM write pays for a flash
  store that can't happen. Run-time ranges, the first A, cost 11 to 14 per peripheral access
  ([Alternatives](#alternatives-rejected)).
- **A read callback answers the value**; the bus doesn't store it into the bytes and load it back (the first A's 4 + 5).
- **What a callback gets**: `&mut self`, the model; the view of its target's bytes, which it reads and changes; the
  access, with offset, width, and instant; and its range's index. The view can't replace the bytes, so no model code
  moves them, and every byte a callback writes is in the view's record.
- **A plain access runs no model code.** A register whose write must be seen, or whose read is computed, has a callback;
  a plain register changed by a store is not seen by its model until a callback reads it
  ([FAILED_APPROACHES.md](../../../FAILED_APPROACHES.md), "A cached view over a plain register").
- **Attributes are the type's.** A timer's counter (its `CNT`) that reads computed while the timer runs and as plain bytes
  while it is stopped is a callback range for good, its callback branching on the state; that its read could turn plain
  and be served without the model while the timer is stopped, and turn back when it starts, is a range valid until an
  instant: expiry, which comes later (`B-view-expiry`).
- **A fetch** reads a target's bytes in the region and runs no model: a bus fault in a range with a read callback, past
  the bytes, or outside every window.

## Invariants
- Instants, transfers and their order, faults at the access's address, values masked both ways, and changes of code:
  the same functions, tested by the same tests. Determinism: nothing new; a callback runs once per access, before any
  byte of the access is read or written by the bus.
- **The bytes by structure**: the region is the bus's private field; no model holds bytes, and a `View` reaches them
  without owning them, so no model code can move, replace, or resize them.
- **Every byte written is known**: a plain write is the transfer's bytes; a callback writes only through its view, which
  records each byte it writes. So code tracking needs no promise from a model.
- **The ranges by construction**: the checks above, at compile time.

### Invariants not enforced by types
- **`shape-is-the-model-s`**, new: a target's `shape` is `Shape::of` of the model its `read` and `write` reach. No type
  carries it: the literal's `shape` and its functions are written apart, and `Target<S>` names no model (Decision 11).
  The bus's own callback path doesn't depend on it, since `sim::memory::read` and `::write` take `M::RANGES`; the
  window's check, the region's layout, the compile-time checks, the fetch, and feature 17's map read the field. Exit: a
  window or a view of another size than the model's, or a range with a callback taken as plain by the fetch or the map,
  whose accesses then run no callback, observable. Sites: each literal of a description, and `All::KEYS`' check. Exit
  of the exception: the public API for building machines, which names the model once. Tests from outside: each
  description's test asserts every target's `shape` against its model's (sim-model-bench's machines, sim's,
  sim-engine's, the ISA's, and sim-model-cortex-m's test chips).
- **`region-is-the-layout`**, new (its read/write exit a bus fault: the human, 2026-12-06, option A):
  the bus's region is at least the layout's size (`All::<C>::LAYOUT.size`): `Bus::new`
  and the clone allocate it at that size and nothing else replaces it (`region` is a private field). No type carries
  it: the region is a `Box<[u8]>` whose length the type doesn't fix (an array of the layout's size would need the size
  as a const generic, which stable Rust can't compute from the chip's description). Exit: a sim bug; the fetch,
  `Bus::view`, `Bus::view_mut`, and `View::bytes` panic, and a read's or a write's leaf answers a bus fault, since a
  panic reachable from an access costs every access a frame (the core's helpers are `extern "C"` and guard each call
  that may unwind; measured, CoreMark +3.8 % to +15.9 %). Sites: `Leaf::view` in crates/sim/src/memory.rs (the compare
  with the layout's size), the fetch's bytes, `Bus::view` and `Bus::view_mut`, and `View::bytes`. Exit of the
  exception: a region typed by its size, once Rust's const generics allow it. Tests from outside: sim's unit tests that
  a read and a write over a region shorter than the layout fault, and a fetch, `view`, and `view_mut` panic (memory.rs
  tests), and `View::bytes` past its region panics (view.rs tests); every bus test, whose accesses would fail.
- **`ignored-keeps-content`** goes ([Code tracking](#code-tracking)).
- **`even-ends`** goes (Decision 12): `All::KEYS` asserts every base and size at compile time; the description tests
  stay, passing by construction.
- **`space-is-the-core`**, **`rare-from-scratch`**: unchanged.

## Coverage
- `sim::memory::read` and `::write` are generic over the model; coverage counts one instance. One test model of sim's
  tests reaches every arm in one instance: a plain range read and written, a read callback, a write callback that writes
  at the access, one that writes another register, one that writes nothing, a callback's fault, and an access past the
  bytes with no callback, by direction. `range` is reached through them; the bus's leaf and its `Change`, through a chip
  of that model.
- The checks are in `All::KEYS`; the compile tests show each error.
- `View`, `Change`, and the region's layout aren't generic over a model; their unit tests reach every method.

## Tests that decide "done"
- **Oracle tests:** as listed; no data, count, or assertion changes; all 58 benchmark tests with their stored cycles,
  the code-in-RAM firmware at every slicing, and the `flushes` test (2 and 79).
- **New**, the author's: the test model above through `read` and `write`, among them a write callback's fault after it
  wrote, a callback that writes nothing leaves the record empty (a unit test inside sim, the record being
  crate-private), and a write masked to the access's width by the callback; the view's record over two stores at
  different offsets (their hull); the scan that misses before the first
  range, between two, and past the last; a fetch in a range with a read callback faults and runs no callback; the
  core's flush where a write callback changes translated bytes of another register than the access's, and none where it
  writes nothing or writes outside the translated range; a read callback that changes translated bytes; the region's
  layout of a chip of three adjacent RAMs, a block of no bytes, and a dummy; `Bus::view` and `view_mut` at each
  target's first and last byte and past it; a clone's region apart from the original's; `Change` and the answer's size
  (the `const` assertion); the compile tests (ranges out of order, overlapping, `start >= end`, an end past the size, a
  start, end, base, `SIZE`, or `BACKED` not a multiple of 4); `Absent` faults both ways; each description's `shape`
  equal its models' (`shape-is-the-model-s`); the bench blocks' answers through the bus equal df1c8ae8a's.
- **Other authors' tests this feature edits**: the drafts below, for the human; the author writes them uncommitted, the
  lead commits them after the approval. A model of no bytes is `Ram` or `Flash`; a test's bytes are written after
  `Bus::new` through `bus.view_mut(BASE)`.
  - **The oracle files**, the lines that build a chip only:

| File:lines (e8a27c27f) | Today | Becomes |
|---|---|---|
| sim-engine tests/props carry.rs:281-282, cases.rs:374-376, flags.rs:242-244, sim-isa-armv8m tests/isa/main.rs:597-599 | the state's fields `code: Flash, ram: Ram` (and `extra`, `below`, `above`) | unchanged: `Ram` and `Flash` are models of no bytes |
| carry.rs:308-309, cases.rs:440-442, flags.rs:277-279 | `code: Flash::new(bytes), ram: Ram::new(vec![0x81; SIZE])` | `code: Flash, ram: Ram`, then `bus.view_mut(CODE).unwrap()[..bytes.len()].copy_from_slice(&bytes)` and `bus.view_mut(RAM).unwrap().fill(0x81)` |
| isa main.rs:635-637 | `below: Ram::new(vec![0; …]), code: Flash::new(vec![0; …]), above: Ram::new(…)` | `below: Ram, code: Flash, above: Ram`: the region starts zero |
| the same files' descriptions | `Target { base, size, peek: Some(…), read: …, write: … }` | `Target { base, size, ranges: Flash::RANGES, peek: true, read: \|m, view, a\| sim::memory::read(&mut m.code, view, a), write: … }` and likewise |

  - sim tests/unit/route.rs:21, `target::<INDEX>` recording into the state `Seen`: a model `Recorder<'a, const INDEX:
    u32>(&'a mut Seen)` of one callback range over its window both ways, reached by `Recorder(s)` in the literal's
    functions; its claims unedited;
  - sim tests/unit/bus.rs:43-56 and :259-272, `EVERYWHERE`, and sim-isa-armv8m tests/unit/align.rs:44-57 and :175: a
    model `Half<const BASE: u32>` over `Everywhere`, one callback range both ways, its read `e.read(BASE, access)`, its
    write `Ok(())`;
  - sim tests/unit/bus.rs:228 and models.rs:80, sim-engine tests/unit/instants.rs:34, `Recorder` of `MemoryMapped`: a
    `MemoryView` of one callback range, recording as before;
  - sim-test-support src/wide.rs:94-108, `WideTarget<INDEX>`: a model `Seeing<'a, const INDEX: usize>(&'a mut Vec<…>)`
    of one callback range both ways, which records and then answers `view.load` or `view.store`; `peek: true`;
  - sim tests/unit/answers.rs, the answers of feature 14: its claims of `Accepted` and `Ignored` become those of the
    record ("a write that changes peeked bytes answers `Some`, one that writes nothing `None`"), drafted with Decision 6;
  - the ROM chips, `struct Rom` of sim-engine tests/unit/code.rs:674 and the compile tests core_literal.rs,
    core_bus_assigned.rs, core_of_another_chip.rs, chip_state_of_another_type.rs: `Bus::<Rom>::new(Flash)`, then the
    breakpoints written through `view_mut`; the `.stderr` files regenerated;
  - the rest of the 42 files of `Target` literals (sim's tests/unit bus, code, route, tree, wide, models and
    tests/compile; sim-engine's tests/unit and tests/compile; the ISA's src/translate/tests.rs and tests/unit;
    sim-model-cortex-m's src/breakpoints.rs and lib.rs; sim-vectors' src/rules/reads.rs): the new literal with `Ram`
    or `Flash`, and the bytes through `view_mut`;
  - `ReadResponse::new(v)` to `v`, 15 files; `WriteResponse::Accepted` and `::Ignored` to `()`; `Ram`'s and `Flash`'s
    own tests call `sim::memory::read` and `::write` over a `View::of`, the flash's "ignored" claim becoming "writes
    nothing, its bytes as they were";
  - the doctests of sim's memory.rs and lib.rs, sim-engine's, the ISA's, and sim-model-cortex-m's lib.rs.

## Speed
Host instructions per access against df1c8ae8a (its window's change divided by the route maps' accesses); `./x bench`
runs the register benchmarks on the bench machine, the rest on the CPU-only machine (fast-path study, table 1):

| Variant | `poll-short` | `timebase` | `status` | `items` | `writes` | `config` | `poll-long` | `registers` | CoreMark | `statemate` | `arrays-dot` | `system` | sum over 55 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| df1c8ae8a | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 3 583.3 M |
| B | +0.04 | +0.35 | +0.38 | +0.46 | +0.02 | +0.30 | -0.00 | +0.20 | -0.30 | +0.93 | +0.32 | +0.10 | +0.18 % |
| the first A | +20.18 | +17.66 | +11.07 | +5.64 | +11.25 | +5.84 | +21.97 | +15.10 | -0.30 | +0.93 | +0.32 | +0.10 | +5.14 % |
| s1: no write attribute | -0.85 | -0.59 | -0.40 | -0.18 | -0.00 | +0.12 | -1.00 | -0.58 | -0.73 | -0.36 | +0.21 | -0.41 | -0.90 % |
| **s1-f: the block's write `#[inline(always)]`, this design** | **-0.85** | **-0.59** | **-0.40** | **-0.18** | **+1.46** | **+0.56** | **-1.00** | **-0.53** | **-0.73** | **-0.36** | **+0.21** | **-0.41** | **-0.81 %** |

- `generated` is equal on all 55. The CPU-only windows move -2.26 % (`nsichneu`) to +0.19 % (`arrays-dot`);
  `statemate` -0.84 %, where B rose +2.17 %: the flash's ignore is a constant range.
- The seven maps (the route maps' rule, in the group df1c8ae8a, B, and the variant): worst regret s1-f 0.82 % (nrf),
  df1c8ae8a 0.42 %, B 1.07 %; s1 6.02 % (g0), where the compiler calls `write_block` and the word writes keep 3 to 5
  pushes.
- Step 1 keeps the bytes in the models; the region moves them into the bus. The ownership prototype measured that move
  on feature 17's map: within 0.01 per access on CoreMark, `statemate`, and `arrays-dot`, -0.25 on `membench-code`, the
  helpers 38 bytes smaller ([fast-path.md](fast-path.md#speed)).
- **Not measured**: the write callback through the view and its record, and `Change` in place of feature 14's answer.
  The bench blocks' writes answered `Accepted` in step 1 and now write through the view: each port write stores its
  register through the handle and widens the record, a few instructions (est.), and the leaf, the blocks having no
  `peek`, answers `None` as before. The flash's write folds to nothing written, as its `Ignored` did. Step 2 measures
  them against these targets.
- Code: s1-f's helpers 1 219 bytes on the CPU-only machine and 4 496 on the bench machine, against 1 246 and 4 662.

Targets, measured at step 3 with `./x bench` and the seven maps, each against s1-f's numbers above with a tolerance of
0.15 per access: every benchmark's window at most s1-f's per-access change plus 0.15 (so `writes` at most +1.61 and
`config` at most +0.71 against df1c8ae8a, every other register benchmark and CPU-only window at or below df1c8ae8a's
plus 0.15); the sum over the 55 at or below df1c8ae8a's 3 583.3 M (s1-f 3 554.3 M); the seven maps' worst regret at
most 0.9 % in the group df1c8ae8a, B, and the tip (route.md's rule, Decision 2 there); `generated` equal on all 55;
the listing check; no push before the route on any write form, on every map, feature 14's check of the threading. A miss
goes to the lead ([principles](../../architecture/principles.md#measured-not-assumed)).

### The listing check
Feature 15's ([inline-models.md](inline-models.md#the-listing-check)), unchanged: 0 pushes before the route on all ten
forms of `profile` and of `bench-machine-profile`, and on the seven maps. s1-f passes with `BlockView::read` and
`BlockView::write` `#[inline(always)]` (3 pushes on forms 6 and 7 without the first; 3 to 5 on the word writes of the
g0 and U585-with-SRAM-apart maps without the second), each `#[expect]` reason its measurement.

## Steps
Commits in the author's worktree, which the lead squashes; each compiles, passes `./x check`, and is measured with
`./x bench` and the listing check.
1. `View` with its record, `CallbackRange`, `MemoryView`, `sim::memory::read` and `::write`, the new `Target` fields,
   `Target::absent`, the checks in `All::KEYS`, the region and `Bus::view`; tests and compile tests, beside
   `MemoryMapped`.
2. `Change`, `Bus::write`'s answer from the record, the core's test of a record; `Ram`, `Flash`, and the bench blocks
   as views; every description as the new literal; the loader through `view_mut`; every test chip; `MemoryMapped`,
   `ReadResponse`, `WriteResponse`, and the models' `Peek` deleted; the other authors' test edits as approved; the
   docs; measured against the targets.
3. The seven maps, `bench/numbers.toml`, the listing check.

## Alternatives rejected
- **B: RAM and flash as views, the peripherals on `MemoryMapped`** (`view-study-b`): +0.18 % over the 55, `statemate`
  +2.17 %; two mechanisms. Rejected by the human: option A, one mechanism.
- **The first A, ranges and attributes at run time** (`view-study-a`): +5.14 % over the 55, the register benchmarks +9.4
  % to +27.8 %: the range test 11 to 14 per peripheral access, a computed register stored into the view and loaded back
  4 + 5, a push on every word read; the seven maps' worst regret 14.74 %.
- **B0, the ranges boxed**: a loop in the flash's leaf and a push on every write form, +0.87 % over the 55.
- **The bytes in the model's own field, `View<N>`** (this note's first draft, the prototypes): a callback with `&mut`
  to its model can replace its view during a run, so feature 17's host address needed a refresh after every helper call
  or a named exception whose exit is undefined behavior; models of megabytes built on the stack; the merge rule
  depending on the allocator. The human chose the framework's region.
- **The write callback's answer `Store(v)`, `Accepted`, or `Ignored`** (the second draft), the bus writing the stored
  value: an answer about content the bus had to trust (`ignored-keeps-content`), and a callback that changed another
  register unseen by code tracking. The human chose the handle and its record: the bus sees every byte written.
- **The `sim::target!` macro** (the second draft): Rust can't infer a borrowing model's type, so the macro needed it
  named and a spike; the human chose the literal until the public API for building machines.
- **The size as a type parameter** (`View<N>`, `MemoryView<N>`): `Ram` and `Flash` generic over their size; the
  description holds the size anyway (Decision 13).
- **`MemoryMapped` kept as the tests' seam** (both prototypes): a second mechanism; the model tests call
  `sim::memory::read` and `::write` over `View::of`.
- **Every bench register a callback range** (the first A): the same tick in each; one range per block costs nothing.
- **The bench write without the attribute (s1)**: the bench machine's port writes 1.46 per access cheaper, but the
  seven maps' worst regret 6.02 %, against route.md's rule (Decision 4).

## Risks
- **LLVM's choices**: whether a callback is built in, the unrolled scan, and the threading of the leaf's `Change` are the
  optimizer's; the listing check shows a frame or a lost threading, `./x bench` the rest.
- **The record on a callback's path**: each write through the view widens it, two compares and two stores (est.); a
  callback that writes many bytes pays them per write.
- **A model's ranges are its type's**: a peripheral whose layout depends on a configuration branches in its callbacks
  (Decision 10).
- **A plain register isn't seen by its model**: a model that must react to a write declares a callback; the
  `MemoryView` doc says so.
- **The literal's three fields** can name different models (`ranges-are-the-model-s`); each description's test checks
  them.
- **The test edits are wide** (42 files of descriptions, the oracle files' construction lines, three test models, 15
  of `ReadResponse`, the answers of feature 14); the diff read checks assertions by `git diff -w`.
- **The region's size**: every target's bytes are allocated; untouched pages of a zeroed allocation cost nothing until
  written.

## Mechanisms added, each with what it replaces
`MemoryView`, `View`, and the bus's region: `MemoryMapped`, each model's bytes, and each model's `Peek`.
`CallbackRange` and the unrolled scan: each model's own decode of an offset. The view's record and `Change`:
`WriteResponse`, its promise about content, and feature 14's `Option<TargetId>` payload. `sim::memory::read` and
`::write`: the trait methods a model's tests called. The `Target` literal with `ranges`: today's literal.
`Target::absent`: the dummy's closures. `Bus::view_mut`: the loader's and the tests' writes into a model's bytes.

## What it deletes
`MemoryMapped` and its doc; `ReadResponse`; `WriteResponse` with its approved text and `answer`'s match on it; the
exception `ignored-keeps-content`; the `Peek` impls of `Ram` and `Flash` and the doc models; the bytes of `Ram` and
`Flash`; `Peek<S>`'s field type and `Target`'s optional peek function; `BenchPeripherals`' `MemoryMapped` and `block!`'s
closures; `DUMMY`'s closures; `even-ends` as a named exception.

For the lead: [concept.md](concept.md), [models.md](models.md), [model-api.md](model-api.md) (line 38, the
`MemoryMapped` role), [bench-peripherals.md](bench-peripherals.md), and [slow-path.md](slow-path.md) name `MemoryMapped`
or the models' bytes: a line "replaced by feature 16's views"; [code-tracking.md](code-tracking.md) is a record of
feature 14: a line at `WriteResponse` and `ignored-keeps-content`, "replaced by feature 16's record";
inline-models.md's `# Speed` text is a record of feature 15; bench-board.md's model description says the blocks are
views.

## Open points
1. **A peripheral with plain registers**: no model of this milestone has one; the first U585 peripheral measures its
   view against a callback per register.
2. **A model's work outside an access** (a timer's tick on an event): it reaches its bytes through the bus, not its own
   field; the event API is not this milestone's, and its writes need the same record.
3. **Attributes at run time**, with expiry (Decision 10).

## Decisions
The human's, 2026-12-06, recorded as taken:
1. **Every target provides a view of its window**: option A, the view replaces `MemoryMapped`, one mechanism.
2. **`MemoryView`, with the view of the bytes**: the view holds the data, the ranges carry the attributes, per range.
   With Decision 9, the model's trait has no `view()` and `view_mut()`: a callback gets the view, and host code reaches
   a target's bytes through `Bus::view` and `Bus::view_mut`.
3. **Both callbacks run before the access**, get the access and the view, and may update it; a read callback returns
   its value; a write callback writes through the view (Decision 14).
4. **The bench block's write is `#[inline(always)]`** (s1-f): route.md's rule on the seven maps; its cost, 1.46 per port
   write on the bench machine, inside this note's targets.
5. **The ranges are compile-time constants of the model's type**: `const RANGES` on `MemoryView`, so a chip lists each
   target's ranges as its model's.
6. **The bytes are a fixed-size storage a callback can't replace**, since generated code holds pointers into them: with
   Decision 9, the region's, which no model owns.
7. **A view's data covers what the model backs**; the rest of its window is a callback range.
8. **The bench's tick stays in the model.**
9. **The framework owns the views' bytes**: the bus allocates one region when it is built and lays out every target's
   view in guest-address order; a callback gets `&mut self` and a view handle that changes the bytes but can't replace
   the storage.
10. **Attributes stay compile-time constants of the model's type.** Why, by a timer's `CNT`: computed by a read while
    the timer runs and plain while it is stopped, it would need its read callback switched off and on at run time; that
    is a range valid until an instant, which comes with expiry (`B-view-expiry`); until then `CNT` is a callback range
    whose callback branches on the state.
11. **No macro now**: a target is a `Target { base, size, ranges: Model::RANGES, peek, read, write }` literal, a crate
    interface temporary until the public API for building machines; the macro or a trait-based form is decided then.
12. **The compile-time checks**, each a `const` assertion: the ranges sorted, apart, `start < end`, multiples of 4,
    within the size; each base and size a multiple of 4. `even-ends` retires.
13. **The model owns its size** (2026-12-06, reversing the first Decision 13): `MemoryView` has `const SIZE` (the
    window) and `const BACKED` (the bytes the bus holds, from offset 0; every byte from `BACKED` to `SIZE` lies in a
    range); `Target` has no `size`, its window is `base .. base + M::SIZE`; `Ram<N>`, `Flash<N>`, and `Absent<N>` for
    the dummies, in place of `Target::absent`; the bench blocks back no bytes. Why: a range then never needs to reach
    past a window, and the flash's one range is exact.
14. **Callbacks change the view only through the handle**: for a callback range the framework stores nothing; the write
    callback writes what it takes in through the view (a plain behavior is `view.store(offset, width, value)`) and
    answers `Result<(), BusFault>`; the view records the lowest and highest offset it changed, and after the callback
    the core checks them against its translated ranges, so code tracking is exact, other registers a callback changes
    included. `WriteResponse`, its approved text, and `ignored-keeps-content` go; a flash outside programming stores
    nothing.
15. **`ReadResponse` goes**, a read callback answering `u32`; **`sim::memory::read` and `::write` are public test
    helpers**, one access exactly as the bus makes it; **`Target::absent`** for the dummies.
16. **The type of the range is `CallbackRange`**, which doesn't shadow `core::ops::Range`.
17. **A callback names its range by its index in `RANGES`**, and `CallbackRange` holds `read: bool` and `write: bool` in
    place of the model's keys. Why: the literal's `ranges: Model::RANGES` field has one type for every model, which a
    range generic over the model's keys can't give without a type per target; a callback matches its index against
    named constants of its own, as the example does.
18. **A read callback's changes are tracked by the same record**: on a target with `peek` the leaf reports the view's
    record of a read callback through the read's answer, and the core checks it. Why: a read that clears a register
    changes bytes; without it, code translated from them would stay. It costs only read callbacks of targets with
    `peek`, none in this milestone's chips.
19. **`Change`, one `u16`, in place of feature 14's `Option<TargetId>`**: the id and a flag "the record is in the bus".
    Why: feature 14 measured one scalar against two values, 0.12 % against 10.10 % worst regret, the threading of the
    core's test into each leaf; a plain write keeps its constant answer, and only a callback write of a target with
    `peek` reads the record.
20. **`View`'s public methods are `of`, `bytes`, `load`, and `store`**; a change of many bytes loops `store`. `changed`
    and the constructor over the region are `pub(crate)`, in a second impl block of the same type: the bus builds the
    view, hands it to the callback, reads `changed` after it, and passes the result to the core in `Change`, so
    sim-engine never needs `View`'s internals.

## Changes after the design read
The design read's findings (2026-12-06), each rewriting the section it names, and the human's decisions on them:
1. The framework owns the bytes (Decision 9): the region, `View` as a handle, no `view()` or `view_mut()` on the model,
   `Bus::view` and `view_mut` ([Interfaces](#interfaces)).
2. The size is the description's, `Ram` and `Flash` not generic (Decision 13).
3. No macro: the `Target` literal (Decision 11), its `ranges` field a named exception, `ranges-are-the-model-s`.
4. The checks in `All::KEYS`, `even-ends` retired (Decision 12).
5. The public API completed: the module doc; `View::of`, `bytes`, `load`, and `store` public, `changed` and the
   constructor over the region crate-private (Decision 20); peek is the bus's.
6. Every other author's test edit with its new form, the oracle files' lines as drafts for the human
   ([Tests](#tests-that-decide-done)).
7. The bench write keeps the attribute, and the seven maps get a target (Decision 4, [Speed](#speed)).
8. A `Store` past the bytes: gone with `Store`; a callback's write past its bytes is the view's fault.
9. `MemoryView`'s doc says that a plain write runs no model code.
10. The doc example faults on an access that isn't a word.
11. `sim::memory::write` answers `()`; the record says what changed.
12. The tests the read named: a write callback's fault, a peek of a read-callback range, the scan's misses, `start >=
    end`.
13. The straddle question settled: range ends are multiples of 4.
14. The targets anchored to s1-f with a tolerance of 0.15 per access.
15. "For the lead" names model-api.md, bench-peripherals.md, slow-path.md, and code-tracking.md; why `read` and `write`
    are free functions; `View` has no `Default` (a handle over bytes it doesn't own); the range type is `CallbackRange`.
16. The human's decisions on the second draft: attributes constant (10), no macro (11), the checks (12), the attribute
    (4), `CallbackRange` (16), callbacks through the handle with its record and `WriteResponse` gone (14), and the rest
    as recommended (15); code tracking from the record ([Code tracking](#code-tracking), Decisions 17 to 19);
    `View`'s public impl (Decision 20).

## Changes by the author
Each agreed with the lead, 2026-12-06; the public texts among them are drafts for the human, word for word as in the
code.
1. **No `Peek`** (the human's decision): the trait, `Target`'s `peek`, and feature 14's `Peek` text go. The translator,
   the reset, and host code read code by `Bus::fetch(addr, width)` (crate interface): the view's bytes only, a bus fault
   in a range with a read callback, past the bytes, or outside every window; a fetch never runs a model. The engine,
   which has no chip type, reaches it through `sim::memory::Code`, a sealed, `#[doc(hidden)]` trait only `Bus<C>`
   implements (`Core<I, dyn Code>`). Every target has a translated range; a plain write answers the transfer's
   `Change`, a callback's write its record or `None`.
2. **A read's change** (Decision 18): `Bus::read` answers `Result<(u32, Option<Change>), BusFault>`, host code ignoring
   the change; no second read method. The engine's `Layout::reads_change` is a constant of the chip, `Bus::READS_CHANGE`:
   a target that backs bytes has a range with a read callback (a fetch reads only bytes, and a callback of a target of
   none stores none). Where it holds, the ISA's emitter tests `changed` after every instruction that accesses memory, as
   after a store; no chip of this milestone has such a target, so `generated` stays. Feature 17's patched exit replaces
   both tests.
3. **`Bus::changed` is `Range<u64>` of addresses**: a record can end at 2^32.
4. **The model owns its size** (Decision 13, as the human reversed it): `Target { base, shape: Shape::of::<M>(), read,
   write }`, `Shape` (crate interface) holding the model's `SIZE`, `BACKED`, and `RANGES`, made only by `Shape::of`;
   `ranges-are-the-model-s` becomes `shape-is-the-model-s`.
5. **`MemoryView`'s text with `SIZE` and `BACKED`** (agreed by the human word for word,
   2026-12-06; the code's doc in crates/sim/src/memory/view.rs): the trait's second paragraph opens "The model's type
   names, as constants, the size of its window, `SIZE`; the bytes the bus holds for it from the window's start,
   `BACKED`, its view; and the ranges whose accesses run it, `RANGES`: ..."; `SIZE`: "The bytes of the model's window, a
   multiple of 4."; `BACKED`: "The bytes of the window that the bus holds for the model, from its start: a multiple of
   4, at most `SIZE`; every byte from it to `SIZE` lies in a range of `RANGES`."; `RANGES` adds "each end at most
   `SIZE`". The example's timer declares `SIZE` and `BACKED` 12.
6. **`sim::memory::read` and `::write` are `#[inline(always)]`**, and the bench blocks' target functions named
   `#[inline(always)]` functions in place of closures: measured, the compiler otherwise calls two blocks' reads, whose
   word reads keep a frame.
7. **The region's length compared in place**, the one bounded attempt at step 2's speed miss (sum over the 55 +2.80 %
   against df1c8ae8a; the CPU-only windows +0.8 % to +4.5 %, CoreMark +2.42 %; the register benchmarks +3.5 % to
   +10.6 %). Each leaf sliced its target's bytes out of the region, so the compiler loaded the region's length once
   before the tree, compared it in each leaf, and built the load's address in two adds. Now a leaf's view is the whole
   layout at the target's constant offset, and a target that backs bytes compares the region's length, read in place,
   with the layout's size after its window's check; a target of none compares nothing. Pointer and length per target
   in the bus, as the lead proposed, need `unsafe` (a slice into the bus's own region); measured on the way: a check
   before the tree costs every access of the bench blocks 2 (`poll-short` +2.10 %), a view over the region with the
   offset in its check costs the word reads a compare, an early fault in each leaf on a slice taken before the tree
   gives the bench machine's word reads 3 pushes. `./x bench` against df1c8ae8a: sum over the 55 +0.52 %; the CPU-only
   windows -2.88 % (`crc32`) to +0.66 % (`qrduino`), CoreMark -0.28 %, `statemate` +0.27 %, `arrays-dot` -0.28 %;
   the register benchmarks `items` +0.89 %, `config` +1.56 %, `status` +2.72 %, `timebase` +3.12 %, `registers`
   +3.59 %, `poll-short` +4.70 %, `poll-long` +5.05 %, `writes` +7.29 %; no push before the route on either runner.
   The seven maps (route.md's rule, the group df1c8ae8a, B, and the tip): worst regret of the tip 4.30 % (U585 with
   SRAM apart; the others 2.12 % to 2.64 %), df1c8ae8a 0.45 %, B 1.08 %; no push before the route on any form of any
   map.
8. **The remaining miss is accepted for this feature** (the human's decision, 2026-12-06): the register benchmarks
   above the [targets](#speed), the sum over the 55 above df1c8ae8a's, and the seven maps' worst regret above 0.9 %;
   speed is judged after feature 17.
9. **The oracle harness's lines that read a chip's bytes** (cafab86f8, approved by the human, 2026-12-06): the halt
   check fetches the instruction with `Bus::fetch`, and the output buffer is read through `bus.view(SRAM)`.
10. **`Wide` and `WideCode`** (the human's decision, 2026-12-06): a fetch reads no bytes in a range with a read
    callback, so code can't run on the recording `Wide`, whose targets `Seeing<'_, INDEX>` see every read. `Wide`
    stays for the route and access tests, reads and writes seen, no code; `WideCode` (sim-test-support,
    `wide_code_chip!`) has the same windows and bytes as plain RAMs, for the engine's tests that run code, which no
    longer assert what a target saw.
11. **A refused write over a mark on `Wide` goes** (the human's decision, 2026-12-06): it shortened a target to 0x82
    bytes, and a model owns its window now; the same assertions hold on the ROM of sim-engine's code.rs,
    `a_refused_write_over_translated_code_is_a_bus_fault_and_keeps_the_key`.

## Commits not kept
The commits this note names that neither main nor memory-access holds (e8a27c27f, df1c8ae8a, 4725b7db3, adffae8ef,
341375e50, 0d608ab02, 70aceb50b, 69a1426f9 and cafab86f8) were prototypes, spikes, baselines, or states before a rebase;
they weren't kept, and the numbers here stand.
