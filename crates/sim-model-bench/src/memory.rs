//! The test machines' memories: RAM, flash, and an absent window, models of sim's `MemoryView` of `N` bytes that hold
//! no bytes; the bus holds them (specs/planned/memory-access/views.md).
//!
//! RAM and flash are concepts every chip has, but their behavior differs per chip; these are the CPU-only machine's,
//! which the bench machine and the tests reuse (specs/planned/memory-access/code-tracking.md, "RAM, flash, and the
//! loader").

use sim::memory::{Access, BusFault, CallbackRange, MemoryView, View};

/// RAM of `N` bytes: its bytes, which reads and writes reach and the bus alone reads and writes, in the bus's byte
/// lanes; past them a bus fault. It has no callback range.
///
/// ```
/// use sim::memory::{Access, View, Width};
/// use sim::time::Instant;
/// use sim_model_bench::memory::Ram;
///
/// let mut bytes = [0; 4];
/// let mut view = View::of(&mut bytes);
/// let at = Instant::from_ps(0);
/// sim::memory::write(&mut Ram::<4>, &mut view, Access::new(2, Width::W16, at), 0xBEEF)?;
/// assert_eq!(sim::memory::read(&mut Ram::<4>, &mut view, Access::new(0, Width::W32, at)), Ok(0xBEEF_0000));
/// assert_eq!(view.bytes(), [0, 0, 0xEF, 0xBE]);
/// assert!(sim::memory::read(&mut Ram::<4>, &mut view, Access::new(4, Width::W8, at)).is_err());
/// # Ok::<(), sim::memory::BusFault>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ram<const N: u32>;

/// No range: every access reads or writes the bytes. The callbacks, which no access runs, do the same.
impl<const N: u32> MemoryView for Ram<N> {
    const SIZE: u32 = N;
    const BACKED: u32 = N;
    const RANGES: &'static [CallbackRange] = &[];

    fn read(&mut self, view: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        view.load(access.offset(), access.width())
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        view.store(access.offset(), access.width(), value)
    }
}

/// Flash of `N` bytes: a generic model of read-only memory.
///
/// Reads give its bytes, in the bus's byte lanes; a write runs its one callback, which stores nothing, so its bytes stay
/// as they were; past them a bus fault. It keeps no state of programming: a flash controller's model that enables
/// programming would store the writes it programs, and only those.
///
/// ```
/// use sim::memory::{Access, View, Width};
/// use sim::time::Instant;
/// use sim_model_bench::memory::Flash;
///
/// let mut bytes = [0x78, 0x56, 0x34, 0x12];
/// let mut view = View::of(&mut bytes);
/// let at = Instant::from_ps(0);
/// let mut flash = Flash::<4>;
/// assert_eq!(sim::memory::read(&mut flash, &mut view, Access::new(0, Width::W32, at)), Ok(0x1234_5678));
/// assert_eq!(sim::memory::write(&mut flash, &mut view, Access::new(0, Width::W8, at), 0), Ok(()));
/// assert_eq!(view.bytes(), [0x78, 0x56, 0x34, 0x12]);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flash<const N: u32>;

/// One range over the window whose writes run the callback: a constant of the type, so that the compiler folds every
/// write of a flash to its fault check and nothing stored.
impl<const N: u32> MemoryView for Flash<N> {
    const SIZE: u32 = N;
    const BACKED: u32 = N;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: N,
        read: false,
        write: true,
    }];

    /// Its bytes, as a read outside every callback range: the range runs no read callback.
    fn read(&mut self, view: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        view.load(access.offset(), access.width())
    }

    /// Nothing stored; a write past the bytes is a bus fault, as a read there.
    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        _: u32,
    ) -> Result<(), BusFault> {
        view.load(access.offset(), access.width()).map(|_| ())
    }
}

/// A window of `N` bytes with no model behind it: every access a bus fault, no bytes held (the bench machine's
/// dummies).
///
/// ```
/// use sim::memory::{Access, BusFault, View, Width};
/// use sim::time::Instant;
/// use sim_model_bench::memory::Absent;
///
/// let mut view = View::of(&mut []);
/// let word = Access::new(0, Width::W32, Instant::from_ps(0));
/// assert_eq!(sim::memory::read(&mut Absent::<4>, &mut view, word), Err(BusFault::new()));
/// assert_eq!(sim::memory::write(&mut Absent::<4>, &mut view, word, 1), Err(BusFault::new()));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Absent<const N: u32>;

/// One range over the window, both ways, whose callbacks refuse every access.
impl<const N: u32> MemoryView for Absent<N> {
    const SIZE: u32 = N;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: N,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}
