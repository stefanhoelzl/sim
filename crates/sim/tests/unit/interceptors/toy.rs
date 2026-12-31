//! What the toy chips of the interceptors share: instants, transfers, the targets' shapes, the ranges of a transfer, and
//! the copy that a test master's catch-up makes, one unit after the other, each a word.

use core::num::NonZeroU64;
use core::ops::Range;

use sim::memory::{
    Access, AddressRange, Bus, BusFault, Bytes, CallbackRange, Chip, General, MemoryView, Shape,
    Step, Target, Transfer, View, Width,
};
use sim::signal::{Input, Level, Output};
use sim::time::{Clock, CycleAt, Freq, Instant};

/// The instant of `ps` picoseconds.
pub(super) const fn ps(ps: u64) -> Instant {
    Instant::from_ps(ps)
}

/// The clock whose edge k lies k times `period` picoseconds after `first`.
pub(super) fn every(first: u64, period: u64) -> Clock {
    let period = NonZeroU64::new(period).expect("a period");
    Clock::new(Freq::MAX, ps(0)).divided(period, CycleAt::new(first))
}

/// The addresses of the `words` words from `base` on, as a transfer's description names them.
pub(super) fn words(base: u32, words: u32) -> Range<u64> {
    base.into()..u64::from(base) + 4 * u64::from(words)
}

/// The word transfer at `addr`.
pub(super) fn word(addr: u32) -> Transfer {
    Transfer::new(addr, Width::W32).expect("an aligned word transfer")
}

/// The instant of `access`.
pub(super) fn at(access: &Access<'_>) -> Instant {
    access.instant().into()
}

/// The range of a transfer's output, the `words` words from `base` on: its reads and its writes.
pub(super) fn output(base: u32, words: u32) -> AddressRange {
    AddressRange {
        read: true,
        ..input(base, words)
    }
}

/// The range of a transfer's input, the `words` words from `base` on: its writes.
pub(super) fn input(base: u32, words: u32) -> AddressRange {
    AddressRange {
        start: base.into(),
        end: u64::from(base) + 4 * u64::from(words),
        read: false,
        write: true,
    }
}

/// The other level, set.
pub(super) fn flip(line: &mut Output<Level>) {
    let value = line.value();
    line.set(!value);
}

/// An input that starts low.
pub(super) fn low() -> Input<Level> {
    Input::new(Level::Low)
}

/// A window of `N` plain bytes.
pub(super) struct Plain<const N: u32>;

impl<const N: u32> MemoryView for Plain<N> {
    const SIZE: u32 = N;
    const BACKED: u32 = N;
    const RANGES: &'static [CallbackRange] = &[];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// `N` bytes of registers, every access a callback, which the chip's functions answer; no bytes.
pub(super) struct Regs<const N: u32>;

impl<const N: u32> MemoryView for Regs<N> {
    const SIZE: u32 = N;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: N,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Ok(0)
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Ok(())
    }
}

/// What the write callback of a [`Flash`] does: it refuses the write; ignores it; stores the word; or stores it and,
/// rotated left by 9, the word half the flash away.
pub(super) const REFUSES: u8 = 0;
pub(super) const IGNORES: u8 = 1;
pub(super) const STORES: u8 = 2;
pub(super) const STORES_TWO: u8 = 3;

/// A flash of `N` bytes, a power of two: its one function a write callback of the kind `KIND`.
pub(super) struct Flash<const N: u32, const KIND: u8>;

impl<const N: u32, const KIND: u8> MemoryView for Flash<N, KIND> {
    const SIZE: u32 = N;
    const BACKED: u32 = N;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: N,
        read: false,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        if KIND == REFUSES {
            return Err(BusFault::new());
        }
        if KIND >= STORES {
            view.store(access.offset(), Width::W32, value)?;
        }
        if KIND == STORES_TWO {
            view.store(access.offset() ^ (N / 2), Width::W32, value.rotate_left(9))?;
        }
        Ok(())
    }
}

/// The target at `base` of the plain bytes [`Plain`].
pub(super) const fn plain<S, const N: u32>(base: u32) -> Target<S> {
    Target {
        base,
        shape: Shape::of::<Plain<N>>(),
        read: |_, view, access| sim::memory::read(&mut Plain::<N>, view, access),
        write: |_, view, access, value| sim::memory::write(&mut Plain::<N>, view, access, value),
    }
}

/// The target at `base` of the [`Flash`] of `N` bytes and the kind `KIND`.
pub(super) const fn flash<S, const N: u32, const KIND: u8>(base: u32) -> Target<S> {
    Target {
        base,
        shape: Shape::of::<Flash<N, KIND>>(),
        read: |_, view, access| sim::memory::read(&mut Flash::<N, KIND>, view, access),
        write: |_, view, access, value| {
            sim::memory::write(&mut Flash::<N, KIND>, view, access, value)
        },
    }
}

/// Moves the word at `from` to `to`.
pub(super) fn copy(bytes: &mut Bytes<'_>, (from, to): (u32, u32)) {
    let value = bytes
        .load(from, Width::W32)
        .expect("a word of plain bytes to read");
    bytes
        .store(to, Width::W32, value)
        .expect("a word of plain bytes to write");
}

/// The words of the memory at `base`.
pub(super) fn memory<C: Chip>(bus: &Bus<C>, base: u32) -> Vec<u32> {
    let (words, _) = bus.view(base).expect("a memory").as_chunks();
    words.iter().map(|&word| u32::from_le_bytes(word)).collect()
}

/// Fills the memory at `base` with the words that `value` gives, by their index.
pub(super) fn fill<C: Chip>(bus: &mut Bus<C>, base: u32, mut value: impl FnMut(u32) -> u32) {
    let (words, _) = bus.view_mut(base).expect("a memory").as_chunks_mut();
    for (k, word) in (0..).zip(words) {
        *word = value(k).to_le_bytes();
    }
}

/// The numbers of a seeded chip: xorshift64, from its seed.
pub(super) struct Numbers(u64);

impl Numbers {
    pub(super) const fn of(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    /// The next number.
    pub(super) fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        u32::try_from(self.0 >> 32).expect("32 bits")
    }

    /// The next number below `n`.
    pub(super) fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }

    /// Whether the next number is one of `n`'s that divide it.
    pub(super) fn one_in(&mut self, n: u32) -> bool {
        self.below(n) == 0
    }
}

/// The address that `step` reaches, and the value it writes.
pub(super) const fn parts(step: Step) -> (u32, Option<u32>) {
    match step {
        Step::Read(transfer) => (transfer.addr(), None),
        Step::Write(transfer, value) => (transfer.addr(), Some(value)),
    }
}

/// The access `step` at `now` by the bus's general calls: the value read, 0 for a write.
pub(super) fn general<C: Chip>(
    bus: &mut Bus<C>,
    step: Step,
    now: Instant,
) -> Result<u32, BusFault> {
    let (addr, value) = parts(step);
    match value {
        Some(value) => bus.write(word(addr), value, || now).map(|_| 0),
        None => bus.read(word(addr), || now).map(|(value, _)| value),
    }
}

/// The access `step` at `now` on the quick path, as far as it goes there.
fn quickly<C: Chip>(
    bus: &mut Bus<C>,
    step: Step,
    now: Instant,
) -> Result<Result<u32, BusFault>, General> {
    let (addr, value) = parts(step);
    match value {
        Some(value) => bus
            .write_quick(word(addr), value, || now)
            .map(|done| done.map(|_| 0)),
        None => bus
            .read_quick(word(addr), || now)
            .map(|done| done.map(|(value, _)| value)),
    }
}

/// A core's access `step` at `now`, on the quick path first where `quick`, as an engine's helper makes it.
pub(super) fn access<C: Chip>(
    bus: &mut Bus<C>,
    step: Step,
    now: Instant,
    quick: bool,
) -> Result<u32, BusFault> {
    let done = if quick {
        quickly(bus, step, now)
    } else {
        Err(General::Whole)
    };
    match done {
        Ok(done) => done,
        Err(General::Whole) => general(bus, step, now),
        Err(General::Delivery(left)) => bus
            .deliver_quick((parts(step).0, Width::W32, left), || now)
            .map(|(value, _)| value),
    }
}
