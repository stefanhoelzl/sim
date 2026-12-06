# Feature 16: every target's view

Status: draft; the human's decisions of 2026-12-06 are recorded as taken ([Decisions](#decisions), 1 to 8), the new
ones wait for the human (9 to 15). Milestone: [memory-access](README.md). It builds on feature 15's tip
([inline-models.md](inline-models.md)), and feature 17 ([fast-path.md](fast-path.md)) builds on it. The code it cites is
memory-access's at e8a27c27f (features 1 to 15; its code is df1c8ae8a's, the base of the numbers). Evidence, none of it
merged, all in this repository:
- the view study, `target/scratch/view-study.md` of worktree `agent-a3b01d71d42fb4299`: option B (`view-study-b`,
  4725b7db3; its first commit adffae8ef is B0) and option A, the first A (`view-study-a`, 341375e50); scripts and data in
  that worktree's `target/scratch/vs/`;
- the fast-path study, `target/scratch/fastpath-study.md` of worktree `agent-add0d76e449a3feb7`: step 1, A revised on
  the human's direction, `fastpath-step1` (0d608ab02; its first commit 70aceb50b is "s1", the tip "s1-f"); tables and
  scripts in that worktree's `target/scratch/fps/`;
- the fast-path profile, `target/scratch/fastpath-profile.md` of worktree `agent-ad790dfb8ec408506`.

Oracle tests: as [feature 13's](route.md), at feature 15's commit.

## Goal
Every target shows the bus a view of its window: the bytes its model backs, and ranges whose accesses run the model's
callbacks. The bus reads and writes the bytes itself and calls the model only for a range with a callback. One mechanism
in place of `MemoryMapped`: RAM, flash, the bench peripherals, and every test chip are views. The ranges are constants
of the model's type, so the bus finds an access's range by compares against constants, and feature 17 can hand the
plain ranges to the translator as data. Done when:
- `MemoryView`, `View`, `Range`, and `WriteResponse` with its `Store` answer are in `sim::memory`, their docs word for
  word as the human agrees them ([Public API](#public-api)); `MemoryMapped`, `ReadResponse`, and every `impl Peek` of a
  model are gone;
- a chip lists each target once, `sim::target!(State, base, peek, |s| place)`, its window and ranges taken from the
  model's type ([Interfaces](#interfaces));
- `Ram` and `Flash` (sim-model-bench) are views of their bytes, the flash's write a callback that answers `Ignored`; the
  five bench blocks are each one callback range over its 4 KB with a view of no bytes, the tick in the model;
- the [targets](#speed) hold, `generated` and the guest cycles are equal, the [listing check](#the-listing-check)
  passes, and `./x bench --write` wrote `bench/numbers.toml` anew;
- the oracle tests pass with their data and assertions unedited; only the lines that describe a test chip change
  ([Tests](#tests-that-decide-done));
- `./x gate` passes.

Out: the fast path (feature 17); expiry in a view (backlog `B-view-expiry`, [ideas](../../backlog/ideas.md), the human,
2026-12-06); the bench's time as the framework's (the tick stays in the model, the human, 2026-12-06); any STM32U585
peripheral; GDB.

## Public API
Each text below is a draft for the human, word for word. `sim::memory`'s module doc and its example follow it (a chip
of a flash and a RAM as views); the examples are doctests, which the author makes compile without changing their
claims.

**`MemoryView`**, in place of `MemoryMapped`:

```rust
/// A model as the bus sees it: a view of the bytes it backs, and ranges of its window whose accesses run the model.
///
/// The view holds the bytes the model backs, offsets 0 to `N` of its window. The bus reads and writes them itself; the
/// model reads and changes them through [`view`](MemoryView::view) and [`view_mut`](MemoryView::view_mut).
/// [`RANGES`](MemoryView::RANGES) are constants of the model's type: each names offsets of the window and, per
/// direction, a callback, the model's own key. An access to a range with a callback of its direction runs the callback
/// first, with the access; the callback may change the model and its view. A read callback answers the value read; a
/// write callback answers what the bus does then ([`WriteResponse`]). An access with no callback of its direction reads
/// or writes the view's bytes. The window is the view's bytes and, past them, the ranges up to the last one's end; an
/// access past the bytes with no callback of its direction is a bus fault.
///
/// ```
/// use core::convert::Infallible;
/// use sim::memory::{Access, BusFault, MemoryView, Range, View, Width, WriteResponse};
/// use sim::time::Instant;
///
/// /// A timer: its counter at offset 0, computed at each read, which a write leaves; its reload value at offset 4,
/// /// plain bytes; its status at offset 8, whose bits a write of 1 clears.
/// #[derive(Clone, Debug, PartialEq)]
/// struct Timer {
///     view: View<12>,
///     start: Instant,
/// }
///
/// #[derive(Clone, Copy, Debug)]
/// enum Read { Counter }
///
/// #[derive(Clone, Copy, Debug)]
/// enum Write { Counter, Status }
///
/// impl MemoryView<12> for Timer {
///     type Read = Read;
///     type Write = Write;
///     const RANGES: &'static [Range<Read, Write>] = &[
///         Range { start: 0, end: 4, read: Some(Read::Counter), write: Some(Write::Counter) },
///         Range { start: 8, end: 12, read: None, write: Some(Write::Status) },
///     ];
///
///     fn view(&self) -> &View<12> {
///         &self.view
///     }
///
///     fn view_mut(&mut self) -> &mut View<12> {
///         &mut self.view
///     }
///
///     fn read(&mut self, Read::Counter: Read, access: Access) -> Result<u32, BusFault> {
///         let ticks = (access.instant().as_ps() - self.start.as_ps()) / 1_000;
///         Ok(ticks as u32)
///     }
///
///     fn write(&mut self, callback: Write, _: Access, value: u32) -> Result<WriteResponse, BusFault> {
///         match callback {
///             Write::Counter => Ok(WriteResponse::Ignored),
///             Write::Status => {
///                 let status = u32::from_le_bytes(self.view.bytes()[8..12].try_into().unwrap());
///                 Ok(WriteResponse::Store(status & !value))
///             }
///         }
///     }
/// }
///
/// let mut timer = Timer { view: View::zeroed(), start: Instant::from_ps(0) };
/// timer.view_mut().bytes_mut()[8] = 0b11;
/// let at = Instant::from_ps(5_000);
/// let word = |offset| Access::new(offset, Width::W32, at);
/// assert_eq!(sim::memory::read(&mut timer, word(0)), Ok(5));
/// assert_eq!(sim::memory::write(&mut timer, word(4), 1000), Ok(WriteResponse::Accepted));
/// assert_eq!(sim::memory::read(&mut timer, word(4)), Ok(1000));
/// assert_eq!(sim::memory::write(&mut timer, word(8), 0b01), Ok(WriteResponse::Accepted));
/// assert_eq!(sim::memory::read(&mut timer, word(8)), Ok(0b10));
/// assert_eq!(sim::memory::read(&mut timer, word(12)), Err(BusFault::new()));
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
pub trait MemoryView<const N: usize> {
    /// The key of a read callback, which a range names; [`Infallible`](core::convert::Infallible) for a model with
    /// none.
    type Read: Copy + 'static;
    /// The key of a write callback, which a range names; [`Infallible`](core::convert::Infallible) for a model with
    /// none.
    type Write: Copy + 'static;
    /// The ranges with a callback, sorted by start, apart; none for a model whose accesses all read or write its view.
    /// A target of a list that isn't sorted, or whose ranges overlap, doesn't compile.
    const RANGES: &'static [Range<Self::Read, Self::Write>];

    /// The view.
    fn view(&self) -> &View<N>;

    /// The view, to change its bytes.
    fn view_mut(&mut self) -> &mut View<N>;

    /// The read callback `callback`, at `access`: the value read, zero-extended from the access's width, in the bus's
    /// byte lanes: the byte at offset `k` of the access is the value's bits 8k to 8k + 7.
    ///
    /// # Errors
    /// A [`BusFault`] where the model answers none.
    fn read(&mut self, callback: Self::Read, access: Access) -> Result<u32, BusFault>;

    /// The write callback `callback`, of the low bytes of `value` at `access`, before the bus writes anything: what the
    /// bus does then. The byte at offset `k` of the access is the value's bits 8k to 8k + 7.
    ///
    /// # Errors
    /// A [`BusFault`] where the model takes no write; the bus then writes nothing.
    fn write(&mut self, callback: Self::Write, access: Access, value: u32) -> Result<WriteResponse, BusFault>;
}
```

**`View`**:

```rust
/// The bytes a model backs in its window: `N` of them, a number fixed by the type.
///
/// The bus reads and writes them at every access that runs no callback. A view is made once, with its model, and keeps
/// its bytes where they are: they never move and never change their length, since generated code may hold their host
/// address through a run. A callback changes the bytes, never the view.
///
/// ```
/// use sim::memory::View;
///
/// let mut view = View::<8>::zeroed();
/// view.bytes_mut()[..4].copy_from_slice(&0xCAFE_F00D_u32.to_le_bytes());
/// assert_eq!(view.bytes(), &[0x0D, 0xF0, 0xFE, 0xCA, 0, 0, 0, 0]);
/// ```
#[derive(Clone, PartialEq, Eq)]
pub struct View<const N: usize> { /* private: the N bytes */ }

impl<const N: usize> View<N> {
    /// A view of `N` bytes of zero.
    #[must_use]
    pub fn zeroed() -> Self;

    /// The bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8];

    /// The bytes, to change them.
    pub fn bytes_mut(&mut self) -> &mut [u8];
}
// Debug: `View { len: N }`, not the bytes (C-DEBUG-NONEMPTY).
```

**`Range`**:

```rust
/// A range of a model's window, offsets `start` to `end`, and its callbacks: the model's key for each direction whose
/// accesses run one, `None` for a direction whose accesses read or write the view's bytes.
///
/// ```
/// use sim::memory::Range;
///
/// /// A data register: a read takes the next item, a write stores into the bytes.
/// const DATA: Range<u8, u8> = Range { start: 0x10, end: 0x14, read: Some(0), write: None };
/// assert!(DATA.read.is_some() && DATA.write.is_none());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range<R, W> {
    /// The first offset.
    pub start: u32,
    /// The offset past the last.
    pub end: u32,
    /// The callback of a read in the range.
    pub read: Option<R>,
    /// The callback of a write in the range.
    pub write: Option<W>,
}
```

**The callbacks' answers.** A read callback answers `Result<u32, BusFault>`, the value; `ReadResponse` goes
([Decisions](#decisions), 10). A write callback answers `WriteResponse`, which gains `Store` (Decision 9); its doc
replaces feature 14's:

```rust
/// A target's answer to a write that it takes: a value to store, accepted, or ignored.
///
/// A write callback answers it before the bus writes anything. [`WriteResponse::Store`] has the bus write a value at the
/// access in place of the written one, such as a register's writable bits or its bits that a write of 1 clears; the
/// write is accepted. [`WriteResponse::Accepted`]: the callback took the value in itself. [`WriteResponse::Ignored`]: the
/// write changes nothing the target holds, such as a flash outside programming or a read-only register. A write that
/// runs no callback stores its value and is accepted. Each answer completes the write for the core; it sees no fault. A
/// write the target refuses is a [`BusFault`] instead.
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

**One access on a model, as the bus makes it**, for a model's tests and for `sim::target!` (Decision 12):

```rust
/// The read of `access` on `model`, as the bus makes it: the callback of its range, else the view's bytes.
///
/// # Errors
/// The callback's [`BusFault`], or one past the bytes with no callback.
pub fn read<M: MemoryView<N>, const N: usize>(model: &mut M, access: Access) -> Result<u32, BusFault>;

/// The write of `value` at `access` on `model`, as the bus makes it: the callback of its range and its answer, else the
/// view's bytes, accepted.
///
/// # Errors
/// The callback's [`BusFault`], or one past the bytes with no callback; the bus then writes nothing.
pub fn write<M: MemoryView<N>, const N: usize>(model: &mut M, access: Access, value: u32)
    -> Result<WriteResponse, BusFault>;
```

`Peek` stays, as the bus's: no model implements it; its second sentence becomes "A translator reads code ahead of the
run through the bus's, so a target that peeks can be fetched from where the core's memory map lets it execute; it says
nothing more about execution." Its example becomes the bus of a one-target chip.

## Interfaces
Crate interfaces (sim, `sim::memory`), temporary until the public API for building machines, as `Target` is today:

```rust
/// The target of the model at `place` of the chip's state, its window at `base`: what the human named
/// `Target::of::<M>(base, accessor)`. `peek` where a fetch may read the view's bytes ahead, `no_peek` where not.
sim::target!(State, base, peek | no_peek, |s| place)    // place: a place of `s`, or a value that borrows one mutably
// expands to Target::of::<M, N>(base, Reach { read, write, peek }): three closures over `place` that call
// sim::memory::read, ::write, and the view's bytes; M and N inferred from `place`.

/// The functions of the chip's state `S` that reach the model `M` for the bus: a read, a write, and a peek of the view's
/// bytes; `sim::target!` writes them, so that `M` and `N` are inferred from the place.
pub struct Reach<S, M> { /* private: three fn pointers over S, and PhantomData<M> */ }

impl<S> Target<S> {
    /// The target of the model `M`, its window at `base`: `max(N, the end of M's last range)` bytes.
    pub const fn of<M: MemoryView<N>, const N: usize>(base: u32, reach: Reach<S, M>) -> Self;
    /// A window with no model: every access a bus fault (the bench machine's dummies).
    pub const fn absent(base: u32, size: u32) -> Self;
}
// Target's fields become private (C-STRUCT-PRIVATE): a chip makes a target only by `of` or `absent`.
```

Rust has no `const fn` that turns a run-time accessor into the target's functions without naming the model in the
target's type, so the macro writes the three closures and `Target::of` names `M` and `N` from them (Decision 11).
`Target::of` checks `M::RANGES` in an associated constant, as `All::KEYS` checks the description (memory.rs:545-575):
sorted, apart, and with `base` and the window's size multiples of 4 ([Invariants](#invariants)). The bench blocks reach
their model through a borrowing value, `s.peripherals.block(b)` (step 1's `BlockView`), so they use `no_peek`; RAM and
flash `peek`.

Private (sim): `range::<M, N>(offset)`, the scan of `M::RANGES`, which the compiler unrolls into compares with
immediates or folds away; the bus's leaf as today, with `answer` taking the `WriteResponse` after a `Store` was written.

## Today, and what it becomes
| Today (e8a27c27f) | Becomes | Crate |
|---|---|---|
| `MemoryMapped`, its doc and `# Speed` (memory.rs:175-248) | `MemoryView<N>` | sim, public |
| `ReadResponse` (:337-361) | deleted: a read callback answers `u32` | sim, public |
| `WriteResponse { Accepted, Ignored }` (:363-383) | gains `Store(u32)`, its doc | sim, public |
| `Peek`'s doc (:251-280), its impls on `Ram`, `Flash`, and the doc models | the bus's only, its doc | sim, public |
| none | `View<N>`, `Range<R, W>`, `sim::memory::read` and `::write` | sim, public |
| `Target`'s pub fields and literals (:416-436), 42 files | `sim::target!`, `Target::of`, `Target::absent`; private fields | sim |
| `Ram`, `Flash` as `MemoryMapped` and `Peek` (sim-model-bench memory.rs:79-180) | `MemoryView`; the flash's write a callback answering `Ignored` | sim-model-bench |
| `BenchPeripherals` as `MemoryMapped`, `block!` closures (peripherals.rs:184, machine.rs:96-108) | one callback range per block, `BlockView`, `sim::target!` | sim-model-bench |
| `DUMMY` (machine.rs:86) | `Target::absent` | sim-model-bench |
| the test chips' `MemoryMapped` models (`Recorder` in sim's bus.rs and models.rs, sim-engine's instants.rs) | one callback range over the window | tests |

## How it works
```text
 Bus::read(t) ──► tree leaf of target i ──► range::<M, N>(offset): compares against M::RANGES
                                               │ a range with a read callback      │ none
                                               ▼                                   ▼
                                        M::read(key, access) ──► value     view's bytes < N ──► value
                                                                           past N ──► BusFault
 Bus::write(t, v) ──► leaf ──► range ──► a write callback? ──yes──► M::write(key, access, v)
                                              │ no                    ├► Store(w): bytes ◄── w; Accepted
                                              ▼                       ├► Accepted ──► answer
                                       bytes ◄── v; Accepted          └► Ignored  ──► answer (no byte written)
```
- **The ranges are constants.** `M::RANGES` is a constant of the model's type, so the scan unrolls into compares
  against immediates: the bench block's one range over its 4 KB folds into the window's own check; RAM's empty list
  folds away; the flash's one range over its bytes makes every write call its callback, which the compiler builds in
  and folds to `Ignored`, so no RAM write pays for a flash store that can't happen. Run-time ranges, the first A,
  cost 11 to 14 per peripheral access in the scan ([Alternatives](#alternatives-rejected)).
- **A read callback answers the value.** The bus doesn't store it into the view and load it back (the first A's 4 + 5
  per computed register).
- **What a callback gets**: the access, with its offset, width, and instant; its range's key, the range's attribute;
  and, through `&mut self`, the model and its view, `view_mut()`, whose bytes it may change. The range's boundaries are
  the type's and don't change.
- **The view's data covers what the model backs.** The bench blocks back no bytes: each is a view of none and one
  callback range over its 4 KB, both directions, its callbacks df1c8ae8a's `read_block` and `write_block`, the tick in
  them. A peripheral of plain registers backs them in its view, and a range of callbacks covers its computed ones.
- **Peek** reads the view's bytes with no callback: what a fetch reads ahead. A target declares `peek` as today's
  description does; the bus's `answer` gives `Some(id)` only for a target that peeks.
- **Code tracking** is feature 14's: the leaf's answer, the core's range test after the write. A `Store` is accepted; an
  `Ignored` writes no byte.

## Invariants
- Instants, transfers and their order, faults at the access's address, values masked both ways, and changes of code:
  the same functions, tested by the same tests. Determinism: nothing new; a callback runs once per access, before it.
- **The ranges by construction**: sorted, apart, and with a window whose base and size are multiples of 4, checked by
  `Target::of`'s associated constant at compile time (Decision 13); a model's list that isn't doesn't compile.
- **The view's length is its type's `N`**: `View<N>`'s bytes are private and made by `zeroed`, so its length is `N`
  by construction, and `bytes_mut` hands out a slice, whose length a callback can't change.

### Invariants not enforced by types
- **`ignored-keeps-content`** (code-tracking.md) stays, its sites now the `Ignored` arm of `sim::memory::write` and the
  flash's write callback; a callback that answers `Ignored` and changed its view's bytes leaves stale code.
- **`even-ends`** goes where Decision 13 is taken: `Target::of` asserts the base and the window's size at compile time,
  and `Target::absent` asserts the same of its arguments; the description tests stay, their checks then passing by
  construction. Without Decision 13 it stays as it is.
- **`space-is-the-core`**, **`rare-from-scratch`**: unchanged.
- No new named exception: the bytes' host address is feature 17's ([fast-path.md](fast-path.md#invariants-not-enforced-by-types)).

## Coverage
- `sim::memory::read` and `::write` are generic over the model; coverage counts one instance. One test model of sim's
  tests reaches every arm in one instance: a plain range read and written, a read callback, a write callback answering
  each of `Store`, `Accepted`, and `Ignored`, a callback's fault, and an access past its bytes with no callback, by
  direction. `range` is reached through them.
- `Target::of`'s checks are an associated constant, evaluated by the compiler; the compile tests show each error
  (ranges out of order, ranges that overlap, a base or a size not a multiple of 4).
- The closures that `sim::target!` writes are the description's, reached by the bus's tests as today's closures are.
- `View` isn't generic over a model; its unit tests reach `zeroed`, `bytes`, `bytes_mut`, `Clone`, and `Debug`.

## Tests that decide "done"
- **Oracle tests:** as listed; no data, count, or assertion changes; all 58 benchmark tests with their stored cycles,
  the code-in-RAM firmware at every slicing, and the `flushes` test (2 and 79).
- **New**, the author's: the test model above, through `read` and `write`; a write callback's `Store` masked to the
  access's width; an `Ignored` write leaves the view's bytes; a read callback's fault ends the access with no byte
  read; a model whose bytes end before its window and a callback range past them; the compile tests of `Target::of`;
  `Target::absent` faults both ways; RAM's and flash's peek equal their read at each width; the bench blocks' answers
  through the bus equal df1c8ae8a's (their unit tests, unedited but for the call).
- **Other authors' tests this feature edits** (the author drafts them uncommitted, the lead commits them):
  - mechanical, a `Target { … }` literal to `sim::target!` or `Target::absent`, 42 files: sim's tests/unit (bus, code,
    route, tree, wide, answers, models) and tests/compile (with their `.stderr`), sim-engine's tests/unit and
    tests/compile, the ISA's src/translate/tests.rs and tests/unit, sim-model-cortex-m's src/breakpoints.rs and lib.rs,
    sim-test-support's wide.rs, sim-vectors' src/rules/reads.rs; the oracle files among them, sim-isa-armv8m
    tests/isa/main.rs and sim-engine tests/props carry.rs, cases.rs, and flags.rs: their chip's description lines only;
  - each test model of `MemoryMapped` (`Recorder` in sim's tests/unit/bus.rs:228 and models.rs:80, sim-engine's
    tests/unit/instants.rs:34) becomes a `MemoryView` of one callback range over its window, recording as before;
  - `ReadResponse::new(v)` to `v`, 15 files; `Ram`'s and `Flash`'s own tests call `sim::memory::read` and `::write`,
    their claims unedited;
  - the doctests of sim's memory.rs and lib.rs, sim-engine's, the ISA's, and sim-model-cortex-m's lib.rs, for the
    chip's description.

## Speed
Host instructions per access against df1c8ae8a (its window's change divided by the route maps' accesses); `./x bench`
runs the register benchmarks on the bench machine, the rest on the CPU-only machine (fast-path study, table 1):

| Variant | `poll-short` | `timebase` | `status` | `items` | `writes` | `config` | `poll-long` | `registers` | CoreMark | `statemate` | `arrays-dot` | `system` | sum over 55 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| df1c8ae8a | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 3 583.3 M |
| B | +0.04 | +0.35 | +0.38 | +0.46 | +0.02 | +0.30 | -0.00 | +0.20 | -0.30 | +0.93 | +0.32 | +0.10 | +0.18 % |
| the first A | +20.18 | +17.66 | +11.07 | +5.64 | +11.25 | +5.84 | +21.97 | +15.10 | -0.30 | +0.93 | +0.32 | +0.10 | +5.14 % |
| **s1, this design** | **-0.85** | **-0.59** | **-0.40** | **-0.18** | **-0.00** | **+0.12** | **-1.00** | **-0.58** | **-0.73** | **-0.36** | **+0.21** | **-0.41** | **-0.90 %** |
| s1-f: the block's write `#[inline(always)]` | -0.85 | -0.59 | -0.40 | -0.18 | +1.46 | +0.56 | -1.00 | -0.53 | -0.73 | -0.36 | +0.21 | -0.41 | -0.81 % |

- `generated` is equal on all 55. The CPU-only windows move -2.26 % (`nsichneu`) to +0.19 % (`arrays-dot`);
  `statemate` -0.84 %, where B rose +2.17 %: the flash's ignore is a constant range, so no RAM write pays for a
  reachable flash store.
- The seven maps (the route maps' rule, in the group df1c8ae8a, B, s1-f): worst regret s1-f 0.82 % (nrf), df1c8ae8a
  0.42 %, B 1.07 %; s1 6.02 % (g0): on the g0 and U585-with-SRAM-apart maps the compiler calls `write_block`, and the
  word writes keep 3 to 5 pushes (Decision 14).
- Code: s1-f's helpers 1 219 bytes on the CPU-only machine and 4 496 on the bench machine, against 1 246 and 4 662.

Targets, against df1c8ae8a's `bench/numbers.toml`, measured at step 3 with `./x bench` and the seven maps: the sum over
the 55 at or below 3 583.3 M; on each of the eight register benchmarks at most +0.15 per access (s1's `config` +0.12);
`generated` equal on all 55; the listing check. A miss goes to the lead
([principles](../../architecture/principles.md#measured-not-assumed)).

### The listing check
Feature 15's ([inline-models.md](inline-models.md#the-listing-check)), unchanged: 0 pushes before the route on all ten
forms of `profile` and of `bench-machine-profile`. s1 passes it with `BlockView::read` `#[inline(always)]` (3 pushes on
forms 6 and 7 without), its `#[expect]` reason the measurement; df1c8ae8a's attributes on `read_block` and
`BenchCounter::read` stay.

## Steps
Commits in the author's worktree, which the lead squashes; each compiles, passes `./x check`, and is measured with
`./x bench` and the listing check.
1. `View`, `Range`, `MemoryView`, `WriteResponse::Store`, `sim::memory::read` and `::write`, `Target::of` with its
   checks, `Target::absent`, `sim::target!`; their tests and compile tests, beside `MemoryMapped`.
2. `Ram`, `Flash`, and the bench blocks as views; every description by `sim::target!`; every test chip; `MemoryMapped`,
   `ReadResponse`, and the models' `Peek` deleted; the other authors' test edits; the docs.
3. The seven maps, `bench/numbers.toml`, the listing check.

## Alternatives rejected
- **B: RAM and flash as views, the peripherals on `MemoryMapped`** (`view-study-b`): +0.18 % over the 55, `statemate`
  +2.17 % (the flash's ignore a run-time attribute, so every RAM write pays 2 for a reachable flash store); two
  mechanisms. Rejected by the human: option A, one mechanism.
- **The first A, ranges and attributes at run time** (`view-study-a`): +5.14 % over the 55, the register benchmarks +9.4
  % to +27.8 %: the range test 11 to 14 per peripheral access (a compare per range passed, in memory), a computed
  register stored into the view and loaded back 4 + 5, a push on every word read; the seven maps' worst regret 14.74 %.
- **B0, the ranges boxed**: a loop in the flash's leaf and a push on every write form, +0.87 % over the 55.
- **`MemoryMapped` kept as the tests' seam** (both prototypes): a second mechanism beside the view; the model tests
  call `sim::memory::read` and `::write` instead.
- **Every bench register a callback range** (the first A): the same tick in each, so no register is plain; one range
  per block over its 4 KB costs nothing, the scan folding into the window's check.
- **A separate answer type `Then`** (the prototypes): `WriteResponse` is `#[non_exhaustive]` for a later answer, and a
  second type of the same meaning is two terms for one concept (Decision 9).

## Risks
- **LLVM's choices**: whether a callback is built in, and the unrolled scan, are the optimizer's. s1 needed one
  attribute on `BlockView::read`; the g0 and U585-with-SRAM-apart maps call `write_block` without one (Decision 14).
  The listing check shows a frame, `./x bench` the rest.
- **A model's ranges beyond its type**: a peripheral whose layout depends on a configuration can't change its ranges at
  run time; its callbacks branch on the state instead. Expiry, a range valid until an instant, is deferred
  (`B-view-expiry`).
- **The test edits are wide** (42 files of descriptions, three test models, 15 of `ReadResponse`); the diff read
  checks assertions by `git diff -w`.
- **`Target`'s closures from a macro**: the expansion is the one place that names the model's place; a wrong place is
  a type error, not a silent one.

## Mechanisms added, each with what it replaces
`MemoryView` and `View`: `MemoryMapped` and each model's `Peek`. `Range` and the unrolled scan: each model's own decode
of an offset. `WriteResponse::Store`: a model's own masking of a register write. `sim::memory::read` and `::write`: the
trait methods a model's tests called. `sim::target!` and `Target::of`: `Target` literals with their closures.
`Target::absent`: the dummy's closures.

## What it deletes
`MemoryMapped` and its doc; `ReadResponse`; the `Peek` impls of `Ram` and `Flash` and the doc models; `Target`'s pub
fields and every literal; `BenchPeripherals`' `MemoryMapped` and `block!`'s closures; `DUMMY`'s closures; `even-ends` as
a named exception where Decision 13 is taken.

For the lead: [concept.md](concept.md) and [models.md](models.md) name `MemoryMapped`: a line "replaced by feature 16's
views"; inline-models.md's `# Speed` text is a record of feature 15; bench-board.md's model description says the blocks
are views.

## Open points
1. **A peripheral with plain registers**: no model of this milestone has one; the first U585 peripheral measures its
   view against a callback per register.
2. **`#[inline(always)]` per callback**: the `# Speed` text advises it as `MemoryMapped`'s did; on the bench model the
   read needs it and the write is the compiler's choice (Decision 14).
3. **A range straddled by an access**: the range of the access's first byte decides, as in the prototypes; every range
   of the bench and of RAM and flash is a multiple of 4, a chip's register map may not be.

## Decisions
The human's, 2026-12-06, recorded as taken:
1. **Every target provides a view of its window**: option A, the view replaces `MemoryMapped`, one mechanism.
2. **`MemoryView` with `view()` and `view_mut()`**; the view holds the data, the attributed ranges carry the
   attributes, per range.
3. **Both callbacks run before the access**, get the access and the view (data and attributes), and may update it; a
   read callback returns its value; a write callback answers `Store(v)`, `Accepted`, or `Ignored`.
4. **The ranges are compile-time constants of the model's type**: `const RANGES: &'static [Range]` on `MemoryView`;
   the target takes them from the model's type, `Target::of::<M>(base, accessor)`, so a chip lists each target once.
5. **The view's bytes are a fixed-size type a callback can't replace**, `View<N>`, since generated code holds pointers
   into them.
6. **A view's data covers what the model backs**; the rest of its window is a callback range.
7. **Expiry is deferred**, backlog `B-view-expiry`.
8. **The bench's tick stays in the model.**

New, for the human, each with its recommendation:
9. **The write callback's answer is `WriteResponse`, with `Store(u32)` added**, its doc as drafted
   ([Public API](#public-api)). Recommended. Why: the type exists with the meaning, `#[non_exhaustive]` for a later
   answer; a second type (the prototypes' `Then`) is a second term for one concept.
10. **`ReadResponse` goes**: a read callback answers `Result<u32, BusFault>`. Recommended. Why: the human's "a read
    callback returns its value"; the struct wraps one `u32` with nothing else.
11. **`Target::of::<M>(base, accessor)` written as `sim::target!(State, base, peek | no_peek, |s| place)`**, which
    expands to `Target::of` with the closures over the place. Recommended. Why: Rust's `const fn` can't make the
    target's functions from a run-time accessor without naming `M` in `Target`'s type, and a description is a slice
    of one type; `unsafe` to erase the type is out of sim. `peek` stays the chip's per target, as today.
12. **`sim::memory::read` and `::write`**, one access on a model as the bus makes it, public: what a model's tests and
    the macro call. Recommended. Why: `MemoryMapped`'s methods were the tests' seam; the bus's own path is the one
    to test.
13. **`Target::of` checks at compile time** that `M::RANGES` is sorted and apart and that the window's base and size are
    multiples of 4 (each `const` assertion needs the human's approval), and `even-ends` stops being a named exception.
    Recommended. Why: a list that isn't sorted makes the scan answer the wrong range, silently; the base and size are
    constants at `Target::of`, so the named exception's check costs nothing there.
14. **The bench block's write is not `#[inline(always)]`** (s1). Recommended. Why: with the attribute (s1-f) the
    bench machine's port writes cost 1.46 more per access (`writes` +2.43 % of its window), against the target "no
    peripheral access dearer"; without it the g0 and U585-with-SRAM-apart maps call `write_block` (worst regret 6.02 %
    against 0.82 %), which no benchmark of `./x bench` runs; the model's author chooses, as the `# Speed` text says.
    Feature 17 measures its maps on this choice.
15. **`Target::absent(base, size)`** for a window with no model, every access a bus fault: the bench machine's and the
    route maps' dummies. Recommended. Why: a dummy's size varies per window, and a view's size is its type's; a model
    type per size is type gymnastics for a test machine.
