//! The bus's route on chips of 1 to 9 windows and of 512 (specs/planned/memory-access/route.md at 53b89502d, "Tests
//! that decide done"): each window read, written, and fetched at its base, the byte below it, its last byte, and a gap
//! after it, as a linear scan of the description finds the window (`sim_test_support::routes`), and the fetch of a chip
//! without a window. Each target records its index, so that a wrong target shows; the even ones are executable.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Change, Chip, MemoryView, Shape, Target, View, Width,
};
use sim::time::Instant;
use sim_test_support::routes::expected;

/// The instant of the tests' accesses.
const AT: Instant = Instant::from_ps(5);

/// What the targets saw: each access's target, offset, and width, and a write's value.
type Seen = Vec<(u32, u32, Width, Option<u32>)>;

/// The value of `width` at `offset` of the bytes of an even target `index`: each word, at offset `o`, `index << 20 |
/// o`, little-endian.
fn content(index: u32, offset: u32, width: Width) -> u32 {
    let word = index << 20 | offset & !3;
    word >> (8 * (offset & 3)) & u32::MAX >> (32 - 8 * width.bytes())
}

/// The model of the target `INDEX`, `SIZE` bytes, which records the accesses it sees: one callback range over its
/// window. An odd one holds no bytes, and its read answers its index; an even one is executable: it holds its bytes,
/// which a read reads, and its write stores the bytes it holds again, so that the bus answers the write's change.
struct Recorder<'a, const INDEX: u32, const SIZE: u32>(&'a mut Seen);

impl<const INDEX: u32, const SIZE: u32> MemoryView for Recorder<'_, INDEX, SIZE> {
    const SIZE: u32 = SIZE;
    const BACKED: u32 = if INDEX.is_multiple_of(2) { SIZE } else { 0 };
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: SIZE,
        read: !INDEX.is_multiple_of(2),
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        self.0.push((INDEX, access.offset(), access.width(), None));
        Ok(INDEX)
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        self.0
            .push((INDEX, access.offset(), access.width(), Some(value)));
        if INDEX.is_multiple_of(2) {
            let held = view.load(access.offset(), access.width())?;
            view.store(access.offset(), access.width(), held)?;
        }
        Ok(())
    }
}

/// The target `INDEX`, `SIZE` bytes at `base`, which records the accesses it sees; a read answers its index, and an
/// even one is executable, its bytes [`content`].
const fn target<const INDEX: u32, const SIZE: u32>(base: u32) -> Target<Seen> {
    Target {
        base,
        shape: Shape::of::<Recorder<'static, INDEX, SIZE>>(),
        read: |seen, view, access| {
            sim::memory::read(&mut Recorder::<INDEX, SIZE>(seen), view, access)
        },
        write: |seen, view, access, value| {
            sim::memory::write(&mut Recorder::<INDEX, SIZE>(seen), view, access, value)
        },
    }
}

/// Nine windows: one at address 0, two adjacent in one 16 MB, one that crosses a boundary of 16 MB, three in the
/// 16 MB of the peripherals with gaps between them, and one whose end is 2^32.
const NINE: [Target<Seen>; 9] = [
    target::<0, 0x100>(0x0000_0000),
    target::<1, 0x1000>(0x0800_0000),
    target::<2, 0x100>(0x0800_1000),
    target::<3, 0x40>(0x2000_0000),
    target::<4, 0x80>(0x20FF_FFC0),
    target::<5, 0x400>(0x4000_0000),
    target::<6, 0x400>(0x4000_0800),
    target::<7, 0x1000>(0x4002_0000),
    target::<8, 0x100>(0xFFFF_FF00),
];

/// The first `N` windows of [`NINE`].
struct First<const N: usize>;

impl<const N: usize> Chip for First<N> {
    type State = Seen;
    const TARGETS: &'static [Target<Seen>] = NINE.split_at(N).0;
}

/// Window `INDEX` of [`MOST`]: 0x100 bytes, 0x200 apart, the first 256 in the 16 MB at `0x4000_0000` and the rest in
/// the one at `0x4100_0000`.
const fn crowded<const INDEX: u32>() -> Target<Seen> {
    target::<INDEX, 0x100>(0x4000_0000 + (INDEX >> 8 << 24) + (INDEX & 0xFF) * 0x200)
}

/// The windows of sixteen indices from `$first`.
macro_rules! sixteen {
    ($first:expr) => {
        [
            crowded::<{ $first }>(),
            crowded::<{ $first + 1 }>(),
            crowded::<{ $first + 2 }>(),
            crowded::<{ $first + 3 }>(),
            crowded::<{ $first + 4 }>(),
            crowded::<{ $first + 5 }>(),
            crowded::<{ $first + 6 }>(),
            crowded::<{ $first + 7 }>(),
            crowded::<{ $first + 8 }>(),
            crowded::<{ $first + 9 }>(),
            crowded::<{ $first + 10 }>(),
            crowded::<{ $first + 11 }>(),
            crowded::<{ $first + 12 }>(),
            crowded::<{ $first + 13 }>(),
            crowded::<{ $first + 14 }>(),
            crowded::<{ $first + 15 }>(),
        ]
    };
}

/// The windows of 256 indices from `$first`.
macro_rules! row {
    ($first:expr) => {
        [
            sixteen!($first),
            sixteen!($first + 0x10),
            sixteen!($first + 0x20),
            sixteen!($first + 0x30),
            sixteen!($first + 0x40),
            sixteen!($first + 0x50),
            sixteen!($first + 0x60),
            sixteen!($first + 0x70),
            sixteen!($first + 0x80),
            sixteen!($first + 0x90),
            sixteen!($first + 0xA0),
            sixteen!($first + 0xB0),
            sixteen!($first + 0xC0),
            sixteen!($first + 0xD0),
            sixteen!($first + 0xE0),
            sixteen!($first + 0xF0),
        ]
    };
}

/// 512 windows, the most a chip describes.
const MOST: &[Target<Seen>] = &{
    let rows: [[[Target<Seen>; 16]; 16]; 2] = [row!(0), row!(0x100)];
    let mut targets = [crowded::<0>(); 512];
    let mut k = 0;
    while k < 512 {
        targets[k] = rows[k / 256][k / 16 % 16][k % 16];
        k += 1;
    }
    targets
};

/// The chip of [`MOST`].
struct Most;

impl Chip for Most {
    type State = Seen;
    const TARGETS: &'static [Target<Seen>] = MOST;
}

/// No window.
struct NoWindow;

impl Chip for NoWindow {
    type State = Seen;
    const TARGETS: &'static [Target<Seen>] = &[];
}

/// Each target's shape is that of the recorder its functions reach (`shape-is-the-model-s`), of its index and size: the
/// nine windows', and the first and the last of the 512.
#[test]
fn each_target_s_shape_is_its_model_s() {
    let nine: Vec<Shape> = NINE.iter().map(|t| t.shape).collect();
    assert_eq!(
        nine,
        [
            Shape::of::<Recorder<'static, 0, 0x100>>(),
            Shape::of::<Recorder<'static, 1, 0x1000>>(),
            Shape::of::<Recorder<'static, 2, 0x100>>(),
            Shape::of::<Recorder<'static, 3, 0x40>>(),
            Shape::of::<Recorder<'static, 4, 0x80>>(),
            Shape::of::<Recorder<'static, 5, 0x400>>(),
            Shape::of::<Recorder<'static, 6, 0x400>>(),
            Shape::of::<Recorder<'static, 7, 0x1000>>(),
            Shape::of::<Recorder<'static, 8, 0x100>>()
        ]
    );
    assert_eq!(
        (MOST[0].shape, MOST[511].shape),
        (
            Shape::of::<Recorder<'static, 0, 0x100>>(),
            Shape::of::<Recorder<'static, 511, 0x100>>()
        )
    );
}

/// The addresses of the check of `windows`: each base, the byte below it, its last byte, and the byte halfway to the
/// next window's base, or to 2^32.
fn addresses(windows: &[(u32, u32)]) -> Vec<u32> {
    let mut addresses = Vec::new();
    for (k, &(base, size)) in windows.iter().enumerate() {
        let end = u64::from(base) + u64::from(size);
        let next = windows.get(k + 1).map_or(1 << 32, |w| u64::from(w.0));
        let gap = u32::try_from(end + (next - end) / 2).unwrap_or(u32::MAX);
        addresses.extend([base, base.wrapping_sub(1), base + (size - 1), gap]);
    }
    addresses
}

/// The bus of the chip `C` of the windows `windows`, each even target's bytes [`content`].
fn filled<C: Chip<State = Seen>>(windows: &[(u32, u32)]) -> Bus<C> {
    let mut bus = Bus::<C>::new(Seen::new());
    for (index, &(base, size)) in (0..).zip(windows).step_by(2) {
        let bytes = bus.view_mut(base).expect("each even target has a view");
        for offset in (0..size).step_by(4) {
            let word = content(index, offset, Width::W32).to_le_bytes();
            bytes[offset as usize..][..4].copy_from_slice(&word);
        }
    }
    bus
}

/// What a read of `width` at `offset` of target `index` answers: an even one's bytes, an odd one's index.
fn answered(index: u32, offset: u32, width: Width) -> u32 {
    if index.is_multiple_of(2) {
        content(index, offset, width)
    } else {
        index & u32::MAX >> (32 - 8 * width.bytes())
    }
}

/// Each access of each width at the addresses of the windows of the chip `C`, aligned down to its width, read,
/// written, and fetched through the bus: the window the scan finds sees the write at the offset, and an odd one the
/// read, which answers its index; an even one's read and fetch answer its bytes; where none holds the access, each is a
/// bus fault no target sees.
fn check<C: Chip<State = Seen>>(_: C) {
    let windows: Vec<(u32, u32)> = C::TARGETS
        .iter()
        .map(|t| (t.base, t.shape.size()))
        .collect();
    let mut bus = filled::<C>(&windows);
    for addr in addresses(&windows) {
        for width in [Width::W8, Width::W16, Width::W32] {
            let addr = addr & !(width.bytes() - 1);
            let transfer = sim::memory::Transfer::new(addr, width).expect("an aligned transfer");
            let route = expected(&windows, addr, width.bytes());
            let index = route.map(|(index, offset)| {
                (
                    u32::try_from(index).expect("a target index fits a u32"),
                    offset,
                )
            });
            let mask = u32::MAX >> (32 - 8 * width.bytes());
            let label = format!("{addr:#x} {width:?}");
            let even = |&(index, _): &(u32, u32)| index.is_multiple_of(2);
            let read = index
                .map(|(index, offset)| answered(index, offset, width))
                .ok_or(BusFault::new());
            assert_eq!(
                bus.read(transfer, || AT).map(|(value, _)| value),
                read,
                "{label}"
            );
            let written = index
                .map(|(index, _)| index.is_multiple_of(2).then_some(index as usize))
                .ok_or(BusFault::new());
            let answer = bus.write(transfer, addr, || AT);
            assert_eq!(
                answer.map(|change| change.map(Change::target).map(usize::from)),
                written,
                "{label}"
            );
            let seen = core::mem::take(bus.state_mut());
            let read = index
                .filter(|seen| !even(seen))
                .map(|(index, offset)| (index, offset, width, None));
            let written = index.map(|(index, offset)| (index, offset, width, Some(addr & mask)));
            let both: Seen = read.into_iter().chain(written).collect();
            assert_eq!(seen, both, "{label}");
            let fetched = index
                .filter(even)
                .map(|(index, offset)| content(index, offset, width));
            assert_eq!(
                bus.fetch(addr, width),
                fetched.ok_or(BusFault::new()),
                "{label}"
            );
        }
    }
}

sim_test_support::test_each!(check; [
    one = crate::tree::First::<1>,
    two = crate::tree::First::<2>,
    three = crate::tree::First::<3>,
    four = crate::tree::First::<4>,
    five = crate::tree::First::<5>,
    six = crate::tree::First::<6>,
    seven = crate::tree::First::<7>,
    eight = crate::tree::First::<8>,
    nine = crate::tree::First::<9>,
    most = crate::tree::Most,
]);

/// A chip without a window: every access, its fetch too, is a bus fault.
#[test]
fn a_chip_without_a_window_answers_each_access_and_fetch_with_a_bus_fault() {
    let mut bus = Bus::<NoWindow>::new(Seen::new());
    for addr in [0, 0x2000_0000, 0xFFFF_FFFC] {
        let transfer =
            sim::memory::Transfer::new(addr, Width::W32).expect("an aligned word transfer");
        assert_eq!(bus.fetch(addr, Width::W32), Err(BusFault::new()));
        assert_eq!(bus.read(transfer, || AT), Err(BusFault::new()));
        assert_eq!(bus.write(transfer, 0, || AT), Err(BusFault::new()));
    }
    assert_eq!(bus.state(), &Seen::new());
}
