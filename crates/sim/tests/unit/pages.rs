//! The bus's route on the worst window shapes of Cortex-M class chips (specs/architecture/route.md, "Invariants not
//! enforced by types"; specs/planned/connections/spikes/window-survey.md at 7363a2d4d, "The worst shapes, page by
//! page"): windows below a page that share it, and windows whose edges split a page, each chip beside a flash, an SRAM,
//! and a window whose end is 2^32.
//!
//! - Every access of `sim_test_support::routes::accesses` read, written, fetched, and asked `TargetId::holding`, as a
//!   linear scan of the windows finds its window (`sim_test_support::routes::expected`).
//! - The sweep: the target `TargetId::holding` answers at each page's first byte and, in each page that a window edge
//!   splits, at each word's, the whole space in parts of 256 MB, as a scan of the sorted windows walked beside the
//!   addresses.
//! - The routes allocate nothing once a bus of the chip exists, and two threads that make the first bus of a chip type
//!   at once route alike.
//!
//! Each target records the accesses it sees; an even one holds its bytes and is executable, an odd one answers its
//! index from a read callback.

use std::collections::BTreeSet;

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Code, MemoryView, Shape, Target, TargetId,
    Transfer, View, Width,
};
use sim::time::Instant;
use sim_test_support::allocations;
use sim_test_support::routes::{accesses, expected};

/// The instant of the tests' accesses.
const AT: Instant = Instant::from_ps(5);

/// What the targets saw: each access's target, offset, and width, and a write's value.
type Seen = Vec<(u32, u32, Width, Option<u32>)>;

/// The value of `width` at `offset` of the bytes of an even target `index`: each word, at offset `o`, `index << 20 |
/// o`, little-endian.
const fn content(index: u32, offset: u32, width: Width) -> u32 {
    let word = index << 20 | offset & !3;
    word >> (8 * (offset & 3)) & u32::MAX >> (32 - 8 * width.bytes())
}

/// The model of the target `INDEX`, `SIZE` bytes, which records the accesses it sees: one callback range over its
/// window. An odd one holds no bytes, and its read answers its index; an even one holds its bytes, which a read and a
/// fetch read, and its write stores the bytes it holds again, so that the bus answers the write's change.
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

/// The target `INDEX`, `SIZE` bytes at `base`, which records the accesses it sees.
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

/// Renesas RA6M5's three worst shapes: PORT0 to PORTB `0x20` apart at the SVD's sizes, `0x10` and `0xC`, an edge every
/// 4 bytes; RTC, IWDT, WDT, and CAC, `0x200` each, two in each of two pages; AGT0 to AGT5, `0x100` each, four in a page.
const RA6M5: [Target<Seen>; 25] = [
    target::<0, 0x1_0000>(0x0800_0000),
    target::<1, 0x1_0000>(0x2000_0000),
    target::<2, 0x10>(0x4008_0000),
    target::<3, 0xC>(0x4008_0020),
    target::<4, 0x10>(0x4008_0040),
    target::<5, 0xC>(0x4008_0060),
    target::<6, 0x10>(0x4008_0080),
    target::<7, 0xC>(0x4008_00A0),
    target::<8, 0x10>(0x4008_00C0),
    target::<9, 0xC>(0x4008_00E0),
    target::<10, 0x10>(0x4008_0100),
    target::<11, 0xC>(0x4008_0120),
    target::<12, 0x10>(0x4008_0140),
    target::<13, 0xC>(0x4008_0160),
    target::<14, 0x200>(0x4008_3000),
    target::<15, 0x200>(0x4008_3200),
    target::<16, 0x200>(0x4008_3400),
    target::<17, 0x200>(0x4008_3600),
    target::<18, 0x100>(0x400E_8000),
    target::<19, 0x100>(0x400E_8100),
    target::<20, 0x100>(0x400E_8200),
    target::<21, 0x100>(0x400E_8300),
    target::<22, 0x100>(0x400E_8400),
    target::<23, 0x100>(0x400E_8500),
    target::<24, 0x100>(0xFFFF_FF00),
];

/// SAM3X's system controller: RSTC, SUPC, RTT, WDT, RTC, and GPBR on 16-byte edges in one page, with a gap.
const SAM3X: [Target<Seen>; 9] = [
    target::<0, 0x1_0000>(0x0800_0000),
    target::<1, 0x1_0000>(0x2000_0000),
    target::<2, 0x10>(0x400E_1A00),
    target::<3, 0x20>(0x400E_1A10),
    target::<4, 0x10>(0x400E_1A30),
    target::<5, 0x10>(0x400E_1A50),
    target::<6, 0x30>(0x400E_1A60),
    target::<7, 0x20>(0x400E_1A90),
    target::<8, 0x100>(0xFFFF_FF00),
];

/// nRF5340's GPIO P0 and P1, `0x300` each, in one 4 KB page: P0 splits two pages at a grain of 256 bytes.
const NRF5340: [Target<Seen>; 5] = [
    target::<0, 0x1_0000>(0x0800_0000),
    target::<1, 0x1_0000>(0x2000_0000),
    target::<2, 0x300>(0x4084_2500),
    target::<3, 0x300>(0x4084_2800),
    target::<4, 0x100>(0xFFFF_FF00),
];

/// STM32L4's SYSCFG, VREFBUF, and COMP in one page, on 16-byte edges.
const STM32L4: [Target<Seen>; 6] = [
    target::<0, 0x1_0000>(0x0800_0000),
    target::<1, 0x1_0000>(0x2000_0000),
    target::<2, 0x30>(0x4001_0000),
    target::<3, 0x1D0>(0x4001_0030),
    target::<4, 0x200>(0x4001_0200),
    target::<5, 0x100>(0xFFFF_FF00),
];

/// One window of 4 bytes, alone in its page.
const WORD: [Target<Seen>; 1] = [target::<0, 4>(0x4000_0404)];

/// The chips, each of one of the descriptions above.
macro_rules! chips {
    ($($chip:ident = $targets:ident),+ $(,)?) => {
        $(
            #[doc = concat!("The chip of [`", stringify!($targets), "`].")]
            #[derive(Clone, Copy, Debug)]
            pub(crate) struct $chip;

            impl Chip for $chip {
                type State = Seen;
                const TARGETS: &'static [Target<Seen>] = &$targets;
            }
        )+
    };
}

chips!(
    Ra6m5 = RA6M5,
    Sam3x = SAM3X,
    Nrf5340 = NRF5340,
    Stm32l4 = STM32L4,
    Word = WORD,
);

/// The windows of the chip `C`, `(base, size)` each, in description order.
fn windows<C: Chip>() -> Vec<(u32, u32)> {
    C::TARGETS
        .iter()
        .map(|t| (t.base, t.shape.size()))
        .collect()
}

/// The width of an access of `bytes`.
fn width(bytes: u32) -> Width {
    match bytes {
        1 => Width::W8,
        2 => Width::W16,
        _ => Width::W32,
    }
}

/// The bus of the chip `C`, each even target's bytes [`content`].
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

/// The access of `bytes` at `addr` read, written, fetched, and asked `holding` through `bus`, against the window the scan
/// finds: it sees the write, an odd one the read, which answers its index; an even one's read and fetch answer its
/// bytes, and `fetch_held` names its target; where none holds the access, each is a bus fault no target sees, and
/// `holding` names the window of its first byte.
fn check_access<C: Chip<State = Seen>>(
    bus: &mut Bus<C>,
    windows: &[(u32, u32)],
    (addr, bytes): (u32, u32),
) {
    let width = width(bytes);
    let transfer = Transfer::new(addr, width).expect("an aligned transfer");
    let label = format!("{addr:#x} {width:?}");
    let route = expected(windows, addr, bytes)
        .map(|(index, offset)| (u32::try_from(index).expect("an index fits a u32"), offset));
    let even = |&(index, _): &(u32, u32)| index.is_multiple_of(2);
    let read = route.map(|(index, offset)| {
        if index.is_multiple_of(2) {
            content(index, offset, width)
        } else {
            index & u32::MAX >> (32 - 8 * bytes)
        }
    });
    assert_eq!(
        bus.read(transfer, || AT).map(|(value, _)| value),
        read.ok_or(BusFault::new()),
        "{label}"
    );
    let written = route.map(|(index, _)| index.is_multiple_of(2).then_some(index as usize));
    assert_eq!(
        bus.write(transfer, addr, || AT)
            .map(|change| change.map(|change| usize::from(change.target()))),
        written.ok_or(BusFault::new()),
        "{label}"
    );
    let mask = u32::MAX >> (32 - 8 * bytes);
    let reads = route
        .filter(|seen| !even(seen))
        .map(|(index, offset)| (index, offset, width, None));
    let writes = route.map(|(index, offset)| (index, offset, width, Some(addr & mask)));
    let seen: Seen = reads.into_iter().chain(writes).collect();
    assert_eq!(core::mem::take(bus.state_mut()), seen, "{label}");
    let fetched = route
        .filter(even)
        .map(|(index, offset)| content(index, offset, width));
    assert_eq!(
        bus.fetch(addr, width),
        fetched.ok_or(BusFault::new()),
        "{label}"
    );
    let held = route.filter(even).map(|(index, _)| index as usize);
    assert_eq!(
        Code::fetch_held(bus, addr, width).map(|(_, id)| usize::from(id)),
        held.ok_or(BusFault::new()),
        "{label}"
    );
    let holding = expected(windows, addr, 1).map(|(index, _)| index);
    assert_eq!(
        TargetId::holding::<C>(addr).map(usize::from),
        holding,
        "{label}"
    );
}

/// Every access of the route check on the chip `C`.
fn each_access<C: Chip<State = Seen>>(_: C) {
    let windows = windows::<C>();
    let mut bus = filled::<C>(&windows);
    for access in accesses(&windows) {
        check_access(&mut bus, &windows, access);
    }
}

sim_test_support::test_each!(each_access; [
    ra6m5 = crate::pages::Ra6m5,
    sam3x = crate::pages::Sam3x,
    nrf5340 = crate::pages::Nrf5340,
    stm32l4 = crate::pages::Stm32l4,
    word = crate::pages::Word,
]);

/// The bytes of a page.
const PAGE: u64 = 1 << 10;
/// The bytes of a part of the sweep: 256 MB.
const PART: u64 = 1 << 28;

/// The addresses of the sweep in the part `part` of the space for the windows `windows`: each page's first byte, and in
/// each page that holds a window edge that is no multiple of a page, each word's first byte; ascending.
fn swept(windows: &[(u32, u32)], part: u64) -> Vec<u32> {
    let fine: BTreeSet<u64> = windows
        .iter()
        .flat_map(|&(base, size)| [u64::from(base), u64::from(base) + u64::from(size)])
        .filter(|edge| edge % PAGE != 0)
        .map(|edge| edge / PAGE)
        .collect();
    let pages = part * PART / PAGE..(part + 1) * PART / PAGE;
    pages
        .flat_map(|page| {
            let step = if fine.contains(&page) { 4 } else { PAGE };
            (page * PAGE..(page + 1) * PAGE).step_by(usize::try_from(step).expect("a step fits"))
        })
        .map(|addr| u32::try_from(addr).expect("an address below 2^32"))
        .collect()
}

/// The sweep of the part `part` of the space on the chip `C`: the target `TargetId::holding` answers at each address of
/// [`swept`] is the window a scan of the sorted windows, walked beside the addresses, holds it in.
fn sweep<C: Chip>(_: C, part: u64) {
    let sorted: Vec<(u64, u64, usize)> = C::TARGETS
        .iter()
        .enumerate()
        .filter(|(_, t)| t.shape.size() > 0)
        .map(|(index, t)| {
            let base = u64::from(t.base);
            (base, base + u64::from(t.shape.size()), index)
        })
        .collect();
    let plain = windows::<C>();
    let mut next = 0;
    for addr in swept(&plain, part) {
        while sorted
            .get(next)
            .is_some_and(|&(_, end, _)| end <= u64::from(addr))
        {
            next += 1;
        }
        let holding = sorted
            .get(next)
            .filter(|&&(base, _, _)| base <= u64::from(addr))
            .map(|&(_, _, index)| index);
        assert_eq!(
            TargetId::holding::<C>(addr).map(usize::from),
            holding,
            "{addr:#x}"
        );
    }
}

sim_test_support::test_each!(sweep; [
    ra6m5 = crate::pages::Ra6m5,
    sam3x = crate::pages::Sam3x,
    nrf5340 = crate::pages::Nrf5340,
    stm32l4 = crate::pages::Stm32l4,
    word = crate::pages::Word,
]; [
    p0 = 0,
    p1 = 1,
    p2 = 2,
    p3 = 3,
    p4 = 4,
    p5 = 5,
    p6 = 6,
    p7 = 7,
    p8 = 8,
    p9 = 9,
    p10 = 10,
    p11 = 11,
    p12 = 12,
    p13 = 13,
    p14 = 14,
    p15 = 15,
]);

/// The accesses of the allocation test: a word of the flash, of the SRAM, of a port, of an RTC block, and of an AGT,
/// the last three in pages that windows share.
const ROUTED: [u32; 5] = [
    0x0800_0100,
    0x2000_0100,
    0x4008_0044,
    0x4008_3204,
    0x400E_8104,
];

/// Runtime hygiene (coding-guidelines.md, "Runtime hygiene"): once a bus of a chip exists, its reads, writes, fetches,
/// `Code::fetch_held`, and `TargetId::holding`, in plain pages and in pages that windows share, allocate nothing.
#[test]
fn routes_allocate_nothing() {
    let mut bus = Bus::<Ra6m5>::new(Seen::with_capacity(4));
    let word = |addr| Transfer::new(addr, Width::W32).expect("an aligned word");
    let counted = allocations(|| {
        for k in 0..2_000 {
            for addr in ROUTED {
                assert!(bus.read(word(addr), || AT).is_ok());
                assert!(bus.write(word(addr), k, || AT).is_ok());
                let _ = bus.fetch(addr, Width::W32);
                let _ = Code::fetch_held(&bus, addr, Width::W32);
                assert!(TargetId::holding::<Ra6m5>(addr).is_some());
                bus.state_mut().clear();
            }
        }
    });
    assert_eq!(counted, 0);
}

/// The chip of the threads' test, which no other test makes a bus of: the SAM3X's shapes.
struct Threads;

impl Chip for Threads {
    type State = Seen;
    const TARGETS: &'static [Target<Seen>] = &SAM3X;
}

/// Two threads that make the first bus of a chip type at once each route every access as the scan finds it.
#[test]
fn two_threads_at_the_first_bus_of_a_chip_type_route_alike() {
    std::thread::scope(|scope| {
        let threads = [(); 2].map(|()| scope.spawn(|| each_access(Threads)));
        for thread in threads {
            assert!(thread.join().is_ok());
        }
    });
}

/// A fetch that starts on the last page of a window, which the window holds whole, and ends past it, is a bus fault; one
/// that ends at the window's end answers its bytes. The flash of the RA6M5 chip ends on a page boundary, before a gap.
#[test]
fn a_fetch_across_a_window_s_end_on_a_page_boundary_is_a_bus_fault() {
    let windows = windows::<Ra6m5>();
    let bus = filled::<Ra6m5>(&windows);
    assert_eq!(bus.fetch(0x0800_FFFE, Width::W32), Err(BusFault::new()));
    assert_eq!(
        bus.fetch(0x0800_FFFC, Width::W32),
        Ok(content(0, 0xFFFC, Width::W32))
    );
}

/// `Bus::unrouted`, the engine's answer at a page whose route is 0: on a chip with connections it empties the record
/// that a delivery left, as a read or a write that no window holds does, so that the core finds no stores there.
#[test]
fn unrouted_empties_the_record_on_a_chip_with_connections() {
    use crate::signals::{LINE, SOURCE, board, ps, word};
    let mut bus = board();
    bus.write(word(SOURCE + LINE), 1, || ps(10))
        .expect("the source takes the write");
    assert_ne!(bus.changed(), &(0..0), "the delivery's stores are recorded");
    assert_eq!(bus.unrouted(), BusFault::new());
    assert_eq!(bus.changed(), &(0..0));
}

/// The quick read and write at a gap of a page that windows share, which the tree routes to no window: on a chip with
/// connections each empties the record that a delivery left, as `Bus::unrouted` does at a page no window holds. On
/// `signals.rs`' board every window lies in the first page, so 0x80, between its RAM and its source, is such a gap.
#[test]
fn a_quick_access_at_a_gap_of_a_shared_page_empties_the_record() {
    use crate::signals::{LINE, SOURCE, board, ps, word};
    let mut bus = board();
    let delivered = |bus: &mut Bus<crate::signals::Board>, level| {
        bus.write(word(SOURCE + LINE), level, || ps(10))
            .expect("the source takes the write");
        assert_ne!(bus.changed(), &(0..0), "the delivery's stores are recorded");
    };
    delivered(&mut bus, 1);
    assert_eq!(
        bus.read_quick(word(0x80), || ps(20)),
        Ok(Err(BusFault::new()))
    );
    assert_eq!(bus.changed(), &(0..0));
    delivered(&mut bus, 0);
    assert_eq!(
        bus.write_quick(word(0x80), 1, || ps(30)),
        Ok(Err(BusFault::new()))
    );
    assert_eq!(bus.changed(), &(0..0));
}
