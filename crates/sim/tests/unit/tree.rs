//! The bus's route on chips of 1 to 9 windows and of 512 (specs/planned/memory-access/route.md, "Tests that decide
//! done"): each window read, written, and peeked at its base, the byte below it, its last byte, and a gap after it,
//! as a linear scan of the description finds the window (`sim_test_support::routes`), and the peek of a chip without
//! a window. Each target records its index, so that a wrong target shows; the even ones are executable.

use sim::memory::{Bus, BusFault, Chip, Peek, ReadResponse, Target, Width, WriteResponse};
use sim::time::Instant;
use sim_test_support::routes::expected;

/// The instant of the tests' accesses.
const AT: Instant = Instant::from_ps(5);

/// What the targets saw: each access's target, offset, and width, and a write's value.
type Seen = Vec<(u32, u32, Width, Option<u32>)>;

/// What target `index` answers to a peek at `offset`.
const fn peeked(index: u32, offset: u32) -> u32 {
    index << 20 | offset
}

/// The target `INDEX`, `size` bytes at `base`, which records the accesses it sees; a read answers its index, and an
/// even one is executable, its peek [`peeked`].
const fn target<const INDEX: u32>(base: u32, size: u32) -> Target<Seen> {
    Target {
        base,
        size,
        peek: if INDEX.is_multiple_of(2) {
            Some(|_, offset, _| Ok(peeked(INDEX, offset)))
        } else {
            None
        },
        read: |seen, access| {
            seen.push((INDEX, access.offset(), access.width(), None));
            Ok(ReadResponse::new(INDEX))
        },
        write: |seen, access, value| {
            seen.push((INDEX, access.offset(), access.width(), Some(value)));
            Ok(WriteResponse::Accepted)
        },
    }
}

/// Nine windows: one at address 0, two adjacent in one 16 MB, one that crosses a boundary of 16 MB, three in the
/// 16 MB of the peripherals with gaps between them, and one whose end is 2^32.
const NINE: [Target<Seen>; 9] = [
    target::<0>(0x0000_0000, 0x100),
    target::<1>(0x0800_0000, 0x1000),
    target::<2>(0x0800_1000, 0x100),
    target::<3>(0x2000_0000, 0x40),
    target::<4>(0x20FF_FFC0, 0x80),
    target::<5>(0x4000_0000, 0x400),
    target::<6>(0x4000_0800, 0x400),
    target::<7>(0x4002_0000, 0x1000),
    target::<8>(0xFFFF_FF00, 0x100),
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
    target::<INDEX>(
        0x4000_0000 + (INDEX >> 8 << 24) + (INDEX & 0xFF) * 0x200,
        0x100,
    )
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
const MOST: [Target<Seen>; 512] = {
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
    const TARGETS: &'static [Target<Seen>] = &MOST;
}

/// No window.
struct NoWindow;

impl Chip for NoWindow {
    type State = Seen;
    const TARGETS: &'static [Target<Seen>] = &[];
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

/// Each access of each width at the addresses of the windows of the chip `C`, aligned down to its width, read,
/// written, and peeked through the bus: the window the scan finds sees the read and the write at the offset, and its
/// peek answers if it has one; where none holds the access, each is a bus fault no target sees.
fn check<C: Chip<State = Seen>>(_: C) {
    let windows: Vec<(u32, u32)> = C::TARGETS.iter().map(|t| (t.base, t.size)).collect();
    let mut bus = Bus::<C>::new(Seen::new());
    for addr in addresses(&windows) {
        for width in [Width::W8, Width::W16, Width::W32] {
            let addr = addr & !(width.bytes() - 1);
            let transfer = sim::memory::Transfer::new(addr, width).unwrap();
            let route = expected(&windows, addr, width.bytes());
            let index = route.map(|(index, offset)| (u32::try_from(index).unwrap(), offset));
            let mask = u32::MAX >> (32 - 8 * width.bytes());
            let label = format!("{addr:#x} {width:?}");
            let read = index.map(|(index, _)| index & mask).ok_or(BusFault::new());
            assert_eq!(bus.read(transfer, || AT), read, "{label}");
            let written = index
                .map(|(index, _)| index.is_multiple_of(2).then_some(index as usize))
                .ok_or(BusFault::new());
            let answer = bus.write(transfer, addr, || AT);
            assert_eq!(answer.map(|id| id.map(usize::from)), written, "{label}");
            let seen = core::mem::take(bus.state_mut());
            let both = index.map(|(index, offset)| {
                [None, Some(addr & mask)].map(|value| (index, offset, width, value))
            });
            let both: Seen = both.into_iter().flatten().collect();
            assert_eq!(seen, both, "{label}");
            let peek = index
                .filter(|(index, _)| index.is_multiple_of(2))
                .map(|(index, offset)| peeked(index, offset));
            assert_eq!(
                bus.peek(addr, width),
                peek.ok_or(BusFault::new()),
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

/// A chip without a window: every access, its peek too, is a bus fault.
#[test]
fn a_chip_without_a_window_answers_each_peek_with_a_bus_fault() {
    let mut bus = Bus::<NoWindow>::new(Seen::new());
    for addr in [0, 0x2000_0000, 0xFFFF_FFFC] {
        let transfer = sim::memory::Transfer::new(addr, Width::W32).unwrap();
        assert_eq!(bus.peek(addr, Width::W32), Err(BusFault::new()));
        assert_eq!(bus.read(transfer, || AT), Err(BusFault::new()));
        assert_eq!(bus.write(transfer, 0, || AT), Err(BusFault::new()));
    }
    assert_eq!(bus.state(), &Seen::new());
}
