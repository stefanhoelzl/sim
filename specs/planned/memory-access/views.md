# Feature 16: every target's view

Status: draft, after its design read; the human's decisions of 2026-12-06 are recorded as taken ([Decisions](#decisions),
1 to 9), the new ones wait for the human (10 to 19); the findings are in ([Changes](#changes-after-the-design-read)).
Milestone: [memory-access](README.md). It builds on feature 15's tip ([inline-models.md](inline-models.md)), and feature
17 ([fast-path.md](fast-path.md)) builds on it. The code it cites is memory-access's at e8a27c27f (features 1 to 15; its
code is df1c8ae8a's, the base of the numbers). Evidence, none of it merged, all in this repository:
- the view study, `target/scratch/view-study.md` of worktree `agent-a3b01d71d42fb4299`: option B (`view-study-b`,
  4725b7db3; its first commit adffae8ef is B0) and option A, the first A (`view-study-a`, 341375e50); scripts and data in
  that worktree's `target/scratch/vs/`;
- the fast-path study, `target/scratch/fastpath-study.md` of worktree `agent-add0d76e449a3feb7`: step 1, A revised on
  the human's direction, `fastpath-step1` (0d608ab02; its first commit 70aceb50b is "s1", the tip "s1-f"); tables and
  scripts in that worktree's `target/scratch/fps/`;
- the ownership prototype, `fastpath-own` (69a1426f9, on `fastpath-merge`): every view's bytes in one region in
  guest-address order, read at constant offsets; its numbers in [fast-path.md](fast-path.md#speed), its files in
  `target/scratch/fps/` of worktree `agent-abbd3f5ccef3fd784`;
- the fast-path profile, `target/scratch/fastpath-profile.md` of worktree `agent-ad790dfb8ec408506`.

Oracle tests: as [feature 13's](route.md), at feature 15's commit.

## Goal
Every target shows the bus a view of its window: the bytes its model backs, and ranges whose accesses run the model's
callbacks. The framework owns every view's bytes: the bus allocates one region when it is built and lays the views out
in it in guest-address order. The bus reads and writes the bytes itself and calls the model only for a range with a
callback, handing it a view handle to its own bytes. One mechanism in place of `MemoryMapped`: RAM, flash, the bench
peripherals, and every test chip are views. The ranges are constants of the model's type, so the bus finds an access's
range by compares against constants, and feature 17 hands the plain ranges to the translator as data. Done when:
- `MemoryView`, `View`, `CallbackRange`, `WriteResponse` with its `Store` answer, `sim::memory::read` and `::write`,
  and `sim::target!` are in sim, their docs word for word as the human agrees them ([Public API](#public-api));
  `MemoryMapped`, `ReadResponse`, and every `impl Peek` of a model are gone;
- `Bus::new` allocates the region, zeroed, with no large value on the stack; `Bus::view` and `Bus::view_mut` give host
  code a target's bytes;
- a chip lists each target once, `sim::target!(State, base, size, peek, Model, |s| place)`, its ranges taken from the
  model's type and checked at compile time ([Interfaces](#interfaces));
- `Ram` and `Flash` (sim-model-bench) are models of no bytes, the flash's write a callback that answers `Ignored`; the
  five bench blocks are each one callback range over its 4 KB, the tick in the model;
- the [targets](#speed) hold, `generated` and the guest cycles are equal, the [listing check](#the-listing-check)
  passes, and `./x bench --write` wrote `bench/numbers.toml` anew;
- the oracle tests pass with their data and assertions unedited; only the [drafted lines](#tests-that-decide-done)
  that build a test chip change, as the human approves them;
- `./x gate` passes.

Out: the fast path (feature 17); attributes that change at run time ([Decisions](#decisions), 12); expiry in a view
(backlog `B-view-expiry`, [ideas](../../backlog/ideas.md)); the bench's time as the framework's; any STM32U585
peripheral; GDB.

## Public API
Each text below is a draft for the human, word for word. The examples are doctests; the author makes them compile
without changing their claims.

**`sim::memory`'s module doc**, in place of today's first paragraph:

```rust
//! Memory: the peripheral API, and the bus that leads transfers to the models of a chip.
//!
//! A model answers the bus as a [`MemoryView`]: the bytes of its window that it backs are a view, which the bus owns
//! and reads and writes itself, and the ranges of its type with a callback run the model, which gets the access and a
//! [`View`] of its bytes. The [`Bus`] of a [`Chip`] type holds the chip's state and one region of every view's bytes,
//! laid out in guest-address order, and leads each naturally aligned [`Transfer`] by its address to a target of the
//! chip's description, by a comparison tree over its windows that the compiler builds. A route miss, an access past a
//! view's bytes with no callback, or a callback's refusal is a bus fault.
```

The module's example becomes a chip of a flash and a RAM described by `sim::target!`, their bytes written through
`Bus::view_mut`, with the same claims as today's.

**`MemoryView`**, in place of `MemoryMapped`:

```rust
/// A model as the bus sees it: ranges of its window whose accesses run the model, and around them bytes that the bus
/// reads and writes alone.
///
/// The bus owns the bytes a target backs, its view. The model's type names the ranges with a callback as constants,
/// [`RANGES`](MemoryView::RANGES): each holds offsets of the window and, per direction, a callback, the model's own key.
/// An access to a range with a callback of its direction runs the callback first, with the access and the [`View`] of
/// the target's bytes, which the callback may read and change. A read callback answers the value read; a write callback
/// answers what the bus does then ([`WriteResponse`]). An access with no callback of its direction reads or writes the
/// bytes and runs no code of the model: a model that must see a write, or must compute a read, declares a callback for
/// it. An access past the bytes with no callback of its direction is a bus fault.
///
/// ```
/// use sim::memory::{Access, BusFault, CallbackRange, MemoryView, View, Width, WriteResponse};
/// use sim::time::Instant;
///
/// /// A timer of three word registers: its counter at offset 0, computed at each read, which a write leaves; its
/// /// reload value at offset 4, plain bytes; its status at offset 8, whose bits a write of 1 clears.
/// #[derive(Clone, Debug, PartialEq)]
/// struct Timer {
///     start: Instant,
/// }
///
/// #[derive(Clone, Copy, Debug)]
/// enum Read { Counter }
///
/// #[derive(Clone, Copy, Debug)]
/// enum Write { Counter, Status }
///
/// impl MemoryView for Timer {
///     type Read = Read;
///     type Write = Write;
///     const RANGES: &'static [CallbackRange<Read, Write>] = &[
///         CallbackRange { start: 0, end: 4, read: Some(Read::Counter), write: Some(Write::Counter) },
///         CallbackRange { start: 8, end: 12, read: None, write: Some(Write::Status) },
///     ];
///
///     fn read(&mut self, _: &mut View<'_>, Read::Counter: Read, access: Access) -> Result<u32, BusFault> {
///         if access.width() != Width::W32 {
///             return Err(BusFault::new());
///         }
///         let ticks = (access.instant().as_ps() - self.start.as_ps()) / 1_000;
///         Ok(ticks as u32)
///     }
///
///     fn write(&mut self, view: &mut View<'_>, callback: Write, access: Access, value: u32)
///         -> Result<WriteResponse, BusFault> {
///         if access.width() != Width::W32 {
///             return Err(BusFault::new());
///         }
///         match callback {
///             Write::Counter => Ok(WriteResponse::Ignored),
///             Write::Status => Ok(WriteResponse::Store(view.load(8, Width::W32)? & !value)),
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
/// assert_eq!(sim::memory::write(&mut timer, &mut view, word(4), 1000), Ok(WriteResponse::Accepted));
/// assert_eq!(sim::memory::read(&mut timer, &mut view, word(4)), Ok(1000));
/// assert_eq!(sim::memory::write(&mut timer, &mut view, word(8), 0b01), Ok(WriteResponse::Store(0b10)));
/// assert_eq!(sim::memory::read(&mut timer, &mut view, word(8)), Ok(0b10));
/// assert_eq!(sim::memory::read(&mut timer, &mut view, Access::new(0, Width::W8, at)), Err(BusFault::new()));
/// assert_eq!(sim::memory::read(&mut timer, &mut view, word(12)), Err(BusFault::new()));
/// ```
///
/// # Speed
/// The bus reads and writes a view's bytes itself, inside the load or store: an access that runs no callback costs the
/// model nothing. The ranges are constants of the model's type, so the bus finds an access's range by compares against
/// constants, and a model of one range or none pays nothing for the search. A callback runs inside every access to its
/// range. A callback that firmware reaches often, such as a status register a driver polls or a FIFO, is marked
/// `#[inline(always)]`, so that the compiler builds it into the access: the answer then costs nothing more, and the
/// access keeps no stack frame. The attribute is the model's choice. Without it, the compiler builds the callback in or
/// calls it, at its own choice; called, it costs about 20 host instructions more per access to its range, and the reads
/// of the chip's other targets keep a frame of 3 pushes as well. Rare work, such as a reconfiguration, may go into a
/// function of its own marked `#[cold]`, so that the inlined part stays small; its call costs the access forms that hold
/// it a push, and each access form the target answers holds a copy of the rest.
pub trait MemoryView {
    /// The key of a read callback, which a range names; [`Infallible`](core::convert::Infallible) for a model with
    /// none.
    type Read: Copy + 'static;
    /// The key of a write callback, which a range names; [`Infallible`](core::convert::Infallible) for a model with
    /// none.
    type Write: Copy + 'static;
    /// The ranges with a callback, sorted by start, apart, each start below its end and both multiples of 4; none for a
    /// model whose accesses all read or write its bytes. A target of a list that breaks one of these doesn't compile.
    const RANGES: &'static [CallbackRange<Self::Read, Self::Write>];

    /// The read callback `callback`, at `access`, with the view of the target's bytes: the value read, zero-extended
    /// from the access's width, in the bus's byte lanes: the byte at offset `k` of the access is the value's bits 8k to
    /// 8k + 7.
    ///
    /// # Errors
    /// A [`BusFault`] where the model answers none.
    fn read(&mut self, view: &mut View<'_>, callback: Self::Read, access: Access) -> Result<u32, BusFault>;

    /// The write callback `callback`, of the low bytes of `value` at `access`, with the view of the target's bytes,
    /// before the bus writes anything: what the bus does then. The byte at offset `k` of the access is the value's bits
    /// 8k to 8k + 7.
    ///
    /// # Errors
    /// A [`BusFault`] where the model takes no write; the bus then writes nothing.
    fn write(&mut self, view: &mut View<'_>, callback: Self::Write, access: Access, value: u32)
        -> Result<WriteResponse, BusFault>;
}
```

**`View`**, the handle:

```rust
/// A target's bytes, as a callback or a model's test reaches them: it reads and changes them, never replaces them.
///
/// The bus owns every target's bytes in one region, which never moves while the bus lives. A callback gets the view of
/// its own target's bytes; host code reaches a target's bytes through [`Bus::view_mut`].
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
pub struct View<'a> { /* private: the region and the target's offset and length in it */ }

impl<'a> View<'a> {
    /// The view of `bytes`, for a model's tests: what the bus hands a callback, over the caller's bytes.
    pub fn of(bytes: &'a mut [u8]) -> Self;
    /// The bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8];
    /// The bytes, to change them.
    pub fn bytes_mut(&mut self) -> &mut [u8];
    /// The value of `width` at `offset`, in the bus's byte lanes.
    ///
    /// # Errors
    /// A [`BusFault`] where the bytes end before the value does.
    pub fn load(&self, offset: u32, width: Width) -> Result<u32, BusFault>;
    /// Writes the low bytes of `value`, of `width`, at `offset`, in the bus's byte lanes.
    ///
    /// # Errors
    /// A [`BusFault`] where the bytes end before the value does; nothing is written then.
    pub fn store(&mut self, offset: u32, width: Width, value: u32) -> Result<(), BusFault>;
}
```

**`CallbackRange`**, named so that it doesn't shadow `core::ops::Range` (Decision 16):

```rust
/// A range of a model's window, offsets `start` to `end`, and its callbacks: the model's key for each direction whose
/// accesses run one, `None` for a direction whose accesses read or write the bytes.
///
/// ```
/// use sim::memory::CallbackRange;
///
/// /// A data register: a read takes the next item, a write stores into the bytes.
/// const DATA: CallbackRange<u8, u8> = CallbackRange { start: 0x10, end: 0x14, read: Some(0), write: None };
/// assert!(DATA.read.is_some() && DATA.write.is_none());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallbackRange<R, W> {
    /// The first offset, a multiple of 4.
    pub start: u32,
    /// The offset past the last, a multiple of 4 above `start`.
    pub end: u32,
    /// The callback of a read in the range.
    pub read: Option<R>,
    /// The callback of a write in the range.
    pub write: Option<W>,
}
```

**The callbacks' answers.** A read callback answers `Result<u32, BusFault>`, the value; `ReadResponse` goes
([Decisions](#decisions), 11). A write callback answers `WriteResponse`, which gains `Store` (Decision 10); its doc
replaces feature 14's:

```rust
/// A target's answer to a write that it takes: a value to store, accepted, or ignored.
///
/// A write callback answers it before the bus writes anything. [`WriteResponse::Store`] has the bus write a value at the
/// access in place of the written one, such as a register's writable bits or its bits that a write of 1 clears; the
/// write is accepted. A `Store` where the view's bytes end before the access does is a bus fault, and nothing is
/// written. [`WriteResponse::Accepted`]: the callback took the value in itself. [`WriteResponse::Ignored`]: the write
/// changes nothing the target holds, such as a flash outside programming or a read-only register. A write that runs no
/// callback stores its value and is accepted. Each answer but the fault completes the write for the core. A write the
/// target refuses is a [`BusFault`] instead.
///
/// The answer is a promise about the target's content: a write it ignores leaves every byte of its view as it was. Code
/// translated from the target's bytes stays valid across an ignored write; an accepted write into the bytes translated
/// discards that code, whether or not the bytes changed.
///
/// ```
/// use sim::memory::WriteResponse;
///
/// assert_ne!(WriteResponse::Store(0), WriteResponse::Accepted);
/// assert_ne!(WriteResponse::Accepted, WriteResponse::Ignored);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WriteResponse {
    /// The bus writes this value, of the access's width, at the access; the write is accepted.
    Store(u32),
    /// The target took the value in.
    Accepted,
    /// The target left its content as it was.
    Ignored,
}
```

**One access on a model, as the bus makes it** (Decision 13):

```rust
/// The read of `access` on `model` over `view`, as the bus makes it: the callback of its range, else the bytes.
///
/// ```
/// # // as MemoryView's example
/// ```
///
/// # Errors
/// The callback's [`BusFault`], or one where the bytes end before the access does and no callback runs.
pub fn read<M: MemoryView>(model: &mut M, view: &mut View<'_>, access: Access) -> Result<u32, BusFault>;

/// The write of `value` at `access` on `model` over `view`, as the bus makes it, and the model's answer: the callback
/// of its range, its answer as given and carried out (a `Store` written), else the bytes written and `Accepted`.
///
/// # Errors
/// The callback's [`BusFault`], or one where the bytes end before the access does and no callback runs, or a `Store`
/// past them; nothing is written then.
pub fn write<M: MemoryView>(model: &mut M, view: &mut View<'_>, access: Access, value: u32)
    -> Result<WriteResponse, BusFault>;
```

They are free functions, not provided methods of the trait: the trait's `read` and `write` are the callbacks, and a
provided method a model could override would let a model replace the bus's own path.

**`sim::target!`** (Decision 14):

```rust
/// The target of a model at `place` of the chip's state, its window `size` bytes at `base`; `peek` where a fetch may
/// read its bytes ahead, `no_peek` where not; `Model` the model's type, whose ranges the target takes.
///
/// ```
/// use sim::memory::{Bus, Chip, Target};
/// # use sim::memory::{Access, BusFault, CallbackRange, MemoryView, View, WriteResponse};
/// # use core::convert::Infallible;
/// # #[derive(Clone, Debug, PartialEq)] struct Ram;
/// # impl MemoryView for Ram {
/// #     type Read = Infallible; type Write = Infallible;
/// #     const RANGES: &'static [CallbackRange<Infallible, Infallible>] = &[];
/// #     fn read(&mut self, _: &mut View<'_>, c: Infallible, _: Access) -> Result<u32, BusFault> { match c {} }
/// #     fn write(&mut self, _: &mut View<'_>, c: Infallible, _: Access, _: u32) -> Result<WriteResponse, BusFault> { match c {} }
/// # }
///
/// #[derive(Clone, Debug, PartialEq)]
/// struct MyChip {
///     ram: Ram,
/// }
///
/// impl Chip for MyChip {
///     type State = Self;
///     const TARGETS: &'static [Target<Self>] = &[sim::target!(MyChip, 0x2000_0000, 0x100, peek, Ram, |c| c.ram)];
/// }
///
/// let mut bus = Bus::<MyChip>::new(MyChip { ram: Ram });
/// bus.view_mut(0x2000_0000).unwrap()[..2].copy_from_slice(&[1, 2]);
/// assert_eq!(bus.view(0x2000_0000).unwrap()[..3], [1, 2, 0]);
/// ```
#[macro_export]
macro_rules! target { /* expands to Target::of::<$model>($base, $size, peek, Reach::new(read, write)) */ }
```

`Peek` stays, as the bus's: no model implements it; its second sentence becomes "A translator reads code ahead of the
run through the bus's, so a target that peeks can be fetched from where the core's memory map lets it execute; it says
nothing more about execution." Its example becomes the bus of a one-target chip.

## Interfaces
Crate interfaces (sim, `sim::memory`), temporary until the public API for building machines, as `Target` is today:

```rust
impl<C: Chip> Bus<C> {
    /// The bus of `state`, with every target's bytes zero, in one region the bus allocates.
    pub fn new(state: C::State) -> Self;                       // as today, now allocating the region (calloc)
    /// The bytes of the target whose window holds `addr`; none where no target does or it backs none.
    pub fn view(&self, addr: u32) -> Option<&[u8]>;
    /// The same, to change them: the loader and the tests write a chip's bytes through it.
    pub fn view_mut(&mut self, addr: u32) -> Option<&mut [u8]>;
}

/// The functions of the chip's state `S` that reach the model `M` for the bus: a read and a write; `sim::target!`
/// makes them, and a chip's author may.
#[derive(Debug)]
pub struct Reach<S, M> { /* private: two fn pointers over (S, View), and PhantomData<M> */ }
impl<S, M: MemoryView> Reach<S, M> {
    pub const fn new(read: fn(&mut S, &mut View<'_>, Access) -> Result<u32, BusFault>,
                     write: fn(&mut S, &mut View<'_>, Access, u32) -> Result<WriteResponse, BusFault>) -> Self;
}

impl<S> Target<S> {
    /// The target of the model `M`, `size` bytes at `base`, its ranges `M::RANGES`, checked at compile time.
    pub const fn of<M: MemoryView>(base: u32, size: u32, peek: Peeks, reach: Reach<S, M>) -> Self;
    /// A window with no model: every access a bus fault (the bench machine's dummies).
    pub const fn absent(base: u32, size: u32) -> Self;
    pub const fn base(&self) -> u32;
    pub const fn size(&self) -> u32;
}
pub enum Peeks { Yes, No }                                    // the macro's `peek` and `no_peek`
// Target's fields become private (C-STRUCT-PRIVATE): a chip makes a target only by `of` or `absent`.
```

**The region.** `Bus::new` computes, from the description, each target's bytes and their offset in one region, in
guest-address order with no gap: a target's bytes are its window up to the start of a last range that runs callbacks
both ways to the window's end (the bench block: none; RAM and flash: the window). The offsets are constants of the chip's
type, computed by the compiler beside `All::KEYS`; the bus allocates the region zeroed (`calloc`, untouched pages cost
nothing), so no state of megabytes is built on the stack, and a model holds no bytes. The region is a private field of
`Bus`; `Bus::new`, a clone, and `Core::bus_mut` (which takes a fresh code key) are the only ways to a new one, so it
never moves while a run borrows the core. The bus's leaf hands the callback a `View` of the region at the target's
constant offset; the bus's own load and store check once against the region's end, as the ownership prototype measured
([fast-path.md](fast-path.md#speed)).

**The size is the description's** (Decision 15): `sim::target!` takes the window's size as today's literals do, so
`Ram` and `Flash` stay types of no parameter, and one `Ram` serves any size; the model's type gives the ranges, which
`Target::of` checks against the size.

**The checks**, each a `const` assertion (Decision 17): in `Target::of`'s associated constant, `M::RANGES` sorted, apart,
each `start < end`, both multiples of 4, the last end at most `size`; in `All::KEYS`, beside its sorted-and-apart
check, each base and size a multiple of 4. A range then never straddles an access, since a naturally aligned transfer of
at most 4 bytes lies in one word.

**The macro names the model's type**: a borrowing value such as the bench block's `s.peripherals.block(b)` has a type
the macro can't infer from the place; with the type named, `Target::of::<Model>` takes its ranges and the closures call
`sim::memory::read::<Model>`. The first commit compiles the macro on RAM, the flash, and the bench blocks before any
model moves ([Steps](#steps)); a trait per target with an associated function in place of the closures is the fallback,
at the cost of a type per target.

Private (sim): `range::<M>(offset)`, the scan of `M::RANGES`, which the compiler unrolls into compares with immediates
or folds away; the leaf as today, its `answer` taking `Store` as `Accepted`.

## Today, and what it becomes
| Today (e8a27c27f) | Becomes | Crate |
|---|---|---|
| `MemoryMapped`, its doc and `# Speed` (memory.rs:175-248) | `MemoryView` | sim, public |
| `ReadResponse` (memory.rs:330-361) | deleted: a read callback answers `u32` | sim, public |
| `WriteResponse { Accepted, Ignored }` (memory.rs:363-383) | gains `Store(u32)`, its doc | sim, public |
| `Peek`'s doc (memory.rs:251-280), its impls on `Ram`, `Flash`, and the doc models | the bus's only, its doc | sim, public |
| none | `View`, `CallbackRange`, `sim::memory::read` and `::write`, `sim::target!` | sim, public |
| `Bus { state }` (memory.rs:733) | `Bus { state, region }`, `view`, `view_mut` | sim |
| `Target`'s pub fields and literals (memory.rs:416-436), 42 files | `Target::of`, `absent`, `base`, `size`, `Reach`; private fields | sim |
| `Ram`, `Flash` holding a `Vec<u8>`, as `MemoryMapped` and `Peek` (sim-model-bench memory.rs:79-180) | models of no bytes; the flash's write a callback answering `Ignored` | sim-model-bench |
| the CPU-only constructor copies segments into the models (cpu_only.rs) | into `Bus::view_mut` after `Bus::new` | sim-model-bench |
| `BenchPeripherals` as `MemoryMapped`, `block!` closures (peripherals.rs:184, machine.rs:96-108) | one callback range per block, `BlockView`, `sim::target!` | sim-model-bench |
| `DUMMY` (machine.rs:86) | `Target::absent` | sim-model-bench |

## How it works
```text
 Bus::new(state) ──► region: every target's bytes, zero, in guest-address order (offsets: constants of C)
 Bus::read(t) ──► tree leaf of target i ──► range::<M>(offset): compares against M::RANGES
                                               │ a range with a read callback       │ none
                                               ▼                                    ▼
                               M::read(view of i's bytes, key, access) ──► value  region[at_i + offset] ──► value
                                                                                   past i's bytes ──► BusFault
 Bus::write(t, v) ──► leaf ──► range ──► a write callback? ──yes──► M::write(view, key, access, v)
                                              │ no                    ├► Store(w): region ◄── w; Accepted
                                              ▼                       ├► Accepted ──► answer
                                       region ◄── v; Accepted         └► Ignored  ──► answer (nothing written)
```
- **The ranges are constants.** The scan unrolls into compares against immediates: the bench block's one range over its
  4 KB folds into the window's own check; RAM's empty list folds away; the flash's one range over its bytes makes every
  write call its callback, which the compiler builds in and folds to `Ignored`, so no RAM write pays for a flash store
  that can't happen. Run-time ranges, the first A, cost 11 to 14 per peripheral access ([Alternatives](#alternatives-rejected)).
- **A read callback answers the value**; the bus doesn't store it into the bytes and load it back (the first A's 4 + 5).
- **What a callback gets**: `&mut self`, the model; the view of its target's bytes, which it reads and changes; the
  access, with offset, width, and instant; and its range's key. The view can't replace the bytes, so no model code
  moves them.
- **A plain access runs no model code.** A register whose write must be seen, or whose read is computed, has a callback;
  a plain register changed by a store is not seen by its model until a callback reads it
  ([FAILED_APPROACHES.md](../../../FAILED_APPROACHES.md), "A cached view over a plain register").
- **Peek** reads the region's bytes of a target declared `peek`; the bus's `answer` gives `Some(id)` only for such a
  target.
- **Code tracking** is feature 14's: a `Store` is accepted; an `Ignored` writes nothing.

## Invariants
- Instants, transfers and their order, faults at the access's address, values masked both ways, and changes of code:
  the same functions, tested by the same tests. Determinism: nothing new; a callback runs once per access, before it.
- **The bytes by structure**: the region is the bus's private field; no model holds bytes, and a `View` reaches them
  without owning them, so no model code can move, replace, or resize them.
- **The ranges by construction**: the checks above, at compile time.

### Invariants not enforced by types
- **`ignored-keeps-content`** (code-tracking.md) stays, its sites now the `Ignored` arm of `sim::memory::write` and the
  flash's write callback; a callback that answers `Ignored` and changed its bytes through the view leaves stale code.
- **`even-ends`** goes where Decision 17 is taken: `All::KEYS` asserts every base and size at compile time; the
  description tests stay, passing by construction. Without Decision 17 it stays.
- **`space-is-the-core`**, **`rare-from-scratch`**: unchanged.

## Coverage
- `sim::memory::read` and `::write` are generic over the model; coverage counts one instance. One test model of sim's
  tests reaches every arm in one instance: a plain range read and written, a read callback, a write callback answering
  each of `Store`, `Accepted`, and `Ignored`, a `Store` past the bytes, a callback's fault, and an access past the bytes
  with no callback, by direction. `range` is reached through them; the bus's leaf, through a chip of that model.
- The checks are associated constants; the compile tests show each error.
- `View` and the region's layout aren't generic over a model; their unit tests reach every method.

## Tests that decide "done"
- **Oracle tests:** as listed; no data, count, or assertion changes; all 58 benchmark tests with their stored cycles,
  the code-in-RAM firmware at every slicing, and the `flushes` test (2 and 79).
- **New**, the author's: the test model above through `read` and `write`, among them a write callback's fault writes
  nothing, a `Store` past the bytes is a fault and writes nothing, and a `Store` masked to the access's width; the scan
  that misses before the first range, between two, and past the last; a peek of a range with a read callback gives the
  bytes, not the callback; the region's layout of a chip of three adjacent RAMs, a block of no bytes, and a dummy;
  `Bus::view` and `view_mut` at each target's first and last byte and past it; a clone's region apart from the
  original's; the compile tests (ranges out of order, overlapping, `start >= end`, an end past the size, a start, end,
  base, or size not a multiple of 4); `Target::absent` faults both ways; the bench blocks' answers through the bus
  equal df1c8ae8a's (their unit tests, the call edited).
- **Other authors' tests this feature edits**: the drafts below, for the human; the author writes them uncommitted, the
  lead commits them after the approval. A model of no bytes is `Ram` or `Flash`; a test's bytes are written after
  `Bus::new` through `bus.view_mut(BASE)`.
  - **The oracle files**, the lines that build a chip only:

| File:lines (e8a27c27f) | Today | Becomes |
|---|---|---|
| sim-engine tests/props carry.rs:281-282, cases.rs:374-376, flags.rs:242-244, sim-isa-armv8m tests/isa/main.rs:597-599 | the state's fields `code: Flash, ram: Ram` (and `extra`, `below`, `above`) | unchanged: `Ram` and `Flash` are models of no bytes |
| carry.rs:308-309, cases.rs:440-442, flags.rs:277-279 | `code: Flash::new(bytes), ram: Ram::new(vec![0x81; SIZE])` | `code: Flash, ram: Ram`, then `bus.view_mut(CODE).unwrap()[..bytes.len()].copy_from_slice(&bytes)` and `bus.view_mut(RAM).unwrap().fill(0x81)` |
| isa main.rs:635-637 | `below: Ram::new(vec![0; …]), code: Flash::new(vec![0; …]), above: Ram::new(…)` | `below: Ram, code: Flash, above: Ram`: the region starts zero |
| the same files' descriptions | `Target { base, size, peek: Some(…), read: …, write: … }` | `sim::target!(Memories, CODE, CODE_SIZE, peek, Flash, \|m\| m.code)` and likewise |

  - sim tests/unit/route.rs:21, `target::<INDEX>` recording into the state `Seen`: a model `Recorder<'a, const INDEX:
    u32>(&'a mut Seen)` of one callback range over its window both ways, `sim::target!(Seen, base, size, no_peek,
    Recorder<'_, INDEX>, |s| Recorder(s))`; its claims unedited;
  - sim tests/unit/bus.rs:43-56 and :259-272, `EVERYWHERE`, and sim-isa-armv8m tests/unit/align.rs:44-57 and :175: a
    model `Half<const BASE: u32>` over `Everywhere`, one callback range both ways, its read `e.read(BASE, access)`, its
    write `Accepted`;
  - sim tests/unit/bus.rs:228 and models.rs:80, sim-engine tests/unit/instants.rs:34, `Recorder` of `MemoryMapped`:
    a `MemoryView` of one callback range, recording as before;
  - sim-test-support src/wide.rs:94-108, `WideTarget<INDEX>`: a model `Seeing<'a, const INDEX: usize>(&'a mut Vec<…>)`
    of one callback range both ways, which records and then answers `view.load` or `Store(value)`; `peek`;
  - the ROM chips, `struct Rom` of sim-engine tests/unit/code.rs:674 and the compile tests core_literal.rs,
    core_bus_assigned.rs, core_of_another_chip.rs, chip_state_of_another_type.rs: `Bus::<Rom>::new(Flash)`, then the
    breakpoints written through `view_mut`; the `.stderr` files regenerated;
  - the rest of the 42 files of `Target` literals (sim's tests/unit bus, code, route, tree, wide, answers, models and
    tests/compile; sim-engine's tests/unit and tests/compile; the ISA's src/translate/tests.rs and tests/unit;
    sim-model-cortex-m's src/breakpoints.rs and lib.rs; sim-vectors' src/rules/reads.rs): `sim::target!` with `Ram`
    or `Flash`, and the bytes through `view_mut`;
  - `ReadResponse::new(v)` to `v`, 15 files; `Ram`'s and `Flash`'s own tests call `sim::memory::read` and `::write`
    over a `View::of`, their claims unedited;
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
- Step 1 keeps the bytes in the models; the region moves them into the bus. The ownership prototype measured that
  move on feature 17's map: within 0.01 per access on CoreMark, `statemate`, and `arrays-dot`, -0.25 on
  `membench-code`, the helpers 38 bytes smaller ([fast-path.md](fast-path.md#speed)). Step 3 measures it here.
- Code: s1-f's helpers 1 219 bytes on the CPU-only machine and 4 496 on the bench machine, against 1 246 and 4 662.

Targets, measured at step 3 with `./x bench` and the seven maps, each against s1-f's numbers above with a tolerance of
0.15 per access: every benchmark's window at most s1-f's per-access change plus 0.15 (so `writes` at most +1.61 and
`config` at most +0.71 against df1c8ae8a, every other register benchmark and CPU-only window at or below
df1c8ae8a's plus 0.15); the sum over the 55 at or below df1c8ae8a's 3 583.3 M (s1-f 3 554.3 M);
the seven maps' worst regret at most 0.9 % in the group df1c8ae8a, B, and the tip (route.md's rule, Decision 2 there);
`generated` equal on all 55; the listing check. A miss goes to the lead
([principles](../../architecture/principles.md#measured-not-assumed)).

### The listing check
Feature 15's ([inline-models.md](inline-models.md#the-listing-check)), unchanged: 0 pushes before the route on all ten
forms of `profile` and of `bench-machine-profile`, and on the seven maps. s1-f passes with `BlockView::read` and
`BlockView::write` `#[inline(always)]` (3 pushes on forms 6 and 7 without the first; 3 to 5 on the word writes of the
g0 and U585-with-SRAM-apart maps without the second), each `#[expect]` reason its measurement.

## Steps
Commits in the author's worktree, which the lead squashes; each compiles, passes `./x check`, and is measured with
`./x bench` and the listing check.
1. `View`, `CallbackRange`, `MemoryView`, `WriteResponse::Store`, `sim::memory::read` and `::write`, `Reach`,
   `Target::of` with its checks, `Target::absent`, `sim::target!` compiled on RAM, the flash, and the bench blocks (the
   macro's spike: a miss goes to the lead with the fallback), the region and `Bus::view`; tests and compile tests,
   beside `MemoryMapped`.
2. `Ram`, `Flash`, and the bench blocks as views; every description by `sim::target!`; the loader through
   `view_mut`; every test chip; `MemoryMapped`, `ReadResponse`, and the models' `Peek` deleted; the other authors'
   test edits as approved; the docs.
3. The seven maps, `bench/numbers.toml`, the listing check.

## Alternatives rejected
- **B: RAM and flash as views, the peripherals on `MemoryMapped`** (`view-study-b`): +0.18 % over the 55, `statemate`
  +2.17 %; two mechanisms. Rejected by the human: option A, one mechanism.
- **The first A, ranges and attributes at run time** (`view-study-a`): +5.14 % over the 55, the register benchmarks +9.4
  % to +27.8 %: the range test 11 to 14 per peripheral access, a computed register stored into the view and loaded back
  4 + 5, a push on every word read; the seven maps' worst regret 14.74 %.
- **B0, the ranges boxed**: a loop in the flash's leaf and a push on every write form, +0.87 % over the 55.
- **The bytes in the model's own field, `View<N>`** (this note's first draft, the prototypes): a callback with `&mut`
  to its model can replace its view during a run (`mem::replace`), so feature 17's host address needed a refresh after
  every helper call or a named exception whose exit is undefined behavior; models of megabytes built on the stack; the
  merge rule depending on where the allocator put two views. The human chose the framework's region.
- **The size as a type parameter** (`View<N>`, `MemoryView<N>`): `Ram` and `Flash` generic over their size, a type per
  size of each test chip; the description holds the size anyway (Decision 15).
- **`MemoryMapped` kept as the tests' seam** (both prototypes): a second mechanism; the model tests call
  `sim::memory::read` and `::write` over `View::of`.
- **Every bench register a callback range** (the first A): the same tick in each; one range per block costs nothing.
- **A separate answer type `Then`** (the prototypes): a second term for one concept (Decision 10).
- **The bench write without the attribute (s1)**: the bench machine's port writes 1.46 per access cheaper, but the
  seven maps' worst regret 6.02 %, against route.md's rule (Decision 18).

## Risks
- **LLVM's choices**: whether a callback is built in, and the unrolled scan, are the optimizer's; the listing check shows
  a frame, `./x bench` the rest.
- **A model's ranges are its type's**: a peripheral whose layout depends on a configuration branches in its callbacks;
  attributes that change at run time are Decision 12's.
- **A plain register isn't seen by its model**: a model that must react to a write declares a callback; the
  `MemoryView` doc says so.
- **The test edits are wide** (42 files of descriptions, the oracle files' construction lines, three test models, 15
  of `ReadResponse`); the diff read checks assertions by `git diff -w`.
- **The macro**: a borrowing model's type is named by hand; a wrong type is a compile error.
- **The region's size**: every target's bytes are allocated; untouched pages of a zeroed allocation cost nothing until
  written.

## Mechanisms added, each with what it replaces
`MemoryView`, `View`, and the bus's region: `MemoryMapped`, each model's bytes, and each model's `Peek`.
`CallbackRange` and the unrolled scan: each model's own decode of an offset. `WriteResponse::Store`: a model's own masking
of a register write. `sim::memory::read` and `::write`: the trait methods a model's tests called. `sim::target!`,
`Target::of`, and `Reach`: `Target` literals with their closures. `Target::absent`: the dummy's closures.
`Bus::view_mut`: the loader's and the tests' writes into a model's bytes.

## What it deletes
`MemoryMapped` and its doc; `ReadResponse`; the `Peek` impls of `Ram` and `Flash` and the doc models; the bytes of
`Ram` and `Flash`; `Target`'s pub fields and every literal; `BenchPeripherals`' `MemoryMapped` and `block!`'s
closures; `DUMMY`'s closures; `even-ends` as a named exception where Decision 17 is taken.

For the lead: [concept.md](concept.md), [models.md](models.md), [model-api.md](model-api.md) (line 38, the
`MemoryMapped` role), [bench-peripherals.md](bench-peripherals.md), and [slow-path.md](slow-path.md) name `MemoryMapped`
or the models' bytes: a line "replaced by feature 16's views"; inline-models.md's `# Speed` text is a record of feature
15; bench-board.md's model description says the blocks are views.

## Open points
1. **A peripheral with plain registers**: no model of this milestone has one; the first U585 peripheral measures its
   view against a callback per register.
2. **A model's work outside an access** (a timer's tick on an event): it reaches its bytes through the bus, not its own
   field; the event API is not this milestone's.
3. **Attributes at run time** (Decision 12).

## Decisions
The human's, 2026-12-06, recorded as taken:
1. **Every target provides a view of its window**: option A, the view replaces `MemoryMapped`, one mechanism.
2. **`MemoryView`, with the view of the bytes**: the view holds the data, the ranges carry the attributes, per range.
   With Decision 9, the model's trait has no `view()` and `view_mut()`: a callback gets the view, and host code reaches
   a target's bytes through `Bus::view` and `Bus::view_mut`.
3. **Both callbacks run before the access**, get the access and the view (data and attributes), and may update it; a
   read callback returns its value; a write callback answers `Store(v)`, `Accepted`, or `Ignored`.
4. **The ranges are compile-time constants of the model's type**: `const RANGES` on `MemoryView`; the target takes
   them from the model's type, `Target::of::<M>(base, accessor)`, so a chip lists each target once.
5. **The bytes are a fixed-size storage a callback can't replace**, since generated code holds pointers into them: with
   Decision 9, the region's, which no model owns.
6. **A view's data covers what the model backs**; the rest of its window is a callback range.
7. **Expiry is deferred**, backlog `B-view-expiry`.
8. **The bench's tick stays in the model.**
9. **The framework owns the views' bytes** (the human, after the design read, in place of the bytes as the model's own
   field): the bus allocates one region when it is built and lays out every target's view in guest-address order; a
   callback gets `&mut self` and a view handle that changes the bytes but can't replace the storage; the model declares
   its ranges and the description its size.

New, for the human, each with its recommendation:
10. **The write callback's answer is `WriteResponse`, with `Store(u32)` added**, as drafted. Recommended. Why: the type
    exists with the meaning, `#[non_exhaustive]` for a later answer; `sim::memory::write` returns the model's answer as
    given (a `Store` carried out), so every arm is reachable there, and the bus's leaf maps `Store` to accepted. A
    separate type (the prototypes' `Then`) would make the bus's own answer exact at the cost of a second term.
11. **`ReadResponse` goes**: a read callback answers `Result<u32, BusFault>`. Recommended. Why: the human's "a read
    callback returns its value"; the struct wraps one `u32`.
12. **Attributes are constants of the type in this feature**: the view handle changes bytes, not ranges. Recommended.
    Why: a range that turns plain or gains a callback at run time makes the bus read an attribute word on every access
    (the first A's 11 to 14) and feature 17's map run-time data; the human's "the handle can change attributes" waits
    for a model that needs it, measured then.
13. **`sim::memory::read` and `::write`**, public, over a `View::of` the caller's bytes: the models' test seam.
    Recommended. Why: `MemoryMapped`'s methods were the tests' seam; the bus's own path is the one to test, and free
    functions can't be overridden by a model.
14. **`sim::target!(State, base, size, peek | no_peek, Model, |s| place)`** for `Target::of::<M>(base, accessor)`, the
    model's type named. Recommended. Why: Rust's `const fn` can't make the target's functions from a run-time accessor
    without naming `M` in `Target`'s type, a borrowing model's type can't be inferred, and `unsafe` to erase the type
    is out of sim; `Reach::new` is public, so a chip can write the two functions by hand.
15. **The size is the description's**, not the model's type: `Ram` and `Flash` take no size parameter. Recommended.
    Why: the bus's tree needs every window's size as a constant of the description anyway; a type per size is type
    gymnastics for RAMs that differ only in size.
16. **`CallbackRange`** for the range type. Recommended. Why: `Range` shadows `core::ops::Range` in every model.
17. **Compile-time checks**, each a `const` assertion needing the human's approval: `M::RANGES` sorted, apart, `start <
    end`, multiples of 4, within the size (in `Target::of`); each base and size a multiple of 4 (in `All::KEYS`), which
    retires `even-ends`. Recommended. Why: an unsorted list makes the scan answer the wrong range silently; word
    boundaries settle the straddle question; the base and size are constants there, so the check costs nothing.
18. **The bench block's write `#[inline(always)]`** (s1-f). Recommended, in place of this note's first draft. Why:
    route.md's Decision 2 judges a change on the seven maps; without the attribute the g0 and U585-with-SRAM-apart maps
    call `write_block` (worst regret 6.02 % against 0.82 %); the cost is 1.46 per port write on the bench machine
    (`writes` +2.43 % of its window), the price of the human's rule, inside this note's targets.
19. **`Target::absent(base, size)`** for a window with no model: the dummies. Recommended. Why: a dummy has no model;
    a model type for each is type gymnastics for a test machine.

## Changes after the design read
The design read's findings (2026-12-06), each rewriting the section it names; 1 and 2 the human's:
1. The framework owns the bytes (Decision 9): the region, `View` as a handle, no `view()` or `view_mut()` on the model,
   `Bus::view` and `view_mut` ([Interfaces](#interfaces)).
2. The size is the description's, `Ram` and `Flash` not generic (Decision 15).
3. The macro names the model's type; step 1 compiles it first, the fallback named (Decision 14, [Steps](#steps)).
4. The checks split: base and size in `All::KEYS`, the ranges in `Target::of` with `start < end` and multiples of 4,
   before `even-ends` goes (Decision 17).
5. The public API completed: the module doc, `View::of`, `load`, `store`, `Target::base` and `size`, `Reach::new` and
   its `Debug`, `sim::target!` with its doc and example; peek is the bus's.
6. Every other author's test edit with its new form, the oracle files' lines as drafts for the human
   ([Tests](#tests-that-decide-done)).
7. The bench write keeps the attribute, and the seven maps get a target (Decision 18, [Speed](#speed)).
8. A `Store` past the bytes is a bus fault that writes nothing, tested.
9. `MemoryView`'s doc says that a plain write runs no model code.
10. The doc example faults on an access that isn't a word; the unused import goes.
11. `sim::memory::write` returns the model's answer as given, `Store` included (Decision 10).
12. The tests the read named: a write callback's fault, a peek of a read-callback range, the scan's misses, `start >=
    end`.
13. The straddle question settled: range ends are multiples of 4.
14. The targets anchored to s1-f with a tolerance of 0.15 per access.
15. "For the lead" names model-api.md, bench-peripherals.md, and slow-path.md; why `read` and `write` are free
    functions; `View` has no `Default` (a handle over bytes it doesn't own); `Range` renamed `CallbackRange`.
