//! A target's view (specs/architecture/memory.md, "Concepts"): the model's ranges whose accesses run its callbacks, the
//! handle through which a callback reaches the target's bytes, and one access on a model exactly as the bus makes it.

use core::ops::Range;

use super::agenda::Slots;
use super::{Access, AddressRange, BusFault, NO_MODEL, Width};
use crate::time::Instant;

/// A model as the bus sees it: ranges of its window whose accesses run the model, and around them bytes that the bus
/// reads and writes alone.
///
/// The model's type names, as constants, the size of its window, [`SIZE`](MemoryView::SIZE); the bytes the bus holds
/// for it from the window's start, [`BACKED`](MemoryView::BACKED), its view; and the ranges whose accesses run it,
/// [`RANGES`](MemoryView::RANGES): each holds offsets of the window and says per direction whether a callback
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
///     const SIZE: u32 = 12;
///     const BACKED: u32 = 12;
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
/// costs the model nothing.
///
/// A range of a view's bytes with no callback of a direction is plain for it. The translator reads the chip's plain
/// ranges at translation, from the models' types: ranges adjacent in guest addresses with the same access are one.
/// Generated code reads the bytes of a range plain for reads, and writes those of a range plain for both directions,
/// without calling the bus. A range of 64 KiB or more, a memory, costs about 5 host instructions where the code tests it
/// first (the ranges plain for both directions first, then the larger before the smaller) and about 4 more per range
/// tested before it. A smaller range, such as a plain register, costs about 30: the code finds it in a search over the
/// windows of the targets that have such ranges, then over the target's own ranges. Any other access calls the bus,
/// about 20 more and the bus's own path; in a target with small plain ranges, a callback register pays the search
/// first, about 28 more. A write at or above the lowest byte of the target that the core has run code from calls the
/// bus; the first run of code below that byte discards the translated code once. So a RAM is plain bytes, a flash plain
/// for reads with a callback for writes, and a peripheral's registers that need no callback are plain bytes of its view.
///
/// The ranges are constants of the model's type, so the bus finds an access's range by compares
/// against constants, and a model of one range or none pays nothing for the search. A callback runs inside every access
/// to its range. A callback that firmware reaches often, such as a status register a driver polls or a FIFO, is marked
/// `#[inline(always)]`, so that the compiler builds it into the access: the answer then costs nothing more, and the
/// access keeps no stack frame. The attribute is the model's choice. Without it, the compiler builds the callback in or
/// calls it, at its own choice; called, it costs about 20 host instructions more per access to its range, and the reads
/// of the chip's other targets keep a frame of 3 pushes as well. Rare work, such as a reconfiguration, may go into a
/// function of its own marked `#[cold]`, so that the inlined part stays small; its call costs the access forms that hold
/// it a push, and each access form the target answers holds a copy of the rest.
pub trait MemoryView {
    /// The bytes of the model's window, a multiple of 4.
    const SIZE: u32;

    /// The bytes of the window that the bus holds for the model, from its start: a multiple of 4, at most
    /// [`SIZE`](MemoryView::SIZE); every byte from it to `SIZE` lies in a range of [`RANGES`](MemoryView::RANGES).
    const BACKED: u32;

    /// The ranges whose accesses run the model, sorted by start, apart, each start below its end and both multiples of
    /// 4, each end at most [`SIZE`](MemoryView::SIZE); none for a model whose accesses all read or write its bytes. A
    /// chip whose target has a list that breaks one of these doesn't compile.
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
    fn write(
        &mut self,
        view: &mut View<'_>,
        range: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault>;
}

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

/// A target's bytes, as a callback or a model's test reaches them: it reads and changes them, never replaces them.
///
/// The bus owns every target's bytes in one region, which never moves while the bus lives. A callback gets the view of
/// its own target's bytes; host code reaches a target's bytes through [`Bus::view_mut`](super::Bus::view_mut). The bus
/// sees every byte a callback stores through the view, so that code translated from those bytes is discarded, whichever
/// register of the target the callback changed.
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
pub struct View<'a> {
    /// The region the target's bytes lie in: the bus's, or a model's test's bytes.
    region: &'a mut [u8],
    /// The offset of the target's bytes in the region.
    at: u32,
    /// The target's bytes.
    len: u32,
    /// The lowest offset `store` wrote; `u32::MAX` before the first.
    lo: u32,
    /// The offset past the highest `store` wrote; 0 before the first.
    hi: u32,
    /// The slot of the view's model or master.
    slot: Slot<'a>,
}

/// The slot a view holds: none, a model's test's, or a model's or a master's in the chip's agenda.
#[derive(Debug)]
enum Slot<'a> {
    /// No slot: a view of [`View::of`], or of a target with no model and no master.
    None,
    /// A model's test's ([`View::with_wake`]).
    Test(&'a mut Option<Instant>),
    /// The slot `model` in the agenda's `slots`.
    Agenda(Slots<'a>, usize),
}

impl<'a> View<'a> {
    /// The view of `bytes`, for a model's tests: what the bus hands a callback, over the caller's bytes.
    pub fn of(bytes: &'a mut [u8]) -> Self {
        let len = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
        Self::in_region(bytes, 0, len)
    }

    /// The view of `bytes` whose slot is `wake`, for a model's tests: what the bus hands a callback of a model with a
    /// slot, so that the test sees the instants the model sets.
    pub fn with_wake(bytes: &'a mut [u8], wake: &'a mut Option<Instant>) -> Self {
        let mut view = Self::of(bytes);
        view.slot = Slot::Test(wake);
        view
    }

    /// The instant of the next wake-up of the view's model, its slot in the chip's agenda; `None` where it has none,
    /// or where the view holds no slot. A wake-up at the last instant that an `Instant` holds never comes, and
    /// `View::wake` answers none for it.
    #[must_use]
    pub fn wake(&self) -> Option<Instant> {
        match &self.slot {
            Slot::None => None,
            Slot::Test(slot) => slot.filter(|&at| at < Instant::MAX),
            Slot::Agenda(slots, model) => slots.get(*model),
        }
    }

    /// Sets the slot of the view's model to `at`, an instant at or after the operation's, or empties it: the model
    /// wakes at `at`, before the core's accesses at it; a wake-up sets a later instant than its own, and so
    /// does a callback of a model's target; one of a master's target may set its own instant ([`Master`]). A slot moved
    /// before the end of the core's run ends that run at the boundary after the access's instruction. A view that
    /// holds no slot keeps nothing, and a debug build panics: the model is missing from [`Chip::MODELS`], or the master
    /// from [`Chip::MASTERS`]. A wake-up at the last instant that an `Instant` holds never comes, and `View::wake` answers
    /// none for it.
    ///
    /// [`Chip::MODELS`]: super::Chip::MODELS
    /// [`Chip::MASTERS`]: super::Chip::MASTERS
    /// [`Master`]: super::Master
    pub fn wake_at(&mut self, at: Option<Instant>) {
        match &mut self.slot {
            // invariant-not-enforced: wake-has-a-slot (specs/architecture/agenda.md): only a view that holds a slot is
            // told to wake; a debug build panics here, a release build drops the wake-up.
            Slot::None => debug_assert!(
                false,
                "a view that holds no slot is told to wake: the model is missing from Chip::MODELS, or the \
                 master from Chip::MASTERS"
            ),
            Slot::Test(slot) => **slot = at,
            Slot::Agenda(slots, model) => slots.set(*model, at),
        }
    }

    /// The bytes.
    ///
    /// # Panics
    /// Never for a view of [`View::of`]; for the view the bus hands a callback, where its region ends before the
    /// target's bytes do: a bug of sim (`region-is-the-layout`).
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: region-is-the-layout (specs/architecture/memory.md): the bus builds a \
                      view over the region, which it allocates at the layout's size, at a target's bytes inside it"
        )]
        self.region
            .get(self.at as usize..self.at as usize + self.len as usize)
            .expect("a view's bytes lie in its region")
    }

    /// The value of `width` at `offset`, in the bus's byte lanes.
    ///
    /// # Errors
    /// A [`BusFault`] where the bytes end before the value does.
    #[inline]
    pub fn load(&self, offset: u32, width: Width) -> Result<u32, BusFault> {
        load(self.region, self.place(offset, width)?, width)
    }

    /// Writes the low bytes of `value`, of `width`, at `offset`, in the bus's byte lanes. A change of many bytes is a
    /// loop of stores.
    ///
    /// # Errors
    /// A [`BusFault`] where the bytes end before the value does; nothing is written then.
    #[inline]
    pub fn store(&mut self, offset: u32, width: Width, value: u32) -> Result<(), BusFault> {
        let start = self.place(offset, width)?;
        let word @ [low, high, ..] = value.to_le_bytes();
        match width {
            Width::W8 => set(self.region, start, [low]),
            Width::W16 => set(self.region, start, [low, high]),
            Width::W32 => set(self.region, start, word),
        }?;
        // The store lay inside the bytes, whose length is a `u32`, so its end doesn't wrap.
        self.lo = self.lo.min(offset);
        self.hi = self.hi.max(offset.wrapping_add(width.bytes()));
        Ok(())
    }

    /// The index in the region of the value of `width` at `offset`, where the bytes hold all of it.
    #[inline]
    fn place(&self, offset: u32, width: Width) -> Result<usize, BusFault> {
        let end = u64::from(offset) + u64::from(width.bytes());
        if end <= u64::from(self.len) {
            Ok(self.at as usize + offset as usize)
        } else {
            Err(BusFault::new())
        }
    }
}

// The ranges of the view's interceptor.
impl View<'_> {
    /// Adds `range` to those of the view's interceptor. It holds from the core's next instruction on, and for every
    /// other master from its next access. A debug build panics where the view's target has no interceptor or the range
    /// is empty; a release build then adds nothing.
    ///
    /// # Panics
    /// In a debug build, as said.
    pub fn intercept(&mut self, range: AddressRange) {
        let listed = match &mut self.slot {
            Slot::Agenda(slots, slot) => {
                // The generated code keeps below a range from the next run on, and nothing translated from an output runs.
                slots.note(range);
                let (ranges, table) = slots.ranges_mut();
                ranges.add(table, (*slot, range))
            }
            Slot::None | Slot::Test(_) => false,
        };
        // invariant-not-enforced: intercept-has-an-interceptor (specs/architecture/interceptors.md): only the views of
        // an interceptor's target set a range; a debug build panics here, a release build adds nothing.
        debug_assert!(
            listed,
            "a view that sets a range is of an interceptor's target"
        );
        // invariant-not-enforced: intercept-has-an-interceptor (specs/architecture/interceptors.md): and the range
        // holds an address.
        debug_assert!(
            range.start < range.end,
            "an interceptor's range holds an address"
        );
    }

    /// Takes one range equal to `range` away; nothing where the interceptor has none.
    pub fn release(&mut self, range: AddressRange) {
        if let Slot::Agenda(slots, slot) = &mut self.slot {
            let (ranges, table) = slots.ranges_mut();
            ranges.remove(table, (*slot, range));
        }
    }

    /// `range` as the view's master configures it where its units may reach the bytes late ([`Place::plain`]): none where
    /// they may not, and where the view's master has no interceptor to move them.
    ///
    /// [`Place::plain`]: super::intercept::Place::plain
    pub(super) fn plain(&self, range: AddressRange) -> Option<AddressRange> {
        match &self.slot {
            Slot::Agenda(slots, slot) => slots.plain(*slot, range),
            Slot::None | Slot::Test(_) => None,
        }
    }

    /// Whether the accesses of a transfer's units to its range `range`, reads of an input and writes of an output, would
    /// call an interceptor.
    pub(super) fn meets_own(&self, range: AddressRange) -> bool {
        let access = AddressRange {
            read: !range.read,
            write: range.read,
            ..range
        };
        matches!(&self.slot, Slot::Agenda(slots, _) if slots.ranges().touch(access))
    }
}

// The bus's own (specs/architecture/memory.md, "Decisions").
impl<'a> View<'a> {
    /// The view of the target's bytes at `at` of the bus's region, `len` of them, nothing stored yet.
    #[inline]
    pub(crate) const fn in_region(region: &'a mut [u8], at: u32, len: u32) -> Self {
        Self {
            region,
            at,
            len,
            lo: u32::MAX,
            hi: 0,
            slot: Slot::None,
        }
    }

    /// The same view, holding the slot of model `model` in `slots`; no slot for [`NO_MODEL`].
    #[inline]
    pub(super) fn holding(mut self, slots: Slots<'a>, model: u16) -> Self {
        if model != NO_MODEL {
            self.slot = Slot::Agenda(slots, usize::from(model));
        }
        self
    }

    /// The offsets from the lowest to past the highest that `store` wrote, whether or not their values changed; none
    /// where it wrote nothing.
    #[inline]
    pub(crate) fn changed(&self) -> Option<Range<u32>> {
        (self.lo < self.hi).then_some(self.lo..self.hi)
    }
}

/// The value of `width` at the index `start` of `region`, in the bus's byte lanes, or a bus fault where the region
/// ends before it does: a view's load, and the bus's fetch.
#[inline]
pub(super) fn load(region: &[u8], start: usize, width: Width) -> Result<u32, BusFault> {
    match width {
        Width::W8 => array(region, start).map(u8::from_le_bytes).map(u32::from),
        Width::W16 => array(region, start).map(u16::from_le_bytes).map(u32::from),
        Width::W32 => array(region, start).map(u32::from_le_bytes),
    }
}

/// The `N` bytes at the index `start` of `region`, or a bus fault past them.
#[inline]
fn array<const N: usize>(region: &[u8], start: usize) -> Result<[u8; N], BusFault> {
    region
        .get(start..start + N)
        .and_then(<[u8]>::first_chunk)
        .copied()
        .ok_or(BusFault::new())
}

/// Writes `value` over the `N` bytes at the index `start` of `region`, or gives a bus fault past them.
#[inline]
fn set<const N: usize>(region: &mut [u8], start: usize, value: [u8; N]) -> Result<(), BusFault> {
    region
        .get_mut(start..start + N)
        .and_then(<[u8]>::first_chunk_mut)
        .map(|at| *at = value)
        .ok_or(BusFault::new())
}

/// The range of `M` that holds `offset`, with its index: a scan of a constant, which the compiler unrolls into compares
/// with immediates, or folds away.
#[inline(always)]
#[expect(
    clippy::inline_always,
    reason = "the scan of a constant list, which must fold into the access (specs/architecture/memory.md, \
              \"A transfer at its target\")"
)]
fn range<M: MemoryView>(offset: u32) -> Option<(usize, CallbackRange)> {
    let mut k = 0;
    while k < M::RANGES.len() {
        let range = M::RANGES[k];
        if offset < range.end {
            return (offset >= range.start).then_some((k, range));
        }
        k += 1;
    }
    None
}

/// The read of `access` on `model` over `view`, exactly as the bus makes it: the read callback of the range that holds
/// the access's offset, if it has one, else the bytes.
///
/// # Errors
/// The callback's [`BusFault`], or one where the bytes end before the access does and no callback runs.
#[inline(always)]
#[expect(
    clippy::inline_always,
    reason = "measured: the bus's own path, called from each target of a model; called, the bench blocks' reads build \
              their view on the stack and keep a frame (membench-registers +24.85 %, ./x bench)"
)]
pub fn read<M: MemoryView>(
    model: &mut M,
    view: &mut View<'_>,
    access: Access,
) -> Result<u32, BusFault> {
    match range::<M>(access.offset()) {
        Some((k, CallbackRange { read: true, .. })) => model.read(view, k, access),
        _ => view.load(access.offset(), access.width()),
    }
}

/// The write of `value` at `access` on `model` over `view`, exactly as the bus makes it: the write callback of the
/// range that holds the access's offset, if it has one, which writes through `view` what it takes in; else the bytes,
/// written through `view`. A model's test observes the write in the bytes, `view.bytes()`.
///
/// # Errors
/// The callback's [`BusFault`], or one where the bytes end before the access does and no callback runs; then the bus
/// writes nothing, and the callback has written what it wrote before it refused.
#[inline(always)]
#[expect(
    clippy::too_long_first_doc_paragraph,
    reason = "the public text the human agreed word for word (specs/planned/memory-access/views.md at 53b89502d, \
              \"Public API\")"
)]
#[expect(
    clippy::inline_always,
    reason = "measured: the bus's own path, as `read`'s (membench-registers, ./x bench)"
)]
pub fn write<M: MemoryView>(
    model: &mut M,
    view: &mut View<'_>,
    access: Access,
    value: u32,
) -> Result<(), BusFault> {
    match range::<M>(access.offset()) {
        Some((k, CallbackRange { write: true, .. })) => model.write(view, k, access, value),
        _ => view.store(access.offset(), access.width(), value),
    }
}

#[cfg(test)]
mod tests {
    use super::{Access, BusFault, CallbackRange, MemoryView, View, Width};
    use crate::time::Instant;

    /// A model of one callback range both ways over its first word, whose callbacks write nothing.
    struct Quiet;

    impl MemoryView for Quiet {
        const SIZE: u32 = 8;
        const BACKED: u32 = 8;
        const RANGES: &'static [CallbackRange] = &[CallbackRange {
            start: 0,
            end: 4,
            read: true,
            write: true,
        }];

        fn read(&mut self, view: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
            view.load(access.offset(), access.width())
        }

        fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
            Ok(())
        }
    }

    /// The word access at `offset`.
    fn word(offset: u32) -> Access<'static> {
        Access::new(offset, Width::W32, Instant::from_ps(0))
    }

    /// A view records nothing until a store; a callback that writes nothing, and a read, leave it empty.
    #[test]
    fn a_callback_that_writes_nothing_leaves_the_record_empty() {
        let mut bytes = [0; 8];
        let mut view = View::of(&mut bytes);
        assert_eq!(view.changed(), None);
        assert_eq!(super::write(&mut Quiet, &mut view, word(0), 7), Ok(()));
        assert_eq!(super::read(&mut Quiet, &mut view, word(0)), Ok(0));
        assert_eq!(super::read(&mut Quiet, &mut view, word(4)), Ok(0));
        assert_eq!(view.changed(), None);
        assert_eq!(super::write(&mut Quiet, &mut view, word(4), 7), Ok(()));
        assert_eq!(view.changed(), Some(4..8));
    }

    /// Two stores at different offsets record their hull, the same value written again included; a store that faults
    /// records nothing.
    #[test]
    fn the_record_is_the_hull_of_the_stores() {
        let mut bytes = [0; 16];
        let mut view = View::of(&mut bytes);
        view.store(9, Width::W8, 0)
            .expect("a byte store at 9 fits the view");
        assert_eq!(view.changed(), Some(9..10));
        view.store(2, Width::W16, 0)
            .expect("a halfword store at 2 fits the view");
        assert_eq!(view.changed(), Some(2..10));
        view.store(4, Width::W32, 0)
            .expect("a word store at 4 fits the view");
        assert_eq!(view.store(16, Width::W8, 0), Err(BusFault::new()));
        assert_eq!(view.changed(), Some(2..10));
    }

    /// The view of a target in the region: its bytes at its offset, `len` of them; past the region's end, which the
    /// bus never builds, a store faults and records nothing.
    #[test]
    fn a_view_in_the_region_is_its_target_s_bytes() {
        let mut region: [u8; 8] =
            core::array::from_fn(|k| u8::try_from(k).expect("an index below 8 fits a byte"));
        let mut view = View::in_region(&mut region, 2, 4);
        assert_eq!(view.bytes(), [2, 3, 4, 5]);
        view.store(0, Width::W16, 0xFFFF)
            .expect("a halfword store at 0 fits the view");
        assert_eq!(view.changed(), Some(0..2));
        assert_eq!(region, [0, 1, 0xFF, 0xFF, 4, 5, 6, 7]);
        let mut past = View::in_region(&mut region, 6, 4);
        assert_eq!(past.store(0, Width::W32, 0), Err(BusFault::new()));
        assert_eq!(past.changed(), None);
    }

    /// The bytes of a view past its region's end, which the bus never builds (`region-is-the-layout`), are a bug of
    /// sim: a panic.
    #[test]
    #[should_panic(expected = "a view's bytes lie in its region")]
    fn the_bytes_of_a_view_past_its_region_panic() {
        let mut region = [0; 8];
        let _ = View::in_region(&mut region, 6, 4).bytes();
    }
}
